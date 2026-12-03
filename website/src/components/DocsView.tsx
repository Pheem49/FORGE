import { useMemo, type MouseEvent } from "react";
import { Marked } from "marked";
import {
  ALL_DOCS,
  DOC_CATEGORIES,
  RELEASE_NOTES_DOC,
  getDocBySlug,
} from "../data/docsLoader";
import { highlightCode } from "../utils/highlight";

interface DocsViewProps {
  slug: string;
  onNavigate: (hash: string) => void;
}

const docsMarkdown = new Marked({
  gfm: true,
  breaks: false,
  renderer: {
    code({ text, lang }) {
      const label = (lang ?? "").trim().split(/\s+/)[0] || "text";
      const highlighted = highlightCode(text, label);
      return `<div class="doc-code-block"><div class="doc-code-header"><span class="doc-code-lang">${label}</span><button type="button" class="doc-code-copy">Copy</button></div><pre><code class="hljs language-${label}">${highlighted}</code></pre></div>`;
    },
  },
});

export function DocsView({ slug, onNavigate }: DocsViewProps) {
  const currentDoc = getDocBySlug(slug) ?? ALL_DOCS[0];

  const html = useMemo(() => {
    return docsMarkdown.parse(currentDoc.content, { async: false }) as string;
  }, [currentDoc.content]);

  const orderedDocs = useMemo(() => [...ALL_DOCS, RELEASE_NOTES_DOC], []);
  const currentIndex = orderedDocs.findIndex((d) => d.slug === currentDoc.slug);
  const prevDoc = currentIndex > 0 ? orderedDocs[currentIndex - 1] : null;
  const nextDoc =
    currentIndex >= 0 && currentIndex < orderedDocs.length - 1
      ? orderedDocs[currentIndex + 1]
      : null;

  const handleProseClick = (event: MouseEvent<HTMLDivElement>) => {
    const target = event.target as HTMLElement;

    const copyBtn = target.closest(".doc-code-copy") as HTMLButtonElement | null;
    if (copyBtn) {
      const codeEl = copyBtn.closest(".doc-code-block")?.querySelector("pre code");
      const raw = codeEl?.textContent ?? "";
      navigator.clipboard?.writeText(raw).then(() => {
        copyBtn.textContent = "Copied";
        setTimeout(() => {
          copyBtn.textContent = "Copy";
        }, 1600);
      });
      return;
    }

    const anchor = target.closest("a");
    if (!anchor) return;
    const href = anchor.getAttribute("href");
    if (!href) return;

    if (href.endsWith(".md") && !href.startsWith("http")) {
      event.preventDefault();
      const targetSlug = href.split("/").pop()?.replace(/\.md$/, "") ?? "";
      if (targetSlug.toLowerCase() === "release_notes") {
        onNavigate("#/releases");
      } else if (getDocBySlug(targetSlug)) {
        onNavigate(`#/docs/${targetSlug}`);
      }
    }
  };

  return (
    <div className="container docs-layout">
      <aside className="docs-sidebar" aria-label="Documentation navigation">
        {DOC_CATEGORIES.map((category) => {
          const items = ALL_DOCS.filter((doc) => doc.category === category);
          if (items.length === 0) return null;
          return (
            <div key={category} className="docs-cat-group">
              <div className="docs-cat-title">{category}</div>
              <ul className="docs-nav-list">
                {items.map((doc) => (
                  <li key={doc.slug}>
                    <button
                      type="button"
                      className="docs-nav-btn"
                      aria-current={doc.slug === currentDoc.slug ? "page" : undefined}
                      onClick={() => onNavigate(`#/docs/${doc.slug}`)}
                    >
                      {doc.title}
                    </button>
                  </li>
                ))}
              </ul>
            </div>
          );
        })}

        <div className="docs-cat-group">
          <div className="docs-cat-title">Changelog</div>
          <ul className="docs-nav-list">
            <li>
              <button
                type="button"
                className="docs-nav-btn"
                aria-current={currentDoc.slug === "releases" ? "page" : undefined}
                onClick={() => onNavigate("#/releases")}
              >
                Release Notes
              </button>
            </li>
          </ul>
        </div>
      </aside>

      <article className="docs-article">
        <select
          className="docs-mobile-select"
          aria-label="Select documentation page"
          value={currentDoc.slug}
          onChange={(e) => {
            const val = e.target.value;
            onNavigate(val === "releases" ? "#/releases" : `#/docs/${val}`);
          }}
        >
          {orderedDocs.map((doc) => (
            <option key={doc.slug} value={doc.slug}>
              {doc.category} — {doc.title}
            </option>
          ))}
        </select>

        <div className="docs-article-meta">
          {currentDoc.category} / {currentDoc.slug === "releases" ? "RELEASE_NOTES.md" : `docs/${currentDoc.slug}.md`}
        </div>

        <div
          className="prose"
          onClick={handleProseClick}
          dangerouslySetInnerHTML={{ __html: html }}
        />

        <nav className="docs-pager" aria-label="Documentation pagination">
          {prevDoc ? (
            <button
              type="button"
              className="pager-btn"
              onClick={() =>
                onNavigate(prevDoc.slug === "releases" ? "#/releases" : `#/docs/${prevDoc.slug}`)
              }
            >
              <span className="pager-label">Previous</span>
              <span className="pager-title">{prevDoc.title}</span>
            </button>
          ) : (
            <span />
          )}

          {nextDoc ? (
            <button
              type="button"
              className="pager-btn"
              style={{ textAlign: "right" }}
              onClick={() =>
                onNavigate(nextDoc.slug === "releases" ? "#/releases" : `#/docs/${nextDoc.slug}`)
              }
            >
              <span className="pager-label">Next</span>
              <span className="pager-title">{nextDoc.title}</span>
            </button>
          ) : (
            <span />
          )}
        </nav>
      </article>
    </div>
  );
}
