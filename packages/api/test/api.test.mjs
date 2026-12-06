import assert from "node:assert/strict";
import { afterEach, describe, it } from "node:test";

import {
  convertFileSrc,
  emit,
  invoke,
  invokeBytes,
  isForge,
  isForgeError,
  listen,
  once,
  runtime,
  stream
} from "../dist/esm/index.js";
import { dialog, store, vault } from "../dist/esm/plugins.js";
import { displays, primary } from "../dist/esm/screen.js";
import { clearMockForgeIPC, emitMockEvent, mockForgeIPC } from "../dist/esm/testing.js";
import { createWindow, getCurrentWindow, listWindows } from "../dist/esm/window.js";

describe("@forge-app/api", () => {
  afterEach(() => {
    clearMockForgeIPC();
  });

  it("reports unavailable outside FORGE and throws structured FORGE_UNAVAILABLE error", () => {
    assert.equal(isForge(), false);
    assert.equal(runtime(), "unknown");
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
});
