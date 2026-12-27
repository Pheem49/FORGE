import { useMemo, useState } from "react";
import { Check, Copy } from "lucide-react";
import workbenchImg from "@repo/docs/assets/forge-workbench.png";
import { BENCHMARKS, CODE_TABS } from "../data/forgeData";
import { highlightCode } from "../utils/highlight";

interface CodeAndBenchmarksProps {
  onNavigate: (hash: string) => void;
}

export function CodeAndBenchmarks({ onNavigate }: CodeAndBenchmarksProps) {
  const [activeTabId, setActiveTabId] = useState(CODE_TABS[0].id);
  const [copied, setCopied] = useState(false);

  const activeTab = CODE_TABS.find((t) => t.id === activeTabId) ?? CODE_TABS[0];
  const highlightedCode = useMemo(
    () => highlightCode(activeTab.code, activeTab.language),
    [activeTab.code, activeTab.language]
  );

  const handleCopy = async () => {
    try {
      await navigator.clipboard.writeText(activeTab.code);
      setCopied(true);
      setTimeout(() => setCopied(false), 1800);
    } catch {
      setCopied(false);
    }
  };

  return (
    <section id="benchmarks" className="section section-bordered">
      <div className="container">
        <div className="section-header">
          <h2 className="section-title">Zero proc-macros. Measured in a real window.</h2>
          <p className="section-desc">
            Register plain Rust <code>async fn</code> handlers, declare strict permissions in{" "}
            <code>forge.toml</code>, and ship typed IPC verified against the full production
            security gate.
          </p>
        </div>

        <div className="split-grid">
          <div className="code-panel">
            <div className="code-panel-tabs">
              <div className="code-panel-tab-list" role="tablist" aria-label="Example source files">
                {CODE_TABS.map((tab) => (
                  <button
                    key={tab.id}
                    type="button"
                    role="tab"
                    aria-selected={tab.id === activeTabId}
                    className="code-tab"
                    onClick={() => {
                      setActiveTabId(tab.id);
                      setCopied(false);
                    }}
                  >
                    {tab.filename}
                  </button>
                ))}
              </div>
              <button type="button" className="copy-btn" onClick={handleCopy}>
                {copied ? <Check size={14} /> : <Copy size={14} />}
                <span>{copied ? "Copied" : "Copy"}</span>
              </button>
            </div>
            <div className="code-panel-body">
              <pre>
                <code
                  className={`hljs language-${activeTab.language}`}
                  dangerouslySetInnerHTML={{ __html: highlightedCode }}
                />
              </pre>
            </div>
            <div className="code-panel-caption">{activeTab.caption}</div>
          </div>

          <div className="bench-panel">
            <h3 style={{ fontSize: "1.1rem", marginBottom: 4 }}>
              IPC Through a Real Window (Linux x86_64)
            </h3>
            <p style={{ fontSize: "0.86rem", color: "var(--text-secondary)" }}>
              Page JavaScript to Rust and back, release build, median of 5 launches on one
              laptop with WebKitGTK and Chromium 158. Tauri and Electron have not been
              measured.
            </p>

            <div className="bench-list">
              {BENCHMARKS.map((item) => (
                <div key={item.label}>
                  <div className="bench-row-top">
                    <span className="bench-label">{item.label}</span>
                    <span className="bench-value">{item.value}</span>
                  </div>
                  <div className="bench-bar-track">
                    <div className="bench-bar-fill" style={{ width: `${item.barPercent}%` }} />
                  </div>
                  <div className="bench-detail">{item.detail}</div>
                </div>
              ))}
            </div>

            <div style={{ marginTop: 20 }}>
              <button
                type="button"
                className="pillar-link"
                onClick={() => onNavigate("#/docs/benchmarks")}
              >
                Reproduce benchmarks locally
              </button>
            </div>
          </div>
        </div>

        <div className="workbench-frame">
          <div className="workbench-bar">
            <div className="workbench-dots" aria-hidden="true">
              <span />
              <span />
              <span />
            </div>
            <span>examples/hello-forge — FORGE Diagnostic Workbench</span>
            <span>webview · cef</span>
          </div>
          <img
            src={workbenchImg}
            alt="FORGE Diagnostic Workbench desktop application showing commands, push events, window controls, permissions, and native plugins"
            className="workbench-img"
            loading="lazy"
          />
        </div>
      </div>
    </section>
  );
}
