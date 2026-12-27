import { useState } from "react";
import { PLUGINS } from "../data/forgeData";

type HighlightMode = "both" | "webview" | "cef";

export function ArchitectureDiagram() {
  const [mode, setMode] = useState<HighlightMode>("both");

  const webviewActive = mode === "both" || mode === "webview";
  const cefActive = mode === "both" || mode === "cef";

  return (
    <section className="section section-bordered">
      <div className="container">
        <div className="arch-header-row">
          <div className="section-header" style={{ marginBottom: 0 }}>
            <h2 className="section-title">One Rust core. Two desktop runtimes.</h2>
            <p className="section-desc">
              Every IPC call passes through the same security gate, permission policy, and native
              plugins—whether you ship with System WebView or embedded Chromium 158.
            </p>
          </div>

          <div className="runtime-toggle" role="tablist" aria-label="Highlight runtime path">
            <button
              type="button"
              role="tab"
              aria-selected={mode === "both"}
              className="runtime-toggle-btn"
              data-active={mode === "both" ? "webview" : undefined}
              onClick={() => setMode("both")}
            >
              both
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={mode === "webview"}
              className="runtime-toggle-btn"
              data-active={mode === "webview" ? "webview" : undefined}
              onClick={() => setMode("webview")}
            >
              webview
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={mode === "cef"}
              className="runtime-toggle-btn"
              data-active={mode === "cef" ? "cef" : undefined}
              onClick={() => setMode("cef")}
            >
              cef
            </button>
          </div>
        </div>

        <div className="arch-diagram-card">
          <svg
            viewBox="0 0 1040 360"
            className="arch-svg"
            role="img"
            aria-label={`FORGE dual-runtime architecture diagram showing Web UI, IPC security gate, Rust ForgeKernel with ${PLUGINS.length} plugins, branching to System WebView (WRY) and Chromium 158 (CEF), and outputting native OS bundles`}
          >
            <defs>
              <marker
                id="arrow-neutral"
                viewBox="0 0 10 10"
                refX="8"
                refY="5"
                markerWidth="6"
                markerHeight="6"
                orient="auto-start-reverse"
              >
                <path d="M 0 1.5 L 8.5 5 L 0 8.5 z" fill="var(--border-strong)" />
              </marker>
              <marker
                id="arrow-webview"
                viewBox="0 0 10 10"
                refX="8"
                refY="5"
                markerWidth="6"
                markerHeight="6"
                orient="auto-start-reverse"
              >
                <path d="M 0 1.5 L 8.5 5 L 0 8.5 z" fill="var(--accent-webview)" />
              </marker>
              <marker
                id="arrow-cef"
                viewBox="0 0 10 10"
                refX="8"
                refY="5"
                markerWidth="6"
                markerHeight="6"
                orient="auto-start-reverse"
              >
                <path d="M 0 1.5 L 8.5 5 L 0 8.5 z" fill="var(--accent-forge)" />
              </marker>
            </defs>

            {/* Connectors: UI -> Security Gate -> Core */}
            <line
              x1="210"
              y1="180"
              x2="262"
              y2="180"
              stroke="var(--border-strong)"
              strokeWidth="2"
              markerEnd="url(#arrow-neutral)"
            />
            <line
              x1="452"
              y1="180"
              x2="504"
              y2="180"
              stroke="var(--border-strong)"
              strokeWidth="2"
              markerEnd="url(#arrow-neutral)"
            />

            {/* Branching Connectors: Core -> WebView & CEF */}
            <path
              d="M 696 155 C 734 155, 730 104, 766 104"
              fill="none"
              stroke={webviewActive ? "var(--accent-webview)" : "var(--border-subtle)"}
              strokeWidth={webviewActive ? "2.4" : "1.5"}
              opacity={webviewActive ? 1 : 0.35}
              markerEnd={webviewActive ? "url(#arrow-webview)" : undefined}
            />
            <path
              d="M 696 205 C 734 205, 730 256, 766 256"
              fill="none"
              stroke={cefActive ? "var(--accent-forge)" : "var(--border-subtle)"}
              strokeWidth={cefActive ? "2.4" : "1.5"}
              opacity={cefActive ? 1 : 0.35}
              markerEnd={cefActive ? "url(#arrow-cef)" : undefined}
            />

            {/* Column 1: Frontend UI */}
            <g transform="translate(24, 92)">
              <rect
                width="184"
                height="176"
                rx="10"
                fill="var(--bg-code)"
                stroke="var(--border-strong)"
                strokeWidth="1.5"
              />
              <text x="18" y="34" fill="var(--text-primary)" fontSize="15" fontWeight="600" fontFamily="var(--font-display)">
                Web Frontend
              </text>
              <text x="18" y="56" fill="var(--text-muted)" fontSize="11.5" fontFamily="var(--font-mono)">
                src-ui/
              </text>
              <rect x="18" y="74" width="148" height="26" rx="5" fill="var(--bg-elevated)" />
              <text x="30" y="91" fill="var(--text-secondary)" fontSize="12" fontFamily="var(--font-body)">
                React · Vue 3 · Svelte 5
              </text>
              <rect x="18" y="108" width="148" height="26" rx="5" fill="var(--bg-elevated)" />
              <text x="30" y="125" fill="var(--text-secondary)" fontSize="12" fontFamily="var(--font-body)">
                Vanilla HTML / CSS / TS
              </text>
              <text x="18" y="158" fill="var(--accent-webview)" fontSize="11.5" fontFamily="var(--font-mono)">
                window.forge.invoke()
              </text>
            </g>

            {/* Column 2: IPC Security Gate */}
            <g transform="translate(268, 80)">
              <rect
                width="184"
                height="200"
                rx="10"
                fill="var(--bg-code)"
                stroke="var(--border-strong)"
                strokeWidth="1.5"
              />
              <text x="18" y="34" fill="var(--text-primary)" fontSize="15" fontWeight="600" fontFamily="var(--font-display)">
                IPC Security Gate
              </text>
              <text x="18" y="56" fill="var(--text-muted)" fontSize="11.5" fontFamily="var(--font-mono)">
                forge://localhost
              </text>
              <text x="18" y="88" fill="var(--text-secondary)" fontSize="12" fontFamily="var(--font-body)">
                • POST + Sec-Fetch-Site
              </text>
              <text x="18" y="112" fill="var(--text-secondary)" fontSize="12" fontFamily="var(--font-body)">
                • 256-bit X-Forge-Token
              </text>
              <text x="18" y="136" fill="var(--text-secondary)" fontSize="12" fontFamily="var(--font-body)">
                • [permissions] enforce
              </text>
              <text x="18" y="160" fill="var(--text-secondary)" fontSize="12" fontFamily="var(--font-body)">
                • JSON · RawBytes · Stream
              </text>
              <text x="18" y="184" fill="var(--accent-forge)" fontSize="11.5" fontFamily="var(--font-mono)">
                0.25–0.79 ms per call
              </text>
            </g>

            {/* Column 3: Rust ForgeKernel */}
            <g transform="translate(510, 68)">
              <rect
                width="186"
                height="224"
                rx="10"
                fill="var(--bg-elevated)"
                stroke="var(--accent-forge)"
                strokeWidth="1.6"
              />
              <text x="18" y="34" fill="var(--text-primary)" fontSize="15.5" fontWeight="700" fontFamily="var(--font-display)">
                ForgeKernel (Rust)
              </text>
              <text x="18" y="56" fill="var(--text-muted)" fontSize="11.5" fontFamily="var(--font-mono)">
                forge-app v1.3
              </text>
              <rect x="18" y="74" width="150" height="28" rx="5" fill="var(--bg-code)" />
              <text x="28" y="92" fill="var(--text-primary)" fontSize="12" fontFamily="var(--font-mono)">
                async fn handlers
              </text>
              <rect x="18" y="110" width="150" height="28" rx="5" fill="var(--bg-code)" />
              <text x="28" y="128" fill="var(--text-primary)" fontSize="12" fontFamily="var(--font-mono)">
                {PLUGINS.length} Native Plugins
              </text>
              <rect x="18" y="146" width="150" height="28" rx="5" fill="var(--bg-code)" />
              <text x="28" y="164" fill="var(--text-primary)" fontSize="12" fontFamily="var(--font-mono)">
                App::headless()
              </text>
              <text x="18" y="202" fill="var(--text-secondary)" fontSize="11.5" fontFamily="var(--font-body)">
                Same binary logic for both
              </text>
            </g>

            {/* Column 4 Top: System WebView */}
            <g transform="translate(772, 34)" opacity={webviewActive ? 1 : 0.32}>
              <rect
                width="244"
                height="136"
                rx="10"
                fill="var(--bg-code)"
                stroke={webviewActive ? "var(--accent-webview)" : "var(--border-subtle)"}
                strokeWidth={webviewActive ? "1.8" : "1.2"}
              />
              <text x="18" y="32" fill="var(--accent-webview)" fontSize="13" fontWeight="600" fontFamily="var(--font-mono)">
                --runtime webview
              </text>
              <text x="18" y="56" fill="var(--text-primary)" fontSize="15" fontWeight="600" fontFamily="var(--font-display)">
                OS System WebView (WRY)
              </text>
              <text x="18" y="80" fill="var(--text-secondary)" fontSize="12" fontFamily="var(--font-body)">
                WebKitGTK · WebView2 · WKWebView
              </text>
              <text x="18" y="102" fill="var(--text-secondary)" fontSize="12" fontFamily="var(--font-body)">
                ~2–6 MB · .deb · .exe · .msi · .dmg
              </text>
              <text x="18" y="122" fill="var(--text-muted)" fontSize="11" fontFamily="var(--font-mono)">
                Minimal footprint, fast startup
              </text>
            </g>

            {/* Column 4 Bottom: Chromium CEF */}
            <g transform="translate(772, 190)" opacity={cefActive ? 1 : 0.32}>
              <rect
                width="244"
                height="136"
                rx="10"
                fill="var(--bg-code)"
                stroke={cefActive ? "var(--accent-forge)" : "var(--border-subtle)"}
                strokeWidth={cefActive ? "1.8" : "1.2"}
              />
              <text x="18" y="32" fill="var(--accent-forge)" fontSize="13" fontWeight="600" fontFamily="var(--font-mono)">
                --runtime cef
              </text>
              <text x="18" y="56" fill="var(--text-primary)" fontSize="15" fontWeight="600" fontFamily="var(--font-display)">
                Chromium 158 (CEF Views)
              </text>
              <text x="18" y="80" fill="var(--text-secondary)" fontSize="12" fontFamily="var(--font-body)">
                Identical Blink + V8 across 3 OSes
              </text>
              <text x="18" y="102" fill="var(--text-secondary)" fontSize="12" fontFamily="var(--font-body)">
                Self-contained bundle · AppImage
              </text>
              <text x="18" y="122" fill="var(--text-muted)" fontSize="11" fontFamily="var(--font-mono)">
                Auto-cached in ~/.cache/forge/cef
              </text>
            </g>
          </svg>
        </div>

        <ol className="arch-steps" aria-label="FORGE dual-runtime architecture">
          <li className="arch-step">
            <h3>Web Frontend</h3>
            <p>React, Vue 3, Svelte 5, or plain HTML calls <code>window.forge.invoke()</code></p>
          </li>
          <li className="arch-step">
            <h3>IPC Security Gate</h3>
            <p>Checks the origin, 256-bit token, and permissions in 0.25–0.79 ms per call</p>
          </li>
          <li className="arch-step" data-accent="forge">
            <h3>ForgeKernel (Rust)</h3>
            <p>Your async fn handlers and {PLUGINS.length} native plugins, the same for both runtimes</p>
          </li>
          <li className="arch-step arch-step-runtimes">
            <div className="arch-runtime" data-accent="webview" data-dimmed={!webviewActive}>
              <code>webview</code>
              <h3>System WebView</h3>
              <p>~2–6 MB, uses the OS engine</p>
            </div>
            <div className="arch-runtime" data-accent="forge" data-dimmed={!cefActive}>
              <code>cef</code>
              <h3>Chromium 158</h3>
              <p>Bundled, same engine on every OS</p>
            </div>
          </li>
        </ol>
      </div>
    </section>
  );
}
