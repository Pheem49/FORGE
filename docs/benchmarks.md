# FORGE Benchmarks & Runtime Comparison

FORGE ships a zero-dependency, reproducible release-mode micro-benchmark suite in [`crates/forge/tests/v0_9_benchmarks.rs`](file:///home/pheem49/vscode/Project/FORGE/crates/forge/tests/v0_9_benchmarks.rs).

---

## 1. Reproducing the Benchmarks

```bash
cargo test --release -p forge-app --test v0_9_benchmarks -- --ignored --nocapture --test-threads=1
```

---

## 2. Measured Core Kernel Performance (Linux x86\_64, Release Build)

Every IPC measurement below executes the **full production security gate** (`POST` check, `Sec-Fetch-Site` check, constant-time 256-bit `X-Forge-Token` verification, `PermissionPolicy::check`, `CatchUnwindFuture` panic containment, and request/response serialization):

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
| **Rendering Engine** | OS WebView (WebKitGTK / WebView2 / WKWebView) | Embedded Chromium 156 (CEF Views) | OS WebView | Embedded Chromium |
| **Switch Runtime Without Code Changes** | **Yes** (`--runtime cef`) | **Yes** (`--runtime webview`) | No | No |
| **Backend Language** | Rust (zero proc-macros) | Rust (zero proc-macros) | Rust (proc-macros) | Node.js / JS |
| **Typical Bundle Size** | ~2–6 MB | Self-contained Chromium bundle | ~2–6 MB | ~80–150 MB+ |
| **Sub-ms Headless E2E Testing** | **Built-in (`0.68 ms/boot`)** | **Built-in (`0.68 ms/boot`)** | Partial / WebDriver | External (Playwright) |
| **Default Security Posture** | Deny-by-default `[permissions]` + `X-Forge-Token` | Deny-by-default `[permissions]` + `X-Forge-Token` | Capabilities | Opt-in (`contextIsolation`) |
