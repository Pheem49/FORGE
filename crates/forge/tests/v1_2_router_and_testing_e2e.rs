use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use forge::{
    App, CommandContext, CommandMiddleware, CommandOutcome, ForgeError, Router, State,
    WindowHandle, impl_forge_schema,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Default)]
struct NotesRepo {
    items: Mutex<Vec<String>>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
struct AddNoteReq {
    text: String,
}
impl_forge_schema!(
    struct AddNoteReq {
        text: String,
    }
);

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
struct NoteAddedEvent {
    text: String,
    total: usize,
}
impl_forge_schema!(
    struct NoteAddedEvent {
        text: String,
        total: usize,
    }
);

async fn notes_add(
    repo: State<NotesRepo>,
    win: WindowHandle,
    req: AddNoteReq,
) -> Result<usize, ForgeError> {
    let mut guard = repo.items.lock().unwrap();
    guard.push(req.text.clone());
    let total = guard.len();
    win.emit(
        "notes:added",
        NoteAddedEvent {
            text: req.text,
            total,
        },
    )?;
    Ok(total)
}

async fn notes_list(repo: State<NotesRepo>) -> Result<Vec<String>, ForgeError> {
    Ok(repo.items.lock().unwrap().clone())
}

async fn health_ping() -> Result<String, ForgeError> {
    Ok("pong".to_string())
}

type AfterRecord = (String, u16, Option<String>);

struct AuditLayer {
    block_command: Option<&'static str>,
    before_calls: Arc<AtomicUsize>,
    after_records: Arc<Mutex<Vec<AfterRecord>>>,
}

impl CommandMiddleware for AuditLayer {
    fn before(&self, ctx: &CommandContext<'_>) -> Result<(), ForgeError> {
        self.before_calls.fetch_add(1, Ordering::SeqCst);
        if self.block_command == Some(ctx.command) {
            return Err(ForgeError::forbidden("MW_BLOCKED", "blocked by middleware"));
        }
        Ok(())
    }

    fn after(&self, ctx: &CommandContext<'_>, outcome: &CommandOutcome) {
        self.after_records.lock().unwrap().push((
            ctx.command.to_string(),
            outcome.status.as_u16(),
            outcome.error_code.clone(),
        ));
    }
}

#[tokio::test]
async fn axum_style_router_nesting_merging_middleware_and_test_harness_work_end_to_end() {
    let before_calls = Arc::new(AtomicUsize::new(0));
    let after_records = Arc::new(Mutex::new(Vec::new()));
    let router_exit_ran = Arc::new(AtomicBool::new(false));
    let exit_flag = Arc::clone(&router_exit_ran);

    let notes_router = Router::new()
        .state(NotesRepo::default())
        .command_typed("add", notes_add)
        .command_typed("list", notes_list)
        .on_exit(move |_| {
            exit_flag.store(true, Ordering::SeqCst);
        });

    let api_v1 = Router::new().nest("notes", notes_router);
    let health_router = Router::new().command_typed("health", health_ping);

    // Notice: no disk `./ui` directory required when using `App::test_harness()`!
    let app = App::from_root("/nonexistent/test-root")
        .configure(|cfg| {
            cfg.permissions.allow = vec!["v1.notes.*".into(), "health".into()];
        })
        .nest("v1", api_v1)
        .merge(health_router)
        .layer(AuditLayer {
            block_command: Some("health"),
            before_calls: Arc::clone(&before_calls),
            after_records: Arc::clone(&after_records),
        })
        .test_harness()
        .expect("test_harness must boot with automatic memory UI fallback");

    // 1. Introspection & declarative permission assertions
    let cmds = app.registered_commands();
    assert!(cmds.iter().any(|c| c == "v1.notes.add"));
    assert!(cmds.iter().any(|c| c == "v1.notes.list"));
    assert!(cmds.iter().any(|c| c == "health"));
    app.assert_allowed("v1.notes.add");
    app.assert_allowed("health");
    app.assert_denied("shell.execute");

    // 2. Invoke nested commands + verify typed `assert_emitted` + `events_named`
    let count: usize = app
        .invoke("v1.notes.add", json!({ "text": "Hello Axum-style FORGE" }))
        .await
        .expect("v1.notes.add");
    assert_eq!(count, 1);

    let ev: NoteAddedEvent = app.assert_emitted("notes:added");
    assert_eq!(
        ev,
        NoteAddedEvent {
            text: "Hello Axum-style FORGE".to_string(),
            total: 1
        }
    );
    assert_eq!(app.events_named("notes:added").len(), 1);

    let list: Vec<String> = app.invoke_unit("v1.notes.list").await.expect("list");
    assert_eq!(list, vec!["Hello Axum-style FORGE".to_string()]);

    // 3. Middleware `before` short-circuit + `after` always runs
    let mw_err = app
        .invoke_unit::<String>("health")
        .await
        .expect_err("middleware must block health");
    assert_eq!(mw_err.code, "MW_BLOCKED");
    assert_eq!(before_calls.load(Ordering::SeqCst), 3);

    let after = after_records.lock().unwrap().clone();
    assert_eq!(after.len(), 3);
    assert_eq!(after[0], ("v1.notes.add".to_string(), 200, None));
    assert_eq!(after[1], ("v1.notes.list".to_string(), 200, None));
    assert_eq!(
        after[2],
        ("health".to_string(), 403, Some("MW_BLOCKED".to_string()))
    );

    // 4. Deterministic IPC trace recorded on HeadlessApp
    let trace = app.ipc_trace();
    assert_eq!(trace.len(), 3);
    assert_eq!(trace[0].command, "v1.notes.add");
    assert_eq!(trace[0].status, 200);
    assert_eq!(trace[2].command, "health");
    assert_eq!(trace[2].error_code.as_deref(), Some("MW_BLOCKED"));
    app.clear_ipc_trace();
    assert!(app.ipc_trace().is_empty());

    // 5. Router exit hooks run cleanly on shutdown
    app.shutdown();
    assert!(router_exit_ran.load(Ordering::SeqCst));
}

#[test]
fn invalid_router_nest_prefix_fails_fast() {
    let bad = Router::new().command_typed("ping", health_ping);
    let err = App::from_root("/nonexistent")
        .nest("__forge_bad", bad)
        .test_harness()
        .err()
        .expect("reserved prefix must fail fast");
    assert!(err.to_string().contains("invalid router nest prefix"));
}

struct SamplePlugin;

impl forge::Plugin for SamplePlugin {
    fn apply(self, app: App) -> App {
        app.state(42u32)
            .command("answer", |n: State<u32>| async move {
                Ok::<u32, ForgeError>(*n)
            })
    }
}

#[tokio::test]
async fn router_plugin_bundles_state_and_commands_cleanly() {
    let feature = Router::new().plugin(SamplePlugin);
    let app = App::from_root("/nonexistent")
        .configure(|cfg| {
            cfg.permissions.allow = vec!["feature.*".to_string()];
        })
        .nest("feature", feature)
        .test_harness()
        .expect("boot with router plugin");

    let val: u32 = app.invoke_unit("feature.answer").await.expect("invoke");
    assert_eq!(val, 42);
}
