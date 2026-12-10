# Zero-Config-Hell Security & All-in-One Batteries

FORGE eliminates the multi-file capability sprawl and plugin version-mismatch pain common in desktop frameworks by unifying **all 16 built-in plugins**, **strict default-deny permissions**, **IDE-validated `forge.toml` schema**, and **automated CLI ↔ Cargo ↔ npm version alignment** into one cohesive release version.

---

## 1. Audited Least-Privilege Security Presets (`[permissions].presets`)

Instead of maintaining 15–25 boilerplate glob entries or multiple capability JSON files, compose audited presets directly inside `forge.toml`:

```toml
[permissions]
mode = "enforce"
presets = ["desktop-core", "local-ai"]
allow = ["kb.*", "chat.*"]
```

### Built-In Presets (`PermissionPreset`)

| Preset | Expanded `allow` Rules | Automatic `deny` Rules | Intended Use |
| :--- | :--- | :--- | :--- |
| `desktop-core` | `window.*`, `event.*`, `screen.*` | *(none)* | Multi-window controls, push events, display info. |
| `standard-ui` | `desktop-core` + `dialog.*`, `clipboard.*`, `notification.*`, `opener.open_url` | *(none)* | Typical desktop productivity apps. |
| `local-storage` | `fs.*`, `store.*`, `sqlite.query`, `sqlite.execute`, `sqlite.transaction`, `sqlite.vector_search` | *(none)* | Offline-first & local-data apps. |
| `local-ai` | `sqlite.query`, `sqlite.execute`, `sqlite.vector_search`, `http.stream`, `vault.set`, `vault.delete`, `sidecar.*` | **`vault.get`** | Local-First AI & RAG apps — enforces zero-key-leak OS Keychain isolation automatically! |

Per-window presets are also supported under `[permissions.windows.<label>].presets`.

### Security Invariants
- **Deny Always Wins:** A preset's `deny` rule (such as `local-ai`'s `vault.get`) or an explicit `[permissions].deny` entry overrides any `allow` rule—even if a developer accidentally writes `allow = ["vault.*"]`.
- **Fail-Fast Unknown Presets:** Misspelled preset names fail immediately during `forge.toml` deserialization.
- **Zero Hidden Magic:** Run `forge permissions explain` (or `forge inspect --json`) at any time to see the exact expanded verdict and rule provenance for every command.

---

## 2. Safer `forge permissions` CLI (`init` & `explain`)

### Least-Privilege Scaffolding (`forge permissions init`)

```bash
# Generate minimal [permissions] using presets while keeping `vault.get` denied by default:
forge permissions init --preset desktop-core --preset local-ai

# Only expose `vault.get` to JS if explicitly requested:
forge permissions init --include-secrets
```

- Preserves existing `[permissions.windows.<label>]` sections and existing `deny` entries.
- Omits commands already covered by your selected `--preset` flags so `forge.toml` stays compact.

### Rule Provenance Audit (`forge permissions explain`)

```bash
forge permissions explain
forge permissions explain --window settings --json
```

Outputs a clear verdict (`ALLOW` / `DENY`) and exact provenance (`preset:local-ai allow (http.stream)`, `preset:local-ai deny (vault.get)`, `explicit allow (kb.*)`, or `default deny (enforce mode)`) for every registered command.

---

## 3. Zero Version-Mismatch Guard (`forge doctor` & `forge inspect`)

FORGE ships all 16 native plugins, the CLI, the bundler, the signer, and the TypeScript SDK on one lockstep version (`1.2.x`). To prevent subtle upgrade drift across your machine and repository:

- **`forge doctor`** and **`forge inspect --check`** / **`forge verify`** automatically compare `MAJOR.MINOR` across:
  1. `forge-app-cli` (`forge` binary)
  2. `forge-app` (`Cargo.lock` or `Cargo.toml`)
  3. `forge-app-api` (`package.json`, when present)
- Patch releases (`1.2.0` vs `1.2.4`) pass cleanly; `MAJOR.MINOR` mismatches fail with an actionable upgrade/alignment hint.

---

## 4. `forge.toml` IDE Autocomplete (`forge schema`)

Generate the authoritative Draft-07 JSON Schema for `forge.toml`:

```bash
# Write schema locally for VS Code (Even Better TOML), Cursor, Zed, or Taplo:
forge schema --out forge.schema.json
```

Then add a single comment at line 1 of `forge.toml`:

```toml
#:schema ./forge.schema.json
```

Every section (`[app]`, `[window]`, `[runtime]`, `[permissions].presets`, `[http]`, `[bundle]`, `[shell]`, `[updater]`) gets instant autocomplete, hover documentation, and inline typo validation (`additionalProperties: false`).

---

## 5. Comparison: FORGE vs Tauri v2 Configuration Surface

| Dimension | Tauri v2 | FORGE v1.2 |
| :--- | :--- | :--- |
| Config files | `tauri.conf.json` + `capabilities/*.json` + per-OS JSON overrides | **1 file: `forge.toml`** (`forge schema` IDE autocomplete) |
| Built-in plugins | 8–12 separate `tauri-plugin-*` crates + `@tauri-apps/plugin-*` npm packages | **16 synchronized plugins in 1 `forge-app` crate** |
| Version drift detection | Manual Cargo/npm coordination | **Automated in `forge doctor`, `forge inspect`, and `forge verify`** |
| Capability authoring | Verbose per-plugin identifier strings (`fs:allow-read-text-file`) | **`presets = ["desktop-core", "local-ai"]`** + `forge permissions explain` |
