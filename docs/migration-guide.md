# Migrating from Tauri v2 or Electron to FORGE

FORGE brings together the lightweight binary footprint of **System WebViews** (`webview`) and the cross-OS rendering consistency of **Chromium** (`cef`) behind a single zero-macro Rust interface.

---

## 1. Concept Mapping

| Concept | Electron | Tauri v2 | FORGE |
| :--- | :--- | :--- | :--- |
| Backend language | Node.js / TypeScript | Rust | Rust (zero proc-macros) |
| Rendering engine | Chromium only | OS WebView only | **OS WebView OR Chromium 156** (`--runtime`) |
| Command registration | `ipcMain.handle("cmd", fn)` | `#[tauri::command]` + `generate_handler![]` | `App::new().command_typed("cmd", fn)` |
| Shared state | Module globals | `tauri::State<T>` | `forge::State<T>` |
| Streaming IPC | `webContents.send` / `MessagePort` | `tauri::ipc::Channel<T>` | `forge::Channel<T>` + `window.forge.stream(...)` |
| Binary IPC | `Buffer` / `Uint8Array` | `tauri::ipc::Response` | `forge::RawBytes` + `forge::Meta<T>` |
| App manifest | `package.json` + builder config | `tauri.conf.json` | Single `forge.toml` |
| Permissions | Custom preload / `contextBridge` | `capabilities/*.json` | `[permissions]` in `forge.toml` (`mode = "enforce"`) |
| Headless E2E tests | Playwright + real Electron window | WebDriver / mock runtime | `App::headless()` (sub-5ms, zero GUI) |

---

## 2. Migrating a Command from Tauri v2

**Tauri v2:**
```rust
#[tauri::command]
async fn greet(state: tauri::State<'_, AppState>, name: String) -> Result<String, String> {
    Ok(format!("Hello, {name}!"))
}
```

**FORGE:**
```rust
use forge::{App, ForgeError, State, impl_forge_schema};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
struct GreetReq { name: String }
impl_forge_schema!(struct GreetReq { name: String });

async fn greet(state: State<AppState>, req: GreetReq) -> Result<String, ForgeError> {
    let _ = &*state;
    Ok(format!("Hello, {}!", req.name))
}

fn main() -> forge::Result<()> {
    App::new()
        .state(AppState::default())
        .command_typed("greet", greet)
        .run()
}
```

Run `forge bindings` to generate `forge-commands.d.ts` with typed `window.forge.invoke("greet", { name })`.

---

## 3. Migrating from Electron (`ipcMain` / `preload.js`)

In FORGE you do **not** write a `preload.js` or `contextBridge.exposeInMainWorld(...)`:
- FORGE automatically injects `/__forge/bootstrap.js` with `window.forge.{invoke, invokeBytes, stream, listen, once, emit, emitTo, window, screen}`.
- Replace Electron's `BrowserWindow` options with `[window]` / `[windows.<label>]` in `forge.toml` or `app_handle.create_window(...)`.
- If your app depends on Chromium-specific CSS/Web APIs (like Electron), pass `--runtime cef` (or set `[runtime] default = "cef"` in `forge.toml`) without changing any application code.
