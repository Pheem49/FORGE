use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;

use forge::manifest::ExportedCommand;
use forge_cli::bindings::render_typescript_bindings;
use forge_cli::cef_provisioner::CefProvisioner;
use forge_cli::dev::{CommandSpec, ProcessRunner};
use forge_cli::inspect::{BindingsSyncStatus, InspectOptions, run_inspect};
use forge_cli::new::{NewOptions, create_project};
use forge_cli::verify::{VerifyOptions, run_verify};
use forge_cli::{NewRuntimeStrategy, Result, TemplateChoice};
use tempfile::tempdir;

struct StubCef(PathBuf);
impl CefProvisioner for StubCef {
    fn ensure_cef_ready(&self) -> Result<PathBuf> {
        Ok(self.0.clone())
    }
}

struct MockVerifyRunner {
    exported: Vec<ExportedCommand>,
    test_exit_code: i32,
    smoke_exit_code: i32,
    calls: RefCell<Vec<CommandSpec>>,
}

impl ProcessRunner for MockVerifyRunner {
    fn run(&self, spec: &CommandSpec) -> Result<i32> {
        self.calls.borrow_mut().push(spec.clone());
        if let Some(export_file) = spec.env.get("FORGE_EXPORT_COMMANDS") {
            let p = PathBuf::from(export_file);
            if let Some(parent) = p.parent() {
                let _ = fs::create_dir_all(parent);
            }
            fs::write(p, serde_json::to_string_pretty(&self.exported).unwrap()).unwrap();
            return Ok(0);
        }
        if spec.args.first().map(String::as_str) == Some("test") {
            return Ok(self.test_exit_code);
        }
        if spec.env.get("FORGE_SMOKE_TEST").map(String::as_str) == Some("1") {
            return Ok(self.smoke_exit_code);
        }
        Ok(0)
    }
}

fn sample_exported() -> Vec<ExportedCommand> {
    vec![
        ExportedCommand {
            name: "greet".into(),
            builtin: false,
            payload_ts: Some("GreetRequest".into()),
            result_ts: Some("GreetReply".into()),
            stream_item_ts: None,
            types: vec![],
        },
        ExportedCommand {
            name: "notes.secret".into(),
            builtin: false,
            payload_ts: Some("void".into()),
            result_ts: Some("string".into()),
            stream_item_ts: None,
            types: vec![],
        },
        ExportedCommand {
            name: "window.close".into(),
            builtin: true,
            payload_ts: Some("void".into()),
            result_ts: Some("void".into()),
            stream_item_ts: None,
            types: vec![],
        },
    ]
}

#[test]
fn inspect_detects_denied_user_commands_unused_rules_and_stale_bindings() {
    let dir = tempdir().expect("tempdir");
    let app_dir = dir.path().join("ai-app");

    create_project(&NewOptions {
        target_dir: app_dir.clone(),
        template: TemplateChoice::React,
        runtime: NewRuntimeStrategy::Hybrid,
        ci: false,
        ai: true,
        forge_path: None,
    })
    .expect("scaffold with --ai");

    // Verify AGENTS.md was created by `--ai`
    let agents_md = fs::read_to_string(app_dir.join("AGENTS.md")).expect("read AGENTS.md");
    assert!(agents_md.contains("forge verify --json"));
    assert!(agents_md.contains("build_app().test_harness()"));

    // Write a stale `src-ui/forge-commands.d.ts` and add a typo rule in `forge.toml`
    fs::write(
        app_dir.join("src-ui/forge-commands.d.ts"),
        "// intentionally stale bindings\n",
    )
    .unwrap();
    let manifest_path = app_dir.join("forge.toml");
    let orig_toml = fs::read_to_string(&manifest_path).unwrap();
    fs::write(
        &manifest_path,
        orig_toml.replace("\"greet\",", "\"greet\",\n  \"typo.nonexistent\","),
    )
    .unwrap();

    let runner = MockVerifyRunner {
        exported: sample_exported(),
        test_exit_code: 0,
        smoke_exit_code: 0,
        calls: RefCell::new(Vec::new()),
    };
    let cef = StubCef(dir.path().join("cef"));

    let report = run_inspect(
        &InspectOptions {
            manifest_path: Some(manifest_path.clone()),
            runtime_override: None,
            check_bindings: true,
        },
        &cef,
        &runner,
    )
    .expect("inspect report");

    assert!(!report.is_clean());
    assert_eq!(
        report.permissions.denied_user_commands,
        vec!["notes.secret".to_string()]
    );
    assert!(
        report
            .permissions
            .unused_allow_rules
            .contains(&"typo.nonexistent".to_string())
    );
    assert_eq!(report.bindings_status, BindingsSyncStatus::OutOfDate);
    assert!(report.issues.len() >= 3);

    let json = report.render_json().expect("json");
    let parsed: serde_json::Value = serde_json::from_str(&json).expect("valid json");
    assert_eq!(parsed["hybrid"], true);
    assert_eq!(parsed["bindings_status"], "out_of_date");

    // Now fix permissions & sync bindings -> `forge verify` passes cleanly!
    let clean_exported = vec![sample_exported()[0].clone(), sample_exported()[2].clone()];
    let clean_toml: String = orig_toml
        .lines()
        .filter(|line| {
            !matches!(
                line.trim(),
                "\"dialog.*\","
                    | "\"clipboard.*\","
                    | "\"notification.*\","
                    | "\"fs.*\","
                    | "\"event.*\","
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    fs::write(&manifest_path, clean_toml).unwrap();
    fs::write(
        app_dir.join("src-ui/forge-commands.d.ts"),
        render_typescript_bindings(&clean_exported),
    )
    .unwrap();

    let clean_runner = MockVerifyRunner {
        exported: clean_exported,
        test_exit_code: 0,
        smoke_exit_code: 0,
        calls: RefCell::new(Vec::new()),
    };

    let verify_rep = run_verify(
        &VerifyOptions {
            manifest_path: Some(manifest_path),
            runtime_override: None,
            check_bindings: true,
            run_smoke: true,
        },
        &cef,
        &clean_runner,
    )
    .expect("run verify");

    assert!(verify_rep.passed, "{}", verify_rep.render_summary());
    assert_eq!(verify_rep.steps.len(), 3);
    assert!(verify_rep.steps.iter().all(|s| s.passed));
    let verify_json = verify_rep.render_json().expect("verify json");
    assert!(verify_json.contains("\"passed\": true"));
}

#[test]
fn ai_local_template_scaffolds_sqlite_vault_http_and_parses_manifest() {
    let dir = tempdir().expect("tempdir");
    let app_dir = dir.path().join("my-local-ai");

    create_project(&NewOptions {
        target_dir: app_dir.clone(),
        template: TemplateChoice::AiLocal,
        runtime: NewRuntimeStrategy::Hybrid,
        ci: true,
        ai: true,
        forge_path: None,
    })
    .expect("scaffold ai-local template");

    let manifest_raw = fs::read_to_string(app_dir.join("forge.toml")).expect("read forge.toml");
    let manifest: forge::manifest::Manifest =
        toml::from_str(&manifest_raw).expect("valid forge.toml");

    assert!(manifest.runtime.is_hybrid());
    assert!(manifest.http.allow_localhost);
    assert_eq!(
        manifest.http.vault_key_origins["openai_api_key"],
        ["https://api.openai.com"]
    );
    assert!(manifest.http.allow_vault_keys.is_empty());
    assert!(
        !manifest
            .permissions
            .allow
            .iter()
            .any(|p| p == "vault.get" || p == "vault.*"),
        "ai-local template must keep vault.get denied by default so JS cannot read stored keys"
    );

    let cargo_toml = fs::read_to_string(app_dir.join("Cargo.toml")).expect("read Cargo.toml");
    assert!(cargo_toml.contains("forge/plugin-sqlite"));
    assert!(cargo_toml.contains("forge/derive"));

    let main_rs = fs::read_to_string(app_dir.join("src/main.rs")).expect("read main.rs");
    assert!(main_rs.contains("SqlitePlugin::in_memory()"));
    assert!(main_rs.contains("${vault:openai_api_key}"));
    assert!(app_dir.join("AGENTS.md").is_file());
    assert!(app_dir.join(".github/workflows/release.yml").is_file());
}
