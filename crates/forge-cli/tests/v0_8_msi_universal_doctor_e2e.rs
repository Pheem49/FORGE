use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use forge::manifest::Manifest;
use forge_cli::RuntimeChoice;
use forge_cli::build::build_universal_macos_binary;
use forge_cli::build::icons::IconSet;
use forge_cli::build::staged::StagedApp;
use forge_cli::build::target::BundleTarget;
use forge_cli::build::windows::msi::{
    MsiTarget, deterministic_upgrade_code, normalize_msi_version, render_wix_v4_xml,
};
use forge_cli::dev::{CommandSpec, ProcessRunner};
use forge_cli::doctor::{DoctorOptions, run_doctor};

struct MockRunner {
    calls: RefCell<Vec<CommandSpec>>,
    available_tools: Vec<&'static str>,
    create_cargo_bins: bool,
}

impl ProcessRunner for MockRunner {
    fn run(&self, spec: &CommandSpec) -> forge_cli::Result<i32> {
        self.calls.borrow_mut().push(spec.clone());
        if self.create_cargo_bins
            && spec.program == "cargo"
            && let Some(idx) = spec.args.iter().position(|a| a == "--target")
            && let Some(target) = spec.args.get(idx + 1)
        {
            let bin_dir = spec.current_dir.join("target").join(target).join("release");
            fs::create_dir_all(&bin_dir).unwrap();
            fs::write(bin_dir.join("demo-app"), b"mock-mach-o").unwrap();
        }
        if spec.program == "lipo"
            && let Some(idx) = spec.args.iter().position(|a| a == "-output")
            && let Some(out) = spec.args.get(idx + 1)
        {
            fs::write(out, b"mock-universal-mach-o").unwrap();
        }
        if spec.program == "wix"
            && let Some(idx) = spec.args.iter().position(|a| a == "-o")
            && let Some(out) = spec.args.get(idx + 1)
        {
            fs::write(out, b"mock-msi-bytes").unwrap();
        }
        Ok(0)
    }

    fn has_tool(&self, program: &str) -> bool {
        self.available_tools.contains(&program)
    }

    fn probe_tool(&self, program: &str, _args: &[&str]) -> bool {
        self.available_tools.contains(&program)
    }
}

#[test]
fn msi_target_generates_deterministic_wix_v4_xml_and_invokes_wix_build() {
    let temp = tempfile::tempdir().unwrap();
    let app_dir = temp.path().join("dist").join("demo-app");
    let staging_dir = temp.path().join("staging");
    let out_dir = temp.path().join("dist");
    fs::create_dir_all(&app_dir).unwrap();
    fs::create_dir_all(&staging_dir).unwrap();

    let bin = app_dir.join("demo-app.exe");
    fs::write(&bin, b"PE").unwrap();
    let ico = staging_dir.join("icon.ico");
    fs::write(&ico, b"ICO").unwrap();

    let mut manifest = Manifest::default();
    manifest.app.name = "DemoApp".into();
    manifest.app.version = "0.8.0-rc.1".into();
    manifest.app.identifier = "dev.forge.demo".into();
    manifest.app.schemes = vec!["demoapp".into()];
    manifest.bundle.publisher = Some("FORGE Labs".into());

    let staged = StagedApp {
        project_root: temp.path().to_path_buf(),
        staging_dir: staging_dir.clone(),
        app_dir,
        binary_path: bin,
        bin_name: "demo-app".into(),
        manifest,
        runtime: RuntimeChoice::Webview,
        cef_dir: None,
        icons: IconSet {
            svg_path: staging_dir.join("icon.svg"),
            png_128: staging_dir.join("128.png"),
            png_256: staging_dir.join("256.png"),
            png_512: staging_dir.join("512.png"),
            ico_path: ico,
            icns_path: staging_dir.join("icon.icns"),
        },
    };

    // Deterministic UpgradeCode & MSI version normalization
    let code_a = deterministic_upgrade_code("dev.forge.demo");
    let code_b = deterministic_upgrade_code("dev.forge.demo");
    let code_c = deterministic_upgrade_code("dev.forge.other");
    assert_eq!(code_a, code_b);
    assert_ne!(code_a, code_c);
    assert_eq!(code_a.len(), 36);
    assert_eq!(normalize_msi_version("0.8.0-rc.1"), "0.8.0");
    assert_eq!(normalize_msi_version("1.2"), "1.2.0");

    let xml = render_wix_v4_xml(&staged);
    assert!(xml.contains("http://wixtoolset.org/schemas/v4/wxs"));
    assert!(xml.contains(&format!("UpgradeCode=\"{code_a}\"")));
    assert!(xml.contains("Version=\"0.8.0\""));
    assert!(xml.contains("Manufacturer=\"FORGE Labs\""));
    assert!(xml.contains("Software\\Classes\\demoapp"));
    assert!(xml.contains("StartMenuShortcut"));
    assert!(xml.contains("DesktopShortcut"));

    let runner = MockRunner {
        calls: RefCell::new(Vec::new()),
        available_tools: vec!["wix"],
        create_cargo_bins: false,
    };
    let msi_path = MsiTarget.package(&staged, &runner, &out_dir).unwrap();
    assert!(msi_path.is_file());
    assert!(msi_path.to_string_lossy().ends_with(".msi"));

    let calls = runner.calls.borrow();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].program, "wix");
    assert_eq!(calls[0].args[0], "build");
    assert_eq!(calls[0].args[1], "-o");
}

#[test]
fn universal_macos_binary_builds_both_arches_and_merges_via_lipo() {
    let temp = tempfile::tempdir().unwrap();
    let target_dir = temp.path().join("target");
    let staging_dir = temp.path().join("staging");
    fs::create_dir_all(&staging_dir).unwrap();

    let runner = MockRunner {
        calls: RefCell::new(Vec::new()),
        available_tools: vec!["lipo"],
        create_cargo_bins: true,
    };

    let out = build_universal_macos_binary(
        temp.path(),
        &target_dir,
        &staging_dir,
        "demo-app",
        &["--features".into(), "forge/webview".into()],
        &BTreeMap::new(),
        &runner,
    )
    .unwrap();

    assert!(out.is_file());
    let calls = runner.calls.borrow();
    assert_eq!(calls.len(), 3);
    assert_eq!(calls[0].program, "cargo");
    assert!(calls[0].args.contains(&"aarch64-apple-darwin".to_string()));
    assert_eq!(calls[1].program, "cargo");
    assert!(calls[1].args.contains(&"x86_64-apple-darwin".to_string()));
    assert_eq!(calls[2].program, "lipo");
    assert_eq!(calls[2].args[0], "-create");
    assert!(calls[2].args.contains(&"-output".to_string()));
}

#[test]
fn doctor_reports_linux_session_and_packaging_tools() {
    let runner = MockRunner {
        calls: RefCell::new(Vec::new()),
        available_tools: vec![
            "rustc",
            "cargo",
            "pkg-config",
            "dpkg-deb",
            "patchelf",
            "reg",
            "wix",
            "signtool",
            "lipo",
            "codesign",
            "xcrun",
        ],
        create_cargo_bins: false,
    };
    let report = run_doctor(
        &DoctorOptions {
            manifest_path: Some(PathBuf::from("/nonexistent/forge.toml")),
            runtime_filter: Some(RuntimeChoice::Webview),
            cef_cache_dir_override: Some(PathBuf::from("/nonexistent/cef")),
        },
        &runner,
    );
    let rendered = report.render();
    assert!(report.is_healthy());
    #[cfg(target_os = "linux")]
    assert!(rendered.contains("Linux display session"));
    #[cfg(target_os = "windows")]
    assert!(rendered.contains("WiX v4 Windows .msi packager"));
    #[cfg(target_os = "macos")]
    assert!(rendered.contains("macOS universal binary tool"));
}
