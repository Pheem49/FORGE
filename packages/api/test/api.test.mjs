import assert from "node:assert/strict";
import { afterEach, describe, it } from "node:test";

import {
  convertFileSrc,
  emit,
  engine,
  invoke,
  invokeBytes,
  isChromium,
  isForge,
  isForgeError,
  listen,
  once,
  runtime,
  stream
} from "../dist/esm/index.js";
import { dialog, http, sidecar, sqlite, store, vault } from "../dist/esm/plugins.js";
import { displays, primary } from "../dist/esm/screen.js";
import {
  clearMockForgeIPC,
  emitMockEvent,
  mockForgeIPC,
  mockTypedForgeIPC
} from "../dist/esm/testing.js";
import { createWindow, getCurrentWindow, listWindows } from "../dist/esm/window.js";

describe("forge-app-api", () => {
  afterEach(() => {
    clearMockForgeIPC();
  });

  it("reports unavailable outside FORGE and throws structured FORGE_UNAVAILABLE error", () => {
    assert.equal(isForge(), false);
    assert.equal(runtime(), "unknown");
    assert.equal(engine(), "unknown");
    assert.equal(isChromium(), false);
    assert.throws(
      () => invoke("greet"),
      (err) => isForgeError(err) && err.code === "FORGE_UNAVAILABLE"
    );
    // convertFileSrc works even offline / in SSR unit tests
    assert.equal(
      convertFileSrc("C:\\Users\\demo\\video.mp4"),
      "/__forge_asset/C%3A%2FUsers%2Fdemo%2Fvideo.mp4"
    );
  });

  it("supports invoke, invokeBytes, stream, events, window, screen, and plugins via mockForgeIPC", async () => {
    const calls = [];
    mockForgeIPC(
      (cmd, payload, meta) => {
        calls.push({ cmd, payload, meta });
        if (cmd === "greet") return `hello ${payload.name}`;
        if (cmd === "echo_bytes") return new Uint8Array([1, 2, 3]);
        if (cmd === "count_stream") {
          meta.onMessage({ n: 1 });
          meta.onMessage({ n: 2 });
          return { total: 2 };
        }
        if (cmd === "window.theme") return "dark";
        if (cmd === "window.list") return ["main", "settings"];
        if (cmd === "window.create") return { label: payload.label };
        if (cmd === "screen.displays") return [{ x: 0, y: 0, width: 1920, height: 1080, scale_factor: 2, is_primary: true }];
        if (cmd === "screen.primary") return { x: 0, y: 0, width: 1920, height: 1080, scale_factor: 2, is_primary: true };
        if (cmd === "store.get") return "saved-value";
        if (cmd === "vault.get") return "secret-token";
        if (cmd === "dialog.open_file") return ["/tmp/photo.png"];
        return null;
      },
      { runtime: "cef", windowLabel: "main" }
    );

    assert.equal(isForge(), true);
    assert.equal(runtime(), "cef");
    assert.equal(engine(), "cef");
    assert.equal(isChromium(), true);
    assert.equal(await invoke("greet", { name: "FORGE" }), "hello FORGE");

    const raw = await invokeBytes("echo_bytes", new Uint8Array([9]));
    assert.deepEqual(Array.from(raw), [1, 2, 3]);

    const chunks = [];
    const handle = stream("count_stream", {}, (item) => chunks.push(item));
    const finalRes = await handle.result;
    assert.deepEqual(chunks, [{ n: 1 }, { n: 2 }]);
    assert.deepEqual(finalRes, { total: 2 });

    // Events (listen + once + emitMockEvent)
    const received = [];
    const unlisten = listen("demo:ping", (p) => received.push(["listen", p]));
    once("demo:ping", (p) => received.push(["once", p]));
    emitMockEvent("demo:ping", 1);
    emitMockEvent("demo:ping", 2);
    unlisten();
    emitMockEvent("demo:ping", 3);
    assert.deepEqual(received, [
      ["listen", 1],
      ["once", 1],
      ["listen", 2]
    ]);
    await emit("demo:broadcast", { ok: true });

    // Window & Screen subpaths
    const win = getCurrentWindow();
    assert.equal(win.label, "main");
    assert.equal(await win.theme(), "dark");
    assert.deepEqual(await listWindows(), ["main", "settings"]);
    assert.deepEqual(await createWindow({ label: "prefs" }), { label: "prefs" });
    assert.equal((await displays()).length, 1);
    assert.equal((await primary())?.is_primary, true);

    // Plugins subpath
    assert.equal(await store.get("theme"), "saved-value");
    assert.equal(await vault.get("api_key"), "secret-token");
    assert.deepEqual(await dialog.openFile(), ["/tmp/photo.png"]);

    // Local asset URL conversion
    assert.equal(convertFileSrc("/home/user/clip.mp4"), "/__forge_asset/%2Fhome%2Fuser%2Fclip.mp4");
  });

  it("exposes concrete browser engine and isChromium() for Per-OS Hybrid apps", () => {
    mockForgeIPC(() => null, { runtime: "webview", engine: "webview2" });
    assert.equal(runtime(), "webview");
    assert.equal(engine(), "webview2");
    assert.equal(isChromium(), true);

    mockForgeIPC(() => null, { runtime: "webview", engine: "wkwebview" });
    assert.equal(engine(), "wkwebview");
    assert.equal(isChromium(), false);

    mockForgeIPC(() => null, { runtime: "webview", engine: "webkitgtk" });
    assert.equal(engine(), "webkitgtk");
    assert.equal(isChromium(), false);
  });

  it("supports schema-checked mockTypedForgeIPC and structured FORGE_MOCK_UNHANDLED errors", async () => {
    mockTypedForgeIPC(
      {
        "notes.count": ({ folder }) => ({ folder, count: 42 })
      },
      { runtime: "cef", engine: "cef" }
    );

    const res = await invoke("notes.count", { folder: "inbox" });
    assert.deepEqual(res, { folder: "inbox", count: 42 });

    await assert.rejects(
      () => invoke("notes.unknown", {}),
      (err) => isForgeError(err) && err.code === "FORGE_MOCK_UNHANDLED"
    );
  });

  it("supports sqlite, http.stream (SSE + vault_headers), and sidecar plugin wrappers", async () => {
    mockForgeIPC((cmd, payload, meta) => {
      if (cmd === "sqlite.query") return { columns: ["id", "title"], rows: [[1, "FORGE"]] };
      if (cmd === "sqlite.execute") return { rows_affected: 1, last_insert_rowid: 1 };
      if (cmd === "sqlite.transaction") return { results: [{ rows_affected: 1, last_insert_rowid: 2 }] };
      if (cmd === "sqlite.vector_search") return [{ id: 1, score: 0.98, vector_score: 0.98, content: "Local AI" }];
      if (cmd === "http.stream") {
        meta.onMessage({ kind: "sse", event: "token", data: "Hello" });
        meta.onMessage({ kind: "sse", event: "token", data: " FORGE" });
        return { status: 200, ok: true, headers: {}, chunks: 2, cancelled: false };
      }
      if (cmd === "sidecar.start") {
        return { name: payload.name, running: true, port: 18080, pid: 1234, base_url: "http://127.0.0.1:18080" };
      }
      if (cmd === "sidecar.list") {
        return [{ name: "llm", running: true, port: 18080, pid: 1234, base_url: "http://127.0.0.1:18080" }];
      }
      return null;
    });

    const q = await sqlite.query("SELECT id, title FROM notes");
    assert.deepEqual(q.rows, [[1, "FORGE"]]);
    const ex = await sqlite.execute("INSERT INTO notes (title) VALUES (?)", ["Hello"]);
    assert.equal(ex.rows_affected, 1);
    const tx = await sqlite.transaction([{ sql: "INSERT INTO notes (title) VALUES (?)", params: ["Tx"] }]);
    assert.equal(tx.results.length, 1);
    const hits = await sqlite.vectorSearch({ table: "notes", query_embedding: [1, 0], limit: 5 });
    assert.equal(hits[0].content, "Local AI");

    const tokens = [];
    const handle = http.stream(
      {
        url: "https://api.openai.com/v1/chat/completions",
        method: "POST",
        vault_headers: { Authorization: "Bearer ${vault:openai_api_key}" },
        sse: true
      },
      (ev) => {
        if (ev.kind === "sse") tokens.push(ev.data);
      }
    );
    const summary = await handle.result;
    assert.equal(summary.ok, true);
    assert.equal(tokens.join(""), "Hello FORGE");

    const svc = await sidecar.start("llm", { model_path: "/models/qwen.gguf" });
    assert.equal(svc.running, true);
    assert.equal(svc.base_url, "http://127.0.0.1:18080");
    assert.equal((await sidecar.list()).length, 1);
  });
});
