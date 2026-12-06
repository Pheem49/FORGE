# FORGE Release Notes

Notable milestones for **FORGE** (*Write once. Choose your runtime. Ship anywhere.*).

---

## v1.1.0 — Rust Auto-Rebuild, Scoped Local Assets & `@forge-app/api` (2026-12-06)
- **Rust Auto-Rebuild & Dev Server Lifecycle Hardening (`forge dev`):**
  - Added automatic Rust source watching (`src/`, `Cargo.toml`, `Cargo.lock`, `forge.toml` with 250ms debounce) that rebuilds and restarts the desktop binary **without restarting Vite**, recovering automatically from compile errors (`docs/dev-workflow.md`).
  - Added `--no-watch`, `--no-before-dev`, `-- <APP_ARGS>...` pass-through, `[dev].dev_timeout_secs`, `[dev].watch_paths`, `[dev].ignore_paths`, and fail-fast detection when `before_dev_command` exits early.
  - Fixed `forge dev` background process orphaning and Vite `Error: read EIO` by detaching `stdin` (`Stdio::null()`), isolating `before_dev_command` in its own Unix process group (`.process_group(0)`) with `SIGTERM` → `SIGKILL` teardown + `SignalGuard` (`SIGINT`/`SIGTERM`), and adding Windows `taskkill /T /F` process-tree cleanup.
- **Scoped Local File Streaming (`convertFileSrc` / `/__forge_asset/*`):**
  - Added `window.forge.convertFileSrc(path)` and `/__forge_asset/*` with RFC 9110 `Range` (`206`/`416`) seeking for `<video>`, `<audio>`, `<img>`, and PDFs across both `webview` and `cef` (and in `forge dev` proxy mode).
  - Enforced deny-by-default security via `[assets].scope` (`$APP_DATA`, `$PICTURES`, `$VIDEOS`, etc.), dynamic `AppHandle::allow_asset_file` / `allow_asset_dir`, canonical symlink/traversal confinement, `default-src 'none'; sandbox` CSP, and zero bootstrap injection (`docs/local-assets.md`).
- **TypeScript / JavaScript SDK (`@forge-app/api`):**
  - Added zero-runtime-dependency `packages/api` (`@forge-app/api`) with ESM/CJS/`.d.ts` subpath exports (`.`, `/window`, `/screen`, `/plugins`, `/testing`), Vitest/Jest mocking helpers (`mockForgeIPC`, `emitMockEvent`), and automatic `declare module "@forge-app/api"` augmentation from `forge bindings` (`docs/js-api.md`).
- **Website & Getting Started Guide:** Added the FORGE documentation site (`website/`), GitHub Pages deployment workflow, project logo, `docs/getting-started.md`, and direct `crates.io` install links.

## v1.0.0 — General Availability (2026-12-02)
First SemVer-stable GA release (MSRV Rust `1.92+`):
- **Dual-Runtime Parity (`webview` + Chromium 156 `cef`):** Multi-window, `on_close`, unified `[data-forge-drag-region]`, Dark/Light Theme, Native Context Menus, Screen API, System Tray, Native Menus, Global Shortcuts, Native File Drop, Single-Instance Lock, Window State, SPA `spa_fallback`, and HTTP `Range` (`206`/`416`).
- **Zero-Macro Typed, Binary & Streaming IPC:** `State<T>`, `Meta<T>`, `RawBytes`, `Channel<T>`, `App::command_typed`, and automatic `.d.ts` + `ForgeStreamTypes` via `forge bindings`.
- **14 Native Plugins (`forge::plugins`):** Dialog, Clipboard, Notification, Sandboxed FS, KV Store, Rolling Logger & Crash Reports, Autostart, Allow-Listed HTTP Client, OS Keychain (`VaultPlugin`), Allow-Listed Sidecar `ShellPlugin` (`execute`/`spawn`/`stream`), Opener, Global Shortcuts, Deep Links, and Ed25519 Signed Auto-Updater.
- **Security & Performance:** Default-enforce `[permissions]`, `X-Forge-Token` CSRF defense, canonical `Sandbox`, SSRF-checked redirects, `0.68 ms` headless boot, `187k ops/s` JSON IPC, `61 GiB/s` `RawBytes`, and `469k chunks/s` streaming.
- **Cross-OS Bundling & 3-OS CI:** `.deb`, `.AppImage`, `.tar.gz`, NSIS `.exe`, WiX v4 `.msi`, `.zip`, `.app`, `.dmg`, macOS `--universal`, code signing/notarization, Ed25519 `latest.json`, and `SHA256SUMS`.

## v0.9.0 — Release Candidate (2026-12-02)
- Froze `1.0` public API (`#[non_exhaustive]` on `Error`/`ErrorKind`, `forge::VERSION`, API contract test suite).
- Added [`examples/forge-studio/`](examples/forge-studio/) showcase app, release benchmark suite (`docs/benchmarks.md`), Security Threat Model (`docs/security.md`), Migration Guide (`docs/migration-guide.md`), and `1.0` Stability Policy (`docs/stability-policy.md`).

## v0.8.0 — 3-OS Real Verification (2026-12-02)
- Added WiX v4 Windows `.msi` bundler (`--format msi`) and macOS `--universal` fat binary (`lipo`) support.
- Hardened Linux Wayland/X11 CEF flags, upgraded `forge doctor`, and expanded CI to 4 live `FORGE_SMOKE_TEST=1` jobs across Linux (WebView + CEF), Windows, and macOS.

## v0.7.0 — Desktop Polish (2026-12-02)
- Added Dark/Light Theme (`window.theme`/`set_theme`, `window:theme-changed`), Native Context Menus (`window.show_context_menu`), and Screen/Display API (`screen.displays`/`primary`).
- Added zero-extra-dependency `StorePlugin`, `AutostartPlugin`, and allow-listed `HttpPlugin`.

## v0.6.0 — Production Core (2026-12-02)
- Added SPA `spa_fallback` and seekable HTTP `Range` (`206`/`416`) static asset serving.
- Added zero-macro `Channel<T>` streaming IPC (`window.forge.stream`, `shell.stream`), LIFO graceful shutdown (`App::on_exit`, `ShutdownContext`), and `LogPlugin` with rolling logs & crash reports.

## v0.5.0 — Complete Desktop Parity & Typed DX (2026-11-27)
- Completed CEF desktop UI parity (Tray, Native Menu, Global Shortcuts, two-phase anti-spoofing File Drop).
- Added `VaultPlugin`, `ShellPlugin`, and zero-proc-macro `TsSchema` / `App::command_typed` / `forge bindings` interface generation.

## v0.4.0 — Production Parity & Trusted Distribution (2026-11-27)
- Added `on_close` interception, unified `[data-forge-drag-region]`, raw binary IPC (`RawBytes` + `Meta<T>`), macOS/Windows code signing + notarization, Ed25519 `UpdaterPlugin`, `OpenerPlugin`, `GlobalShortcutPlugin`, and `DeepLinkPlugin`.

## v0.3.0 — Trustworthy & Shippable (2026-11-26)
- Moved `CefHost` onto Chromium 156 Views API, enforced strict `[permissions]` by default, renamed crate to `forge-app`, and added multi-window, tray/menus, single-instance lock, window state, cross-OS bundler, `forge doctor`, and Vue/Svelte templates.

## v0.2.0 — Dev Loop to Distributable App (2026-11-26)
- Added Rust → JS push events, extended window controls, live reload + Vite proxy, React template, single-binary asset embedding, `.tar.gz`/`.deb` bundler, and initial native plugins (`Dialog`, `Clipboard`, `Notification`, `AppFs`).

## v0.1.0 — Initial MVP (2026-11-26)
- Established the 2-crate deep-module architecture (`forge-app` + `forge-app-cli`), dual-runtime portability (`webview` + `cef`), and `HeadlessApp` testing.
