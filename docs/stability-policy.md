# FORGE 1.0 Stability & SemVer Policy

Starting with `v0.9.0` (Release Candidate) and `v1.0.0`, FORGE follows strict Semantic Versioning (`MAJOR.MINOR.PATCH`) for both `forge-app` and `forge-app-cli`.

---

## 1. Stability Guarantees

- **Rust Public API (`forge-app`):**
  - Core types (`App`, `SetupContext`, `ShutdownContext`, `AppHandle`, `WindowHandle`, `WindowOptions`, `State<T>`, `Meta<T>`, `RawBytes`, `Channel<T>`, `AppConfig`, `ForgeError`, `HeadlessApp`, `Manifest`, `Config`, `TsSchema`, `Plugin`, `StandardPlugins`) are frozen for `1.x`.
  - Extensible enums (`forge::Error`, `forge::ErrorKind`) are marked `#[non_exhaustive]` so new diagnostic variants can be added in minor `1.x` releases without breaking downstream `match` arms.
- **Declarative Schema (`forge.toml`):**
  - All `1.x` releases remain backwards-compatible with existing `forge.toml` files; new keys always provide safe defaults.
- **JavaScript Bridge (`window.forge.*`):**
  - `invoke`, `invokeBytes`, `stream`, `listen`, `once`, `emit`, `emitTo`, `window.*`, and `screen.*` signatures remain backwards-compatible across `1.x`.
- **MSRV Policy:**
  - Minimum Supported Rust Version is **Rust 1.92+** (Edition 2024). MSRV bumps occur only in minor releases and are clearly announced in `RELEASE_NOTES.md`.

---

## 2. Deprecation & Security Updates

- Any deprecated API is marked `#[deprecated(since = "1.x.0", note = "...")]` and retained for the remainder of the `1.x` cycle.
- Security fixes (IPC auth, sandboxing, SSRF, updater crypto) are prioritized and backported to the active `1.x` release line.
