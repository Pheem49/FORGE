use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

use http::StatusCode;

use super::assets::percent_decode;
use crate::config::Config;
use crate::error::{Error, Result};
use crate::util::sanitize_identifier;

#[derive(Default)]
struct AssetScopeInner {
    allowed_dirs: Vec<PathBuf>,
    allowed_files: HashSet<PathBuf>,
}

/// Canonical filesystem allow-list for `window.forge.convertFileSrc()` (`/__forge_asset/*`).
///
/// Denies every local file request by default unless its canonical path falls inside an
/// explicitly configured `[assets].scope` directory or was granted dynamically at runtime via
/// `AppHandle::allow_asset_file` / `AppHandle::allow_asset_dir`.
pub(crate) struct AssetScope {
    inner: RwLock<AssetScopeInner>,
}

impl AssetScope {
    pub(crate) fn from_config(config: &Config) -> Self {
        let mut allowed_dirs = Vec::new();
        for raw_entry in &config.assets.scope {
            if let Some(resolved) = resolve_scope_entry(raw_entry, &config.app.identifier)
                && let Ok(canon) = resolved.canonicalize()
                && canon.is_dir()
                && !allowed_dirs.contains(&canon)
            {
                allowed_dirs.push(canon);
            }
        }
        Self {
            inner: RwLock::new(AssetScopeInner {
                allowed_dirs,
                allowed_files: HashSet::new(),
            }),
        }
    }

    /// Dynamically grants read-only streaming access to a single existing local file.
    pub(crate) fn allow_file(&self, path: &Path) -> Result<()> {
        let canon = path.canonicalize().map_err(|e| Error::Config {
            path: Some(path.to_path_buf()),
            message: format!("cannot allow asset file '{}': {e}", path.display()),
        })?;
        if !canon.is_file() {
            return Err(Error::Config {
                path: Some(path.to_path_buf()),
                message: format!("asset path '{}' is not a regular file", path.display()),
            });
        }
        let mut guard = self.inner.write().unwrap_or_else(|e| e.into_inner());
        guard.allowed_files.insert(canon);
        Ok(())
    }

    /// Dynamically grants read-only streaming access to all files under an existing directory.
    pub(crate) fn allow_dir(&self, dir: &Path) -> Result<()> {
        let canon = dir.canonicalize().map_err(|e| Error::Config {
            path: Some(dir.to_path_buf()),
            message: format!("cannot allow asset directory '{}': {e}", dir.display()),
        })?;
        if !canon.is_dir() {
            return Err(Error::Config {
                path: Some(dir.to_path_buf()),
                message: format!("asset path '{}' is not a directory", dir.display()),
            });
        }
        let mut guard = self.inner.write().unwrap_or_else(|e| e.into_inner());
        if !guard.allowed_dirs.contains(&canon) {
            guard.allowed_dirs.push(canon);
        }
        Ok(())
    }

    /// Resolves and authorizes a URL-encoded `/__forge_asset/<encoded>` path.
    ///
    /// Canonicalizes the target path to defeat `..` traversal and symlink escapes, returning
    /// `403 Forbidden` whenever the scope is empty or the canonical target falls outside every
    /// allowed root/file.
    pub(crate) fn resolve(&self, encoded_path: &str) -> std::result::Result<PathBuf, StatusCode> {
        let guard = self.inner.read().unwrap_or_else(|e| e.into_inner());
        if guard.allowed_dirs.is_empty() && guard.allowed_files.is_empty() {
            return Err(StatusCode::FORBIDDEN);
        }

        let decoded = percent_decode(encoded_path);
        if decoded.is_empty() || decoded.contains('\0') {
            return Err(StatusCode::BAD_REQUEST);
        }

        // Normalize leading slash on Windows drive paths like `/C:/foo/bar.png` -> `C:/foo/bar.png`.
        let normalized = normalize_decoded_path(&decoded);
        let candidate = Path::new(normalized);

        let canon = match candidate.canonicalize() {
            Ok(p) => p,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                // Distinguish missing file inside an allowed dir vs probing outside scope:
                // check if the lexical path or its deepest existing ancestor is allowed.
                if is_ancestor_allowed(candidate, &guard.allowed_dirs) {
                    return Err(StatusCode::NOT_FOUND);
                }
                return Err(StatusCode::FORBIDDEN);
            }
            Err(_) => return Err(StatusCode::FORBIDDEN),
        };

        if !canon.is_file() {
            return Err(StatusCode::NOT_FOUND);
        }

        let is_allowed = guard.allowed_files.contains(&canon)
            || guard
                .allowed_dirs
                .iter()
                .any(|root| canon.starts_with(root));

        if !is_allowed {
            return Err(StatusCode::FORBIDDEN);
        }

        Ok(canon)
    }
}

fn is_ancestor_allowed(candidate: &Path, allowed_dirs: &[PathBuf]) -> bool {
    let mut cur = candidate.parent();
    while let Some(dir) = cur {
        if dir.exists() {
            return dir
                .canonicalize()
                .is_ok_and(|c| allowed_dirs.iter().any(|root| c.starts_with(root)));
        }
        cur = dir.parent();
    }
    false
}

fn normalize_decoded_path(decoded: &str) -> &str {
    let bytes = decoded.as_bytes();
    if bytes.len() >= 3 && bytes[0] == b'/' && bytes[1].is_ascii_alphabetic() && bytes[2] == b':' {
        &decoded[1..]
    } else {
        decoded
    }
}

fn resolve_scope_entry(raw: &str, app_identifier: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    if let Some((token, suffix)) = split_leading_token(trimmed) {
        let base = expand_token(token, app_identifier)?;
        if suffix.is_empty() {
            Some(base)
        } else {
            Some(base.join(suffix))
        }
    } else {
        Some(PathBuf::from(trimmed))
    }
}

fn split_leading_token(raw: &str) -> Option<(&str, &str)> {
    if !raw.starts_with('$') {
        return None;
    }
    if let Some(idx) = raw.find(['/', '\\']) {
        let token = &raw[..idx];
        let rest = raw[idx + 1..].trim_start_matches(['/', '\\']);
        Some((token, rest))
    } else {
        Some((raw, ""))
    }
}

fn expand_token(token: &str, app_identifier: &str) -> Option<PathBuf> {
    let safe_id = sanitize_identifier(app_identifier);
    match token {
        "$TEMP" => Some(std::env::temp_dir()),
        "$APP_DATA" => {
            #[cfg(any(feature = "webview", feature = "cef", feature = "plugin-fs"))]
            {
                dirs::data_local_dir()
                    .or_else(dirs::data_dir)
                    .map(|d| d.join(safe_id))
            }
            #[cfg(not(any(feature = "webview", feature = "cef", feature = "plugin-fs")))]
            {
                Some(std::env::temp_dir().join("forge-data").join(safe_id))
            }
        }
        #[cfg(any(feature = "webview", feature = "cef", feature = "plugin-fs"))]
        "$HOME" => dirs::home_dir(),
        #[cfg(any(feature = "webview", feature = "cef", feature = "plugin-fs"))]
        "$PICTURES" => dirs::picture_dir(),
        #[cfg(any(feature = "webview", feature = "cef", feature = "plugin-fs"))]
        "$VIDEOS" => dirs::video_dir(),
        #[cfg(any(feature = "webview", feature = "cef", feature = "plugin-fs"))]
        "$AUDIO" => dirs::audio_dir(),
        #[cfg(any(feature = "webview", feature = "cef", feature = "plugin-fs"))]
        "$DOCUMENTS" => dirs::document_dir(),
        #[cfg(any(feature = "webview", feature = "cef", feature = "plugin-fs"))]
        "$DOWNLOADS" => dirs::download_dir(),
        _ => None,
    }
}
