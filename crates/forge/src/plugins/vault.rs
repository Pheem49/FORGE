use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::config::AppConfig;
use crate::error::{ForgeError, codes};
use crate::impl_forge_schema;
use crate::{App, Plugin, State};

const MAX_VAULT_KEY_LEN: usize = 256;

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct VaultKeyReq {
    pub key: String,
}

impl_forge_schema!(
    struct VaultKeyReq {
        key: String,
    }
);

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct VaultSetReq {
    pub key: String,
    pub value: String,
}

impl_forge_schema!(
    struct VaultSetReq {
        key: String,
        value: String,
    }
);

/// Seam for platform credential storage (`macOS Keychain`, `Windows Credential Manager`,
/// `Linux Secret Service / D-Bus`, or [`MemoryVaultStore`] in headless tests).
pub trait VaultStore: Send + Sync + 'static {
    fn get(&self, service: &str, key: &str) -> Result<Option<String>, ForgeError>;
    fn set(&self, service: &str, key: &str, value: &str) -> Result<(), ForgeError>;
    fn delete(&self, service: &str, key: &str) -> Result<bool, ForgeError>;
}

/// Default OS keychain backend powered by `keyring` (pure-Rust crypto + native OS credential stores).
#[derive(Default, Clone, Copy)]
pub struct OsKeyringStore;

impl OsKeyringStore {
    fn entry(service: &str, key: &str) -> Result<keyring::Entry, ForgeError> {
        keyring::Entry::new(service, key).map_err(|e| {
            ForgeError::internal(codes::IO_ERROR, format!("keychain entry init failed: {e}"))
        })
    }
}

impl VaultStore for OsKeyringStore {
    fn get(&self, service: &str, key: &str) -> Result<Option<String>, ForgeError> {
        let entry = Self::entry(service, key)?;
        match entry.get_password() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(ForgeError::internal(
                codes::IO_ERROR,
                format!("keychain get failed: {err}"),
            )),
        }
    }

    fn set(&self, service: &str, key: &str, value: &str) -> Result<(), ForgeError> {
        let entry = Self::entry(service, key)?;
        entry.set_password(value).map_err(|err| {
            ForgeError::internal(codes::IO_ERROR, format!("keychain set failed: {err}"))
        })
    }

    fn delete(&self, service: &str, key: &str) -> Result<bool, ForgeError> {
        let entry = Self::entry(service, key)?;
        match entry.delete_credential() {
            Ok(()) => Ok(true),
            Err(keyring::Error::NoEntry) => Ok(false),
            Err(err) => Err(ForgeError::internal(
                codes::IO_ERROR,
                format!("keychain delete failed: {err}"),
            )),
        }
    }
}

type VaultMap = BTreeMap<(String, String), String>;

/// Deterministic in-memory [`VaultStore`] for `App::headless()` tests and CI environments
/// without an active D-Bus Secret Service / OS Keychain session.
#[derive(Clone, Default)]
pub struct MemoryVaultStore {
    entries: Arc<Mutex<VaultMap>>,
}

impl MemoryVaultStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, VaultMap>, ForgeError> {
        self.entries
            .lock()
            .map_err(|_| ForgeError::internal(codes::APP_ERROR, "vault store poisoned"))
    }
}

impl VaultStore for MemoryVaultStore {
    fn get(&self, service: &str, key: &str) -> Result<Option<String>, ForgeError> {
        Ok(self
            .lock()?
            .get(&(service.to_string(), key.to_string()))
            .cloned())
    }

    fn set(&self, service: &str, key: &str, value: &str) -> Result<(), ForgeError> {
        self.lock()?
            .insert((service.to_string(), key.to_string()), value.to_string());
        Ok(())
    }

    fn delete(&self, service: &str, key: &str) -> Result<bool, ForgeError> {
        Ok(self
            .lock()?
            .remove(&(service.to_string(), key.to_string()))
            .is_some())
    }
}

struct VaultState {
    store: Arc<dyn VaultStore>,
}

/// Native OS Keychain / Credential Manager plugin (`vault.get`, `vault.set`, `vault.delete`),
/// scoping credentials automatically under `[app].identifier`.
pub struct VaultPlugin {
    store: Arc<dyn VaultStore>,
}

impl Default for VaultPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl VaultPlugin {
    pub fn new() -> Self {
        Self {
            store: Arc::new(OsKeyringStore),
        }
    }

    pub fn with_store(mut self, store: impl VaultStore) -> Self {
        self.store = Arc::new(store);
        self
    }
}

impl Plugin for VaultPlugin {
    fn apply(self, app: App) -> App {
        let store = self.store;
        app.setup(move |ctx| {
            let resolver_store = Arc::clone(&store);
            ctx.insert_state(crate::plugins::VaultSecretResolver::new(
                move |service, key| resolver_store.get(service, key),
            ));
            ctx.insert_state(VaultState { store });
            Ok(())
        })
        .command_typed("vault.get", vault_get)
        .command_typed("vault.set", vault_set)
        .command_typed("vault.delete", vault_delete)
    }
}

fn validate_vault_key(raw: &str) -> Result<String, ForgeError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ForgeError::bad_request(
            codes::INVALID_PAYLOAD,
            "vault key must not be empty",
        ));
    }
    if raw.contains('\0') {
        return Err(ForgeError::bad_request(
            codes::INVALID_PAYLOAD,
            "vault key must not contain null bytes",
        ));
    }
    if trimmed.len() > MAX_VAULT_KEY_LEN {
        return Err(ForgeError::bad_request(
            codes::INVALID_PAYLOAD,
            format!("vault key exceeds maximum length ({MAX_VAULT_KEY_LEN} bytes)"),
        ));
    }
    Ok(trimmed.to_string())
}

async fn vault_get(
    cfg: AppConfig,
    state: State<VaultState>,
    req: VaultKeyReq,
) -> Result<Option<String>, ForgeError> {
    let key = validate_vault_key(&req.key)?;
    let service = cfg.app.identifier.clone();
    let store = Arc::clone(&state.store);
    tokio::task::spawn_blocking(move || store.get(&service, &key))
        .await
        .map_err(|e| ForgeError::internal(codes::APP_ERROR, format!("vault task failed: {e}")))?
}

async fn vault_set(
    cfg: AppConfig,
    state: State<VaultState>,
    req: VaultSetReq,
) -> Result<(), ForgeError> {
    let key = validate_vault_key(&req.key)?;
    if req.value.contains('\0') {
        return Err(ForgeError::bad_request(
            codes::INVALID_PAYLOAD,
            "vault secret value must not contain null bytes",
        ));
    }
    let service = cfg.app.identifier.clone();
    let value = req.value;
    let store = Arc::clone(&state.store);
    tokio::task::spawn_blocking(move || store.set(&service, &key, &value))
        .await
        .map_err(|e| ForgeError::internal(codes::APP_ERROR, format!("vault task failed: {e}")))?
}

async fn vault_delete(
    cfg: AppConfig,
    state: State<VaultState>,
    req: VaultKeyReq,
) -> Result<bool, ForgeError> {
    let key = validate_vault_key(&req.key)?;
    let service = cfg.app.identifier.clone();
    let store = Arc::clone(&state.store);
    tokio::task::spawn_blocking(move || store.delete(&service, &key))
        .await
        .map_err(|e| ForgeError::internal(codes::APP_ERROR, format!("vault task failed: {e}")))?
}
