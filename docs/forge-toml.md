# `forge.toml` Manifest Reference

Both the `forge-app` runtime crate (`forge::Manifest`) and `forge-cli` share a single declarative schema for `forge.toml`.

> **IDE Autocomplete & Validation:** Run `forge schema --out forge.schema.json` and add `#:schema ./forge.schema.json` to line 1 of `forge.toml` for instant autocomplete, hover docs, and typo checks in VS Code (Even Better TOML), Cursor, Zed, and Taplo (see [Zero-Config-Hell Security](zero-config-security.md)).

---

## Complete Example

```toml
[app]
name = "forge-notes"
version = "0.5.0"
description = "Fast cross-runtime desktop notes"
identifier = "dev.forge.notes"
assets = "dist-ui"
icon = "icons/icon.png"
single_instance = true
exit_on_last_window_close = true
schemes = ["forge-notes"]

[window] # Primary "main" window
url = "/index.html"
title = "FORGE Notes"
width = 1100
height = 740
min_width = 720
min_height = 480
resizable = true
decorations = true
visible = true
always_on_top = false
on_close = "emit" # "close" (default) | "hide" | "emit"
devtools = true
remember_state = true
create_on_startup = true

[windows.settings] # Additional named window
url = "/settings.html"
title = "Preferences"
width = 520
height = 420
create_on_startup = false

[runtime]
default = "webview" # "webview" | "cef"
# Optional per-OS runtime overrides (e.g., ship lightweight OS WebViews on Windows/macOS
# and bundled Chromium CEF on Linux):
# linux = "cef"
# windows = "webview"
# macos = "webview"

[runtime.cef]
sandbox = "auto" # "auto" (default) | "enforce" | "disabled"
# version = "158.1.1+158.0.7"

[dev]
url = "http://127.0.0.1:5173"
before_dev_command = "npm run dev"
before_build_command = "npm run build"

[permissions]
mode = "enforce" # "enforce" (default) | "permissive"
allow = ["greet", "notes.*", "dialog.*", "fs.*", "window.*", "event.*"]
deny = ["fs.remove_file"]

[permissions.windows.settings]
allow = ["greet", "window.close"]

[tray]
icon = "icons/tray.png"
tooltip = "FORGE Notes"
menu = [
  { id = "forge.show-main", label = "Show Notes" },
  { separator = true },
  { id = "forge.quit", label = "Quit" },
]

[menu]
[[menu.submenu]]
label = "File"
items = [
  { id = "file.new", label = "New Note", accelerator = "CmdOrCtrl+N" },
  { separator = true },
  { id = "forge.quit", label = "Quit", accelerator = "CmdOrCtrl+Q" },
]

[bundle]
publisher = "FORGE Labs"
category = "Productivity"
copyright = "Copyright (c) 2026 FORGE Labs"
homepage = "https://github.com/Entropy-Worlds/FORGE"

[bundle.macos]
signing_identity = "Developer ID Application: FORGE Labs (TEAM123)"
entitlements = "macos/entitlements.plist"
notary_profile = "forge-notary"

[bundle.windows]
certificate_thumbprint = "0123456789ABCDEF0123456789ABCDEF01234567"
timestamp_url = "http://timestamp.digicert.com"

[updater]
endpoints = ["https://github.com/Entropy-Worlds/FORGE/releases/latest/download/latest.json"]
pubkey = "BASE64_ED25519_PUBLIC_KEY"

[[shell.commands]]
name = "git-status"
program = "git"
args = ["status", "--short", "${arg}"]
sidecar = false
allow_flags = false
```

---

## Environment Variable Overrides

| Variable | Effect |
| :--- | :--- |
| `FORGE_MANIFEST_DIR` | Directory containing `forge.toml` (defaults to `.`). |
| `FORGE_RUNTIME` | Overrides `[runtime]` (including per-OS overrides) (`webview` or `cef`). |
| `FORGE_CEF_SANDBOX` | Overrides `[runtime.cef].sandbox` (`auto`, `enforce`, or `disabled`). |
| `FORGE_CEF_VERSION` | Overrides `[runtime.cef].version` (defaults to `forge::DEFAULT_CEF_VERSION`). |
| `FORGE_ASSETS_DIR` | Overrides `[app].assets`. |
| `FORGE_DEV_URL` | Overrides `[dev].url` and enables the HTTP dev proxy. |
| `FORGE_DEV_WATCH=1` | Enables local static file live reload / CSS hot swap. |
| `FORGE_EXPORT_COMMANDS=<path>` | Writes registered command metadata JSON and exits `0` before opening a window. |
| `FORGE_SMOKE_TEST=1` | Verifies full window + `DOMContentLoaded` + IPC round-trip and exits `0`. |
