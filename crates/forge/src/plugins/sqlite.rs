use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
use rusqlite::types::{Value as SqliteValue, ValueRef};
use rusqlite::{Connection, params_from_iter};
use serde::{Deserialize, Serialize};
use serde_json::{Number as JsonNumber, Value};

use crate::error::{Error, ForgeError, codes};
use crate::sandbox::Sandbox;
use crate::schema::TsSchema;
use crate::{App, Plugin, State, impl_forge_schema};

const MAX_QUERY_ROWS: usize = 10_000;
const MAX_TRANSACTION_STATEMENTS: usize = 500;
const MAX_VECTOR_LIMIT: usize = 1_000;
const DEFAULT_VECTOR_LIMIT: usize = 10;
const RRF_K: f32 = 60.0;

/// Parameter value bound safely to a parameterized SQLite statement (never interpolated into SQL).
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(untagged)]
pub enum SqlParam {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(String),
    Blob(Vec<u8>),
}

impl SqlParam {
    fn to_sqlite(&self) -> SqliteValue {
        match self {
            Self::Null => SqliteValue::Null,
            Self::Bool(b) => SqliteValue::Integer(i64::from(*b)),
            Self::Int(i) => SqliteValue::Integer(*i),
            Self::Float(f) => SqliteValue::Real(*f),
            Self::Text(s) => SqliteValue::Text(s.clone()),
            Self::Blob(b) => SqliteValue::Blob(b.clone()),
        }
    }
}

impl From<bool> for SqlParam {
    fn from(v: bool) -> Self {
        Self::Bool(v)
    }
}

impl From<i64> for SqlParam {
    fn from(v: i64) -> Self {
        Self::Int(v)
    }
}

impl From<i32> for SqlParam {
    fn from(v: i32) -> Self {
        Self::Int(i64::from(v))
    }
}

impl From<f64> for SqlParam {
    fn from(v: f64) -> Self {
        Self::Float(v)
    }
}

impl From<String> for SqlParam {
    fn from(v: String) -> Self {
        Self::Text(v)
    }
}

impl From<&str> for SqlParam {
    fn from(v: &str) -> Self {
        Self::Text(v.to_string())
    }
}

impl From<Vec<u8>> for SqlParam {
    fn from(v: Vec<u8>) -> Self {
        Self::Blob(v)
    }
}

impl TsSchema for SqlParam {
    fn ts_type() -> String {
        "SqlParam".to_string()
    }

    fn register_defs(defs: &mut BTreeMap<String, String>) {
        defs.entry("SqlParam".to_string()).or_insert_with(|| {
            "export type SqlParam = null | boolean | number | string | number[];".to_string()
        });
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SqlQueryReq {
    pub sql: String,
    #[serde(default)]
    pub params: Vec<SqlParam>,
}

impl_forge_schema!(struct SqlQueryReq {
    sql: String,
    params?: Vec<SqlParam>,
});

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct SqlQueryRes {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Value>>,
}

impl_forge_schema!(
    struct SqlQueryRes {
        columns: Vec<String>,
        rows: Vec<Vec<Value>>,
    }
);

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SqlExecuteReq {
    pub sql: String,
    #[serde(default)]
    pub params: Vec<SqlParam>,
}

impl_forge_schema!(struct SqlExecuteReq {
    sql: String,
    params?: Vec<SqlParam>,
});

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct SqlExecuteRes {
    pub rows_affected: u64,
    pub last_insert_rowid: i64,
}

impl_forge_schema!(
    struct SqlExecuteRes {
        rows_affected: u64,
        last_insert_rowid: i64,
    }
);

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SqlStatement {
    pub sql: String,
    #[serde(default)]
    pub params: Vec<SqlParam>,
}

impl_forge_schema!(struct SqlStatement {
    sql: String,
    params?: Vec<SqlParam>,
});

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SqlTransactionReq {
    pub statements: Vec<SqlStatement>,
}

impl_forge_schema!(
    struct SqlTransactionReq {
        statements: Vec<SqlStatement>,
    }
);

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct SqlTransactionRes {
    pub results: Vec<SqlExecuteRes>,
}

impl_forge_schema!(
    struct SqlTransactionRes {
        results: Vec<SqlExecuteRes>,
    }
);

/// Request payload for `sqlite.vector_search` supporting pure vector similarity,
/// pure FTS5 keyword search, or hybrid Reciprocal Rank Fusion (RRF).
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct VectorSearchReq {
    pub table: String,
    #[serde(default)]
    pub id_column: Option<String>,
    #[serde(default)]
    pub embedding_column: Option<String>,
    #[serde(default)]
    pub content_column: Option<String>,
    #[serde(default)]
    pub query_embedding: Vec<f32>,
    #[serde(default)]
    pub fts_table: Option<String>,
    #[serde(default)]
    pub fts_id_column: Option<String>,
    #[serde(default)]
    pub fts_query: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default)]
    pub min_score: Option<f32>,
}

impl_forge_schema!(struct VectorSearchReq {
    table: String,
    id_column?: String,
    embedding_column?: String,
    content_column?: String,
    query_embedding?: Vec<f32>,
    fts_table?: String,
    fts_id_column?: String,
    fts_query?: String,
    limit?: usize,
    min_score?: f32,
});

/// Single ranked hit returned by `sqlite.vector_search`.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct VectorSearchHit {
    pub id: Value,
    pub score: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vector_score: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fts_rank: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
}

impl_forge_schema!(struct VectorSearchHit {
    id: Value,
    score: f32,
    vector_score?: f32,
    fts_rank?: u32,
    content?: String,
});

/// Encodes a slice of `f32` embedding components into compact little-endian bytes for SQLite `BLOB` storage.
pub fn encode_f32_embedding(embedding: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(embedding.len() * 4);
    for &v in embedding {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

/// Decodes a little-endian `f32` `BLOB` back into a `Vec<f32>`.
pub fn decode_f32_embedding(bytes: &[u8]) -> Result<Vec<f32>, ForgeError> {
    let (chunks, remainder) = bytes.as_chunks::<4>();
    if !remainder.is_empty() {
        return Err(ForgeError::bad_request(
            codes::INVALID_PAYLOAD,
            format!(
                "invalid f32 embedding BLOB length ({} bytes; expected a multiple of 4)",
                bytes.len()
            ),
        ));
    }
    let mut out = Vec::with_capacity(chunks.len());
    for &chunk in chunks {
        out.push(f32::from_le_bytes(chunk));
    }
    Ok(out)
}

/// Computes deterministic cosine similarity in `[-1.0, 1.0]` between two equal-length vectors.
/// Returns `0.0` if lengths differ, either vector is empty, or either vector has zero norm.
pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    if a.is_empty() || a.len() != b.len() {
        return 0.0;
    }
    let mut dot = 0.0f64;
    let mut norm_a = 0.0f64;
    let mut norm_b = 0.0f64;
    for (&x, &y) in a.iter().zip(b.iter()) {
        if !x.is_finite() || !y.is_finite() {
            return 0.0;
        }
        let xf = f64::from(x);
        let yf = f64::from(y);
        dot += xf * yf;
        norm_a += xf * xf;
        norm_b += yf * yf;
    }
    let denom = norm_a.sqrt() * norm_b.sqrt();
    if denom == 0.0 || !denom.is_finite() {
        return 0.0;
    }
    (dot / denom).clamp(-1.0, 1.0) as f32
}

/// Declarative SQLite schema migration applied atomically in ascending version order during `App::setup`.
#[derive(Debug, Clone)]
pub struct SqliteMigration {
    pub version: u32,
    pub sql: String,
}

enum SqliteTarget {
    AppData { filename: String },
    InDir { dir: PathBuf, filename: String },
    InMemory,
}

/// Shared handle (`State<AppDb>`) registered by [`SqlitePlugin`] for direct Rust-side queries
/// and transactions without IPC serialization overhead.
#[derive(Clone)]
pub struct AppDb {
    conn: Arc<Mutex<Connection>>,
    path: Option<PathBuf>,
}

impl AppDb {
    /// Returns the canonical filesystem path of the SQLite database, or `None` for in-memory DBs.
    pub fn path(&self) -> Option<&std::path::Path> {
        self.path.as_deref()
    }

    /// Runs a read-only SQL query safely on `tokio::task::spawn_blocking`.
    pub async fn query(
        &self,
        sql: impl Into<String>,
        params: Vec<SqlParam>,
    ) -> Result<SqlQueryRes, ForgeError> {
        let conn = Arc::clone(&self.conn);
        let sql = sql.into();
        tokio::task::spawn_blocking(move || run_query(&conn, &sql, &params))
            .await
            .map_err(|e| {
                ForgeError::internal(codes::APP_ERROR, format!("sqlite task failed: {e}"))
            })?
    }

    /// Runs a parameterized write statement safely on `tokio::task::spawn_blocking`.
    pub async fn execute(
        &self,
        sql: impl Into<String>,
        params: Vec<SqlParam>,
    ) -> Result<SqlExecuteRes, ForgeError> {
        let conn = Arc::clone(&self.conn);
        let sql = sql.into();
        tokio::task::spawn_blocking(move || run_execute(&conn, &sql, &params))
            .await
            .map_err(|e| {
                ForgeError::internal(codes::APP_ERROR, format!("sqlite task failed: {e}"))
            })?
    }

    /// Runs a batch of statements atomically inside an IMMEDIATE SQLite transaction.
    pub async fn transaction(
        &self,
        statements: Vec<SqlStatement>,
    ) -> Result<SqlTransactionRes, ForgeError> {
        let conn = Arc::clone(&self.conn);
        tokio::task::spawn_blocking(move || run_transaction(&conn, &statements))
            .await
            .map_err(|e| {
                ForgeError::internal(codes::APP_ERROR, format!("sqlite task failed: {e}"))
            })?
    }

    /// Runs a vector similarity, FTS5, or hybrid RRF search on `tokio::task::spawn_blocking`.
    pub async fn vector_search(
        &self,
        req: VectorSearchReq,
    ) -> Result<Vec<VectorSearchHit>, ForgeError> {
        let conn = Arc::clone(&self.conn);
        tokio::task::spawn_blocking(move || run_vector_search(&conn, &req))
            .await
            .map_err(|e| {
                ForgeError::internal(codes::APP_ERROR, format!("sqlite task failed: {e}"))
            })?
    }

    /// Executes a custom closure with direct mutable access to the underlying `rusqlite::Connection`
    /// on `tokio::task::spawn_blocking`.
    pub async fn with_conn<F, R>(&self, f: F) -> Result<R, ForgeError>
    where
        F: FnOnce(&mut Connection) -> Result<R, ForgeError> + Send + 'static,
        R: Send + 'static,
    {
        let conn = Arc::clone(&self.conn);
        tokio::task::spawn_blocking(move || {
            let mut guard = conn.lock().map_err(|_| {
                ForgeError::internal(codes::APP_ERROR, "sqlite connection poisoned")
            })?;
            f(&mut guard)
        })
        .await
        .map_err(|e| ForgeError::internal(codes::APP_ERROR, format!("sqlite task failed: {e}")))?
    }
}

/// Sandboxed, bundled SQLite plugin with WAL mode, versioned Rust migrations, SQLite authorizer
/// confinement, FTS5 full-text search, and pure-Rust hybrid vector similarity search.
///
/// Registers `State<AppDb>` and typed IPC commands:
/// - `sqlite.query` (read-only enforced via `Statement::readonly()`)
/// - `sqlite.execute` (parameterized writes)
/// - `sqlite.transaction` (atomic multi-statement batch)
/// - `sqlite.vector_search` (cosine similarity + optional FTS5 BM25 Reciprocal Rank Fusion)
pub struct SqlitePlugin {
    target: SqliteTarget,
    migrations: Vec<SqliteMigration>,
}

impl SqlitePlugin {
    /// Opens or creates `db_filename` confined strictly inside the app's sandboxed data directory.
    pub fn new(db_filename: impl Into<String>) -> Self {
        Self {
            target: SqliteTarget::AppData {
                filename: db_filename.into(),
            },
            migrations: Vec::new(),
        }
    }

    /// Opens or creates `db_filename` confined strictly inside an explicit sandbox root directory.
    pub fn in_dir(dir: impl Into<PathBuf>, db_filename: impl Into<String>) -> Self {
        Self {
            target: SqliteTarget::InDir {
                dir: dir.into(),
                filename: db_filename.into(),
            },
            migrations: Vec::new(),
        }
    }

    /// Creates an isolated in-memory SQLite database (with full FTS5, migrations, and authorizer)
    /// ideal for sub-millisecond `App::headless()` / `App::test_harness()` tests.
    pub fn in_memory() -> Self {
        Self {
            target: SqliteTarget::InMemory,
            migrations: Vec::new(),
        }
    }

    /// Registers a declarative schema migration (`version >= 1`). Applied atomically in ascending
    /// version order during `App::setup` before any window opens.
    pub fn migration(mut self, version: u32, sql: impl Into<String>) -> Self {
        self.migrations.push(SqliteMigration {
            version,
            sql: sql.into(),
        });
        self
    }

    /// Returns the default per-app SQLite data directory for a given `[app].identifier`.
    pub fn default_sqlite_dir(identifier: &str) -> PathBuf {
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
        .join("db")
    }
}

impl Plugin for SqlitePlugin {
    fn apply(self, app: App) -> App {
        let target = self.target;
        let migrations = self.migrations;

        app.setup(move |ctx| {
            let (mut conn, path) = match target {
                SqliteTarget::InMemory => {
                    let conn = Connection::open_in_memory().map_err(|e| {
                        Error::SetupFailed(format!("sqlite in-memory open failed: {e}"))
                    })?;
                    (conn, None)
                }
                SqliteTarget::AppData { filename } => {
                    let dir = SqlitePlugin::default_sqlite_dir(&ctx.config().app.identifier);
                    open_sandboxed_sqlite(&dir, &filename)?
                }
                SqliteTarget::InDir { dir, filename } => open_sandboxed_sqlite(&dir, &filename)?,
            };

            configure_connection(&conn, path.is_some())?;
            apply_migrations(&mut conn, migrations)?;
            install_authorizer(&conn);

            ctx.insert_state(AppDb {
                conn: Arc::new(Mutex::new(conn)),
                path,
            });
            Ok(())
        })
        .command_typed("sqlite.query", cmd_sqlite_query)
        .command_typed("sqlite.execute", cmd_sqlite_execute)
        .command_typed("sqlite.transaction", cmd_sqlite_transaction)
        .command_typed("sqlite.vector_search", cmd_sqlite_vector_search)
    }
}

fn open_sandboxed_sqlite(
    dir: &std::path::Path,
    filename: &str,
) -> Result<(Connection, Option<PathBuf>), Error> {
    let sandbox = Sandbox::new(dir)
        .map_err(|e| Error::SetupFailed(format!("sqlite dir setup failed: {e}")))?;
    let resolved = sandbox
        .prepare_write_path(filename)
        .map_err(|e| Error::SetupFailed(format!("invalid sqlite database path: {}", e.message)))?;
    let conn = Connection::open(&resolved)
        .map_err(|e| Error::SetupFailed(format!("sqlite open failed: {e}")))?;
    Ok((conn, Some(resolved)))
}

fn configure_connection(conn: &Connection, file_backed: bool) -> Result<(), Error> {
    conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;")
        .map_err(|e| Error::SetupFailed(format!("sqlite pragma setup failed: {e}")))?;
    if file_backed {
        conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;")
            .map_err(|e| Error::SetupFailed(format!("sqlite WAL pragma failed: {e}")))?;
    }
    Ok(())
}

fn apply_migrations(
    conn: &mut Connection,
    mut migrations: Vec<SqliteMigration>,
) -> Result<(), Error> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS _forge_migrations (
            version INTEGER PRIMARY KEY NOT NULL,
            applied_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
        );",
    )
    .map_err(|e| Error::SetupFailed(format!("sqlite migrations table setup failed: {e}")))?;

    migrations.sort_by_key(|m| m.version);
    for pair in migrations.windows(2) {
        if pair[0].version == pair[1].version {
            return Err(Error::SetupFailed(format!(
                "duplicate sqlite migration version {}",
                pair[0].version
            )));
        }
    }
    for m in &migrations {
        if m.version == 0 {
            return Err(Error::SetupFailed(
                "sqlite migration version must be >= 1".to_string(),
            ));
        }
    }

    let mut applied = std::collections::BTreeSet::new();
    {
        let mut stmt = conn
            .prepare("SELECT version FROM _forge_migrations")
            .map_err(|e| Error::SetupFailed(format!("failed to read sqlite migrations: {e}")))?;
        let rows = stmt
            .query_map([], |row| row.get::<_, u32>(0))
            .map_err(|e| Error::SetupFailed(format!("failed to query sqlite migrations: {e}")))?;
        for r in rows {
            applied.insert(r.map_err(|e| {
                Error::SetupFailed(format!("failed to decode migration version: {e}"))
            })?);
        }
    }

    for migration in migrations {
        if applied.contains(&migration.version) {
            continue;
        }
        let tx = conn
            .transaction()
            .map_err(|e| Error::SetupFailed(format!("migration transaction begin failed: {e}")))?;
        tx.execute_batch(&migration.sql).map_err(|e| {
            Error::SetupFailed(format!(
                "sqlite migration v{} failed: {e}",
                migration.version
            ))
        })?;
        tx.execute(
            "INSERT INTO _forge_migrations (version) VALUES (?1)",
            [migration.version],
        )
        .map_err(|e| {
            Error::SetupFailed(format!(
                "recording sqlite migration v{} failed: {e}",
                migration.version
            ))
        })?;
        tx.commit().map_err(|e| {
            Error::SetupFailed(format!(
                "committing sqlite migration v{} failed: {e}",
                migration.version
            ))
        })?;
    }

    Ok(())
}

fn install_authorizer(conn: &Connection) {
    conn.authorizer(Some(|ctx: AuthContext<'_>| match ctx.action {
        AuthAction::Attach { .. } | AuthAction::Detach { .. } => Authorization::Deny,
        AuthAction::Function { function_name }
            if function_name.eq_ignore_ascii_case("load_extension") =>
        {
            Authorization::Deny
        }
        AuthAction::Pragma {
            pragma_name,
            pragma_value,
        } => {
            let lower = pragma_name.to_ascii_lowercase();
            // Always-readonly introspection pragmas (SQLite passes table/index name in `pragma_value`,
            // which FTS5 virtual tables also query internally during writes).
            let readonly_introspection = matches!(
                lower.as_str(),
                "table_info"
                    | "table_xinfo"
                    | "table_list"
                    | "index_list"
                    | "index_info"
                    | "foreign_key_list"
                    | "compile_options"
                    | "data_version"
            );
            // Config pragmas allowed strictly as getters (no mutation argument).
            let readonly_getter = pragma_value.is_none()
                && matches!(
                    lower.as_str(),
                    "journal_mode"
                        | "foreign_keys"
                        | "busy_timeout"
                        | "user_version"
                        | "synchronous"
                        | "page_size"
                        | "page_count"
                );
            if readonly_introspection || readonly_getter {
                Authorization::Allow
            } else {
                Authorization::Deny
            }
        }
        _ => Authorization::Allow,
    }));
}

fn validate_sql_text(sql: &str) -> Result<&str, ForgeError> {
    let trimmed = sql.trim();
    if trimmed.is_empty() || sql.contains('\0') {
        return Err(ForgeError::bad_request(
            codes::INVALID_PAYLOAD,
            "SQL statement must be non-empty and must not contain null bytes",
        ));
    }
    Ok(trimmed)
}

fn validate_sql_identifier(ident: &str, label: &str) -> Result<String, ForgeError> {
    let trimmed = ident.trim();
    let valid = !trimmed.is_empty()
        && trimmed.len() <= 128
        && trimmed
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !valid {
        return Err(ForgeError::bad_request(
            codes::INVALID_PAYLOAD,
            format!("invalid SQL identifier for {label}: '{ident}'"),
        ));
    }
    Ok(trimmed.to_string())
}

fn map_sqlite_error(err: rusqlite::Error) -> ForgeError {
    if let rusqlite::Error::SqliteFailure(code, _) = &err
        && code.code == rusqlite::ErrorCode::AuthorizationForStatementDenied
    {
        return ForgeError::forbidden(
            codes::PERMISSION_DENIED,
            format!("SQLite authorizer denied statement: {err}"),
        );
    }
    ForgeError::bad_request(codes::APP_ERROR, format!("SQLite error: {err}"))
}

fn sqlite_value_ref_to_json(val: ValueRef<'_>) -> Value {
    match val {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(i) => Value::Number(JsonNumber::from(i)),
        ValueRef::Real(f) => JsonNumber::from_f64(f)
            .map(Value::Number)
            .unwrap_or(Value::Null),
        ValueRef::Text(bytes) => Value::String(String::from_utf8_lossy(bytes).into_owned()),
        ValueRef::Blob(bytes) => Value::Array(
            bytes
                .iter()
                .map(|b| Value::Number(JsonNumber::from(*b)))
                .collect(),
        ),
    }
}

fn run_query(
    conn: &Arc<Mutex<Connection>>,
    sql: &str,
    params: &[SqlParam],
) -> Result<SqlQueryRes, ForgeError> {
    let sql = validate_sql_text(sql)?;
    let guard = conn
        .lock()
        .map_err(|_| ForgeError::internal(codes::APP_ERROR, "sqlite connection poisoned"))?;

    let mut stmt = guard.prepare(sql).map_err(map_sqlite_error)?;
    if !stmt.readonly() {
        return Err(ForgeError::forbidden(
            codes::PERMISSION_DENIED,
            "sqlite.query only permits read-only SELECT/PRAGMA statements; use sqlite.execute for writes",
        ));
    }

    let columns: Vec<String> = stmt
        .column_names()
        .into_iter()
        .map(ToString::to_string)
        .collect();
    let col_count = columns.len();
    let bound: Vec<SqliteValue> = params.iter().map(SqlParam::to_sqlite).collect();

    let mut rows_out = Vec::new();
    let mut rows = stmt
        .query(params_from_iter(bound))
        .map_err(map_sqlite_error)?;
    while let Some(row) = rows.next().map_err(map_sqlite_error)? {
        if rows_out.len() >= MAX_QUERY_ROWS {
            return Err(ForgeError::bad_request(
                codes::INVALID_PAYLOAD,
                format!("sqlite.query exceeded maximum row safety limit ({MAX_QUERY_ROWS})"),
            ));
        }
        let mut values = Vec::with_capacity(col_count);
        for idx in 0..col_count {
            let vref = row.get_ref(idx).map_err(map_sqlite_error)?;
            values.push(sqlite_value_ref_to_json(vref));
        }
        rows_out.push(values);
    }

    Ok(SqlQueryRes {
        columns,
        rows: rows_out,
    })
}

fn run_execute(
    conn: &Arc<Mutex<Connection>>,
    sql: &str,
    params: &[SqlParam],
) -> Result<SqlExecuteRes, ForgeError> {
    let sql = validate_sql_text(sql)?;
    let guard = conn
        .lock()
        .map_err(|_| ForgeError::internal(codes::APP_ERROR, "sqlite connection poisoned"))?;

    let mut stmt = guard.prepare(sql).map_err(map_sqlite_error)?;
    let bound: Vec<SqliteValue> = params.iter().map(SqlParam::to_sqlite).collect();
    let affected = stmt
        .execute(params_from_iter(bound))
        .map_err(map_sqlite_error)? as u64;
    let last_insert_rowid = guard.last_insert_rowid();

    Ok(SqlExecuteRes {
        rows_affected: affected,
        last_insert_rowid,
    })
}

fn run_transaction(
    conn: &Arc<Mutex<Connection>>,
    statements: &[SqlStatement],
) -> Result<SqlTransactionRes, ForgeError> {
    if statements.is_empty() {
        return Ok(SqlTransactionRes {
            results: Vec::new(),
        });
    }
    if statements.len() > MAX_TRANSACTION_STATEMENTS {
        return Err(ForgeError::bad_request(
            codes::INVALID_PAYLOAD,
            format!(
                "sqlite.transaction exceeded maximum statement count ({MAX_TRANSACTION_STATEMENTS})"
            ),
        ));
    }

    let mut guard = conn
        .lock()
        .map_err(|_| ForgeError::internal(codes::APP_ERROR, "sqlite connection poisoned"))?;
    let tx = guard
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(map_sqlite_error)?;

    let mut results = Vec::with_capacity(statements.len());
    for item in statements {
        let sql = validate_sql_text(&item.sql)?;
        let bound: Vec<SqliteValue> = item.params.iter().map(SqlParam::to_sqlite).collect();
        let affected = {
            let mut stmt = tx.prepare(sql).map_err(map_sqlite_error)?;
            stmt.execute(params_from_iter(bound))
                .map_err(map_sqlite_error)? as u64
        };
        let last_insert_rowid = tx.last_insert_rowid();
        results.push(SqlExecuteRes {
            rows_affected: affected,
            last_insert_rowid,
        });
    }

    tx.commit().map_err(map_sqlite_error)?;
    Ok(SqlTransactionRes { results })
}

fn json_key(val: &Value) -> String {
    match val {
        Value::String(s) => format!("s:{s}"),
        Value::Number(n) => format!("n:{n}"),
        other => format!("j:{other}"),
    }
}

fn run_vector_search(
    conn: &Arc<Mutex<Connection>>,
    req: &VectorSearchReq,
) -> Result<Vec<VectorSearchHit>, ForgeError> {
    let table = validate_sql_identifier(&req.table, "table")?;
    let id_col = validate_sql_identifier(req.id_column.as_deref().unwrap_or("id"), "id_column")?;
    let emb_col = validate_sql_identifier(
        req.embedding_column.as_deref().unwrap_or("embedding"),
        "embedding_column",
    )?;
    let content_col = req
        .content_column
        .as_deref()
        .map(|c| validate_sql_identifier(c, "content_column"))
        .transpose()?;

    let limit = req
        .limit
        .unwrap_or(DEFAULT_VECTOR_LIMIT)
        .clamp(1, MAX_VECTOR_LIMIT);
    let has_vector = !req.query_embedding.is_empty();
    let fts_query = req
        .fts_query
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let has_fts = fts_query.is_some();

    if !has_vector && !has_fts {
        return Err(ForgeError::bad_request(
            codes::INVALID_PAYLOAD,
            "sqlite.vector_search requires either non-empty query_embedding or fts_query",
        ));
    }

    let guard = conn
        .lock()
        .map_err(|_| ForgeError::internal(codes::APP_ERROR, "sqlite connection poisoned"))?;

    // 1. Optional FTS5 BM25 ranking
    let mut fts_ranks: HashMap<String, u32> = HashMap::new();
    let mut fts_ids: Vec<(String, Value)> = Vec::new();
    if let Some(q) = fts_query {
        let fts_table = req.fts_table.as_deref().ok_or_else(|| {
            ForgeError::bad_request(
                codes::INVALID_PAYLOAD,
                "fts_table is required when fts_query is specified",
            )
        })?;
        let fts_table = validate_sql_identifier(fts_table, "fts_table")?;
        let fts_id_col = validate_sql_identifier(
            req.fts_id_column.as_deref().unwrap_or("rowid"),
            "fts_id_column",
        )?;

        let sql = format!(
            "SELECT \"{fts_id_col}\" FROM \"{fts_table}\" WHERE \"{fts_table}\" MATCH ?1 ORDER BY bm25(\"{fts_table}\") LIMIT ?2"
        );
        let mut stmt = guard.prepare(&sql).map_err(map_sqlite_error)?;
        let fts_cap = (limit.saturating_mul(4)).min(MAX_VECTOR_LIMIT) as i64;
        let mut rows = stmt
            .query(rusqlite::params![q, fts_cap])
            .map_err(map_sqlite_error)?;
        let mut rank: u32 = 1;
        while let Some(row) = rows.next().map_err(map_sqlite_error)? {
            let id_val = sqlite_value_ref_to_json(row.get_ref(0).map_err(map_sqlite_error)?);
            let k = json_key(&id_val);
            fts_ranks.entry(k.clone()).or_insert(rank);
            fts_ids.push((k, id_val));
            rank = rank.saturating_add(1);
        }
    }

    struct Candidate {
        id: Value,
        vector_score: Option<f32>,
        fts_rank: Option<u32>,
        content: Option<String>,
    }

    let mut candidates: HashMap<String, Candidate> = HashMap::new();

    if has_vector {
        let select_cols = match &content_col {
            Some(c) => format!("\"{id_col}\", \"{emb_col}\", \"{c}\""),
            None => format!("\"{id_col}\", \"{emb_col}\""),
        };
        let sql = format!("SELECT {select_cols} FROM \"{table}\" WHERE \"{emb_col}\" IS NOT NULL");
        let mut stmt = guard.prepare(&sql).map_err(map_sqlite_error)?;
        let mut rows = stmt.query([]).map_err(map_sqlite_error)?;

        while let Some(row) = rows.next().map_err(map_sqlite_error)? {
            let id_val = sqlite_value_ref_to_json(row.get_ref(0).map_err(map_sqlite_error)?);
            let emb_ref = row.get_ref(1).map_err(map_sqlite_error)?;
            let blob = match emb_ref {
                ValueRef::Blob(b) => b,
                _ => continue,
            };
            let vec = decode_f32_embedding(blob)?;
            let sim = cosine_similarity(&req.query_embedding, &vec);
            let content = if content_col.is_some() {
                match row.get_ref(2).map_err(map_sqlite_error)? {
                    ValueRef::Text(t) => Some(String::from_utf8_lossy(t).into_owned()),
                    ValueRef::Null => None,
                    other => Some(sqlite_value_ref_to_json(other).to_string()),
                }
            } else {
                None
            };
            let k = json_key(&id_val);
            let fts_rank = fts_ranks.get(&k).copied();
            candidates.insert(
                k,
                Candidate {
                    id: id_val,
                    vector_score: Some(sim),
                    fts_rank,
                    content,
                },
            );
        }
    }

    // Ensure FTS-only matches (or pure FTS searches) are also included with optional content lookup.
    if has_fts {
        let content_stmt_sql = content_col
            .as_ref()
            .map(|c| format!("SELECT \"{c}\" FROM \"{table}\" WHERE \"{id_col}\" = ?1 LIMIT 1"));
        for (k, id_val) in fts_ids {
            if candidates.contains_key(&k) {
                continue;
            }
            let fts_rank = fts_ranks.get(&k).copied();
            let content = if let Some(sql) = &content_stmt_sql {
                let id_param = match &id_val {
                    Value::Number(n) if n.is_i64() => SqliteValue::Integer(n.as_i64().unwrap()),
                    Value::String(s) => SqliteValue::Text(s.clone()),
                    _ => SqliteValue::Null,
                };
                let mut stmt = guard.prepare(sql).map_err(map_sqlite_error)?;
                let mut rows = stmt.query([id_param]).map_err(map_sqlite_error)?;
                if let Some(row) = rows.next().map_err(map_sqlite_error)? {
                    match row.get_ref(0).map_err(map_sqlite_error)? {
                        ValueRef::Text(t) => Some(String::from_utf8_lossy(t).into_owned()),
                        ValueRef::Null => None,
                        other => Some(sqlite_value_ref_to_json(other).to_string()),
                    }
                } else {
                    None
                }
            } else {
                None
            };
            candidates.insert(
                k,
                Candidate {
                    id: id_val,
                    vector_score: None,
                    fts_rank,
                    content,
                },
            );
        }
    }

    // Compute final score:
    // - Pure vector: cosine similarity
    // - Pure FTS: 1 / (RRF_K + rank)
    // - Hybrid: Reciprocal Rank Fusion combining vector rank and FTS5 BM25 rank
    let mut items: Vec<(String, Candidate)> = candidates.into_iter().collect();
    let vector_ranks: HashMap<String, u32> = if has_vector && has_fts {
        let mut by_vec: Vec<(&str, f32)> = items
            .iter()
            .filter_map(|(k, c)| c.vector_score.map(|s| (k.as_str(), s)))
            .collect();
        by_vec.sort_by(|a, b| b.1.total_cmp(&a.1));
        by_vec
            .into_iter()
            .enumerate()
            .map(|(idx, (k, _))| (k.to_string(), (idx + 1) as u32))
            .collect()
    } else {
        HashMap::new()
    };

    let mut hits: Vec<VectorSearchHit> = items
        .drain(..)
        .filter_map(|(k, c)| {
            let score = match (has_vector, has_fts) {
                (true, false) => c.vector_score.unwrap_or(0.0),
                (false, true) => c.fts_rank.map(|r| 1.0 / (RRF_K + r as f32)).unwrap_or(0.0),
                (true, true) => {
                    let v_term = vector_ranks
                        .get(&k)
                        .map(|r| 1.0 / (RRF_K + *r as f32))
                        .unwrap_or(0.0);
                    let f_term = c.fts_rank.map(|r| 1.0 / (RRF_K + r as f32)).unwrap_or(0.0);
                    v_term + f_term
                }
                (false, false) => 0.0,
            };
            if let Some(min_score) = req.min_score
                && score < min_score
            {
                return None;
            }
            Some(VectorSearchHit {
                id: c.id,
                score,
                vector_score: c.vector_score,
                fts_rank: c.fts_rank,
                content: c.content,
            })
        })
        .collect();

    hits.sort_by(|a, b| b.score.total_cmp(&a.score));
    hits.truncate(limit);
    Ok(hits)
}

async fn cmd_sqlite_query(db: State<AppDb>, req: SqlQueryReq) -> Result<SqlQueryRes, ForgeError> {
    db.query(req.sql, req.params).await
}

async fn cmd_sqlite_execute(
    db: State<AppDb>,
    req: SqlExecuteReq,
) -> Result<SqlExecuteRes, ForgeError> {
    db.execute(req.sql, req.params).await
}

async fn cmd_sqlite_transaction(
    db: State<AppDb>,
    req: SqlTransactionReq,
) -> Result<SqlTransactionRes, ForgeError> {
    db.transaction(req.statements).await
}

async fn cmd_sqlite_vector_search(
    db: State<AppDb>,
    req: VectorSearchReq,
) -> Result<Vec<VectorSearchHit>, ForgeError> {
    db.vector_search(req).await
}
