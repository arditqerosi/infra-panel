//! Credentials in the OS keychain (macOS Keychain, Windows Credential Manager, Linux Secret
//! Service). The account name of a secret says whose it is (`server:<id>:key`).
//!
//! macOS asks the person about each entry on its own, and again for every new build of the app.
//! There all secrets share one entry, so that is one question. The other systems do not ask per
//! entry, and Windows allows only 2.5 KB in one: there each secret has its own.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, MutexGuard, OnceLock};

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;

#[cfg(not(test))]
const DEFAULT_SERVICE: &str = "com.arditqerosi.deployment";
/// A test that names no service must not find the real entries.
#[cfg(test)]
const DEFAULT_SERVICE: &str = "deployment-test";

/// The account name of the entry that holds all secrets.
const SHARED: &str = "all-secrets";

/// Development runs, and the tests of the keychain itself, set `DEPLOYMENT_KEYCHAIN_SERVICE` so they never touch real entries.
fn service() -> String {
    std::env::var("DEPLOYMENT_KEYCHAIN_SERVICE").unwrap_or_else(|_| DEFAULT_SERVICE.to_string())
}

trait Entries {
    fn read(&self, account: &str) -> Result<Option<Vec<u8>>, String>;
    fn write(&self, account: &str, value: &[u8]) -> Result<(), String>;
    fn remove(&self, account: &str) -> Result<(), String>;
}

#[derive(Default)]
struct Keychain;

/// Where `get`, `set` and `delete` keep secrets. In tests that is memory: macOS takes a test for
/// another program and asks the person for each entry it reads.
#[cfg(not(test))]
type Place = Keychain;
#[cfg(test)]
type Place = tests::Memory;

impl Keychain {
    fn entry(account: &str) -> Result<keyring::Entry, String> {
        keyring::Entry::new(&service(), account).map_err(|e| format!("Keychain unavailable: {e}"))
    }

    /// The entry itself, without its secret: finding it that way never asks the person.
    #[cfg(target_os = "macos")]
    fn item(account: &str) -> Result<Option<security_framework::os::macos::keychain_item::SecKeychainItem>, String> {
        use security_framework::item::{ItemClass, ItemSearchOptions, Reference, SearchResult};
        const NOT_FOUND: i32 = -25300;
        let found = ItemSearchOptions::new().class(ItemClass::generic_password()).service(&service()).account(account).load_refs(true).search();
        match found {
            Ok(items) => Ok(items.into_iter().find_map(|item| match item {
                SearchResult::Ref(Reference::KeychainItem(item)) => Some(item),
                _ => None,
            })),
            Err(e) if e.code() == NOT_FOUND => Ok(None),
            Err(e) => Err(format!("Could not look in the keychain: {e}")),
        }
    }
}

impl Entries for Keychain {
    fn read(&self, account: &str) -> Result<Option<Vec<u8>>, String> {
        match Self::entry(account)?.get_secret() {
            Ok(value) => Ok(Some(value)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(format!("Could not read from the keychain: {e}")),
        }
    }

    fn write(&self, account: &str, value: &[u8]) -> Result<(), String> {
        // keyring reads an entry before it replaces it, and that read is one more question.
        #[cfg(target_os = "macos")]
        if let Some(mut item) = Self::item(account)? {
            return item.set_password(value).map_err(|e| format!("Could not save to the keychain: {e}"));
        }
        Self::entry(account)?
            .set_secret(value)
            .map_err(|e| format!("Could not save to the keychain: {e}"))
    }

    /// keyring cannot delete what another build of the app made (macOS error -25244), and every
    /// update is another build.
    #[cfg(target_os = "macos")]
    fn remove(&self, account: &str) -> Result<(), String> {
        let Some(item) = Self::item(account)? else { return Ok(()) };
        // It does not say whether it worked.
        item.delete();
        match Self::item(account)? {
            None => Ok(()),
            Some(_) => Err("Could not delete from the keychain".to_string()),
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn remove(&self, account: &str) -> Result<(), String> {
        match Self::entry(account)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(format!("Could not delete from the keychain: {e}")),
        }
    }
}

/// Account name to secret (base64).
type Shared = BTreeMap<String, String>;

/// Remembers what this run has already read or written, so that no entry is read twice.
/// The cost: secrets stay in this process's memory until the app closes.
struct Store<E> {
    entries: E,
    one_entry: bool,
    /// The shared entry, once it was read.
    shared: Option<Shared>,
    /// Secrets with an entry of their own (`None` = no such entry).
    single: HashMap<String, Option<Vec<u8>>>,
}

impl<E: Entries> Store<E> {
    fn new(entries: E, one_entry: bool) -> Self {
        Self { entries, one_entry, shared: None, single: HashMap::new() }
    }

    /// A refused or unreadable entry is an error and never an empty one: the next write would
    /// replace all secrets with a single one.
    fn shared(&mut self) -> Result<&Shared, String> {
        if self.shared.is_none() {
            let read = match self.entries.read(SHARED)? {
                Some(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("The keychain entry of the app is damaged: {e}"))?,
                None => Shared::new(),
            };
            // What was read back here is safe, so older entries of the same secrets can go.
            for account in read.keys() {
                let _ = self.entries.remove(account);
            }
            self.shared = Some(read);
        }
        Ok(self.shared.get_or_insert_default())
    }

    fn save_shared(&mut self, new: Shared) -> Result<(), String> {
        let bytes = serde_json::to_vec(&new).map_err(|e| e.to_string())?;
        self.entries.write(SHARED, &bytes)?;
        self.shared = Some(new);
        Ok(())
    }

    fn put_shared(&mut self, account: &str, value: &[u8]) -> Result<(), String> {
        let mut new = self.shared()?.clone();
        new.insert(account.to_string(), BASE64.encode(value));
        self.save_shared(new)
    }

    fn get(&mut self, account: &str) -> Result<Option<Vec<u8>>, String> {
        if self.one_entry {
            if let Some(text) = self.shared()?.get(account) {
                return BASE64.decode(text).map(Some).map_err(|e| format!("The keychain entry of the app is damaged: {e}"));
            }
        }
        if let Some(known) = self.single.get(account) {
            return Ok(known.clone());
        }
        // A refused or failed read is not remembered: the next call asks again.
        let value = self.entries.read(account)?;
        self.single.insert(account.to_string(), value.clone());
        if let (true, Some(value)) = (self.one_entry, &value) {
            // Versions up to 0.4.0 kept every secret in its own entry. That entry stays until the
            // next start has read the shared one: reading it back now would ask once more.
            let _ = self.put_shared(account, value);
        }
        Ok(value)
    }

    fn set(&mut self, account: &str, value: &[u8]) -> Result<(), String> {
        if !self.one_entry {
            self.entries.write(account, value)?;
            self.single.insert(account.to_string(), Some(value.to_vec()));
            return Ok(());
        }
        self.put_shared(account, value)?;
        // An older entry of its own is outdated now. If it stays, the shared one still wins.
        let _ = self.entries.remove(account);
        self.single.insert(account.to_string(), None);
        Ok(())
    }

    fn delete(&mut self, account: &str) -> Result<(), String> {
        // Its own entry first: left behind, it would bring the secret back.
        self.entries.remove(account)?;
        self.single.insert(account.to_string(), None);
        if self.one_entry && self.shared()?.contains_key(account) {
            let mut new = self.shared()?.clone();
            new.remove(account);
            self.save_shared(new)?;
        }
        Ok(())
    }
}

/// The lock is held over the read on purpose: two screens asking at the same moment then make
/// one read (one question to the person), not two.
fn store() -> Result<MutexGuard<'static, Store<Place>>, String> {
    static STORE: OnceLock<Mutex<Store<Place>>> = OnceLock::new();
    STORE
        .get_or_init(|| Mutex::new(Store::new(Place::default(), cfg!(target_os = "macos"))))
        .lock()
        .map_err(|_| "Keychain cache is unusable".to_string())
}

pub fn set(account: &str, value: &[u8]) -> Result<(), String> {
    store()?.set(account, value)
}

pub fn get(account: &str) -> Result<Option<Vec<u8>>, String> {
    store()?.get(account)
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
    store()?.delete(account)
}

/// True when a value written to the keychain can be read back. Uses an entry of its own, so it
/// never asks for the secrets.
pub fn available() -> bool {
    let account = "self-test";
    // One at a time: a second test would delete the entry of the first.
    let Ok(_one) = store() else { return false };
    let ok = Keychain.write(account, b"ok").is_ok() && matches!(Keychain.read(account), Ok(Some(v)) if v == b"ok");
    let _ = Keychain.remove(account);
    ok
}

#[cfg(test)]
#[path = "../tests/unit/secrets.rs"]
mod tests;

#[cfg(test)]
#[path = "../tests/feature/secrets.rs"]
mod feature_tests;
