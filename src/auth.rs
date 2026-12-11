//! Signing in to the web panel: one password (Argon2 hash in settings.json), cookie sessions (only their
//! SHA-256 is kept, in `sessions.json`) and the one-time setup code that lets the first visitor choose the
//! password. The code is printed in the log / headless banner, so only someone who can see the server's
//! output can claim the panel.
//!
//! The desktop window doesn't sign in: it opens `http://127.0.0.1:<port>/?token=<web_token>`, and that
//! private link is only honoured from this computer (`web::auth`). Its sessions are marked `local` and
//! survive "sign out everywhere".

use anyhow::{Result, bail};
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;

use crate::state::{AppState, Shared, now_ms, write_json};

pub const MIN_PASSWORD: usize = 8;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// A browser stays signed in this long (a local desktop window: a year).
const SESSION_DAYS: i64 = 30;
const LOCAL_SESSION_DAYS: i64 = 365;
const MAX_SESSIONS: usize = 100;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Session {
    /// SHA-256 (hex) of the cookie value
    pub hash: String,
    pub expires: i64,
    /// made by the desktop window's private link (kept by "sign out everywhere")
    #[serde(default)]
    pub local: bool,
}

pub fn sessions_file(root: &Path) -> std::path::PathBuf {
    root.join("sessions.json")
}

fn sha256_hex(s: &str) -> String {
    Sha256::digest(s.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// Constant-time comparison of two secrets.
pub fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

// --- setup code -------------------------------------------------------------------------------

/// 8 characters without look-alikes (no 0/O, 1/I/L), shown as `ABCD-EFGH`.
pub fn new_setup_code() -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
    // random bytes only (a v4 UUID fixes the version / variant bits of bytes 6 and 8), and only values that
    // map evenly onto the alphabet: every character is equally likely
    let limit = (256 / ALPHABET.len() * ALPHABET.len()) as u8;
    let mut code = String::with_capacity(8);
    while code.len() < 8 {
        let b = uuid::Uuid::new_v4().into_bytes();
        for x in b.iter().enumerate().filter(|(i, _)| *i != 6 && *i != 8).map(|(_, x)| *x) {
            if x < limit && code.len() < 8 {
                code.push(ALPHABET[x as usize % ALPHABET.len()] as char);
            }
        }
    }
    format!("{}-{}", &code[..4], &code[4..])
}

/// What the visitor typed, the way codes are compared: upper case, no spaces or dashes.
fn normalize_code(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_uppercase()).collect()
}

pub fn code_matches(expected: &str, typed: &str) -> bool {
    let (e, t) = (normalize_code(expected), normalize_code(typed));
    !e.is_empty() && same(&e, &t)
}

/// Is a password set? (Otherwise the panel shows the first-run page.)
pub fn has_password(state: &AppState) -> bool {
    !state.settings.read().web_password.is_empty()
}

/// The setup code, while no password is set (made and saved on first use).
pub fn setup_code(state: &AppState) -> Option<String> {
    let (code, made) = {
        let mut s = state.settings.write();
        if !s.web_password.is_empty() {
            return None;
        }
        let made = s.web_setup_code.is_empty();
        if made {
            s.web_setup_code = new_setup_code();
        }
        (s.web_setup_code.clone(), made)
    };
    if made {
        let _ = state.save_settings();
    }
    Some(code)
}

// --- password ---------------------------------------------------------------------------------

pub fn check_new_password(password: &str, confirm: &str) -> Result<()> {
    if password.chars().count() < MIN_PASSWORD {
        bail!("the password needs at least {MIN_PASSWORD} characters");
    }
    if password.len() > 1024 {
        bail!("that password is too long");
    }
    if password != confirm {
        bail!("the two passwords are not the same");
    }
    Ok(())
}

/// Argon2id hash in PHC form. Slow on purpose (~tens of ms): call it off the async threads.
pub fn hash_password(password: &str) -> Result<String> {
    let salt = SaltString::encode_b64(uuid::Uuid::new_v4().as_bytes()).map_err(|e| anyhow::anyhow!("salt: {e}"))?;
    let hash = argon2::Argon2::default().hash_password(password.as_bytes(), &salt).map_err(|e| anyhow::anyhow!("hash: {e}"))?;
    Ok(hash.to_string())
}

pub fn verify_password(hash: &str, password: &str) -> bool {
    PasswordHash::new(hash).is_ok_and(|h| argon2::Argon2::default().verify_password(password.as_bytes(), &h).is_ok())
}

/// Sets a new password: the setup code is used up and every browser but the desktop window (and `keep`, the
/// session that changed it) signs in again.
pub fn set_password(state: &AppState, hash: String, keep: Option<&str>) -> Result<()> {
    {
        let mut s = state.settings.write();
        s.web_password = hash;
        s.web_setup_code.clear();
    }
    state.save_settings()?;
    sign_out_everywhere(state, keep)
}

// --- sessions ---------------------------------------------------------------------------------

pub fn load_sessions(root: &Path) -> Vec<Session> {
    let now = now_ms();
    std::fs::read(sessions_file(root))
        .ok()
        .and_then(|b| serde_json::from_slice::<Vec<Session>>(&b).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|s| s.expires > now)
        .collect()
}

fn save_sessions(state: &AppState) -> Result<()> {
    crate::state::save_snapshot(&sessions_file(&state.paths.root), || state.sessions.read().clone())
}

/// Starts a session; returns the cookie value (only its hash is kept).
pub fn new_session(state: &AppState, local: bool) -> String {
    let id = crate::state::new_token();
    let days = if local { LOCAL_SESSION_DAYS } else { SESSION_DAYS };
    {
        let now = now_ms();
        let mut list = state.sessions.write();
        list.retain(|s| s.expires > now);
        if list.len() >= MAX_SESSIONS {
            list.sort_by_key(|s| s.expires);
            let extra = list.len() + 1 - MAX_SESSIONS;
            list.drain(..extra);
        }
        list.push(Session { hash: sha256_hex(&id), expires: now + days * DAY_MS, local });
    }
    if let Err(e) = save_sessions(state) {
        crate::logln(&format!("cannot save sessions: {e:#}"));
    }
    id
}

/// Is this cookie value a live session?
pub fn session_valid(state: &AppState, cookie: &str) -> bool {
    let hash = sha256_hex(cookie);
    let now = now_ms();
    state.sessions.read().iter().any(|s| s.expires > now && same(&s.hash, &hash))
}

pub fn end_session(state: &AppState, cookie: &str) {
    let hash = sha256_hex(cookie);
    state.sessions.write().retain(|s| !same(&s.hash, &hash));
    let _ = save_sessions(state);
}

/// Every browser has to sign in again, except the desktop window and `keep` (the cookie of the one asking).
pub fn sign_out_everywhere(state: &AppState, keep: Option<&str>) -> Result<()> {
    let keep = keep.map(sha256_hex);
    state.sessions.write().retain(|s| s.local || keep.as_deref().is_some_and(|k| same(k, &s.hash)));
    save_sessions(state)
}

/// Was this session made by the desktop window's private link?
pub fn session_is_local(state: &AppState, cookie: &str) -> bool {
    let hash = sha256_hex(cookie);
    state.sessions.read().iter().any(|s| s.local && same(&s.hash, &hash))
}

/// `hyve --reset-password`: forget the password and every session; returns the new setup code.
/// Works on the files, so Hyve must not be running.
pub fn reset_password_files(root: &Path) -> Result<String> {
    let file = root.join("settings.json");
    let mut settings: serde_json::Value = match std::fs::read(&file) {
        Ok(b) => serde_json::from_slice(&b)?,
        Err(_) => bail!("no Hyve settings in {} (use --data-dir to point at the data folder)", root.display()),
    };
    let code = new_setup_code();
    settings["web_password"] = serde_json::Value::String(String::new());
    settings["web_setup_code"] = serde_json::Value::String(code.clone());
    write_json(&file, &settings)?;
    let _ = std::fs::remove_file(sessions_file(root));
    Ok(code)
}

/// Spawns the Argon2 work on a blocking thread.
pub async fn verify_async(state: &Shared, password: String) -> bool {
    let hash = state.settings.read().web_password.clone();
    // no password is that long (check_new_password): don't spend Argon2 time on a megabyte of junk
    if hash.is_empty() || password.len() > 1024 {
        return false;
    }
    tokio::task::spawn_blocking(move || verify_password(&hash, &password)).await.unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passwords_hash_and_verify() {
        let h = hash_password("correct horse").unwrap();
        assert!(h.starts_with("$argon2id$"));
        assert!(verify_password(&h, "correct horse"));
        assert!(!verify_password(&h, "correct hors"));
        assert!(!verify_password("not a hash", "x"));
        assert_ne!(h, hash_password("correct horse").unwrap(), "every hash has its own salt");
    }

    #[test]
    fn new_passwords_are_checked() {
        assert!(check_new_password("short", "short").is_err());
        assert!(check_new_password("long enough", "long enougH").is_err());
        assert!(check_new_password("long enough", "long enough").is_ok());
    }

    #[test]
    fn setup_codes_are_forgiving_to_type() {
        let c = new_setup_code();
        assert_eq!(c.len(), 9);
        assert_eq!(&c[4..5], "-");
        assert!(code_matches(&c, &c.to_lowercase().replace('-', " ")));
        assert!(!code_matches(&c, "AAAA-AAAA") || c == "AAAA-AAAA");
        assert!(!code_matches("", ""));
    }
}
