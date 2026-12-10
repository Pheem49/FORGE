# Sandboxed SQLite, FTS5 & Hybrid Vector Search (`SqlitePlugin`)

FORGE ships an opt-in, hermetically bundled SQLite plugin (`feature = "plugin-sqlite"`) purpose-built for **Local-First & AI Desktop Apps**. It compiles SQLite + FTS5 + JSON1 directly into your binary via `rusqlite` (`bundled`), eliminating OS `libsqlite3-dev` packaging issues across Linux, Windows, and macOS.

---

## 1. Enabling `plugin-sqlite`

`plugin-sqlite` is intentionally opt-in (excluded from the `plugins` umbrella feature) so apps that do not need SQLite keep minimal clean-build times:

```toml
[dependencies]
forge = { package = "forge-app", version = "1.2", features = ["webview", "plugins", "plugin-sqlite"] }
```

When scaffolding with `forge new my-ai-app --template ai-local`, `forge/plugin-sqlite` is enabled automatically.

---

## 2. Public Interface

### Rust API (`forge::plugins`)

| Symbol | Purpose |
| :--- | :--- |
| `SqlitePlugin::new("app.db")` | Opens or creates a SQLite file strictly inside the app's sandboxed data directory (`WAL` + `foreign_keys = ON` + `busy_timeout = 5000`). |
| `SqlitePlugin::in_dir(dir, "app.db")` | Confines the database inside an explicit sandbox root directory. |
| `SqlitePlugin::in_memory()` | Opens an isolated RAM database with full FTS5, migrations, and authorizer (`< 0.5 ms` in `App::test_harness()`). |
| `.migration(version: u32, sql)` | Registers a declarative versioned migration (`version >= 1`) applied atomically in ascending order inside `_forge_migrations` during `App::setup`. |
| `State<AppDb>` | Shared async handle (`query`, `execute`, `transaction`, `vector_search`, `with_conn`) offloading blocking SQLite I/O onto `tokio::task::spawn_blocking`. |
| `encode_f32_embedding(&[f32]) -> Vec<u8>` | Packs `f32` embedding vectors as compact little-endian `BLOB`s. |
| `decode_f32_embedding(&[u8])` | Unpacks little-endian `f32` `BLOB`s with length validation. |
| `cosine_similarity(&[f32], &[f32]) -> f32` | Deterministic pure-Rust cosine similarity in `[-1.0, 1.0]`. |

### Typed IPC Commands (`[permissions]` gated)

| Command | Payload | Result | Notes |
| :--- | :--- | :--- | :--- |
| `sqlite.query` | `{ sql, params? }` | `{ columns, rows }` | Enforces `Statement::readonly()` — writes are rejected with `FORGE_PERMISSION_DENIED`. |
| `sqlite.execute` | `{ sql, params? }` | `{ rows_affected, last_insert_rowid }` | Parameterized writes only (`SqlParam`). |
| `sqlite.transaction` | `{ statements: [{ sql, params? }] }` | `{ results }` | Atomic `BEGIN IMMEDIATE` batch with automatic rollback on error. |
| `sqlite.vector_search` | `VectorSearchReq` | `VectorSearchHit[]` | Pure cosine similarity, pure FTS5 BM25, or hybrid Reciprocal Rank Fusion (RRF). |

### TypeScript SDK (`forge-app-api/plugins`)

```ts
import { sqlite } from "forge-app-api/plugins";

await sqlite.execute("INSERT INTO notes (title, content) VALUES (?, ?)", [
  "Local RAG",
  "Hybrid vector + FTS5 retrieval in Rust"
]);

const rows = await sqlite.query("SELECT id, title FROM notes ORDER BY id DESC");
const hits = await sqlite.vectorSearch({
  table: "notes",
  content_column: "content",
  query_embedding: [0.85, 0.15, 0.0],
  fts_table: "notes_fts",
  fts_query: "hybrid retrieval",
  limit: 5
});
```

---

## 3. Minimal Working Example

```rust
use forge::plugins::{AppDb, SqlParam, SqlitePlugin};
use forge::{App, ForgeError, State};

fn build_app(sqlite: SqlitePlugin) -> App {
    App::new()
        .plugin(
            sqlite.migration(
                1,
                "CREATE TABLE IF NOT EXISTS notes (id INTEGER PRIMARY KEY, body TEXT NOT NULL);",
            ),
        )
        .command("notes.count", |db: State<AppDb>| async move {
            let res = db.query("SELECT COUNT(*) FROM notes", Vec::<SqlParam>::new()).await?;
            Ok::<i64, ForgeError>(res.rows[0][0].as_i64().unwrap_or(0))
        })
}
```

---

## 4. Security Invariants & Platform Notes

1. **Canonical Sandbox Confinement:** File paths pass through FORGE's `Sandbox::prepare_write_path` before opening, blocking `..` traversal and symlink escapes.
2. **SQLite Authorizer Guard:** After migrations complete, FORGE installs a `rusqlite` authorizer that denies `ATTACH DATABASE`, `DETACH DATABASE`, `load_extension`, and mutating `PRAGMA` statements while allowing read-only introspection pragmas (including FTS5 internal `table_info` lookups).
3. **Read/Write Permission Split:** Granting `sqlite.query` in `forge.toml` never grants write capability because `sqlite.query` verifies `Statement::readonly()` before executing.
4. **Identifier Validation:** `sqlite.vector_search` validates all table and column identifiers against `^[a-zA-Z_][a-zA-Z0-9_]*$` to prevent SQL injection.
5. **Sub-ms Headless Testing:** Swap `SqlitePlugin::new("app.db")` for `SqlitePlugin::in_memory()` in `#[tokio::test]` to test real migrations, FTS5 triggers, vector search, and authorizer rules in `< 1 ms`.
