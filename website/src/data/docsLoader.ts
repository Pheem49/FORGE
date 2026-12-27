import releaseNotesRaw from "@repo/RELEASE_NOTES.md?raw";

const docModules = import.meta.glob("@repo/docs/*.md", {
  query: "?raw",
  import: "default",
  eager: true,
}) as Record<string, string>;

export interface DocPage {
  slug: string;
  title: string;
  category: string;
  order: number;
  content: string;
  excerpt: string;
}

const DOC_META: Record<string, { title: string; category: string; order: number }> = {
  "getting-started": { title: "Installation & Quick Start", category: "Getting Started", order: 0 },
  architecture: { title: "Architecture Guide", category: "Getting Started", order: 1 },
  "forge-toml": { title: "forge.toml Reference", category: "Getting Started", order: 2 },
  "dev-workflow": { title: "Live Dev & Rust Auto-Rebuild", category: "Getting Started", order: 3 },
  "migration-guide": { title: "Migration (Tauri / Electron)", category: "Getting Started", order: 4 },
  doctor: { title: "forge doctor", category: "Getting Started", order: 5 },
  "stability-policy": { title: "1.0 Stability Policy", category: "Getting Started", order: 6 },

  cef: { title: "Chromium (CEF) Runtime", category: "Runtimes & Desktop UI", order: 10 },
  "hybrid-runtime": { title: "Per-OS Hybrid Runtime", category: "Runtimes & Desktop UI", order: 10.5 },
  windows: { title: "Multi-Window & Lifecycle", category: "Runtimes & Desktop UI", order: 11 },
  "desktop-polish": { title: "Theme, Context Menu & Screen", category: "Runtimes & Desktop UI", order: 12 },
  "tray-and-menu": { title: "System Tray & Menus", category: "Runtimes & Desktop UI", order: 13 },
  "file-drop": { title: "Native File Drop", category: "Runtimes & Desktop UI", order: 14 },
  "window-state": { title: "Window State Persistence", category: "Runtimes & Desktop UI", order: 15 },
  "single-instance": { title: "Single-Instance Lock", category: "Runtimes & Desktop UI", order: 16 },

  "typed-bindings": { title: "Typed TS Bindings", category: "IPC & Plugins", order: 20 },
  "js-api": { title: "forge-app-api JS/TS SDK", category: "IPC & Plugins", order: 21 },
  "local-assets": { title: "Local File Streaming (convertFileSrc)", category: "IPC & Plugins", order: 22 },
  "binary-ipc": { title: "Raw Binary IPC", category: "IPC & Plugins", order: 23 },
  "streaming-ipc": { title: "Streaming IPC (Channel<T>)", category: "IPC & Plugins", order: 24 },
  plugins: { title: "Native Plugins", category: "IPC & Plugins", order: 25 },
  sqlite: { title: "SQLite, FTS5 & Vector Search", category: "IPC & Plugins", order: 25.5 },
  "local-ai-apps": { title: "Local-First & AI Desktop Apps", category: "IPC & Plugins", order: 25.8 },
  "store-autostart-http": { title: "Store, Autostart & HTTP", category: "IPC & Plugins", order: 26 },
  "vault-and-shell": { title: "Vault & Sidecar Shell", category: "IPC & Plugins", order: 27 },
  "lifecycle-and-logging": { title: "Lifecycle, Logging & Range Assets", category: "IPC & Plugins", order: 28 },

  permissions: { title: "Capability Permissions", category: "Security & Testing", order: 30 },
  "zero-config-security": { title: "Zero-Config-Hell Security & Presets", category: "Security & Testing", order: 30.5 },
  security: { title: "Security Threat Model", category: "Security & Testing", order: 31 },
  testing: { title: "Headless & Smoke Testing", category: "Security & Testing", order: 32 },
  "ai-native-testing": { title: "Axum Router & AI-Native Testing", category: "Security & Testing", order: 32.5 },
  benchmarks: { title: "Benchmarks & Comparison", category: "Security & Testing", order: 33 },

  bundling: { title: "Cross-OS Bundling", category: "Distribution", order: 40 },
  "cross-os-verification": { title: "Cross-OS Verification, MSI & Universal", category: "Distribution", order: 41 },
  "signing-and-updater": { title: "Code Signing & Auto-Updater", category: "Distribution", order: 42 },
  releasing: { title: "Releasing", category: "Distribution", order: 43 },
};

function extractTitle(raw: string, fallback: string): string {
  const match = raw.match(/^#\s+(.+)$/m);
  return match ? match[1].replace(/`/g, "").trim() : fallback;
}

function extractExcerpt(raw: string): string {
  const lines = raw
    .split("\n")
    .map((line) => line.trim())
    .filter(
      (line) =>
        line.length > 0 &&
        !line.startsWith("#") &&
        !line.startsWith("---") &&
        !line.startsWith("|") &&
        !line.startsWith("```")
    );
  const plain = (lines[0] ?? "")
    .replace(/\[([^\]]+)\]\([^)]+\)/g, "$1")
    .replace(/[*_`]/g, "");
  return plain.length > 150 ? `${plain.slice(0, 147)}...` : plain;
}

export const ALL_DOCS: DocPage[] = Object.entries(docModules)
  .map(([filePath, content]) => {
    const filename = filePath.split("/").pop() ?? "";
    const slug = filename.replace(/\.md$/, "");
    const meta = DOC_META[slug];
    return {
      slug,
      title: meta?.title ?? extractTitle(content, slug),
      category: meta?.category ?? "Reference",
      order: meta?.order ?? 99,
      content,
      excerpt: extractExcerpt(content),
    };
  })
  .sort((a, b) => a.order - b.order || a.title.localeCompare(b.title));

export const RELEASE_NOTES_DOC: DocPage = {
  slug: "releases",
  title: "Release Notes",
  category: "Distribution",
  order: 100,
  content: releaseNotesRaw,
  excerpt: "Version history from v0.1.0 MVP through v1.3.0.",
};

export const DOC_CATEGORIES = [
  "Getting Started",
  "Runtimes & Desktop UI",
  "IPC & Plugins",
  "Security & Testing",
  "Distribution",
];

export function getDocBySlug(slug: string): DocPage | undefined {
  if (slug === "releases") return RELEASE_NOTES_DOC;
  return ALL_DOCS.find((doc) => doc.slug === slug);
}

export function searchDocs(query: string): DocPage[] {
  const q = query.trim().toLowerCase();
  const pool = [...ALL_DOCS, RELEASE_NOTES_DOC];
  if (!q) return pool.slice(0, 8);
  return pool
    .map((doc) => ({ doc, score: searchScore(doc, q) }))
    .filter(({ score }) => score > 0)
    .sort((a, b) => b.score - a.score)
    .slice(0, 10)
    .map(({ doc }) => doc);
}

/** Ranks title matches first, then category, then how often the text mentions the query. */
function searchScore(doc: DocPage, q: string): number {
  const title = doc.title.toLowerCase();
  const mentions = doc.content.toLowerCase().split(q).length - 1;
  return (
    (title.startsWith(q) ? 2000 : title.includes(q) || doc.slug.includes(q) ? 1000 : 0) +
    (doc.category.toLowerCase().includes(q) ? 100 : 0) +
    Math.min(mentions, 99)
  );
}
