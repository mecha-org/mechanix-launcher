use sha2::Digest;

use super::tests_open as open;
use super::*;

/// The public key in `text`.
fn public_of(text: &str) -> Vec<u8> {
    let line = text
        .lines()
        .find_map(|l| l.strip_prefix("public="))
        .unwrap();
    BASE64.decode(line).unwrap()
}

/// A public key as the exchange `[sx-aes-1]` carries it.
fn offering(public: &[u8]) -> String {
    encode(&[("public", public)])
}

fn big(n: u64) -> Vec<u8> {
    n.to_be_bytes().to_vec()
}

/// Worked out apart from this code, with Python's own integers and its
/// `hmac`: private key 12345, the peer's public key 3.
#[test]
fn the_key_matches_an_independent_computation() {
    let mut exchange = Exchange::with_private(U1536::from_u64(12345));
    let public: String = sha2::Sha256::digest(exchange.public)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(
        public,
        "61ed1bac42cec488012677989f1e76d98f6c098ead4590f3898e5531b9dc9d5a"
    );
    exchange.receive(&offering(&big(3))).unwrap();
    let key = exchange.key.as_ref().unwrap();
    let hex: String = key.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(hex, "9c7571ef66990a29e1c03de896e56bd9");
}

/// oo7's own test vector: "password" under its key and IV.
#[test]
fn the_cipher_matches_oo7() {
    let key = [
        204, 53, 139, 40, 55, 167, 183, 240, 191, 252, 186, 174, 28, 36, 229, 26,
    ];
    let iv: [u8; IV_BYTES] = BASE64
        .decode("8e3N+gx553PgQlfTKRK3JA==")
        .unwrap()
        .try_into()
        .unwrap();
    let sealed = encrypt(&key, &iv, b"password");
    assert_eq!(BASE64.encode(sealed), "DBeLBvEgGuGygDm+XnkxyQ==");
}

/// The daemon's side played by a second exchange: both derive the same
/// key, and the secret comes through.
#[test]
fn a_secret_crosses() {
    let mut daemon = Exchange::new().unwrap();
    let mut prompter = Exchange::new().unwrap();
    let first = prompter.begin();
    assert!(first.starts_with("[sx-aes-1]\npublic="));
    prompter.receive(&daemon.begin()).unwrap();
    let answer = prompter.send(Some(b"hunter2")).unwrap();
    daemon.receive(&answer).unwrap();
    assert_eq!(daemon.key.as_deref(), prompter.key.as_deref());
    assert_eq!(open(&daemon, &answer), b"hunter2");
    assert_eq!(public_of(&answer), prompter.public);
}

/// A blank password still goes as one padded block, as gcr sends it.
#[test]
fn an_empty_secret_is_one_block() {
    let mut daemon = Exchange::new().unwrap();
    let mut prompter = Exchange::new().unwrap();
    prompter.receive(&daemon.begin()).unwrap();
    let answer = prompter.send(Some(b"")).unwrap();
    daemon.receive(&answer).unwrap();
    assert_eq!(open(&daemon, &answer), b"");
}

#[test]
fn without_a_secret_only_the_public_key_goes() {
    let daemon = Exchange::new().unwrap();
    let mut prompter = Exchange::new().unwrap();
    prompter.receive(&daemon.begin()).unwrap();
    let answer = prompter.send(None).unwrap();
    assert_eq!(answer, prompter.begin());
}

#[test]
fn nothing_is_sent_before_the_daemons_key() {
    let prompter = Exchange::new().unwrap();
    assert_eq!(prompter.send(Some(b"x")), Err(Error::NoKey));
}

/// The first public key sets the key; a later one doesn't change it.
#[test]
fn the_key_is_derived_once() {
    let daemon = Exchange::new().unwrap();
    let other = Exchange::new().unwrap();
    let mut prompter = Exchange::new().unwrap();
    prompter.receive(&daemon.begin()).unwrap();
    let key = *prompter.key.clone().unwrap();
    prompter.receive(&other.begin()).unwrap();
    assert_eq!(*prompter.key.clone().unwrap(), key);
}

/// 0, 1 and p − 1 make a shared secret anyone knows; p and beyond aren't
/// in the group.
#[test]
fn weak_or_foreign_public_keys_are_refused() {
    let p = prime().to_be_bytes();
    let p_minus_1 = prime().wrapping_sub(&U1536::ONE).to_be_bytes();
    let too_long = [1u8; PRIME_BYTES + 1];
    for public in [
        big(0),
        big(1),
        p_minus_1.as_ref().to_vec(),
        p.as_ref().to_vec(),
        too_long.to_vec(),
    ] {
        let mut prompter = Exchange::new().unwrap();
        assert_eq!(prompter.receive(&offering(&public)), Err(Error::PublicKey));
        assert!(prompter.key.is_none());
    }
    let mut prompter = Exchange::new().unwrap();
    prompter.receive(&offering(&big(2))).unwrap();
}

/// gcr, through gnutls, sends its public key with a leading zero byte:
/// 193 bytes for a 192-byte prime. The same number.
#[test]
fn leading_zeros_are_the_same_key() {
    let daemon = Exchange::new().unwrap();
    let mut long = vec![0u8];
    long.extend_from_slice(&daemon.public);
    let mut padded = Exchange::new().unwrap();
    padded.receive(&offering(&long)).unwrap();
    let mut plain = Exchange::with_private(padded.private);
    plain.receive(&daemon.begin()).unwrap();
    assert_eq!(padded.key.as_deref(), plain.key.as_deref());
}

#[test]
fn malformed_exchanges_are_refused() {
    for text in [
        "",
        "public=AAAA\n",
        "[other]\npublic=AAAA\n",
        "[sx-aes-1]\npublic=not base64!\n",
        "[sx-aes-1]\njust words\n",
    ] {
        let mut prompter = Exchange::new().unwrap();
        assert!(
            matches!(prompter.receive(text), Err(Error::Format(_))),
            "{text:?}"
        );
    }
    // The group, but no public key.
    let mut prompter = Exchange::new().unwrap();
    assert_eq!(prompter.receive("[sx-aes-1]\n"), Err(Error::PublicKey));
}

/// What GLib's key files allow: comments, blank lines, spaces, other
/// groups, and keys this side has no use for.
#[test]
fn key_file_leeway_is_taken() {
    let daemon = Exchange::new().unwrap();
    let public = BASE64.encode(daemon.public);
    let text = format!(
        "# a comment\n\n[other]\npublic=AAAA\n[sx-aes-1]\n  public = {public}  \nsecret=AAAA\n"
    );
    let mut prompter = Exchange::new().unwrap();
    prompter.receive(&text).unwrap();
    let mut direct = Exchange::with_private(prompter.private);
    direct.receive(&daemon.begin()).unwrap();
    assert_eq!(prompter.key.as_deref(), direct.key.as_deref());
}
