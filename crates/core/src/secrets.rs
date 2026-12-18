//! Secrets (the Hugging Face token, cloud provider keys) live only in the operating system's secure store.
//! Never written to files or logs.

use crate::error::{OnyxError, Result};
use std::collections::HashMap;
use std::sync::Mutex;

/// Name of the entry group in the OS secure store.
pub const SERVICE: &str = "Onyx Studio";
/// Account name of the Hugging Face token.
pub const HF_ACCOUNT: &str = "huggingface";

/// Account name for a cloud provider's key, for example `provider:openai`.
pub fn provider_account(provider: &str) -> String {
    format!("provider:{provider}")
}

/// Somewhere secrets can be kept.
pub trait SecretStore: Send + Sync {
    /// Stores a secret under `account`.
    fn set(&self, account: &str, value: &str) -> Result<()>;
    /// Reads a secret, or `None` if there is none (or the store is unavailable).
    fn get(&self, account: &str) -> Option<String>;
    /// Deletes a secret. Deleting something that is not there is fine.
    fn delete(&self, account: &str) -> Result<()>;
}

/// The operating system's secure store: Windows Credential Manager, macOS and iOS Keychain, Linux keyutils,
/// and the Android Keystore (keys encrypted by hardware-backed Keystore keys, kept in the app's private storage).
pub struct KeyringStore;

#[cfg(not(target_os = "android"))]
fn entry(account: &str) -> Result<keyring::Entry> {
    keyring::Entry::new(SERVICE, account).map_err(|e| OnyxError::SecretStore(e.to_string()))
}

#[cfg(not(target_os = "android"))]
impl SecretStore for KeyringStore {
    fn set(&self, account: &str, value: &str) -> Result<()> {
        entry(account)?
            .set_password(value)
            .map_err(|e| OnyxError::SecretStore(e.to_string()))
    }
    fn get(&self, account: &str) -> Option<String> {
        entry(account).ok()?.get_password().ok()
    }
    fn delete(&self, account: &str) -> Result<()> {
        match entry(account)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(OnyxError::SecretStore(e.to_string())),
        }
    }
}

#[cfg(target_os = "android")]
fn android_store() -> Result<&'static std::sync::Arc<android_native_keyring_store::Store>> {
    static STORE: std::sync::OnceLock<std::sync::Arc<android_native_keyring_store::Store>> =
        std::sync::OnceLock::new();
    if let Some(s) = STORE.get() {
        return Ok(s);
    }
    // Needs the application context that Tauri's Android runtime sets up before any command runs.
    let store = android_native_keyring_store::Store::new()
        .map_err(|e| OnyxError::SecretStore(e.to_string()))?;
    Ok(STORE.get_or_init(|| store))
}

#[cfg(target_os = "android")]
fn entry(account: &str) -> Result<keyring_core::Entry> {
    use keyring_core::api::CredentialStoreApi;
    android_store()?
        .build(SERVICE, account, None)
        .map_err(|e| OnyxError::SecretStore(e.to_string()))
}

#[cfg(target_os = "android")]
impl SecretStore for KeyringStore {
    fn set(&self, account: &str, value: &str) -> Result<()> {
        entry(account)?
            .set_password(value)
            .map_err(|e| OnyxError::SecretStore(e.to_string()))
    }
    fn get(&self, account: &str) -> Option<String> {
        entry(account).ok()?.get_password().ok()
    }
    fn delete(&self, account: &str) -> Result<()> {
        match entry(account)?.delete_credential() {
            Ok(()) | Err(keyring_core::Error::NoEntry) => Ok(()),
            Err(e) => Err(OnyxError::SecretStore(e.to_string())),
        }
    }
}

/// In-memory store, for tests.
#[derive(Default)]
pub struct MemoryStore(Mutex<HashMap<String, String>>);

impl SecretStore for MemoryStore {
    fn set(&self, account: &str, value: &str) -> Result<()> {
        self.0.lock().unwrap().insert(account.into(), value.into());
        Ok(())
    }
    fn get(&self, account: &str) -> Option<String> {
        self.0.lock().unwrap().get(account).cloned()
    }
    fn delete(&self, account: &str) -> Result<()> {
        self.0.lock().unwrap().remove(account);
        Ok(())
    }
}

/// The saved Hugging Face token, if any.
pub fn hf_token(store: &dyn SecretStore) -> Option<String> {
    store.get(HF_ACCOUNT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let store = MemoryStore::default();
        assert_eq!(store.get("a"), None);
        store.set("a", "hf_secret").unwrap();
        assert_eq!(store.get("a").as_deref(), Some("hf_secret"));
        store.delete("a").unwrap();
        store.delete("a").unwrap();
        assert_eq!(store.get("a"), None);
        assert_eq!(provider_account("openai"), "provider:openai");
    }
}
