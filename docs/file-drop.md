# Native OS File Drag & Drop (`window:file-drop`)

FORGE v0.5 provides unified native OS file hover and drop events with **full filesystem paths** across `webview`, `cef`, and `App::headless()`, without allowing dropped files to accidentally navigate the window away from `forge://localhost`.

---

## 1. Purpose & User-Facing Behavior

Standard HTML5 browser `DataTransfer.files` hides full OS filesystem paths behind sandboxed `File` blobs. Desktop applications (editors, media tools, archive managers, CAD viewers) often need the real `PathBuf` of files dragged from Finder, Explorer, or Nautilus onto an application window.

FORGE intercepts OS drag-and-drop gestures at the host layer and delivers three per-window push events:
- `window:file-hover` (`{ paths: string[] }`) — Fired when OS files enter the window.
- `window:file-drop` (`{ paths: string[] }`) — Fired when OS files are released onto the window.
- `window:file-hover-cancelled` (`null`) — Fired when an active file drag leaves the window without dropping.

---

## 2. Public Interface

### JavaScript Bridge (`window.forge.listen`)

When using `forge bindings`, all three events are automatically typed in `ForgeEventTypes`:

```ts
window.forge.listen("window:file-hover", ({ paths }) => {
  dropZone.classList.add("is-dragging");
  console.log("Hovering OS files:", paths);
});

window.forge.listen("window:file-hover-cancelled", () => {
  dropZone.classList.remove("is-dragging");
});

window.forge.listen("window:file-drop", ({ paths }) => {
  dropZone.classList.remove("is-dragging");
  console.log("Dropped OS paths:", paths);
});
```

### Headless Test Simulation (`HeadlessApp`)

- `HeadlessApp::simulate_file_hover(paths: Vec<PathBuf>)` / `simulate_file_hover_for(label, paths)`
- `HeadlessApp::simulate_file_drop(paths: Vec<PathBuf>)` / `simulate_file_drop_for(label, paths)`
- `HeadlessApp::simulate_file_hover_cancelled()` / `simulate_file_hover_cancelled_for(label)`

---

## 3. Minimal Headless Test Example

```rust
use std::path::PathBuf;
use forge::App;

#[tokio::test]
async fn handles_dropped_files() {
    let app = App::new()
        .configure(|cfg| {
            cfg.with_memory_asset("/index.html", b"<h1>Drop</h1>".to_vec());
        })
        .headless()
        .unwrap();

    app.simulate_file_drop(vec![PathBuf::from("/tmp/scene.blend")]);
    let events = app.take_emitted_events();
    assert_eq!(events[0].0, "window:file-drop");
    assert_eq!(events[0].1["paths"][0], "/tmp/scene.blend");
}
```

---

## 4. Dual-Engine Architecture & Security Invariants

1. **`WebViewHost` (`wry::WebViewBuilder::with_drag_drop_handler`):** Maps `wry::DragDropEvent::{Enter, Drop, Leave}` directly to `HostEvent::{FileHovered, FilesDropped, FileHoverCancelled}` and returns `true` so dropping a `.png` or `.html` file never navigates the WebView away from your app.
2. **`CefHost` Two-Phase OS Path Cache (Anti-Spoofing):**
   - Chromium's `CefDragHandler::on_drag_enter` receives real OS paths (`DragData::file_paths`) when a drag enters the window, but CEF has no C++ `on_drop` callback.
   - `CefHost` caches those OS-verified `PathBuf`s in `WindowRegistry` (`pending_drag_paths`) on `on_drag_enter` and emits `window:file-hover`.
   - When the user releases the mouse (`drop`) or leaves the viewport (`dragleave`), `bootstrap.js` prevents default navigation and signals internal endpoints `__forge_complete_file_drop` / `__forge_cancel_file_drag`.
   - **Security Invariant:** `__forge_complete_file_drop` ignores the request body completely and pops only the Rust-cached `pending_drag_paths` from `on_drag_enter`—untrusted JavaScript can never fabricate or spoof OS paths.
