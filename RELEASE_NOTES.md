# FORGE Release Notes

Notable milestones for **FORGE** (*Write once. Choose your runtime. Ship anywhere.*).

---

## v1.3.0 — Safer Vault Keys, Reliable Updates & Streams, Chromium 158 (2026-12-27)
- **Chromium 158:** Updated the bundled CEF runtime from 156.7.0 to 158.1.1.
- **Vault keys bound to origins:** Added `[http.vault_key_origins]`; the `ai-local` template now uses it. **Behavior change:** keys listed only in `[http].allow_vault_keys` are no longer sent to loopback servers through `allow_localhost`; bind the key to the loopback origin if you need this.
- **`http.stream`:** Streams are no longer cut off after `timeout_ms` (30 seconds by default) while data is still arriving; the timeout now applies to connecting, response headers, and each gap without data.
- **Updater:** Large downloads no longer fail after 60 seconds (only stalled transfers time out), and macOS `.app` updates are swapped in whole instead of being extracted over the installed app.
- **Linux WebView shutdown:** WebKit request objects are no longer released on background threads when the app exits while commands are still running, which risked memory corruption.
- **Smaller Linux CEF apps:** `forge build` now strips debug info from the bundled `libcef.so`, reducing it from about 1.4 GB to 270 MB.
- **Benchmarks:** Added `examples/ipc-bench`, which measures IPC through a real WebView or CEF window, and labelled the older kernel-only figures as such.
- **CI:** Fixed the weekly Chromium/CEF update check, which could not push its bump branch.

## v1.2.0 — CEF Hardening, Per-OS Hybrid Runtime, AI-Native Testing & Local-First AI Engine (2026-12-10)
- **Full CEF Header Parity & Live Smoke Verification:**
  - Fixed `CefHost` request header extraction to forward all headers via `cef::Request::header_map` (with `header_by_name` fallbacks), guaranteeing parity with `WebViewHost` for `X-Forge-Stream-Id` (`Channel<T>` streaming IPC), HTTP `Range` (`206` / `416` media seeking), `X-Forge-Meta`, and custom headers.
  - Upgraded `FORGE_SMOKE_TEST=1` to verify real `Range: bytes=0-15` (`206`) and `__forge_smoke_stream` (`X-Forge-Stream-Id`) round-trips across both engines.
- **Per-OS Hybrid Runtime (`--runtime hybrid`) & Native macOS CEF Bundling:**
  - Added first-class `forge new --runtime hybrid --ci` scaffolding (OS WebView on Windows & macOS + bundled Chromium CEF on Linux, plus a pre-wired 3-OS GitHub Actions release workflow), `forge runtime` (`--json` / `--current`) matrix diagnostics, and `forge signer merge` to combine per-OS signed `latest.json` manifests into one unified OTA feed (`docs/hybrid-runtime.md`).
  - Added concrete browser engine introspection in Rust (`RuntimeEngine`, `RuntimeResolution`, `RuntimeConfig::is_hybrid` / `matrix_for_host`) and JavaScript (`window.forge.engine`, `window.forge.isChromium`, and `engine()` / `isChromium()` in `forge-app-api`).
  - Added native macOS CEF `.app` bundle staging (`Contents/Frameworks/Chromium Embedded Framework.framework` + all 5 Chromium Helper `.app` bundles) shared by `forge build --runtime cef --format app` and `forge dev --runtime cef`, eliminating the external `bundle-cef-app` requirement and enabling packaged macOS bundles to launch without `CEF_PATH`.
  - Expanded CI live smoke testing to all 6 targets (`smoke-windows-cef`, `smoke-macos-cef`, `smoke-linux-cef`, plus WebView on all 3 OSes).
- **"Axum for Desktop" & AI-Agent-Native Verification (`docs/ai-native-testing.md`):**
  - Added composable `Router` (`.nest`, `.merge`, `.command_typed`, `.layer`), `Option<State<T>>` extractor, and zero-overhead `CommandMiddleware` (`CommandContext` / `CommandOutcome`) for cross-cutting logging, tracing, and auth guards.
  - Upgraded `HeadlessApp` (`App::test_harness()`) with `ipc_trace()`, `assert_emitted::<T>()`, `assert_allowed()` / `assert_denied()`, and `PermissionPolicy::audit_permissions()`.
  - Added `forge inspect [--json] [--check]`, `forge verify [--json] [--smoke]`, `forge new --ai` (generating tailored `AGENTS.md` + `build_app().test_harness()` tests in every template), and `mockTypedForgeIPC` in `forge-app-api/testing`.
- **Battery-Included Local-First & AI Desktop Engine (`docs/sqlite.md`, `docs/local-ai-apps.md`):**
  - Added opt-in bundled `SqlitePlugin` (`feature = "plugin-sqlite"`) with canonical `Sandbox` confinement, WAL mode, versioned Rust migrations, SQLite authorizer blocking `ATTACH`/`load_extension`/PRAGMA writes, read-only enforced `sqlite.query`, `State<AppDb>`, `SqlitePlugin::in_memory()`, FTS5, and pure-Rust hybrid cosine + BM25 Reciprocal Rank Fusion (`sqlite.vector_search`).
  - Added zero-key-leak streaming HTTP/SSE (`http.stream`) to `HttpPlugin` with built-in RFC SSE parsing, cooperative mid-stream cancellation, `[http].allow_localhost` for Ollama/`llama-server`, and Rust-side `${vault:<key>}` header injection governed by `[http].allow_vault_keys`.
  - Added `SidecarPlugin` (`plugin-sidecar`) for managed local daemons (`llama-server`, `whisper-server`, `ollama`, Python/MCP servers) with ephemeral port allocation, loopback health probes, `sidecar:log` streaming, process-group isolation, `App::on_exit` LIFO cleanup, and `MemorySidecarBackend`.
  - Added official `forge new my-ai-app --template ai-local` starter template and typed `sqlite`, `http.stream`, and `sidecar` wrappers in `forge-app-api/plugins`.
- **Zero-Config-Hell Security & All-in-One Batteries (`docs/zero-config-security.md`):**
  - Added audited least-privilege `[permissions].presets` (`desktop-core`, `standard-ui`, `local-storage`, `local-ai` with automatic `deny = ["vault.get"]`), per-window preset support, and `forge permissions explain [--window] [--json]` showing exact rule provenance.
  - Upgraded `forge permissions init` with `--preset`, least-privilege default denial of `vault.get` (opt-in `--include-secrets`), and non-destructive preservation of `[permissions.windows.*]`.
  - Added automated CLI ↔ `forge-app` (Cargo) ↔ `forge-app-api` (npm) `MAJOR.MINOR` version-alignment guard in `forge doctor`, `forge inspect`, and `forge verify`.
  - Added `forge schema [--out forge.schema.json]` emitting a Draft-07 JSON Schema for instant IDE autocomplete and typo checks in `forge.toml`.
- **Configurable CEF OS Sandbox & Automated Chromium Version Lifecycle:**
  - Added `[runtime.cef].sandbox = "auto" | "enforce" | "disabled"` (and `FORGE_CEF_SANDBOX`) with OS sandbox probing (`forge doctor --runtime cef` now reports pinned CEF version and OS sandbox capability).
  - Centralized `forge::DEFAULT_CEF_VERSION` & `forge::CHROMIUM_MAJOR_VERSION` as a single source of truth with `[runtime.cef].version` / `FORGE_CEF_VERSION` override support and a weekly automated Chromium/CEF update-check workflow.
- **Optional `#[derive(TsSchema)]` (`forge-app-derive`):**
  - Added optional `derive` Cargo feature on `forge-app` (default off to keep core zero-proc-macro, enabled in `forge new` templates) providing serde-aware `#[derive(TsSchema)]` (`rename`, `rename_all`, `skip`, `default`, `flatten`, `transparent`, `tag`, `content`, `untagged`, generics, and self-referential types).

## v1.1.0 — Rust Auto-Rebuild, Scoped Local Assets & `forge-app-api` (2026-12-06)
- **Rust Auto-Rebuild & Dev Server Lifecycle Hardening (`forge dev`):**
  - Added automatic Rust source watching (`src/`, `Cargo.toml`, `Cargo.lock`, `forge.toml` with 250ms debounce) that rebuilds and restarts the desktop binary **without restarting Vite**, recovering automatically from compile errors (`docs/dev-workflow.md`).
  - Added `--no-watch`, `--no-before-dev`, `-- <APP_ARGS>...` pass-through, `[dev].dev_timeout_secs`, `[dev].watch_paths`, `[dev].ignore_paths`, and fail-fast detection when `before_dev_command` exits early.
  - Fixed `forge dev` background process orphaning and Vite `Error: read EIO` by detaching `stdin` (`Stdio::null()`), isolating `before_dev_command` in its own Unix process group (`.process_group(0)`) with `SIGTERM` → `SIGKILL` teardown + `SignalGuard` (`SIGINT`/`SIGTERM`), and adding Windows `taskkill /T /F` process-tree cleanup.
- **Scoped Local File Streaming (`convertFileSrc` / `/__forge_asset/*`):**
  - Added `window.forge.convertFileSrc(path)` and `/__forge_asset/*` with RFC 9110 `Range` (`206`/`416`) seeking for `<video>`, `<audio>`, `<img>`, and PDFs across both `webview` and `cef` (and in `forge dev` proxy mode).
  - Enforced deny-by-default security via `[assets].scope` (`$APP_DATA`, `$PICTURES`, `$VIDEOS`, etc.), dynamic `AppHandle::allow_asset_file` / `allow_asset_dir`, canonical symlink/traversal confinement, `default-src 'none'; sandbox` CSP, and zero bootstrap injection (`docs/local-assets.md`).
- **TypeScript / JavaScript SDK (`forge-app-api`):**
  - Added zero-runtime-dependency `packages/api` (`forge-app-api`) with ESM/CJS/`.d.ts` subpath exports (`.`, `/window`, `/screen`, `/plugins`, `/testing`), Vitest/Jest mocking helpers (`mockForgeIPC`, `emitMockEvent`), and automatic `declare module "forge-app-api"` augmentation from `forge bindings` (`docs/js-api.md`).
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
