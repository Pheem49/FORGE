(() => {
  "use strict";
  const TOKEN = __FORGE_TOKEN__;
  const RUNTIME = __FORGE_RUNTIME__;
  const ENGINE = __FORGE_ENGINE__;
  const IS_CHROMIUM = __FORGE_IS_CHROMIUM__;
  const WINDOW_LABEL = __FORGE_WINDOW__;
  const SMOKE = __FORGE_SMOKE__;
  const listeners = new Map();

  function dispatch(event, payload) {
    if (event === "__forge:css-reload") {
      const stamp = Date.now();
      document.querySelectorAll('link[rel="stylesheet"]').forEach((link) => {
        const href = link.getAttribute("href");
        if (href) {
          const clean = href.split("?")[0];
          link.setAttribute("href", clean + "?__forge_t=" + stamp);
        }
      });
      return;
    }
    if (event === "__forge:reload") {
      window.location.reload();
      return;
    }
    const set = listeners.get(event);
    if (!set) return;
    for (const fn of Array.from(set)) {
      try {
        fn(payload);
      } catch (err) {
        console.error("[FORGE] listener error on", event, err);
      }
    }
  }

  function listen(event, handler) {
    if (typeof event !== "string" || typeof handler !== "function") {
      throw new TypeError("forge.listen(event, handler) requires a string and a function");
    }
    let set = listeners.get(event);
    if (!set) {
      set = new Set();
      listeners.set(event, set);
    }
    set.add(handler);
    return () => {
      set.delete(handler);
      if (set.size === 0) listeners.delete(event);
    };
  }

  function once(event, handler) {
    const unlisten = listen(event, (payload) => {
      unlisten();
      handler(payload);
    });
    return unlisten;
  }

  function isBinaryBuffer(val) {
    return (
      val instanceof Uint8Array ||
      val instanceof ArrayBuffer ||
      (typeof ArrayBuffer !== "undefined" && ArrayBuffer.isView(val))
    );
  }

  async function invoke(command, payload, meta) {
    if (typeof command !== "string" || command.length === 0) {
      const err = new Error("Command name must be a non-empty string");
      err.code = "FORGE_INVALID_COMMAND";
      throw err;
    }
    const binary = isBinaryBuffer(payload);
    const headers = {
      "Content-Type": binary ? "application/octet-stream" : "application/json",
      "X-Forge-Token": TOKEN
    };
    if (meta !== undefined) {
      headers["X-Forge-Meta"] = "uri:" + encodeURIComponent(JSON.stringify(meta));
    }
    const body = binary
      ? payload
      : JSON.stringify(payload === undefined ? null : payload);

    const res = await fetch("/__forge_ipc/" + encodeURIComponent(command), {
      method: "POST",
      headers,
      body
    });

    if (!res.ok) {
      const data = await res.json().catch(() => null);
      const message = (data && data.message) || ("IPC failed with status " + res.status);
      const err = new Error(message);
      err.code = (data && data.code) || "APP_ERROR";
      if (data && data.details !== undefined) {
        err.details = data.details;
      }
      throw err;
    }

    const ct = (res.headers.get("content-type") || "").toLowerCase();
    if (ct.startsWith("application/octet-stream")) {
      const buf = await res.arrayBuffer();
      return new Uint8Array(buf);
    }
    return res.json().catch(() => null);
  }

  function invokeBytes(command, payload, meta) {
    return invoke(command, payload, meta);
  }

  let streamCounter = 0;

  function nextStreamId() {
    streamCounter += 1;
    if (typeof crypto !== "undefined" && typeof crypto.randomUUID === "function") {
      return "s_" + streamCounter + "_" + crypto.randomUUID().replace(/-/g, "");
    }
    return "s_" + streamCounter + "_" + Date.now().toString(36) + "_" + Math.random().toString(36).slice(2, 10);
  }

  function stream(command, payload, onMessage, opts) {
    if (typeof command !== "string" || command.length === 0) {
      const err = new Error("Command name must be a non-empty string");
      err.code = "FORGE_INVALID_COMMAND";
      return {
        result: Promise.reject(err),
        cancel: () => Promise.resolve(false)
      };
    }
    if (typeof onMessage !== "function") {
      throw new TypeError("forge.stream(command, payload, onMessage, opts) requires a callback function");
    }

    const signal = opts && opts.signal;
    if (signal && signal.aborted) {
      const err = new Error("IPC stream was aborted before starting");
      err.code = "FORGE_STREAM_CANCELLED";
      return Object.freeze({
        result: Promise.reject(err),
        cancel: () => Promise.resolve(false)
      });
    }

    const streamId = nextStreamId();
    const eventName = "__forge:stream:" + streamId;
    let settled = false;
    let cancelled = false;
    let resolveEnd;
    const endReceived = new Promise((r) => {
      resolveEnd = r;
    });

    const unlisten = listen(eventName, (frame) => {
      if (!frame || typeof frame !== "object") return;
      if (frame.kind === "data") {
        onMessage(frame.data);
      } else if (frame.kind === "end") {
        cleanup();
        resolveEnd();
      }
    });

    const cancel = () => {
      if (cancelled || settled) return Promise.resolve(false);
      cancelled = true;
      return invoke("__forge_cancel_stream", { stream_id: streamId })
        .then((res) => Boolean(res && res.cancelled))
        .catch(() => false);
    };

    const onAbort = () => {
      cancel();
    };
    if (signal && typeof signal.addEventListener === "function") {
      signal.addEventListener("abort", onAbort, { once: true });
    }

    function cleanup() {
      if (settled) return;
      settled = true;
      unlisten();
      if (signal && typeof signal.removeEventListener === "function") {
        signal.removeEventListener("abort", onAbort);
      }
    }

    const binary = isBinaryBuffer(payload);
    const headers = {
      "Content-Type": binary ? "application/octet-stream" : "application/json",
      "X-Forge-Token": TOKEN,
      "X-Forge-Stream-Id": streamId
    };
    if (opts && opts.meta !== undefined) {
      headers["X-Forge-Meta"] = "uri:" + encodeURIComponent(JSON.stringify(opts.meta));
    }
    const body = binary
      ? payload
      : JSON.stringify(payload === undefined ? null : payload);

    const result = fetch("/__forge_ipc/" + encodeURIComponent(command), {
      method: "POST",
      headers,
      body
    })
      .then(async (res) => {
        if (!res.ok) {
          const data = await res.json().catch(() => null);
          const message = (data && data.message) || ("IPC stream failed with status " + res.status);
          const err = new Error(message);
          err.code = (data && data.code) || "APP_ERROR";
          if (data && data.details !== undefined) {
            err.details = data.details;
          }
          throw err;
        }
        const ct = (res.headers.get("content-type") || "").toLowerCase();
        let out;
        if (ct.startsWith("application/octet-stream")) {
          const buf = await res.arrayBuffer();
          out = new Uint8Array(buf);
        } else {
          out = await res.json().catch(() => null);
        }
        if (!settled) {
          await Promise.race([
            endReceived,
            new Promise((r) => setTimeout(r, 500))
          ]);
        }
        return out;
      })
      .finally(() => {
        cleanup();
      });

    return Object.freeze({ result, cancel });
  }

  function emit(event, payload) {
    return invoke("event.emit_all", { event, payload: payload === undefined ? null : payload });
  }

  function emitTo(target, event, payload) {
    return invoke("event.emit_to", {
      target,
      event,
      payload: payload === undefined ? null : payload
    });
  }

  function convertFileSrc(filePath) {
    if (typeof filePath !== "string" || filePath.trim().length === 0) {
      throw new TypeError("forge.convertFileSrc(filePath) requires a non-empty string path");
    }
    const normalized = filePath.replace(/\\/g, "/");
    return "/__forge_asset/" + encodeURIComponent(normalized);
  }

  const windowApi = Object.freeze({
    label: WINDOW_LABEL,
    close: () => invoke("window.close"),
    destroy: () => invoke("window.destroy"),
    minimize: (minimized = true) => invoke("window.minimize", { minimized }),
    maximize: (maximized) => invoke("window.maximize", maximized === undefined ? null : { maximized }),
    toggleFullscreen: (fullscreen) =>
      invoke("window.toggle_fullscreen", fullscreen === undefined ? null : { fullscreen }),
    setAlwaysOnTop: (always_on_top = true) => invoke("window.set_always_on_top", { always_on_top }),
    setOnClose: (on_close) => invoke("window.set_on_close", { on_close }),
    setTitle: (title) => invoke("window.set_title", { title }),
    theme: () => invoke("window.theme"),
    setTheme: (theme) => invoke("window.set_theme", { theme: theme === undefined ? null : theme }),
    showContextMenu: (items, pos) =>
      invoke("window.show_context_menu", {
        items,
        x: pos && typeof pos.x === "number" ? pos.x : undefined,
        y: pos && typeof pos.y === "number" ? pos.y : undefined
      }),
    show: () => invoke("window.show"),
    hide: () => invoke("window.hide"),
    focus: () => invoke("window.focus"),
    startDragging: () => invoke("window.start_dragging"),
    create: (opts) => invoke("window.create", opts),
    list: () => invoke("window.list")
  });

  const screenApi = Object.freeze({
    displays: () => invoke("screen.displays"),
    primary: () => invoke("screen.primary")
  });

  function installUnifiedDragRegions() {
    if (RUNTIME === "cef") {
      const style = document.createElement("style");
      style.setAttribute("data-forge-drag-style", "");
      style.textContent =
        "[data-forge-drag-region] { -webkit-app-region: drag; app-region: drag; user-select: none; }\n" +
        "[data-forge-no-drag], [data-forge-drag-region] button, [data-forge-drag-region] input, " +
        "[data-forge-drag-region] a, [data-forge-drag-region] select, [data-forge-drag-region] textarea { " +
        "-webkit-app-region: no-drag; app-region: no-drag; }";
      (document.head || document.documentElement).appendChild(style);
    } else {
      document.addEventListener("mousedown", (ev) => {
        if (ev.button !== 0 || ev.detail !== 1) return;
        const target = ev.target;
        if (!(target instanceof Element)) return;
        if (!target.closest("[data-forge-drag-region]")) return;
        if (target.closest("button, input, a, select, textarea, [contenteditable='true'], [data-forge-no-drag]")) {
          return;
        }
        windowApi.startDragging().catch(() => {});
      });
    }
  }

  function installNativeFileDropGuards() {
    window.addEventListener("dragover", (ev) => {
      if (ev.dataTransfer && Array.from(ev.dataTransfer.types || []).includes("Files")) {
        ev.preventDefault();
      }
    });
    window.addEventListener("drop", (ev) => {
      if (ev.dataTransfer && Array.from(ev.dataTransfer.types || []).includes("Files")) {
        ev.preventDefault();
        if (RUNTIME === "cef") {
          invoke("__forge_complete_file_drop").catch(() => {});
        }
      }
    });
    if (RUNTIME === "cef") {
      window.addEventListener("dragleave", (ev) => {
        if (
          ev.relatedTarget === null ||
          (document.documentElement && !document.documentElement.contains(ev.relatedTarget))
        ) {
          invoke("__forge_cancel_file_drag").catch(() => {});
        }
      });
    }
  }

  Object.defineProperty(window, "__forge_dispatch", {
    value: dispatch,
    writable: false,
    configurable: false,
    enumerable: false
  });

  Object.defineProperty(window, "forge", {
    value: Object.freeze({
      runtime: RUNTIME,
      engine: ENGINE,
      isChromium: IS_CHROMIUM,
      window: windowApi,
      screen: screenApi,
      invoke,
      invokeBytes,
      stream,
      listen,
      once,
      emit,
      emitTo,
      convertFileSrc
    }),
    writable: false,
    configurable: false,
    enumerable: true
  });

  window.addEventListener("DOMContentLoaded", () => {
    installUnifiedDragRegions();
    installNativeFileDropGuards();
    invoke("__forge_drain_events").then(async (queued) => {
      if (Array.isArray(queued)) {
        for (const [ev, payload] of queued) {
          dispatch(ev, payload);
        }
      }
      if (SMOKE) {
        let rangeStatus = 0;
        let streamOk = false;
        try {
          const rangeRes = await fetch("/index.html", {
            headers: { Range: "bytes=0-15" }
          });
          const cr = rangeRes.headers.get("content-range") || "";
          rangeStatus = cr.toLowerCase().startsWith("bytes 0-") ? rangeRes.status : 0;
        } catch (err) {
          console.error("[FORGE] smoke range probe failed:", err);
        }
        try {
          let smokeStreamChunks = 0;
          const handle = stream("__forge_smoke_stream", { probe: true }, (chunk) => {
            if (chunk && typeof chunk.seq === "number") {
              smokeStreamChunks += 1;
            }
          });
          const streamRes = await handle.result;
          streamOk = Boolean(
            streamRes &&
              streamRes.ok &&
              typeof streamRes.stream_id === "string" &&
              smokeStreamChunks >= 2
          );
        } catch (err) {
          console.error("[FORGE] smoke stream probe failed:", err);
        }
        return invoke("__forge_ready", {
          ua: navigator.userAgent,
          range_status: rangeStatus,
          stream_ok: streamOk
        });
      }
    }).catch((err) => {
      console.error("[FORGE] bootstrap drain/smoke error:", err);
    });
  }, { once: true });
})();
