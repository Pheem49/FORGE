import type {
  ForgeCommandRegistry,
  ForgeEngine,
  ForgeError,
  ForgeGlobalBridge,
  ForgeRuntime,
  ForgeStreamHandle,
  ForgeStreamOptions,
  UnlistenFn
} from "./index.js";

export type MockIpcHandler = (
  command: string,
  payload: unknown,
  meta?: unknown
) => unknown | Promise<unknown>;

export interface MockForgeOptions {
  runtime?: ForgeRuntime;
  engine?: ForgeEngine;
  windowLabel?: string;
}

const mockListeners = new Map<string, Set<(payload: unknown) => void>>();
let previousGlobalForge: ForgeGlobalBridge | undefined;
let previousWindowForge: ForgeGlobalBridge | undefined;
let installed = false;

/**
 * Installs a mock `window.forge` / `globalThis.forge` bridge for Vitest, Jest, or `node --test`.
 * Call {@link clearMockForgeIPC} in `afterEach` to restore the original global state.
 */
export function mockForgeIPC(handler: MockIpcHandler, opts: MockForgeOptions = {}): void {
  const g = globalThis as { forge?: ForgeGlobalBridge; window?: { forge?: ForgeGlobalBridge } };
  if (!installed) {
    previousGlobalForge = g.forge;
    previousWindowForge = g.window?.forge;
    installed = true;
  }
  mockListeners.clear();

  const runtimeName = opts.runtime ?? "webview";
  const engineName: ForgeEngine =
    opts.engine ?? (runtimeName === "cef" ? "cef" : "webkitgtk");
  const isChromiumEngine = engineName === "cef" || engineName === "webview2";
  const windowLabel = opts.windowLabel ?? "main";

  const invoke = async <R = unknown>(
    command: string,
    payload?: unknown,
    meta?: unknown
  ): Promise<R> => {
    return (await handler(command, payload, meta)) as R;
  };

  const listen = <T = unknown>(event: string, fn: (payload: T) => void): UnlistenFn => {
    let set = mockListeners.get(event);
    if (!set) {
      set = new Set();
      mockListeners.set(event, set);
    }
    const wrapped = fn as (payload: unknown) => void;
    set.add(wrapped);
    return () => {
      set?.delete(wrapped);
      if (set && set.size === 0) mockListeners.delete(event);
    };
  };

  const once = <T = unknown>(event: string, fn: (payload: T) => void): UnlistenFn => {
    const unlisten = listen<T>(event, (payload) => {
      unlisten();
      fn(payload);
    });
    return unlisten;
  };

  const bridge: ForgeGlobalBridge = {
    runtime: runtimeName,
    engine: engineName,
    isChromium: isChromiumEngine,
    invoke,
    invokeBytes: async (command, payload, meta) => {
      const res = await handler(command, payload, meta);
      if (res instanceof Uint8Array) return res;
      if (res instanceof ArrayBuffer) return new Uint8Array(res);
      return new Uint8Array();
    },
    stream: <Item = unknown, R = unknown>(
      command: string,
      payload: unknown,
      onMessage: (item: Item) => void,
      streamOpts?: ForgeStreamOptions
    ): ForgeStreamHandle<R> => {
      let cancelled = false;
      const result = Promise.resolve()
        .then(() => handler(command, payload, { meta: streamOpts?.meta, onMessage }))
        .then((res) => res as R);
      return {
        result,
        cancel: async () => {
          if (cancelled) return false;
          cancelled = true;
          return true;
        }
      };
    },
    listen,
    once,
    emit: (event, payload) => invoke<void>("event.emit_all", { event, payload: payload ?? null }),
    emitTo: (target, event, payload) =>
      invoke<void>("event.emit_to", { target, event, payload: payload ?? null }),
    convertFileSrc: (filePath: string) =>
      "/__forge_asset/" + encodeURIComponent(filePath.replace(/\\/g, "/")),
    window: {
      label: windowLabel,
      close: () => invoke<void>("window.close"),
      destroy: () => invoke<void>("window.destroy"),
      minimize: (minimized = true) => invoke<void>("window.minimize", { minimized }),
      maximize: (maximized) =>
        invoke<void>("window.maximize", maximized === undefined ? null : { maximized }),
      toggleFullscreen: (fullscreen) =>
        invoke<void>("window.toggle_fullscreen", fullscreen === undefined ? null : { fullscreen }),
      setAlwaysOnTop: (always_on_top = true) =>
        invoke<void>("window.set_always_on_top", { always_on_top }),
      setOnClose: (on_close) => invoke<void>("window.set_on_close", { on_close }),
      setTitle: (title) => invoke<void>("window.set_title", { title }),
      theme: () => invoke<"light" | "dark">("window.theme"),
      setTheme: (theme) => invoke<void>("window.set_theme", { theme: theme ?? null }),
      showContextMenu: (items, pos) =>
        invoke<void>("window.show_context_menu", { items, x: pos?.x, y: pos?.y }),
      show: () => invoke<void>("window.show"),
      hide: () => invoke<void>("window.hide"),
      focus: () => invoke<void>("window.focus"),
      startDragging: () => invoke<void>("window.start_dragging"),
      create: (createOpts) => invoke<{ label: string }>("window.create", createOpts),
      list: () => invoke<string[]>("window.list")
    },
    screen: {
      displays: () => invoke<unknown[]>("screen.displays"),
      primary: () => invoke<unknown | null>("screen.primary")
    }
  };

  g.forge = bridge;
  if (g.window) {
    g.window.forge = bridge;
  }
}

/**
 * Map of typed IPC mock handlers keyed directly by command names in `ForgeCommandRegistry`
 * (or a custom registry type). Keeps frontend Vitest/Jest mocks compile-time synchronized with
 * Rust `App::command_typed` schemas generated by `forge bindings`.
 */
export type TypedMockHandlerMap<Registry = ForgeCommandRegistry> = Partial<{
  [K in keyof Registry & string]: (
    payload: Registry[K] extends { payload: infer P } ? P : unknown,
    meta?: unknown
  ) =>
    | (Registry[K] extends { result: infer R } ? R : unknown)
    | Promise<Registry[K] extends { result: infer R } ? R : unknown>;
}>;

/**
 * Installs a schema-checked mock `window.forge` bridge backed by a handler map keyed by
 * `ForgeCommandRegistry`. Throws a structured `FORGE_MOCK_UNHANDLED` error when an unmocked
 * command is invoked.
 */
export function mockTypedForgeIPC<Registry = ForgeCommandRegistry>(
  handlers: TypedMockHandlerMap<Registry>,
  opts: MockForgeOptions = {}
): void {
  const table = handlers as Record<
    string,
    ((payload: unknown, meta?: unknown) => unknown | Promise<unknown>) | undefined
  >;
  mockForgeIPC((command, payload, meta) => {
    const fn = table[command];
    if (typeof fn !== "function") {
      const err = new Error(
        `No mock handler registered for FORGE command "${command}" in mockTypedForgeIPC()`
      ) as ForgeError;
      err.code = "FORGE_MOCK_UNHANDLED";
      throw err;
    }
    return fn(payload, meta);
  }, opts);
}

/** Triggers all listeners registered via `listen()` / `once()` for `event`. */
export function emitMockEvent<T = unknown>(event: string, payload: T): void {
  const set = mockListeners.get(event);
  if (!set) return;
  for (const fn of Array.from(set)) {
    fn(payload);
  }
}

/** Restores the previous `window.forge` / `globalThis.forge` state and clears listeners. */
export function clearMockForgeIPC(): void {
  mockListeners.clear();
  if (!installed) return;
  const g = globalThis as { forge?: ForgeGlobalBridge; window?: { forge?: ForgeGlobalBridge } };
  if (previousGlobalForge === undefined) {
    delete g.forge;
  } else {
    g.forge = previousGlobalForge;
  }
  if (g.window) {
    if (previousWindowForge === undefined) {
      delete g.window.forge;
    } else {
      g.window.forge = previousWindowForge;
    }
  }
  previousGlobalForge = undefined;
  previousWindowForge = undefined;
  installed = false;
}
