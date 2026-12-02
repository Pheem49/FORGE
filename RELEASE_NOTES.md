# FORGE Release Notes

All notable features, architectural milestones, and developer tooling updates for **FORGE** are documented in this file.

---

## v1.0.0 — "Write Once. Choose Your Runtime. Ship Anywhere." (2026-12-02)

**FORGE 1.0.0** is our first **General Availability** release, delivering a SemVer-stable, zero-proc-macro Rust desktop application platform that lets you switch freely between **OS System WebViews (`webview`)** and **Chromium 156 (`cef`)** without changing a single line of application code.

### 1.0 Platform Highlights
- **Dual-Runtime Parity (`webview` + Chromium 156 `cef`):** Multi-window management, close interception (`on_close`), unified frameless drag regions (`[data-forge-drag-region]`), Dark/Light Theme (`window:theme-changed`), Native Context Menus, Screen/Display API, System Tray, Native Menu Bars, Global Shortcuts, Native OS File Drop, Single-Instance Lock, Window State Persistence, SPA `spa_fallback`, and RFC 9110 HTTP `Range` (`206` / `416`) media streaming.
- **Zero-Macro JSON, Binary & Streaming IPC:** Plain `async fn` handlers with `State<T>`, `Meta<T>`, `RawBytes`, `Channel<T>`, `WindowHandle`, `AppHandle`, and `AppConfig` extractors, plus automatic TypeScript `.d.ts` interface & `ForgeStreamTypes` generation via `forge bindings`.
- **14 Built-in Native Plugins (`forge::plugins`):** Dialog, Clipboard, Notification, Sandboxed FS, Atomic KV Store, Rolling File Logger & Crash Reports, Cross-OS Autostart, Allow-Listed CORS-Free HTTP Client, OS Keychain (`VaultPlugin`), Allow-Listed Sidecar Execution & Live Streaming (`ShellPlugin`), Safe URL Opener, Global Shortcuts, Custom URI Deep Links, and Ed25519 Signed Auto-Updater.
- **Production Security & Performance:** Deny-by-default `[permissions]`, constant-time 256-bit `X-Forge-Token` CSRF defense, canonical symlink-safe `Sandbox`, SSRF-checked redirects, panic containment, **0.68 ms** avg `App::headless()` boot, **187,479 ops/sec** JSON IPC (`p50 = 3.4 µs`), **61,034 MiB/s** 1 MiB `RawBytes` throughput, and **469,547 chunks/sec** streaming IPC.
- **Complete Cross-OS Packaging & 3-OS CI:** `forge build` for `.deb`, `.AppImage`, `.tar.gz`, NSIS `.exe`, WiX v4 `.msi`, `.zip`, `.app`, `.dmg`, macOS `--universal` fat binaries, Apple `codesign` + `notarytool`, Windows `signtool`, Ed25519 `latest.json`, and `SHA256SUMS`—backed by 1.x SemVer stability (`docs/stability-policy.md`) and MSRV Rust `1.92+`.

---

## v0.9.0 — "Release Candidate: Dogfooding, API Freeze & Production Trust" (2026-12-02)

FORGE v0.9 is the **1.0 Release Candidate**, freezing the `1.0` public API contract, proving the full desktop stack in a real-world showcase application (`examples/forge-studio/`), publishing reproducible release benchmarks, and adding formal security, migration, and SemVer stability documentation.

### Highlights
- **1.0 Public API Freeze & SemVer Hardening**
  - Marked extensible enums `forge::Error` and `forge::ErrorKind` as `#[non_exhaustive]`, exported `forge::VERSION`, and added `crates/forge/tests/v0_9_api_stability_e2e.rs` locking the frozen `1.0` public API contract.
- **Real-World Dogfooding Showcase App (`examples/forge-studio/`)**
  - Added `forge-studio` (Local Notes & Streaming Assistant Workbench) as a workspace member exercising `Channel<T>` streaming + cancel, `StorePlugin`, `LogPlugin`, Dark/Light Theme, Native Context Menu, Screen API, `App::on_exit`, `App::command_typed`, strict `[permissions]`, and an end-to-end headless test.
- **Reproducible Benchmarks (`v0_9_benchmarks.rs` & `docs/benchmarks.md`)**
  - Measured release-mode kernel performance under the full security gate: **0.68 ms** avg headless boot, **187,479 ops/sec** JSON IPC (`p50 = 3.4 µs`, `p99 = 6.3 µs`), **61,034 MiB/s** 1 MiB `RawBytes` bidirectional throughput, and **469,547 chunks/sec** `Channel<T>` streaming throughput.
- **Production Trust Documentation**
  - Published `docs/security.md` (Formal Threat Model), `docs/migration-guide.md` (Tauri v2 & Electron migration), `docs/benchmarks.md`, and `docs/stability-policy.md` (1.0 SemVer & Rust 1.92+ MSRV policy).

---

## v0.8.0 — "3-OS Real Verification" (2026-12-02)

FORGE v0.8 hardens cross-OS distribution and live runtime verification across Linux, Windows, and macOS: adding a WiX v4 Windows `.msi` bundler, macOS `--universal` fat binary (`lipo`) support, Linux Wayland/X11 CEF & `forge doctor` diagnostics, and a 4-job 3-OS live smoke test CI matrix (`Linux WebView`, `Linux Chromium CEF`, `Windows WebView2`, and `macOS WKWebView`).

### Highlights
- **Windows Enterprise MSI Bundler (`forge build --format msi`)**
  - Added `MsiTarget` (`bundle/windows/msi.rs`) using WiX Toolset v4 (`wix build`) with deterministic RFC 4122 UUIDv5-shaped `UpgradeCode` derived from `[app].identifier`, SemVer normalization, Start Menu & Desktop shortcuts, custom URI scheme registry keys (`HKCU\Software\Classes\<scheme>`), CEF companion file inclusion, optional `signtool` Authenticode signing, and `SHA256SUMS`.
- **macOS Universal Binary Pipeline (`forge build --universal`)**
  - Added `--universal` to `forge build`, compiling both `aarch64-apple-darwin` and `x86_64-apple-darwin` targets and merging them via `lipo -create` before staging `.app`, `.dmg`, inside-out `codesign`, notarization, and `SHA256SUMS`.
- **Linux Wayland / X11 Hardening & Enhanced `forge doctor`**
  - Updated `CefHost` on Linux to pass `--ozone-platform-hint=auto` (overridable via `FORGE_CEF_OZONE_PLATFORM`) and CI-safe `--no-sandbox --disable-gpu --disable-dev-shm-usage` under `FORGE_SMOKE_TEST=1`.
  - Upgraded `forge doctor` to detect Linux `Wayland` / `X11` / `Headless` sessions with actionable hints and check `wix`, `signtool`, `lipo`, `codesign`, and `xcrun`.
- **3-OS Live Smoke Test Matrix in CI (`.github/workflows/ci.yml`)**
  - Expanded live `FORGE_SMOKE_TEST=1` verification to `smoke-linux` (WebKitGTK), `smoke-linux-cef` (real Chromium 156 with `~/.cache/forge/cef` caching), `smoke-windows-webview` (WebView2), and `smoke-macos-webview` (WKWebView).

---

## v0.7.0 — "Desktop Polish" (2026-12-02)

FORGE v0.7 delivers six core desktop UX and utility capabilities—Dark/Light theme detection & override, native context menus across WebView and CEF Views, Screen/Display API, atomic KV Store (`StorePlugin`), cross-OS Launch-at-Login (`AutostartPlugin`), and allow-listed Rust HTTP client (`HttpPlugin`)—with zero new external Cargo dependencies.

### Highlights
- **Dark / Light Theme (`window.theme`, `window.set_theme`, `window:theme-changed`)**
  - Added `Theme` (`Light | Dark`), `ThemePreference` (`System | Light | Dark`), and `[window].theme` in `forge.toml`, wired into `tao::event::WindowEvent::ThemeChanged` on `webview`, `WindowOp::SetTheme` across both `webview` and `cef`, `window.forge.window.{theme, setTheme}` in JS, and `HeadlessApp::simulate_theme_changed`.
- **Native Context Menus (`window.show_context_menu`, `context-menu:click`)**
  - Added imperative native popup menus reusing `MenuItemConfig` (`muda::ContextMenu` on Linux/Windows/macOS under `WebViewHost`, and CEF Views `Window::show_menu` + `ForgeMenuModelDelegate` under `CefHost`), with built-in `forge.*` action support and `HeadlessApp::{last_context_menu, click_context_menu}`.
- **Screen / Display API (`screen.displays`, `screen.primary`)**
  - Added `DisplayInfo` (`name`, `x`, `y`, `width`, `height`, `scale_factor`, `is_primary`), `AppHandle::{displays, primary_display}`, `window.forge.screen.{displays, primary}`, `ForgeScreenBridge` in `forge bindings`, and `HeadlessApp::set_displays`.
- **KV Store (`StorePlugin` — `plugin-store`)**
  - Added atomic, symlink-safe JSON key-value persistence (`Sandbox` + `store.json.tmp` → `rename`, auto-flushed on `on_exit`) behind `StoreBackend` (`FileStoreBackend` + `MemoryStoreBackend`), `State<AppStore>`, and `store.{get, set, delete, has, keys, clear}`.
- **Launch-at-Login (`AutostartPlugin` — `plugin-autostart`)**
  - Added cross-OS autostart (`autostart.{is_enabled, enable, disable}`) behind `AutostartBackend` (`OsAutostartBackend` for Linux XDG `.desktop`, macOS `LaunchAgents` `.plist`, and Windows `HKCU\...\Run`, plus `MemoryAutostartBackend`).
- **Allow-Listed HTTP Client (`HttpPlugin` — `plugin-http`)**
  - Added CORS-free Rust HTTP requests (`http.request` + binary `http.request_bytes`) behind `HttpTransport` (`UreqHttpTransport` + `MemoryHttpTransport`), strictly enforcing `[http].allow_origins` (exact & wildcard subdomains), HTTPS-by-default, manual redirect SSRF re-validation, timeouts, and response size caps.

---

## v0.6.0 — "Production Core" (2026-12-02)

FORGE v0.6 closes the core production runtime gaps for shipping real desktop applications: SPA history fallback and RFC 9110 HTTP `Range` (`206` / `416`) static asset serving, zero-macro streaming IPC (`Channel<T>`) with `ShellPlugin` live streaming, deterministic LIFO graceful shutdown (`App::on_exit` / `ShutdownContext`), and built-in rolling-file logging & crash reporting (`LogPlugin`).

### Highlights
- **SPA History Fallback & HTTP `Range` (`206 Partial Content` / `416`)**
  - Added `[app].spa_fallback` (`false` by default; enabled automatically in `react`, `vue`, and `svelte` starter templates) so extensionless client-side router paths serve `/index.html` with bootstrap injection while preserving `404` for missing asset files and `/__forge/*`.
  - Upgraded `ForgeKernel` static asset serving to advertise `Accept-Ranges: bytes`, support `bytes=start-end`, `bytes=start-`, and `bytes=-suffix` ranges with seekable disk reads (`File::seek` + `Read::take`), and recognize common media MIME types (`mp4`, `webm`, `mp3`, `ogg`, `wav`, `flac`, `m4a`, `pdf`).
- **Zero-Macro Streaming IPC (`Channel<T>`) & Live Sidecar Output**
  - Added `Channel<T>` (`FromContext` + `TypedFromContext`) with `send`, `is_cancelled`, and race-free `cancelled().await`, backed by window-scoped `StreamRegistry` cancellation (`__forge_cancel_stream`, automatic cancel on window close & app shutdown).
  - Added `window.forge.stream(command, payload, onMessage, opts?)` (returning `{ result, cancel }` and supporting `AbortSignal`), `ForgeStreamTypes` generation in `forge bindings`, and `HeadlessApp::invoke_stream` / `cancel_stream`.
  - Added `shell.stream` (`ShellStreamEvent`, `ShellStreamSummary`, `ShellExecutor::stream`) to `ShellPlugin` for line-by-line `stdout`/`stderr` streaming with immediate subprocess termination on cancel.
- **App Lifecycle & Graceful Shutdown (`on_exit` / `ShutdownContext`)**
  - Added `App::on_exit`, `SetupContext::on_exit`, `ShutdownContext` (`state<T>()`, `config()`, `block_on(...)`), `app:before-quit` event emission on `AppHandle::quit()`, LIFO panic-contained exit hook execution, bounded 5-second Tokio runtime shutdown, and `HeadlessApp::shutdown()`.
- **Built-in Logging (`LogPlugin`) & Crash/Panic Reporting**
  - Added feature-gated `plugin-log` (`LogPlugin`, `State<Logger>`, `LogSink`, `RollingFileLogSink`, `MemoryLogSink`, `[logging]` config) with `log.write`, `log.recent`, `log.path`, automatic flush on shutdown, automatic logging of caught IPC handler panics, and structured `crashes/crash-<ts>.log` backtrace reports.

---

## v0.5.0 — "Complete Desktop Parity & End-to-End Typed DX" (2026-11-27)

FORGE v0.5 delivers full desktop UI parity across `webview` and `cef` (`Tray`, `Native Menu`, `Global Shortcuts`, and `Native OS File Drop`), adds OS Keychain credential storage (`VaultPlugin`) and strict template-validated sidecar execution (`ShellPlugin`), and upgrades `forge bindings` into a coherence-safe, zero-proc-macro Rust → TypeScript schema generator (`TsSchema` + `App::command_typed`).

### Highlights
- **100% CEF Desktop UI Parity (`Tray`, `Native Menu`, `Global Shortcuts`)**
  - Kept `cef::run_message_loop()` intact (avoiding `tao` feature coupling and Linux message-pump deadlocks) while rendering native top-of-window menu bars on Linux & Windows via CEF Views (`MenuButton` + `MenuModel` bar above `BrowserView`) and `NSApp` menus (`muda`) on macOS.
  - Added `LinuxGtkTrayThread` (`runtime/desktop_ui.rs`) to pump `tray-icon` on an isolated background GTK thread under `CefHost` on Linux, and wired `GlobalHotKeyManager` + `cef::post_task(ThreadId::UI, ...)` for `GlobalShortcutPlugin`.
- **Native OS File Drag & Drop (`window:file-drop`)**
  - Added `window:file-hover` (`{ paths }`), `window:file-drop` (`{ paths }`), and `window:file-hover-cancelled` (`null`) across `WebViewHost` (`wry::with_drag_drop_handler`), `CefHost` (two-phase `ForgeDragHandler::on_drag_enter` OS path cache + anti-spoofing `__forge_complete_file_drop` gate), and `HeadlessApp::simulate_file_*`.
- **OS Keychain (`VaultPlugin`) & Allow-Listed Sidecars (`ShellPlugin`)**
  - Added `VaultPlugin` (`vault.get`, `vault.set`, `vault.delete`) scoped to `[app].identifier` behind `VaultStore` (`OsKeyringStore` using pure-Rust `crypto-rust` + native OS stores, plus `MemoryVaultStore`).
  - Added `ShellPlugin` (`shell.execute`, `shell.spawn`) behind `ShellExecutor` (`OsShellExecutor` + `RecordedShellExecutor`), enforcing `[shell.commands]` `${arg}` arity matching, leading `-flag` injection blocking (`allow_flags = false` by default), direct shell-free `Command` execution, and canonical `Sandbox` sidecar confinement.
- **Zero-Proc-Macro Rust → TypeScript Typegen (`TsSchema` & `App::command_typed`)**
  - Added `forge::TsSchema`, declarative `forge::impl_forge_schema!` (supporting `field?: T`, `Option<T>`, nested structs, and string-union enums), and coherence-safe `App::command_typed` alongside `App::command`.
  - Upgraded all built-in (`window.*`, `event.*`) and `forge::plugins::*` commands (plus all 4 starter templates and `hello-forge`) to `command_typed`, and updated `forge bindings` to emit deduplicated `export interface` declarations, populated `ForgeCommandTypes`, and `ForgeEventTypes`.

---

## v0.4.0 — "Production Desktop Parity & Trusted Distribution" (2026-11-27)

FORGE v0.4 closes the core production desktop gaps relative to Tauri and Electron while keeping FORGE's zero-macro, dual-runtime, and sub-5ms headless-testable design: adding declarative/imperative window close interception, unified custom titlebar drag regions across WebView & CEF Views, zero-overhead raw binary IPC, macOS/Windows code signing + notarization, an Ed25519-verified static OTA auto-updater, and core OS integration plugins (`opener`, `shortcut`, `deep-link`).

### Highlights
- **Window Lifecycle & CEF Views Parity**
  - Added `[window] on_close = "close" | "hide" | "emit"` (`CloseBehavior`), `window:close-requested` interception, `WindowHandle::destroy()` / `window.forge.window.destroy()`, and `always_on_top` across `WebViewHost`, `CefHost` (`WindowDelegate::can_close` + `set_always_on_top`), and `HeadlessApp::request_close`.
  - Added unified frameless titlebar drag regions via `[data-forge-drag-region]` / `[data-forge-no-drag]`: delegating `mousedown` on `webview` and wiring Blink CSS `-webkit-app-region: drag` into `CefDragHandler::on_draggable_regions_changed` → `Window::set_draggable_regions` on `cef`.
- **Zero-Macro Raw Binary IPC (`RawBytes` & `Meta<T>`)**
  - Added `forge::RawBytes` (`application/octet-stream`) and `forge::Meta<T>` (`X-Forge-Meta` JSON header extractor) supporting all 6 payload/reply combinations alongside standard `FromContext` extractors with zero procedural macros.
  - Updated `window.forge.invoke` / `invokeBytes` to automatically send and receive `Uint8Array` / `ArrayBuffer`, and added `fs.read_bytes` / `fs.write_bytes` to `AppFsPlugin`.
- **Code Signing, Notarization & Ed25519 Auto-Updater**
  - Added `CodeSigner` (`bundle/sign.rs`) behind `ProcessRunner`: inside-out macOS `codesign` (`dylib` → CEF helper `.app`s → `CEF.framework` → binary → `.app`) + `xcrun notarytool` + `xcrun stapler`, and Windows pre/post-NSIS `signtool`.
  - Added `forge signer keygen` / `forge signer sign`, `forge build --updater-key` emitting `dist/latest.json`, and `UpdaterPlugin` (`updater.check`, `updater.download_and_install`) enforcing HTTPS, monotonic SemVer, SHA-256, and metadata-bound Ed25519 verification (`v1\n<version>\n<platform>\n<url>\n<sha256>`).
- **Core OS Integration Plugins (`opener`, `shortcut`, `deep-link`)**
  - Added `OpenerPlugin` (`opener.open_url` with strict scheme allow-list blocking `javascript:`, `file:`, `data:`, and CLI flag injection).
  - Added `GlobalShortcutPlugin` (`shortcut.register` / `unregister` / `unregister_all` / `list` + `shortcut:triggered` + `HeadlessApp::trigger_shortcut`).
  - Added `DeepLinkPlugin` (`[app] schemes = [...]`, `deep_link.get_current`, `deep-link:open`) integrated with `SingleInstanceGuard` and OS installer manifests (`CFBundleURLTypes` in `Info.plist`, `MimeType=x-scheme-handler/...` in `.desktop`, and `HKCU\Software\Classes\...` in NSIS).

---

## v0.3.0 — "Trustworthy & Shippable" (2026-11-26)

FORGE v0.3 proves both runtimes (`webview` and real Chromium 156 `cef`) live end-to-end, enforces capability permissions by default, adds full desktop application features (multi-window, CEF Views API, system tray, native menus, single-instance lock, window-state persistence), expands `forge build` into a cross-OS installer pipeline, and rounds out developer tooling (`forge doctor`, `forge bindings`, Vue 3 & Svelte 5 templates, 3-OS CI & release workflows).

### Breaking Changes & Migration from v0.2
1. **Strict Permissions by Default (`[permissions]`)**
   - Omitting `[permissions]` in `forge.toml` now defaults to `mode = "enforce"` with an empty `allow = []` list (rejecting unlisted commands with HTTP `403` `FORGE_PERMISSION_DENIED`).
   - **Migration:** Run `forge permissions init` to auto-generate a strict `[permissions]` block from your registered commands, or explicitly opt out during prototyping with `allow = ["*"]` / `mode = "permissive"`.
2. **Cargo Package Renamed to `forge-app` (`[lib] name = "forge"`)**
   - Rust `use forge::*` imports are unchanged; in external `Cargo.toml` manifests declare `forge = { package = "forge-app", version = "0.3", default-features = false }`.
3. **`ForgeError::bad_request` HTTP Status Fix**
   - `ForgeError::bad_request(...)` now returns HTTP `400 Bad Request` (`ErrorKind::BadRequest`) instead of `422`; wire JSON `{ code, message, details }` is unchanged.

### Highlights
- **Live-Verified Chromium 156 (`CefHost` Views API) & 3-OS CI**
  - Rewrote `CefHost` onto CEF's native **Views API** (`window_create_top_level` + `browser_view_create` + `ForgeWindowDelegate`), enabling real `maximize`, `minimize`, `restore`, `set_fullscreen`, `set_size`, `set_position`, `show`, `hide`, and multi-window on Chromium.
  - Unified custom-scheme authority onto `forge://localhost` (`https://forge.localhost` on Windows WebView2) and configured CEF `DISPLAY_ISOLATED | STANDARD | SECURE | CORS_ENABLED | FETCH_ENABLED` scheme options.
  - Added `FORGE_SMOKE_TEST=1` (`__forge_ready` IPC round-trip + 30s watchdog) and `.github/workflows/ci.yml` (`ubuntu-24.04`, `windows-latest`, `macos-latest` + Linux `xvfb-run` live window smoke test + template build matrix).
- **Multi-Window, System Tray, Menus, Single-Instance & Window State**
  - Added `AppHandle` (`create_window`, `window`, `windows`, `emit_all`, `emit_to`, `set_tray`, `set_menu`, `quit`), `WindowOptions`, `[windows.<label>]`, built-in `window.*` & `event.*` IPC namespaces, and `window.forge.window` / `emit` / `emitTo` in JS.
  - Added opt-in `desktop-ui` feature (`tray-icon` + `muda`) supporting declarative `[tray]` and `[menu]` with native `forge.*` actions (`forge.quit`, `forge.show-main`, etc.) and headless test hooks (`HeadlessApp::click_menu`, `click_tray`).
  - Added `[app] single_instance = true` (`fd-lock` + authenticated loopback CLI argument forwarding via `app:second-instance`) and `[window] remember_state = true` (sandboxed `window-state.json` persistence with multi-monitor coordinate clamping).
- **Capability Permission System (`forge::kernel::permissions` & `forge permissions init`)**
  - Single-choke-point IPC enforcement supporting exact names, `namespace.*`, `*`, `deny` precedence, per-window `[permissions.windows.<label>]` overrides, and startup typo validation.
  - Added `FORGE_EXPORT_COMMANDS=<path>` and `forge permissions init`.
- **Cross-OS Bundler (`BundleTarget` Seam, Icon Pipeline & `SHA256SUMS`)**
  - Refactored `forge-cli` packaging into `bundle/` (`StagedApp` + `BundleTarget` trait) supporting `deb`, `appimage`, `tarball`, `nsis`, `zip`, `app`, and `dmg`, plus deterministic `SHA256SUMS` in `dist/`.
  - Added automatic icon pipeline (`icons.rs`) generating `.svg`, `128`/`256`/`512` `.png`, Windows `.ico`, and Apple `.icns` from a single source icon or FORGE's built-in badge.
- **Developer Experience & Deepened Architecture**
  - Added `forge bindings` (`.d.ts` generator with `ForgeCommandName` union + augmentable `ForgeCommandTypes`), `forge doctor` (environment diagnostics), and `--template vue` (Vue 3 + Vite + TS) & `--template svelte` (Svelte 5 + Vite + TS).
  - Split `kernel.rs` into focused private submodules (`kernel/{mod,assets,bootstrap,ipc,permissions,builtins,devtools,http}`), unified `forge::manifest::Manifest` across both crates, typed `ErrorKind`, and added `.github/workflows/release.yml`.

---

## v0.2.0 — "From Dev Loop to Distributable App" (2026-11-26)

FORGE v0.2 transforms the core dual-runtime framework into an end-to-end Rust desktop application builder with live reloading, React/Vite support, bidirectional push events, single-binary packaging, and built-in native plugins.

### Highlights
- **Bidirectional Rust → JS Push Events**
  - Added `WindowHandle::emit(event, payload)` and `SetupContext::window()` in Rust paired with `window.forge.listen` / `once` in JS, buffering early `.setup(...)` events until `DOMContentLoaded`.
- **Extended Window Controls & Live Dev Workflow**
  - Added `set_size`, `set_minimized`, `set_maximized`, `set_fullscreen`, `drag_window`, debounced `notify` CSS/HTML Hot Reload (`FORGE_DEV_WATCH=1`), `[dev]` Vite proxy, and `--template react`.
- **Single-Binary Asset Embedding & Initial Linux Bundler**
  - Zero-boilerplate `FORGE_EMBED_ARCHIVE` + `FORGE_EMBED_MANIFEST` compile-time embedding and initial `.tar.gz` / `.deb` packaging.
- **Standard Native Desktop Plugins (`forge::plugins`)**
  - `DialogPlugin`, `ClipboardPlugin`, `NotificationPlugin`, and sandboxed `AppFsPlugin`.

---

## v0.1.0 — "Write Once. Choose Your Runtime." (2026-11-26)

Initial MVP establishing FORGE's 2-crate deep-module architecture (`crates/forge` + `crates/forge-cli`) and runtime portability between OS System WebViews (`tao` + `wry`) and Chromium (`cef-rs`), plus `HeadlessApp` zero-GUI testing.
