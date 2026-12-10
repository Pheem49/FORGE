use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use forge::manifest::{
    ExportedCommand, Manifest, PermissionDecision, PermissionMode, PermissionPreset,
    explain_permissions,
};
use serde::Serialize;

use crate::cef_provisioner::CefProvisioner;
use crate::dev::{
    CommandSpec, ProcessRunner, inject_library_search_path, load_manifest,
    resolve_cargo_feature_args, resolve_runtime,
};
use crate::{CliError, Result, RuntimeChoice};

#[derive(Debug, Clone, Default)]
pub struct PermissionsInitOptions {
    pub manifest_path: Option<PathBuf>,
    pub runtime_override: Option<RuntimeChoice>,
    /// Optional security presets (`desktop-core`, `standard-ui`, `local-storage`, `local-ai`)
    /// written under `[permissions].presets`.
    pub presets: Vec<PermissionPreset>,
    /// When `false` (default), `vault.get` is placed in `[permissions].deny` rather than `allow`
    /// to uphold zero-key-leak least-privilege security.
    pub include_secrets: bool,
}

#[derive(Debug, Clone, Default)]
pub struct PermissionsExplainOptions {
    pub manifest_path: Option<PathBuf>,
    pub runtime_override: Option<RuntimeChoice>,
    pub window: Option<String>,
}

/// Structured rule-provenance report produced by `forge permissions explain`.
#[derive(Debug, Clone, Serialize)]
pub struct PermissionsExplainReport {
    pub app_name: String,
    pub window: String,
    pub mode: PermissionMode,
    pub presets: Vec<PermissionPreset>,
    pub decisions: Vec<PermissionDecision>,
}

impl PermissionsExplainReport {
    pub fn render_table(&self) -> String {
        let mode_str = match self.mode {
            PermissionMode::Enforce => "enforce",
            PermissionMode::Permissive => "permissive",
        };
        let mut lines = Vec::new();
        lines.push(format!(
            "FORGE Permissions Explanation: {} (window='{}', mode={})",
            self.app_name, self.window, mode_str
        ));
        lines.push("================================================================".to_string());
        if !self.presets.is_empty() {
            lines.push("Active presets:".to_string());
            for preset in &self.presets {
                let deny_note = if preset.deny_rules().is_empty() {
                    String::new()
                } else {
                    format!(", deny=[{}]", preset.deny_rules().join(", "))
                };
                lines.push(format!(
                    "  • {} -> allow=[{}]{}",
                    preset.as_str(),
                    preset.allow_rules().join(", "),
                    deny_note
                ));
            }
            lines.push(String::new());
        }
        for d in &self.decisions {
            let verdict = if d.allowed { "ALLOW" } else { "DENY " };
            lines.push(format!("  {verdict}  {:<28}  {}", d.command, d.reason));
        }
        lines.join("\n")
    }

    pub fn render_json(&self) -> Result<String> {
        serde_json::to_string_pretty(self).map_err(|e| {
            CliError::InvalidArgument(format!("failed to serialize permissions explain: {e}"))
        })
    }
}

/// Runs the user's FORGE binary in `FORGE_EXPORT_COMMANDS` mode via `ProcessRunner` and parses
/// the exported command manifest without opening any native window.
pub fn inspect_project_commands<P, R>(
    manifest_opt: Option<&Path>,
    runtime_override: Option<RuntimeChoice>,
    provisioner: &P,
    runner: &R,
) -> Result<(PathBuf, PathBuf, Manifest, Vec<ExportedCommand>)>
where
    P: CefProvisioner,
    R: ProcessRunner,
{
    let (manifest_file, project_root, parsed) = load_manifest(manifest_opt)?;
    let active_runtime = resolve_runtime(&parsed, runtime_override);

    let cargo_toml_path = project_root.join("Cargo.toml");
    if !cargo_toml_path.is_file() {
        return Err(CliError::Manifest {
            path: cargo_toml_path,
            message: "Cargo.toml not found alongside forge.toml".into(),
        });
    }

    let staging_dir = project_root.join("target").join("forge-inspect");
    fs::create_dir_all(&staging_dir).map_err(|e| CliError::Io {
        path: staging_dir.clone(),
        message: format!("failed to create inspect directory: {e}"),
    })?;
    let export_json_path = staging_dir.join("commands.json");
    if export_json_path.exists() {
        let _ = fs::remove_file(&export_json_path);
    }

    let feature_args = resolve_cargo_feature_args(&cargo_toml_path, active_runtime)?;
    let mut args = vec!["run".to_string()];
    args.extend(feature_args);

    let mut env = BTreeMap::new();
    env.insert(
        "FORGE_MANIFEST_DIR".to_string(),
        project_root.to_string_lossy().into_owned(),
    );
    env.insert(
        "FORGE_RUNTIME".to_string(),
        active_runtime.as_str().to_string(),
    );
    env.insert(
        "FORGE_EXPORT_COMMANDS".to_string(),
        export_json_path.to_string_lossy().into_owned(),
    );

    if active_runtime == RuntimeChoice::Cef {
        let cef_dir =
            provisioner.ensure_cef_ready_for_version(parsed.runtime.cef.version.as_deref())?;
        let cef_str = cef_dir.to_string_lossy().into_owned();
        env.insert("CEF_PATH".to_string(), cef_str.clone());
        inject_library_search_path(&mut env, &cef_str);
    }

    let spec = CommandSpec {
        program: "cargo".to_string(),
        args,
        current_dir: project_root.clone(),
        env,
    };

    let code = runner.run(&spec)?;
    if code != 0 {
        return Err(CliError::ProcessFailed {
            command: format!("cargo {}", spec.args.join(" ")),
            code,
        });
    }

    let raw_json = fs::read_to_string(&export_json_path).map_err(|e| CliError::Io {
        path: export_json_path.clone(),
        message: format!("expected exported command JSON from `FORGE_EXPORT_COMMANDS`: {e}"),
    })?;
    let commands: Vec<ExportedCommand> =
        serde_json::from_str(&raw_json).map_err(|e| CliError::Manifest {
            path: export_json_path,
            message: format!("invalid exported command JSON: {e}"),
        })?;

    Ok((manifest_file, project_root, parsed, commands))
}

fn pattern_matches(pattern: &str, cmd: &str) -> bool {
    if pattern == "*" {
        return true;
    }
    if let Some(stem) = pattern.strip_suffix(".*") {
        return cmd.starts_with(&format!("{stem}."));
    }
    pattern == cmd
}

/// Inspects all registered commands in a FORGE project and writes or updates a strict,
/// least-privilege `[permissions]` section inside `forge.toml` while preserving existing
/// `deny` rules and `[permissions.windows.*]` overrides.
pub fn run_permissions_init<P, R>(
    opts: &PermissionsInitOptions,
    provisioner: &P,
    runner: &R,
) -> Result<Vec<String>>
where
    P: CefProvisioner,
    R: ProcessRunner,
{
    let (manifest_file, _project_root, parsed, exported) = inspect_project_commands(
        opts.manifest_path.as_deref(),
        opts.runtime_override,
        provisioner,
        runner,
    )?;

    let mut presets = opts.presets.clone();
    if presets.is_empty() && !parsed.permissions.presets.is_empty() {
        presets = parsed.permissions.presets.clone();
    }
    presets.sort();
    presets.dedup();

    let preset_allows: Vec<&str> = presets
        .iter()
        .flat_map(|p| p.allow_rules().iter().copied())
        .collect();
    let preset_denies: Vec<&str> = presets
        .iter()
        .flat_map(|p| p.deny_rules().iter().copied())
        .collect();

    let mut deny_entries: Vec<String> = parsed.permissions.deny.clone();
    let has_vault_get = exported.iter().any(|c| c.name == "vault.get");
    if has_vault_get
        && !opts.include_secrets
        && !preset_denies
            .iter()
            .any(|r| pattern_matches(r, "vault.get"))
        && !deny_entries.iter().any(|r| pattern_matches(r, "vault.get"))
    {
        deny_entries.push("vault.get".to_string());
    }
    deny_entries.sort();
    deny_entries.dedup();

    let mut allow_entries: Vec<String> = exported
        .iter()
        .filter(|c| !c.builtin)
        .map(|c| c.name.clone())
        .filter(|name| {
            // Never auto-allow commands covered by a preset or explicitly/safely denied.
            !preset_allows.iter().any(|r| pattern_matches(r, name))
                && !preset_denies.iter().any(|r| pattern_matches(r, name))
                && !deny_entries.iter().any(|r| pattern_matches(r, name))
        })
        .collect();
    allow_entries.sort();
    allow_entries.dedup();

    if !preset_allows
        .iter()
        .any(|r| pattern_matches(r, "window.close"))
    {
        allow_entries.push("window.*".to_string());
    }
    if !preset_allows
        .iter()
        .any(|r| pattern_matches(r, "event.emit_all"))
    {
        allow_entries.push("event.*".to_string());
    }

    let raw_toml = fs::read_to_string(&manifest_file).map_err(|e| CliError::Io {
        path: manifest_file.clone(),
        message: format!("failed to read forge.toml: {e}"),
    })?;

    let rendered_section = render_permissions_toml(&presets, &allow_entries, &deny_entries);
    let updated_toml = upsert_permissions_section(&raw_toml, &rendered_section);

    fs::write(&manifest_file, updated_toml).map_err(|e| CliError::Io {
        path: manifest_file,
        message: format!("failed to write updated forge.toml: {e}"),
    })?;

    Ok(allow_entries)
}

/// Evaluates `[permissions]` (including `presets`, `allow`, `deny`, and `[permissions.windows.*]`)
/// against all registered commands and explains every allow/deny decision with rule provenance.
pub fn run_permissions_explain<P, R>(
    opts: &PermissionsExplainOptions,
    provisioner: &P,
    runner: &R,
) -> Result<PermissionsExplainReport>
where
    P: CefProvisioner,
    R: ProcessRunner,
{
    let (manifest_file, _project_root, parsed, exported) = inspect_project_commands(
        opts.manifest_path.as_deref(),
        opts.runtime_override,
        provisioner,
        runner,
    )?;

    let window = opts.window.clone().unwrap_or_else(|| "main".to_string());
    let decisions = explain_permissions(&parsed.permissions, &exported, &window).map_err(|e| {
        CliError::Manifest {
            path: manifest_file,
            message: e.to_string(),
        }
    })?;

    Ok(PermissionsExplainReport {
        app_name: parsed.app.name,
        window,
        mode: parsed.permissions.mode,
        presets: parsed.permissions.presets,
        decisions,
    })
}

fn render_permissions_toml(
    presets: &[PermissionPreset],
    allow_entries: &[String],
    deny_entries: &[String],
) -> String {
    let mut lines = vec![
        "[permissions]".to_string(),
        "mode = \"enforce\"".to_string(),
    ];
    if !presets.is_empty() {
        let preset_list: Vec<String> = presets
            .iter()
            .map(|p| format!("\"{}\"", p.as_str()))
            .collect();
        lines.push(format!("presets = [{}]", preset_list.join(", ")));
    }
    if allow_entries.is_empty() {
        lines.push("allow = []".to_string());
    } else {
        let quoted: Vec<String> = allow_entries.iter().map(|s| format!("\"{s}\"")).collect();
        lines.push(format!("allow = [\n  {},\n]", quoted.join(",\n  ")));
    }
    if !deny_entries.is_empty() {
        let quoted: Vec<String> = deny_entries.iter().map(|s| format!("\"{s}\"")).collect();
        lines.push(format!("deny = [\n  {},\n]", quoted.join(",\n  ")));
    }
    format!("{}\n", lines.join("\n"))
}

fn upsert_permissions_section(raw_toml: &str, new_section: &str) -> String {
    let lines: Vec<&str> = raw_toml.lines().collect();
    let mut out = Vec::with_capacity(lines.len() + 8);
    let mut i = 0;
    let mut replaced = false;

    while i < lines.len() {
        let trimmed = lines[i].trim();
        if trimmed == "[permissions]" {
            out.push(new_section.trim_end());
            replaced = true;
            i += 1;
            while i < lines.len() {
                let next_trim = lines[i].trim();
                if next_trim.starts_with('[') {
                    break;
                }
                i += 1;
            }
            continue;
        }
        out.push(lines[i]);
        i += 1;
    }

    let mut joined = out.join("\n");
    if !joined.ends_with('\n') {
        joined.push('\n');
    }
    if !replaced {
        if !joined.trim().is_empty() {
            joined.push('\n');
        }
        joined.push_str(new_section);
    }
    joined
}
