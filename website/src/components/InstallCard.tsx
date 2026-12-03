import { useState } from "react";
import { Check, Copy, ExternalLink, Terminal } from "lucide-react";
import { CRATES_CLI_URL, CRATES_URL, INSTALL_TABS } from "../data/forgeData";

export function InstallCard() {
  const [activeId, setActiveId] = useState(INSTALL_TABS[0].id);
  const [copied, setCopied] = useState(false);

  const activeTab = INSTALL_TABS.find((t) => t.id === activeId) ?? INSTALL_TABS[0];

  const handleCopy = async () => {
    try {
      await navigator.clipboard.writeText(activeTab.command);
      setCopied(true);
      setTimeout(() => setCopied(false), 1800);
    } catch {
      setCopied(false);
    }
  };

  return (
    <section id="install" className="section">
      <div className="container">
        <div className="install-card">
          <div className="install-header">
            <div className="install-heading">
              <Terminal size={20} style={{ color: "var(--accent-forge)" }} />
              <span>Install &amp; Create a Project</span>
            </div>

            <div className="install-crates-links">
              <a
                href={CRATES_CLI_URL}
                target="_blank"
                rel="noreferrer"
                className="crates-pill"
              >
                <span>forge-app-cli on crates.io</span>
                <ExternalLink size={13} />
              </a>
              <a
                href={CRATES_URL}
                target="_blank"
                rel="noreferrer"
                className="crates-pill"
              >
                <span>forge-app</span>
                <ExternalLink size={13} />
              </a>
            </div>
          </div>

          <div className="tab-strip" role="tablist" aria-label="Installation options">
            {INSTALL_TABS.map((tab) => (
              <button
                key={tab.id}
                type="button"
                role="tab"
                aria-selected={tab.id === activeId}
                className="tab-btn"
                onClick={() => {
                  setActiveId(tab.id);
                  setCopied(false);
                }}
              >
                {tab.label}
              </button>
            ))}
          </div>

          <p className="install-note">{activeTab.note}</p>

          <div className="command-surface">
            <pre>
              <code>{activeTab.command}</code>
            </pre>
            <button type="button" className="copy-btn" onClick={handleCopy}>
              {copied ? <Check size={14} /> : <Copy size={14} />}
              <span>{copied ? "Copied" : "Copy"}</span>
            </button>
          </div>
        </div>
      </div>
    </section>
  );
}
