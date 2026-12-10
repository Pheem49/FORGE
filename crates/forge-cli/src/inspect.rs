use std::fs;
use std::path::{Path, PathBuf};

use forge::manifest::{
    ExportedCommand, PermissionAudit, RuntimeMatrixEntry, RuntimeResolution, audit_permissions,
};
use serde::Serialize;

use crate::bindings::render_typescript_bindings;
use crate::cef_provisioner::CefProvisioner;
use crate::dev::ProcessRunner;
use crate::permissions::inspect_project_commands;
use crate::version_guard::{VersionAlignmentReport, check_version_alignment};
use crate::{CliError, Result, RuntimeChoice};

#[derive(Debug, Clone, Default)]
pub struct InspectOptions {
    pub manifest_path: Option<PathBuf>,
    pub runtime_override: Option<RuntimeChoice>,
    pub check_bindings: bool,
}

/// Bindings synchronization check status comparing `forge-commands.d.ts` on disk with live Rust exports.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BindingsSyncStatus {
    /// Existing `.d.ts` file matches the current Rust command schemas byte-for-byte.
    InSync,
    /// Existing `.d.ts` file is out of date (`forge bindings` needs to be re-run).
    OutOfDate,
    /// No `forge-commands.d.ts` file exists yet (skipped unless explicitly generated).
    NotGenerated,
}

/// Complete machine-readable application introspection & capability audit produced by `forge inspect`.
#[derive(Debug, Clone, Serialize)]
pub struct InspectReport {
    pub app_name: String,
    pub version: String,
    pub identifier: String,
    pub hybrid: bool,
    pub active_runtime: RuntimeResolution,
    pub runtime_matrix: [RuntimeMatrixEntry; 3],
    pub windows: Vec<String>,
    pub command_count: usize,
    pub user_command_count: usize,
    pub typed_command_count: usize,
    pub streaming_command_count: usize,
    pub commands: Vec<ExportedCommand>,
    pub permissions: PermissionAudit,
    pub version_alignment: VersionAlignmentReport,
    pub bindings_path: Option<String>,
    pub bindings_status: BindingsSyncStatus,
    pub issues: Vec<String>,
}

impl InspectReport {
    /// Returns `true` when zero permission drift or bindings drift issues were detected.
    pub fn is_clean(&self) -> bool {
        self.issues.is_empty()
    }

    pub fn render_summary(&self) -> String {
        let mut lines = Vec::new();
        lines.push(format!(
            "FORGE App Inspection: {} v{} ({})",
            self.app_name, self.version, self.identifier
        ));
        lines.push("================================================".to_string());
        lines.push(format!(
            "  Runtime:     {} ({}) [{}]",
            self.active_runtime.kind,
            self.active_runtime.engine.display_name(),
            if self.hybrid { "hybrid" } else { "single" }
        ));
        lines.push(format!("  Windows:     {}", self.windows.join(", ")));
        lines.push(format!(
            "  Commands:    {} total ({} user/plugin, {} typed, {} streaming)",
            self.command_count,
            self.user_command_count,
            self.typed_command_count,
            self.streaming_command_count
        ));
        let mode_str = match self.permissions.mode {
            forge::manifest::PermissionMode::Enforce => "enforce",
            forge::manifest::PermissionMode::Permissive => "permissive",
        };
        let presets_suffix = if self.permissions.presets.is_empty() {
            String::new()
        } else {
            let names: Vec<&str> = self
                .permissions
                .presets
                .iter()
                .map(|p| p.as_str())
                .collect();
            format!(", presets=[{}]", names.join(", "))
        };
        lines.push(format!(
            "  Permissions: mode={}{}, {} allowed on main, {} denied user cmds, {} unused rules",
            mode_str,
            presets_suffix,
            self.permissions.allowed_on_main.len(),
            self.permissions.denied_user_commands.len(),
            self.permissions.unused_allow_rules.len()
        ));
        lines.push(format!(
            "  Versions:    {}",
            self.version_alignment.summary_detail()
        ));
        lines.push(format!(
            "  TS Bindings: {:?}{}",
            self.bindings_status,
            self.bindings_path
                .as_deref()
                .map(|p| format!(" ({p})"))
                .unwrap_or_default()
        ));
        if self.issues.is_empty() {
            lines.push(
                "\nResult: ✔ clean (zero permission or bindings drift detected).".to_string(),
            );
        } else {
            lines.push(format!("\nDetected {} issue(s):", self.issues.len()));
            for issue in &self.issues {
                lines.push(format!("  ✖ {issue}"));
            }
        }
        lines.join("\n")
    }

    pub fn render_json(&self) -> Result<String> {
        serde_json::to_string_pretty(self).map_err(|e| {
            CliError::InvalidArgument(format!("failed to serialize inspect report: {e}"))
        })
    }
}

/// Inspects a FORGE application's manifest, registered commands, capability policy coverage, and
/// TypeScript bindings synchronization through the [`CefProvisioner`] and [`ProcessRunner`] seams.
pub fn run_inspect<P, R>(
    opts: &InspectOptions,
    provisioner: &P,
    runner: &R,
) -> Result<InspectReport>
where
    P: CefProvisioner,
    R: ProcessRunner,
{
    let (_manifest_file, project_root, parsed, exported) = inspect_project_commands(
        opts.manifest_path.as_deref(),
        opts.runtime_override,
        provisioner,
        runner,
    )?;

    let cli_override = opts
        .runtime_override
        .map(forge::manifest::RuntimeKind::from);
    let env_override = std::env::var("FORGE_RUNTIME")
        .ok()
        .and_then(|s| forge::manifest::RuntimeKind::parse(&s));
    let active_runtime =
        parsed
            .runtime
            .resolve_detailed(std::env::consts::OS, cli_override, env_override);
    let runtime_matrix = parsed.runtime.matrix_for_host(std::env::consts::OS);

    let mut windows = vec!["main".to_string()];
    let mut extra_windows: Vec<String> = parsed.windows.keys().cloned().collect();
    extra_windows.sort();
    for label in extra_windows {
        if label != "main" {
            windows.push(label);
        }
    }

    let permissions =
        audit_permissions(&parsed.permissions, &exported).map_err(|e| CliError::Manifest {
            path: project_root.join("forge.toml"),
            message: e.to_string(),
        })?;

    let version_alignment = check_version_alignment(&project_root, env!("CARGO_PKG_VERSION"));
    let (bindings_path, bindings_status) = check_bindings_sync(&project_root, &exported);

    let mut issues = Vec::new();
    for mismatch in &version_alignment.mismatches {
        issues.push(format!("version mismatch: {mismatch}"));
    }
    for cmd in &permissions.denied_user_commands {
        issues.push(format!(
            "user/plugin command '{cmd}' is registered in Rust but denied on window 'main' (add it to [permissions].allow or run `forge permissions init`)"
        ));
    }
    for rule in &permissions.unused_allow_rules {
        issues.push(format!(
            "[permissions].allow rule '{rule}' matches zero registered commands (stale or typo)"
        ));
    }
    if opts.check_bindings && bindings_status == BindingsSyncStatus::OutOfDate {
        issues.push(format!(
            "TypeScript bindings '{}' are out of date with registered Rust commands (run `forge bindings`)",
            bindings_path.as_deref().unwrap_or("forge-commands.d.ts")
        ));
    }

    let user_command_count = exported.iter().filter(|c| !c.builtin).count();
    let typed_command_count = exported
        .iter()
        .filter(|c| c.payload_ts.is_some() || c.result_ts.is_some())
        .count();
    let streaming_command_count = exported
        .iter()
        .filter(|c| c.stream_item_ts.is_some())
        .count();

    Ok(InspectReport {
        app_name: parsed.app.name,
        version: parsed.app.version,
        identifier: parsed.app.identifier,
        hybrid: parsed.runtime.is_hybrid(),
        active_runtime,
        runtime_matrix,
        windows,
        command_count: exported.len(),
        user_command_count,
        typed_command_count,
        streaming_command_count,
        commands: exported,
        permissions,
        version_alignment,
        bindings_path,
        bindings_status,
        issues,
    })
}

fn check_bindings_sync(
    project_root: &Path,
    exported: &[ExportedCommand],
) -> (Option<String>, BindingsSyncStatus) {
    let candidates = [
        project_root.join("src-ui/forge-commands.d.ts"),
        project_root.join("ui/forge-commands.d.ts"),
    ];
    let Some(existing) = candidates.into_iter().find(|p| p.is_file()) else {
        return (None, BindingsSyncStatus::NotGenerated);
    };
    let rel = existing
        .strip_prefix(project_root)
        .unwrap_or(&existing)
        .to_string_lossy()
        .replace('\\', "/");
    let expected = render_typescript_bindings(exported);
    match fs::read_to_string(&existing) {
        Ok(actual) if actual == expected => (Some(rel), BindingsSyncStatus::InSync),
        _ => (Some(rel), BindingsSyncStatus::OutOfDate),
    }
}
