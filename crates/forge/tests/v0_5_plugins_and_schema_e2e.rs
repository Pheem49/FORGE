#![cfg(all(
    feature = "plugin-vault",
    feature = "plugin-shell",
    feature = "plugin-shortcut",
    feature = "plugin-fs"
))]

use std::path::PathBuf;

use forge::manifest::ShellCommandRule;
#[cfg(unix)]
use forge::plugins::OsShellExecutor;
use forge::plugins::{
    AppFsPlugin, GlobalShortcutPlugin, MemoryVaultStore, RecordedShellExecutor, ShellOutput,
    ShellPlugin, ShellSpawnResult, VaultPlugin,
};
use forge::{
    App, ErrorKind, ForgeError, MenuConfig, MenuItemConfig, RawBytes, RuntimeKind, SubmenuConfig,
    TrayConfig, codes, impl_forge_schema,
};
use http::{Method, Request, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Deserialize, Serialize)]
struct SearchNotesReq {
    query: String,
    limit: Option<u32>,
    #[serde(default)]
    include_archived: bool,
}

impl_forge_schema!(struct SearchNotesReq {
    query: String,
    limit: Option<u32>,
    include_archived?: bool,
});

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum SortOrder {
    Recent,
    Alphabetical,
}

impl_forge_schema!(enum SortOrder {
    "recent",
    "alphabetical",
});

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
struct SearchNotesReply {
    matches: Vec<String>,
    sort: SortOrder,
}

impl_forge_schema!(
    struct SearchNotesReply {
        matches: Vec<String>,
        sort: SortOrder,
    }
);

async fn search_notes(req: SearchNotesReq) -> Result<SearchNotesReply, ForgeError> {
    if req.query.trim().is_empty() {
        return Err(ForgeError::bad_request(
            codes::INVALID_PAYLOAD,
            "query required",
        ));
    }
    let max = req.limit.unwrap_or(10) as usize;
    let mut items = vec![format!("match:{}", req.query)];
    if req.include_archived {
        items.push("archived:note".into());
    }
    items.truncate(max);
    Ok(SearchNotesReply {
        matches: items,
        sort: SortOrder::Recent,
    })
}

async fn untyped_echo(val: Value) -> Result<Value, std::convert::Infallible> {
    Ok(val)
}

async fn binary_hash_stub(bytes: RawBytes) -> Result<RawBytes, std::convert::Infallible> {
    Ok(RawBytes(vec![bytes.len() as u8]))
}

#[tokio::test]
async fn vault_plugin_crud_validation_and_app_identifier_isolation() {
    let shared_store = MemoryVaultStore::new();

    let app_a = App::new()
        .configure(|cfg| {
            cfg.app.identifier = "dev.forge.alpha".into();
            cfg.permissions.allow = vec!["vault.*".into()];
            cfg.with_memory_asset("/index.html", b"<h1>Alpha</h1>".to_vec());
        })
        .plugin(VaultPlugin::new().with_store(shared_store.clone()))
        .headless()
        .unwrap();

    let app_b = App::new()
        .configure(|cfg| {
            cfg.app.identifier = "dev.forge.beta".into();
            cfg.permissions.allow = vec!["vault.*".into()];
            cfg.with_memory_asset("/index.html", b"<h1>Beta</h1>".to_vec());
        })
        .plugin(VaultPlugin::new().with_store(shared_store))
        .headless()
        .unwrap();

    // Missing key returns None
    let missing: Option<String> = app_a
        .invoke("vault.get", json!({ "key": "api_token" }))
        .await
        .unwrap();
    assert_eq!(missing, None);

    // Store secret in app_a
    let (): () = app_a
        .invoke(
            "vault.set",
            json!({ "key": "api_token", "value": "sk_live_secret_123" }),
        )
        .await
        .unwrap();

    // Readable in app_a, isolated from app_b
    let fetched_a: Option<String> = app_a
        .invoke("vault.get", json!({ "key": "api_token" }))
        .await
        .unwrap();
    assert_eq!(fetched_a.as_deref(), Some("sk_live_secret_123"));

    let fetched_b: Option<String> = app_b
        .invoke("vault.get", json!({ "key": "api_token" }))
        .await
        .unwrap();
    assert_eq!(fetched_b, None);

    // Delete returns true once, then false
    let deleted_first: bool = app_a
        .invoke("vault.delete", json!({ "key": "api_token" }))
        .await
        .unwrap();
    assert!(deleted_first);
    let deleted_second: bool = app_a
        .invoke("vault.delete", json!({ "key": "api_token" }))
        .await
        .unwrap();
    assert!(!deleted_second);

    // Empty and null-byte keys are rejected with 400 FORGE_INVALID_PAYLOAD
    let empty_err = app_a
        .invoke::<_, Option<String>>("vault.get", json!({ "key": "   " }))
        .await
        .unwrap_err();
    assert_eq!(empty_err.code, codes::INVALID_PAYLOAD);

    let nul_err = app_a
        .invoke::<_, ()>("vault.set", json!({ "key": "bad\0key", "value": "x" }))
        .await
        .unwrap_err();
    assert_eq!(nul_err.code, codes::INVALID_PAYLOAD);
}

#[tokio::test]
async fn shell_plugin_enforces_allowlist_templates_flag_blocking_and_sidecar_sandbox() {
    let temp = tempfile::tempdir().unwrap();
    let sidecar_dir = temp.path().join("bin");
    std::fs::create_dir_all(&sidecar_dir).unwrap();
    let sidecar_bin = sidecar_dir.join("forge-worker");
    std::fs::write(&sidecar_bin, b"#!/bin/sh\necho ok\n").unwrap();

    let outside_bin = temp.path().join("outside-evil");
    std::fs::write(&outside_bin, b"#!/bin/sh\necho evil\n").unwrap();

    let recorder = RecordedShellExecutor::new()
        .with_output(0, "M Cargo.toml\n", "")
        .with_pid(9001);

    let app = App::new()
        .configure(|cfg| {
            cfg.permissions.allow = vec!["shell.*".into()];
            cfg.with_memory_asset("/index.html", b"<h1>Shell</h1>".to_vec());
            cfg.shell.commands = vec![
                ShellCommandRule {
                    name: "git-status".into(),
                    program: PathBuf::from("git"),
                    args: vec!["status".into(), "--short".into(), "${arg}".into()],
                    sidecar: false,
                    allow_flags: false,
                },
                ShellCommandRule {
                    name: "worker-job".into(),
                    program: PathBuf::from("forge-worker"),
                    args: vec!["--input".into(), "${arg}".into()],
                    sidecar: true,
                    allow_flags: false,
                },
                ShellCommandRule {
                    name: "escape-attempt".into(),
                    program: PathBuf::from("../outside-evil"),
                    args: vec![],
                    sidecar: true,
                    allow_flags: false,
                },
            ];
        })
        .plugin(
            ShellPlugin::new()
                .with_executor(recorder.clone())
                .with_sidecar_dir(&sidecar_dir),
        )
        .headless()
        .unwrap();

    // 1. Valid template call substitutes ${arg} cleanly
    let out: ShellOutput = app
        .invoke(
            "shell.execute",
            json!({ "name": "git-status", "args": ["crates/forge"] }),
        )
        .await
        .unwrap();
    assert_eq!(out.code, 0);
    assert_eq!(out.stdout, "M Cargo.toml\n");

    // 2. Undeclared command is rejected with 403 FORGE_PERMISSION_DENIED
    let undeclared_err = app
        .invoke::<_, ShellOutput>("shell.execute", json!({ "name": "rm-rf", "args": [] }))
        .await
        .unwrap_err();
    assert_eq!(undeclared_err.kind(), ErrorKind::Forbidden);
    assert_eq!(undeclared_err.code, codes::PERMISSION_DENIED);

    // 3. Leading `-flag` injection in ${arg} is rejected when `allow_flags = false`
    let flag_err = app
        .invoke::<_, ShellOutput>(
            "shell.execute",
            json!({ "name": "git-status", "args": ["--upload-pack=evil"] }),
        )
        .await
        .unwrap_err();
    assert_eq!(flag_err.kind(), ErrorKind::BadRequest);
    assert_eq!(flag_err.code, codes::INVALID_PAYLOAD);

    // 4. Arity mismatch (0 args instead of 1) is rejected
    let arity_err = app
        .invoke::<_, ShellOutput>("shell.execute", json!({ "name": "git-status", "args": [] }))
        .await
        .unwrap_err();
    assert_eq!(arity_err.code, codes::INVALID_PAYLOAD);

    // 5. Sidecar inside canonical `sidecar_dir` resolves and spawns cleanly
    let spawned: ShellSpawnResult = app
        .invoke(
            "shell.spawn",
            json!({ "name": "worker-job", "args": ["report.json"] }),
        )
        .await
        .unwrap();
    assert_eq!(spawned.pid, 9001);

    let recorded = recorder.calls();
    assert_eq!(recorded.len(), 2);
    assert_eq!(recorded[0].args, vec!["status", "--short", "crates/forge"]);
    assert_eq!(recorded[1].program, sidecar_bin.canonicalize().unwrap());
    assert_eq!(recorded[1].args, vec!["--input", "report.json"]);

    // 6. Sidecar path traversal (`../outside-evil`) is blocked by Sandbox
    let escape_err = app
        .invoke::<_, ShellOutput>("shell.execute", json!({ "name": "escape-attempt" }))
        .await
        .unwrap_err();
    assert_eq!(escape_err.kind(), ErrorKind::Forbidden);

    // 7. Real OsShellExecutor executes direct argv without invoking a shell interpreter
    #[cfg(unix)]
    {
        let real_app = App::new()
            .configure(|cfg| {
                cfg.permissions.allow = vec!["shell.*".into()];
                cfg.with_memory_asset("/index.html", b"<h1>RealShell</h1>".to_vec());
                cfg.shell.commands = vec![ShellCommandRule {
                    name: "safe-echo".into(),
                    program: PathBuf::from("/bin/echo"),
                    args: vec!["hello".into(), "${arg}".into()],
                    sidecar: false,
                    allow_flags: false,
                }];
            })
            .plugin(ShellPlugin::new().with_executor(OsShellExecutor::new()))
            .headless()
            .unwrap();

        // Shell metacharacters are passed literally via argv — never interpreted by `/bin/sh`!
        let res: ShellOutput = real_app
            .invoke(
                "shell.execute",
                json!({ "name": "safe-echo", "args": ["$(whoami); id"] }),
            )
            .await
            .unwrap();
        assert_eq!(res.code, 0);
        assert_eq!(res.stdout.trim(), "hello $(whoami); id");
    }
}

#[tokio::test]
async fn native_file_drop_and_cef_two_phase_gate_prevent_js_path_spoofing() {
    let app = App::new()
        .configure(|cfg| {
            cfg.runtime.default = RuntimeKind::Cef;
            cfg.with_memory_asset(
                "/index.html",
                b"<!doctype html><html><head></head><body>Drop Zone</body></html>".to_vec(),
            );
        })
        .headless()
        .unwrap();

    // Extract capability launch token from `/__forge/bootstrap.js` so we can exercise raw IPC gates
    let boot = app.get_asset("/__forge/bootstrap.js").await;
    assert_eq!(boot.status, StatusCode::OK);
    let boot_str = boot.text().unwrap();
    let token = boot_str
        .split("const TOKEN = \"")
        .nth(1)
        .and_then(|s| s.split('"').next())
        .expect("bootstrap token present")
        .to_string();

    // 1. Direct WebView-style file hover -> drop -> cancel lifecycle
    let p1 = PathBuf::from("/tmp/diagram.svg");
    app.simulate_file_hover(vec![p1.clone()]);
    app.simulate_file_drop(vec![p1.clone()]);
    app.simulate_file_hover_cancelled();

    let events = app.take_emitted_events();
    assert_eq!(events.len(), 3);
    assert_eq!(events[0].0, "window:file-hover");
    assert_eq!(events[0].1["paths"][0], "/tmp/diagram.svg");
    assert_eq!(events[1].0, "window:file-drop");
    assert_eq!(events[1].1["paths"][0], "/tmp/diagram.svg");
    assert_eq!(events[2].0, "window:file-hover-cancelled");
    assert_eq!(events[2].1, Value::Null);

    // 2. CEF two-phase drop: OS `on_drag_enter` caches real paths; untrusted JS tries to spoof `/etc/shadow`
    let real_os_file = PathBuf::from("/home/user/notes.md");
    app.simulate_file_hover_for("main", vec![real_os_file]);
    let _ = app.take_emitted_events(); // clear hover event

    let spoofed_req = Request::builder()
        .method(Method::POST)
        .uri("forge://localhost/__forge_ipc/__forge_complete_file_drop")
        .header("content-type", "application/json")
        .header("x-forge-token", &token)
        .header("sec-fetch-site", "same-origin")
        .body(serde_json::to_vec(&json!({ "paths": ["/etc/shadow"] })).unwrap())
        .unwrap();

    let drop_res = app.raw_exchange(spoofed_req).await;
    assert_eq!(drop_res.status, StatusCode::OK);

    let cef_events = app.take_emitted_events();
    assert_eq!(cef_events.len(), 1);
    assert_eq!(cef_events[0].0, "window:file-drop");
    // Must emit ONLY the OS-cached path, ignoring the spoofed JS payload!
    assert_eq!(cef_events[0].1, json!({ "paths": ["/home/user/notes.md"] }));

    // Replaying `__forge_complete_file_drop` without an active OS drag emits nothing
    let replay_req = Request::builder()
        .method(Method::POST)
        .uri("forge://localhost/__forge_ipc/__forge_complete_file_drop")
        .header("content-type", "application/json")
        .header("x-forge-token", &token)
        .header("sec-fetch-site", "same-origin")
        .body(b"null".to_vec())
        .unwrap();
    let replay_res = app.raw_exchange(replay_req).await;
    assert_eq!(replay_res.status, StatusCode::OK);
    assert!(app.take_emitted_events().is_empty());
}

#[tokio::test]
async fn cef_runtime_parity_supports_tray_menu_and_global_shortcuts() {
    let app = App::new()
        .configure(|cfg| {
            cfg.runtime.default = RuntimeKind::Cef;
            cfg.permissions.allow = vec!["shortcut.*".into()];
            cfg.with_memory_asset("/index.html", b"<h1>CEF Parity</h1>".to_vec());
        })
        .plugin(GlobalShortcutPlugin::new().with_shortcut("CmdOrCtrl+Shift+P"))
        .headless()
        .expect("CEF app with GlobalShortcutPlugin should initialize without 501 error");

    // Tray & Menu succeed on CEF runtime
    app.app_handle()
        .set_tray(TrayConfig {
            tooltip: Some("CEF Parity Tray".into()),
            menu: vec![MenuItemConfig {
                id: Some("tray.open".into()),
                label: Some("Open".into()),
                enabled: true,
                separator: false,
                accelerator: None,
            }],
            icon: None,
        })
        .expect("CEF set_tray succeeds");

    app.app_handle()
        .set_menu(MenuConfig {
            submenu: vec![SubmenuConfig {
                label: "File".into(),
                items: vec![MenuItemConfig {
                    id: Some("file.save".into()),
                    label: Some("Save".into()),
                    accelerator: Some("CmdOrCtrl+S".into()),
                    enabled: true,
                    separator: false,
                }],
            }],
        })
        .expect("CEF set_menu succeeds");

    app.click_menu("file.save");
    app.click_tray("tray.open");

    // Global shortcuts register, list, trigger, and unregister on CEF runtime
    let (): () = app
        .invoke("shortcut.register", json!({ "accelerator": "Alt+Space" }))
        .await
        .expect("CEF shortcut.register succeeds");

    let shortcuts: Vec<String> = app.invoke_unit("shortcut.list").await.unwrap();
    assert_eq!(shortcuts.len(), 2);

    app.trigger_shortcut("Alt+Space");
    let events = app.take_emitted_events();
    assert!(
        events
            .iter()
            .any(|(e, p)| e == "menu:click" && p["id"] == "file.save")
    );
    assert!(
        events
            .iter()
            .any(|e| e.0 == "tray:click" && e.1["id"] == "tray.open")
    );
    assert!(
        events
            .iter()
            .any(|(e, p)| e == "shortcut:triggered" && p["accelerator"] == "Alt+Space")
    );
}

#[test]
fn command_typed_exports_full_typescript_schemas_and_coexists_with_untyped_commands() {
    let temp = tempfile::tempdir().unwrap();
    let app = App::new()
        .plugin(VaultPlugin::new().with_store(MemoryVaultStore::new()))
        .plugin(AppFsPlugin::with_root(temp.path()))
        .command_typed("notes.search", search_notes)
        .command_typed("notes.hash", binary_hash_stub)
        .command("legacy.echo", untyped_echo);

    let exported = app.export_commands().unwrap();

    let notes_cmd = exported
        .iter()
        .find(|c| c.name == "notes.search")
        .expect("notes.search exported");
    assert!(!notes_cmd.builtin);
    assert_eq!(notes_cmd.payload_ts.as_deref(), Some("SearchNotesReq"));
    assert_eq!(notes_cmd.result_ts.as_deref(), Some("SearchNotesReply"));
    assert!(notes_cmd.types.iter().any(|t| t.name == "SearchNotesReq"));
    assert!(notes_cmd.types.iter().any(|t| t.name == "SearchNotesReply"));
    assert!(notes_cmd.types.iter().any(|t| t.name == "SortOrder"));

    let bin_cmd = exported
        .iter()
        .find(|c| c.name == "notes.hash")
        .expect("notes.hash exported");
    assert_eq!(bin_cmd.payload_ts.as_deref(), Some("Uint8Array"));
    assert_eq!(bin_cmd.result_ts.as_deref(), Some("Uint8Array"));

    let vault_get = exported
        .iter()
        .find(|c| c.name == "vault.get")
        .expect("vault.get exported");
    assert_eq!(vault_get.payload_ts.as_deref(), Some("VaultKeyReq"));
    assert_eq!(vault_get.result_ts.as_deref(), Some("string | null"));

    let win_min = exported
        .iter()
        .find(|c| c.name == "window.minimize")
        .expect("window.minimize builtin exported");
    assert!(win_min.builtin);
    assert_eq!(win_min.payload_ts.as_deref(), Some("MinimizeReq | null"));
    assert_eq!(win_min.result_ts.as_deref(), Some("void"));

    let legacy = exported
        .iter()
        .find(|c| c.name == "legacy.echo")
        .expect("legacy.echo exported");
    assert_eq!(legacy.payload_ts, None);
    assert_eq!(legacy.result_ts, None);
}
