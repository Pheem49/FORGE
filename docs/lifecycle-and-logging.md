# App Lifecycle, Logging, Crash Reporting & Production Assets

FORGE `v0.6` adds production lifecycle and diagnostic primitives: deterministic graceful shutdown hooks (`on_exit`), structured rolling-file logging & crash reporting (`LogPlugin`), SPA history fallback (`spa_fallback`), and RFC 9110 HTTP `Range` (`206 Partial Content`) static asset serving.

---

## 1. Graceful Shutdown (`App::on_exit` & `ShutdownContext`)

Register cleanup hooks on `App` or inside `SetupContext` (useful for plugins). Hooks execute in **LIFO order** after the native GUI event loop terminates and **before** FORGE's Tokio runtime shuts down (with a bounded 5-second Tokio shutdown timeout):

```rust
use forge::App;

fn main() -> forge::Result<()> {
    App::new()
        .on_exit(|ctx| {
            // Access registered State<T>, Config, or run async cleanup via ctx.block_on(...)
            ctx.block_on(async {
                // flush database pool or close connections
            });
        })
        .run()
}
```

### Lifecycle Guarantees
- **Stream Cancellation First:** All active `Channel<T>` IPC streams are cancelled before `on_exit` hooks run.
- **Panic Containment:** Each `on_exit` hook runs inside `catch_unwind` so a panicking hook never skips remaining cleanup hooks.
- **Frontend Notification:** Calling `AppHandle::quit()` emits `app:before-quit` (`null`) to open windows before closing.
- **Headless Testing:** Call `app.shutdown()` on `HeadlessApp` to execute and assert the exact same shutdown sequence deterministically.

---

## 2. Built-in Logging & Crash Reporting (`LogPlugin`)

Enable Cargo feature `plugin-log` (included in `plugins` and `StandardPlugins`) and configure `[logging]` in `forge.toml`:

```toml
[logging]
level = "info"           # "trace" | "debug" | "info" | "warn" | "error"
to_stderr = true
to_file = true           # writes to <os_data_local_dir>/<identifier>/logs/app.log
max_file_bytes = 5242880 # 5 MiB per file before rolling rotation
max_files = 5            # keeps app.log.1 .. app.log.5
crash_reports = true     # writes panic backtraces to logs/crashes/crash-<ts>.log

[permissions]
mode = "enforce"
allow = ["log.*", "window.*", "event.*"]
```

### Rust & JS Usage

- **Rust (`State<Logger>`):**
  ```rust
  use forge::State;
  use forge::plugins::Logger;

  async fn sync_data(logger: State<Logger>) -> Result<(), forge::ForgeError> {
      logger.info("sync", "starting background sync");
      Ok(())
  }
  ```
- **Frontend JS:**
  ```ts
  await window.forge.invoke("log.write", {
    level: "warn",
    target: "ui.editor",
    message: "Autosave took longer than expected",
    fields: { ms: 420 },
  });

  const recent = await window.forge.invoke("log.recent", { limit: 50 });
  const { dir } = await window.forge.invoke("log.path");
  ```
- **Automatic Panic & Crash Capture:**
  - Unhandled process panics (when `crash_reports = true`) write a structured report with app version, OS/arch, runtime, thread name, panic location, and `std::backtrace::Backtrace` into the sandboxed `crashes/` directory before chaining the previous panic hook.
  - Caught IPC handler panics inside `ForgeKernel` are automatically recorded to `State<Logger>` under target `forge::ipc`.
- **Testing Seam (`LogSink`):** Inject `LogPlugin::with_sink(Arc::new(MemoryLogSink::new()))` or `LogPlugin::with_dir(temp_dir)` in `HeadlessApp` tests.

---

## 3. SPA History Fallback & HTTP `Range` (`206 Partial Content`)

### SPA History Fallback (`[app] spa_fallback = true`)

Single-page applications using client-side history routing (React Router, Vue Router, SvelteKit) can enable:

```toml
[app]
assets = "dist-ui"
spa_fallback = true
```

When enabled, unmatched `GET`/`HEAD` paths without a file extension (for example `/settings/profile`) serve `/index.html` with FORGE's bootstrap script injected. Missing files with extensions (`/assets/missing.js`) and `/__forge/*` internal routes continue to return `404 Not Found`.

### HTTP `Range` Streaming (`206` / `416`)

FORGE's custom protocol (`forge://localhost`) automatically advertises `Accept-Ranges: bytes` and serves RFC 9110 single-range requests (`bytes=start-end`, `bytes=start-`, `bytes=-suffix`) across both `webview` and `cef`:

- **Disk-backed assets** use `File::seek` + `Read::take`, reading only the requested byte slice rather than loading large video/audio files into RAM.
- Out-of-bounds ranges return `416 Range Not Satisfiable` with `Content-Range: bytes */<total>`.
- All responses preserve canonical symlink-safe containment inside the assets root and strict CSP / `X-Content-Type-Options: nosniff` headers.
