use std::path::Path;

use forge::plugins::{AppDb, HttpPlugin, SqlParam, SqlitePlugin, VaultPlugin, VectorSearchReq};
use forge::{App, ForgeError, Router, State, TsSchema};
use serde::{Deserialize, Serialize};

const MAX_IMPORT_BYTES: u64 = 512 * 1024;

const MIGRATION_V1: &str = r#"
CREATE TABLE IF NOT EXISTS documents (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    title TEXT NOT NULL,
    content TEXT NOT NULL,
    embedding BLOB,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

CREATE VIRTUAL TABLE IF NOT EXISTS documents_fts USING fts5(
    title,
    content,
    content='documents',
    content_rowid='id'
);

CREATE TRIGGER IF NOT EXISTS documents_ai AFTER INSERT ON documents BEGIN
    INSERT INTO documents_fts(rowid, title, content) VALUES (new.id, new.title, new.content);
END;

CREATE TRIGGER IF NOT EXISTS documents_ad AFTER DELETE ON documents BEGIN
    INSERT INTO documents_fts(documents_fts, rowid, title, content)
    VALUES('delete', old.id, old.title, old.content);
END;

CREATE TRIGGER IF NOT EXISTS documents_au AFTER UPDATE ON documents BEGIN
    INSERT INTO documents_fts(documents_fts, rowid, title, content)
    VALUES('delete', old.id, old.title, old.content);
    INSERT INTO documents_fts(rowid, title, content) VALUES (new.id, new.title, new.content);
END;
"#;

const MIGRATION_V2: &str = r#"
CREATE TABLE IF NOT EXISTS messages (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    role TEXT NOT NULL CHECK(role IN ('user', 'assistant', 'system')),
    content TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);
"#;

#[derive(Debug, Clone, Deserialize, Serialize, TsSchema)]
struct AddNoteReq {
    title: String,
    content: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, TsSchema)]
struct ImportFileReq {
    path: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, TsSchema)]
struct NoteItem {
    id: i64,
    title: String,
    content: String,
    created_at: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, TsSchema)]
struct SearchKbReq {
    query: String,
    #[serde(default)]
    limit: Option<usize>,
}

#[derive(Debug, Clone, Deserialize, Serialize, TsSchema)]
struct SearchKbHit {
    id: i64,
    title: String,
    content: String,
    score: f32,
}

#[derive(Debug, Clone, Deserialize, Serialize, TsSchema)]
struct SaveMessageReq {
    role: String,
    content: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, TsSchema)]
struct ChatMessage {
    id: i64,
    role: String,
    content: String,
    created_at: String,
}

async fn kb_add_note(db: State<AppDb>, req: AddNoteReq) -> Result<NoteItem, ForgeError> {
    let title = req.title.trim().to_string();
    let content = req.content.trim().to_string();
    if title.is_empty() || content.is_empty() {
        return Err(ForgeError::bad_request(
            forge::codes::INVALID_PAYLOAD,
            "note title and content must not be empty",
        ));
    }

    let inserted = db
        .execute(
            "INSERT INTO documents (title, content) VALUES (?1, ?2)",
            vec![SqlParam::Text(title), SqlParam::Text(content)],
        )
        .await?;

    let row = db
        .query(
            "SELECT id, title, content, created_at FROM documents WHERE id = ?1",
            vec![SqlParam::Int(inserted.last_insert_rowid)],
        )
        .await?;

    let cols = row
        .rows
        .first()
        .ok_or_else(|| ForgeError::internal(forge::codes::APP_ERROR, "inserted note not found"))?;
    Ok(NoteItem {
        id: cols[0].as_i64().unwrap_or_default(),
        title: cols[1].as_str().unwrap_or_default().to_string(),
        content: cols[2].as_str().unwrap_or_default().to_string(),
        created_at: cols[3].as_str().unwrap_or_default().to_string(),
    })
}

async fn kb_import_file(db: State<AppDb>, req: ImportFileReq) -> Result<NoteItem, ForgeError> {
    let raw = req.path.trim();
    if raw.is_empty() || raw.contains('\0') {
        return Err(ForgeError::bad_request(
            forge::codes::INVALID_PAYLOAD,
            "file path must not be empty",
        ));
    }

    let path = Path::new(raw);
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if !matches!(ext.as_str(), "md" | "markdown" | "txt") {
        return Err(ForgeError::bad_request(
            forge::codes::INVALID_PAYLOAD,
            "only .md, .markdown, and .txt files can be imported into the knowledge base",
        ));
    }

    let canonical = path.canonicalize().map_err(ForgeError::from)?;
    let meta = std::fs::metadata(&canonical).map_err(ForgeError::from)?;
    if !meta.is_file() {
        return Err(ForgeError::bad_request(
            forge::codes::INVALID_PAYLOAD,
            "dropped path is not a regular file",
        ));
    }
    if meta.len() > MAX_IMPORT_BYTES {
        return Err(ForgeError::bad_request(
            forge::codes::INVALID_PAYLOAD,
            format!("file exceeds {MAX_IMPORT_BYTES} byte import limit"),
        ));
    }

    let content = std::fs::read_to_string(&canonical).map_err(ForgeError::from)?;
    let title = canonical
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Imported Note")
        .to_string();

    kb_add_note(db, AddNoteReq { title, content }).await
}

async fn kb_list(db: State<AppDb>) -> Result<Vec<NoteItem>, ForgeError> {
    let res = db
        .query(
            "SELECT id, title, content, created_at FROM documents ORDER BY id DESC LIMIT 100",
            Vec::new(),
        )
        .await?;

    Ok(res
        .rows
        .into_iter()
        .map(|cols| NoteItem {
            id: cols[0].as_i64().unwrap_or_default(),
            title: cols[1].as_str().unwrap_or_default().to_string(),
            content: cols[2].as_str().unwrap_or_default().to_string(),
            created_at: cols[3].as_str().unwrap_or_default().to_string(),
        })
        .collect())
}

async fn kb_search(db: State<AppDb>, req: SearchKbReq) -> Result<Vec<SearchKbHit>, ForgeError> {
    let query = req.query.trim();
    if query.is_empty() {
        return Ok(Vec::new());
    }

    let hits = db
        .vector_search(VectorSearchReq {
            table: "documents".to_string(),
            id_column: Some("id".to_string()),
            embedding_column: Some("embedding".to_string()),
            content_column: Some("content".to_string()),
            query_embedding: Vec::new(),
            fts_table: Some("documents_fts".to_string()),
            fts_id_column: Some("rowid".to_string()),
            fts_query: Some(query.to_string()),
            limit: req.limit.or(Some(5)),
            min_score: None,
        })
        .await?;

    let mut out = Vec::with_capacity(hits.len());
    for hit in hits {
        let id = hit.id.as_i64().unwrap_or_default();
        let meta = db
            .query(
                "SELECT title, content FROM documents WHERE id = ?1",
                vec![SqlParam::Int(id)],
            )
            .await?;
        let (title, content) = meta
            .rows
            .first()
            .map(|r| {
                (
                    r[0].as_str().unwrap_or_default().to_string(),
                    r[1].as_str().unwrap_or_default().to_string(),
                )
            })
            .unwrap_or_else(|| (String::new(), hit.content.unwrap_or_default()));
        out.push(SearchKbHit {
            id,
            title,
            content,
            score: hit.score,
        });
    }
    Ok(out)
}

async fn chat_save_message(
    db: State<AppDb>,
    req: SaveMessageReq,
) -> Result<ChatMessage, ForgeError> {
    let inserted = db
        .execute(
            "INSERT INTO messages (role, content) VALUES (?1, ?2)",
            vec![SqlParam::Text(req.role), SqlParam::Text(req.content)],
        )
        .await?;

    let row = db
        .query(
            "SELECT id, role, content, created_at FROM messages WHERE id = ?1",
            vec![SqlParam::Int(inserted.last_insert_rowid)],
        )
        .await?;

    let cols = row
        .rows
        .first()
        .ok_or_else(|| ForgeError::internal(forge::codes::APP_ERROR, "saved message missing"))?;
    Ok(ChatMessage {
        id: cols[0].as_i64().unwrap_or_default(),
        role: cols[1].as_str().unwrap_or_default().to_string(),
        content: cols[2].as_str().unwrap_or_default().to_string(),
        created_at: cols[3].as_str().unwrap_or_default().to_string(),
    })
}

async fn chat_history(db: State<AppDb>) -> Result<Vec<ChatMessage>, ForgeError> {
    let res = db
        .query(
            "SELECT id, role, content, created_at FROM messages ORDER BY id ASC LIMIT 200",
            Vec::new(),
        )
        .await?;

    Ok(res
        .rows
        .into_iter()
        .map(|cols| ChatMessage {
            id: cols[0].as_i64().unwrap_or_default(),
            role: cols[1].as_str().unwrap_or_default().to_string(),
            content: cols[2].as_str().unwrap_or_default().to_string(),
            created_at: cols[3].as_str().unwrap_or_default().to_string(),
        })
        .collect())
}

fn with_migrations(plugin: SqlitePlugin) -> SqlitePlugin {
    plugin
        .migration(1, MIGRATION_V1)
        .migration(2, MIGRATION_V2)
}

fn kb_router() -> Router {
    Router::new()
        .command_typed("add_note", kb_add_note)
        .command_typed("import_file", kb_import_file)
        .command_typed("list", kb_list)
        .command_typed("search", kb_search)
}

fn chat_router() -> Router {
    Router::new()
        .command_typed("save_message", chat_save_message)
        .command_typed("history", chat_history)
}

fn build_app_with(sqlite: SqlitePlugin, vault: VaultPlugin, http: HttpPlugin) -> App {
    App::new()
        .plugin(with_migrations(sqlite))
        .plugin(vault)
        .plugin(http)
        .nest("kb", kb_router())
        .nest("chat", chat_router())
}

fn build_app() -> App {
    build_app_with(
        SqlitePlugin::new("workbench.db"),
        VaultPlugin::new(),
        HttpPlugin::new(),
    )
}

fn main() -> forge::Result<()> {
    build_app().run()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use forge::plugins::{
        HttpStreamEvent, HttpStreamSummary, MemoryHttpTransport, MemoryVaultStore, SqlitePlugin,
        VaultPlugin,
    };

    use super::*;

    #[tokio::test]
    async fn knowledge_base_and_zero_key_leak_streaming_work_headlessly() {
        let transport = MemoryHttpTransport::new().with_stream_chunks(
            "https://api.openai.com/v1/chat/completions",
            200,
            BTreeMap::from([("content-type".into(), "text/event-stream".into())]),
            vec![
                "data: {\"choices\":[{\"delta\":{\"content\":\"Hello \"}}]}\n\n",
                "data: {\"choices\":[{\"delta\":{\"content\":\"FORGE\"}}]}\n\n",
                "data: [DONE]\n\n",
            ],
        );

        let app = build_app_with(
            SqlitePlugin::in_memory(),
            VaultPlugin::new().with_store(MemoryVaultStore::new()),
            HttpPlugin::with_transport(transport.clone()),
        )
        .test_harness()
        .expect("headless boot");

        // 1. Store and search local-first knowledge base notes via SQLite FTS5
        let note: NoteItem = app
            .invoke(
                "kb.add_note",
                serde_json::json!({
                    "title": "FORGE Architecture",
                    "content": "FORGE runs SQLite FTS5 and zero-key-leak SSE streaming natively in Rust."
                }),
            )
            .await
            .expect("kb.add_note");
        assert_eq!(note.title, "FORGE Architecture");

        let hits: Vec<SearchKbHit> = app
            .invoke("kb.search", serde_json::json!({ "query": "SQLite streaming" }))
            .await
            .expect("kb.search");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, note.id);

        // 2. Store API key in OS Keychain; verify JS cannot read it back via `vault.get`
        app.invoke::<_, serde_json::Value>(
            "vault.set",
            serde_json::json!({ "key": "openai_api_key", "value": "sk-test-secret-123" }),
        )
        .await
        .expect("vault.set");
        app.assert_denied("vault.get");

        // 3. Stream SSE completion with `${vault:openai_api_key}` injected purely inside Rust
        let (events, summary_res): (Vec<HttpStreamEvent>, Result<HttpStreamSummary, _>) = app
            .invoke_stream(
                "http.stream",
                serde_json::json!({
                    "url": "https://api.openai.com/v1/chat/completions",
                    "method": "POST",
                    "vault_headers": { "Authorization": "Bearer ${vault:openai_api_key}" },
                    "sse": true,
                    "body": "{\"model\":\"gpt-4o-mini\",\"stream\":true}"
                }),
            )
            .await;
        let summary = summary_res.expect("http.stream");

        assert!(summary.ok);
        assert_eq!(events.len(), 3);
        let recorded = transport.recorded_requests();
        assert_eq!(
            recorded[0].headers.get("Authorization").map(String::as_str),
            Some("Bearer sk-test-secret-123")
        );
    }
}
