# Typed TypeScript Bindings (`forge bindings` & `TsSchema`)

FORGE keeps its core runtime **zero-proc-macro by default** (fast builds using `forge::impl_forge_schema!`) and also provides an **optional `#[derive(TsSchema)]` macro** (`features = ["derive"]`, enabled in `forge new` templates) for zero-boilerplate, serde-aware TypeScript generation via `App::command_typed` and `forge bindings`.

---

## 1. Purpose & User-Facing Behavior

Running `forge bindings` executes your FORGE binary in `FORGE_EXPORT_COMMANDS` mode (zero window creation) and writes a `.d.ts` file containing:
- `ForgeCommandName` — Exact union type of every registered user, plugin, and built-in command (`"greet" | "vault.get" | "shell.execute" | "fs.read_text" | "window.close" | ...`).
- **Auto-generated `export interface` & `export type` blocks** — Emitted automatically for every built-in, plugin, and `App::command_typed` Rust command.
- `ForgeCommandTypes` & `ForgeStreamTypes` — Populated payload, stream item, and result maps (plus automatic `declare module "forge-app-api"` augmentation).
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

## 3. Option A: `#[derive(TsSchema)]` (Recommended for Large Apps)

Enable the optional `derive` feature on `forge-app` (already enabled by default in `forge new` templates):

```toml
[dependencies]
forge = { package = "forge-app", version = "1.2", features = ["derive", "plugins", "desktop-ui"] }
```

Annotate your `serde` types directly with `#[derive(TsSchema)]`—no duplicated field definitions required:

```rust
use forge::{App, ForgeError, TsSchema};
use serde::{Deserialize, Serialize};

#[derive(Deserialize, TsSchema)]
#[serde(rename_all = "camelCase")]
struct GreetReq {
    user_name: String,
    #[serde(default)]
    excited: bool,
}

#[derive(Serialize, TsSchema)]
#[serde(tag = "status", rename_all = "snake_case")]
enum GreetReply {
    Ok { message: String },
    Empty,
}

async fn greet(req: GreetReq) -> Result<GreetReply, ForgeError> {
    if req.user_name.trim().is_empty() {
        return Ok(GreetReply::Empty);
    }
    let bang = if req.excited { "!" } else { "." };
    Ok(GreetReply::Ok {
        message: format!("Hello, {}{bang}", req.user_name),
    })
}

fn main() -> forge::Result<()> {
    App::new().command_typed("greet", greet).run()
}
```

### Supported `#[serde(...)]` Attributes in `#[derive(TsSchema)]`
- **Container:** `rename`, `rename_all` (`camelCase`, `snake_case`, `PascalCase`, `SCREAMING_SNAKE_CASE`, `kebab-case`, `SCREAMING-KEBAB-CASE`, `lowercase`, `UPPERCASE`), `tag`, `content`, `untagged`, `transparent`
- **Field:** `rename`, `skip`, `skip_serializing`, `default` (emits optional `?`), `flatten` (emits TypeScript intersection `&`)
- **Variant:** `rename`, `rename_all`, `skip`, `skip_serializing`
- **Generics & Recursion:** Generic structs/enums (inline instantiated types) and self-referential recursive types are supported out of the box.

---

## 4. Option B: Zero-Proc-Macro `impl_forge_schema!`

If you prefer zero procedural macro dependencies in `forge-app` (`default-features = false` without `derive`), implement `TsSchema` with the declarative `forge::impl_forge_schema!` macro:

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

## 5. Coexistence with Untyped `App::command`

Because stable Rust forbids overlapping blanket trait implementations without nightly specialization, FORGE provides both:
- `App::command_typed(name, handler)` — Requires `TsSchema` on payload/result types (`()`, primitives, `String`, `Option<T>`, `Vec<T>`, `HashMap`, `RawBytes` → `Uint8Array`, `serde_json::Value` → `unknown`, `#[derive(TsSchema)]`, and `impl_forge_schema!` types) and exports full TypeScript types.
- `App::command(name, handler)` — Accepts any `Serialize` / `DeserializeOwned` type without requiring `TsSchema` (exported in `ForgeCommandName`, defaulting to `unknown` unless augmented in TypeScript).
