//! The PIN's hash: Argon2id, its parameters in the PHC string it is kept
//! as, so they can be raised later without breaking a PIN already set.

use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};
use rustix::rand::GetRandomFlags;

/// Memory, in KiB; passes; lanes. The whole check, tool and all, stays
/// under 50 ms on the Comet (Cortex-A53): memory counts for more than
/// passes against a guessing rig, so all of it goes to memory, in one
/// pass. One lane: this crate runs lanes one after another.
const M_KIB: u32 = 8 * 1024;
const T: u32 = 1;
const P: u32 = 1;

fn argon2() -> Argon2<'static> {
    let params = Params::new(M_KIB, T, P, None).expect("valid Argon2 parameters");
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
}

/// The PIN's PHC string, with a new random salt.
pub fn hash(pin: &[u8]) -> Result<String, String> {
    let mut salt = [0u8; 16];
    match rustix::rand::getrandom(&mut salt, GetRandomFlags::empty()) {
        Ok(n) if n == salt.len() => {}
        Ok(n) => return Err(format!("getrandom: {n} bytes of {}", salt.len())),
        Err(e) => return Err(format!("getrandom: {e}")),
    }
    let salt = SaltString::encode_b64(&salt).map_err(|e| e.to_string())?;
    argon2()
        .hash_password(pin, &salt)
        .map(|h| h.to_string())
        .map_err(|e| e.to_string())
}

/// Whether `pin` is the one `phc` was made from. A string that doesn't
/// parse is an error, never a match.
pub fn verify(phc: &str, pin: &[u8]) -> Result<bool, String> {
    let parsed = PasswordHash::new(phc).map_err(|e| e.to_string())?;
    if parsed.algorithm != Algorithm::Argon2id.ident() {
        return Err(format!("not Argon2id: {}", parsed.algorithm));
    }
    match argon2().verify_password(pin, &parsed) {
        Ok(()) => Ok(true),
        Err(argon2::password_hash::Error::Password) => Ok(false),
        Err(e) => Err(e.to_string()),
    }
}

/// A PIN as one can be set: digits only, of one of [`mxpin::LENGTHS`].
pub fn well_formed(pin: &[u8]) -> bool {
    mxpin::LENGTHS.contains(&pin.len()) && pin.iter().all(u8::is_ascii_digit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pin_verifies_against_its_hash() {
        let phc = hash(b"2580").unwrap();
        assert!(phc.starts_with(&format!("$argon2id$v=19$m={M_KIB},t={T},p={P}$")));
        assert_eq!(verify(&phc, b"2580"), Ok(true));
        assert_eq!(verify(&phc, b"2581"), Ok(false));
    }

    #[test]
    fn junk_never_matches() {
        assert!(verify("", b"2580").is_err());
        assert!(verify("$argon2i$v=19$m=8,t=1,p=1$c2FsdHNhbHQ$aGFzaA", b"2580").is_err());
    }

    #[test]
    fn only_four_or_six_digits() {
        assert!(well_formed(b"0482"));
        assert!(well_formed(b"048213"));
        for pin in [&b"048"[..], b"04821", b"0482135", b"04a2", b""] {
            assert!(!well_formed(pin), "{pin:?}");
        }
    }
}
