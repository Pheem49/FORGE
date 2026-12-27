# Chromium Embedded Framework (`cef`) Runtime

FORGE supports running identical application code on either the OS system WebView (`tao` + `wry`) or a bundled **Chromium 158** engine via **`cef-rs`** (`--runtime cef`).

---

## 1. Purpose & User-Facing Behavior

Use `--runtime cef` when you require:
- Identical Blink rendering, CSS engine behavior, and V8 JavaScript execution across Linux, Windows, and macOS.
- Self-contained Linux distributions (such as AppImage or `.tar.gz`) that do not depend on the end user's installed `libwebkit2gtk` version.

Switch runtimes without modifying application Rust or JavaScript code:

```bash
# Run in development with Chromium
forge dev --runtime cef

# Package a self-contained Chromium release bundle
forge build --runtime cef
```

---

## 2. Public Interface & Configuration

### `forge.toml`

```toml
[runtime]
default = "webview" # "webview" | "cef"
# Optional per-OS runtime overrides (for example, ship lightweight OS WebViews on
# Windows & macOS while using Chromium CEF on Linux to avoid WebKitGTK quirks):
linux = "cef"
# windows = "webview"
# macos = "webview"

[runtime.cef]
sandbox = "auto" # "auto" (default) | "enforce" | "disabled"
# Optional CEF distribution override (defaults to forge::DEFAULT_CEF_VERSION):
# version = "158.1.1+158.0.7"
```

### Cargo Feature Flags

```toml
[dependencies]
forge = { package = "forge-app", version = "1.3", default-features = false }

[features]
default = ["webview"]
webview = ["forge/webview"]
cef = ["forge/cef"]
```

### Environment Variables

| Variable | Description |
| :--- | :--- |
| `FORGE_RUNTIME=cef` | Overrides `[runtime]` (including per-OS overrides) at launch. |
| `FORGE_CEF_SANDBOX=auto\|enforce\|disabled` | Overrides `[runtime.cef].sandbox` at launch. |
| `FORGE_CEF_VERSION=<ver>` | Overrides `[runtime.cef].version` (defaults to `forge::DEFAULT_CEF_VERSION`). |
| `CEF_PATH` | Path to extracted Chromium CEF binary distribution (automatically provisioned and cached by `forge dev` / `forge build` under `~/.cache/forge/cef/<version>/`). |
| `FORGE_SMOKE_TEST=1` | Boots Chromium, verifies full `forge://localhost` IPC, HTTP `Range` (`206`), and `X-Forge-Stream-Id` streaming parity, prints summary, and exits `0`. |

---

## 3. Minimal Example

```rust
use forge::{App, ForgeError};
use serde_json::{Value, json};

async fn ping(_payload: Value) -> Result<Value, ForgeError> {
    Ok(json!({ "engine": "ready" }))
}

fn main() {
    App::new()
        .command("ping", ping)
        .run()
        .expect("FORGE runtime failed");
}
```

Verify headless and live Chromium execution:

```bash
FORGE_SMOKE_TEST=1 forge dev --runtime cef
# Output:
# [FORGE_SMOKE_TEST] ready runtime=cef ua=Mozilla/5.0 (X11; Linux x86_64) ... Chrome/158.0.0.0 Safari/537.36
```

---

## 4. Architecture, Spike Findings & Security Invariants

### Multi-Process Subprocess Gate
Chromium spawns helper processes (`--type=renderer`, `--type=gpu-process`, `--type=utility`) using the **same executable**. `App::run()` executes `CefHost::enter_process()` (`cef::execute_process`) **before** starting Tokio, parsing state, or running `.setup(...)` hooks so child processes exit cleanly with zero host side effects.

### Custom Scheme (`forge://localhost`) & Origin Rules
- Both `WebViewHost` and `CefHost` serve application assets and IPC over the unified **`forge://localhost`** authority.
- In `CefHost`, `forge` is registered with:
  `STANDARD | DISPLAY_ISOLATED | SECURE | CORS_ENABLED | FETCH_ENABLED`
  - **Why `DISPLAY_ISOLATED` instead of `LOCAL`:** In Chromium/CEF, `CEF_SCHEME_OPTION_LOCAL` applies `file://` semantics, turning the page origin into an opaque `'null'` origin and blocking same-origin `fetch('/__forge_ipc/...')` calls under CORS. Combining `STANDARD | SECURE | DISPLAY_ISOLATED | CORS_ENABLED | FETCH_ENABLED` preserves a genuine `forge://localhost` tuple origin for Fetch/IPC while preventing external web origins from framing or linking to `forge://` resources.
- `PostData::elements` in `cef-rs` requires a pre-sized `vec![None; count]` buffer (`elements.len()` determines the maximum element count copied across C FFI).
- **Full Header Parity:** `CefHost` forwards all request headers from `cef::Request::header_map` (with `header_by_name` fallback) into `ProtocolRequest`, ensuring full parity with `WebViewHost` for `X-Forge-Token`, `X-Forge-Meta`, `X-Forge-Stream-Id` (`Channel<T>`), and HTTP `Range` (`206` / `416` media seeking).
- **OS Process Sandbox Policy (`[runtime.cef].sandbox`):**
  - `"auto"` (default): probes the host OS (Linux unprivileged user namespaces / setuid `chrome-sandbox`, macOS `libcef_sandbox.dylib`). Enables `no_sandbox = 0` whenever supported and falls back to `no_sandbox = 1` with a startup warning in restricted containers or unsupported hosts (`forge doctor` reports exact host status).
  - `"enforce"`: fails closed at startup if the OS process sandbox cannot be enabled.
  - `"disabled"`: explicitly opts out (`no_sandbox = 1`).
  - **Windows has no CEF OS sandbox yet:** FORGE does not link `cef_sandbox.lib`, so `"auto"` runs Chromium unsandboxed and `"enforce"` refuses to start. Prefer `--runtime webview` on Windows if the app displays untrusted content.
- **Native macOS `.app` & Helper Bundling:** `forge build --runtime cef --format app` and `forge dev --runtime cef` on macOS natively stage `Contents/Frameworks/Chromium Embedded Framework.framework` and all five Chromium Helper `.app` bundles (`Helper (GPU)`, `Helper (Renderer)`, `Helper (Plugin)`, `Helper (Alerts)`, `Helper`) without requiring external `bundle-cef-app` binaries. Packaged macOS bundles load the framework relative to `Contents/Frameworks/` without needing `CEF_PATH`.
- **Chromium Version Lifecycle:** `forge::DEFAULT_CEF_VERSION` is the single source of truth shared by `forge-app`, `forge-app-cli`, and CI, paired with a weekly automated update-check workflow (`.github/workflows/cef-update-check.yml`) that opens version-bump PRs (this needs the repository setting *Actions → General → Allow GitHub Actions to create and approve pull requests*) verified by the 3-OS live CEF smoke test matrix.

### Window Identification & Native Desktop UI
- `SchemeHandlerFactory::create` receives `browser: Option<&mut Browser>` with a stable `Browser::identifier()` (`Some(1)`, `Some(2)`, ...) for every asset and `fetch()` request, allowing multi-window routing to map browser IDs to FORGE window labels (falling back to `"main"` when `browser` is `None`).
- **Frameless Drag Regions & Close Interception:** `CefHost` implements `DragHandler::on_draggable_regions_changed` → `Window::set_draggable_regions` (automatically styled for `[data-forge-drag-region]`), `Window::set_always_on_top`, and `WindowDelegate::can_close` honoring `on_close = "close" | "hide" | "emit"` and `window.destroy()`.
- **Full Desktop UI Parity (v0.5+):** `CefHost` keeps `cef::run_message_loop()` intact while supporting:
  - **Native Menus (`[menu]` / `AppHandle::set_menu`):** Rendered via CEF Views (`MenuButton` + `MenuModel` bar above `BrowserView`) on Linux & Windows, and `NSApp` menu (`muda`) on macOS.
  - **System Tray (`[tray]` / `AppHandle::set_tray`):** Pumped on a dedicated GTK worker thread (`LinuxGtkTrayThread`) on Linux and directly on the UI thread on Windows & macOS, routing clicks onto `ThreadId::UI` via `cef::post_task`.
  - **Global Shortcuts (`GlobalShortcutPlugin`) & Native OS File Drop (`window:file-drop`):** Registered on CEF's UI thread (`GlobalHotKeyManager`) and extracted via two-phase `DragHandler::on_drag_enter` OS path caching.
