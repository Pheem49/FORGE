# Typed TypeScript Bindings (`forge bindings` & `TsSchema`)

FORGE preserves a zero-proc-macro Rust interface (`async fn` handlers without heavy procedural macro build dependencies), while providing end-to-end Rust → TypeScript schema generation via `forge::TsSchema`, `forge::impl_forge_schema!`, and `App::command_typed`.

---

## 1. Purpose & User-Facing Behavior

Running `forge bindings` executes your FORGE binary in `FORGE_EXPORT_COMMANDS` mode (zero window creation) and writes a `.d.ts` file containing:
- `ForgeCommandName` — Exact union type of every registered user, plugin, and built-in command (`"greet" | "vault.get" | "shell.execute" | "fs.read_text" | "window.close" | ...`).
- **Auto-generated `export interface` & `export type` blocks** — Emitted automatically for every built-in, plugin, and `App::command_typed` Rust command.
- `ForgeCommandTypes` — Populated payload & result map for all typed commands (and still open for TypeScript declaration merging on untyped `App::command` handlers).
- `ForgeEventTypes` — Typed built-in desktop push events (`window:file-hover`, `window:file-drop`, `window:file-hover-cancelled`, `window:close-requested`, `menu:click`, `tray:click`, `shortcut:triggered`, `deep-link:open`, `app:second-instance`, `updater:progress`).
- `ForgeBridge` & `ForgeWindowBridge` — Complete typings for `window.forge.*`.

---

## 2. CLI Interface

```bash
# Writes `src-ui/forge-commands.d.ts` (or `ui/forge-commands.d.ts`)
forge bindings

# Custom output path
forge bindings --out src-ui/types/forge-commands.d.ts
```

---

## 3. Automatic Zero-Macro Rust → TS Typegen (`App::command_typed`)

Implement `TsSchema` on your request/response structs and string-union enums with `forge::impl_forge_schema!`, then register your handler with `App::command_typed`:

```rust
use forge::{App, ForgeError, impl_forge_schema};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
struct GreetReq {
    name: String,
    excited: Option<bool>,
}

impl_forge_schema!(struct GreetReq {
    name: String,
    excited?: bool,
});

#[derive(Serialize)]
struct GreetReply {
    message: String,
}

impl_forge_schema!(struct GreetReply {
    message: String,
});

async fn greet(req: GreetReq) -> Result<GreetReply, ForgeError> {
    let bang = if req.excited.unwrap_or(false) { "!" } else { "." };
    Ok(GreetReply {
        message: format!("Hello, {}{bang}", req.name),
    })
}

fn main() -> forge::Result<()> {
    App::new().command_typed("greet", greet).run()
}
```

Running `forge bindings` automatically generates:

```ts
export interface GreetReq {
  name: string;
  excited?: boolean;
}

export interface GreetReply {
  message: string;
}

export interface ForgeCommandTypes {
  "greet": { payload: GreetReq; result: GreetReply };
  // ...plus all registered plugins & built-in window.*/event.* commands
}
```

In TypeScript, `const res = await window.forge.invoke("greet", { name: "Ada" })` infers `res` as `GreetReply` automatically—any typo in `"greet"`, missing required field, or wrong property type fails `tsc --noEmit` at compile time.

---

## 4. Coexistence with Untyped `App::command`

Because stable Rust forbids overlapping blanket trait implementations without nightly specialization, FORGE provides both:
- `App::command_typed(name, handler)` — Requires `TsSchema` on payload/result types (`()`, primitives, `String`, `Option<T>`, `Vec<T>`, `HashMap`, `RawBytes` → `Uint8Array`, `serde_json::Value` → `unknown`, and `impl_forge_schema!` types) and exports full TypeScript types.
- `App::command(name, handler)` — Accepts any `Serialize` / `DeserializeOwned` type without requiring `TsSchema` (exported in `ForgeCommandName`, defaulting to `unknown` unless augmented in TypeScript).
