//! Credentials in the OS keychain (macOS Keychain, Windows Credential Manager, Linux Secret
//! Service). One entry per secret; the account name says whose it is (`server:<id>:key`).

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

const DEFAULT_SERVICE: &str = "com.arditqerosi.deployment";

/// Tests and development runs set `DEPLOYMENT_KEYCHAIN_SERVICE` so they never touch real entries.
fn service() -> String {
    std::env::var("DEPLOYMENT_KEYCHAIN_SERVICE").unwrap_or_else(|_| DEFAULT_SERVICE.to_string())
}

fn entry(account: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(&service(), account).map_err(|e| format!("Keychain unavailable: {e}"))
}

/// What this run has already read or written, by account (`None` = no such entry).
///
/// The OS may ask the person to approve each read of an entry (macOS does, for a build it has
/// not seen before). Screens ask "is there a key for this server?" on every load, so without
/// this the person is asked again and again; with it, once per entry per run.
/// The cost: a secret that was used stays in this process's memory until the app closes.
fn cache() -> &'static Mutex<HashMap<String, Option<Vec<u8>>>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Option<Vec<u8>>>>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

fn remember(account: &str, value: Option<Vec<u8>>) {
    if let Ok(mut cache) = cache().lock() {
        cache.insert(account.to_string(), value);
    }
}

pub fn set(account: &str, value: &[u8]) -> Result<(), String> {
    entry(account)?
        .set_secret(value)
        .map_err(|e| format!("Could not save to the keychain: {e}"))?;
    remember(account, Some(value.to_vec()));
    Ok(())
}

pub fn get(account: &str) -> Result<Option<Vec<u8>>, String> {
    // The lock is held over the read on purpose: two screens asking for the same entry at the
    // same moment then make one read (one question to the person), not two.
    let mut cache = cache().lock().map_err(|_| "Keychain cache is unusable".to_string())?;
    if let Some(known) = cache.get(account) {
        return Ok(known.clone());
    }
    // A refused or failed read is not remembered: the next call asks again.
    let value = match entry(account)?.get_secret() {
        Ok(value) => Some(value),
        Err(keyring::Error::NoEntry) => None,
        Err(e) => return Err(format!("Could not read from the keychain: {e}")),
    };
    cache.insert(account.to_string(), value.clone());
    Ok(value)
}

pub fn get_string(account: &str) -> Result<Option<String>, String> {
    match get(account)? {
        Some(bytes) => String::from_utf8(bytes)
            .map(Some)
            .map_err(|e| format!("Keychain entry is not text: {e}")),
        None => Ok(None),
    }
}

pub fn delete(account: &str) -> Result<(), String> {
    match entry(account)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => {
            remember(account, None);
            Ok(())
        }
        Err(e) => Err(format!("Could not delete from the keychain: {e}")),
    }
}

/// True when a value written to the keychain can be read back.
pub fn available() -> bool {
    let account = "self-test";
    let ok = set(account, b"ok").is_ok() && matches!(get(account), Ok(Some(v)) if v == b"ok");
    let _ = delete(account);
    ok
}
