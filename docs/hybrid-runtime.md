# Per-OS Hybrid Runtime (`--runtime hybrid`)

FORGE lets you mix **OS System WebViews** (`webview`) and **bundled Chromium CEF** (`cef`) per operating system from a single Rust codebase, a single `forge.toml`, and a single signed OTA release.

---

## 1. Purpose & Why Hybrid Runtime Exists

Desktop teams historically faced an uncomfortable trade-off:
- **System WebView frameworks (like Tauri)** produce tiny ~2–6 MB installers on Windows (Edge WebView2, which is Chromium) and macOS (Apple WKWebView), but force **WebKitGTK** on Linux—where CSS, Canvas, WebGL, media codecs, and Wayland rendering frequently diverge across distributions.
- **Bundled Chromium frameworks (like Electron)** solve Linux consistency, but impose a **100–150 MB+ Chromium tax** on Windows and macOS even though Windows already ships Chromium via Edge WebView2.

With **FORGE Per-OS Hybrid Runtime**, you ship the best engine for each OS without changing application code:

| Target OS | Recommended Hybrid Runtime | Active Engine | Typical Installer |
| :--- | :--- | :--- | :--- |
| **Windows** | `webview` | Edge WebView2 (Chromium) | ~3–6 MB NSIS / MSI |
| **macOS** | `webview` (`--universal`) | Apple WKWebView (WebKit) | ~4–8 MB Universal `.dmg` |
| **Linux** | `cef` | Bundled Chromium 158 (CEF Views) | Self-contained `.AppImage` / `.deb` (zero `libwebkit2gtk` dependency) |

---

## 2. Public Interface

### Scaffold a Hybrid App (+ CI Release Workflow)

```bash
# Scaffold a React app with Per-OS Hybrid Runtime + ready-to-push 3-OS GitHub Actions release.yml
forge new my-app --template react --runtime hybrid --ci
cd my-app
npm install
forge runtime
```

### `forge.toml`

```toml
[runtime]
default = "webview"
linux = "cef"
windows = "webview"
macos = "webview"

[runtime.cef]
sandbox = "auto" # "auto" | "enforce" | "disabled"
```

Precedence order: `--runtime <webview|cef>` CLI flag → `FORGE_RUNTIME` env var → `[runtime].<os>` → `[runtime].default`.

### CLI Introspection & Multi-OS Release Tools

```bash
# Print the declarative 3-OS Runtime Matrix and active host engine
forge runtime

# Machine-readable JSON for CI workflows
forge runtime --json

# Print only the active runtime kind ("webview" or "cef")
forge runtime --current

# Verify host prerequisites for the active OS runtime
forge doctor

# Merge per-OS signed latest.json manifests from a 3-OS release matrix into one unified latest.json
forge signer merge dist-linux/latest.json dist-windows/latest.json dist-macos/latest.json \
  --out dist/latest.json \
  --notes "My App v1.2.0"
```

### Rust & JavaScript Engine Awareness

**Rust (`forge` crate):**
- `forge::RuntimeEngine` (`WebView2`, `WkWebView`, `WebKitGtk`, `Cef`) with `.as_str()`, `.display_name()`, and `.is_chromium()`.
- `RuntimeConfig::is_hybrid()`, `RuntimeConfig::matrix_for_host(os)`, `RuntimeConfig::resolve_detailed(os, cli_override, env_override)`.

**JavaScript / TypeScript (`window.forge` & `forge-app-api`):**
- `window.forge.runtime` → `"webview" | "cef"`
- `window.forge.engine` → `"webview2" | "wkwebview" | "webkitgtk" | "cef"`
- `window.forge.isChromium` → `boolean` (`true` on Windows `WebView2` and any `CEF` build; `false` on `WKWebView` / `WebKitGTK`)
- `forge-app-api` exports `engine()` and `isChromium()`, with full mocking support via `mockForgeIPC(handler, { runtime: "webview", engine: "webview2" })`.

---

## 3. Minimal Working Example

```ts
import { engine, isChromium, runtime } from "forge-app-api";

console.log(`Runtime=${runtime()} Engine=${engine()} Chromium=${isChromium()}`);

if (isChromium()) {
  // Enable Chromium-specific capabilities (for example on Windows WebView2 + Linux CEF)
  document.documentElement.classList.add("engine-chromium");
}
```

---

## 4. Platform Notes & Invariants

- **macOS `--universal` Compatibility:** Because the recommended Hybrid configuration uses `macos = "webview"`, `forge build --universal` builds an Apple Silicon + Intel fat binary on macOS while Linux builds a self-contained CEF bundle from the same `forge.toml`.
- **Single Signed OTA Feed (`forge signer merge`):** Merging per-OS `latest.json` files validates identical SemVer versions, rejects duplicate platform keys by default, and preserves every Ed25519 signature byte-for-byte without requiring the private key in the publish job.
- **Process Sandboxing:** Windows (`WebView2`) and macOS (`WKWebView`) inherit native OS WebView sandboxing; Linux (`CEF`) respects `[runtime.cef].sandbox = "auto" | "enforce" | "disabled"`. If you choose CEF on Windows, it runs without an OS sandbox for now (see [`docs/security.md`](security.md)).
