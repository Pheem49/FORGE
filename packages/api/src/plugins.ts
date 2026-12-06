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
  body?: string;
}

export interface HttpResponse {
  status: number;
  headers: Record<string, string>;
  body: string;
}

export const http = {
  fetch: (req: HttpRequestOptions) => invoke<HttpResponse>("http.fetch", req)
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
