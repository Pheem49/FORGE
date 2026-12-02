# Streaming IPC (`Channel<T>`) & Live Sidecar Output

FORGE supports zero-macro, strongly typed streaming IPC from Rust to the frontend across both **System WebView (`webview`)** and **Chromium (`cef`)** runtimes, with cooperative cancellation (`AbortSignal` / `cancel()`), `forge bindings` TypeScript type generation, and live `stdout`/`stderr` streaming in `ShellPlugin`.

---

## 1. Rust Interface (`Channel<T>`)

Accept `Channel<T>` in any plain `async fn` command handler (just like `State<T>`, `WindowHandle`, or `Meta<T>`):

```rust
use forge::{App, Channel, ForgeError, impl_forge_schema};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
struct PromptReq {
    prompt: String,
}
impl_forge_schema!(struct PromptReq { prompt: String });

#[derive(Serialize)]
struct TokenChunk {
    text: String,
}
impl_forge_schema!(struct TokenChunk { text: String });

#[derive(Serialize)]
struct PromptSummary {
    total_tokens: usize,
    cancelled: bool,
}
impl_forge_schema!(struct PromptSummary {
    total_tokens: usize,
    cancelled: bool,
});

async fn generate(
    chan: Channel<TokenChunk>,
    req: PromptReq,
) -> Result<PromptSummary, ForgeError> {
    let words: Vec<&str> = req.prompt.split_whitespace().collect();
    for (idx, word) in words.iter().enumerate() {
        if chan.is_cancelled() {
            return Ok(PromptSummary {
                total_tokens: idx,
                cancelled: true,
            });
        }
        chan.send(TokenChunk {
            text: format!("{word} "),
        })?;
    }
    Ok(PromptSummary {
        total_tokens: words.len(),
        cancelled: false,
    })
}

fn main() -> forge::Result<()> {
    App::new()
        .command_typed("ai.generate", generate)
        .run()
}
```

### `Channel<T>` Methods

| Method | Description |
| :--- | :--- |
| `chan.send(item)` | Pushes a serialized chunk to the calling window (`Err(FORGE_STREAM_CANCELLED)` if already cancelled). |
| `chan.is_cancelled()` | Returns `true` when cancelled by JS, window close, or app shutdown. |
| `chan.cancelled().await` | Race-free async future that resolves on cancellation (ideal for `tokio::select!`). |
| `chan.stream_id()` | Returns the opaque stream identifier for the active invocation. |

`Channel<T>` is `Clone`, so it can be moved into spawned Tokio tasks or blocking worker threads.

---

## 2. Frontend JavaScript / TypeScript API (`window.forge.stream`)

```ts
const controller = new AbortController();

const handle = window.forge.stream(
  "ai.generate",
  { prompt: "Hello from FORGE streaming IPC" },
  (chunk) => {
    output.textContent += chunk.text;
  },
  { signal: controller.signal }
);

// Cancel either via AbortController or handle.cancel():
cancelButton.onclick = () => handle.cancel();

const summary = await handle.result;
console.log("Done:", summary);
```

When registered via `App::command_typed`, running `forge bindings` automatically populates `ForgeStreamTypes` in `forge-commands.d.ts` with the exact payload, chunk item, and final result types.

---

## 3. Live Sidecar Streaming (`shell.stream`)

`ShellPlugin` registers `shell.stream` alongside `shell.execute` and `shell.spawn`. It enforces the same `[shell.commands]` allow-list, `${arg}` placeholder arity, flag-injection blocking (`allow_flags = false`), and canonical sidecar confinement, while streaming `stdout`/`stderr` line-by-line and terminating the subprocess immediately if the caller cancels:

```ts
const handle = window.forge.stream(
  "shell.stream",
  { name: "ffmpeg-transcode", args: ["input.mp4"] },
  (ev) => {
    if (ev.stream === "stdout" || ev.stream === "stderr") {
      appendLog(ev.line ?? "");
    }
  }
);
const { code, cancelled } = await handle.result;
```

---

## 4. Headless Testing

Verify streaming commands, chunk ordering, and cancellation in milliseconds with `HeadlessApp`:

```rust
let (chunks, result) = app
    .invoke_stream::<_, TokenChunk, PromptSummary>("ai.generate", PromptReq { prompt: "a b".into() })
    .await;
```

For concurrent cancellation tests, use `app.invoke_stream_with_id(window, stream_id, cmd, payload)` paired with `app.cancel_stream(window, stream_id)`.

---

## 5. Security & Lifecycle Invariants

- **Single Permission Choke Point:** Streaming commands pass through the exact same `POST`, `Sec-Fetch-Site`, constant-time `X-Forge-Token`, and `PermissionPolicy::check` gate as `window.forge.invoke`.
- **Window-Scoped Cancellation:** `__forge_cancel_stream` verifies that the requesting window owns `stream_id`; one window cannot cancel another window's stream.
- **Automatic Cleanup:** Closing a window cancels all streams owned by that window, and graceful application shutdown cancels all remaining active streams.
