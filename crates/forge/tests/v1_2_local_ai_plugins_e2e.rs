#![allow(unused_imports)]

use std::collections::BTreeMap;
use std::time::Duration;

use forge::App;
use serde_json::json;

#[cfg(feature = "plugin-sqlite")]
#[tokio::test]
async fn sqlite_plugin_migrations_wal_fts5_vector_search_and_security_guards() {
    use forge::plugins::{
        AppDb, SqlExecuteRes, SqlParam, SqlQueryRes, SqlTransactionRes, SqlitePlugin,
        VectorSearchHit, encode_f32_embedding,
    };

    let tmp = tempfile::tempdir().expect("tempdir");

    // 1. File-backed database inside Sandbox verifies WAL mode and path traversal blocking.
    let escape_err = App::new()
        .plugin(SqlitePlugin::in_dir(tmp.path(), "../escape.db"))
        .test_harness();
    assert!(
        escape_err.is_err(),
        "path traversal outside sandbox dir must fail at setup"
    );

    let file_app = App::new()
        .configure(|cfg| {
            cfg.permissions.allow = vec!["sqlite.*".to_string()];
        })
        .plugin(SqlitePlugin::in_dir(tmp.path(), "local.db").migration(
            1,
            r#"
            CREATE TABLE docs (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                title TEXT NOT NULL,
                content TEXT NOT NULL,
                embedding BLOB
            );
            CREATE VIRTUAL TABLE docs_fts USING fts5(title, content, content='docs', content_rowid='id');
            CREATE TRIGGER docs_ai AFTER INSERT ON docs BEGIN
                INSERT INTO docs_fts(rowid, title, content) VALUES (new.id, new.title, new.content);
            END;
            "#,
        ))
        .test_harness()
        .expect("file-backed sqlite boot");

    // Verify WAL journal mode is active via read-only pragma table-valued function
    let wal: SqlQueryRes = file_app
        .invoke(
            "sqlite.query",
            json!({ "sql": "SELECT journal_mode FROM pragma_journal_mode" }),
        )
        .await
        .expect("read journal_mode");
    assert_eq!(wal.rows[0][0].as_str(), Some("wal"));

    // 2. Security guard: sqlite.query must reject writes via Statement::readonly()
    let write_via_query = file_app
        .invoke::<_, SqlQueryRes>(
            "sqlite.query",
            json!({
                "sql": "INSERT INTO docs (title, content) VALUES (?1, ?2)",
                "params": ["Sneaky", "Blocked"]
            }),
        )
        .await
        .expect_err("sqlite.query must reject INSERT");
    assert_eq!(write_via_query.code, "FORGE_PERMISSION_DENIED");

    // 3. Security guard: SQLite authorizer must block ATTACH DATABASE, PRAGMA mutation, and load_extension
    let attach_err = file_app
        .invoke::<_, SqlExecuteRes>(
            "sqlite.execute",
            json!({ "sql": "ATTACH DATABASE ':memory:' AS evil" }),
        )
        .await
        .expect_err("ATTACH must be denied by authorizer");
    assert_eq!(attach_err.code, "FORGE_PERMISSION_DENIED");

    let pragma_set_err = file_app
        .invoke::<_, SqlExecuteRes>(
            "sqlite.execute",
            json!({ "sql": "PRAGMA foreign_keys = OFF" }),
        )
        .await
        .expect_err("PRAGMA mutation must be denied by authorizer");
    assert_eq!(pragma_set_err.code, "FORGE_PERMISSION_DENIED");

    let load_ext_err = file_app
        .invoke::<_, SqlQueryRes>(
            "sqlite.query",
            json!({ "sql": "SELECT load_extension('evil.so')" }),
        )
        .await
        .expect_err("load_extension must be blocked");
    assert!(
        load_ext_err.code == "FORGE_PERMISSION_DENIED"
            || load_ext_err
                .message
                .to_ascii_lowercase()
                .contains("not authorized"),
        "unexpected load_extension error: {load_ext_err:?}"
    );

    // 4. Atomic transaction inserting documents with little-endian f32 embeddings
    let emb_rust = encode_f32_embedding(&[1.0, 0.0, 0.0]);
    let emb_python = encode_f32_embedding(&[0.0, 1.0, 0.0]);
    let emb_hybrid = encode_f32_embedding(&[0.8, 0.2, 0.0]);

    let tx_res: SqlTransactionRes = file_app
        .invoke(
            "sqlite.transaction",
            json!({
                "statements": [
                    {
                        "sql": "INSERT INTO docs (title, content, embedding) VALUES (?1, ?2, ?3)",
                        "params": ["Rust Desktop", "FORGE builds fast Rust desktop apps with SQLite", emb_rust]
                    },
                    {
                        "sql": "INSERT INTO docs (title, content, embedding) VALUES (?1, ?2, ?3)",
                        "params": ["Python ML", "Python scripts for data science", emb_python]
                    },
                    {
                        "sql": "INSERT INTO docs (title, content, embedding) VALUES (?1, ?2, ?3)",
                        "params": ["Local RAG", "Hybrid vector and FTS5 retrieval in Rust", emb_hybrid]
                    }
                ]
            }),
        )
        .await
        .expect("sqlite.transaction");
    assert_eq!(tx_res.results.len(), 3);

    // 5. Pure vector similarity search ranks Rust Desktop highest for [1.0, 0.0, 0.0]
    let vec_hits: Vec<VectorSearchHit> = file_app
        .invoke(
            "sqlite.vector_search",
            json!({
                "table": "docs",
                "content_column": "content",
                "query_embedding": [1.0, 0.0, 0.0],
                "limit": 2
            }),
        )
        .await
        .expect("vector_search");
    assert_eq!(vec_hits.len(), 2);
    assert_eq!(vec_hits[0].id, json!(1));
    assert!(vec_hits[0].score > 0.99);

    // 6. Hybrid vector + FTS5 Reciprocal Rank Fusion search boosts the exact keyword + vector match
    let hybrid_hits: Vec<VectorSearchHit> = file_app
        .invoke(
            "sqlite.vector_search",
            json!({
                "table": "docs",
                "content_column": "content",
                "query_embedding": [0.85, 0.15, 0.0],
                "fts_table": "docs_fts",
                "fts_query": "FTS5 retrieval",
                "limit": 3
            }),
        )
        .await
        .expect("hybrid vector_search");
    assert_eq!(hybrid_hits[0].id, json!(3));
    assert_eq!(hybrid_hits[0].fts_rank, Some(1));
    assert!(hybrid_hits[0].vector_score.unwrap_or_default() > 0.99);

    // 7. SQL identifier injection guard on vector_search
    let bad_ident = file_app
        .invoke::<_, Vec<VectorSearchHit>>(
            "sqlite.vector_search",
            json!({
                "table": "docs; DROP TABLE docs; --",
                "query_embedding": [1.0, 0.0, 0.0]
            }),
        )
        .await
        .expect_err("SQL identifier injection must be rejected");
    assert_eq!(bad_ident.code, "FORGE_INVALID_PAYLOAD");

    // 8. In-memory SqlitePlugin with direct Rust State<AppDb> access boots cleanly in < 1 ms
    let mem_app = App::new()
        .configure(|cfg| cfg.permissions.allow = vec!["count_items".into()])
        .plugin(
            SqlitePlugin::in_memory()
                .migration(1, "CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT);")
                .migration(2, "INSERT INTO items (name) VALUES ('alpha'), ('beta');"),
        )
        .command("count_items", |db: forge::State<AppDb>| async move {
            let res = db
                .query("SELECT COUNT(*) FROM items", Vec::<SqlParam>::new())
                .await?;
            Ok::<i64, forge::ForgeError>(res.rows[0][0].as_i64().unwrap_or(0))
        })
        .test_harness()
        .expect("in-memory sqlite harness");
    let count: i64 = mem_app
        .invoke("count_items", json!({}))
        .await
        .expect("count");
    assert_eq!(count, 2);
}

#[cfg(all(feature = "plugin-http", feature = "plugin-vault"))]
#[tokio::test]
async fn http_stream_zero_key_leak_vault_injection_localhost_and_cancellation() {
    use forge::plugins::{
        HttpPlugin, HttpStreamEvent, HttpStreamSummary, MemoryHttpTransport, MemoryVaultStore,
        VaultPlugin,
    };

    let transport = MemoryHttpTransport::new()
        .with_stream_chunks(
            "https://api.openai.com/v1/chat/completions",
            200,
            BTreeMap::from([("content-type".into(), "text/event-stream".into())]),
            vec![
                ": keep-alive\n\n",
                "event: delta\nid: 1\ndata: Hello\n\n",
                "event: delta\nid: 2\ndata: line1\ndata: line2\n\n",
            ],
        )
        .with_stream_chunks(
            "http://127.0.0.1:11434/api/generate",
            200,
            BTreeMap::new(),
            vec!["{\"token\":\"local\"}", "{\"token\":\"-ok\"}"],
        )
        .with_stream_chunks_delayed(
            "http://localhost:11434/slow",
            200,
            BTreeMap::new(),
            vec!["chunk1", "chunk2", "chunk3", "chunk4", "chunk5"],
            Duration::from_millis(40),
        );

    let vault_store = MemoryVaultStore::new();
    let app = App::new()
        .configure(|cfg| {
            cfg.app.identifier = "dev.forge.ai.test".to_string();
            cfg.http.allow_origins = vec!["https://api.openai.com".to_string()];
            cfg.http.allow_localhost = true;
            cfg.http.allow_vault_keys = vec!["openai_api_key".to_string()];
            cfg.permissions.allow = vec!["http.*".to_string(), "vault.set".to_string()];
        })
        .plugin(VaultPlugin::new().with_store(vault_store))
        .plugin(HttpPlugin::with_transport(transport.clone()))
        .test_harness()
        .expect("headless boot");

    // Seed two keys in vault: one allowed for HTTP injection, one private/disallowed.
    app.invoke::<_, serde_json::Value>(
        "vault.set",
        json!({ "key": "openai_api_key", "value": "sk-live-secret-999" }),
    )
    .await
    .expect("seed openai key");
    app.invoke::<_, serde_json::Value>(
        "vault.set",
        json!({ "key": "private_ssh_pass", "value": "super-secret" }),
    )
    .await
    .expect("seed disallowed key");

    // 1. Authorized `${vault:openai_api_key}` is resolved strictly in Rust & SSE frames parsed cleanly
    let (events, summary_res): (Vec<HttpStreamEvent>, Result<HttpStreamSummary, _>) = app
        .invoke_stream(
            "http.stream",
            json!({
                "url": "https://api.openai.com/v1/chat/completions",
                "method": "POST",
                "vault_headers": { "Authorization": "Bearer ${vault:openai_api_key}" },
                "sse": true,
                "body": "{\"stream\":true}"
            }),
        )
        .await;
    let summary = summary_res.expect("SSE stream");

    assert!(summary.ok);
    assert!(!summary.cancelled);
    assert_eq!(summary.chunks, 2);
    assert_eq!(
        events,
        vec![
            HttpStreamEvent::Sse {
                event: Some("delta".to_string()),
                data: "Hello".to_string(),
                id: Some("1".to_string()),
            },
            HttpStreamEvent::Sse {
                event: Some("delta".to_string()),
                data: "line1\nline2".to_string(),
                id: Some("2".to_string()),
            },
        ]
    );
    let recorded = transport.recorded_requests();
    assert_eq!(
        recorded[0].headers.get("Authorization").map(String::as_str),
        Some("Bearer sk-live-secret-999")
    );

    // 2. Unauthorized vault key exfiltration MUST be blocked by [http].allow_vault_keys
    let (_, exfil_res) = app
        .invoke_stream::<_, HttpStreamEvent, HttpStreamSummary>(
            "http.stream",
            json!({
                "url": "https://api.openai.com/v1/chat/completions",
                "vault_headers": { "X-Leak": "${vault:private_ssh_pass}" }
            }),
        )
        .await;
    let exfil_err = exfil_res.expect_err("disallowed vault key must be forbidden");
    assert_eq!(exfil_err.code, "FORGE_PERMISSION_DENIED");

    // 2b. An unbound key must not reach arbitrary loopback ports via the allow_localhost opt-in
    let (_, loopback_res) = app
        .invoke_stream::<_, HttpStreamEvent, HttpStreamSummary>(
            "http.stream",
            json!({
                "url": "http://127.0.0.1:11434/api/generate",
                "vault_headers": { "Authorization": "Bearer ${vault:openai_api_key}" }
            }),
        )
        .await;
    let loopback_err = loopback_res.expect_err("vault key must not reach loopback");
    assert_eq!(loopback_err.code, "FORGE_PERMISSION_DENIED");
    assert_eq!(transport.recorded_requests().len(), 1);

    // 3. allow_localhost permits plain HTTP to 127.0.0.1 while STILL blocking external plain HTTP
    let (local_chunks, local_sum_res): (Vec<HttpStreamEvent>, Result<HttpStreamSummary, _>) = app
        .invoke_stream(
            "http.stream",
            json!({ "url": "http://127.0.0.1:11434/api/generate", "sse": false }),
        )
        .await;
    let local_sum = local_sum_res.expect("localhost http stream");
    assert!(local_sum.ok);
    assert_eq!(local_chunks.len(), 2);

    let (_, ext_http_res) = app
        .invoke_stream::<_, HttpStreamEvent, HttpStreamSummary>(
            "http.stream",
            json!({ "url": "http://api.openai.com/v1/models" }),
        )
        .await;
    let ext_http_err = ext_http_res.expect_err("external plain HTTP must still be blocked");
    assert_eq!(ext_http_err.code, "FORGE_PERMISSION_DENIED");

    // 4. Mid-stream cooperative cancellation stops upstream reads promptly
    let stream_id = "cancel-http-stream-1";
    let cancel_app = &app;
    let ((cancel_events, cancel_sum_res), _) = tokio::join!(
        cancel_app.invoke_stream_with_id::<_, HttpStreamEvent, HttpStreamSummary>(
            "main",
            stream_id,
            "http.stream",
            json!({ "url": "http://localhost:11434/slow", "sse": false })
        ),
        async {
            tokio::time::sleep(Duration::from_millis(60)).await;
            let _ = cancel_app.cancel_stream("main", stream_id).await;
        }
    );
    let cancel_sum = cancel_sum_res.expect("cancelled stream returns cleanly");
    assert!(cancel_sum.cancelled, "expected summary.cancelled == true");
    assert!(
        cancel_events.len() < 5,
        "cancellation should abort before all 5 chunks (got {})",
        cancel_events.len()
    );
}

#[cfg(feature = "plugin-sidecar")]
#[tokio::test]
async fn sidecar_plugin_port_allocation_health_probe_logs_and_on_exit_teardown() {
    use forge::plugins::{
        MemorySidecarBackend, SidecarLogEvent, SidecarPlugin, SidecarSpec, SidecarStatus,
    };

    let backend = MemorySidecarBackend::new()
        .ready_after_polls(2)
        .with_logs("llm", ["loading weights...", "listening on 127.0.0.1"]);

    let spec = SidecarSpec::new("llama-server")
        .args([
            "--model",
            "${model_path}",
            "--port",
            "${port}",
            "--host",
            "127.0.0.1",
        ])
        .health_url("http://127.0.0.1:${port}/health")
        .startup_timeout(Duration::from_secs(2));

    let app = App::new()
        .configure(|cfg| {
            cfg.permissions.allow = vec!["sidecar.*".to_string()];
        })
        .plugin(
            SidecarPlugin::new()
                .service("llm", spec)
                .with_backend(backend.clone()),
        )
        .test_harness()
        .expect("sidecar harness");

    // 0. Flag-injection guard: caller vars starting with '-' are rejected by default
    let flag_err = app
        .invoke::<_, SidecarStatus>(
            "sidecar.start",
            json!({ "name": "llm", "vars": { "model_path": "--evil-flag" } }),
        )
        .await
        .expect_err("leading '-' in sidecar var must be rejected when allow_flags = false");
    assert_eq!(flag_err.code, "FORGE_INVALID_PAYLOAD");

    // 1. Start sidecar daemon -> allocates ephemeral port, substitutes vars, probes health, emits logs
    let started: SidecarStatus = app
        .invoke(
            "sidecar.start",
            json!({ "name": "llm", "vars": { "model_path": "/models/qwen.gguf" } }),
        )
        .await
        .expect("sidecar.start");
    assert!(started.running);
    let port = started.port.expect("ephemeral port allocated");
    assert_eq!(
        started.base_url.as_deref(),
        Some(format!("http://127.0.0.1:{port}").as_str())
    );

    let launches = backend.started_launches();
    assert_eq!(launches.len(), 1);
    assert_eq!(
        launches[0].args,
        vec![
            "--model".to_string(),
            "/models/qwen.gguf".to_string(),
            "--port".to_string(),
            port.to_string(),
            "--host".to_string(),
            "127.0.0.1".to_string(),
        ]
    );
    assert_eq!(
        launches[0].health_url.as_deref(),
        Some(format!("http://127.0.0.1:{port}/health").as_str())
    );

    // 2. Verify sidecar:log events were emitted onto the event bus
    let raw_logs = app.events_named("sidecar:log");
    assert_eq!(raw_logs.len(), 2);
    assert_eq!(raw_logs[0]["line"], "loading weights...");
    let last_log: SidecarLogEvent = app.assert_emitted("sidecar:log");
    assert_eq!(last_log.line, "listening on 127.0.0.1");

    // 3. Status & list report running daemon
    let list: Vec<SidecarStatus> = app.invoke("sidecar.list", json!({})).await.expect("list");
    assert_eq!(list.len(), 1);
    assert!(list[0].running);

    // 4. Graceful shutdown (on_exit LIFO) terminates all running sidecars with zero orphans
    assert!(backend.stopped_services().is_empty());
    app.shutdown();
    assert_eq!(backend.stopped_services(), vec!["llm".to_string()]);
}

#[cfg(all(feature = "plugin-http", feature = "plugin-vault"))]
#[tokio::test]
async fn vault_keys_are_only_sent_to_their_bound_origins() {
    use forge::plugins::{HttpPlugin, MemoryHttpTransport, MemoryVaultStore, VaultPlugin};

    let transport = MemoryHttpTransport::new()
        .with_response("https://api.openai.com/v1", 200, BTreeMap::new(), "ok")
        .with_response("https://api.other.com/v1", 200, BTreeMap::new(), "ok")
        .with_response("http://127.0.0.1:9000/v1", 200, BTreeMap::new(), "ok");
    let app = App::new()
        .configure(|cfg| {
            cfg.app.identifier = "dev.forge.vault.bind".to_string();
            cfg.http.allow_origins = vec![
                "https://api.openai.com".to_string(),
                "https://api.other.com".to_string(),
            ];
            cfg.http.allow_localhost = true;
            // A binding wins over the broader legacy allow-list.
            cfg.http.allow_vault_keys = vec!["openai".to_string()];
            cfg.http.vault_key_origins = BTreeMap::from([
                (
                    "openai".to_string(),
                    vec!["https://api.openai.com".to_string()],
                ),
                (
                    "local".to_string(),
                    vec!["http://127.0.0.1:9000".to_string()],
                ),
            ]);
            cfg.permissions.allow = vec!["http.*".to_string(), "vault.set".to_string()];
        })
        .plugin(VaultPlugin::new().with_store(MemoryVaultStore::new()))
        .plugin(HttpPlugin::with_transport(transport.clone()))
        .test_harness()
        .expect("headless boot");
    for key in ["openai", "local"] {
        app.invoke::<_, serde_json::Value>("vault.set", json!({ "key": key, "value": "s3cret" }))
            .await
            .expect("seed key");
    }

    for (key, url, permitted) in [
        ("openai", "https://api.openai.com/v1", true),
        ("openai", "https://api.other.com/v1", false),
        ("openai", "http://127.0.0.1:9000/v1", false),
        ("local", "http://127.0.0.1:9000/v1", true),
        ("local", "https://api.openai.com/v1", false),
    ] {
        let before = transport.recorded_requests().len();
        let res = app
            .invoke::<_, serde_json::Value>(
                "http.request",
                json!({ "url": url, "vault_headers": { "X-Key": format!("${{vault:{key}}}") } }),
            )
            .await;
        let sent = transport.recorded_requests().len() - before;
        if permitted {
            res.unwrap_or_else(|e| panic!("{key} -> {url} should be allowed: {e:?}"));
            assert_eq!(sent, 1);
        } else {
            let err = res.expect_err("key must not leave its bound origin");
            assert_eq!(err.code, "FORGE_PERMISSION_DENIED", "{key} -> {url}");
            assert_eq!(sent, 0, "no request may be sent for {key} -> {url}");
        }
    }
}
