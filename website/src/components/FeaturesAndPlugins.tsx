import { useState } from "react";
import {
  Cpu,
  FlaskConical,
  Layers,
  Package,
  ShieldCheck,
  TerminalSquare,
} from "lucide-react";
import {
  BUNDLE_TARGETS,
  COMPARISON_ROWS,
  PILLARS,
  PLUGINS,
  type PluginItem,
} from "../data/forgeData";

interface FeaturesAndPluginsProps {
  onNavigate: (hash: string) => void;
}

const PILLAR_ICONS = [Layers, TerminalSquare, ShieldCheck, FlaskConical, Package, Cpu];
const PLUGIN_CATEGORIES: Array<"All" | PluginItem["category"]> = [
  "All",
  "System",
  "Storage",
  "Network & Shell",
  "Distribution",
];

export function FeaturesAndPlugins({ onNavigate }: FeaturesAndPluginsProps) {
  const [selectedCategory, setSelectedCategory] = useState<"All" | PluginItem["category"]>("All");
  const [showAllPlugins, setShowAllPlugins] = useState(false);

  const visiblePlugins =
    selectedCategory === "All"
      ? PLUGINS
      : PLUGINS.filter((p) => p.category === selectedCategory);

  return (
    <>
      <section className="section section-bordered">
        <div className="container">
          <div className="section-header">
            <h2 className="section-title">Built for serious desktop software</h2>
            <p className="section-desc">
              One deep Rust core shared across both runtimes, with strict capability permissions,
              headless testing, and native OS packaging built in.
            </p>
          </div>

          <div className="pillars-grid">
            {PILLARS.map((pillar, idx) => {
              const Icon = PILLAR_ICONS[idx % PILLAR_ICONS.length];
              return (
                <article key={pillar.title} className="pillar-card">
                  <div>
                    <div className="pillar-icon">
                      <Icon size={18} />
                    </div>
                    <h3 className="pillar-title">{pillar.title}</h3>
                    <p className="pillar-desc">{pillar.description}</p>
                  </div>
                  <button
                    type="button"
                    className="pillar-link"
                    onClick={() => onNavigate(`#/docs/${pillar.docSlug}`)}
                  >
                    Read guide
                  </button>
                </article>
              );
            })}
          </div>
        </div>
      </section>

      <section id="plugins" className="section section-bordered">
        <div className="container">
          <div className="section-header">
            <h2 className="section-title">{PLUGINS.length} Native Desktop Plugins</h2>
            <p className="section-desc">
              Enable what your app needs from <code>forge::plugins</code>. Every plugin goes through
              the same permission choke point and sandbox invariants on Linux, Windows, and macOS.
            </p>
          </div>

          <div className="filter-row" role="group" aria-label="Filter plugins by category">
            {PLUGIN_CATEGORIES.map((category) => (
              <button
                key={category}
                type="button"
                className="filter-pill"
                aria-pressed={selectedCategory === category}
                onClick={() => setSelectedCategory(category)}
              >
                {category}
              </button>
            ))}
          </div>

          {/* Phones start with a short list; wider screens always show every plugin. */}
          <div
            className="plugins-grid"
            data-collapsed={selectedCategory === "All" && !showAllPlugins}
          >
            {visiblePlugins.map((plugin) => (
              <div key={plugin.module} className="plugin-card">
                <div className="plugin-top">
                  <span className="plugin-name">{plugin.name}</span>
                  <code className="plugin-module">{plugin.module}</code>
                </div>
                <p className="plugin-desc">{plugin.description}</p>
              </div>
            ))}
          </div>

          {selectedCategory === "All" && !showAllPlugins && (
            <button
              type="button"
              className="btn-secondary plugins-more"
              onClick={() => setShowAllPlugins(true)}
            >
              Show all {PLUGINS.length} plugins
            </button>
          )}
        </div>
      </section>

      <section className="section section-bordered">
        <div className="container">
          <div className="section-header">
            <h2 className="section-title">How FORGE compares &amp; ships</h2>
            <p className="section-desc">
              Keep the small binary footprint of System WebView when you want it, or switch to
              Chromium 158 when pixel-identical rendering matters—without rewriting your app.
            </p>
          </div>

          <div className="table-wrap">
            <table className="compare-table">
              <thead>
                <tr>
                  <th>Dimension</th>
                  <th>FORGE (webview)</th>
                  <th>FORGE (cef)</th>
                  <th>Tauri v2</th>
                  <th>Electron</th>
                </tr>
              </thead>
              <tbody>
                {COMPARISON_ROWS.map((row) => (
                  <tr key={row.dimension}>
                    <td>{row.dimension}</td>
                    <td className="compare-highlight" data-label="FORGE (webview)">{row.forgeWebview}</td>
                    <td className="compare-highlight" data-label="FORGE (cef)">{row.forgeCef}</td>
                    <td data-label="Tauri v2">{row.tauri}</td>
                    <td data-label="Electron">{row.electron}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>

          <div className="bundle-grid">
            {BUNDLE_TARGETS.map((target) => (
              <div key={target.os} className="bundle-card">
                <div className="bundle-os">{target.os}</div>
                <div className="bundle-tags">
                  {target.formats.map((format) => (
                    <span key={format} className="bundle-tag">
                      {format}
                    </span>
                  ))}
                </div>
              </div>
            ))}
          </div>
        </div>
      </section>
    </>
  );
}
