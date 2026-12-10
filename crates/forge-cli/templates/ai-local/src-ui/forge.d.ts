export interface ForgeCommandTypes {}

export interface ForgeError extends Error {
  readonly code: string;
  readonly details?: unknown;
}

export interface ForgeStreamOptions {
  signal?: AbortSignal;
}

export interface ForgeStreamHandle<Res = unknown> {
  readonly id: string;
  readonly result: Promise<Res>;
  cancel(): Promise<void>;
}

export interface ForgeWindowBridge {
  readonly label: string;
  close(): Promise<void>;
  minimize(minimized?: boolean): Promise<void>;
  maximize(maximized?: boolean): Promise<void>;
  setTitle(title: string): Promise<void>;
  list(): Promise<string[]>;
}

export interface ForgeBridge {
  readonly runtime: "webview" | "cef";
  readonly engine: "webview2" | "wkwebview" | "webkitgtk" | "cef";
  readonly isChromium: boolean;
  readonly window: ForgeWindowBridge;
  invoke<Res = unknown>(command: string, payload?: unknown, meta?: unknown): Promise<Res>;
  stream<Item = unknown, Res = unknown>(
    command: string,
    payload: unknown,
    onMessage: (item: Item) => void,
    options?: ForgeStreamOptions
  ): ForgeStreamHandle<Res>;
  listen<Payload = unknown>(event: string, handler: (payload: Payload) => void): () => void;
  once<Payload = unknown>(event: string, handler: (payload: Payload) => void): () => void;
  emit(event: string, payload?: unknown): Promise<void>;
}

declare global {
  interface Window {
    readonly forge: ForgeBridge;
  }
}
