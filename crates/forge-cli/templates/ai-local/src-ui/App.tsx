import { FormEvent, useEffect, useRef, useState } from "react";

interface NoteItem {
  id: number;
  title: string;
  content: string;
  created_at: string;
}

interface SearchHit {
  id: number;
  title: string;
  content: string;
  score: number;
}

interface ChatMessage {
  id: number;
  role: "user" | "assistant" | "system";
  content: string;
}

type ProviderMode = "local" | "openai";

type HttpStreamEvent =
  | { kind: "chunk"; text: string }
  | { kind: "sse"; event?: string | null; data: string; id?: string | null };

export function App() {
  const [provider, setProvider] = useState<ProviderMode>("local");
  const [endpoint, setEndpoint] = useState("http://127.0.0.1:11434/v1/chat/completions");
  const [model, setModel] = useState("llama3.2");
  const [useRag, setUseRag] = useState(true);

  const [messages, setMessages] = useState<ChatMessage[]>([]);
  const [prompt, setPrompt] = useState("");
  const [streaming, setStreaming] = useState(false);
  const [statusMsg, setStatusMsg] = useState("Ready — SQLite FTS5 & Zero-Key-Leak SSE active");

  const [notes, setNotes] = useState<NoteItem[]>([]);
  const [noteTitle, setNoteTitle] = useState("");
  const [noteContent, setNoteContent] = useState("");
  const [kbQuery, setKbQuery] = useState("");
  const [kbHits, setKbHits] = useState<SearchHit[]>([]);

  const [showVault, setShowVault] = useState(false);
  const [apiKeyInput, setApiKeyInput] = useState("");
  const [vaultSaved, setVaultSaved] = useState(false);
  const [draggingFiles, setDraggingFiles] = useState(false);

  const abortRef = useRef<AbortController | null>(null);

  useEffect(() => {
    void refreshAll();
    const unlistenHover = window.forge.listen<{ paths: string[] }>("window:file-hover", () => {
      setDraggingFiles(true);
    });
    const unlistenCancel = window.forge.listen("window:file-hover-cancelled", () => {
      setDraggingFiles(false);
    });
    const unlistenDrop = window.forge.listen<{ paths: string[] }>(
      "window:file-drop",
      ({ paths }) => {
        setDraggingFiles(false);
        void handleDroppedFiles(paths ?? []);
      }
    );
    return () => {
      unlistenHover();
      unlistenCancel();
      unlistenDrop();
    };
  }, []);

  async function handleDroppedFiles(paths: string[]) {
    const supported = paths.filter((p) => /\.(md|markdown|txt)$/i.test(p));
    if (supported.length === 0) {
      setStatusMsg("Drop .md or .txt files to index into SQLite FTS5");
      return;
    }
    let imported = 0;
    for (const path of supported) {
      try {
        await window.forge.invoke<NoteItem>("kb.import_file", { path });
        imported += 1;
      } catch {
        // Skip unreadable or oversized files individually
      }
    }
    if (imported > 0) {
      setStatusMsg(`Imported ${imported} dropped file(s) into SQLite FTS5`);
      await refreshAll();
    }
  }

  async function refreshAll() {
    const [loadedNotes, loadedMsgs] = await Promise.all([
      window.forge.invoke<NoteItem[]>("kb.list"),
      window.forge.invoke<ChatMessage[]>("chat.history"),
    ]);
    setNotes(loadedNotes);
    setMessages(loadedMsgs);
  }

  function switchProvider(next: ProviderMode) {
    setProvider(next);
    if (next === "local") {
      setEndpoint("http://127.0.0.1:11434/v1/chat/completions");
      setModel("llama3.2");
    } else {
      setEndpoint("https://api.openai.com/v1/chat/completions");
      setModel("gpt-4o-mini");
    }
  }

  async function handleAddNote(e: FormEvent) {
    e.preventDefault();
    if (!noteTitle.trim() || !noteContent.trim()) return;
    await window.forge.invoke<NoteItem>("kb.add_note", {
      title: noteTitle,
      content: noteContent,
    });
    setNoteTitle("");
    setNoteContent("");
    setStatusMsg("Indexed note in SQLite FTS5");
    await refreshAll();
  }

  async function handleSearchKb(q: string) {
    setKbQuery(q);
    if (!q.trim()) {
      setKbHits([]);
      return;
    }
    const hits = await window.forge.invoke<SearchHit[]>("kb.search", { query: q, limit: 5 });
    setKbHits(hits);
  }

  async function handleSaveVaultKey(e: FormEvent) {
    e.preventDefault();
    if (!apiKeyInput.trim()) return;
    await window.forge.invoke("vault.set", {
      key: "openai_api_key",
      value: apiKeyInput.trim(),
    });
    setApiKeyInput("");
    setVaultSaved(true);
    setStatusMsg("API key sealed in OS Keychain (never readable from JS)");
  }

  async function handleDeleteVaultKey() {
    await window.forge.invoke("vault.delete", { key: "openai_api_key" });
    setVaultSaved(false);
    setStatusMsg("API key removed from OS Keychain");
  }

  async function handleSendPrompt(e: FormEvent) {
    e.preventDefault();
    const trimmed = prompt.trim();
    if (!trimmed || streaming) return;

    setPrompt("");
    const savedUser = await window.forge.invoke<ChatMessage>("chat.save_message", {
      role: "user",
      content: trimmed,
    });

    const draftAssistantId = Date.now();
    setMessages((prev) => [
      ...prev,
      savedUser,
      { id: draftAssistantId, role: "assistant", content: "" },
    ]);

    let ragContext = "";
    if (useRag) {
      const hits = await window.forge.invoke<SearchHit[]>("kb.search", {
        query: trimmed,
        limit: 3,
      });
      if (hits.length > 0) {
        ragContext =
          "Relevant local notes:\n" +
          hits.map((h) => `- ${h.title}: ${h.content}`).join("\n");
      }
    }

    const reqMessages = [
      ...(ragContext ? [{ role: "system", content: ragContext }] : []),
      ...messages.slice(-8).map((m) => ({ role: m.role, content: m.content })),
      { role: "user", content: trimmed },
    ];

    const controller = new AbortController();
    abortRef.current = controller;
    setStreaming(true);
    setStatusMsg(`Streaming from ${provider === "local" ? "localhost" : "OpenAI"}...`);

    let accumulated = "";
    try {
      const handle = window.forge.stream<HttpStreamEvent, { ok: boolean; cancelled: boolean }>(
        "http.stream",
        {
          url: endpoint,
          method: "POST",
          headers: { "Content-Type": "application/json" },
          vault_headers:
            provider === "openai"
              ? { Authorization: "Bearer ${vault:openai_api_key}" }
              : {},
          sse: true,
          body: JSON.stringify({
            model,
            stream: true,
            messages: reqMessages,
          }),
        },
        (ev) => {
          if (ev.kind === "sse" && ev.data && ev.data !== "[DONE]") {
            try {
              const parsed = JSON.parse(ev.data);
              const delta = parsed?.choices?.[0]?.delta?.content ?? "";
              if (delta) {
                accumulated += delta;
                setMessages((prev) =>
                  prev.map((m) =>
                    m.id === draftAssistantId ? { ...m, content: accumulated } : m
                  )
                );
              }
            } catch {
              // Ignore non-JSON SSE heartbeat lines
            }
          }
        },
        { signal: controller.signal }
      );

      const summary = await handle.result;
      if (accumulated.trim()) {
        await window.forge.invoke("chat.save_message", {
          role: "assistant",
          content: accumulated,
        });
      }
      setStatusMsg(summary.cancelled ? "Generation cancelled" : "Response saved to SQLite");
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      setStatusMsg(`Stream error: ${msg}`);
      setMessages((prev) =>
        prev.map((m) =>
          m.id === draftAssistantId
            ? { ...m, content: accumulated || `Error: ${msg}` }
            : m
        )
      );
    } finally {
      abortRef.current = null;
      setStreaming(false);
    }
  }

  function handleStop() {
    abortRef.current?.abort();
  }

  return (
    <div className={draggingFiles ? "shell dragging" : "shell"}>
      <aside className="sidebar">
        <div className="brand">
          <div className="brand-dot" />
          <div>
            <h1>{{APP_TITLE}}</h1>
            <span className="badge">
              {window.forge.engine} · SQLite FTS5
            </span>
          </div>
        </div>

        <section className="panel">
          <h2>Local Knowledge Base</h2>
          <p className="drop-hint">
            {draggingFiles
              ? "Release to index .md / .txt files into SQLite FTS5..."
              : "Drag & drop .md or .txt files anywhere to index locally."}
          </p>
          <input
            className="input"
            placeholder="Instant FTS5 search..."
            value={kbQuery}
            onChange={(e) => void handleSearchKb(e.target.value)}
          />
          {kbHits.length > 0 && (
            <ul className="hit-list">
              {kbHits.map((h) => (
                <li key={h.id}>
                  <strong>{h.title}</strong>
                  <p>{h.content}</p>
                </li>
              ))}
            </ul>
          )}

          <form onSubmit={(e) => void handleAddNote(e)} className="stack">
            <input
              className="input"
              placeholder="Note title"
              value={noteTitle}
              onChange={(e) => setNoteTitle(e.target.value)}
            />
            <textarea
              className="textarea"
              rows={3}
              placeholder="Paste docs or local context..."
              value={noteContent}
              onChange={(e) => setNoteContent(e.target.value)}
            />
            <button type="submit" className="btn secondary">
              Index Note ({notes.length})
            </button>
          </form>
        </section>

        <section className="panel">
          <div className="row-between">
            <h2>OS Keychain Vault</h2>
            <button
              type="button"
              className="link-btn"
              onClick={() => setShowVault((v) => !v)}
            >
              {showVault ? "Hide" : "Configure"}
            </button>
          </div>
          {showVault && (
            <form onSubmit={(e) => void handleSaveVaultKey(e)} className="stack">
              <p className="hint">
                Keys are injected by Rust via <code>{"${vault:openai_api_key}"}</code> and
                never exposed to JS.
              </p>
              <input
                className="input"
                type="password"
                placeholder="sk-..."
                value={apiKeyInput}
                onChange={(e) => setApiKeyInput(e.target.value)}
              />
              <div className="row">
                <button type="submit" className="btn secondary">
                  {vaultSaved ? "Update Key" : "Seal Key"}
                </button>
                <button
                  type="button"
                  className="btn ghost"
                  onClick={() => void handleDeleteVaultKey()}
                >
                  Clear
                </button>
              </div>
            </form>
          )}
        </section>
      </aside>

      <main className="chat-area">
        <header className="topbar">
          <div className="provider-tabs">
            <button
              type="button"
              className={provider === "local" ? "tab active" : "tab"}
              onClick={() => switchProvider("local")}
            >
              Local (Ollama / llama-server)
            </button>
            <button
              type="button"
              className={provider === "openai" ? "tab active" : "tab"}
              onClick={() => switchProvider("openai")}
            >
              Cloud (Zero-Key-Leak Vault)
            </button>
          </div>
          <div className="controls">
            <input
              className="input compact"
              value={model}
              onChange={(e) => setModel(e.target.value)}
              aria-label="Model"
            />
            <label className="rag-toggle">
              <input
                type="checkbox"
                checked={useRag}
                onChange={(e) => setUseRag(e.target.checked)}
              />
              RAG Context
            </label>
          </div>
        </header>

        <div className="messages">
          {messages.length === 0 ? (
            <div className="empty-state">
              <h2>Local-First AI Workbench</h2>
              <p>
                Add notes to your local SQLite knowledge base, connect Ollama /{" "}
                <code>llama-server</code> or seal an API key in your OS Keychain, and stream
                responses with instant cancellation.
              </p>
            </div>
          ) : (
            messages.map((m) => (
              <article key={m.id} className={`msg ${m.role}`}>
                <span className="msg-role">{m.role}</span>
                <p>{m.content || (streaming ? "Thinking..." : "")}</p>
              </article>
            ))
          )}
        </div>

        <footer className="composer-wrap">
          <div className="status-bar">{statusMsg}</div>
          <form onSubmit={(e) => void handleSendPrompt(e)} className="composer">
            <input
              className="input grow"
              placeholder="Ask anything about your local notes..."
              value={prompt}
              onChange={(e) => setPrompt(e.target.value)}
              disabled={streaming}
            />
            {streaming ? (
              <button type="button" className="btn danger" onClick={handleStop}>
                Stop Generating
              </button>
            ) : (
              <button type="submit" className="btn primary">
                Send
              </button>
            )}
          </form>
        </footer>
      </main>
    </div>
  );
}
