# TypeScript / JavaScript SDK (`forge-app-api`)

`forge-app-api` is FORGE's zero-runtime-dependency TypeScript/JavaScript SDK package (`packages/api/`). It wraps the injected `window.forge` bridge with tree-shakeable ESM/CJS exports, typed wrappers for all 14 native plugins, `forge bindings` module augmentation, and built-in mocking helpers for Vitest, Jest, and `node --test`.

---

## 1. Installation

```bash
npm install forge-app-api
```

*(Note: `window.forge` remains available globally with zero npm dependencies for vanilla HTML/JS projects.)*

---

## 2. Subpath Exports

| Import Path | Exports |
| :--- | :--- |
| `forge-app-api` | `invoke`, `invokeBytes`, `stream`, `listen`, `once`, `emit`, `emitTo`, `convertFileSrc`, `runtime`, `engine`, `isChromium`, `isForge`, `isForgeError`, `ForgeCommandRegistry`, `ForgeStreamRegistry` |
| `forge-app-api/window` | `getCurrentWindow`, `createWindow`, `listWindows` |
| `forge-app-api/screen` | `displays`, `primary` |
| `forge-app-api/plugins` | `dialog`, `clipboard`, `notification`, `fs`, `store`, `log`, `autostart`, `http`, `vault`, `shell`, `opener`, `shortcut`, `deepLink`, `updater` |
| `forge-app-api/testing` | `mockForgeIPC`, `emitMockEvent`, `clearMockForgeIPC` |

---

## 3. Minimal Working Example

### Application Code

```ts
import { invoke, stream, listen, convertFileSrc } from "forge-app-api";
import { getCurrentWindow } from "forge-app-api/window";
import { dialog, store } from "forge-app-api/plugins";

// Typed custom Rust commands (auto-augmented by `forge bindings`)
const greeting = await invoke("greet", { name: "FORGE" });

// Built-in window & plugin wrappers
const win = getCurrentWindow();
await win.setTitle("My App");
const files = await dialog.openFile({ title: "Select Media" });
if (files?.[0]) {
  const url = convertFileSrc(files[0]);
  await store.set("last_media", url);
}
```

### Plugin Wrappers (`forge-app-api/plugins`)
Includes typed wrappers for `dialog`, `clipboard`, `notification`, `fs`, `store`, `log`, `autostart`, `http` (`request`, `requestBytes`, `stream` with `vault_headers` & `sse`), `sqlite` (`query`, `execute`, `transaction`, `vectorSearch`), `sidecar` (`start`, `stop`, `restart`, `status`, `list`), `vault`, `shell`, `opener`, `shortcut`, `deepLink`, and `updater`.

### Unit Testing (Vitest / Jest / `node --test`)
Use `mockForgeIPC(...)` for ad-hoc mocks or `mockTypedForgeIPC({ ... })` for schema-checked handler maps that fail fast with `FORGE_MOCK_UNHANDLED` on unexpected commands.

```ts
import { afterEach, expect, test } from "vitest";
import { invoke, listen } from "forge-app-api";
import { mockForgeIPC, emitMockEvent, clearMockForgeIPC } from "forge-app-api/testing";

afterEach(() => clearMockForgeIPC());

test("calls greet command and handles push events", async () => {
  mockForgeIPC((cmd, payload: any) => {
    if (cmd === "greet") return `Hello, ${payload.name}!`;
  });

  expect(await invoke("greet", { name: "World" })).toBe("Hello, World!");

  let seen = "";
  listen<string>("status", (msg) => { seen = msg; });
  emitMockEvent("status", "ready");
  expect(seen).toBe("ready");
});
```

---

## 4. `forge bindings` Integration

Running `forge bindings` generates `forge-commands.d.ts` with a `declare module "forge-app-api"` augmentation block that merges your Rust `command_typed` schemas into `ForgeCommandRegistry` and `ForgeStreamRegistry` automatically.
