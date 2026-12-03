import { useState } from "react";
import { Github, Menu, Moon, Search, Sun, X } from "lucide-react";
import { FORGE_VERSION, GITHUB_URL } from "../data/forgeData";

interface NavbarProps {
  activeRoute: "home" | "docs" | "releases";
  theme: "dark" | "light";
  onToggleTheme: () => void;
  onNavigate: (hash: string) => void;
  onOpenSearch: () => void;
}

export function ForgeMark({ size = 26 }: { size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 64 64" fill="none" aria-hidden="true">
      <rect width="64" height="64" rx="14" fill="var(--bg-elevated)" stroke="var(--border-strong)" strokeWidth="2" />
      <path d="M12 18h40l-6 10H18l-6-10Z" fill="var(--accent-forge)" />
      <path d="M22 30h24l-5 9H22v-9Z" fill="var(--accent-webview)" />
      <path d="M22 41h13v11H22V41Z" fill="var(--text-primary)" />
    </svg>
  );
}

export function Navbar({
  activeRoute,
  theme,
  onToggleTheme,
  onNavigate,
  onOpenSearch,
}: NavbarProps) {
  const [mobileOpen, setMobileOpen] = useState(false);

  const go = (hash: string) => {
    setMobileOpen(false);
    onNavigate(hash);
  };

  return (
    <header className="navbar">
      <div className="container navbar-inner">
        <div className="nav-left">
          <button type="button" className="brand-btn" onClick={() => go("#/")}>
            <ForgeMark size={28} />
            <span>FORGE</span>
            <span className="brand-version">v{FORGE_VERSION}</span>
          </button>

          <nav className="nav-links" aria-label="Primary navigation">
            <button
              type="button"
              className="nav-link"
              aria-current={activeRoute === "docs" ? "page" : undefined}
              onClick={() => go("#/docs/getting-started")}
            >
              Docs
            </button>
            <button
              type="button"
              className="nav-link"
              onClick={() => go("#/plugins")}
            >
              Plugins
            </button>
            <button
              type="button"
              className="nav-link"
              onClick={() => go("#/benchmarks")}
            >
              Benchmarks
            </button>
            <button
              type="button"
              className="nav-link"
              aria-current={activeRoute === "releases" ? "page" : undefined}
              onClick={() => go("#/releases")}
            >
              Releases
            </button>
          </nav>
        </div>

        <div className="nav-right">
          <button
            type="button"
            className="search-trigger"
            onClick={onOpenSearch}
            aria-label="Search documentation"
          >
            <span className="search-trigger-left">
              <Search size={15} />
              <span>Search docs</span>
            </span>
            <kbd className="kbd-badge">Ctrl K</kbd>
          </button>

          <a
            className="icon-btn"
            href={GITHUB_URL}
            target="_blank"
            rel="noreferrer"
            aria-label="FORGE on GitHub"
          >
            <Github size={18} />
          </a>

          <button
            type="button"
            className="icon-btn"
            onClick={onToggleTheme}
            aria-label={theme === "dark" ? "Switch to light mode" : "Switch to dark mode"}
          >
            {theme === "dark" ? <Sun size={18} /> : <Moon size={18} />}
          </button>

          <button
            type="button"
            className="icon-btn mobile-menu-btn"
            onClick={() => setMobileOpen((prev) => !prev)}
            aria-label="Toggle menu"
          >
            {mobileOpen ? <X size={18} /> : <Menu size={18} />}
          </button>
        </div>
      </div>

      <div className="mobile-nav" data-open={mobileOpen}>
        <button type="button" className="nav-link" onClick={() => go("#/docs/getting-started")}>
          Docs
        </button>
        <button type="button" className="nav-link" onClick={() => go("#/plugins")}>
          Plugins
        </button>
        <button type="button" className="nav-link" onClick={() => go("#/benchmarks")}>
          Benchmarks
        </button>
        <button type="button" className="nav-link" onClick={() => go("#/releases")}>
          Releases
        </button>
        <button
          type="button"
          className="nav-link"
          onClick={() => {
            setMobileOpen(false);
            onOpenSearch();
          }}
        >
          Search docs (Ctrl K)
        </button>
      </div>
    </header>
  );
}
