# FORGE Security Threat Model

FORGE is designed around **defense in depth** with secure defaults: untrusted or compromised web content running inside the UI layer (`WebView` or `Chromium CEF`) must never gain unapproved access to host OS resources, arbitrary filesystem paths, external network origins, or arbitrary process execution.

---

## 1. Trust Boundaries

| Boundary | Trust Level | Enforcement Mechanism |
| :--- | :--- | :--- |
| Frontend JS / DOM (`forge://localhost`) | **Untrusted** | Strict CSP (`default-src 'self'`), `X-Content-Type-Options: nosniff`, Same-Origin isolation |
| IPC Bridge (`/__forge_ipc/*`) | **Authenticated Gate** | `POST`-only, `Sec-Fetch-Site` check, constant-time 256-bit `X-Forge-Token`, strict window resolution, single-choke-point `PermissionPolicy::check` |
| Rust Host Process (`App`, Plugins) | **Trusted** | Panic containment (`CatchUnwindFuture`), canonical `Sandbox` confinement, explicit allow-lists |

---

## 2. Core Security Invariants

1. **Deny-by-Default Capability Permissions (`[permissions]`):**
   - Omitting `[permissions]` defaults to `mode = "enforce"` with `allow = []` (every command rejected with `403 FORGE_PERMISSION_DENIED`).
   - `deny` rules always take precedence over `allow` rules.
   - Per-window overrides (`[permissions.windows.<label>]`) prevent secondary/untrusted windows from invoking privileged main-window commands.
   - Strict window resolution never falls back to `"main"` if a calling window label is unknown or closed.
2. **CSRF & Cross-Origin Defense:**
   - Every `/__forge_ipc/*` call requires `POST`, rejects cross-origin `Sec-Fetch-Site` headers, and validates a per-launch 256-bit random `X-Forge-Token` in constant time (`constant_time_eq`).
3. **Canonical Symlink-Safe Sandboxing (`Sandbox`):**
   - All disk reads/writes (`ForgeKernel` static assets, `AppFsPlugin`, `StorePlugin`, `RollingFileLogSink`, `WindowStateStore`, `OsAutostartBackend`, `ShellPlugin` sidecars) verify canonical ancestor containment *before* creating directories or opening files, blocking `..` traversal, null bytes, and symlink escapes.
4. **Anti-Spoofing Native File Drop (CEF Two-Phase Gate):**
   - `ForgeDragHandler::on_drag_enter` caches OS-verified file paths in Rust; `__forge_complete_file_drop` ignores the JS request body completely so compromised JS cannot forge arbitrary host paths.
5. **Shell & Sidecar Hardening (`ShellPlugin`):**
   - Invokes `std::process::Command` directly (never `/bin/sh -c` or `cmd.exe /C`).
   - Requires explicit `[[shell.commands]]` declaration, exact `"${arg}"` placeholder arity, and blocks leading `'-'` flag injection by default (`allow_flags = false`).
6. **Outbound HTTP SSRF Protection (`HttpPlugin`):**
   - `[http].allow_origins` is empty (deny-all) and `allow_http = false` (HTTPS-only) by default.
   - Blocks non-HTTP(S) schemes and `user@host` credentials, and re-validates every `3xx` redirect target against `allow_origins`.
   - `[http.vault_key_origins]` binds each injected vault secret to specific origins. Keys listed only in `allow_vault_keys` can reach every `allow_origins` entry, but never loopback via `allow_localhost`.
7. **Cryptographically Verified Auto-Updates (`UpdaterPlugin`):**
   - Enforces HTTPS, monotonic SemVer comparison (anti-downgrade), SHA-256 integrity, and metadata-bound Ed25519 signatures (`v1\n<version>\n<platform>\n<url>\n<sha256>`).
8. **FFI Panic Containment:**
   - Every async IPC handler runs inside `CatchUnwindFuture`, and every `on_exit` hook runs inside `catch_unwind`, preventing Rust panics from unwinding across GTK/WebKit/Chromium C++ FFI stacks.
9. **OS Process Sandboxing (WebView vs. Chromium CEF):**
   - **OS WebView (`--runtime webview`):** Inherits the native OS browser engine's renderer sandbox (WebView2 on Windows, WKWebView on macOS, WebKitGTK bubblewrap on Linux).
   - **Chromium CEF (`--runtime cef`):** Controlled via `[runtime.cef].sandbox = "auto" | "enforce" | "disabled"` (or `FORGE_CEF_SANDBOX`):
     - **Linux:** Enables Chromium's OS sandbox (`no_sandbox = 0`) automatically when unprivileged user namespaces or a setuid `chrome-sandbox` helper are available; falls back with a warning in restricted CI/AppArmor containers under `"auto"`, or fails startup under `"enforce"`.
     - **macOS:** Loads `libcef_sandbox.dylib` in staged `.app` helper processes when sandbox is enabled.
     - **Windows:** Static `cef_sandbox.lib` linkage is not yet enabled in FORGE's default Cargo build; `"auto"` falls back with a clear diagnostic warning, and `"enforce"` fails closed rather than silently running unsandboxed. Run `forge doctor --runtime cef` to verify host sandbox status.

---

## 3. Developer Security Checklist

- Keep `[permissions] mode = "enforce"` in production (run `forge permissions init` instead of `allow = ["*"]`).
- Avoid `allow_flags = true` in `[[shell.commands]]` unless strictly required.
- Restrict `[http].allow_origins` to the exact API hosts your app needs.
- Never commit your Ed25519 updater private key (`forge signer keygen`); inject it via CI secrets.
- Code-sign and notarize macOS/Windows installers (`[bundle.macos]` / `[bundle.windows]`) before public distribution.
