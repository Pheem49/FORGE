import { invoke, invokeBytes, stream, type ForgeStreamHandle, type ForgeStreamOptions } from "./index.js";

export const dialog = {
  openFile: (opts?: { title?: string; multiple?: boolean; directory?: boolean }) =>
    invoke<string[] | null>("dialog.open_file", opts ?? {}),
  saveFile: (opts?: { title?: string; default_name?: string }) =>
    invoke<string | null>("dialog.save_file", opts ?? {}),
  message: (opts: { title?: string; message: string; level?: "info" | "warning" | "error" }) =>
    invoke<void>("dialog.message", opts)
} as const;

export const clipboard = {
  readText: () => invoke<string>("clipboard.read_text"),
  writeText: (text: string) => invoke<void>("clipboard.write_text", { text })
} as const;

export const notification = {
  send: (opts: { title: string; body?: string }) => invoke<void>("notification.send", opts)
} as const;

export const fs = {
  readText: (path: string) => invoke<string>("fs.read_text", { path }),
  writeText: (path: string, contents: string) => invoke<void>("fs.write_text", { path, contents }),
  readBytes: (path: string) => invokeBytes("fs.read_bytes", undefined, { path }),
  writeBytes: (path: string, bytes: Uint8Array) => invokeBytes("fs.write_bytes", bytes, { path }),
  exists: (path: string) => invoke<boolean>("fs.exists", { path }),
  listDir: (path?: string) => invoke<string[]>("fs.list_dir", { path: path ?? "" }),
  remove: (path: string) => invoke<void>("fs.remove", { path })
} as const;

export const store = {
  get: <T = unknown>(key: string) => invoke<T | null>("store.get", { key }),
  set: (key: string, value: unknown) => invoke<void>("store.set", { key, value }),
  delete: (key: string) => invoke<boolean>("store.delete", { key }),
  keys: () => invoke<string[]>("store.keys"),
  clear: () => invoke<void>("store.clear")
} as const;

export const log = {
  write: (level: "trace" | "debug" | "info" | "warn" | "error", message: string, target?: string) =>
    invoke<void>("log.write", { level, message, target }),
  info: (message: string, target?: string) => log.write("info", message, target),
  warn: (message: string, target?: string) => log.write("warn", message, target),
  error: (message: string, target?: string) => log.write("error", message, target),
  debug: (message: string, target?: string) => log.write("debug", message, target)
} as const;

export const autostart = {
  isEnabled: () => invoke<boolean>("autostart.is_enabled"),
  enable: () => invoke<void>("autostart.enable"),
  disable: () => invoke<void>("autostart.disable")
} as const;

export interface HttpRequestOptions {
  url: string;
  method?: string;
  headers?: Record<string, string>;
  /**
   * Optional headers containing `${vault:<key>}` placeholders resolved strictly inside Rust
   * from `VaultPlugin` (governed by `[http.vault_key_origins]`). Secrets never touch JS.
   */
  vault_headers?: Record<string, string>;
  body?: string;
  timeout_ms?: number;
}

export interface HttpStreamRequestOptions extends HttpRequestOptions {
  /** When `true`, parses incoming `text/event-stream` frames into structured `sse` events. */
  sse?: boolean;
}

export interface HttpResponse {
  status: number;
  ok: boolean;
  headers: Record<string, string>;
  body: string;
}

export type HttpStreamEvent =
  | { kind: "chunk"; text: string }
  | { kind: "sse"; event?: string | null; data: string; id?: string | null };

export interface HttpStreamSummary {
  status: number;
  ok: boolean;
  headers: Record<string, string>;
  chunks: number;
  cancelled: boolean;
}

export const http = {
  request: (req: HttpRequestOptions) => invoke<HttpResponse>("http.request", req),
  /** Alias for `http.request` kept for ergonomic compatibility. */
  fetch: (req: HttpRequestOptions) => invoke<HttpResponse>("http.request", req),
  requestBytes: (req: HttpRequestOptions) =>
    invokeBytes("http.request_bytes", undefined, req),
  stream: (
    req: HttpStreamRequestOptions,
    onEvent: (event: HttpStreamEvent) => void,
    opts?: ForgeStreamOptions
  ): ForgeStreamHandle<HttpStreamSummary> =>
    stream<HttpStreamEvent, HttpStreamSummary>("http.stream", req, onEvent, opts)
} as const;

export type SqlParam = null | boolean | number | string | number[];

export interface SqlQueryResult {
  columns: string[];
  rows: unknown[][];
}

export interface SqlExecuteResult {
  rows_affected: number;
  last_insert_rowid: number;
}

export interface SqlStatement {
  sql: string;
  params?: SqlParam[];
}

export interface SqlTransactionResult {
  results: SqlExecuteResult[];
}

export interface VectorSearchOptions {
  table: string;
  id_column?: string;
  embedding_column?: string;
  content_column?: string;
  query_embedding?: number[];
  fts_table?: string;
  fts_id_column?: string;
  fts_query?: string;
  limit?: number;
  min_score?: number;
}

export interface VectorSearchHit {
  id: unknown;
  score: number;
  vector_score?: number | null;
  fts_rank?: number | null;
  content?: string | null;
}

export const sqlite = {
  query: (sql: string, params: SqlParam[] = []) =>
    invoke<SqlQueryResult>("sqlite.query", { sql, params }),
  execute: (sql: string, params: SqlParam[] = []) =>
    invoke<SqlExecuteResult>("sqlite.execute", { sql, params }),
  transaction: (statements: SqlStatement[]) =>
    invoke<SqlTransactionResult>("sqlite.transaction", { statements }),
  vectorSearch: (opts: VectorSearchOptions) =>
    invoke<VectorSearchHit[]>("sqlite.vector_search", opts)
} as const;

export interface SidecarStatus {
  name: string;
  running: boolean;
  port?: number | null;
  pid?: number | null;
  base_url?: string | null;
}

export const sidecar = {
  start: (name: string, vars?: Record<string, string>) =>
    invoke<SidecarStatus>("sidecar.start", { name, vars: vars ?? {} }),
  stop: (name: string) => invoke<SidecarStatus>("sidecar.stop", { name }),
  restart: (name: string, vars?: Record<string, string>) =>
    invoke<SidecarStatus>("sidecar.restart", { name, vars: vars ?? {} }),
  status: (name: string) => invoke<SidecarStatus>("sidecar.status", { name }),
  list: () => invoke<SidecarStatus[]>("sidecar.list")
} as const;

export const vault = {
  get: (key: string) => invoke<string | null>("vault.get", { key }),
  set: (key: string, value: string) => invoke<void>("vault.set", { key, value }),
  delete: (key: string) => invoke<boolean>("vault.delete", { key })
} as const;

export interface ShellExecuteOutput {
  code: number;
  stdout: string;
  stderr: string;
}

export interface ShellStreamChunk {
  stream: "stdout" | "stderr";
  line: string;
}

export const shell = {
  execute: (name: string, args?: string[]) =>
    invoke<ShellExecuteOutput>("shell.execute", { name, args: args ?? [] }),
  spawn: (name: string, args?: string[]) =>
    invoke<{ pid: number }>("shell.spawn", { name, args: args ?? [] }),
  stream: (
    name: string,
    args: string[],
    onChunk: (chunk: ShellStreamChunk) => void,
    opts?: ForgeStreamOptions
  ): ForgeStreamHandle<{ code: number }> =>
    stream<ShellStreamChunk, { code: number }>("shell.stream", { name, args }, onChunk, opts)
} as const;

export const opener = {
  openUrl: (url: string) => invoke<void>("opener.open_url", { url }),
  openPath: (path: string) => invoke<void>("opener.open_path", { path })
} as const;

export const shortcut = {
  register: (accelerator: string) => invoke<void>("shortcut.register", { accelerator }),
  unregister: (accelerator: string) => invoke<void>("shortcut.unregister", { accelerator }),
  list: () => invoke<string[]>("shortcut.list")
} as const;

export const deepLink = {
  getPending: () => invoke<string[]>("deep_link.get_pending")
} as const;

export const updater = {
  check: () => invoke<unknown>("updater.check"),
  downloadAndInstall: () => invoke<void>("updater.download_and_install")
} as const;
