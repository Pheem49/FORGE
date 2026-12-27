# FORGE 1.0 Architecture Guide

FORGE follows **Deep Module** design principles (`codebase-design`): hiding dual-engine windowing, capability security, JSON/binary/streaming IPC, zero-macro TypeScript schema generation, asset sandboxing, code signing, and multi-OS packaging behind a compact, zero-proc-macro Rust interface.

---

## 1. Workspace Topology

1. **`crates/forge` (Cargo package: `forge-app`, library: `forge`)**
   - **Public Surface (1.0 Frozen + 1.2 Additive):** `App` (`command`, `command_typed`, `on_exit`), `TsSchema`, `impl_forge_schema!`, optional `#[derive(TsSchema)]` (`features = ["derive"]`, via `crates/forge-derive` / `forge-app-derive`), `SetupContext`, `ShutdownContext`, `AppHandle`, `WindowHandle`, `WindowOptions`, `CloseBehavior`, `Theme`, `ThemePreference`, `DisplayInfo`, `State<T>`, `Meta<T>`, `RawBytes`, `Channel<T>`, `AppConfig`, `Config`, `Manifest`, `CefConfig`, `CefSandboxMode`, `DEFAULT_CEF_VERSION`, `CHROMIUM_MAJOR_VERSION`, `Error`, `ErrorKind`, `ForgeError`, `Plugin`, `StandardPlugins`, `HeadlessApp`, `SingleInstanceGuard`, `WindowStateStore`, `VERSION`, and `forge::plugins::*` (14 native plugins).
   - **Shared Manifest Schema (`manifest.rs` + `cef_sandbox.rs`):** Single source of truth for `forge.toml` (`[app]`, `[window]`, `[windows.*]`, `[runtime]` with per-OS `linux`/`windows`/`macos` overrides, `[runtime.cef]` sandbox & version config, `[dev]`, `[permissions]`, `[tray]`, `[menu]`, `[bundle]`, `[bundle.macos]`, `[bundle.windows]`, `[updater]`, `[shell.commands]`, `[logging]`, `[http]`), OS CEF sandbox probing, `ExportedCommand` (`NamedTsType` + `stream_item_ts`), and `UpdateReleaseManifest` (`latest.json`), consumed by both `forge-app` and `forge-app-cli` (`default-features = false`).
   - **Private `kernel/` & `stream.rs` Submodules:**
     - `mod.rs` — Engine-neutral `ForgeKernel::handle_request` router and `dispatch_async`.
     - `ipc.rs` & `stream.rs` — POST/CSRF/token verification, single-choke-point `PermissionPolicy::check`, JSON / `RawBytes` / `Channel<T>` streaming routing, window-scoped `__forge_cancel_stream`, anti-spoofing CEF file-drop completion gates, and `CatchUnwindFuture` panic containment.
     - `permissions.rs` — Default-enforce capability policy (`allow`, `deny`, `namespace.*`, per-window overrides, startup typo guard).
     - `builtins.rs` — Auto-registered `command_typed` `window.*` (`close`, `destroy`, `theme`, `set_theme`, `show_context_menu`, `set_always_on_top`, `set_on_close`, etc.), `screen.*` (`displays`, `primary`), and `event.*` command namespaces.
     - `assets.rs` — In-memory / seekable disk asset serving, `spa_fallback`, RFC 9110 HTTP `Range` (`206` / `416`), `..` & symlink confinement, HTML `<script src="/__forge/bootstrap.js">` injection.
     - `bootstrap.rs` & `bootstrap.js` — Frozen `window.forge` client bridge (`invoke`, `invokeBytes`, `stream`, `window`, `screen`, unified `[data-forge-drag-region]` delegation, native file-drop navigation guards).
     - `devtools.rs` — `notify` live-reload watcher and `ureq` upstream dev server proxy.
   - **Window Coordinator & `RuntimeHost` Seam (`runtime/`):**
     - `WindowRegistry` coordinates multi-window state, `CloseDisposition`, `Theme`, `DisplayInfo`, `StreamRegistry`, `HostCommand`s, `HostEvent`s, native `forge.*` menu/tray/context-menu/shortcut actions, `SingleInstanceGuard` hooks, and `WindowStateStore` geometry persistence.
     - `desktop_ui.rs` — Shared `tray-icon` & `muda` (menu bar + context menu) builders plus `LinuxGtkTrayThread` for `CefHost`.
     - `WebViewHost` (`tao` + `wry` + `muda` + `global-hotkey`).
     - `CefHost` (`cef-rs` Chromium 158 **Views API**: top-level windows, menu bar & popup context menus, `ForgeDragHandler`, Wayland/X11 Ozone hints, `LinuxGtkTrayThread`, UI-thread `GlobalHotKeyManager`).

2. **`crates/forge-cli` (Cargo package: `forge-app-cli`, binary: `forge`)**
   - `forge new` — Scaffolds `vanilla`, `react`, `vue`, or `svelte` projects (`spa_fallback = true` on SPA templates) with `--runtime webview|cef|hybrid` and optional `--ci` 3-OS release workflow generation.
   - `forge dev` — Runs `[dev].before_dev_command`, enables live reload, provisions `~/.cache/forge/cef`, and launches the app (including native macOS dev `.app` staging for CEF).
   - `forge build` — Compiles release binaries (and macOS `--universal` fat binaries via `lipo`) with embedded UI archives, packages OS installers (`deb`, `appimage`, `tarball`, `nsis`, `msi` WiX v4, `zip`, `app`, `dmg`) with custom URI scheme registration, runs `CodeSigner`, and writes `dist/latest.json` + `SHA256SUMS`.
   - `forge signer` — Generates Ed25519 updater keypairs (`keygen`), signs detached releases (`sign`), and merges per-OS signed `latest.json` manifests (`merge`).
   - `forge runtime` — Inspects the declarative 3-OS runtime matrix (`hybrid` vs single-runtime), concrete host browser engine (`webview2` / `wkwebview` / `webkitgtk` / `cef`), and JSON/CI outputs.
   - `forge permissions init` & `forge bindings` — Inspect registered commands via `FORGE_EXPORT_COMMANDS` to generate `forge.toml` allow-lists and `.d.ts` TypeScript bindings (`ForgeCommandTypes` + `ForgeStreamTypes`).
   - `forge doctor` — Verifies toolchains, runtime strategy, Linux display session (`Wayland` / `X11` / `Headless`), CEF OS sandbox capability, and packaging/signing tools behind `ProcessRunner`.

3. **Reference Showcase Apps (`examples/`)**
   - `examples/hello-forge/` — Diagnostic workbench verified in 3-OS live smoke CI.
   - `examples/forge-studio/` — Full-featured Local Notes & Streaming Assistant reference application.
   - `examples/ipc-bench/` — Measures IPC from page JavaScript to Rust through a real window on either runtime (see [Benchmarks](benchmarks.md)).

---

## 2. Multi-Window, Capability & Binary IPC Request Flow

1. Page in window `"settings"` calls `window.forge.invoke("fs.read_bytes", { path: "avatar.png" })` (or `invokeBytes("fs.write_bytes", uint8, { path: "avatar.png" })`) over `forge://localhost`.
2. `WebViewHost` closure or `CefHost` `Browser::identifier()` stamps `ProtocolRequest { window: "settings", ... }`.
3. `ForgeKernel::handle_ipc` verifies `Sec-Fetch-Site`, constant-time `X-Forge-Token`, and `PermissionPolicy::check("settings", cmd)`.
4. On allow, the async handler executes inside `CatchUnwindFuture` with `WindowHandle`, `AppHandle`, `State<T>`, `Meta<T>`, and `RawBytes` / JSON deserialization, returning `application/json` or `application/octet-stream` directly.
