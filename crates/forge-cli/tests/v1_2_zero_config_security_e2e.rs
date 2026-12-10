use std::fs;
use std::path::PathBuf;

use forge::manifest::{ExportedCommand, Manifest, PermissionPreset};
use forge_cli::Result;
use forge_cli::cef_provisioner::CefProvisioner;
use forge_cli::dev::{CommandSpec, ProcessRunner};
use forge_cli::doctor::{CheckStatus, DoctorOptions, run_doctor};
use forge_cli::permissions::{
    PermissionsExplainOptions, PermissionsInitOptions, run_permissions_explain,
    run_permissions_init,
};
use forge_cli::schema_cmd::{render_forge_toml_schema, run_schema};
use forge_cli::version_guard::{check_version_alignment, parse_major_minor};
use tempfile::tempdir;

struct StubCef(PathBuf);
impl CefProvisioner for StubCef {
    fn ensure_cef_ready(&self) -> Result<PathBuf> {
        Ok(self.0.clone())
    }
}

struct ExportRunner(Vec<ExportedCommand>);
impl ProcessRunner for ExportRunner {
    fn run(&self, spec: &CommandSpec) -> Result<i32> {
        if let Some(export_file) = spec.env.get("FORGE_EXPORT_COMMANDS") {
            let p = PathBuf::from(export_file);
            if let Some(parent) = p.parent() {
                let _ = fs::create_dir_all(parent);
            }
            fs::write(p, serde_json::to_string_pretty(&self.0).unwrap()).unwrap();
        }
        Ok(0)
    }
}

#[test]
fn version_alignment_guard_detects_cargo_and_npm_drift_and_integrates_with_doctor() {
    assert_eq!(parse_major_minor("1.2.0"), Some((1, 2)));
    assert_eq!(parse_major_minor("^1.2.3"), Some((1, 2)));
    assert_eq!(parse_major_minor("~1.2"), Some((1, 2)));
    assert_eq!(parse_major_minor("workspace:*"), None);

    let dir = tempdir().expect("tempdir");
    fs::write(
        dir.path().join("forge.toml"),
        "[app]\nname = \"demo\"\nidentifier = \"dev.forge.demo\"\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("Cargo.toml"),
        r#"[package]
name = "demo"
version = "0.1.0"
edition = "2024"

[dependencies]
forge = { package = "forge-app", version = "1.2.4" }
"#,
    )
    .unwrap();
    fs::write(
        dir.path().join("package.json"),
        r#"{ "name": "demo-ui", "dependencies": { "forge-app-api": "^1.2.1" } }"#,
    )
    .unwrap();

    // Patch differences on same MAJOR.MINOR (1.2.0 vs 1.2.4 vs ^1.2.1) stay aligned!
    let ok = check_version_alignment(dir.path(), "1.2.0");
    assert!(ok.aligned, "{ok:?}");
    assert!(ok.mismatches.is_empty());

    // Diverging MAJOR.MINOR in Cargo.toml or package.json fails alignment and flags in `forge doctor`
    fs::write(
        dir.path().join("Cargo.toml"),
        r#"[package]
name = "demo"
version = "0.1.0"
edition = "2024"

[dependencies]
forge = { package = "forge-app", version = "1.0.0" }
"#,
    )
    .unwrap();
    fs::write(
        dir.path().join("package.json"),
        r#"{ "name": "demo-ui", "dependencies": { "forge-app-api": "^1.1.0" } }"#,
    )
    .unwrap();

    let bad = check_version_alignment(dir.path(), "1.2.0");
    assert!(!bad.aligned);
    assert_eq!(bad.mismatches.len(), 2);
    assert!(bad.fix_hint.is_some());

    let doctor = run_doctor(
        &DoctorOptions {
            manifest_path: Some(dir.path().join("forge.toml")),
            runtime_filter: None,
            cef_cache_dir_override: None,
        },
        &ExportRunner(vec![]),
    );
    let ver_check = doctor
        .checks
        .iter()
        .find(|c| c.name == "FORGE version alignment")
        .expect("version alignment check present in doctor");
    assert_eq!(ver_check.status, CheckStatus::RequiredMissing);
}

#[test]
fn forge_schema_emits_complete_draft07_schema_covering_all_manifest_sections() {
    let dir = tempdir().expect("tempdir");
    let out = dir.path().join("forge.schema.json");
    let raw = run_schema(Some(&out)).expect("write schema");
    assert!(out.is_file());

    let parsed: serde_json::Value = serde_json::from_str(&raw).expect("valid JSON");
    assert_eq!(parsed["$schema"], "http://json-schema.org/draft-07/schema#");

    let props = parsed["properties"].as_object().expect("root properties");
    // Every top-level Manifest field must be covered in the JSON schema
    for section in [
        "app",
        "window",
        "windows",
        "runtime",
        "dev",
        "assets",
        "permissions",
        "tray",
        "menu",
        "bundle",
        "updater",
        "shell",
        "logging",
        "http",
    ] {
        assert!(
            props.contains_key(section),
            "missing Manifest section '{section}' in forge.schema.json"
        );
    }

    let presets_enum = render_forge_toml_schema()["properties"]["permissions"]["properties"]
        ["presets"]["items"]["enum"]
        .as_array()
        .expect("presets enum")
        .clone();
    for preset in PermissionPreset::all() {
        assert!(
            presets_enum
                .iter()
                .any(|v| v.as_str() == Some(preset.as_str())),
            "missing preset '{}' in JSON schema",
            preset.as_str()
        );
    }

    // Lockstep check: every serialized key of `Manifest::default()` must exist in the JSON schema
    // (and vice versa) so `additionalProperties: false` never breaks valid `forge.toml` files.
    let default_manifest = serde_json::to_value(Manifest::default()).expect("serialize Manifest");
    fn assert_keys_match_schema(val: &serde_json::Value, schema: &serde_json::Value, path: &str) {
        let Some(obj) = val.as_object() else { return };
        let Some(schema_props) = schema.get("properties").and_then(|p| p.as_object()) else {
            return;
        };
        for (k, child_val) in obj {
            assert!(
                schema_props.contains_key(k),
                "Manifest field '{path}.{k}' is missing from forge.schema.json"
            );
            assert_keys_match_schema(child_val, &schema_props[k], &format!("{path}.{k}"));
        }
        for k in schema_props.keys() {
            assert!(
                obj.contains_key(k),
                "forge.schema.json invented key '{path}.{k}' not present in Manifest"
            );
        }
    }
    assert_keys_match_schema(&default_manifest, &parsed, "manifest");
}

#[test]
fn permissions_init_is_least_privilege_preserves_windows_and_explain_shows_provenance() {
    let dir = tempdir().expect("tempdir");
    let manifest_path = dir.path().join("forge.toml");
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    )
    .unwrap();
    fs::write(
        &manifest_path,
        r#"[app]
name = "demo"
identifier = "dev.forge.demo"

[permissions]
mode = "enforce"
allow = ["old.cmd"]

[permissions.windows.settings]
allow = ["window.close"]
"#,
    )
    .unwrap();

    let exported = vec![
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
            name: "vault.set".into(),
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
            name: "window.close".into(),
            builtin: true,
            payload_ts: None,
            result_ts: None,
            stream_item_ts: None,
            types: vec![],
        },
    ];

    let cef = StubCef(dir.path().join("cef"));
    let runner = ExportRunner(exported);

    // 1. `forge permissions init --preset desktop-core --preset local-ai` keeps allow minimal,
    //    blocks `vault.get`, and preserves `[permissions.windows.settings]`.
    let allowed = run_permissions_init(
        &PermissionsInitOptions {
            manifest_path: Some(manifest_path.clone()),
            runtime_override: None,
            presets: vec![PermissionPreset::DesktopCore, PermissionPreset::LocalAi],
            include_secrets: false,
        },
        &cef,
        &runner,
    )
    .expect("permissions init with presets");

    // `http.stream`, `vault.set`, `window.*` are covered by presets; `vault.get` is denied by `local-ai`!
    assert_eq!(allowed, vec!["kb.search".to_string()]);

    let updated = Manifest::load(&manifest_path).expect("reload manifest");
    assert_eq!(
        updated.permissions.presets,
        vec![PermissionPreset::DesktopCore, PermissionPreset::LocalAi]
    );
    assert!(
        updated.permissions.windows.contains_key("settings"),
        "[permissions.windows.settings] must be preserved across permissions init"
    );

    // 2. `forge permissions explain` renders exact preset/rule provenance
    let explain = run_permissions_explain(
        &PermissionsExplainOptions {
            manifest_path: Some(manifest_path),
            runtime_override: None,
            window: None,
        },
        &cef,
        &runner,
    )
    .expect("permissions explain");

    let table = explain.render_table();
    assert!(table.contains("preset:local-ai deny (vault.get)"));
    assert!(table.contains("preset:local-ai allow (http.stream)"));
    assert!(table.contains("explicit allow (kb.search)"));
    let json = explain.render_json().expect("explain json");
    assert!(json.contains("\"vault.get\""));
}
