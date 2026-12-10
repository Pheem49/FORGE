use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

/// Alignment report comparing `forge-app-cli` (`forge`), `forge-app` (`Cargo.lock` / `Cargo.toml`),
/// and `forge-app-api` (`package.json`) on `MAJOR.MINOR`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VersionAlignmentReport {
    pub cli_version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub forge_app_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub forge_app_source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub forge_api_version: Option<String>,
    pub aligned: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mismatches: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix_hint: Option<String>,
}

impl VersionAlignmentReport {
    pub fn summary_detail(&self) -> String {
        let mut parts = vec![format!("cli={}", self.cli_version)];
        if let Some(v) = &self.forge_app_version {
            parts.push(format!("forge-app={v}"));
        }
        if let Some(v) = &self.forge_api_version {
            parts.push(format!("forge-app-api={v}"));
        }
        if self.aligned {
            format!("aligned ({})", parts.join(", "))
        } else {
            format!("MISMATCH ({})", parts.join(", "))
        }
    }
}

/// Checks whether `cli_version` matches the `MAJOR.MINOR` of `forge-app` (Cargo) and
/// `forge-app-api` (npm) inside `project_root`.
pub fn check_version_alignment(project_root: &Path, cli_version: &str) -> VersionAlignmentReport {
    let (forge_app_version, forge_app_source) = detect_forge_app_version(project_root);
    let forge_api_version = detect_forge_api_version(project_root);

    let cli_mm = parse_major_minor(cli_version);
    let mut mismatches = Vec::new();

    if let (Some(expected), Some(app_ver)) = (cli_mm, forge_app_version.as_deref())
        && let Some(actual) = parse_major_minor(app_ver)
        && actual != expected
    {
        mismatches.push(format!(
            "forge-app ({app_ver} from {}) does not match forge CLI ({cli_version})",
            forge_app_source.as_deref().unwrap_or("Cargo.toml")
        ));
    }

    if let (Some(expected), Some(api_ver)) = (cli_mm, forge_api_version.as_deref())
        && let Some(actual) = parse_major_minor(api_ver)
        && actual != expected
    {
        mismatches.push(format!(
            "forge-app-api ({api_ver} in package.json) does not match forge CLI ({cli_version})"
        ));
    }

    let aligned = mismatches.is_empty();
    let fix_hint = if aligned {
        None
    } else if let Some((maj, min)) = cli_mm {
        Some(format!(
            "Align forge-app (Cargo.toml) and forge-app-api (package.json) to \"{maj}.{min}\", or install matching CLI via `cargo install forge-app-cli --version {cli_version}`"
        ))
    } else {
        Some("Align forge-app, forge-app-api, and forge-app-cli to the same MAJOR.MINOR".into())
    };

    VersionAlignmentReport {
        cli_version: cli_version.to_string(),
        forge_app_version,
        forge_app_source,
        forge_api_version,
        aligned,
        mismatches,
        fix_hint,
    }
}

/// Extracts `(major, minor)` from Cargo or npm version specs (`"1.2.0"`, `"^1.2"`, `"~1.2.3"`).
/// Returns `None` for non-numeric specifiers such as `"*"`, `"workspace:*"`, or `"file:..."`.
pub fn parse_major_minor(raw: &str) -> Option<(u64, u64)> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed == "*"
        || trimmed.starts_with("workspace:")
        || trimmed.starts_with("file:")
        || trimmed.starts_with("link:")
        || trimmed.starts_with("git")
        || trimmed.starts_with("http")
    {
        return None;
    }
    let stripped = trimmed
        .trim_start_matches(['^', '~', '=', '>', '<', ' '])
        .trim_start_matches('v');
    let core = stripped.split(['-', '+', ' ', ',']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    Some((major, minor))
}

fn detect_forge_app_version(project_root: &Path) -> (Option<String>, Option<String>) {
    // 1. Prefer Cargo.toml directly when a local `path` or explicit version is declared,
    //    checking `Cargo.lock` first if it exists right inside `project_root`.
    let local_lock = project_root.join("Cargo.lock");
    if local_lock.is_file()
        && let Some(ver) = read_cargo_lock_forge_version(&local_lock)
    {
        return (Some(ver), Some("Cargo.lock".to_string()));
    }

    let cargo_toml = project_root.join("Cargo.toml");
    if cargo_toml.is_file()
        && let Some((ver, src)) = read_cargo_toml_forge_version(&cargo_toml, project_root)
    {
        return (Some(ver), Some(src));
    }

    // 2. Fallback: check parent workspace Cargo.lock (up to 3 levels up, e.g. examples/hello-forge).
    let mut dir = project_root.parent();
    for _ in 0..3 {
        let Some(parent) = dir else { break };
        let lock = parent.join("Cargo.lock");
        if lock.is_file()
            && let Some(ver) = read_cargo_lock_forge_version(&lock)
        {
            return (Some(ver), Some("Cargo.lock".to_string()));
        }
        dir = parent.parent();
    }

    (None, None)
}

fn read_cargo_lock_forge_version(lock_path: &Path) -> Option<String> {
    let raw = fs::read_to_string(lock_path).ok()?;
    let parsed: toml::Value = toml::from_str(&raw).ok()?;
    let packages = parsed.get("package")?.as_array()?;
    for pkg in packages {
        if pkg.get("name").and_then(toml::Value::as_str) == Some("forge-app")
            && let Some(ver) = pkg.get("version").and_then(toml::Value::as_str)
        {
            return Some(ver.to_string());
        }
    }
    None
}

fn read_cargo_toml_forge_version(
    cargo_toml_path: &Path,
    project_root: &Path,
) -> Option<(String, String)> {
    let raw = fs::read_to_string(cargo_toml_path).ok()?;
    let parsed: toml::Value = toml::from_str(&raw).ok()?;
    let deps = parsed.get("dependencies")?.as_table()?;

    for (key, val) in deps {
        let is_forge = key == "forge-app"
            || val
                .as_table()
                .and_then(|t| t.get("package"))
                .and_then(toml::Value::as_str)
                == Some("forge-app");
        if !is_forge {
            continue;
        }
        if let Some(s) = val.as_str() {
            return Some((s.to_string(), "Cargo.toml".to_string()));
        }
        if let Some(tbl) = val.as_table() {
            if let Some(ver) = tbl.get("version").and_then(toml::Value::as_str) {
                return Some((ver.to_string(), "Cargo.toml".to_string()));
            }
            if let Some(rel_path) = tbl.get("path").and_then(toml::Value::as_str) {
                let dep_dir = resolve_relative(project_root, rel_path);
                if let Some(ver) = read_package_version_with_workspace(&dep_dir.join("Cargo.toml"))
                {
                    return Some((ver, "Cargo.toml (local path)".to_string()));
                }
            }
        }
    }
    None
}

fn resolve_relative(base: &Path, rel: &str) -> PathBuf {
    let p = Path::new(rel);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        base.join(p)
    }
}

fn read_package_version_with_workspace(manifest: &Path) -> Option<String> {
    let raw = fs::read_to_string(manifest).ok()?;
    let parsed: toml::Value = toml::from_str(&raw).ok()?;
    let pkg = parsed.get("package")?.as_table()?;
    if let Some(ver) = pkg.get("version").and_then(toml::Value::as_str) {
        return Some(ver.to_string());
    }
    let uses_workspace = pkg
        .get("version")
        .and_then(toml::Value::as_table)
        .and_then(|t| t.get("workspace"))
        .and_then(toml::Value::as_bool)
        == Some(true);
    if uses_workspace {
        let mut dir = manifest.parent()?.parent();
        for _ in 0..4 {
            let Some(parent) = dir else { break };
            let ws_toml = parent.join("Cargo.toml");
            if ws_toml.is_file()
                && let Ok(ws_raw) = fs::read_to_string(&ws_toml)
                && let Ok(ws_parsed) = toml::from_str::<toml::Value>(&ws_raw)
                && let Some(ver) = ws_parsed
                    .get("workspace")
                    .and_then(|w| w.get("package"))
                    .and_then(|p| p.get("version"))
                    .and_then(toml::Value::as_str)
            {
                return Some(ver.to_string());
            }
            dir = parent.parent();
        }
    }
    None
}

fn detect_forge_api_version(project_root: &Path) -> Option<String> {
    let pkg_json = project_root.join("package.json");
    if !pkg_json.is_file() {
        return None;
    }
    let raw = fs::read_to_string(&pkg_json).ok()?;
    let parsed: serde_json::Value = serde_json::from_str(&raw).ok()?;
    for section in ["dependencies", "devDependencies"] {
        if let Some(ver) = parsed
            .get(section)
            .and_then(|d| d.get("forge-app-api"))
            .and_then(serde_json::Value::as_str)
        {
            return Some(ver.to_string());
        }
    }
    None
}
