//! gcr's secret exchange, `sx-aes-1`: how a password typed here reaches
//! the keyring daemon without crossing the bus in the clear.
//!
//! Each side makes a Diffie–Hellman key pair in the 1536-bit MODP group
//! (RFC 3526, group 5; generator 2) and sends its public key. From the
//! peer's public key each derives the same transport key: the shared
//! secret, big-endian and left-padded to the prime's 192 bytes, through
//! HKDF-SHA256 with no salt and no info, to 16 bytes. A secret goes as
//! AES-128-CBC with PKCS#7 padding under a random 16-byte IV.
//!
//! On the wire an exchange is a GLib key file with one group, `[sx-aes-1]`,
//! whose `public`, `secret` and `iv` are base64:
//!
//! ```text
//! [sx-aes-1]
//! public=…
//! secret=…
//! iv=…
//! ```
//!
//! The prompter's side, as gcr's `GcrSecretExchange` plays it: [`begin`]
//! sends the public key first; [`receive`] takes the daemon's and derives
//! the key (once: later exchanges keep it); [`send`] answers with the
//! public key, and the secret if there is one. A secret the daemon sends
//! is never needed here, and is ignored.
//!
//! [`begin`]: Exchange::begin
//! [`receive`]: Exchange::receive
//! [`send`]: Exchange::send

use aes::Aes128;
use aes::cipher::block_padding::Pkcs7;
use aes::cipher::{BlockModeEncrypt, KeyIvInit};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use crypto_bigint::modular::{FixedMontyForm, FixedMontyParams};
use crypto_bigint::{Odd, U1536};
use hkdf::Hkdf;
use sha2::Sha256;
use zeroize::{Zeroize, Zeroizing};

const GROUP: &str = "sx-aes-1";
/// The prime's length, and so a public key's and the shared secret's.
const PRIME_BYTES: usize = 192;
const KEY_BYTES: usize = 16;
const IV_BYTES: usize = 16;

/// RFC 3526, section 2: the 1536-bit MODP group's prime.
const PRIME: &str = concat!(
    "FFFFFFFFFFFFFFFFC90FDAA22168C234C4C6628B80DC1CD1",
    "29024E088A67CC74020BBEA63B139B22514A08798E3404DD",
    "EF9519B3CD3A431B302B0A6DF25F14374FE1356D6D51C245",
    "E485B576625E7EC6F44C42E9A637ED6B0BFF5CB6F406B7ED",
    "EE386BFB5A899FA5AE9F24117C4B1FE649286651ECE45B3D",
    "C2007CB8A163BF0598DA48361C55D39A69163FA8FD24CF5F",
    "83655D23DCA3AD961C62F356208552BB9ED529077096966D",
    "670C354E4ABC9804F1746C08CA237327FFFFFFFFFFFFFFFF",
);
const GENERATOR: u64 = 2;

/// Why an exchange failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Error {
    /// The text isn't an `sx-aes-1` exchange.
    Format(&'static str),
    /// The daemon's public key is missing, or not one of the group's.
    PublicKey,
    /// No key derived yet: nothing can be sent encrypted.
    NoKey,
    /// The system gave no randomness.
    Random,
}

fn prime() -> U1536 {
    U1536::from_be_hex(PRIME)
}

fn params() -> FixedMontyParams<{ U1536::LIMBS }> {
    FixedMontyParams::new(Odd::new(prime()).expect("the group's prime is odd"))
}

/// `base`^`exponent` mod the prime, in constant time in the exponent.
fn pow(base: &U1536, exponent: &U1536) -> U1536 {
    FixedMontyForm::new(base, &params())
        .pow(exponent)
        .retrieve()
}

/// One side of an exchange: its key pair, and once the peer's public key
/// came, the transport key.
pub(crate) struct Exchange {
    private: U1536,
    public: [u8; PRIME_BYTES],
    key: Option<Zeroizing<[u8; KEY_BYTES]>>,
}

impl Drop for Exchange {
    fn drop(&mut self) {
        self.private.zeroize();
    }
}

impl Exchange {
    /// A new key pair, from the system's randomness.
    pub(crate) fn new() -> Result<Exchange, Error> {
        let mut bytes = Zeroizing::new([0u8; PRIME_BYTES]);
        // In [2, p - 2]; anything else is rare enough to draw again.
        let top = prime().wrapping_sub(&U1536::ONE);
        loop {
            getrandom::fill(bytes.as_mut()).map_err(|_| Error::Random)?;
            let mut private = U1536::from_be_slice(bytes.as_ref());
            if private > U1536::ONE && private < top {
                return Ok(Exchange::with_private(private));
            }
            private.zeroize();
        }
    }

    fn with_private(private: U1536) -> Exchange {
        let public = pow(&U1536::from_u64(GENERATOR), &private).to_be_bytes();
        let mut bytes = [0u8; PRIME_BYTES];
        bytes.copy_from_slice(public.as_ref());
        Exchange {
            private,
            public: bytes,
            key: None,
        }
    }

    /// The first exchange: the public key alone.
    pub(crate) fn begin(&self) -> String {
        encode(&[("public", &self.public)])
    }

    /// Take the daemon's exchange: the transport key comes from the first
    /// one's public key. Anything malformed is an error, and changes
    /// nothing.
    pub(crate) fn receive(&mut self, text: &str) -> Result<(), Error> {
        let fields = decode(text)?;
        if self.key.is_some() {
            return Ok(());
        }
        let peer = fields.public.ok_or(Error::PublicKey)?;
        self.key = Some(self.derive(&peer)?);
        Ok(())
    }

    /// The transport key from the peer's public key `peer`, which must be
    /// in [2, p - 2]: the others give a shared secret anyone can guess.
    /// Big-endian, with any leading zeros: gnutls (gcr's) exports one
    /// more byte than the prime's, as a signed integer would.
    fn derive(&self, peer: &[u8]) -> Result<Zeroizing<[u8; KEY_BYTES]>, Error> {
        let start = peer.iter().position(|&b| b != 0).unwrap_or(peer.len());
        let peer = &peer[start..];
        if peer.len() > PRIME_BYTES {
            return Err(Error::PublicKey);
        }
        let mut padded = [0u8; PRIME_BYTES];
        padded[PRIME_BYTES - peer.len()..].copy_from_slice(peer);
        let peer = U1536::from_be_slice(&padded);
        let top = prime().wrapping_sub(&U1536::ONE);
        if peer <= U1536::ONE || peer >= top {
            return Err(Error::PublicKey);
        }
        let mut shared = pow(&peer, &self.private);
        let mut ikm = Zeroizing::new([0u8; PRIME_BYTES]);
        ikm.copy_from_slice(shared.to_be_bytes().as_ref());
        shared.zeroize();
        let mut key = Zeroizing::new([0u8; KEY_BYTES]);
        Hkdf::<Sha256>::new(None, ikm.as_ref())
            .expand(&[], key.as_mut())
            .expect("16 bytes is a valid HKDF-SHA256 length");
        Ok(key)
    }

    /// The answer: the public key, and `secret` encrypted if given. Needs
    /// the daemon's exchange first.
    pub(crate) fn send(&self, secret: Option<&[u8]>) -> Result<String, Error> {
        let key = self.key.as_ref().ok_or(Error::NoKey)?;
        let Some(secret) = secret else {
            return Ok(encode(&[("public", &self.public)]));
        };
        let mut iv = [0u8; IV_BYTES];
        getrandom::fill(&mut iv).map_err(|_| Error::Random)?;
        let sealed = encrypt(key, &iv, secret);
        Ok(encode(&[
            ("public", &self.public),
            ("secret", &sealed),
            ("iv", &iv),
        ]))
    }
}

/// `plain` under AES-128-CBC with PKCS#7 padding. The buffer is
/// encrypted in place: no copy of `plain` is left in it.
fn encrypt(key: &[u8; KEY_BYTES], iv: &[u8; IV_BYTES], plain: &[u8]) -> Vec<u8> {
    cbc::Encryptor::<Aes128>::new(key.into(), iv.into()).encrypt_padded_vec::<Pkcs7>(plain)
}

/// The group's `key=base64` lines.
fn encode(fields: &[(&str, &[u8])]) -> String {
    let mut text = format!("[{GROUP}]\n");
    for (key, value) in fields {
        text.push_str(key);
        text.push('=');
        text.push_str(&BASE64.encode(value));
        text.push('\n');
    }
    text
}

/// What an exchange carries that matters here.
#[derive(Debug, Default)]
struct Fields {
    public: Option<Vec<u8>>,
}

/// Read an exchange as GLib reads a key file: comments and blank lines
/// skipped, `key=value` lines inside groups, spaces around either side
/// trimmed, a later key over an earlier one. Only the `sx-aes-1` group
/// counts, and it must be there; a value there must be base64.
fn decode(text: &str) -> Result<Fields, Error> {
    let mut fields = Fields::default();
    let mut group: Option<&str> = None;
    let mut found = false;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            group = Some(name);
            found |= name == GROUP;
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(Error::Format("a line is neither a group nor a key"));
        };
        match group {
            None => return Err(Error::Format("a key comes before any group")),
            Some(GROUP) => {
                let value = BASE64
                    .decode(value.trim())
                    .map_err(|_| Error::Format("a value isn't base64"))?;
                if key.trim() == "public" {
                    fields.public = Some(value);
                }
            }
            Some(_) => {}
        }
    }
    if !found {
        return Err(Error::Format("no [sx-aes-1] group"));
    }
    Ok(fields)
}

/// The secret in `text`, decrypted with `exchange`'s key, as the daemon
/// would: the other half of [`Exchange::send`], for tests.
#[cfg(test)]
pub(crate) fn tests_open(exchange: &Exchange, text: &str) -> Vec<u8> {
    use aes::cipher::BlockModeDecrypt;
    let field = |name: &str| {
        let line = text
            .lines()
            .find_map(|l| l.strip_prefix(&format!("{name}=")))
            .unwrap();
        BASE64.decode(line).unwrap()
    };
    let key: &[u8; KEY_BYTES] = exchange.key.as_ref().unwrap();
    let iv: [u8; IV_BYTES] = field("iv").try_into().unwrap();
    cbc::Decryptor::<Aes128>::new(key.into(), (&iv).into())
        .decrypt_padded_vec::<Pkcs7>(&field("secret"))
        .unwrap()
}

#[cfg(test)]
mod tests;
