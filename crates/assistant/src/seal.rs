//! Optional passphrase storage. Keep the existing authenticated format readable across builds.

use std::num::NonZeroU32;

use ring::aead::{self, Aad, LessSafeKey, Nonce, UnboundKey};
use ring::pbkdf2;
use ring::rand::{SecureRandom, SystemRandom};

use crate::{KEY_MAX, key_ok};

const AAD: &[u8] = b"bimcraft-assistant-key-v1-passphrase";
/// Rounds of PBKDF2 under a passphrase: OWASP's figure for HMAC-SHA256, each guess at the passphrase costing that much.
pub const PASSPHRASE_ITERATIONS: u32 = 600_000;
/// How short and how long a passphrase may be, in characters and in bytes.
pub const PASSPHRASE_MIN: usize = 8;
pub const PASSPHRASE_MAX: usize = 256;
/// What a file may ask for, either way.
pub const MIN_ITERATIONS: u32 = 1_000;
pub const MAX_ITERATIONS: u32 = 2_000_000;
const SALT: usize = 16;
const NONCE: usize = 12;
const TAG: usize = 16;

const WRONG_PASSPHRASE: &str = "Wrong passphrase, or the saved key was changed";

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Bytes from lower-case hex, of exactly `len` bytes when that is given.
fn unhex(text: &str, len: Option<usize>) -> Option<Vec<u8>> {
    let digits = text.as_bytes();
    if !digits.len().is_multiple_of(2) || len.is_some_and(|n| digits.len() != 2 * n) {
        return None;
    }
    let value = |d: u8| match d {
        b'0'..=b'9' => Some(d - b'0'),
        b'a'..=b'f' => Some(d - b'a' + 10),
        _ => None,
    };
    digits.chunks(2).map(|pair| Some(value(pair[0])? << 4 | value(pair[1])?)).collect()
}

fn derive(secret: &str, salt: &[u8], iterations: u32) -> Result<LessSafeKey, String> {
    let rounds = NonZeroU32::new(iterations).ok_or("no iterations")?;
    let mut derived = [0u8; 32];
    pbkdf2::derive(pbkdf2::PBKDF2_HMAC_SHA256, rounds, salt, secret.as_bytes(), &mut derived);
    UnboundKey::new(&aead::AES_256_GCM, &derived).map(LessSafeKey::new).map_err(|_| "could not make the key".to_string())
}

fn seal_as(secret: &str, key: &str, salt: &[u8], nonce: &[u8], iterations: u32) -> Result<String, String> {
    if !key_ok(key) {
        return Err("there is no key to keep".into());
    }
    if secret.is_empty() || salt.len() != SALT || nonce.len() != NONCE || !(MIN_ITERATIONS..=MAX_ITERATIONS).contains(&iterations) {
        return Err("a secret, salt, nonce or number of iterations of the wrong size".into());
    }
    let sealing = derive(secret, salt, iterations)?;
    let unique = Nonce::try_assume_unique_for_key(nonce).map_err(|_| "a nonce of the wrong size".to_string())?;
    let mut text = key.as_bytes().to_vec();
    sealing.seal_in_place_append_tag(unique, Aad::from(AAD), &mut text).map_err(|_| "could not seal the key".to_string())?;
    Ok(format!("bc2:{iterations}:{}:{}:{}", hex(salt), hex(nonce), hex(&text)))
}

/// A salt and a nonce from the system's random numbers.
fn random() -> Result<([u8; SALT], [u8; NONCE]), String> {
    let (rng, mut salt, mut nonce) = (SystemRandom::new(), [0u8; SALT], [0u8; NONCE]);
    rng.fill(&mut salt).and_then(|()| rng.fill(&mut nonce)).map_err(|_| "the system has no random numbers".to_string())?;
    Ok((salt, nonce))
}

/// [`seal_passphrase`] with the salt, nonce and iterations given: for the test that the format is the standards'.
pub fn seal_passphrase_with(passphrase: &str, key: &str, salt: &[u8], nonce: &[u8], iterations: u32) -> Result<String, String> {
    if passphrase.chars().count() < PASSPHRASE_MIN || passphrase.len() > PASSPHRASE_MAX {
        return Err(format!("the passphrase is at least {PASSPHRASE_MIN} characters and at most {PASSPHRASE_MAX} bytes"));
    }
    seal_as(passphrase, key.trim(), salt, nonce, iterations)
}

/// The key sealed under the passphrase and nothing else, with a salt and a nonce of its own.
pub fn seal_passphrase(passphrase: &str, key: &str) -> Result<String, String> {
    let (salt, nonce) = random()?;
    seal_passphrase_with(passphrase, key, &salt, &nonce, PASSPHRASE_ITERATIONS)
}

struct Parts {
    iterations: u32,
    salt: Vec<u8>,
    nonce: Vec<u8>,
    sealed: Vec<u8>,
}

fn parse(text: &str) -> Option<Parts> {
    let mut parts = text.split(':');
    let (name, iterations, salt, nonce, sealed) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    if name != "bc2"
        || parts.next().is_some()
        || iterations.len() > 10
        || !iterations.bytes().all(|b| b.is_ascii_digit())
        || sealed.len() > 2 * (TAG + KEY_MAX)
    {
        return None;
    }
    let iterations: u32 = iterations.parse().ok().filter(|n| (MIN_ITERATIONS..=MAX_ITERATIONS).contains(n))?;
    let sealed = unhex(sealed, None).filter(|s| (TAG + 1..=TAG + KEY_MAX).contains(&s.len()))?;
    Some(Parts { iterations, salt: unhex(salt, Some(SALT))?, nonce: unhex(nonce, Some(NONCE))?, sealed })
}

/// Whether `text` could be a sealed key: the parts of the right sizes, hex, and iterations in range. Nothing is derived.
pub fn well_formed(text: &str) -> bool {
    parse(text).is_some()
}

/// Open a saved key only with its owner's passphrase.
pub fn open_passphrase(passphrase: &str, sealed: &str) -> Result<String, String> {
    if passphrase.len() > PASSPHRASE_MAX {
        return Err(WRONG_PASSPHRASE.into());
    }
    let parts = parse(sealed).ok_or(WRONG_PASSPHRASE)?;
    let wrong = WRONG_PASSPHRASE;
    let opening = derive(passphrase, &parts.salt, parts.iterations)?;
    let unique = Nonce::try_assume_unique_for_key(&parts.nonce).map_err(|_| wrong.to_string())?;
    let mut text = parts.sealed;
    let plain = opening.open_in_place(unique, Aad::from(AAD), &mut text).map_err(|_| wrong.to_string())?;
    String::from_utf8(plain.to_vec()).ok().filter(|k| key_ok(k)).ok_or_else(|| wrong.to_string())
}
