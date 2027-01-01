# Getting Started with FORGE

**FORGE** is a Rust-first desktop application platform (**"Write once. Choose your runtime. Ship anywhere."**). Build cross-platform desktop apps with **Rust** for backend logic and **Vanilla JS**, **React**, **Vue 3**, or **Svelte 5** for the UI—then switch between the lightweight **OS System WebView** (`WRY`) and embedded **Chromium 158** (`CEF`) without changing a single line of application code.

---

## 1. Prerequisites

Before installing FORGE, ensure your machine has the required toolchain:

### All Platforms
- **Rust `1.92+`** (`rustc` & `cargo`) via [rustup.rs](https://rustup.rs/).
- **Node.js `18+`** (only required when using the `react`, `vue`, or `svelte` frontend templates; `vanilla` needs no Node.js).

### Linux (Ubuntu / Debian / Pop!_OS)
Install WebKitGTK, GTK 3, AppIndicator, and packaging tools:

```bash
sudo apt update && sudo apt install -y \
  libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev \
  build-essential pkg-config patchelf
```

### Windows
- Install [Visual Studio C++ Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) (Desktop development with C++).
- **WebView2** is pre-installed on Windows 10/11.
- Optional bundlers: [NSIS](https://nsis.sourceforge.io/) for `.exe` installers or [WiX Toolset v4](https://wixtoolset.org/) for `.msi` installers.

### macOS
Install Apple's Xcode Command Line Tools:

```bash
xcode-select --install
```

---

## 2. Install the `forge` CLI

Choose one of the following installation methods (each installs the `forge` binary into `~/.cargo/bin`):

### From crates.io (Recommended)
```bash
cargo install forge-app-cli
```

### Directly from GitHub (`main`)
```bash
cargo install --git https://github.com/Entropy-Worlds/FORGE forge-app-cli
```

### From Local Source
```bash
git clone https://github.com/Entropy-Worlds/FORGE.git
cd FORGE
cargo install --path crates/forge-cli
```

Verify your environment and system dependencies at any time:

```bash
forge doctor
```

---

## 3. Create Your First Project

Scaffold a new application with `forge new` using any of the 4 built-in templates (`vanilla`, `react`, `vue`, `svelte`):

```bash
forge new my-app --template react
cd my-app
npm install
```

### Project Structure

```text
my-app/
├── Cargo.toml       # Depends on `forge-app`
├── forge.toml       # App metadata, windows, tray, bundling, and [permissions]
├── src/
│   └── main.rs      # Rust commands, state, plugins, and App::new().run()
└── src-ui/          # Frontend UI (HTML/CSS/JS, React, Vue 3, or Svelte 5)
```

### Minimal Example

**`src/main.rs`**
```rust
use forge::{App, ForgeError};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
struct GreetReq {
    name: String,
}

#[derive(Serialize)]
struct GreetRes {
    message: String,
}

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
const res = await window.forge.invoke<{ message: string }>("greet", {
  name: "FORGE",
});
console.log(res.message);
```

---

## 4. Run in Live Dev Mode (WebView or Chromium)

Start your app with live reload using either runtime—zero code changes required:

```bash
# OS System WebView (WRY + TAO)
forge dev --runtime webview

# Embedded Chromium 158 (CEF Views API — auto-cached in ~/.cache/forge/cef)
forge dev --runtime cef
```

Generate TypeScript definitions for your typed Rust commands and streams:

```bash
forge bindings
```

---

## 5. Build Release Installers

Package your application and embed UI assets into native OS bundles plus `SHA256SUMS` in `dist/`:

```bash
# Build all supported formats for the current OS
forge build --format all

# Or target a specific runtime & format
forge build --runtime cef --format appimage
```

---

## 6. Adding FORGE to an Existing Cargo Project

If you prefer wiring FORGE manually without `forge new`, add `forge-app` to your `Cargo.toml`:

```toml
[dependencies]
forge = { package = "forge-app", version = "1.3", features = ["plugins", "desktop-ui"] }
```

---

## Next Steps

- [Architecture Guide](architecture.md) — Understand the deep-module kernel, runtime adapters, and main-thread invariants.
- [`forge.toml` Reference](forge-toml.md) — Configure windows, menus, tray, permissions, and bundling.
- [Capability Permissions](permissions.md) — Learn how deny-by-default `[permissions]` protects IPC.
- [Native Plugins](plugins.md) — Explore all 14 built-in desktop plugins.
- [Chromium (`cef`) Runtime](cef.md) — Deep dive into CEF binary caching and multi-process subprocess gating.
- [Migration Guide (Tauri / Electron)](migration-guide.md) — Moving an existing desktop app to FORGE.
