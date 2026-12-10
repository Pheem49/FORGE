use std::collections::{BTreeMap, HashMap};

use serde::Serialize;
use serde_json::json;

use crate::config::{ExportedCommand, PermissionMode, PermissionPreset, PermissionsConfig};
use crate::error::{Error, ForgeError, Result, codes};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RuleOrigin {
    Explicit,
    Preset(PermissionPreset),
}

#[derive(Debug, Clone)]
enum CompiledPattern {
    Any,
    Prefix { raw: String, prefix_dot: String },
    Exact(String),
}

impl CompiledPattern {
    fn parse(raw: &str) -> Result<Self> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(Error::Config {
                path: None,
                message: "permission pattern must not be empty".into(),
            });
        }
        if trimmed == "*" {
            return Ok(Self::Any);
        }
        if let Some(stem) = trimmed.strip_suffix(".*") {
            if stem.is_empty() || stem.contains('*') {
                return Err(Error::Config {
                    path: None,
                    message: format!("invalid permission wildcard pattern '{trimmed}'"),
                });
            }
            return Ok(Self::Prefix {
                raw: trimmed.to_string(),
                prefix_dot: format!("{stem}."),
            });
        }
        if trimmed.contains('*') {
            return Err(Error::Config {
                path: None,
                message: format!(
                    "unsupported wildcard syntax '{trimmed}' (use '*', 'namespace.*', or an exact command name)"
                ),
            });
        }
        Ok(Self::Exact(trimmed.to_string()))
    }

    fn matches(&self, cmd: &str) -> bool {
        match self {
            Self::Any => true,
            Self::Prefix { prefix_dot, .. } => cmd.starts_with(prefix_dot),
            Self::Exact(exact) => cmd == exact,
        }
    }

    fn raw_str(&self) -> &str {
        match self {
            Self::Any => "*",
            Self::Prefix { raw, .. } => raw,
            Self::Exact(s) => s,
        }
    }

    fn raw_non_any(&self) -> Option<&str> {
        match self {
            Self::Any => None,
            Self::Prefix { raw, .. } => Some(raw),
            Self::Exact(s) => Some(s),
        }
    }
}

#[derive(Debug, Clone)]
struct TaggedPattern {
    pattern: CompiledPattern,
    origin: RuleOrigin,
}

impl TaggedPattern {
    fn matches(&self, cmd: &str) -> bool {
        self.pattern.matches(cmd)
    }

    fn describe(&self, verb: &str) -> String {
        match self.origin {
            RuleOrigin::Explicit => format!("explicit {verb} ({})", self.pattern.raw_str()),
            RuleOrigin::Preset(p) => {
                format!("preset:{} {verb} ({})", p.as_str(), self.pattern.raw_str())
            }
        }
    }
}

#[derive(Debug, Clone)]
struct CompiledWindowRules {
    allow: Vec<TaggedPattern>,
    deny: Vec<TaggedPattern>,
}

/// Compiled capability policy evaluated at the single IPC choke point (`kernel/ipc.rs`).
#[derive(Debug, Clone)]
pub(crate) struct PermissionPolicy {
    mode: PermissionMode,
    allow: Vec<TaggedPattern>,
    deny: Vec<TaggedPattern>,
    windows: HashMap<String, CompiledWindowRules>,
}

impl PermissionPolicy {
    pub(crate) fn compile(cfg: &PermissionsConfig) -> Result<Self> {
        let allow = compile_with_presets(&cfg.presets, &cfg.allow, true)?;
        let deny = compile_with_presets(&cfg.presets, &cfg.deny, false)?;
        let mut windows = HashMap::with_capacity(cfg.windows.len());
        for (label, w_ovr) in &cfg.windows {
            windows.insert(
                label.clone(),
                CompiledWindowRules {
                    allow: compile_with_presets(&w_ovr.presets, &w_ovr.allow, true)?,
                    deny: compile_with_presets(&w_ovr.presets, &w_ovr.deny, false)?,
                },
            );
        }
        Ok(Self {
            mode: cfg.mode,
            allow,
            deny,
            windows,
        })
    }

    /// Validates that explicitly configured patterns match at least one registered command
    /// (failing fast on typos in `enforce` mode, or returning warnings in `permissive` mode),
    /// and emits a startup diagnostic if `enforce` mode has an empty allow-list while user
    /// commands are registered. Preset-contributed rules covering optional plugins are exempt
    /// from unused-pattern errors.
    pub(crate) fn validate(
        &self,
        all_registered: &[&str],
        user_registered: &[&str],
    ) -> Result<Vec<String>> {
        let mut warnings = Vec::new();

        let explicit_patterns = self
            .allow
            .iter()
            .chain(self.deny.iter())
            .chain(
                self.windows
                    .values()
                    .flat_map(|w| w.allow.iter().chain(w.deny.iter())),
            )
            .filter(|t| t.origin == RuleOrigin::Explicit);

        for tagged in explicit_patterns {
            if let Some(raw) = tagged.pattern.raw_non_any()
                && !all_registered.iter().any(|cmd| tagged.matches(cmd))
            {
                let msg = format!("permission pattern '{raw}' matches no registered command");
                match self.mode {
                    PermissionMode::Enforce => {
                        return Err(Error::Config {
                            path: None,
                            message: msg,
                        });
                    }
                    PermissionMode::Permissive => {
                        warnings.push(msg);
                    }
                }
            }
        }

        if self.mode == PermissionMode::Enforce
            && self.allow.is_empty()
            && self.windows.is_empty()
            && !user_registered.is_empty()
        {
            let mut sorted = user_registered.to_vec();
            sorted.sort_unstable();
            warnings.push(format!(
                "[permissions] is in strict 'enforce' mode with an empty allow-list; commands [{}] will be denied (run `forge permissions init` or configure [permissions] in forge.toml)",
                sorted.join(", ")
            ));
        }

        Ok(warnings)
    }

    /// Checks whether `window_label` is permitted to invoke `command`.
    /// Deny rules (global, preset, or per-window) always take precedence over allow rules.
    pub(crate) fn check(&self, window_label: &str, command: &str) -> Result<(), ForgeError> {
        if let Some(hit) = self.deny.iter().find(|p| p.matches(command)) {
            let reason = match hit.origin {
                RuleOrigin::Explicit => {
                    "command is explicitly blocked by [permissions].deny".to_string()
                }
                RuleOrigin::Preset(preset) => format!(
                    "command is blocked by security preset '{}' ({})",
                    preset.as_str(),
                    hit.pattern.raw_str()
                ),
            };
            return Err(denied_error(window_label, command, &reason));
        }
        if let Some(win_rules) = self.windows.get(window_label)
            && let Some(hit) = win_rules.deny.iter().find(|p| p.matches(command))
        {
            let reason = match hit.origin {
                RuleOrigin::Explicit => format!(
                    "command is explicitly blocked by [permissions.windows.{window_label}].deny"
                ),
                RuleOrigin::Preset(preset) => format!(
                    "command is blocked by window '{window_label}' preset '{}' ({})",
                    preset.as_str(),
                    hit.pattern.raw_str()
                ),
            };
            return Err(denied_error(window_label, command, &reason));
        }

        if self.mode == PermissionMode::Permissive {
            return Ok(());
        }

        let active_allow = match self.windows.get(window_label) {
            Some(win_rules) => &win_rules.allow,
            None => &self.allow,
        };

        if active_allow.iter().any(|p| p.matches(command)) {
            Ok(())
        } else {
            let hint = if self.windows.contains_key(window_label) {
                format!(
                    "add \"{command}\" to [permissions.windows.{window_label}].allow in forge.toml"
                )
            } else {
                format!(
                    "add \"{command}\" to [permissions].allow in forge.toml (or run `forge permissions init`)"
                )
            };
            Err(denied_error(window_label, command, &hint))
        }
    }

    fn explain_one(&self, window_label: &str, command: &str) -> (bool, String) {
        if let Some(hit) = self.deny.iter().find(|p| p.matches(command)) {
            return (false, hit.describe("deny"));
        }
        if let Some(win_rules) = self.windows.get(window_label)
            && let Some(hit) = win_rules.deny.iter().find(|p| p.matches(command))
        {
            return (
                false,
                format!("window:{window_label} {}", hit.describe("deny")),
            );
        }

        if self.mode == PermissionMode::Permissive {
            return (true, "permissive mode (default allow)".to_string());
        }

        if let Some(win_rules) = self.windows.get(window_label) {
            if let Some(hit) = win_rules.allow.iter().find(|p| p.matches(command)) {
                return (
                    true,
                    format!("window:{window_label} {}", hit.describe("allow")),
                );
            }
            return (
                false,
                format!("default deny (not matched in [permissions.windows.{window_label}])"),
            );
        }

        if let Some(hit) = self.allow.iter().find(|p| p.matches(command)) {
            return (true, hit.describe("allow"));
        }

        (false, "default deny (enforce mode)".to_string())
    }
}

fn compile_with_presets(
    presets: &[PermissionPreset],
    explicit: &[String],
    is_allow: bool,
) -> Result<Vec<TaggedPattern>> {
    let mut out = Vec::new();
    for &preset in presets {
        let rules = if is_allow {
            preset.allow_rules()
        } else {
            preset.deny_rules()
        };
        for raw in rules {
            out.push(TaggedPattern {
                pattern: CompiledPattern::parse(raw)?,
                origin: RuleOrigin::Preset(preset),
            });
        }
    }
    for raw in explicit {
        out.push(TaggedPattern {
            pattern: CompiledPattern::parse(raw)?,
            origin: RuleOrigin::Explicit,
        });
    }
    Ok(out)
}

fn denied_error(window: &str, command: &str, hint: &str) -> ForgeError {
    ForgeError::forbidden(
        codes::PERMISSION_DENIED,
        format!("window '{window}' is not permitted to invoke command '{command}'"),
    )
    .with_details(json!({
        "command": command,
        "window": window,
        "hint": hint,
    }))
}

/// Static capability audit comparing `forge.toml` `[permissions]` against the app's registered
/// commands (shared by `forge inspect` and `forge verify`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PermissionAudit {
    pub mode: PermissionMode,
    /// Named security presets declared under `[permissions].presets`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub presets: Vec<PermissionPreset>,
    /// All registered commands permitted on the `"main"` window.
    pub allowed_on_main: Vec<String>,
    /// User/plugin commands (non-builtin) implicitly blocked on `"main"` (omitted from `allow` and not in `deny`).
    pub denied_user_commands: Vec<String>,
    /// Commands intentionally blocked via `[permissions].deny`, a security preset's deny list, or `[permissions.windows.main].deny`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub explicitly_denied: Vec<String>,
    /// Explicit rules in `[permissions].allow` matching zero registered commands (potential typos or stale entries).
    pub unused_allow_rules: Vec<String>,
    /// Permitted command names per configured `[permissions.windows.<label>]` override.
    pub per_window_allowed: BTreeMap<String, Vec<String>>,
}

/// Effective decision and rule provenance for a single command on a window (`forge permissions explain`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PermissionDecision {
    pub command: String,
    pub builtin: bool,
    pub allowed: bool,
    pub reason: String,
}

/// Evaluates `[permissions]` against `exported` commands using FORGE's exact production
/// [`PermissionPolicy`] engine.
pub fn audit_permissions(
    cfg: &PermissionsConfig,
    exported: &[ExportedCommand],
) -> Result<PermissionAudit> {
    let policy = PermissionPolicy::compile(cfg)?;
    let all_names: Vec<&str> = exported.iter().map(|c| c.name.as_str()).collect();

    let mut allowed_on_main = Vec::new();
    let mut denied_user_commands = Vec::new();
    let mut explicitly_denied = Vec::new();
    for cmd in exported {
        let is_explicit_deny = policy.deny.iter().any(|p| p.matches(&cmd.name))
            || policy
                .windows
                .get("main")
                .is_some_and(|w| w.deny.iter().any(|p| p.matches(&cmd.name)));
        if policy.check("main", &cmd.name).is_ok() {
            allowed_on_main.push(cmd.name.clone());
        } else if is_explicit_deny {
            explicitly_denied.push(cmd.name.clone());
        } else if !cmd.builtin {
            denied_user_commands.push(cmd.name.clone());
        }
    }

    let mut unused_allow_rules = Vec::new();
    for tagged in policy
        .allow
        .iter()
        .filter(|t| t.origin == RuleOrigin::Explicit)
    {
        if let Some(raw) = tagged.pattern.raw_non_any()
            && !all_names.iter().any(|name| tagged.matches(name))
        {
            unused_allow_rules.push(raw.to_string());
        }
    }

    let mut per_window_allowed = BTreeMap::new();
    let mut window_labels: Vec<&String> = cfg.windows.keys().collect();
    window_labels.sort();
    for label in window_labels {
        let allowed: Vec<String> = exported
            .iter()
            .filter(|cmd| policy.check(label, &cmd.name).is_ok())
            .map(|cmd| cmd.name.clone())
            .collect();
        per_window_allowed.insert(label.clone(), allowed);
    }

    Ok(PermissionAudit {
        mode: cfg.mode,
        presets: cfg.presets.clone(),
        allowed_on_main,
        denied_user_commands,
        explicitly_denied,
        unused_allow_rules,
        per_window_allowed,
    })
}

/// Explains the effective allow/deny verdict and matching rule or preset for every command on `window_label`.
pub fn explain_permissions(
    cfg: &PermissionsConfig,
    exported: &[ExportedCommand],
    window_label: &str,
) -> Result<Vec<PermissionDecision>> {
    let policy = PermissionPolicy::compile(cfg)?;
    let mut decisions = Vec::with_capacity(exported.len());
    for cmd in exported {
        let (allowed, reason) = policy.explain_one(window_label, &cmd.name);
        decisions.push(PermissionDecision {
            command: cmd.name.clone(),
            builtin: cmd.builtin,
            allowed,
            reason,
        });
    }
    Ok(decisions)
}
