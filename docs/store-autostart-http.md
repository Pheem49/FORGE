# Standard Utility Plugins: KV Store, Autostart & HTTP Client

FORGE `v0.7` introduces three zero-extra-dependency plugins (all included in `plugins` and `StandardPlugins`):

---

## 1. KV Store (`StorePlugin` — `plugin-store`)

Atomic, symlink-safe JSON key-value persistence for user preferences (`<os_data_local_dir>/<identifier>/store/store.json`), written via temp-file + atomic `rename` and flushed automatically on `on_exit`:

```ts
await window.forge.invoke("store.set", { key: "editor.fontSize", value: 15 });
const size = await window.forge.invoke("store.get", { key: "editor.fontSize" });
const exists = await window.forge.invoke("store.has", { key: "editor.fontSize" });
const keys = await window.forge.invoke("store.keys");
await window.forge.invoke("store.delete", { key: "editor.fontSize" });
await window.forge.invoke("store.clear");
```

In Rust handlers, extract `State<AppStore>`. In tests, inject `StorePlugin::with_dir(temp_dir)` or `StorePlugin::with_backend(Arc::new(MemoryStoreBackend::new()))`.

---

## 2. Autostart (`AutostartPlugin` — `plugin-autostart`)

Cross-OS Launch-at-Login registration:
- **Linux:** `~/.config/autostart/<identifier>.desktop` (XDG Autostart)
- **macOS:** `~/Library/LaunchAgents/<identifier>.plist`
- **Windows:** `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`

```ts
const enabled = await window.forge.invoke("autostart.is_enabled");
await window.forge.invoke("autostart.enable");
await window.forge.invoke("autostart.disable");
```

In tests, inject `AutostartPlugin::with_backend(Arc::new(MemoryAutostartBackend::new(false)))` or `OsAutostartBackend::with_dir(temp_dir)`.

---

## 3. Allow-Listed HTTP Client (`HttpPlugin` — `plugin-http`)

Perform Rust-side HTTP requests bypassing WebView CORS while enforcing strict origin allow-lists, HTTPS-by-default, redirect SSRF protection, timeouts, and response size caps:

### `forge.toml`

```toml
[http]
allow_origins = ["https://api.github.com", "https://*.openai.com"]
allow_http = false          # set true only if plain HTTP (e.g. http://localhost:*) is needed
timeout_ms = 30000
max_response_bytes = 10485760
max_redirects = 5

[permissions]
mode = "enforce"
allow = ["http.*"]
```

### Frontend Usage

```ts
const res = await window.forge.invoke("http.request", {
  url: "https://api.github.com/repos/Pheem49/FORGE",
  method: "GET",
  headers: { Accept: "application/vnd.github+json" },
});
console.log(res.status, res.ok, JSON.parse(res.body));

// Raw binary download (returns Uint8Array with zero Base64 overhead)
const bytes = await window.forge.invoke("http.request_bytes", {
  url: "https://api.github.com/repos/Pheem49/FORGE/tarball",
});
```

### Security Invariants
- Empty `[http].allow_origins` denies all outbound requests by default.
- Non-HTTP(S) schemes (`file:`, `data:`, `ftp:`) and URL userinfo (`user@host`) are always rejected.
- Every `3xx` redirect target is re-validated against `[http].allow_origins`, preventing SSRF redirects to internal hosts or metadata endpoints.
