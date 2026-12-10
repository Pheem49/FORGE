#[cfg(target_os = "linux")]
use std::path::Path;

use crate::manifest::CefSandboxMode;

/// Result of probing whether the host OS can run Chromium CEF with its OS process sandbox enabled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CefSandboxStatus {
    /// `true` when the host OS and runtime layout support Chromium's OS process sandbox.
    pub available: bool,
    /// Human-readable explanation of the probe result (shown in `forge doctor` and startup logs).
    pub reason: String,
}

/// Effective sandbox decision resolved from [`CefSandboxMode`] + [`CefSandboxStatus`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CefSandboxDecision {
    /// Run Chromium CEF with `no_sandbox = 0` (OS process sandbox enabled).
    Enabled,
    /// Run Chromium CEF with `no_sandbox = 1` (OS process sandbox disabled).
    Disabled {
        /// Optional warning emitted when fallback happened under [`CefSandboxMode::Auto`].
        warning: Option<String>,
    },
}

/// Probes the current OS host environment to determine whether Chromium CEF's OS process sandbox
/// can be activated safely.
pub fn probe_os_cef_sandbox() -> CefSandboxStatus {
    #[cfg(target_os = "linux")]
    {
        let unpriv_userns =
            read_sysctl_u32(Path::new("/proc/sys/kernel/unprivileged_userns_clone"));
        let apparmor_restrict = read_sysctl_u32(Path::new(
            "/proc/sys/kernel/apparmor_restrict_unprivileged_userns",
        ));
        let has_user_ns = Path::new("/proc/self/ns/user").exists();
        let has_setuid_helper = has_setuid_chrome_sandbox_next_to_exe();
        evaluate_linux_sandbox_probe(
            unpriv_userns,
            apparmor_restrict,
            has_user_ns,
            has_setuid_helper,
        )
    }

    #[cfg(target_os = "macos")]
    {
        if has_macos_sandbox_dylib_in_bundle() {
            CefSandboxStatus {
                available: true,
                reason: "macOS libcef_sandbox.dylib detected in app bundle".to_string(),
            }
        } else {
            CefSandboxStatus {
                available: false,
                reason: "macOS CEF sandbox requires a staged .app bundle with libcef_sandbox.dylib"
                    .to_string(),
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        CefSandboxStatus {
            available: false,
            reason: "Windows CEF static cef_sandbox.lib linkage is not enabled in this FORGE build"
                .to_string(),
        }
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        CefSandboxStatus {
            available: false,
            reason: "unsupported OS for CEF process sandbox".to_string(),
        }
    }
}

/// Pure decision function combining user policy ([`CefSandboxMode`]), OS probe results, and
/// smoke-test container mode (`FORGE_SMOKE_TEST=1`).
pub fn decide_cef_sandbox(
    mode: CefSandboxMode,
    probe: &CefSandboxStatus,
    smoke_test: bool,
) -> std::result::Result<CefSandboxDecision, String> {
    match mode {
        CefSandboxMode::Disabled => Ok(CefSandboxDecision::Disabled { warning: None }),
        CefSandboxMode::Enforce => {
            if probe.available {
                Ok(CefSandboxDecision::Enabled)
            } else {
                Err(format!(
                    "CEF OS process sandbox is required ([runtime.cef].sandbox = \"enforce\"), \
                     but unavailable on this host: {}",
                    probe.reason
                ))
            }
        }
        CefSandboxMode::Auto => {
            if smoke_test {
                return Ok(CefSandboxDecision::Disabled {
                    warning: Some(
                        "FORGE_SMOKE_TEST=1 disables the CEF OS sandbox for headless CI containers"
                            .to_string(),
                    ),
                });
            }
            if probe.available {
                Ok(CefSandboxDecision::Enabled)
            } else {
                Ok(CefSandboxDecision::Disabled {
                    warning: Some(format!(
                        "CEF OS process sandbox unavailable ({}); falling back to no_sandbox=1 \
                         (set [runtime.cef].sandbox = \"enforce\" to fail closed)",
                        probe.reason
                    )),
                })
            }
        }
    }
}

/// Pure Linux probe evaluator (extracted for deterministic cross-OS unit tests).
pub fn evaluate_linux_sandbox_probe(
    unprivileged_userns_clone: Option<u32>,
    apparmor_restrict_unprivileged_userns: Option<u32>,
    has_user_ns: bool,
    has_setuid_chrome_sandbox: bool,
) -> CefSandboxStatus {
    if has_setuid_chrome_sandbox {
        return CefSandboxStatus {
            available: true,
            reason: "Linux setuid chrome-sandbox helper present".to_string(),
        };
    }
    if unprivileged_userns_clone == Some(0) {
        return CefSandboxStatus {
            available: false,
            reason: "kernel.unprivileged_userns_clone=0 and no setuid chrome-sandbox found"
                .to_string(),
        };
    }
    if apparmor_restrict_unprivileged_userns == Some(1) {
        return CefSandboxStatus {
            available: false,
            reason: "AppArmor restricts unprivileged user namespaces \
                     (kernel.apparmor_restrict_unprivileged_userns=1) and no setuid chrome-sandbox found"
                .to_string(),
        };
    }
    if !has_user_ns {
        return CefSandboxStatus {
            available: false,
            reason: "Linux user namespaces (/proc/self/ns/user) are unavailable".to_string(),
        };
    }
    CefSandboxStatus {
        available: true,
        reason: "Linux unprivileged user namespaces available".to_string(),
    }
}

#[cfg(target_os = "linux")]
fn read_sysctl_u32(path: &Path) -> Option<u32> {
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

#[cfg(target_os = "linux")]
fn has_setuid_chrome_sandbox_next_to_exe() -> bool {
    use std::os::unix::fs::MetadataExt;
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let Some(dir) = exe.parent() else {
        return false;
    };
    let helper = dir.join("chrome-sandbox");
    let Ok(meta) = std::fs::metadata(helper) else {
        return false;
    };
    meta.is_file() && meta.uid() == 0 && (meta.mode() & 0o4000 != 0)
}

#[cfg(target_os = "macos")]
fn has_macos_sandbox_dylib_in_bundle() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let Some(dir) = exe.parent() else {
        return false;
    };
    let main_candidate = dir
        .join("../Frameworks/Chromium Embedded Framework.framework/Libraries/libcef_sandbox.dylib");
    let helper_candidate =
        dir.join("../../../Chromium Embedded Framework.framework/Libraries/libcef_sandbox.dylib");
    main_candidate.is_file() || helper_candidate.is_file()
}
