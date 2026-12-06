# Live Development Workflow (`forge dev`)

FORGE's `forge dev` runner orchestrates your frontend dev server (Vite, React, Vue, Svelte) and your Rust desktop binary with automatic live reload, **Rust auto-rebuild**, and clean process-group lifecycle management across Linux, macOS, and Windows.

---

## 1. Purpose & Behavior

- **Frontend HMR + Rust Auto-Rebuild:** `forge dev` starts `[dev].before_dev_command` once (keeping Vite running across restarts) and watches your Rust source files (`src/`, `Cargo.toml`, `Cargo.lock`, `forge.toml`). Saving a Rust file debounces for `250 ms`, cleanly terminates the running app, and relaunches `cargo run`.
- **Compile-Error Recovery:** If `cargo run` fails to compile, `forge dev` stays alive in watch mode and automatically retries on the next file save. Closing the app window normally (exit code `0`) exits `forge dev` and shuts down the frontend dev server.
- **Zero Orphan Processes & Zero TTY Corruption:** `before_dev_command` runs with `stdin` detached (`Stdio::null()`) inside its own Unix process group (`.process_group(0)`). On normal exit, `Ctrl+C` (`SIGINT`/`SIGTERM`), or startup timeout, `forge dev` tears down the entire process tree (`SIGTERM` → grace window → `SIGKILL` on Unix; `taskkill /T /F` on Windows).
- **Fail-Fast Startup:** If `before_dev_command` exits prematurely before `[dev].url` accepts TCP connections (e.g. missing `node_modules`), `forge dev` aborts immediately with the child exit code instead of waiting for the full timeout.

---

## 2. Public Interface

### CLI Flags

```bash
forge dev [OPTIONS] [-- <APP_ARGS>...]
```

| Flag | Description |
| :--- | :--- |
| `--manifest-path <PATH>` | Path to `forge.toml` (defaults to `./forge.toml`). |
| `--runtime <webview\|cef>` | Override `[runtime].default` for this session. |
| `--release` | Compile and run with Cargo `--release`. |
| `--no-watch` | Disable automatic Rust rebuild/restart on `.rs` / `Cargo.toml` changes. |
| `--no-before-dev` | Skip spawning `[dev].before_dev_command` (useful when Vite is already running in another terminal). |
| `-- <APP_ARGS>...` | Forward trailing arguments directly to your application binary (`cargo run -- <ARGS>`). |

### `forge.toml` (`[dev]`)

```toml
[dev]
url = "http://127.0.0.1:5173"
before_dev_command = "npm run dev"
before_build_command = "npm run build"
dev_timeout_secs = 30
watch_paths = ["src", "Cargo.toml", "Cargo.lock", "forge.toml"]
ignore_paths = ["generated"]
```

---

## 3. Minimal Working Example

```bash
# Default: starts Vite once, watches Rust sources, and relaunches on save
forge dev

# Switch to Chromium 156 (CEF) and forward custom flags to the binary
forge dev --runtime cef -- --verbose --profile demo

# Use an already-running frontend dev server without Rust auto-rebuild
forge dev --no-before-dev --no-watch
```

---

## 4. Platform Notes & Invariants

- Editor swap/temp files (`*.swp`, `*.swo`, `*.tmp`, `*~`, `.#*`) and build/dependency directories (`target`, `dist`, `node_modules`, `.git`) are always ignored by the Rust watcher.
- On Unix, `forge dev` installs a reference-counted `SIGINT`/`SIGTERM` handler (`SignalGuard`) that resets automatically to `SIG_DFL` in child `cargo` processes on `execve()`, ensuring `Ctrl+C` cleanly terminates both the app and the isolated frontend process group.
