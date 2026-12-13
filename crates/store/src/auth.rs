//! Passwords, session and API tokens, login throttling.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use argon2::Argon2;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use base64::Engine;
use rand::RngCore;
use sha2::{Digest, Sha256};

pub const MIN_PASSWORD_LENGTH: usize = 10;
pub const SESSION_COOKIE: &str = "scopeboard_session";
pub const API_TOKEN_PREFIX: &str = "sbt_";

pub fn hash_password(password: &str) -> Result<String, String> {
    let mut bytes = [0u8; 16];
    rand::rng().fill_bytes(&mut bytes);
    let salt = SaltString::encode_b64(&bytes).map_err(|e| e.to_string())?;
    Argon2::default().hash_password(password.as_bytes(), &salt).map(|h| h.to_string()).map_err(|e| e.to_string())
}

pub fn verify_password(password: &str, hash: &str) -> bool {
    PasswordHash::new(hash).map(|parsed| Argon2::default().verify_password(password.as_bytes(), &parsed).is_ok()).unwrap_or(false)
}

/// Spends the time of a verification for unknown users, so the response time
/// does not reveal which usernames exist.
pub fn dummy_verify(password: &str) {
    static DUMMY: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let hash = DUMMY.get_or_init(|| hash_password("scopeboard-dummy-password").unwrap_or_default());
    let _ = verify_password(password, hash);
}

pub fn check_password_policy(password: &str, username: &str) -> Result<(), String> {
    if password.chars().count() < MIN_PASSWORD_LENGTH {
        return Err(format!("Das Passwort muss mindestens {MIN_PASSWORD_LENGTH} Zeichen lang sein."));
    }
    if password.len() > 1024 {
        return Err("Das Passwort ist zu lang.".into());
    }
    if password.eq_ignore_ascii_case(username) {
        return Err("Das Passwort darf nicht dem Benutzernamen entsprechen.".into());
    }
    Ok(())
}

pub fn check_username(username: &str) -> Result<(), String> {
    let valid = (2..=64).contains(&username.len())
        && username.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '@'));
    if valid { Ok(()) } else { Err("Der Benutzername darf 2–64 Zeichen aus Buchstaben, Ziffern und . _ - @ enthalten.".into()) }
}

/// A random token with the given prefix.
pub fn new_token(prefix: &str) -> String {
    let mut bytes = [0u8; 32];
    rand::rng().fill_bytes(&mut bytes);
    format!("{prefix}{}", base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes))
}

/// One-time code for the first-run setup, easy to type: `XXXX-XXXX-XXXX`
/// from an alphabet without look-alikes (about 60 bits).
pub fn setup_code() -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut bytes = [0u8; 12];
    rand::rng().fill_bytes(&mut bytes);
    let chars: Vec<char> = bytes.iter().map(|b| ALPHABET[(*b as usize) % ALPHABET.len()] as char).collect();
    chars.chunks(4).map(|c| c.iter().collect::<String>()).collect::<Vec<_>>().join("-")
}

/// Normalises a typed setup code: case, spaces and missing dashes do not matter.
pub fn normalize_setup_code(code: &str) -> String {
    code.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_uppercase()).collect()
}

/// Hash under which a token is stored.
pub fn token_hash(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

/// Constant-time comparison of secrets.
pub fn secrets_equal(a: &str, b: &str) -> bool {
    use subtle::ConstantTimeEq;
    let (ha, hb) = (Sha256::digest(a.as_bytes()), Sha256::digest(b.as_bytes()));
    ha.ct_eq(&hb).into()
}

/// Slows down repeated failed logins per username and per client.
#[derive(Default)]
pub struct LoginThrottle {
    failures: Mutex<HashMap<String, (u32, Instant)>>,
}

const FREE_ATTEMPTS: u32 = 5;
const MAX_LOCK: Duration = Duration::from_secs(15 * 60);
const FORGET_AFTER: Duration = Duration::from_secs(60 * 60);

impl LoginThrottle {
    /// Remaining waiting time before the next attempt is allowed.
    pub fn blocked_for(&self, keys: &[String]) -> Option<Duration> {
        let map = self.failures.lock().ok()?;
        let now = Instant::now();
        keys.iter()
            .filter_map(|k| map.get(k))
            .filter(|(count, _)| *count >= FREE_ATTEMPTS)
            .filter_map(|(count, last)| {
                let exponent = (count - FREE_ATTEMPTS).min(10);
                let lock = Duration::from_secs(2u64.pow(exponent) * 5).min(MAX_LOCK);
                let until = *last + lock;
                (until > now).then(|| until - now)
            })
            .max()
    }

    pub fn failure(&self, keys: &[String]) {
        if let Ok(mut map) = self.failures.lock() {
            let now = Instant::now();
            map.retain(|_, (_, last)| now.duration_since(*last) < FORGET_AFTER);
            for key in keys {
                let entry = map.entry(key.clone()).or_insert((0, now));
                entry.0 += 1;
                entry.1 = now;
            }
        }
    }

    pub fn success(&self, keys: &[String]) {
        if let Ok(mut map) = self.failures.lock() {
            for key in keys {
                map.remove(key);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_codes() {
        let code = setup_code();
        assert_eq!(code.len(), 14);
        assert_eq!(code.matches('-').count(), 2);
        assert_ne!(code, setup_code());
        assert_eq!(normalize_setup_code(&code.to_lowercase().replace('-', " ")), normalize_setup_code(&code));
    }

    #[test]
    fn passwords() {
        let hash = hash_password("ein langes Passwort").unwrap();
        assert!(verify_password("ein langes Passwort", &hash));
        assert!(!verify_password("falsch", &hash));
        assert!(!verify_password("x", "kein hash"));
        assert!(check_password_policy("kurz", "a").is_err());
        assert!(check_password_policy("Administrator", "administrator").is_err());
        assert!(check_password_policy("lang genug!", "a").is_ok());
    }

    #[test]
    fn tokens() {
        let token = new_token(API_TOKEN_PREFIX);
        assert!(token.starts_with("sbt_"));
        assert_eq!(token.len(), 4 + 43);
        assert_ne!(token, new_token(API_TOKEN_PREFIX));
        assert_eq!(token_hash("a").len(), 64);
        assert!(secrets_equal("abc", "abc"));
        assert!(!secrets_equal("abc", "abd"));
    }

    #[test]
    fn usernames() {
        assert!(check_username("vt").is_ok());
        assert!(check_username("max.mustermann@firma").is_ok());
        assert!(check_username("a").is_err());
        assert!(check_username("mit leerzeichen").is_err());
    }

    #[test]
    fn throttle() {
        let throttle = LoginThrottle::default();
        let keys = vec!["user:a".to_string()];
        for _ in 0..FREE_ATTEMPTS - 1 {
            throttle.failure(&keys);
        }
        assert!(throttle.blocked_for(&keys).is_none());
        throttle.failure(&keys);
        assert!(throttle.blocked_for(&keys).is_some());
        throttle.success(&keys);
        assert!(throttle.blocked_for(&keys).is_none());
    }
}
