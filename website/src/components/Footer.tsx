import { CRATES_URL, FORGE_VERSION, GITHUB_URL } from "../data/forgeData";
import { ForgeMark } from "./Navbar";

interface FooterProps {
  onNavigate: (hash: string) => void;
}

export function Footer({ onNavigate }: FooterProps) {
  return (
    <footer className="footer">
      <div className="container footer-inner">
        <div style={{ display: "flex", alignItems: "center", gap: 10 }}>
          <ForgeMark size={22} />
          <span>FORGE v{FORGE_VERSION} · Dual-licensed MIT OR Apache-2.0</span>
        </div>

        <div className="footer-links">
          <button
            type="button"
            className="footer-link-btn"
            onClick={() => onNavigate("#/docs/getting-started")}
          >
            Documentation
          </button>
          <button
            type="button"
            className="footer-link-btn"
            onClick={() => onNavigate("#/docs/security")}
          >
            Security
          </button>
          <button
            type="button"
            className="footer-link-btn"
            onClick={() => onNavigate("#/releases")}
          >
            Releases
          </button>
          <a href={CRATES_URL} target="_blank" rel="noreferrer">
            crates.io
          </a>
          <a href={GITHUB_URL} target="_blank" rel="noreferrer">
            GitHub
          </a>
        </div>
      </div>
    </footer>
  );
}
