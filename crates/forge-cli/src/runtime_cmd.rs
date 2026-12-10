use std::path::PathBuf;

use forge::manifest::{CefSandboxMode, RuntimeKind, RuntimeMatrixEntry, RuntimeResolution};
use serde::Serialize;

use crate::dev::load_manifest;
use crate::{Result, RuntimeChoice};

#[derive(Debug, Clone, Default)]
pub struct RuntimeCmdOptions {
    pub manifest_path: Option<PathBuf>,
    pub runtime_override: Option<RuntimeChoice>,
}

/// Complete declarative & host-resolved runtime report returned by `forge runtime`.
#[derive(Debug, Clone, Serialize)]
pub struct RuntimeReport {
    /// `true` when Linux, Windows, and macOS resolve to mixed runtimes (Per-OS Hybrid Runtime).
    pub hybrid: bool,
    /// Strategy summary (`"hybrid"`, `"webview"`, or `"cef"`).
    pub strategy: String,
    /// Effective resolution on the current host OS (including CLI / `FORGE_RUNTIME` overrides).
    pub active: RuntimeResolution,
    /// Declarative 3-OS runtime matrix (`linux`, `windows`, `macos`).
    pub matrix: [RuntimeMatrixEntry; 3],
    /// Effective CEF distribution version configured for this project.
    pub cef_version: String,
    /// Configured CEF OS process sandbox policy.
    pub cef_sandbox: CefSandboxMode,
}

impl RuntimeReport {
    /// Renders a human-readable Per-OS Runtime Matrix table for terminal output.
    pub fn render_table(&self) -> String {
        let mut lines = Vec::with_capacity(12);
        lines.push(format!(
            "FORGE Runtime Matrix (strategy: {})",
            self.strategy
        ));
        lines.push("========================================".to_string());
        lines.push(format!(
            "  {:<10} {:<9} {:<26} {}",
            "OS", "Runtime", "Engine", "Source"
        ));
        for row in &self.matrix {
            let os_col = if row.is_current_host {
                format!("{}*", row.os)
            } else {
                row.os.clone()
            };
            lines.push(format!(
                "  {:<10} {:<9} {:<26} {}",
                os_col,
                row.kind.as_str(),
                row.engine.display_name(),
                row.source.label()
            ));
        }
        lines.push(String::new());
        lines.push(format!(
            "Active on this host ({}): {} — {} (via {})",
            self.active.os,
            self.active.kind.as_str(),
            self.active.engine.display_name(),
            self.active.source.label()
        ));
        lines.push(format!(
            "CEF config: version={}, sandbox={}",
            self.cef_version, self.cef_sandbox
        ));
        lines.join("\n")
    }

    /// Serializes this report as pretty-printed JSON (`forge runtime --json`).
    pub fn render_json(&self) -> Result<String> {
        serde_json::to_string_pretty(self).map_err(|e| {
            crate::CliError::InvalidArgument(format!("failed to serialize runtime report: {e}"))
        })
    }
}

/// Inspects `forge.toml` and resolves the declarative 3-OS runtime matrix and active host engine.
pub fn inspect_runtime(opts: &RuntimeCmdOptions) -> Result<RuntimeReport> {
    inspect_runtime_for_os(opts, std::env::consts::OS)
}

/// Host-parameterized variant of [`inspect_runtime`] for deterministic cross-OS testing.
pub fn inspect_runtime_for_os(opts: &RuntimeCmdOptions, host_os: &str) -> Result<RuntimeReport> {
    let (_manifest_file, _project_root, parsed) = load_manifest(opts.manifest_path.as_deref())?;

    let cli_override = opts.runtime_override.map(RuntimeKind::from);
    let env_override = std::env::var("FORGE_RUNTIME")
        .ok()
        .and_then(|raw| RuntimeKind::parse(&raw));

    let active = parsed
        .runtime
        .resolve_detailed(host_os, cli_override, env_override);
    let matrix = parsed.runtime.matrix_for_host(host_os);
    let hybrid = parsed.runtime.is_hybrid();
    let strategy = if hybrid {
        "hybrid".to_string()
    } else {
        parsed.runtime.resolve_for_os("linux").as_str().to_string()
    };

    Ok(RuntimeReport {
        hybrid,
        strategy,
        active,
        matrix,
        cef_version: parsed.runtime.effective_cef_version().to_string(),
        cef_sandbox: parsed.runtime.cef.sandbox,
    })
}
