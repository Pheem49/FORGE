# Scoped Local File Streaming (`convertFileSrc`)

`window.forge.convertFileSrc(path)` (and `convertFileSrc` in `@forge-app/api`) converts a local filesystem path into a sandboxed `/__forge_asset/...` URL that streams media directly from disk with RFC 9110 HTTP `Range` (`206 Partial Content` / `416`) support — ideal for `<img>`, `<video>`, `<audio>`, and PDF viewers without base64-encoding megabytes over IPC.

---

## 1. Purpose & Behavior

- **Direct Disk Streaming:** Serves local images, videos, audio files, and documents directly through `ForgeKernel` with `Accept-Ranges: bytes` seeking in both `webview` and `cef` runtimes, and in both `forge dev` (Vite proxy) and production bundles.
- **Deny-by-Default Security:** Every `/__forge_asset/*` request returns `403 Forbidden` unless the file's canonical path is explicitly authorized via `[assets].scope` in `forge.toml` or granted dynamically at runtime through `AppHandle::allow_asset_file` / `AppHandle::allow_asset_dir`.

---

## 2. Public Interface

### `forge.toml` (`[assets]`)

```toml
[assets]
# Opt-in directories allowed for convertFileSrc() / /__forge_asset/*
# Supported tokens: $APP_DATA, $HOME, $PICTURES, $VIDEOS, $AUDIO, $DOCUMENTS, $DOWNLOADS, $TEMP
scope = ["$APP_DATA", "$PICTURES", "$VIDEOS"]
```

### Rust API (`AppHandle`)

- `app.allow_asset_file(path: impl AsRef<Path>) -> forge::Result<()>` — Grants read-only streaming access to a single existing file (e.g. immediately after a user picks a file with `DialogPlugin`).
- `app.allow_asset_dir(dir: impl AsRef<Path>) -> forge::Result<()>` — Grants read-only streaming access to all files under an existing directory.

### JavaScript / TypeScript API

- `window.forge.convertFileSrc(filePath: string): string`
- `import { convertFileSrc } from "@forge-app/api"`

---

## 3. Minimal Working Example

```rust
use forge::{App, AppHandle, ForgeError};

async fn pick_video(app: AppHandle, path: String) -> Result<String, ForgeError> {
    app.allow_asset_file(&path)
        .map_err(|e| ForgeError::bad_request("ASSET_DENIED", e.to_string()))?;
    Ok(path)
}

fn main() -> forge::Result<()> {
    App::new()
        .command("media.authorize", pick_video)
        .run()
}
```

```ts
import { invoke, convertFileSrc } from "@forge-app/api";

const path = await invoke<string>("media.authorize", "/home/user/Videos/demo.mp4");
const video = document.querySelector("video")!;
video.src = convertFileSrc(path);
```

---

## 4. Security Invariants

1. **Canonical Containment:** Every request is percent-decoded and canonicalized before checking `allowed_files` or `allowed_dirs`, blocking `..` path traversal and symlink escapes with `403 Forbidden`.
2. **No Script Execution in App Origin:** `/__forge_asset/*` responses **never** receive `<script src="/__forge/bootstrap.js">` injection and always include `Content-Security-Policy: default-src 'none'; sandbox` and `X-Content-Type-Options: nosniff`.
3. **Method Restriction:** Only `GET` and `HEAD` requests are accepted (`405 Method Not Allowed` for all other methods).
