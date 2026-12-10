use forge::manifest::{
    ExportedCommand, Manifest, PermissionPreset, WindowPermissionOverride, audit_permissions,
    explain_permissions,
};
use forge::{App, ForgeError};
use serde_json::json;

async fn noop() -> Result<String, ForgeError> {
    Ok("ok".to_string())
}

#[tokio::test]
async fn security_presets_enforce_least_privilege_and_local_ai_blocks_vault_get_even_with_wildcard()
{
    let app = App::from_root("/nonexistent")
        .configure(|cfg| {
            cfg.permissions.presets =
                vec![PermissionPreset::DesktopCore, PermissionPreset::LocalAi];
            // Even if a developer accidentally adds `vault.*`, `local-ai`'s preset deny on `vault.get` MUST win!
            cfg.permissions.allow = vec!["kb.*".to_string(), "vault.*".to_string()];
            cfg.permissions.windows.insert(
                "settings".to_string(),
                WindowPermissionOverride {
                    presets: vec![PermissionPreset::DesktopCore],
                    allow: vec!["kb.list".to_string()],
                    deny: vec![],
                },
            );
        })
        .command("kb.list", noop)
        .command("sqlite.query", noop)
        .command("http.stream", noop)
        .command("vault.set", noop)
        .command("vault.get", noop)
        .test_harness()
        .expect("boot with presets");

    // Allowed by desktop-core + local-ai + explicit allow
    app.assert_allowed("window.list");
    app.assert_allowed("kb.list");
    app.assert_allowed("sqlite.query");
    app.assert_allowed("http.stream");
    app.assert_allowed("vault.set");

    // Denied by local-ai zero-key-leak guard despite `vault.*` in explicit allow!
    app.assert_denied("vault.get");
    let err = app
        .invoke::<_, String>("vault.get", json!({}))
        .await
        .expect_err("vault.get must be blocked by local-ai preset");
    assert_eq!(err.code, "FORGE_PERMISSION_DENIED");

    // Per-window preset override on `settings`: allows `window.list` & `kb.list`, denies `http.stream`
    app.assert_allowed_as("settings", "window.list");
    app.assert_allowed_as("settings", "kb.list");
    app.assert_denied_as("settings", "http.stream");
    app.assert_denied_as("settings", "vault.get");
}

#[test]
fn unknown_preset_fails_fast_and_explain_reports_exact_provenance() {
    let bad_toml = r#"
[app]
name = "demo"
[permissions]
presets = ["desktop-core", "nonexistent-preset"]
"#;
    assert!(
        toml::from_str::<Manifest>(bad_toml).is_err(),
        "unknown preset name must fail fast during forge.toml deserialization"
    );

    let good_toml = r#"
[app]
name = "demo"
[permissions]
presets = ["desktop-core", "local-ai"]
allow = ["kb.*"]
"#;
    let manifest: Manifest = toml::from_str(good_toml).expect("valid preset manifest");
    assert_eq!(
        manifest.permissions.presets,
        vec![PermissionPreset::DesktopCore, PermissionPreset::LocalAi]
    );

    let exported = vec![
        ExportedCommand {
            name: "window.list".into(),
            builtin: true,
            payload_ts: None,
            result_ts: None,
            stream_item_ts: None,
            types: vec![],
        },
        ExportedCommand {
            name: "kb.search".into(),
            builtin: false,
            payload_ts: None,
            result_ts: None,
            stream_item_ts: None,
            types: vec![],
        },
        ExportedCommand {
            name: "http.stream".into(),
            builtin: false,
            payload_ts: None,
            result_ts: None,
            stream_item_ts: None,
            types: vec![],
        },
        ExportedCommand {
            name: "vault.get".into(),
            builtin: false,
            payload_ts: None,
            result_ts: None,
            stream_item_ts: None,
            types: vec![],
        },
        ExportedCommand {
            name: "shell.execute".into(),
            builtin: false,
            payload_ts: None,
            result_ts: None,
            stream_item_ts: None,
            types: vec![],
        },
    ];

    let audit = audit_permissions(&manifest.permissions, &exported).expect("audit");
    assert_eq!(audit.presets, manifest.permissions.presets);
    assert_eq!(audit.explicitly_denied, vec!["vault.get".to_string()]);
    assert_eq!(
        audit.denied_user_commands,
        vec!["shell.execute".to_string()]
    );
    assert!(audit.unused_allow_rules.is_empty());

    let decisions = explain_permissions(&manifest.permissions, &exported, "main").expect("explain");
    let by_name = |name: &str| {
        decisions
            .iter()
            .find(|d| d.command == name)
            .expect("decision exists")
    };
    assert!(by_name("window.list").allowed);
    assert!(
        by_name("window.list")
            .reason
            .contains("preset:desktop-core")
    );
    assert!(by_name("kb.search").allowed);
    assert!(by_name("kb.search").reason.contains("explicit allow"));
    assert!(by_name("http.stream").allowed);
    assert!(by_name("http.stream").reason.contains("preset:local-ai"));
    assert!(!by_name("vault.get").allowed);
    assert!(by_name("vault.get").reason.contains("preset:local-ai deny"));
    assert!(!by_name("shell.execute").allowed);
    assert!(by_name("shell.execute").reason.contains("default deny"));
}
