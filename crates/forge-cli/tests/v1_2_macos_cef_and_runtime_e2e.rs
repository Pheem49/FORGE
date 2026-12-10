use std::fs;

use forge::manifest::{Manifest, RuntimeEngine, RuntimeKind, UpdateReleaseManifest};
use forge_cli::bundle::macos::cef_bundle::{
    MACOS_CEF_FRAMEWORK_NAME, MACOS_CEF_HELPERS, MacCefBundleMeta, MacCefLinkMode,
    stage_macos_cef_dev_bundle, stage_macos_cef_frameworks,
};
use forge_cli::cef_provisioner::{CachedCefProvisioner, PINNED_CEF_CRATE_VERSION};
use forge_cli::dev::{CommandSpec, ProcessRunner};
use forge_cli::doctor::{DoctorOptions, run_doctor};
use forge_cli::new::{NewOptions, create_project};
use forge_cli::runtime_cmd::{RuntimeCmdOptions, inspect_runtime_for_os};
use forge_cli::signer::{
    KeygenOptions, MergeManifestsOptions, SignArtifactOptions, run_keygen, run_merge_manifests,
    run_sign_artifact,
};
use forge_cli::{NewRuntimeStrategy, RuntimeChoice, TemplateChoice};
use tempfile::tempdir;

#[derive(Default)]
struct DummyRunner;

impl ProcessRunner for DummyRunner {
    fn run(&self, _spec: &CommandSpec) -> forge_cli::Result<i32> {
        Ok(0)
    }

    fn probe_tool(&self, _program: &str, _args: &[&str]) -> bool {
        true
    }
}

#[test]
fn macos_cef_bundle_stager_creates_framework_and_all_five_helper_apps() {
    let dir = tempdir().expect("tempdir");
    let cef_dir = dir.path().join("cef-sdk");
    let fw_libs = cef_dir.join(MACOS_CEF_FRAMEWORK_NAME).join("Libraries");
    fs::create_dir_all(&fw_libs).unwrap();
    fs::write(fw_libs.join("libcef_sandbox.dylib"), b"fake-dylib").unwrap();

    let fake_bin = dir.path().join("hello-forge");
    fs::write(&fake_bin, b"#!/bin/sh\necho ok\n").unwrap();

    // 1. Release Copy mode
    let release_app = dir.path().join("ReleaseApp.app");
    fs::create_dir_all(release_app.join("Contents/MacOS")).unwrap();
    let meta = MacCefBundleMeta {
        bin_name: "hello-forge",
        display_name: "Hello FORGE",
        identifier: "dev.forge.hello",
        version: "1.2.0",
    };

    stage_macos_cef_frameworks(
        &release_app,
        &fake_bin,
        &cef_dir,
        &meta,
        MacCefLinkMode::Copy,
    )
    .expect("stage release frameworks");

    let copied_dylib = release_app
        .join("Contents/Frameworks")
        .join(MACOS_CEF_FRAMEWORK_NAME)
        .join("Libraries/libcef_sandbox.dylib");
    assert!(copied_dylib.is_file(), "CEF framework must be copied");

    for &(helper_suffix, id_suffix) in MACOS_CEF_HELPERS {
        let helper_name = format!("hello-forge {helper_suffix}");
        let helper_app = release_app
            .join("Contents/Frameworks")
            .join(format!("{helper_name}.app"));
        let helper_exe = helper_app.join("Contents/MacOS").join(&helper_name);
        let helper_plist = helper_app.join("Contents/Info.plist");
        assert!(helper_exe.is_file(), "missing helper exe {helper_exe:?}");
        let plist_str = fs::read_to_string(&helper_plist).expect("read helper Info.plist");
        assert!(plist_str.contains(&format!("dev.forge.hello.{id_suffix}")));
        assert!(plist_str.contains("<key>LSUIElement</key>"));
        assert!(plist_str.contains("<key>LSBackgroundOnly</key>"));
    }

    // 2. Dev Symlink mode
    let dev_staging = dir.path().join("forge-dev-cef");
    let staged_exe = stage_macos_cef_dev_bundle(&dev_staging, &fake_bin, &cef_dir, &meta)
        .expect("stage dev bundle");
    assert!(staged_exe.is_file());
    assert!(staged_exe.ends_with("Hello FORGE.app/Contents/MacOS/hello-forge"));

    #[cfg(unix)]
    {
        let dev_fw = dev_staging
            .join("Hello FORGE.app/Contents/Frameworks")
            .join(MACOS_CEF_FRAMEWORK_NAME);
        assert!(
            fs::symlink_metadata(&dev_fw)
                .expect("fw meta")
                .file_type()
                .is_symlink(),
            "dev bundle should symlink Chromium Embedded Framework.framework for instant rebuilds"
        );
    }
}

#[test]
fn cef_provisioner_uses_manifest_single_source_of_truth_and_overrides() {
    assert_eq!(
        PINNED_CEF_CRATE_VERSION,
        forge::manifest::DEFAULT_CEF_VERSION
    );

    let default_prov = CachedCefProvisioner::default();
    assert_eq!(
        default_prov.resolve_version(Some("156.9.0+156.0.40")),
        "156.9.0+156.0.40"
    );

    let configured_prov = CachedCefProvisioner {
        cache_root_override: None,
        version_override: Some("156.8.0+156.0.35".to_string()),
    };
    assert_eq!(configured_prov.resolve_version(None), "156.8.0+156.0.35");
}

#[test]
fn doctor_reports_cef_pinned_version_and_os_sandbox_status() {
    let dir = tempdir().expect("tempdir");
    let manifest_path = dir.path().join("forge.toml");
    fs::write(
        &manifest_path,
        r#"
[app]
name = "cef-doc-app"

[runtime]
default = "webview"
linux = "cef"
windows = "cef"
macos = "cef"

[runtime.cef]
sandbox = "auto"
"#,
    )
    .unwrap();

    let manifest = Manifest::load(&manifest_path).expect("load manifest");
    assert_eq!(
        RuntimeChoice::from(manifest.runtime.resolve_for_current_os()),
        RuntimeChoice::Cef
    );

    let report = run_doctor(
        &DoctorOptions {
            manifest_path: Some(manifest_path),
            runtime_filter: None,
            cef_cache_dir_override: Some(dir.path().join("empty-cef-cache")),
        },
        &DummyRunner,
    );

    let rendered = report.render();
    assert!(
        rendered.contains("CEF pinned version"),
        "missing CEF pinned version check:\n{rendered}"
    );
    assert!(
        rendered.contains(forge::manifest::DEFAULT_CEF_VERSION),
        "missing pinned version string:\n{rendered}"
    );
    assert!(
        rendered.contains("CEF OS sandbox"),
        "missing CEF OS sandbox check:\n{rendered}"
    );
    assert!(
        rendered.contains("Runtime strategy"),
        "missing Runtime strategy check:\n{rendered}"
    );
}

#[test]
fn hybrid_scaffolding_ci_generation_and_runtime_matrix_inspection() {
    let dir = tempdir().expect("tempdir");
    let app_dir = dir.path().join("hybrid-studio");

    create_project(&NewOptions {
        target_dir: app_dir.clone(),
        template: TemplateChoice::React,
        runtime: NewRuntimeStrategy::Hybrid,
        ci: true,
        ai: true,
        forge_path: None,
    })
    .expect("hybrid scaffold with --ci");

    let manifest_path = app_dir.join("forge.toml");
    let manifest = Manifest::load(&manifest_path).expect("load generated hybrid forge.toml");
    assert!(manifest.runtime.is_hybrid());
    assert_eq!(manifest.runtime.resolve_for_os("linux"), RuntimeKind::Cef);
    assert_eq!(
        manifest.runtime.resolve_for_os("windows"),
        RuntimeKind::Webview
    );
    assert_eq!(
        manifest.runtime.resolve_for_os("macos"),
        RuntimeKind::Webview
    );

    // Generated CI release workflow must include Linux CEF cache, macOS --universal, and signer merge
    let ci_yaml = fs::read_to_string(app_dir.join(".github/workflows/release.yml"))
        .expect("read generated release.yml");
    assert!(ci_yaml.contains("Cache Chromium CEF SDK (Linux)"));
    assert!(ci_yaml.contains("forge build --format all --universal"));
    assert!(ci_yaml.contains("forge signer merge"));
    assert!(ci_yaml.contains("npm ci"));

    // Inspect runtime matrix across simulated host OSes
    let opts = RuntimeCmdOptions {
        manifest_path: Some(manifest_path),
        runtime_override: None,
    };
    let linux_rep = inspect_runtime_for_os(&opts, "linux").expect("linux report");
    assert!(linux_rep.hybrid);
    assert_eq!(linux_rep.strategy, "hybrid");
    assert_eq!(linux_rep.active.kind, RuntimeKind::Cef);
    assert_eq!(linux_rep.active.engine, RuntimeEngine::Cef);
    assert!(linux_rep.active.is_chromium);
    let table = linux_rep.render_table();
    assert!(table.contains("strategy: hybrid"), "{table}");
    assert!(table.contains("linux*"), "{table}");
    assert!(table.contains("Edge WebView2"), "{table}");
    assert!(table.contains("Apple WKWebView"), "{table}");

    let json_out = linux_rep.render_json().expect("json report");
    let parsed_json: serde_json::Value = serde_json::from_str(&json_out).expect("valid json");
    assert_eq!(parsed_json["hybrid"], true);
    assert_eq!(parsed_json["active"]["engine"], "cef");

    let win_rep = inspect_runtime_for_os(&opts, "windows").expect("windows report");
    assert_eq!(win_rep.active.kind, RuntimeKind::Webview);
    assert_eq!(win_rep.active.engine, RuntimeEngine::WebView2);
    assert!(win_rep.active.is_chromium);

    let mac_rep = inspect_runtime_for_os(&opts, "macos").expect("macos report");
    assert_eq!(mac_rep.active.kind, RuntimeKind::Webview);
    assert_eq!(mac_rep.active.engine, RuntimeEngine::WkWebView);
    assert!(!mac_rep.active.is_chromium);
}

#[test]
fn signer_merge_combines_hybrid_per_os_manifests_and_rejects_conflicts() {
    let dir = tempdir().expect("tempdir");
    let key_path = dir.path().join("updater.key");
    run_keygen(&KeygenOptions {
        out_key_path: key_path.clone(),
        force: true,
    })
    .expect("keygen");

    let mut per_os_paths = Vec::new();
    for (platform, filename) in [
        ("linux-x86_64", "app-1.2.0-x86_64.AppImage"),
        ("windows-x86_64", "app-1.2.0-setup.exe"),
        ("macos-aarch64", "app-1.2.0-universal.app.tar.gz"),
    ] {
        let bin_path = dir.path().join(filename);
        fs::write(&bin_path, format!("binary-for-{platform}")).unwrap();
        let signed = run_sign_artifact(&SignArtifactOptions {
            artifact_path: bin_path,
            secret_key_path: Some(key_path.clone()),
            version: Some("1.2.0".to_string()),
            platform: Some(platform.to_string()),
            download_url: Some(format!("https://releases.example.com/v1.2.0/{filename}")),
        })
        .expect("sign artifact");

        let mut platforms = std::collections::BTreeMap::new();
        platforms.insert(platform.to_string(), signed.entry);
        let manifest = UpdateReleaseManifest {
            version: "1.2.0".to_string(),
            notes: Some("Release 1.2.0".to_string()),
            pub_date: Some("2026-12-10T00:00:00Z".to_string()),
            platforms,
        };
        let mpath = dir.path().join(format!("latest-{platform}.json"));
        fs::write(&mpath, serde_json::to_string_pretty(&manifest).unwrap()).unwrap();
        per_os_paths.push(mpath);
    }

    let merged_out = dir.path().join("dist/latest.json");
    let unified = run_merge_manifests(&MergeManifestsOptions {
        input_manifests: per_os_paths.clone(),
        out_path: merged_out.clone(),
        notes_override: Some("FORGE v1.2.0 Hybrid Release".to_string()),
        allow_overwrite: false,
    })
    .expect("merge 3 OS manifests");

    assert_eq!(unified.version, "1.2.0");
    assert_eq!(
        unified.notes.as_deref(),
        Some("FORGE v1.2.0 Hybrid Release")
    );
    assert_eq!(unified.platforms.len(), 3);
    assert!(unified.platforms.contains_key("linux-x86_64"));
    assert!(unified.platforms.contains_key("windows-x86_64"));
    assert!(unified.platforms.contains_key("macos-aarch64"));
    assert!(merged_out.is_file());

    // Duplicate platform rejected unless allow_overwrite = true
    let dup_err = run_merge_manifests(&MergeManifestsOptions {
        input_manifests: vec![per_os_paths[0].clone(), per_os_paths[0].clone()],
        out_path: dir.path().join("dup.json"),
        notes_override: None,
        allow_overwrite: false,
    })
    .expect_err("duplicate platform key must fail without --allow-overwrite");
    assert!(dup_err.to_string().contains("duplicate platform key"));

    // Version mismatch rejected
    let bad_ver_path = dir.path().join("latest-bad-ver.json");
    let mut bad_manifest: UpdateReleaseManifest =
        serde_json::from_str(&fs::read_to_string(&per_os_paths[0]).unwrap()).unwrap();
    bad_manifest.version = "1.3.0".to_string();
    fs::write(
        &bad_ver_path,
        serde_json::to_string_pretty(&bad_manifest).unwrap(),
    )
    .unwrap();
    let ver_err = run_merge_manifests(&MergeManifestsOptions {
        input_manifests: vec![per_os_paths[1].clone(), bad_ver_path],
        out_path: dir.path().join("mismatch.json"),
        notes_override: None,
        allow_overwrite: false,
    })
    .expect_err("mismatched versions must fail");
    assert!(ver_err.to_string().contains("mismatched versions"));
}
