//! Passwords and secrets.
//!
//! A password is kept as PBKDF2-HMAC-SHA256 with its own salt, in one text:
//! `pbkdf2-sha256$ROUNDS$SALT$HASH`, in hexadecimal. The number of rounds is
//! in it, so it can grow later without losing the passwords already there.

use pbkdf2::pbkdf2_hmac;
use sha2::{Digest, Sha256};

const KIND: &str = "pbkdf2-sha256";
/// What OWASP advises for this function.
const ROUNDS: u32 = 600_000;
/// A text from elsewhere must not stop the program for hours.
const MAX_ROUNDS: u32 = 10_000_000;
const MAX_PASSWORD: usize = 4096;

fn random<const N: usize>() -> Result<[u8; N], String> {
    let mut bytes = [0; N];
    getrandom::getrandom(&mut bytes).map_err(|e| format!("the system gives no secret: {e}"))?;
    Ok(bytes)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    let digits = text.as_bytes();
    let pairs = digits.chunks(2).map(|p| match p {
        [a, b] => {
            let (a, b) = (char::from(*a).to_digit(16)?, char::from(*b).to_digit(16)?);
            u8::try_from(a * 16 + b).ok()
        }
        _ => None,
    });
    pairs.collect()
}

fn derive(password: &str, salt: &[u8], rounds: u32) -> [u8; 32] {
    let mut out = [0; 32];
    pbkdf2_hmac::<Sha256>(password.as_bytes(), salt, rounds, &mut out);
    out
}

/// 256 bits that nobody can guess, as 64 letters and digits.
pub(crate) fn token() -> Result<String, String> {
    Ok(hex(&random::<32>()?))
}

/// The SHA-256 of a text, in hexadecimal.
pub(crate) fn sha256(text: &str) -> String {
    hex(&Sha256::digest(text.as_bytes()))
}

pub(crate) fn hash(password: &str) -> Result<String, String> {
    if password.is_empty() || password.len() > MAX_PASSWORD {
        return Err(format!("a password has from 1 to {MAX_PASSWORD} bytes"));
    }
    let salt = random::<16>()?;
    let hash = derive(password, &salt, ROUNDS);
    Ok(format!("{KIND}${ROUNDS}${}${}", hex(&salt), hex(&hash)))
}

pub(crate) fn check(password: &str, kept: &str) -> Result<bool, String> {
    let parts: Vec<&str> = kept.split('$').collect();
    let read = || {
        let [KIND, rounds, salt, hash] = parts[..] else {
            return None;
        };
        let rounds: u32 = rounds.parse().ok()?;
        let (salt, hash) = (unhex(salt)?, unhex(hash)?);
        let good = (1..=MAX_ROUNDS).contains(&rounds) && !salt.is_empty() && hash.len() == 32;
        good.then_some((rounds, salt, hash))
    };
    let (rounds, salt, hash) = read().ok_or("this is not what `password_hash` gives")?;
    if password.len() > MAX_PASSWORD {
        return Ok(false);
    }
    let found = derive(password, &salt, rounds);
    // all of it, always: the time must not say how much is right
    let different = found.iter().zip(&hash).fold(0, |d, (a, b)| d | (a ^ b));
    Ok(std::hint::black_box(different) == 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_answer() {
        // from RFC 7914, section 11
        let out = derive("Password", b"NaCl", 80_000);
        assert!(hex(&out).starts_with("4ddcd8f60b98be21830cee5ef22701f9"));
    }

    #[test]
    fn passwords() {
        let kept = hash("été 2027").unwrap();
        assert!(kept.starts_with("pbkdf2-sha256$600000$"), "{kept}");
        assert_eq!(check("été 2027", &kept), Ok(true));
        assert_eq!(check("ete 2027", &kept), Ok(false));
        assert_ne!(hash("été 2027").unwrap(), kept);
        assert!(hash("").is_err() && hash(&"a".repeat(5000)).is_err());
        assert_eq!(check(&"a".repeat(5000), &kept), Ok(false));
        for bad in [
            "",
            "x",
            "md5$1$00$00",
            "pbkdf2-sha256$0$00$00",
            &kept.replace("600000", "99999999999"),
            &kept.replace("600000", "99000000"),
            &kept[..kept.len() - 1],
            &kept[..kept.len() - 2],
            &format!("{kept}$"),
            &kept.replace("$6", "$+6").replace(&kept[21..23], "zz"),
        ] {
            assert!(check("a", bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn sums() {
        // from FIPS 180-2
        let sum = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(sha256("abc"), sum);
        assert!(sha256("").starts_with("e3b0c44298fc1c14"));
    }

    #[test]
    fn tokens() {
        let (a, b) = (token().unwrap(), token().unwrap());
        assert_eq!(a.len(), 64);
        assert_ne!(a, b);
    }
}
