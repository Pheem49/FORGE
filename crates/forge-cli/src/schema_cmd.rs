use std::fs;
use std::path::Path;

use forge::manifest::PermissionPreset;
use serde_json::{Value, json};

use crate::{CliError, Result};

/// Builds the authoritative Draft-07 JSON Schema for `forge.toml` (`forge::manifest::Manifest`),
/// enabling instant autocomplete, hover documentation, and typo diagnostics in VS Code (Even Better
/// TOML), Cursor, Zed, and Taplo.
pub fn render_forge_toml_schema() -> Value {
    let preset_values: Vec<Value> = PermissionPreset::all()
        .iter()
        .map(|p| json!(p.as_str()))
        .collect();

    let window_schema = json!({
        "type": "object",
        "additionalProperties": false,
        "properties": {
            "url": { "type": "string", "default": "/index.html", "description": "Initial entry URL path served from forge://localhost." },
            "title": { "type": "string", "default": "FORGE App", "description": "Native OS window title." },
            "width": { "type": "integer", "minimum": 1, "default": 1024, "description": "Initial window width in logical pixels." },
            "height": { "type": "integer", "minimum": 1, "default": 768, "description": "Initial window height in logical pixels." },
            "min_width": { "type": "integer", "minimum": 1, "description": "Optional minimum window width in logical pixels." },
            "min_height": { "type": "integer", "minimum": 1, "description": "Optional minimum window height in logical pixels." },
            "x": { "type": "integer", "description": "Optional initial X coordinate." },
            "y": { "type": "integer", "description": "Optional initial Y coordinate." },
            "resizable": { "type": "boolean", "default": true },
            "decorations": { "type": "boolean", "default": true, "description": "Set false for frameless custom titlebars using [data-forge-drag-region]." },
            "visible": { "type": "boolean", "default": true },
            "always_on_top": { "type": "boolean", "default": false },
            "on_close": { "type": "string", "enum": ["close", "hide", "emit"], "default": "close", "description": "Action taken when the native window close button is clicked." },
            "theme": { "type": "string", "enum": ["system", "light", "dark"], "default": "system" },
            "devtools": { "type": "boolean", "default": true, "description": "Enable WebView / Chromium DevTools." },
            "remember_state": { "type": "boolean", "default": false, "description": "Persist and restore window position, size, and maximized state across launches." },
            "create_on_startup": { "type": "boolean", "default": true, "description": "Whether this window is created automatically at application startup." }
        }
    });

    let menu_item_schema = json!({
        "type": "object",
        "additionalProperties": false,
        "properties": {
            "id": { "type": "string", "description": "Action identifier emitted on menu:click / tray:click." },
            "label": { "type": "string", "description": "Visible menu item label." },
            "accelerator": { "type": "string", "description": "Optional keyboard shortcut (e.g. 'CmdOrCtrl+S')." },
            "separator": { "type": "boolean", "default": false },
            "enabled": { "type": "boolean", "default": true }
        }
    });

    json!({
        "$schema": "http://json-schema.org/draft-07/schema#",
        "$id": format!("https://github.com/Entropy-Worlds/FORGE/schemas/v{}/forge.schema.json", env!("CARGO_PKG_VERSION")),
        "title": "FORGE Application Manifest (forge.toml)",
        "description": format!("Single-file configuration schema for FORGE v{}.", env!("CARGO_PKG_VERSION")),
        "type": "object",
        "additionalProperties": false,
        "properties": {
            "app": {
                "type": "object",
                "description": "Application identity, asset root, single-instance lock, and custom URI schemes.",
                "additionalProperties": false,
                "properties": {
                    "name": { "type": "string", "default": "forge-app" },
                    "version": { "type": "string", "default": "0.1.0" },
                    "description": { "type": "string" },
                    "identifier": { "type": "string", "default": "dev.forge.app", "description": "Reverse-DNS identifier scoping OS keychain, SQLite DB, and app storage." },
                    "assets": { "type": "string", "default": "ui", "description": "Frontend build output directory." },
                    "icon": { "type": "string", "description": "Optional path to source PNG icon." },
                    "single_instance": { "type": "boolean", "default": false },
                    "exit_on_last_window_close": { "type": "boolean", "default": true },
                    "schemes": { "type": "array", "items": { "type": "string" }, "description": "Custom URI schemes registered with the OS (e.g. ['myapp'])." },
                    "spa_fallback": { "type": "boolean", "default": false, "description": "Serve /index.html for unmatched client-side routes." }
                }
            },
            "window": window_schema,
            "windows": {
                "type": "object",
                "description": "Additional declarative windows keyed by window label ([windows.<label>]).",
                "additionalProperties": window_schema
            },
            "runtime": {
                "type": "object",
                "description": "Dual & Per-OS Hybrid Runtime selection (webview vs cef) and Chromium CEF settings.",
                "additionalProperties": false,
                "properties": {
                    "default": { "type": "string", "enum": ["webview", "cef"], "default": "webview" },
                    "linux": { "type": "string", "enum": ["webview", "cef"] },
                    "windows": { "type": "string", "enum": ["webview", "cef"] },
                    "macos": { "type": "string", "enum": ["webview", "cef"] },
                    "cef": {
                        "type": "object",
                        "additionalProperties": false,
                        "properties": {
                            "version": { "type": "string", "description": "Optional pinned CEF distribution version override." },
                            "sandbox": { "type": "string", "enum": ["auto", "enforce", "disabled"], "default": "auto", "description": "Chromium OS renderer sandbox policy." }
                        }
                    }
                }
            },
            "dev": {
                "type": "object",
                "description": "Live development server and Rust auto-rebuild settings for `forge dev`.",
                "additionalProperties": false,
                "properties": {
                    "url": { "type": "string", "description": "Upstream frontend dev server URL (e.g. 'http://127.0.0.1:5173')." },
                    "before_dev_command": { "type": "string" },
                    "before_build_command": { "type": "string" },
                    "dev_timeout_secs": { "type": "integer", "minimum": 1, "default": 20 },
                    "watch_paths": { "type": "array", "items": { "type": "string" } },
                    "ignore_paths": { "type": "array", "items": { "type": "string" } }
                }
            },
            "assets": {
                "type": "object",
                "description": "Deny-by-default filesystem scope for `convertFileSrc` / `/__forge_asset/*` streaming.",
                "additionalProperties": false,
                "properties": {
                    "scope": { "type": "array", "items": { "type": "string" }, "description": "Permitted directories or placeholders ($APP_DATA, $HOME, $PICTURES, $VIDEOS, $AUDIO, $DOWNLOADS, $DOCUMENTS)." }
                }
            },
            "permissions": {
                "type": "object",
                "description": "Single-file capability policy enforced at FORGE's IPC choke point. Deny always wins over allow.",
                "additionalProperties": false,
                "properties": {
                    "mode": { "type": "string", "enum": ["enforce", "permissive"], "default": "enforce" },
                    "presets": {
                        "type": "array",
                        "items": { "type": "string", "enum": preset_values },
                        "description": "Audited least-privilege security presets expanded into allow/deny rules."
                    },
                    "allow": { "type": "array", "items": { "type": "string" } },
                    "deny": { "type": "array", "items": { "type": "string" } },
                    "windows": {
                        "type": "object",
                        "description": "Per-window capability overrides ([permissions.windows.<label>]).",
                        "additionalProperties": {
                            "type": "object",
                            "additionalProperties": false,
                            "properties": {
                                "presets": { "type": "array", "items": { "type": "string", "enum": preset_values } },
                                "allow": { "type": "array", "items": { "type": "string" } },
                                "deny": { "type": "array", "items": { "type": "string" } }
                            }
                        }
                    }
                }
            },
            "tray": {
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "icon": { "type": "string" },
                    "tooltip": { "type": "string" },
                    "menu": { "type": "array", "items": menu_item_schema }
                }
            },
            "menu": {
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "submenu": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "additionalProperties": false,
                            "properties": {
                                "label": { "type": "string" },
                                "items": { "type": "array", "items": menu_item_schema }
                            }
                        }
                    }
                }
            },
            "bundle": {
                "type": "object",
                "description": "Cross-OS packaging, installer metadata, and code-signing configuration.",
                "additionalProperties": false,
                "properties": {
                    "publisher": { "type": "string" },
                    "category": { "type": "string" },
                    "copyright": { "type": "string" },
                    "homepage": { "type": "string" },
                    "macos": {
                        "type": "object",
                        "additionalProperties": false,
                        "properties": {
                            "signing_identity": { "type": "string" },
                            "entitlements": { "type": "string" },
                            "notary_profile": { "type": "string", "description": "xcrun notarytool stored keychain profile name." }
                        }
                    },
                    "windows": {
                        "type": "object",
                        "additionalProperties": false,
                        "properties": {
                            "certificate_thumbprint": { "type": "string", "description": "SHA-1 certificate thumbprint in the Windows certificate store." },
                            "timestamp_url": { "type": "string" }
                        }
                    }
                }
            },
            "updater": {
                "type": "object",
                "description": "Ed25519-verified static OTA auto-updater settings.",
                "additionalProperties": false,
                "properties": {
                    "endpoints": { "type": "array", "items": { "type": "string" } },
                    "pubkey": { "type": "string" }
                }
            },
            "shell": {
                "type": "object",
                "description": "Strict allow-listed subprocess and sidecar declarations for ShellPlugin / SidecarPlugin.",
                "additionalProperties": false,
                "properties": {
                    "commands": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "additionalProperties": false,
                            "required": ["name", "program"],
                            "properties": {
                                "name": { "type": "string" },
                                "program": { "type": "string" },
                                "args": { "type": "array", "items": { "type": "string" } },
                                "sidecar": { "type": "boolean", "default": false },
                                "allow_flags": { "type": "boolean", "default": false }
                            }
                        }
                    }
                }
            },
            "logging": {
                "type": "object",
                "description": "Rolling file logger and crash report limits for LogPlugin.",
                "additionalProperties": false,
                "properties": {
                    "level": { "type": "string", "enum": ["trace", "debug", "info", "warn", "error"], "default": "info" },
                    "to_stderr": { "type": "boolean", "default": true },
                    "to_file": { "type": "boolean", "default": true },
                    "max_file_bytes": { "type": "integer", "minimum": 1, "default": 5242880 },
                    "max_files": { "type": "integer", "minimum": 1, "default": 5 },
                    "crash_reports": { "type": "boolean", "default": true }
                }
            },
            "http": {
                "type": "object",
                "description": "Origin allow-list, localhost AI server opt-in, and vault keys injected into request headers for HttpPlugin.",
                "additionalProperties": false,
                "properties": {
                    "allow_origins": { "type": "array", "items": { "type": "string" } },
                    "allow_http": { "type": "boolean", "default": false },
                    "allow_localhost": { "type": "boolean", "default": false, "description": "Permit loopback HTTP (127.0.0.1 / localhost / [::1]) for Ollama, llama-server, or vLLM." },
                    "allow_vault_keys": { "type": "array", "items": { "type": "string" }, "description": "Explicit OS Keychain keys permitted inside vault_headers (${vault:<key>}) for any allow_origins entry. Prefer vault_key_origins." },
                    "vault_key_origins": { "type": "object", "additionalProperties": { "type": "array", "items": { "type": "string" } }, "description": "Binds each OS Keychain key to the only origins it may be sent to, e.g. openai_api_key = [\"https://api.openai.com\"]." },
                    "timeout_ms": { "type": "integer", "minimum": 100, "default": 30000, "description": "Total limit for http.request; for http.stream, the longest gap without incoming data." },
                    "max_response_bytes": { "type": "integer", "minimum": 1, "default": 10485760 },
                    "max_redirects": { "type": "integer", "minimum": 0, "default": 5 }
                }
            }
        }
    })
}

/// Renders the `forge.toml` JSON Schema as pretty JSON and optionally writes it to `out_path`.
pub fn run_schema(out_path: Option<&Path>) -> Result<String> {
    let schema = render_forge_toml_schema();
    let json = serde_json::to_string_pretty(&schema)
        .map_err(|e| CliError::InvalidArgument(format!("failed to serialize JSON schema: {e}")))?;
    if let Some(path) = out_path {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|e| CliError::Io {
                path: parent.to_path_buf(),
                message: format!("failed to create schema output directory: {e}"),
            })?;
        }
        fs::write(path, format!("{json}\n")).map_err(|e| CliError::Io {
            path: path.to_path_buf(),
            message: format!("failed to write JSON schema: {e}"),
        })?;
    }
    Ok(json)
}
