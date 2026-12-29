use crate::secrets;
use serde::{Deserialize, Serialize};
use sqlx::FromRow;

/// The credentials live in the OS keychain. Their columns are only filled on a machine without
/// one, and in memory after `unlock`. They never reach the window.
#[derive(Clone, Serialize, FromRow)]
pub struct DnsProvider {
    pub id: String,
    pub name: String,
    pub provider: String,
    #[serde(skip_serializing)]
    pub api_key: String,
    #[serde(skip_serializing)]
    pub api_secret: String,
    pub created_at: String,
}

/// One keychain entry for both, so the person is asked once.
#[derive(Serialize, Deserialize)]
struct Credentials {
    api_key: String,
    api_secret: String,
}

pub fn account(provider_id: &str) -> String {
    format!("dns:{provider_id}")
}

impl DnsProvider {
    pub fn credentials_json(&self) -> Result<String, String> {
        serde_json::to_string(&Credentials {
            api_key: self.api_key.clone(),
            api_secret: self.api_secret.clone(),
        })
        .map_err(|e| e.to_string())
    }

    /// Moves the credentials to the keychain and empties them here, once they were read back.
    /// Without a working keychain they stay. Returns whether they moved.
    pub fn stash(&mut self) -> bool {
        let account = account(&self.id);
        let Ok(json) = self.credentials_json() else { return false };
        let kept = secrets::set(&account, json.as_bytes()).is_ok()
            && matches!(secrets::get(&account), Ok(Some(stored)) if stored == json.as_bytes());
        if kept {
            self.api_key.clear();
            self.api_secret.clear();
        }
        // An older entry stays: it may be the only copy until the row is saved, and `unlock` prefers the row.
        kept
    }

    /// With what the person changed. An empty field stays as it is.
    pub fn changed(mut self, change: UpdateDnsProvider) -> Self {
        let keep = |new: String, old: &mut String| {
            if !new.trim().is_empty() {
                *old = new.trim().to_string();
            }
        };
        keep(change.name, &mut self.name);
        keep(change.api_key, &mut self.api_key);
        keep(change.api_secret, &mut self.api_secret);
        self
    }

    /// Fills in the credentials.
    pub fn unlock(mut self) -> Result<Self, String> {
        if !self.api_secret.is_empty() {
            return Ok(self);
        }
        let json = secrets::get_string(&account(&self.id))?.ok_or("The provider has no saved credentials. Add it again.")?;
        let saved: Credentials = serde_json::from_str(&json).map_err(|_| "The saved credentials cannot be read")?;
        self.api_key = saved.api_key;
        self.api_secret = saved.api_secret;
        Ok(self)
    }
}

/// The window never gets the credentials, so an empty one means that it did not change.
#[derive(Deserialize)]
pub struct UpdateDnsProvider {
    pub name: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default)]
    pub api_secret: String,
}

#[derive(Deserialize)]
pub struct CreateDnsProvider {
    pub name: String,
    pub provider: String,
    /// Empty for a provider that signs in with one token.
    #[serde(default)]
    pub api_key: String,
    pub api_secret: String,
}

#[cfg(test)]
#[path = "../../tests/unit/dns/model.rs"]
mod tests;
