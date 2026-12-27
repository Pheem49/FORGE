# FORGE Benchmarks & Runtime Comparison

FORGE has two benchmarks that measure different things:

- **Real window** (`examples/ipc-bench`): page JavaScript calls Rust and waits for the answer through a native WebView or CEF window. This is what an app's users get, and the only one to compare with other frameworks.
- **Kernel only** (`crates/forge/tests/v0_9_benchmarks.rs`): calls the Rust kernel directly in one process. It leaves out the browser engine, JavaScript, and the cross-process hop, so it only shows FORGE's own overhead.

---

## 1. IPC Through a Real Window

```bash
forge dev --release --no-watch --manifest-path examples/ipc-bench/forge.toml --runtime webview
forge dev --release --no-watch --manifest-path examples/ipc-bench/forge.toml --runtime cef
```

The window closes by itself and prints one `[IPC_BENCH]` JSON line.

| Workload | WebView (WebKitGTK 2.52) | CEF (Chromium 158) |
| :--- | :--- | :--- |
| Small JSON call, one at a time (p50) | **0.25 ms** (0.25–0.30) | **0.79 ms** (0.77–0.82) |
| Small JSON call, one at a time (p95) | 0.35 ms (0.30–0.45) | 0.91 ms (0.87–1.28) |
| Small JSON calls, 50 in flight | **11,494 calls/s** (10,363–11,834) | **1,641 calls/s** (1,577–1,779) |
| 1 MiB binary echo, round trip | 9.8 ms (8.4–10.9) | 8.7 ms (7.9–9.0) |
| `Channel<T>` stream, 10,000 chunks | 30,488 chunks/s (28,409–31,447) | 17,816 chunks/s (17,065–18,278) |

Each value is the median of 5 app launches, with the lowest and highest launch in brackets. Measured 2026-12-27 on a Ryzen 5 7530U laptop with 5.6 GB RAM, Linux x86_64, release build, in a headless Weston/XWayland display with other desktop apps open.

**Limits of these numbers:**
- WebKit rounds `performance.now()` to 1 ms, so latency is timed over batches of 20 calls. The p95 is the 95th percentile of batch averages, not of single calls, and hides individual slow calls.
- Only Linux has been measured. WebView2 and WKWebView may differ a lot.
- **Tauri and Electron have not been measured.** To compare, run the same `ui/bench.js` workload in each on the same machine; do not compare against figures published elsewhere.

---

## 2. Kernel Only (No Window)

```bash
cargo test --release -p forge-app --test v0_9_benchmarks -- --ignored --nocapture --test-threads=1
```

**These figures do not go through a WebView or CEF.** Real calls from a page are far slower; see section 1. The binary figure mostly reflects moving a buffer inside one process, not copying it to a browser.

Linux x86\_64, release build, recorded for an earlier release. Every IPC measurement below executes the **full production security gate** (`POST` check, `Sec-Fetch-Site` check, constant-time 256-bit `X-Forge-Token` verification, `PermissionPolicy::check`, `CatchUnwindFuture` panic containment, and request/response serialization):

| Benchmark | Workload | Measured Result |
| :--- | :--- | :--- |
| **Headless App Boot** (`App::headless()`) | 100 full kernel + permission + registry boots | **0.68 ms** avg (`677 µs / boot`) |
| **JSON IPC Round-Trip** (`invoke`) | 2,000 typed JSON calls | **187,479 ops/sec** · `p50 = 3.4 µs`, `p95 = 4.3 µs`, `p99 = 6.3 µs` |
| **Raw Binary IPC** (`RawBytes`) | 100 × 1 MiB bidirectional (`application/octet-stream`) | **61,034 MiB/s** (`3.28 ms` total, zero Base64/JSON overhead) |
| **Streaming IPC** (`Channel<T>`) | 1,000 ordered chunks + terminal frame | **469,547 chunks/sec** (`2.13 ms` total) |

---

## 3. Architectural Comparison: FORGE vs Tauri v2 vs Electron

| Dimension | FORGE (`--runtime webview`) | FORGE (`--runtime cef`) | Tauri v2 | Electron |
| :--- | :--- | :--- | :--- | :--- |
| **Rendering Engine** | OS WebView (WebKitGTK / WebView2 / WKWebView) | Embedded Chromium 158 (CEF Views) | OS WebView | Embedded Chromium |
| **Switch Runtime Without Code Changes** | **Yes** (`--runtime cef`) | **Yes** (`--runtime webview`) | No | No |
| **Backend Language** | Rust (zero proc-macros) | Rust (zero proc-macros) | Rust (proc-macros) | Node.js / JS |
| **Typical Bundle Size** | ~2–6 MB | Self-contained Chromium bundle | ~2–6 MB | ~80–150 MB+ |
| **Sub-ms Headless E2E Testing** | **Built-in (`0.68 ms/boot`)** | **Built-in (`0.68 ms/boot`)** | Partial / WebDriver | External (Playwright) |
| **Default Security Posture** | Deny-by-default `[permissions]` + `X-Forge-Token` | Deny-by-default `[permissions]` + `X-Forge-Token` | Capabilities | Opt-in (`contextIsolation`) |
