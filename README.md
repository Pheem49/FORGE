<img src="docs/assets/forge-logo.svg" width="64" alt="FORGE Logo" />

# FORGE

**Write once. Choose your runtime. Ship anywhere.**

![FORGE Workbench](docs/assets/forge-workbench.png)

---

## What is FORGE?

**FORGE** is a Rust-first desktop application platform and builder. Build cross-platform desktop apps using **Rust** for application logic and **Vanilla JS**, **React**, **Vue 3**, or **Svelte 5** for the UI—then switch between the lightweight **OS System WebView** (`WRY`) and **Chromium 158** (`CEF`) without changing a single line of application code.

---

## Why FORGE?

| | System WebView (`--runtime webview`) | Chromium (`--runtime cef`) |
| :--- | :--- | :--- |
| **Engine** | WebKitGTK / WebView2 / WKWebView | Embedded Chromium 158 (CEF Views API) |
| **Rendering** | Native OS WebView | Identical Blink + V8 on Linux, Windows & macOS |
| **Bundle Size** | ~2–6 MB standalone / `.deb` / NSIS | Self-contained Chromium bundle / AppImage |
| **Code Changes** | None | None |

**IPC speed through a real window** (page JavaScript → Rust → page, Linux laptop, median of 5 launches):

| | WebView (WebKitGTK) | CEF (Chromium 158) |
| :--- | :--- | :--- |
| Small JSON call, one at a time | 0.25 ms | 0.79 ms |
| Small JSON calls, 50 in flight | 11,494 calls/s | 1,641 calls/s |
| 1 MiB binary round trip | 9.8 ms | 8.7 ms |

The much higher kernel-only figures in [Benchmarks](docs/benchmarks.md) are measured inside Rust and **do not go through a WebView**. Tauri and Electron have not been measured yet.

* **Axum-Style Rust Backend + Optional `#[derive(TsSchema)]`, Binary & Streaming IPC:** Compose feature modules with `Router::nest`, `CommandMiddleware` (`.layer`), and plain `async fn` handlers using `State<T>`, `Option<State<T>>`, `Meta<T>`, `RawBytes`, `Channel<T>`, `WindowHandle`, `AppHandle`, and `AppConfig`—plus `App::command_typed` with `#[derive(TsSchema)]` (`features = ["derive"]`) or zero-macro `impl_forge_schema!` for automatic TypeScript typegen via `forge bindings`.
* **Built for Local-First & AI Desktop Apps:** Bundled sandboxed `SqlitePlugin` (WAL + migrations + FTS5 + pure-Rust hybrid vector search), SSE streaming with API keys injected in Rust (`VaultPlugin` → `http.stream` `${vault:<key>}`; page JavaScript cannot read stored keys while `vault.get` is denied) and `[http].allow_localhost`, managed `SidecarPlugin` daemons (`llama-server` / `ollama` / `python` with auto-port, health probes, and zero-orphan `on_exit` teardown), and `forge new --template ai-local`.
* **AI-Agent-Native Sub-ms Headless Testing (`forge verify`):** Test your Rust commands, permissions, and events without a window in `0.68 ms/boot` via `App::test_harness()` (`ipc_trace()`, `assert_emitted::<T>()`, `assert_allowed()`/`assert_denied()`), single-command `forge verify --json` + `forge inspect --json`, `forge new --ai`, and 6-target 3-OS live smoke tests (`FORGE_SMOKE_TEST=1`).
* **Zero-Config-Hell Security & All-in-One Batteries:** Single-file `forge.toml` with IDE autocomplete (`forge schema`), audited least-privilege presets (`presets = ["desktop-core", "local-ai"]`), `forge permissions explain`, 16 lockstep plugins in one `forge-app` crate with automated CLI ↔ Cargo ↔ npm version-alignment checks in `forge doctor` & `forge inspect`, 256-bit `X-Forge-Token` CSRF protection, configurable CEF OS sandbox on Linux and macOS (**not available on Windows yet**, where CEF runs unsandboxed), SSRF-checked `HttpPlugin`, SQLite authorizer confinement, and canonical symlink-safe sandboxing.
* **Trusted Cross-OS Bundler & OTA Updater:** `forge build` generates icons, embeds UI assets, packages `.deb`, `.AppImage`, `.tar.gz`, NSIS `.exe`, WiX v4 `.msi`, `.zip`, native macOS CEF Helper `.app` bundles, `.dmg`, and macOS `--universal` fat binaries, code-signs & notarizes macOS/Windows builds, and emits/merges Ed25519-signed `latest.json` manifests for `UpdaterPlugin`.

---

## What It Can Do

* **Dual & Per-OS Hybrid Runtimes:** Switch between `webview` and `cef` via a single CLI flag—or mix runtimes per OS in `forge.toml` (e.g., lightweight `webview` on Windows/macOS + bundled Chromium `cef` on Linux to avoid WebKitGTK quirks), with automated `~/.cache/forge/cef` provisioning, unified `[data-forge-drag-region]` custom titlebars, SPA `spa_fallback`, and RFC 9110 HTTP `Range` media streaming.
* **Full Desktop UX Parity:** Declarative `[windows.<label>]`, close interception (`on_close = "close" | "hide" | "emit"`), `always_on_top`, Dark/Light Theme (`window:theme-changed`), Native Context Menus (`window.show_context_menu`), Screen/Display API (`screen.displays`), native OS file drag & drop (`window:file-drop`), `[tray]`, `[menu]`, single-instance lock, persistent window geometry, and LIFO `App::on_exit` graceful shutdown—across both `webview` and `cef`.
* **Starter Templates & Typed DX:** `forge new` for `vanilla`, `react`, `vue`, `svelte`, and `ai-local` (Local-First AI Workbench), `--runtime hybrid --ci --ai`, `forge bindings`, `forge inspect`, `forge verify`, `forge runtime`, `forge signer keygen`/`merge`, `forge permissions init`, and `forge doctor`.
* **16 Native Desktop Plugins (`forge::plugins`):** Sandboxed SQLite (`SqlitePlugin`: WAL + FTS5 + hybrid vector search), Managed Sidecar Daemons (`SidecarPlugin`), Allow-Listed CORS-Free HTTP & SSE Streaming with Rust-Side Key Injection (`HttpPlugin`), OS Keychain (`VaultPlugin`), Allow-Listed Subprocess Execution (`ShellPlugin`), File Dialogs, Clipboard, OS Notifications, Sandboxed App FS, Atomic KV Store, Rolling File Logger, Launch-at-Login, Safe URL Opener, Global Shortcuts, Custom URI Deep Links, and Ed25519 Signed Auto-Updater.

---

## Installation

### 1. System Prerequisites

* **All Platforms:** [Rust 1.92+](https://rustup.rs/) (`rustc` & `cargo`). [Node.js 18+](https://nodejs.org/) is only needed when using the `react`, `vue`, or `svelte` templates.
* **Linux (Ubuntu / Debian / Pop!\_OS):**
  ```bash
  sudo apt update && sudo apt install -y \
    libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev \
    build-essential pkg-config patchelf
  ```
* **Windows:** [Visual Studio C++ Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) (WebView2 is included with Windows 10/11; [NSIS](https://nsis.sourceforge.io/) is optional for `.exe` installers).
* **macOS:** Xcode Command Line Tools (`xcode-select --install`).

### 2. Install the `forge` CLI

Choose any of the following installation methods (all install the `forge` binary into `~/.cargo/bin`):

**Option A — Prebuilt Binary from GitHub Releases (Fastest, no compilation):**

Download the archive for your OS from [GitHub Releases](https://github.com/Pheem49/FORGE/releases/latest) (`forge-cli-linux-x86_64.tar.gz`, `forge-cli-macos-aarch64.tar.gz`, or `forge-cli-windows-x86_64.zip`) and place the `forge` executable on your `PATH`.

**Option B — From crates.io:**
```bash
cargo install forge-app-cli
```

**Option C — Directly from GitHub (latest `main`):**
```bash
cargo install --git https://github.com/Pheem49/FORGE forge-app-cli
```

**Option D — From Local Source:**
```bash
git clone https://github.com/Pheem49/FORGE.git
cd FORGE
cargo install --path crates/forge-cli
```

Verify your environment at any time with:
```bash
forge doctor
```

### 3. Add Library to an Existing Cargo Project (Optional)

If you prefer wiring FORGE manually without `forge new`, add `forge-app` to your `Cargo.toml`:

```toml
[dependencies]
forge = { package = "forge-app", version = "1.3", features = ["derive", "plugins", "desktop-ui"] }
```

---

## Quick Start

### 1. Scaffold a New Project

```bash
# Templates: vanilla | react | vue | svelte | ai-local
# Runtimes:  webview | cef | hybrid (OS WebView on Win/Mac + Chromium CEF on Linux)
forge new my-app --template react --runtime hybrid --ci --ai
# Or scaffold a Local-First AI Workbench (SQLite FTS5 + OS Keychain Vault + SSE Streaming):
forge new my-ai-app --template ai-local --runtime hybrid --ai
cd my-app
npm install
```

### 2. Write Rust Commands & Declare Permissions

**`src/main.rs`**
```rust
use forge::{App, ForgeError};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
struct GreetReq { name: String }

#[derive(Serialize)]
struct GreetRes { message: String }

async fn greet(req: GreetReq) -> Result<GreetRes, ForgeError> {
    Ok(GreetRes {
        message: format!("Hello, {}!", req.name),
    })
}

fn main() -> forge::Result<()> {
    App::new().command("greet", greet).run()
}
```

**`forge.toml`**
```toml
[app]
name = "my-app"
identifier = "dev.forge.myapp"

[permissions]
mode = "enforce"
allow = ["greet", "window.*", "event.*"]
```

**`src-ui/App.tsx`**
```ts
const res = await window.forge.invoke<{ message: string }>("greet", { name: "Pheem" });
```

### 3. Run & Package

```bash
# Live dev mode (OS System WebView or Chromium CEF)
forge dev --runtime webview
forge dev --runtime cef

# Build release installers + SHA256SUMS into dist/
forge build --format all
```

---

## Documentation

* [Getting Started](docs/getting-started.md) · [Release Notes](RELEASE_NOTES.md) · [Architecture Guide](docs/architecture.md) · [`forge.toml` Reference](docs/forge-toml.md)
* [Multi-Window & Lifecycle](docs/windows.md) · [Desktop Polish (Theme, Context Menu, Screen)](docs/desktop-polish.md) · [Native File Drop](docs/file-drop.md) · [Raw Binary IPC](docs/binary-ipc.md) · [Streaming IPC (`Channel<T>`)](docs/streaming-ipc.md) · [Lifecycle, Logging & Range Assets](docs/lifecycle-and-logging.md) · [Native Plugins](docs/plugins.md) · [Store, Autostart & HTTP](docs/store-autostart-http.md) · [Vault & Sidecar Shell](docs/vault-and-shell.md) · [Code Signing & Updater](docs/signing-and-updater.md)
* [System Tray & Menus](docs/tray-and-menu.md) · [Single-Instance Lock](docs/single-instance.md) · [Window State](docs/window-state.md)
* [Capability Permissions](docs/permissions.md) · [Zero-Config-Hell Security](docs/zero-config-security.md) · [Per-OS Hybrid Runtime](docs/hybrid-runtime.md) · [AI-Native Testing & `Router`](docs/ai-native-testing.md) · [SQLite, FTS5 & Vector Search](docs/sqlite.md) · [Local-First & AI Desktop Apps](docs/local-ai-apps.md)
* [Cross-OS Bundling](docs/bundling.md) · [Cross-OS Verification, MSI & Universal](docs/cross-os-verification.md) · [Chromium (`cef`) Runtime](docs/cef.md) · [TypeScript SDK (`forge-app-api`)](docs/js-api.md)
* [Typed TS Bindings](docs/typed-bindings.md) · [`forge doctor`](docs/doctor.md) · [Testing & Smoke Mode](docs/testing.md) · [Releasing](docs/releasing.md)
* [Security Threat Model](docs/security.md) · [Benchmarks](docs/benchmarks.md) · [Migration Guide (Tauri / Electron)](docs/migration-guide.md) · [1.0 Stability Policy](docs/stability-policy.md) · [FORGE Studio Showcase](examples/forge-studio/)
