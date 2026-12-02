use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use forge::http::{Method, Request, StatusCode};
use forge::{App, Channel, ForgeError, State, WindowOptions, impl_forge_schema};
use serde::{Deserialize, Serialize};
use tokio::sync::Notify;

#[derive(Debug, Clone, Deserialize, Serialize)]
struct StreamReq {
    count: usize,
}

impl_forge_schema!(
    struct StreamReq {
        count: usize,
    }
);

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
struct TokenChunk {
    index: usize,
    text: String,
}

impl_forge_schema!(
    struct TokenChunk {
        index: usize,
        text: String,
    }
);

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
struct StreamSummary {
    sent: usize,
    cancelled: bool,
}

impl_forge_schema!(
    struct StreamSummary {
        sent: usize,
        cancelled: bool,
    }
);

// ---------------------------------------------------------------------------
// 1. SPA History Fallback & HTTP Range (206 / 416)
// ---------------------------------------------------------------------------

#[tokio::test]
async fn spa_fallback_serves_index_only_for_routes_when_enabled() {
    let html = b"<!doctype html><html><head><title>SPA</title></head><body>App</body></html>";

    // Default (`spa_fallback = false`) returns 404 for unknown routes.
    let strict_app = App::new()
        .configure(|cfg| {
            cfg.with_memory_asset("/index.html", html.to_vec());
        })
        .headless()
        .unwrap();
    assert_eq!(
        strict_app.get_asset("/settings/profile").await.status,
        StatusCode::NOT_FOUND
    );

    // Enabled (`spa_fallback = true`) serves index.html with injected bootstrap script for extensionless routes,
    // while still returning 404 for missing static assets with file extensions.
    let spa_app = App::new()
        .configure(|cfg| {
            cfg.app.spa_fallback = true;
            cfg.with_memory_asset("/index.html", html.to_vec());
        })
        .headless()
        .unwrap();

    let route_res = spa_app.get_asset("/settings/profile").await;
    assert_eq!(route_res.status, StatusCode::OK);
    let body = route_res.text().unwrap();
    assert!(body.contains("/__forge/bootstrap.js"));
    assert!(body.contains("<title>SPA</title>"));

    let missing_js = spa_app.get_asset("/assets/missing.js").await;
    assert_eq!(missing_js.status, StatusCode::NOT_FOUND);

    let missing_internal = spa_app.get_asset("/__forge/unknown").await;
    assert_eq!(missing_internal.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn http_range_supports_disk_and_memory_partial_content_and_416() {
    let temp = tempfile::tempdir().unwrap();
    let payload = b"0123456789ABCDEF"; // 16 bytes
    std::fs::write(
        temp.path().join("index.html"),
        b"<html><head></head></html>",
    )
    .unwrap();
    std::fs::write(temp.path().join("clip.mp4"), payload).unwrap();

    let assets_dir = temp.path().to_path_buf();
    let disk_app = App::from_root(temp.path())
        .configure(move |cfg| {
            cfg.app.assets = assets_dir;
        })
        .headless()
        .unwrap();

    // Full GET advertises Accept-Ranges: bytes and video/mp4 MIME.
    let full = disk_app.get_asset("/clip.mp4").await;
    assert_eq!(full.status, StatusCode::OK);
    assert_eq!(full.headers.get("accept-ranges").unwrap(), "bytes");
    assert_eq!(full.headers.get("content-type").unwrap(), "video/mp4");
    assert_eq!(full.body, payload);

    // Closed range `bytes=0-3`
    let req = Request::builder()
        .method(Method::GET)
        .uri("forge://localhost/clip.mp4")
        .header("range", "bytes=0-3")
        .body(Vec::new())
        .unwrap();
    let r1 = disk_app.raw_exchange(req).await;
    assert_eq!(r1.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(r1.headers.get("content-range").unwrap(), "bytes 0-3/16");
    assert_eq!(r1.headers.get("content-length").unwrap(), "4");
    assert_eq!(r1.body, b"0123");

    // Open-ended range `bytes=10-`
    let req = Request::builder()
        .method(Method::GET)
        .uri("forge://localhost/clip.mp4")
        .header("range", "bytes=10-")
        .body(Vec::new())
        .unwrap();
    let r2 = disk_app.raw_exchange(req).await;
    assert_eq!(r2.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(r2.headers.get("content-range").unwrap(), "bytes 10-15/16");
    assert_eq!(r2.body, b"ABCDEF");

    // Suffix range `bytes=-4`
    let req = Request::builder()
        .method(Method::GET)
        .uri("forge://localhost/clip.mp4")
        .header("range", "bytes=-4")
        .body(Vec::new())
        .unwrap();
    let r3 = disk_app.raw_exchange(req).await;
    assert_eq!(r3.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(r3.headers.get("content-range").unwrap(), "bytes 12-15/16");
    assert_eq!(r3.body, b"CDEF");

    // HEAD with Range returns 206 with exact Content-Length and empty body.
    let req = Request::builder()
        .method(Method::HEAD)
        .uri("forge://localhost/clip.mp4")
        .header("range", "bytes=2-5")
        .body(Vec::new())
        .unwrap();
    let r4 = disk_app.raw_exchange(req).await;
    assert_eq!(r4.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(r4.headers.get("content-length").unwrap(), "4");
    assert!(r4.body.is_empty());

    // Out-of-bounds range returns 416 Range Not Satisfiable with `bytes */16`.
    let req = Request::builder()
        .method(Method::GET)
        .uri("forge://localhost/clip.mp4")
        .header("range", "bytes=99-120")
        .body(Vec::new())
        .unwrap();
    let r5 = disk_app.raw_exchange(req).await;
    assert_eq!(r5.status, StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(r5.headers.get("content-range").unwrap(), "bytes */16");

    // Embedded / in-memory asset range also works identically.
    let mem_app = App::new()
        .configure(|cfg| {
            cfg.with_memory_asset("/audio.mp3", payload.to_vec());
        })
        .headless()
        .unwrap();
    let req = Request::builder()
        .method(Method::GET)
        .uri("forge://localhost/audio.mp3")
        .header("range", "bytes=4-7")
        .body(Vec::new())
        .unwrap();
    let r6 = mem_app.raw_exchange(req).await;
    assert_eq!(r6.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(r6.headers.get("content-type").unwrap(), "audio/mpeg");
    assert_eq!(r6.body, b"4567");
}

// ---------------------------------------------------------------------------
// 2. Streaming IPC (Channel<T>), Cancellation & Type Export
// ---------------------------------------------------------------------------

async fn cmd_emit_tokens(
    chan: Channel<TokenChunk>,
    req: StreamReq,
) -> Result<StreamSummary, ForgeError> {
    for i in 0..req.count {
        if chan.is_cancelled() {
            return Ok(StreamSummary {
                sent: i,
                cancelled: true,
            });
        }
        chan.send(TokenChunk {
            index: i,
            text: format!("tok-{i}"),
        })?;
    }
    Ok(StreamSummary {
        sent: req.count,
        cancelled: false,
    })
}

#[tokio::test]
async fn streaming_ipc_delivers_ordered_chunks_enforces_permissions_and_exports_schema() {
    let builder = App::new()
        .configure(|cfg| {
            cfg.with_memory_asset("/index.html", b"<html><head></head></html>".to_vec());
            cfg.permissions.allow = vec!["ai.stream".into()];
        })
        .command_typed("ai.stream", cmd_emit_tokens);

    // Verify `export_commands()` captures `stream_item_ts` and `TokenChunk` interface for `forge bindings`.
    let exported = builder.export_commands().unwrap();
    let stream_cmd = exported.iter().find(|c| c.name == "ai.stream").unwrap();
    assert_eq!(stream_cmd.payload_ts.as_deref(), Some("StreamReq"));
    assert_eq!(stream_cmd.result_ts.as_deref(), Some("StreamSummary"));
    assert_eq!(stream_cmd.stream_item_ts.as_deref(), Some("TokenChunk"));
    assert!(stream_cmd.types.iter().any(|t| t.name == "TokenChunk"));

    let app = builder.headless().unwrap();

    // Calling a streaming command without `X-Forge-Stream-Id` returns 400 Bad Request.
    let err = app
        .invoke::<_, StreamSummary>("ai.stream", StreamReq { count: 2 })
        .await
        .unwrap_err();
    assert_eq!(err.code, forge::codes::INVALID_PAYLOAD);

    // Streaming invocation delivers all chunks in order plus final reply.
    let (chunks, res) = app
        .invoke_stream::<_, TokenChunk, StreamSummary>("ai.stream", StreamReq { count: 3 })
        .await;
    let summary = res.unwrap();
    assert_eq!(
        summary,
        StreamSummary {
            sent: 3,
            cancelled: false
        }
    );
    assert_eq!(
        chunks,
        vec![
            TokenChunk {
                index: 0,
                text: "tok-0".into()
            },
            TokenChunk {
                index: 1,
                text: "tok-1".into()
            },
            TokenChunk {
                index: 2,
                text: "tok-2".into()
            },
        ]
    );
}

struct WaitGate {
    started: Arc<Notify>,
}

async fn cmd_cancellable_stream(
    gate: State<WaitGate>,
    chan: Channel<TokenChunk>,
) -> Result<StreamSummary, ForgeError> {
    chan.send(TokenChunk {
        index: 0,
        text: "first".into(),
    })?;
    gate.started.notify_one();
    tokio::select! {
        _ = chan.cancelled() => {
            Ok(StreamSummary { sent: 1, cancelled: true })
        }
        _ = tokio::time::sleep(Duration::from_secs(5)) => {
            Ok(StreamSummary { sent: 1, cancelled: false })
        }
    }
}

#[tokio::test]
async fn streaming_ipc_supports_cancellation_and_blocks_cross_window_cancel() {
    let started = Arc::new(Notify::new());
    let app = Arc::new(
        App::new()
            .configure(|cfg| {
                cfg.with_memory_asset("/index.html", b"<html><head></head></html>".to_vec());
                cfg.permissions.allow = vec!["ai.wait".into(), "window.*".into()];
            })
            .state(WaitGate {
                started: Arc::clone(&started),
            })
            .command_typed("ai.wait", cmd_cancellable_stream)
            .headless()
            .unwrap(),
    );

    // Open a secondary window to verify cross-window cancel isolation.
    app.app_handle()
        .create_window(
            "settings",
            WindowOptions::new("/index.html").title("Settings"),
        )
        .unwrap();

    let app_for_task = Arc::clone(&app);
    let stream_task = tokio::spawn(async move {
        app_for_task
            .invoke_stream_with_id::<_, TokenChunk, StreamSummary>(
                "main",
                "sid-cancel-1",
                "ai.wait",
                serde_json::Value::Null,
            )
            .await
    });

    started.notified().await;

    // Secondary window cannot cancel `"main"`'s stream.
    let denied = app.cancel_stream("settings", "sid-cancel-1").await.unwrap();
    assert!(!denied);

    // Owning window `"main"` cancels cleanly.
    let ok = app.cancel_stream("main", "sid-cancel-1").await.unwrap();
    assert!(ok);

    let (chunks, res) = stream_task.await.unwrap();
    assert_eq!(chunks.len(), 1);
    assert_eq!(chunks[0].text, "first");
    assert_eq!(
        res.unwrap(),
        StreamSummary {
            sent: 1,
            cancelled: true
        }
    );
}

// ---------------------------------------------------------------------------
// 3. Graceful Shutdown (on_exit / ShutdownContext / app:before-quit)
// ---------------------------------------------------------------------------

#[test]
fn graceful_shutdown_runs_on_exit_hooks_lifo_with_panic_containment() {
    let order = Arc::new(Mutex::new(Vec::<&'static str>::new()));
    let async_ran = Arc::new(AtomicBool::new(false));

    let o1 = Arc::clone(&order);
    let o2 = Arc::clone(&order);
    let o3 = Arc::clone(&order);
    let async_flag = Arc::clone(&async_ran);

    let app = App::new()
        .configure(|cfg| {
            cfg.with_memory_asset("/index.html", b"<html><head></head></html>".to_vec());
        })
        .state(Arc::clone(&order))
        .on_exit(move |ctx| {
            // Verify ShutdownContext::state<T>() and block_on(...) work before Tokio drops.
            assert!(ctx.state::<Arc<Mutex<Vec<&'static str>>>>().is_some());
            let flag = Arc::clone(&async_flag);
            ctx.block_on(async move {
                tokio::task::yield_now().await;
                flag.store(true, Ordering::SeqCst);
            });
            o1.lock().unwrap().push("first-registered");
        })
        .on_exit(move |_| {
            o2.lock().unwrap().push("panicking-hook");
            panic!("simulated cleanup panic");
        })
        .setup(move |ctx| {
            ctx.on_exit(move |_| {
                o3.lock().unwrap().push("setup-registered");
            });
            Ok(())
        })
        .headless()
        .unwrap();

    // Calling quit() emits `app:before-quit` to open windows.
    app.app_handle().quit();
    let events = app.take_emitted_events();
    assert!(events.iter().any(|(name, _)| name == "app:before-quit"));

    app.shutdown();

    assert!(async_ran.load(Ordering::SeqCst));
    assert_eq!(
        *order.lock().unwrap(),
        vec!["setup-registered", "panicking-hook", "first-registered"]
    );
}

// ---------------------------------------------------------------------------
// 4. ShellPlugin live streaming (`shell.stream`) & LogPlugin + Crash Reporting
// ---------------------------------------------------------------------------

#[cfg(feature = "plugin-shell")]
#[tokio::test]
async fn shell_plugin_streams_output_via_recorded_executor() {
    use forge::manifest::ShellCommandRule;
    use forge::plugins::{
        RecordedShellExecutor, ShellPlugin, ShellStreamEvent, ShellStreamSummary,
    };

    let recorded = RecordedShellExecutor::new().with_output(0, "line-a\nline-b\n", "warn-1\n");
    let app = App::new()
        .configure(|cfg| {
            cfg.with_memory_asset("/index.html", b"<html><head></head></html>".to_vec());
            cfg.permissions.allow = vec!["shell.*".into()];
            cfg.shell.commands.push(ShellCommandRule {
                name: "demo".into(),
                program: "echo".into(),
                args: vec!["${arg}".into()],
                sidecar: false,
                allow_flags: false,
            });
        })
        .plugin(ShellPlugin::new().with_executor(recorded.clone()))
        .headless()
        .unwrap();

    let (events, res) = app
        .invoke_stream::<_, ShellStreamEvent, ShellStreamSummary>(
            "shell.stream",
            serde_json::json!({ "name": "demo", "args": ["hello"] }),
        )
        .await;

    assert_eq!(
        res.unwrap(),
        ShellStreamSummary {
            code: 0,
            cancelled: false
        }
    );
    assert_eq!(events.len(), 4);
    assert_eq!(events[0].stream, "stdout");
    assert_eq!(events[0].line.as_deref(), Some("line-a"));
    assert_eq!(events[1].line.as_deref(), Some("line-b"));
    assert_eq!(events[2].stream, "stderr");
    assert_eq!(events[2].line.as_deref(), Some("warn-1"));
    assert_eq!(events[3].stream, "exit");
    assert_eq!(events[3].code, Some(0));
    assert_eq!(recorded.calls().len(), 1);
}

#[cfg(feature = "plugin-log")]
#[tokio::test]
async fn log_plugin_filters_levels_flushes_on_shutdown_and_logs_caught_ipc_panics() {
    use forge::LogLevel;
    use forge::plugins::{LogEntry, LogPlugin, MemoryLogSink};

    async fn panicking_cmd() -> Result<(), ForgeError> {
        panic!("boom inside handler");
    }

    let sink = Arc::new(MemoryLogSink::new());
    let app = App::new()
        .configure(|cfg| {
            cfg.with_memory_asset("/index.html", b"<html><head></head></html>".to_vec());
            cfg.permissions.allow = vec!["log.*".into(), "boom".into()];
            cfg.logging.level = LogLevel::Warn;
            cfg.logging.to_stderr = false;
        })
        .plugin(LogPlugin::with_sink(
            Arc::clone(&sink) as Arc<dyn forge::plugins::LogSink>
        ))
        .command("boom", panicking_cmd)
        .headless()
        .unwrap();

    // Debug/Info entries are filtered out when `logging.level = Warn`.
    app.invoke::<_, ()>(
        "log.write",
        serde_json::json!({ "level": "info", "message": "ignored info" }),
    )
    .await
    .unwrap();
    app.invoke::<_, ()>(
        "log.write",
        serde_json::json!({ "level": "warn", "target": "ui", "message": "disk low" }),
    )
    .await
    .unwrap();

    // Caught IPC panic is automatically recorded by Logger.
    let err = app.invoke_unit::<()>("boom").await.unwrap_err();
    assert_eq!(err.code, forge::codes::HANDLER_PANIC);

    let recent: Vec<LogEntry> = app
        .invoke("log.recent", serde_json::json!({ "limit": 10 }))
        .await
        .unwrap();
    assert_eq!(recent.len(), 2);
    assert_eq!(recent[0].message, "disk low");
    assert_eq!(recent[1].target, "forge::ipc");
    assert!(recent[1].message.contains("boom inside handler"));

    assert_eq!(sink.flush_count(), 0);
    app.shutdown();
    assert_eq!(sink.flush_count(), 1);
}

#[cfg(feature = "plugin-log")]
#[tokio::test]
async fn rolling_file_log_sink_rotates_files_and_writes_crash_reports() {
    use forge::LogLevel;
    use forge::plugins::{LogPathRes, LogPlugin, Logger};

    let temp = tempfile::tempdir().unwrap();
    let app = App::new()
        .configure(|cfg| {
            cfg.with_memory_asset("/index.html", b"<html><head></head></html>".to_vec());
            cfg.permissions.allow = vec!["log.*".into(), "trigger_crash".into()];
            cfg.logging.level = LogLevel::Info;
            cfg.logging.to_stderr = false;
            cfg.logging.max_file_bytes = 1024;
            cfg.logging.max_files = 3;
        })
        .plugin(LogPlugin::with_dir(temp.path()))
        .command("trigger_crash", |logger: State<Logger>| async move {
            let path = logger
                .record_crash("worker-1", Some("src/main.rs:42:5"), "fatal test panic")
                .map_err(|e| ForgeError::internal("LOG_ERR", e))?;
            Ok::<_, ForgeError>(path.map(|p| p.display().to_string()))
        })
        .headless()
        .unwrap();

    let path_res: LogPathRes = app.invoke_unit("log.path").await.unwrap();
    assert!(path_res.dir.is_some());

    // Write enough bytes to trigger rolling rotation (`app.log` -> `app.log.1`).
    let chunk = "x".repeat(400);
    for i in 0..6 {
        app.invoke::<_, ()>(
            "log.write",
            serde_json::json!({ "level": "info", "message": format!("entry-{i}-{chunk}") }),
        )
        .await
        .unwrap();
    }

    assert!(temp.path().join("app.log").is_file());
    assert!(temp.path().join("app.log.1").is_file());

    let crash_path: Option<String> = app.invoke_unit("trigger_crash").await.unwrap();
    let crash_file = std::path::PathBuf::from(crash_path.expect("crash report path"));
    assert!(crash_file.is_file());
    let contents = std::fs::read_to_string(&crash_file).unwrap();
    assert!(contents.contains("FORGE CRASH REPORT"));
    assert!(contents.contains("fatal test panic"));
    assert!(contents.contains("backtrace:"));

    app.shutdown();
}
