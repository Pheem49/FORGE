import { useEffect, useRef, useState } from "react";
import { Search, X } from "lucide-react";
import { searchDocs } from "../data/docsLoader";

interface SearchModalProps {
  open: boolean;
  onClose: () => void;
  onSelect: (slug: string) => void;
}

export function SearchModal({ open, onClose, onSelect }: SearchModalProps) {
  const [query, setQuery] = useState("");
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (open) {
      setQuery("");
      setTimeout(() => inputRef.current?.focus(), 10);
    }
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [open, onClose]);

  if (!open) return null;

  const results = searchDocs(query);

  return (
    <div
      className="modal-backdrop"
      role="dialog"
      aria-modal="true"
      aria-label="Search FORGE documentation"
      onClick={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div className="search-modal">
        <div className="search-input-row">
          <Search size={18} style={{ color: "var(--text-muted)" }} />
          <input
            ref={inputRef}
            type="search"
            className="search-input"
            placeholder="Search guides, plugins, forge.toml, CEF, permissions..."
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
          <button type="button" className="icon-btn" onClick={onClose} aria-label="Close search">
            <X size={16} />
          </button>
        </div>

        <div className="search-results">
          {results.length === 0 ? (
            <div className="search-empty">No matching documentation pages for "{query}".</div>
          ) : (
            results.map((doc) => (
              <button
                key={doc.slug}
                type="button"
                className="search-result-item"
                onClick={() => {
                  onSelect(doc.slug);
                  onClose();
                }}
              >
                <div className="search-result-top">
                  <span className="search-result-title">{doc.title}</span>
                  <span className="search-result-cat">{doc.category}</span>
                </div>
                <div className="search-result-excerpt">{doc.excerpt}</div>
              </button>
            ))
          )}
        </div>
      </div>
    </div>
  );
}
