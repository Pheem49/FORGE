(() => {
  const titleEl = document.getElementById("note-title");
  const bodyEl = document.getElementById("note-body");
  const listEl = document.getElementById("note-list");
  const metaEl = document.getElementById("studio-meta");
  const promptEl = document.getElementById("prompt-input");
  const streamOutEl = document.getElementById("stream-out");
  const streamBtn = document.getElementById("stream-btn");
  const cancelBtn = document.getElementById("cancel-btn");
  let activeStream = null;
  let currentTheme = "light";

  async function refreshNotes() {
    const titles = await window.forge.invoke("notes.list");
    listEl.innerHTML = "";
    for (const t of titles) {
      const li = document.createElement("li");
      li.textContent = t;
      li.onclick = async () => {
        titleEl.value = t;
        bodyEl.value = (await window.forge.invoke("notes.read", { title: t })) || "";
      };
      listEl.appendChild(li);
    }
  }

  document.getElementById("new-note-btn").onclick = () => {
    titleEl.value = "untitled-" + Date.now();
    bodyEl.value = "";
    titleEl.focus();
  };

  document.getElementById("save-btn").onclick = async () => {
    if (!titleEl.value.trim()) return;
    await window.forge.invoke("notes.save", { title: titleEl.value.trim(), body: bodyEl.value });
    await refreshNotes();
  };

  document.getElementById("theme-btn").onclick = async () => {
    const next = currentTheme === "dark" ? "light" : "dark";
    await window.forge.window.setTheme(next);
  };

  streamBtn.onclick = async () => {
    streamOutEl.textContent = "";
    streamBtn.disabled = true;
    cancelBtn.disabled = false;
    activeStream = window.forge.stream(
      "assistant.stream",
      { prompt: promptEl.value },
      (chunk) => {
        streamOutEl.textContent += chunk.token;
      }
    );
    try {
      const summary = await activeStream.result;
      streamOutEl.textContent += `\n[done: ${summary.tokens} tokens, cancelled=${summary.cancelled}]`;
    } finally {
      activeStream = null;
      streamBtn.disabled = false;
      cancelBtn.disabled = true;
    }
  };

  cancelBtn.onclick = () => {
    if (activeStream) activeStream.cancel();
  };

  window.addEventListener("contextmenu", (ev) => {
    ev.preventDefault();
    window.forge.window.showContextMenu(
      [
        { id: "new-note", label: "New Note" },
        { separator: true },
        { id: "forge.quit", label: "Quit FORGE Studio" }
      ],
      { x: Math.round(ev.clientX), y: Math.round(ev.clientY) }
    );
  });

  window.forge.listen("context-menu:click", ({ id }) => {
    if (id === "new-note") document.getElementById("new-note-btn").click();
  });

  window.forge.listen("window:theme-changed", ({ theme }) => {
    currentTheme = theme;
    document.documentElement.dataset.theme = theme;
  });

  window.addEventListener("DOMContentLoaded", async () => {
    const info = await window.forge.invoke("studio.info");
    currentTheme = info.theme;
    document.documentElement.dataset.theme = currentTheme;
    const disp = info.primary_display
      ? `${info.primary_display.width}x${info.primary_display.height}@${info.primary_display.scale_factor}x`
      : "unknown";
    metaEl.textContent = `FORGE v${info.forge_version} · ${info.runtime} · ${disp}`;
    await refreshNotes();
  });
})();
