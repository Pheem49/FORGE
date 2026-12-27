# OS Keychain Vault & Allow-Listed Sidecars (`VaultPlugin` & `ShellPlugin`)

FORGE v0.5 introduces two security-hardened native capability plugins:
- **`VaultPlugin` (`plugin-vault`):** Cross-platform OS Keychain / Credential Manager secret storage (`macOS Keychain`, `Windows Credential Manager`, and `Linux Secret Service / D-Bus` via pure-Rust crypto) behind a testable `VaultStore` seam.
- **`ShellPlugin` (`plugin-shell`):** Strict capability-scoped subprocess and bundled sidecar execution configured declaratively in `[shell.commands]` behind a testable `ShellExecutor` seam.

---

## 1. Purpose & User-Facing Behavior

### `VaultPlugin`
Desktop apps often need to persist OAuth tokens, API keys, or encryption keys without storing plaintext on disk. `VaultPlugin` scopes every secret automatically under your application's `[app].identifier` (`dev.forge.notes`), isolating credentials across apps while allowing deterministic zero-DBus testing via `MemoryVaultStore`.

### `ShellPlugin`
Desktop apps frequently bundle companion CLI binaries ("sidecars" such as `ffmpeg`, `rg`, or local ML runners) or invoke specific developer tools (`git status`). Rather than exposing arbitrary shell strings to JavaScript, `ShellPlugin` executes **only** logical command names declared in `[shell.commands]` (`forge.toml`), passing `argv` directly via `std::process::Command` (never `/bin/sh -c` or `cmd.exe /C`).

---

## 2. Public Interface

### `forge.toml` (`[shell.commands]` & `[permissions]`)

```toml
[app]
name = "forge-studio"
identifier = "dev.forge.studio"

[[shell.commands]]
name = "git-status"
program = "git"
args = ["status", "--short", "${arg}"]
sidecar = false
allow_flags = false

[[shell.commands]]
name = "ffprobe-json"
program = "ffprobe"
args = ["-v", "quiet", "-print_format", "json", "${arg}"]
sidecar = true      # Confined strictly inside current_exe().parent()
allow_flags = false # Blocks caller values starting with '-'

[permissions]
mode = "enforce"
allow = ["vault.*", "shell.execute", "shell.spawn"]
```

### Rust API (`forge::plugins`)

- **`VaultPlugin`:**
  - `VaultPlugin::new()` — Uses `OsKeyringStore` (`keyring`).
  - `VaultPlugin::new().with_store(MemoryVaultStore::new())` — In-memory test store for `App::headless()` and headless CI runners.
  - Commands:
    - `vault.get` (`{ key: string } -> string | null`)
    - `vault.set` (`{ key: string, value: string } -> void`)
    - `vault.delete` (`{ key: string } -> boolean`)
- **`ShellPlugin`:**
  - `ShellPlugin::new()` — Uses `OsShellExecutor` (`30s` default timeout, `4 MiB` output cap, `Stdio::null()` stdin).
  - `ShellPlugin::new().with_executor(RecordedShellExecutor::new()).with_sidecar_dir(...)` — Deterministic test double for `App::headless()`.
  - Commands:
    - `shell.execute` (`{ name: string, args?: string[] } -> { code: number, stdout: string, stderr: string }`)
    - `shell.spawn` (`{ name: string, args?: string[] } -> { pid: number }`)

---

## 3. Minimal Working Example

```rust
use forge::App;
use forge::plugins::{ShellPlugin, VaultPlugin};

fn main() -> forge::Result<()> {
    App::new()
        .plugin(VaultPlugin::new())
        .plugin(ShellPlugin::new())
        .run()
}
```

```ts
// Store & retrieve an API token in the native OS Keychain
await window.forge.invoke("vault.set", {
  key: "openai_api_key",
  value: "sk-proj-...",
});
const token = await window.forge.invoke("vault.get", { key: "openai_api_key" });

// Run a template-validated command declared in [[shell.commands]]
const out = await window.forge.invoke("shell.execute", {
  name: "git-status",
  args: ["src/"],
});
console.log(out.code, out.stdout);
```

---

## 4. Security Invariants & Platform Notes

1. **Zero Shell Interpreter Injection:** `OsShellExecutor` invokes `std::process::Command::new(&program).args(&args)` directly. Metacharacters such as `$(whoami)`, `;`, `|`, and backticks are never evaluated by a shell.
2. **Exact `${arg}` Arity & Flag-Injection Blocking:** Caller `args` must match the exact count of `"${arg}"` placeholders in `rule.args`. When `allow_flags = false` (the default), any caller-supplied value whose trimmed prefix starts with `'-'` is rejected with `400 FORGE_INVALID_PAYLOAD` (blocking attacks like `git --upload-pack=...`).
3. **Canonical Sidecar Confinement:** When `sidecar = true`, `program` is resolved through `Sandbox::resolve_existing_file` anchored to `current_exe().parent()`, blocking `..` traversal and symlink escapes with `403`.
4. **Pure-Rust Linux Secret Service:** On Linux, `VaultPlugin` uses `sync-secret-service` + `crypto-rust` (`zbus`), avoiding any C `libssl-dev` / OpenSSL build dependency.

---

## 5. Related v1.2 Capabilities (Local-First & AI Apps)

- **Rust-Side HTTP / SSE Secret Injection:** Combine `VaultPlugin` with `HttpPlugin`'s `vault_headers` (`${vault:<key>}`) and `[http.vault_key_origins]` so stored API keys are injected inside Rust, sent only to their bound origins, and never returned to page JavaScript while `vault.get` is denied (see [Local-First & AI Apps](local-ai-apps.md) and [Store, Autostart & HTTP](store-autostart-http.md)).
- **Managed Background Daemons (`SidecarPlugin`):** For long-running local servers (`llama-server`, `whisper-server`, `ollama`, Python/MCP workers) requiring ephemeral ports, loopback `/health` probes, `sidecar:log` streaming, and automatic `App::on_exit` process-tree teardown, use `SidecarPlugin` (see [Local-First & AI Apps](local-ai-apps.md)).
