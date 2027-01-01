<img src="docs/assets/forge-logo.svg" width="64" alt="FORGE logo" />

# FORGE

**Build desktop apps in Rust with a web UI. Use the system WebView, or switch to Chromium with one flag.**

[![CI](https://github.com/Entropy-Worlds/FORGE/actions/workflows/ci.yml/badge.svg)](https://github.com/Entropy-Worlds/FORGE/actions/workflows/ci.yml)
[![crates.io](https://img.shields.io/crates/v/forge-app.svg)](https://crates.io/crates/forge-app)
[![License](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#license)

[Website](https://entropy-worlds.github.io/FORGE/) · [Getting started](docs/getting-started.md) · [Docs](#documentation) · [Report a problem](https://github.com/Entropy-Worlds/FORGE/issues)

![The same FORGE app started with the system WebView, then with Chromium](docs/assets/runtime-switch.gif)

*The same app on both runtimes. Build time is cut.*

## Why

System WebViews keep apps small, but Linux uses WebKitGTK, which can render CSS, canvas, and video differently from the browsers you tested in. Bundling Chromium fixes that, and makes every download much larger.

FORGE lets you choose per platform, with the same Rust code and the same UI:

```bash
forge dev --runtime webview   # WebView2, WKWebView, or WebKitGTK
forge dev --runtime cef       # bundled Chromium
```

Or set it once in `forge.toml`, so only Linux users download Chromium:

```toml
[runtime]
default = "webview"
linux = "cef"
```

## Quick start

You need [Rust 1.92+](https://rustup.rs/) and, on Linux, a few [system packages](#system-packages).

```bash
cargo install forge-app-cli
forge new my-app
cd my-app
forge dev
```

To skip compiling the CLI, download it from [Releases](https://github.com/Entropy-Worlds/FORGE/releases/latest). For another starter, add `--template react`, `vue`, `svelte`, or `ai-local`, then run `npm install` in the new folder.

## What the code looks like

A command is a plain `async fn`:

```rust
use forge::{App, ForgeError};

async fn greet(name: String) -> Result<String, ForgeError> {
    Ok(format!("Hello, {name}!"))
}

fn main() -> forge::Result<()> {
    App::new().command("greet", greet).run()
}
```

Allow it in `forge.toml`. Commands that are not listed are refused:

```toml
[permissions]
mode = "enforce"
allow = ["greet"]
```

Call it from your page:

```js
const message = await window.forge.invoke("greet", "Ada");
```

## What is included

- **16 plugins:** SQLite with full-text and vector search, OS keychain, HTTP and streaming, dialogs, notifications, global shortcuts, signed updates, and [more](docs/plugins.md).
- **Desktop features:** [multiple windows](docs/windows.md), [tray and menus](docs/tray-and-menu.md), [file drop](docs/file-drop.md), and [saved window positions](docs/window-state.md).
- **Tests without a window:** run your commands, permissions, and events in a normal `cargo test` with [`App::test_harness()`](docs/ai-native-testing.md).
- **Installers:** `forge build` makes `.deb`, `.AppImage`, `.exe`, `.msi`, `.app`, and `.dmg` files, each on its own OS. See [bundling](docs/bundling.md).
- **TypeScript types:** [`forge bindings`](docs/typed-bindings.md) generates them from your Rust commands.

## WebView or Chromium?

| | System WebView | Chromium |
| :--- | :--- | :--- |
| **App size** | About 2–6 MB | About 370 MB unpacked, 120 MB as a `.deb` (Linux) |
| **Rendering** | Depends on the OS | Same engine on every OS |
| **Small call from page to Rust** | 0.25 ms | 0.79 ms |
| **50 calls at once** | 11,494 calls/s | 1,641 calls/s |
| **Process sandbox** | Provided by the OS WebView | Linux and macOS only |

Speeds are from one Linux laptop, through a real window. [Method and limits](docs/benchmarks.md).

## Before you choose FORGE

- **It is a young project.** The API follows a [stability policy](docs/stability-policy.md), but few people have tried it yet. [Tauri](https://tauri.app/) and [Electron](https://www.electronjs.org/) have far larger communities.
- **Chromium has no OS sandbox on Windows yet.** Use the WebView there if your app shows untrusted content.
- **Desktop only.** There is no iOS or Android support.

Tried it and got stuck? [Open an issue](https://github.com/Entropy-Worlds/FORGE/issues) and say where. Early feedback decides what gets fixed first.

## System packages

- **Linux (Ubuntu, Debian, Pop!\_OS):**
  ```bash
  sudo apt update && sudo apt install -y \
    libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev \
    build-essential pkg-config patchelf
  ```
- **Windows:** [Visual Studio C++ Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/). [NSIS](https://nsis.sourceforge.io/) is only needed to build `.exe` installers.
- **macOS:** `xcode-select --install`

[Node.js 18+](https://nodejs.org/) is needed for the React, Vue, Svelte, and `ai-local` templates. Run `forge doctor` to check your setup.

## Documentation

- **Start here:** [Getting started](docs/getting-started.md) · [`forge.toml` reference](docs/forge-toml.md) · [Moving from Tauri or Electron](docs/migration-guide.md) · [Development workflow](docs/dev-workflow.md)
- **Runtimes:** [Chromium](docs/cef.md) · [Different runtime per OS](docs/hybrid-runtime.md)
- **Rust and JavaScript:** [Plugins](docs/plugins.md) · [Binary data](docs/binary-ipc.md) · [Streaming](docs/streaming-ipc.md) · [TypeScript SDK](docs/js-api.md) · [SQLite](docs/sqlite.md) · [Local AI apps](docs/local-ai-apps.md)
- **Security:** [Permissions](docs/permissions.md) · [Presets](docs/zero-config-security.md) · [Threat model](docs/security.md)
- **Shipping:** [Bundling](docs/bundling.md) · [Signing and updates](docs/signing-and-updater.md) · [Testing](docs/testing.md) · [`forge doctor`](docs/doctor.md)
- **Project:** [Architecture](docs/architecture.md) · [Release notes](RELEASE_NOTES.md) · [Example app](examples/forge-studio/) · [All docs](docs/)

## License

MIT or Apache-2.0, at your option.
