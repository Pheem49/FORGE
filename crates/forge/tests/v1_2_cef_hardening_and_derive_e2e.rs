use std::path::PathBuf;

use forge::manifest::{
    CefSandboxDecision, CefSandboxMode, CefSandboxStatus, Manifest, decide_cef_sandbox,
    evaluate_linux_sandbox_probe,
};
use forge::{
    App, CHROMIUM_MAJOR_VERSION, DEFAULT_CEF_VERSION, RuntimeEngine, RuntimeKind, RuntimeSource,
};
use serde_json::Value;

#[test]
fn per_os_runtime_config_resolves_cleanly() {
    let manifest = Manifest::parse(
        r#"
[app]
name = "hybrid-app"

[runtime]
default = "webview"
linux = "cef"
windows = "webview"
macos = "webview"

[runtime.cef]
sandbox = "enforce"
version = "156.7.0+156.0.31"
"#,
    )
    .expect("valid manifest");

    assert_eq!(manifest.runtime.default, RuntimeKind::Webview);
    assert_eq!(manifest.runtime.resolve_for_os("linux"), RuntimeKind::Cef);
    assert_eq!(
        manifest.runtime.resolve_for_os("windows"),
        RuntimeKind::Webview
    );
    assert_eq!(
        manifest.runtime.resolve_for_os("macos"),
        RuntimeKind::Webview
    );
    assert_eq!(
        manifest.runtime.resolve_for_os("freebsd"),
        RuntimeKind::Webview
    );
    assert_eq!(manifest.runtime.cef.sandbox, CefSandboxMode::Enforce);
    assert_eq!(manifest.runtime.effective_cef_version(), "156.7.0+156.0.31");
    assert!(manifest.runtime.is_hybrid());

    // Verify RuntimeEngine + is_chromium() + detailed resolution precedence
    let linux_res = manifest.runtime.resolve_detailed("linux", None, None);
    assert_eq!(linux_res.kind, RuntimeKind::Cef);
    assert_eq!(linux_res.engine, RuntimeEngine::Cef);
    assert!(linux_res.is_chromium);
    assert_eq!(linux_res.source, RuntimeSource::OsOverrideLinux);

    let win_res = manifest.runtime.resolve_detailed("windows", None, None);
    assert_eq!(win_res.kind, RuntimeKind::Webview);
    assert_eq!(win_res.engine, RuntimeEngine::WebView2);
    assert!(win_res.is_chromium);
    assert_eq!(win_res.source, RuntimeSource::OsOverrideWindows);

    let mac_res = manifest.runtime.resolve_detailed("macos", None, None);
    assert_eq!(mac_res.kind, RuntimeKind::Webview);
    assert_eq!(mac_res.engine, RuntimeEngine::WkWebView);
    assert!(!mac_res.is_chromium);
    assert_eq!(mac_res.source, RuntimeSource::OsOverrideMacos);

    // Precedence: CLI flag > env var > per-OS override > default
    let env_over = manifest
        .runtime
        .resolve_detailed("linux", None, Some(RuntimeKind::Webview));
    assert_eq!(env_over.engine, RuntimeEngine::WebKitGtk);
    assert!(!env_over.is_chromium);
    assert_eq!(env_over.source, RuntimeSource::EnvVar);

    let cli_over = manifest.runtime.resolve_detailed(
        "macos",
        Some(RuntimeKind::Cef),
        Some(RuntimeKind::Webview),
    );
    assert_eq!(cli_over.engine, RuntimeEngine::Cef);
    assert!(cli_over.is_chromium);
    assert_eq!(cli_over.source, RuntimeSource::CliFlag);

    let matrix = manifest.runtime.matrix_for_host("linux");
    assert_eq!(matrix.len(), 3);
    assert!(matrix[0].is_current_host);
    assert!(!matrix[1].is_current_host);
    assert!(!matrix[2].is_current_host);
}

#[tokio::test]
async fn bootstrap_script_exposes_concrete_engine_and_is_chromium() {
    let app = App::new()
        .configure(|cfg| {
            cfg.with_memory_asset("/index.html", b"<!doctype html>".to_vec());
            cfg.runtime.default = RuntimeKind::Cef;
        })
        .headless()
        .expect("headless cef");

    let res = app.get_asset("/__forge/bootstrap.js").await;
    assert_eq!(res.status, 200);
    let js = String::from_utf8(res.body).expect("utf8 js");
    assert!(js.contains("const RUNTIME = \"cef\";"), "{js}");
    assert!(js.contains("const ENGINE = \"cef\";"), "{js}");
    assert!(js.contains("const IS_CHROMIUM = true;"), "{js}");
}

#[test]
fn cef_sandbox_probe_and_policy_matrix() {
    // 1. Linux probe evaluation cases
    let ok_userns = evaluate_linux_sandbox_probe(Some(1), Some(0), true, false);
    assert!(ok_userns.available);

    let blocked_sysctl = evaluate_linux_sandbox_probe(Some(0), None, true, false);
    assert!(!blocked_sysctl.available);
    assert!(blocked_sysctl.reason.contains("unprivileged_userns_clone"));

    let blocked_apparmor = evaluate_linux_sandbox_probe(Some(1), Some(1), true, false);
    assert!(!blocked_apparmor.available);
    assert!(blocked_apparmor.reason.contains("AppArmor"));

    let setuid_override = evaluate_linux_sandbox_probe(Some(0), Some(1), false, true);
    assert!(setuid_override.available);
    assert!(setuid_override.reason.contains("chrome-sandbox"));

    let no_user_ns = evaluate_linux_sandbox_probe(None, None, false, false);
    assert!(!no_user_ns.available);

    // 2. Policy decision matrix
    let available = CefSandboxStatus {
        available: true,
        reason: "ok".into(),
    };
    let unavailable = CefSandboxStatus {
        available: false,
        reason: "restricted container".into(),
    };

    assert_eq!(
        decide_cef_sandbox(CefSandboxMode::Auto, &available, false),
        Ok(CefSandboxDecision::Enabled)
    );
    assert!(matches!(
        decide_cef_sandbox(CefSandboxMode::Auto, &unavailable, false),
        Ok(CefSandboxDecision::Disabled { warning: Some(_) })
    ));
    assert!(matches!(
        decide_cef_sandbox(CefSandboxMode::Auto, &available, true),
        Ok(CefSandboxDecision::Disabled { warning: Some(_) })
    ));
    assert_eq!(
        decide_cef_sandbox(CefSandboxMode::Enforce, &available, false),
        Ok(CefSandboxDecision::Enabled)
    );
    let enforce_err = decide_cef_sandbox(CefSandboxMode::Enforce, &unavailable, false)
        .expect_err("enforce mode must fail closed when sandbox is unavailable");
    assert!(enforce_err.contains("restricted container"));
    assert_eq!(
        decide_cef_sandbox(CefSandboxMode::Disabled, &available, false),
        Ok(CefSandboxDecision::Disabled { warning: None })
    );
}

#[test]
fn workspace_cef_crate_version_matches_single_source_of_truth() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let workspace_toml = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .join("Cargo.toml");
    let raw = std::fs::read_to_string(&workspace_toml).expect("read workspace Cargo.toml");
    let parsed: toml::Value = toml::from_str(&raw).expect("parse workspace Cargo.toml");
    let cef_ver = parsed["workspace"]["dependencies"]["cef"]
        .as_str()
        .expect("workspace.dependencies.cef string");

    let expected_prefix = format!("{cef_ver}+");
    assert!(
        DEFAULT_CEF_VERSION.starts_with(&expected_prefix),
        "DEFAULT_CEF_VERSION ({DEFAULT_CEF_VERSION}) must match workspace Cargo.toml cef = \"{cef_ver}\""
    );
    let major: u32 = cef_ver
        .split('.')
        .next()
        .expect("major segment")
        .parse()
        .expect("numeric major");
    assert_eq!(major, CHROMIUM_MAJOR_VERSION);
}

#[tokio::test]
async fn smoke_stream_internal_endpoint_is_blocked_outside_smoke_mode() {
    let app = App::new()
        .configure(|cfg| {
            cfg.with_memory_asset("/index.html", b"<!doctype html>".to_vec());
            cfg.permissions.allow = vec!["*".into()];
        })
        .headless()
        .expect("headless boot");

    let err = app
        .invoke_unit::<Value>("__forge_smoke_stream")
        .await
        .expect_err("__forge_smoke_stream must not be reachable outside FORGE_SMOKE_TEST=1");
    assert_eq!(err.code, "FORGE_UNKNOWN_COMMAND");
}

#[cfg(feature = "derive")]
mod derive_schema_tests {
    use std::collections::BTreeMap;

    use forge::schema::collect_schema;
    use forge::{App, ForgeError, TsSchema};
    use serde::{Deserialize, Serialize};

    #[derive(Debug, Clone, Deserialize, Serialize, TsSchema)]
    #[serde(rename_all = "camelCase")]
    struct SaveNoteReq {
        note_id: String,
        body: String,
        #[serde(default)]
        pinned: bool,
        tags: Option<Vec<String>>,
        #[serde(rename = "x-custom-key")]
        custom_key: String,
        #[serde(skip)]
        _internal_only: usize,
    }

    #[derive(Debug, Clone, Deserialize, Serialize, TsSchema)]
    struct AuditMeta {
        created_by: String,
    }

    #[derive(Debug, Clone, Deserialize, Serialize, TsSchema)]
    struct FlattenedRecord {
        #[serde(flatten)]
        meta: AuditMeta,
        id: u64,
    }

    #[derive(Debug, Clone, Deserialize, Serialize, TsSchema)]
    struct UserId(String);

    #[derive(Debug, Clone, Deserialize, Serialize, TsSchema)]
    #[serde(transparent)]
    struct TransparentToken(String);

    #[derive(Debug, Clone, Deserialize, Serialize, TsSchema)]
    struct Coords(f64, f64);

    #[derive(Debug, Clone, Deserialize, Serialize, TsSchema)]
    struct EmptyMarker;

    #[derive(Debug, Clone, Deserialize, Serialize, TsSchema)]
    #[serde(rename_all = "snake_case")]
    enum JobStatus {
        Queued,
        InProgress,
        Completed,
    }

    #[derive(Debug, Clone, Deserialize, Serialize, TsSchema)]
    enum ExternalAction {
        Ping,
        Open(String),
        Resize(u32, u32),
        Notify { title: String, urgent: Option<bool> },
    }

    #[derive(Debug, Clone, Deserialize, Serialize, TsSchema)]
    #[serde(tag = "status", rename_all = "snake_case")]
    enum InternalOutcome {
        Idle,
        Running { percent: u8 },
        Failed(SaveNoteReq),
    }

    #[derive(Debug, Clone, Deserialize, Serialize, TsSchema)]
    #[serde(tag = "kind", content = "data")]
    enum AdjacentEvent {
        Reset,
        Chunk(String),
        Done { total: usize },
    }

    #[derive(Debug, Clone, Deserialize, Serialize, TsSchema)]
    #[serde(untagged)]
    enum FlexibleInput {
        Text(String),
        Number(i64),
    }

    #[derive(Debug, Clone, Deserialize, Serialize, TsSchema)]
    struct Page<T> {
        items: Vec<T>,
        total: usize,
    }

    #[derive(Debug, Clone, Deserialize, Serialize, TsSchema)]
    struct TreeNode {
        label: String,
        children: Vec<TreeNode>,
    }

    #[test]
    fn derive_ts_schema_handles_structs_serde_attrs_enums_generics_and_recursion() {
        let mut defs = BTreeMap::new();
        assert_eq!(collect_schema::<SaveNoteReq>(&mut defs), "SaveNoteReq");
        let save_note = defs.get("SaveNoteReq").expect("SaveNoteReq def");
        assert!(save_note.contains("noteId: string;"), "{save_note}");
        assert!(save_note.contains("body: string;"), "{save_note}");
        assert!(save_note.contains("pinned?: boolean;"), "{save_note}");
        assert!(
            save_note.contains("tags?: Array<string> | null;"),
            "{save_note}"
        );
        assert!(
            save_note.contains("\"x-custom-key\": string;"),
            "{save_note}"
        );
        assert!(!save_note.contains("_internal_only"), "{save_note}");

        assert_eq!(
            collect_schema::<FlattenedRecord>(&mut defs),
            "FlattenedRecord"
        );
        let flat = defs.get("FlattenedRecord").expect("FlattenedRecord def");
        assert!(
            flat.contains("export type FlattenedRecord = AuditMeta & {"),
            "{flat}"
        );
        assert!(defs.contains_key("AuditMeta"));

        assert_eq!(collect_schema::<UserId>(&mut defs), "UserId");
        assert_eq!(defs["UserId"], "export type UserId = string;");
        assert_eq!(collect_schema::<TransparentToken>(&mut defs), "string");
        assert_eq!(collect_schema::<Coords>(&mut defs), "Coords");
        assert_eq!(defs["Coords"], "export type Coords = [number, number];");
        assert_eq!(collect_schema::<EmptyMarker>(&mut defs), "null");

        assert_eq!(collect_schema::<JobStatus>(&mut defs), "JobStatus");
        assert_eq!(
            defs["JobStatus"],
            r#"export type JobStatus = "queued" | "in_progress" | "completed";"#
        );

        assert_eq!(
            collect_schema::<ExternalAction>(&mut defs),
            "ExternalAction"
        );
        let ext = &defs["ExternalAction"];
        assert!(ext.contains(r#""Ping""#), "{ext}");
        assert!(ext.contains("{ Open: string }"), "{ext}");
        assert!(ext.contains("{ Resize: [number, number] }"), "{ext}");
        assert!(
            ext.contains("{ Notify: { title: string; urgent?: boolean | null } }"),
            "{ext}"
        );

        assert_eq!(
            collect_schema::<InternalOutcome>(&mut defs),
            "InternalOutcome"
        );
        let int_tag = &defs["InternalOutcome"];
        assert!(int_tag.contains(r#"{ status: "idle" }"#), "{int_tag}");
        assert!(
            int_tag.contains(r#"{ status: "running"; percent: number }"#),
            "{int_tag}"
        );
        assert!(
            int_tag.contains(r#"({ status: "failed" } & (SaveNoteReq))"#),
            "{int_tag}"
        );

        assert_eq!(collect_schema::<AdjacentEvent>(&mut defs), "AdjacentEvent");
        let adj = &defs["AdjacentEvent"];
        assert!(adj.contains(r#"{ kind: "Reset" }"#), "{adj}");
        assert!(adj.contains(r#"{ kind: "Chunk"; data: string }"#), "{adj}");
        assert!(
            adj.contains(r#"{ kind: "Done"; data: { total: number } }"#),
            "{adj}"
        );

        assert_eq!(collect_schema::<FlexibleInput>(&mut defs), "FlexibleInput");
        assert_eq!(
            defs["FlexibleInput"],
            "export type FlexibleInput = string | number;"
        );

        let page_ts = collect_schema::<Page<UserId>>(&mut defs);
        assert_eq!(page_ts, "{ items: Array<UserId>; total: number; }");

        assert_eq!(collect_schema::<TreeNode>(&mut defs), "TreeNode");
        assert!(defs["TreeNode"].contains("children: Array<TreeNode>;"));
    }

    async fn save_note(req: SaveNoteReq) -> Result<Page<UserId>, ForgeError> {
        Ok(Page {
            items: vec![UserId(req.note_id)],
            total: 1,
        })
    }

    #[tokio::test]
    async fn command_typed_exports_derived_schemas_and_invokes_headless() {
        let app = App::new()
            .configure(|cfg| {
                cfg.with_memory_asset("/index.html", b"<!doctype html>".to_vec());
                cfg.permissions.allow = vec!["notes.save".into()];
            })
            .command_typed("notes.save", save_note)
            .headless()
            .expect("headless app");

        let reply: Page<UserId> = app
            .invoke(
                "notes.save",
                serde_json::json!({
                    "noteId": "n-1",
                    "body": "hello",
                    "x-custom-key": "k"
                }),
            )
            .await
            .expect("typed invoke");
        assert_eq!(reply.total, 1);
        assert_eq!(reply.items[0].0, "n-1");
    }
}
