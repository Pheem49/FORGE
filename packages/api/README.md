# `@forge-app/api`

Zero-dependency TypeScript/JavaScript SDK and testing utilities for **FORGE** desktop applications.

## Installation

```bash
npm install @forge-app/api
```

## Subpaths

- `@forge-app/api` — `invoke`, `invokeBytes`, `stream`, `listen`, `once`, `emit`, `emitTo`, `convertFileSrc`, `runtime`, `isForge`, `isForgeError`
- `@forge-app/api/window` — `getCurrentWindow`, `createWindow`, `listWindows`
- `@forge-app/api/screen` — `displays`, `primary`
- `@forge-app/api/plugins` — typed wrappers for all 14 native FORGE plugins (`dialog`, `clipboard`, `notification`, `fs`, `store`, `log`, `autostart`, `http`, `vault`, `shell`, `opener`, `shortcut`, `deepLink`, `updater`)
- `@forge-app/api/testing` — `mockForgeIPC`, `emitMockEvent`, `clearMockForgeIPC` for Vitest, Jest, and `node --test`

## Typed Rust Commands (`forge bindings`)

Run `forge bindings` in your FORGE project to generate `forge-commands.d.ts`, which automatically augments `ForgeCommandRegistry` and `ForgeStreamRegistry` in `@forge-app/api` for full end-to-end autocomplete.
