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
allow_http = false          # set true only if external plain HTTP is needed
allow_localhost = true      # opt-in loopback HTTP (127.0.0.1 / localhost / [::1]) for local AI servers
timeout_ms = 30000          # total limit for http.request; for http.stream, the longest gap without data
max_response_bytes = 10485760
max_redirects = 5

# ${vault:<key>} header injection: each key may only be sent to the origins bound here
[http.vault_key_origins]
openai_api_key = ["https://api.openai.com"]

[permissions]
mode = "enforce"
allow = ["http.*"]
```

### Frontend Usage

```ts
const res = await window.forge.invoke("http.request", {
  url: "https://api.github.com/repos/Entropy-Worlds/FORGE",
  method: "GET",
  headers: { Accept: "application/vnd.github+json" },
});
console.log(res.status, res.ok, JSON.parse(res.body));

// Raw binary download (returns Uint8Array with zero Base64 overhead)
const bytes = await window.forge.invoke("http.request_bytes", {
  url: "https://api.github.com/repos/Entropy-Worlds/FORGE/tarball",
});

// SSE streaming with Rust-side key injection and cooperative cancellation (see docs/local-ai-apps.md)
const handle = window.forge.stream(
  "http.stream",
  {
    url: "https://api.openai.com/v1/chat/completions",
    method: "POST",
    vault_headers: { Authorization: "Bearer ${vault:openai_api_key}" },
    sse: true,
    body: JSON.stringify({ model: "gpt-4o-mini", stream: true, messages: [] }),
  },
  (event) => console.log(event)
);
```

### Security Invariants
- Empty `[http].allow_origins` denies all external outbound requests by default (`allow_localhost = true` permits loopback `127.0.0.1` / `localhost` / `[::1]` only).
- Non-HTTP(S) schemes (`file:`, `data:`, `ftp:`) and URL userinfo (`user@host`) are always rejected.
- Every `3xx` redirect target is re-validated against `[http].allow_origins`, and sensitive headers (`Authorization`, `Cookie`, `X-Api-Key`, and all `vault_headers`) are stripped automatically across origin changes.
- `${vault:<key>}` templates in `vault_headers` are resolved strictly inside Rust, and each key is only sent to its `[http.vault_key_origins]` entries.
- The older `[http].allow_vault_keys` list still works, but an unbound key may be sent to **every** `allow_origins` entry (a startup warning is printed when there are several). Unbound keys are never sent to loopback through `allow_localhost`; bind the key to e.g. `http://127.0.0.1:11434` if a local server needs it.
- Injection keeps the secret out of the request code, not out of responses: do not bind a key to an origin that echoes request headers back.
