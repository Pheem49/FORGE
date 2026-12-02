use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{Error, ForgeError, codes};
use crate::sandbox::Sandbox;
use crate::{App, Plugin, State, impl_forge_schema};

const STORE_FILE_NAME: &str = "store.json";
const STORE_TMP_NAME: &str = "store.json.tmp";
const MAX_STORE_BYTES: usize = 16 * 1024 * 1024;
const MAX_KEY_LEN: usize = 512;

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct StoreKeyReq {
    pub key: String,
}

impl_forge_schema!(
    struct StoreKeyReq {
        key: String,
    }
);

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct StoreSetReq {
    pub key: String,
    pub value: Value,
}

impl_forge_schema!(
    struct StoreSetReq {
        key: String,
        value: Value,
    }
);

/// Seam for persisting key-value maps (`FileStoreBackend` or `MemoryStoreBackend`).
pub trait StoreBackend: Send + Sync + 'static {
    fn load(&self) -> Result<BTreeMap<String, Value>, ForgeError>;
    fn save(&self, data: &BTreeMap<String, Value>) -> Result<(), ForgeError>;
}

/// Atomic, symlink-safe JSON file backend confined via [`Sandbox`].
pub struct FileStoreBackend {
    sandbox: Sandbox,
}

impl FileStoreBackend {
    pub fn new(root_dir: impl AsRef<Path>) -> std::io::Result<Self> {
        let sandbox = Sandbox::new(root_dir)?;
        Ok(Self { sandbox })
    }

    pub fn default_store_dir(identifier: &str) -> PathBuf {
        let safe_id: String = identifier
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let base = dirs::data_local_dir().unwrap_or_else(std::env::temp_dir);
        base.join(if safe_id.is_empty() {
            "forge-app"
        } else {
            &safe_id
        })
        .join("store")
    }
}

impl StoreBackend for FileStoreBackend {
    fn load(&self) -> Result<BTreeMap<String, Value>, ForgeError> {
        let path = match self.sandbox.resolve_existing_file(STORE_FILE_NAME) {
            Ok(p) => p,
            Err(err) if err.code == "FS_NOT_FOUND" => return Ok(BTreeMap::new()),
            Err(err) => return Err(err),
        };
        let bytes = std::fs::read(&path).map_err(ForgeError::from)?;
        if bytes.len() > MAX_STORE_BYTES {
            return Err(ForgeError::internal(
                codes::IO_ERROR,
                format!("store file exceeds {MAX_STORE_BYTES} byte limit"),
            ));
        }
        serde_json::from_slice(&bytes).map_err(|e| {
            ForgeError::internal(codes::DESERIALIZE_ERROR, format!("corrupt store JSON: {e}"))
        })
    }

    fn save(&self, data: &BTreeMap<String, Value>) -> Result<(), ForgeError> {
        let bytes = serde_json::to_vec_pretty(data).map_err(|e| {
            ForgeError::internal(
                codes::SERIALIZE_ERROR,
                format!("store serialize failed: {e}"),
            )
        })?;
        if bytes.len() > MAX_STORE_BYTES {
            return Err(ForgeError::bad_request(
                codes::INVALID_PAYLOAD,
                format!("store payload exceeds {MAX_STORE_BYTES} byte safety limit"),
            ));
        }
        let tmp_path = self.sandbox.prepare_write_path(STORE_TMP_NAME)?;
        let final_path = self.sandbox.prepare_write_path(STORE_FILE_NAME)?;
        std::fs::write(&tmp_path, bytes).map_err(ForgeError::from)?;
        std::fs::rename(&tmp_path, &final_path).map_err(ForgeError::from)?;
        Ok(())
    }
}

/// Deterministic in-memory [`StoreBackend`] for `HeadlessApp` tests.
#[derive(Default)]
pub struct MemoryStoreBackend {
    data: Mutex<BTreeMap<String, Value>>,
}

impl MemoryStoreBackend {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn snapshot(&self) -> BTreeMap<String, Value> {
        self.data.lock().map(|g| g.clone()).unwrap_or_default()
    }
}

impl StoreBackend for MemoryStoreBackend {
    fn load(&self) -> Result<BTreeMap<String, Value>, ForgeError> {
        Ok(self.snapshot())
    }

    fn save(&self, data: &BTreeMap<String, Value>) -> Result<(), ForgeError> {
        if let Ok(mut g) = self.data.lock() {
            *g = data.clone();
        }
        Ok(())
    }
}

/// Shared key-value store state (`State<AppStore>`) registered by [`StorePlugin`].
#[derive(Clone)]
pub struct AppStore {
    backend: Arc<dyn StoreBackend>,
    entries: Arc<Mutex<BTreeMap<String, Value>>>,
}

impl AppStore {
    pub fn get(&self, key: &str) -> Result<Option<Value>, ForgeError> {
        validate_key(key)?;
        let guard = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard.get(key).cloned())
    }

    pub fn set(&self, key: impl Into<String>, value: Value) -> Result<(), ForgeError> {
        let key = key.into();
        validate_key(&key)?;
        let mut guard = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        guard.insert(key, value);
        self.backend.save(&guard)
    }

    pub fn delete(&self, key: &str) -> Result<bool, ForgeError> {
        validate_key(key)?;
        let mut guard = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let existed = guard.remove(key).is_some();
        if existed {
            self.backend.save(&guard)?;
        }
        Ok(existed)
    }

    pub fn has(&self, key: &str) -> Result<bool, ForgeError> {
        validate_key(key)?;
        let guard = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard.contains_key(key))
    }

    pub fn keys(&self) -> Vec<String> {
        self.entries
            .lock()
            .map(|g| g.keys().cloned().collect())
            .unwrap_or_default()
    }

    pub fn clear(&self) -> Result<(), ForgeError> {
        let mut guard = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        guard.clear();
        self.backend.save(&guard)
    }

    pub fn flush(&self) -> Result<(), ForgeError> {
        let guard = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        self.backend.save(&guard)
    }
}

fn validate_key(key: &str) -> Result<(), ForgeError> {
    if key.trim().is_empty() || key.len() > MAX_KEY_LEN || key.contains('\0') {
        return Err(ForgeError::bad_request(
            codes::INVALID_PAYLOAD,
            format!("store key must be 1..={MAX_KEY_LEN} non-empty chars without null bytes"),
        ));
    }
    Ok(())
}

/// Atomic key-value persistence plugin (`store.get`, `store.set`, `store.delete`, `store.has`, `store.keys`, `store.clear`).
#[derive(Default)]
pub struct StorePlugin {
    backend: Option<Arc<dyn StoreBackend>>,
    explicit_dir: Option<PathBuf>,
}

impl StorePlugin {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_backend(backend: Arc<dyn StoreBackend>) -> Self {
        Self {
            backend: Some(backend),
            explicit_dir: None,
        }
    }

    pub fn with_dir(dir: impl Into<PathBuf>) -> Self {
        Self {
            backend: None,
            explicit_dir: Some(dir.into()),
        }
    }
}

impl Plugin for StorePlugin {
    fn apply(self, app: App) -> App {
        let custom_backend = self.backend;
        let explicit_dir = self.explicit_dir;

        app.setup(move |ctx| {
            let backend: Arc<dyn StoreBackend> = if let Some(b) = custom_backend {
                b
            } else {
                let dir = explicit_dir.unwrap_or_else(|| {
                    FileStoreBackend::default_store_dir(&ctx.config().app.identifier)
                });
                let fb = FileStoreBackend::new(&dir).map_err(|e| {
                    Error::SetupFailed(format!(
                        "failed to initialize store directory '{}': {e}",
                        dir.display()
                    ))
                })?;
                Arc::new(fb)
            };

            let initial = backend
                .load()
                .map_err(|e| Error::SetupFailed(format!("failed to load store: {}", e.message)))?;
            let store = AppStore {
                backend,
                entries: Arc::new(Mutex::new(initial)),
            };
            let flush_store = store.clone();
            ctx.on_exit(move |_| {
                let _ = flush_store.flush();
            });
            ctx.insert_state(store);
            Ok(())
        })
        .command_typed("store.get", cmd_store_get)
        .command_typed("store.set", cmd_store_set)
        .command_typed("store.delete", cmd_store_delete)
        .command_typed("store.has", cmd_store_has)
        .command_typed("store.keys", cmd_store_keys)
        .command_typed("store.clear", cmd_store_clear)
    }
}

async fn cmd_store_get(
    store: State<AppStore>,
    req: StoreKeyReq,
) -> Result<Option<Value>, ForgeError> {
    store.get(&req.key)
}

async fn cmd_store_set(store: State<AppStore>, req: StoreSetReq) -> Result<(), ForgeError> {
    store.set(req.key, req.value)
}

async fn cmd_store_delete(store: State<AppStore>, req: StoreKeyReq) -> Result<bool, ForgeError> {
    store.delete(&req.key)
}

async fn cmd_store_has(store: State<AppStore>, req: StoreKeyReq) -> Result<bool, ForgeError> {
    store.has(&req.key)
}

async fn cmd_store_keys(store: State<AppStore>) -> Result<Vec<String>, ForgeError> {
    Ok(store.keys())
}

async fn cmd_store_clear(store: State<AppStore>) -> Result<(), ForgeError> {
    store.clear()
}
