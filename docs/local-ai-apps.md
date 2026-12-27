# Building Local-First & AI Desktop Apps with FORGE

FORGE provides a complete, security-hardened Rust engine for **Local-First & AI Desktop Applications** (local LLM workbenches, coding assistants, RAG knowledge bases, audio/video AI studios, and developer tools) without requiring hand-rolled SSE parsers, insecure frontend API keys, or fragile process managers.

---

## 1. Quick Start (`--template ai-local`)

Scaffold a complete local-first AI workbench in seconds:

```bash
forge new my-ai-studio --template ai-local --runtime hybrid --ai
cd my-ai-studio
cargo test          # Verifies SQLite FTS5, Vault key isolation, and SSE streaming in < 1s
npm install
forge dev
```

The generated app wires together:
- **`Router::nest`** (`kb.*` and `chat.*` feature routers)
- **`SqlitePlugin`** (WAL mode, declarative migrations, FTS5 full-text index with auto-sync triggers)
- **`VaultPlugin` + `HttpPlugin` (`http.stream`)** (cloud LLM streaming with API keys injected in Rust + local Ollama / `llama-server` loopback streaming with instant `AbortController` cancellation)
- **Strict `[permissions]`** (denying `vault.get` so page JavaScript cannot read stored API keys; a key typed into the UI still passes through JavaScript once, on its way to `vault.set`)

---

## 2. Streaming HTTP / SSE with Rust-Side Key Injection (`http.stream`)

### Manifest Configuration (`forge.toml`)

```toml
[http]
# Permit loopback HTTP (127.0.0.1 / localhost / [::1]) for local Ollama, llama-server, vLLM, or LM Studio
# while keeping HTTPS-only enforcement for all external internet hosts.
allow_localhost = true

allow_origins = [
  "https://api.openai.com",
  "https://api.anthropic.com",
]

# Binds each OS Keychain entry usable in `vault_headers` (${vault:<key>}) to its own provider,
# so compromised frontend code cannot send a key to another origin or a local port.
[http.vault_key_origins]
openai_api_key = ["https://api.openai.com"]
anthropic_api_key = ["https://api.anthropic.com"]

[permissions]
mode = "enforce"
allow = ["http.stream", "vault.set", "vault.delete"]
# Omit `vault.get` so JavaScript cannot read stored secrets back.
```

### Frontend Streaming with Instant Cancellation (`forge-app-api/plugins`)

```ts
import { http } from "forge-app-api/plugins";

const controller = new AbortController();

const handle = http.stream(
  {
    url: "https://api.openai.com/v1/chat/completions",
    method: "POST",
    headers: { "Content-Type": "application/json" },
    // Resolved strictly inside the Rust host process from OS Keychain:
    vault_headers: { Authorization: "Bearer ${vault:openai_api_key}" },
    sse: true,
    body: JSON.stringify({ model: "gpt-4o-mini", stream: true, messages })
  },
  (event) => {
    if (event.kind === "sse" && event.data !== "[DONE]") {
      appendToken(event.data);
    }
  },
  { signal: controller.signal }
);

// Stop button cancels immediately and drops the upstream HTTP connection in Rust:
stopButton.onclick = () => controller.abort();

const summary = await handle.result;
```

### Security Invariants
- Secrets interpolated via `vault_headers` are **resolved in Rust and never sent to page JavaScript** and are stripped automatically if an HTTP redirect changes origin.
- Every `${vault:<key>}` reference must be bound in `[http.vault_key_origins]` (or listed in the broader `[http].allow_vault_keys`); other keys and destinations fail with `FORGE_PERMISSION_DENIED`.
- `http.stream` has no total time limit. `timeout_ms` (default 30 seconds) limits connecting, waiting for response headers, and each gap without incoming data; raise it for models that stay silent for a long time before answering.
- `[http].allow_localhost = true` permits plain HTTP **only** for loopback (`127.0.0.1`, `localhost`, `[::1]`) — external `http://` requests remain blocked.

---

## 3. Managed Local Sidecar Daemons (`SidecarPlugin`)

Orchestrate local inference servers (`llama-server`, `whisper-server`, `ollama`, Python/MCP workers) with automatic ephemeral port allocation, loopback health probes, log broadcasting (`sidecar:log`), process-group isolation, and zero-orphan `App::on_exit` LIFO cleanup:

```rust
use std::time::Duration;
use forge::plugins::{SidecarPlugin, SidecarSpec};
use forge::App;

let llama = SidecarSpec::new("llama-server")
    .args(["--model", "${model_path}", "--port", "${port}", "--host", "127.0.0.1"])
    .health_url("http://127.0.0.1:${port}/health")
    .startup_timeout(Duration::from_secs(30));

App::new()
    .plugin(SidecarPlugin::new().service("llm", llama))
    .run()?;
```

Frontend control (`forge-app-api/plugins`, gated by `[permissions]`):

```ts
import { listen } from "forge-app-api";
import { sidecar } from "forge-app-api/plugins";

listen<{ name: string; stream: string; line: string }>("sidecar:log", (ev) => {
  console.log(`[${ev.name}:${ev.stream}] ${ev.line}`);
});

const svc = await sidecar.start("llm", { model_path: "/models/qwen2.5.gguf" });
// svc.base_url => "http://127.0.0.1:<ephemeral-port>"
await sidecar.stop("llm");
```

### Process Safety Guarantees
- Never invokes `/bin/sh -c` or `cmd.exe /C` (arguments are passed directly to `Command::new`).
- `${port}` is always allocated by FORGE via `TcpListener::bind("127.0.0.1:0")`.
- On Unix, daemons run in their own process group (`process_group(0)`) and are torn down with `SIGTERM` → `SIGKILL` to `-pgid`; on Windows, teardown terminates the full process tree (`taskkill /PID <pid> /T /F`).
- Automatically registers an `App::on_exit` hook and `Drop` safety net so closing or panicking leaves zero orphaned GPU processes.

---

## 4. Sub-Millisecond Headless Testing

Every Local-First & AI capability exposes a deterministic in-memory seam so your entire AI backend is testable via `cargo test` in milliseconds:

- `SqlitePlugin::in_memory()` — real SQLite + FTS5 + migrations + vector search in RAM
- `MemoryVaultStore::new()` — deterministic keychain mock
- `MemoryHttpTransport::new().with_stream_chunks(...)` — scripted SSE streams & cancellation testing
- `MemorySidecarBackend::new().ready_after_polls(2).with_logs(...)` — scripted sidecar readiness, logs, and `app.shutdown()` teardown assertions

See [docs/sqlite.md](sqlite.md) and [docs/ai-native-testing.md](ai-native-testing.md) for complete reference details.
