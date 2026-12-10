use std::path::PathBuf;

use forge::manifest::Manifest;

use crate::RuntimeChoice;
use crate::cef_provisioner::CachedCefProvisioner;
use crate::dev::ProcessRunner;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckStatus {
    Ok,
    OptionalMissing,
    RequiredMissing,
}

#[derive(Debug, Clone)]
pub struct DoctorCheck {
    pub name: String,
    pub status: CheckStatus,
    pub detail: String,
    pub hint: Option<String>,
}

#[derive(Debug, Clone)]
pub struct DoctorReport {
    pub checks: Vec<DoctorCheck>,
    pub required_failed: usize,
}

impl DoctorReport {
    pub fn is_healthy(&self) -> bool {
        self.required_failed == 0
    }

    pub fn render(&self) -> String {
        let mut lines = Vec::with_capacity(self.checks.len() + 4);
        lines.push("FORGE Environment Doctor".to_string());
        lines.push("========================".to_string());
        for c in &self.checks {
            let symbol = match c.status {
                CheckStatus::Ok => "✔",
                CheckStatus::OptionalMissing => "!",
                CheckStatus::RequiredMissing => "✖",
            };
            lines.push(format!("  {symbol} {:<30} {}", c.name, c.detail));
            if let Some(hint) = &c.hint {
                lines.push(format!("      hint: {hint}"));
            }
        }
        if self.required_failed == 0 {
            lines.push("\nResult: all required checks passed.".to_string());
        } else {
            lines.push(format!(
                "\nResult: {} required check(s) failed.",
                self.required_failed
            ));
        }
        lines.join("\n")
    }
}

#[derive(Debug, Clone, Default)]
pub struct DoctorOptions {
    pub manifest_path: Option<PathBuf>,
    pub runtime_filter: Option<RuntimeChoice>,
    pub cef_cache_dir_override: Option<PathBuf>,
}

/// Diagnoses host Rust, WebView, Chromium CEF, frontend Node.js, and OS bundler prerequisites
/// exclusively through [`ProcessRunner`].
pub fn run_doctor<R: ProcessRunner>(opts: &DoctorOptions, runner: &R) -> DoctorReport {
    let manifest_candidate = opts
        .manifest_path
        .clone()
        .unwrap_or_else(|| PathBuf::from("forge.toml"));
    let loaded_manifest = if manifest_candidate.exists() {
        Manifest::load(&manifest_candidate).ok()
    } else {
        None
    };

    let effective_runtime = opts.runtime_filter.or_else(|| {
        loaded_manifest
            .as_ref()
            .map(|m| RuntimeChoice::from(m.runtime.resolve_for_current_os()))
    });
    let webview_required = effective_runtime != Some(RuntimeChoice::Cef);
    let cef_required = effective_runtime == Some(RuntimeChoice::Cef);

    let needs_node = loaded_manifest.as_ref().is_some_and(|m| {
        m.dev
            .before_dev_command
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
            || m.dev
                .before_build_command
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty())
    });

    let mut checks = Vec::new();

    // 0. Declarative Runtime Strategy (Single vs Per-OS Hybrid) & Version Alignment
    if let Some(m) = &loaded_manifest {
        let project_root = manifest_candidate
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| std::path::Path::new("."));
        let ver =
            crate::version_guard::check_version_alignment(project_root, env!("CARGO_PKG_VERSION"));
        if !ver.aligned {
            checks.push(DoctorCheck {
                name: "FORGE version alignment".to_string(),
                status: CheckStatus::RequiredMissing,
                detail: ver.summary_detail(),
                hint: ver.fix_hint,
            });
        } else if ver.forge_app_version.is_some() || ver.forge_api_version.is_some() {
            checks.push(DoctorCheck {
                name: "FORGE version alignment".to_string(),
                status: CheckStatus::Ok,
                detail: ver.summary_detail(),
                hint: None,
            });
        }

        let cli_override = opts.runtime_filter.map(forge::manifest::RuntimeKind::from);
        let res = m
            .runtime
            .resolve_detailed(std::env::consts::OS, cli_override, None);
        let strategy = if m.runtime.is_hybrid() {
            format!(
                "hybrid (linux={}, windows={}, macos={})",
                m.runtime.resolve_for_os("linux"),
                m.runtime.resolve_for_os("windows"),
                m.runtime.resolve_for_os("macos")
            )
        } else {
            format!("single ({})", m.runtime.default)
        };
        checks.push(DoctorCheck {
            name: "Runtime strategy".to_string(),
            status: CheckStatus::Ok,
            detail: format!(
                "{strategy}; active on {}: {} ({} via {})",
                res.os,
                res.kind,
                res.engine.display_name(),
                res.source.label()
            ),
            hint: None,
        });
    }

    // 1. Core Rust Toolchain
    push_tool_check(
        &mut checks,
        runner,
        "rustc",
        &["--version"],
        true,
        "Rust compiler",
        "Install via https://rustup.rs",
    );
    push_tool_check(
        &mut checks,
        runner,
        "cargo",
        &["--version"],
        true,
        "Cargo package manager",
        "Install via https://rustup.rs",
    );

    // 2. Host OS WebView & Desktop UI Libraries
    if cfg!(target_os = "linux") {
        let has_webkit = runner.probe_tool("pkg-config", &["--exists", "webkit2gtk-4.1"]);
        checks.push(make_check(
            "webkit2gtk-4.1 (Linux WebView)",
            has_webkit,
            webview_required,
            "pkg-config webkit2gtk-4.1",
            "sudo apt install libwebkit2gtk-4.1-dev",
        ));

        let has_gtk = runner.probe_tool("pkg-config", &["--exists", "gtk+-3.0"]);
        checks.push(make_check(
            "gtk+-3.0 (Linux windowing)",
            has_gtk,
            webview_required,
            "pkg-config gtk+-3.0",
            "sudo apt install libgtk-3-dev",
        ));

        let has_tray = runner.probe_tool("pkg-config", &["--exists", "ayatana-appindicator3-0.1"])
            || runner.probe_tool("pkg-config", &["--exists", "appindicator3-0.1"]);
        checks.push(make_check(
            "appindicator3 (desktop-ui)",
            has_tray,
            false,
            "system tray library",
            "sudo apt install libayatana-appindicator3-dev",
        ));
    } else if cfg!(target_os = "windows") {
        let has_wv2 = runner.probe_tool(
            "reg",
            &[
                "query",
                r"HKLM\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}",
                "/v",
                "pv",
            ],
        ) || runner.probe_tool(
            "reg",
            &[
                "query",
                r"HKCU\Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}",
                "/v",
                "pv",
            ],
        );
        checks.push(make_check(
            "WebView2 Evergreen Runtime",
            has_wv2,
            webview_required,
            "Edge WebView2",
            "https://go.microsoft.com/fwlink/p/?LinkId=2124703",
        ));
    }

    // 3. Chromium CEF Toolchain & Local Binary Cache
    for (tool, label, hint) in [
        ("cmake", "CMake (CEF build)", "sudo apt install cmake"),
        ("ninja", "Ninja (CEF build)", "sudo apt install ninja-build"),
        ("clang", "Clang (CEF build)", "sudo apt install clang"),
    ] {
        push_tool_check(
            &mut checks,
            runner,
            tool,
            &["--version"],
            cef_required,
            label,
            hint,
        );
    }

    let cef_version = loaded_manifest
        .as_ref()
        .map(|m| m.runtime.effective_cef_version().to_string())
        .unwrap_or_else(|| forge::manifest::DEFAULT_CEF_VERSION.to_string());
    checks.push(DoctorCheck {
        name: "CEF pinned version".to_string(),
        status: CheckStatus::Ok,
        detail: format!(
            "{cef_version} (Chromium {})",
            forge::manifest::CHROMIUM_MAJOR_VERSION
        ),
        hint: None,
    });

    let cef_cache_root = opts
        .cef_cache_dir_override
        .clone()
        .unwrap_or_else(|| CachedCefProvisioner::default().cache_root());
    let cef_cached = cef_cache_root.is_dir()
        && std::fs::read_dir(&cef_cache_root)
            .ok()
            .is_some_and(|mut it| it.next().is_some());
    checks.push(DoctorCheck {
        name: "CEF SDK cache".to_string(),
        status: if cef_cached {
            CheckStatus::Ok
        } else {
            CheckStatus::OptionalMissing
        },
        detail: if cef_cached {
            format!("cached at {}", cef_cache_root.display())
        } else {
            "not downloaded yet (auto-provisioned on first `--runtime cef` run)".to_string()
        },
        hint: None,
    });

    let cef_sandbox_probe = forge::manifest::probe_os_cef_sandbox();
    let cef_sandbox_policy = loaded_manifest
        .as_ref()
        .map(|m| m.runtime.cef.sandbox)
        .unwrap_or_default();
    let sandbox_status = if cef_sandbox_probe.available {
        CheckStatus::Ok
    } else if cef_required && cef_sandbox_policy == forge::manifest::CefSandboxMode::Enforce {
        CheckStatus::RequiredMissing
    } else {
        CheckStatus::OptionalMissing
    };
    checks.push(DoctorCheck {
        name: "CEF OS sandbox".to_string(),
        status: sandbox_status,
        detail: format!(
            "policy={}, {}",
            cef_sandbox_policy, cef_sandbox_probe.reason
        ),
        hint: if cef_sandbox_probe.available {
            None
        } else {
            Some(
                "Set `[runtime.cef] sandbox = \"auto\"` (fallback) or `\"disabled\"` in forge.toml if running in restricted containers"
                    .to_string(),
            )
        },
    });

    // 4. Frontend Node.js Toolchain
    push_tool_check(
        &mut checks,
        runner,
        "node",
        &["--version"],
        needs_node,
        "Node.js runtime",
        "Install Node.js 20+ from https://nodejs.org",
    );
    push_tool_check(
        &mut checks,
        runner,
        "npm",
        &["--version"],
        needs_node,
        "npm package manager",
        "Install Node.js 20+ from https://nodejs.org",
    );

    // 5. OS Packaging & Signing Tools
    if cfg!(target_os = "linux") {
        let session_type = std::env::var("XDG_SESSION_TYPE").unwrap_or_default();
        let has_wayland = std::env::var("WAYLAND_DISPLAY")
            .ok()
            .is_some_and(|s| !s.trim().is_empty())
            || session_type.eq_ignore_ascii_case("wayland");
        let has_x11 = std::env::var("DISPLAY")
            .ok()
            .is_some_and(|s| !s.trim().is_empty())
            || session_type.eq_ignore_ascii_case("x11");
        let (session_detail, session_hint) = if has_wayland {
            (
                "Wayland session detected".to_string(),
                Some(
                    "If WebKitGTK shows blank/flickering frames on GPU drivers, set WEBKIT_DISABLE_DMABUF_RENDERER=1; CEF uses --ozone-platform-hint=auto"
                        .to_string(),
                ),
            )
        } else if has_x11 {
            ("X11 display session detected".to_string(), None)
        } else {
            (
                "Headless (no DISPLAY / WAYLAND_DISPLAY)".to_string(),
                Some("Use `xvfb-run -a` for live window smoke tests on headless CI".to_string()),
            )
        };
        checks.push(DoctorCheck {
            name: "Linux display session".to_string(),
            status: CheckStatus::Ok,
            detail: session_detail,
            hint: session_hint,
        });
        push_tool_check(
            &mut checks,
            runner,
            "dpkg-deb",
            &["--version"],
            false,
            "Debian .deb packager",
            "sudo apt install dpkg",
        );
        push_tool_check(
            &mut checks,
            runner,
            "patchelf",
            &["--version"],
            false,
            "ELF rpath patcher (CEF Linux)",
            "sudo apt install patchelf",
        );
        push_tool_check(
            &mut checks,
            runner,
            "appimagetool",
            &["--version"],
            false,
            "Linux AppImage packager",
            "Download appimagetool-x86_64.AppImage onto PATH",
        );
    } else if cfg!(target_os = "windows") {
        push_tool_check(
            &mut checks,
            runner,
            "makensis",
            &["-VERSION"],
            false,
            "NSIS Windows installer compiler",
            "winget install NSIS.NSIS",
        );
        push_tool_check(
            &mut checks,
            runner,
            "wix",
            &["--version"],
            false,
            "WiX v4 Windows .msi packager",
            "dotnet tool install --global wix",
        );
        push_tool_check(
            &mut checks,
            runner,
            "signtool",
            &["/?"],
            false,
            "Windows Authenticode signer",
            "Included with Windows 10/11 SDK",
        );
    } else if cfg!(target_os = "macos") {
        push_tool_check(
            &mut checks,
            runner,
            "hdiutil",
            &["help"],
            false,
            "macOS .dmg disk image builder",
            "Included with macOS Command Line Tools",
        );
        push_tool_check(
            &mut checks,
            runner,
            "lipo",
            &["-info"],
            false,
            "macOS universal binary tool",
            "xcode-select --install",
        );
        push_tool_check(
            &mut checks,
            runner,
            "codesign",
            &["--version"],
            false,
            "Apple code signing tool",
            "xcode-select --install",
        );
        push_tool_check(
            &mut checks,
            runner,
            "xcrun",
            &["--version"],
            false,
            "Apple notarization tool (notarytool)",
            "xcode-select --install",
        );
    }

    let required_failed = checks
        .iter()
        .filter(|c| c.status == CheckStatus::RequiredMissing)
        .count();

    DoctorReport {
        checks,
        required_failed,
    }
}

fn push_tool_check<R: ProcessRunner>(
    checks: &mut Vec<DoctorCheck>,
    runner: &R,
    program: &str,
    args: &[&str],
    required: bool,
    label: &str,
    install_hint: &str,
) {
    let found = runner.probe_tool(program, args);
    checks.push(make_check(label, found, required, program, install_hint));
}

fn make_check(
    label: &str,
    found: bool,
    required: bool,
    detail_name: &str,
    install_hint: &str,
) -> DoctorCheck {
    if found {
        DoctorCheck {
            name: label.to_string(),
            status: CheckStatus::Ok,
            detail: format!("found ({detail_name})"),
            hint: None,
        }
    } else if required {
        DoctorCheck {
            name: label.to_string(),
            status: CheckStatus::RequiredMissing,
            detail: format!("MISSING ({detail_name} is required)"),
            hint: Some(install_hint.to_string()),
        }
    } else {
        DoctorCheck {
            name: label.to_string(),
            status: CheckStatus::OptionalMissing,
            detail: format!("not installed ({detail_name}, optional)"),
            hint: Some(install_hint.to_string()),
        }
    }
}
