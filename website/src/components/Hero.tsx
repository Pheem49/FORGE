import { useState } from "react";
import { Check, Copy, Terminal } from "lucide-react";
import { FORGE_MSRV, FORGE_VERSION, RUNTIME_PROFILES } from "../data/forgeData";

interface HeroProps {
  onNavigate: (hash: string) => void;
}

export function Hero({ onNavigate }: HeroProps) {
  const [runtime, setRuntime] = useState<"webview" | "cef">("webview");
  const [copied, setCopied] = useState(false);

  const profile = RUNTIME_PROFILES[runtime];

  const handleCopy = async () => {
    try {
      await navigator.clipboard.writeText(profile.command);
      setCopied(true);
      setTimeout(() => setCopied(false), 1800);
    } catch {
      setCopied(false);
    }
  };

  return (
    <section className="hero-section">
      <div className="container hero-grid">
        <div>
          <h1 className="hero-title">Write once. Choose your runtime. Ship anywhere.</h1>
          <p className="hero-subtitle">
            FORGE is a Rust-first desktop application platform. Build native apps with Rust and
            Vanilla JS, React, Vue 3, or Svelte 5—then switch between OS System WebView (WRY) and
            embedded Chromium 156 (CEF) without changing a single line of application code.
          </p>

          <div className="hero-actions">
            <button
              type="button"
              className="btn-primary"
              onClick={() => {
                document.getElementById("install")?.scrollIntoView({ behavior: "smooth" });
              }}
            >
              Get Started
            </button>
            <button
              type="button"
              className="btn-secondary"
              onClick={() => onNavigate("#/docs/getting-started")}
            >
              Read Documentation
            </button>
          </div>

          <div className="hero-meta">
            <span>Rust {FORGE_MSRV}</span>
            <span>v{FORGE_VERSION} Stable</span>
            <span>MIT / Apache-2.0</span>
            <span>Linux, Windows & macOS</span>
          </div>
        </div>

        <aside className="runtime-panel" aria-label="Interactive dual-runtime preview">
          <div className="runtime-panel-header">
            <div className="runtime-panel-title">Runtime Target</div>
            <div className="runtime-toggle" role="tablist" aria-label="Choose desktop runtime">
              <button
                type="button"
                role="tab"
                aria-selected={runtime === "webview"}
                className="runtime-toggle-btn"
                data-active={runtime === "webview" ? "webview" : undefined}
                onClick={() => setRuntime("webview")}
              >
                webview
              </button>
              <button
                type="button"
                role="tab"
                aria-selected={runtime === "cef"}
                className="runtime-toggle-btn"
                data-active={runtime === "cef" ? "cef" : undefined}
                onClick={() => setRuntime("cef")}
              >
                cef
              </button>
            </div>
          </div>

          <div className="runtime-cmd-box">
            <code>
              <span className="runtime-cmd-prompt">$</span>
              {profile.command}
            </code>
            <button
              type="button"
              className="copy-btn"
              onClick={handleCopy}
              aria-label="Copy runtime command"
            >
              {copied ? <Check size={14} /> : <Copy size={14} />}
              <span>{copied ? "Copied" : "Copy"}</span>
            </button>
          </div>

          <div className="runtime-specs">
            <div className="runtime-spec-row">
              <span className="runtime-spec-label">Engine</span>
              <span className="runtime-spec-value">{profile.engine}</span>
            </div>
            <div className="runtime-spec-row">
              <span className="runtime-spec-label">Rendering</span>
              <span className="runtime-spec-value">{profile.rendering}</span>
            </div>
            <div className="runtime-spec-row">
              <span className="runtime-spec-label">Bundle size</span>
              <span className="runtime-spec-value">{profile.bundleSize}</span>
            </div>
            <div className="runtime-spec-row">
              <span className="runtime-spec-label">Code changes</span>
              <span className="runtime-spec-value">None</span>
            </div>
          </div>

          <ul className="runtime-highlights">
            {profile.highlights.map((item) => (
              <li key={item}>
                <Terminal size={14} style={{ marginTop: 4, flexShrink: 0, color: "var(--accent-forge)" }} />
                <span>{item}</span>
              </li>
            ))}
          </ul>
        </aside>
      </div>
    </section>
  );
}
