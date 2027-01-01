import cargoTomlRaw from "@repo/Cargo.toml?raw";

export interface InstallTab {
  id: string;
  label: string;
  note: string;
  command: string;
}

export interface RuntimeProfile {
  id: "webview" | "cef";
  label: string;
  flag: string;
  engine: string;
  rendering: string;
  bundleSize: string;
  idealFor: string;
  command: string;
  buildCommand: string;
  highlights: string[];
}

export interface CodeTab {
  id: string;
  filename: string;
  language: string;
  caption: string;
  code: string;
}

export interface BenchmarkMetric {
  label: string;
  value: string;
  detail: string;
  barPercent: number;
}

export interface PluginItem {
  name: string;
  module: string;
  category: "System" | "Storage" | "Network & Shell" | "Distribution";
  description: string;
}

function readWorkspacePackageField(toml: string, key: string, fallback: string): string {
  const sectionMatch = toml.match(/\[workspace\.package\]([\s\S]*?)(?=\n\[|$)/);
  const block = sectionMatch ? sectionMatch[1] : toml;
  const fieldMatch = block.match(new RegExp(`^\\s*${key}\\s*=\\s*"([^"]+)"`, "m"));
  return fieldMatch ? fieldMatch[1].trim() : fallback;
}

export const FORGE_VERSION = readWorkspacePackageField(cargoTomlRaw, "version", "1.0.0");
export const FORGE_MSRV = `${readWorkspacePackageField(cargoTomlRaw, "rust-version", "1.92")}+`;
export const GITHUB_URL = "https://github.com/Entropy-Worlds/FORGE";
export const CRATES_URL = "https://crates.io/crates/forge-app";
export const CRATES_CLI_URL = "https://crates.io/crates/forge-app-cli";

export const INSTALL_TABS: InstallTab[] = [
  {
    id: "cargo",
    label: "Cargo (crates.io)",
    note: `Recommended — installs the forge CLI into ~/.cargo/bin (requires Rust ${FORGE_MSRV}).`,
    command: "cargo install forge-app-cli\nforge doctor",
  },
  {
    id: "scaffold",
    label: "Create Project",
    note: "Scaffold a new app with vanilla, react, vue, or svelte and launch live dev mode.",
    command:
      "forge new my-app --template react\ncd my-app && npm install\nforge dev --runtime webview",
  },
  {
    id: "linux",
    label: "Linux Prerequisites",
    note: "Ubuntu / Debian / Pop!_OS system packages for WebKitGTK, tray, and bundling.",
    command:
      "sudo apt update && sudo apt install -y \\\n  libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev \\\n  build-essential pkg-config patchelf",
  },
  {
    id: "macos",
    label: "macOS",
    note: "Install Xcode Command Line Tools, then install forge-app-cli.",
    command: "xcode-select --install\ncargo install forge-app-cli",
  },
  {
    id: "windows",
    label: "Windows",
    note: "WebView2 ships with Windows 10/11. Install Visual Studio C++ Build Tools, then:",
    command: "cargo install forge-app-cli\nforge doctor",
  },
  {
    id: "github",
    label: "GitHub (main)",
    note: "Install the latest development build directly from the GitHub repository.",
    command: "cargo install --git https://github.com/Entropy-Worlds/FORGE forge-app-cli",
  },
];

export const RUNTIME_PROFILES: Record<"webview" | "cef", RuntimeProfile> = {
  webview: {
    id: "webview",
    label: "System WebView",
    flag: "--runtime webview",
    engine: "WebKitGTK · WebView2 · WKWebView (WRY + TAO)",
    rendering: "Native OS WebView",
    bundleSize: "~2–6 MB standalone / .deb / NSIS / .msi",
    idealFor: "Ultra-small utilities, fast native startup, minimal disk footprint.",
    command: "forge dev --runtime webview",
    buildCommand: "forge build --runtime webview --format all",
    highlights: [
      "Zero Chromium download required",
      "Same Rust handlers, plugins, and [permissions]",
      "Unified [data-forge-drag-region] & native tray/menus",
    ],
  },
  cef: {
    id: "cef",
    label: "Chromium 158 (CEF)",
    flag: "--runtime cef",
    engine: "Embedded Chromium 158 (CEF Views API)",
    rendering: "Identical Blink + V8 on Linux, Windows & macOS",
    bundleSize: "Self-contained Chromium bundle / AppImage",
    idealFor: "Pixel-identical rendering, modern WebGPU/WebCodecs, zero OS WebView quirks.",
    command: "forge dev --runtime cef",
    buildCommand: "forge build --runtime cef --format all",
    highlights: [
      "Auto-provisioned & cached in ~/.cache/forge/cef",
      "Zero application code changes when switching from webview",
      "Full desktop parity: Tray, Menus, Shortcuts, File Drop, Range streaming",
    ],
  },
};

export const CODE_TABS: CodeTab[] = [
  {
    id: "main.rs",
    filename: "src/main.rs",
    language: "rust",
    caption: "Plain async fn handlers with zero proc-macros and sealed FromContext extractors.",
    code: `use forge::{App, ForgeError, State};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
struct GreetReq { name: String }

#[derive(Serialize)]
struct GreetRes { message: String }

async fn greet(req: GreetReq) -> Result<GreetRes, ForgeError> {
    Ok(GreetRes {
        message: format!("Hello, {}!", req.name),
    })
}

fn main() -> forge::Result<()> {
    App::new()
        .command("greet", greet)
        .run()
}`,
  },
  {
    id: "forge.toml",
    filename: "forge.toml",
    language: "toml",
    caption: "One shared manifest schema for app config, windows, tray, bundling, and deny-by-default permissions.",
    code: `[app]
name = "my-app"
identifier = "dev.forge.myapp"

[windows.main]
title = "My FORGE App"
width = 1120
height = 760
on_close = "close"

[permissions]
mode = "enforce"
allow = ["greet", "window.*", "event.*"]`,
  },
  {
    id: "App.tsx",
    filename: "src-ui/App.tsx",
    language: "typescript",
    caption: "Generated .d.ts interfaces and ForgeStreamTypes via `forge bindings`.",
    code: `// Typed JSON IPC over Same-Origin forge://localhost
const res = await window.forge.invoke<{ message: string }>(
  "greet",
  { name: "Pheem" }
);

// Ordered streaming IPC (Channel<T>)
const stream = window.forge.stream("shell.stream", {
  program: "git",
  args: ["status", "--short"],
});
stream.onChunk((line) => console.log(line));`,
  },
];

// Real-window results from docs/benchmarks.md; bars are relative to the faster runtime.
export const BENCHMARKS: BenchmarkMetric[] = [
  {
    label: "JSON calls · WebView",
    value: "11,494 calls/s",
    detail: "50 in flight · 0.25 ms per call one at a time (p50)",
    barPercent: 100,
  },
  {
    label: "JSON calls · CEF",
    value: "1,641 calls/s",
    detail: "50 in flight · 0.79 ms per call one at a time (p50)",
    barPercent: 14,
  },
  {
    label: "Streaming · WebView",
    value: "30,488 chunks/s",
    detail: "10,000 ordered Channel<T> chunks · 1 MiB binary round trip in 9.8 ms",
    barPercent: 100,
  },
  {
    label: "Streaming · CEF",
    value: "17,816 chunks/s",
    detail: "10,000 ordered Channel<T> chunks · 1 MiB binary round trip in 8.7 ms",
    barPercent: 58,
  },
];

export const PILLARS = [
  {
    title: "Dual Desktop Runtimes",
    description:
      "Switch between OS System WebView (WRY) and embedded Chromium 158 (CEF Views API) via a single CLI flag with zero code changes.",
    docSlug: "cef",
  },
  {
    title: "Zero Proc-Macros & Typed IPC",
    description:
      "Write standard async fn handlers with State<T>, Meta<T>, RawBytes, and Channel<T>. Generate TypeScript interfaces via forge bindings.",
    docSlug: "typed-bindings",
  },
  {
    title: "Safe by Default",
    description:
      "Deny-by-default [permissions] enforcement, Same-Origin forge://localhost, 256-bit X-Forge-Token CSRF defense, and symlink-safe sandboxing.",
    docSlug: "security",
  },
  {
    title: "Sub-ms Headless & 3-OS Smoke Testing",
    description:
      "Test Rust commands, permissions, and events without a window in 0.68 ms per boot with App::headless(), and verify real native windows across Linux, Windows, and macOS CI.",
    docSlug: "testing",
  },
  {
    title: "Cross-OS Bundler & Signed Updater",
    description:
      "Package .deb, .AppImage, .tar.gz, NSIS .exe, WiX v4 .msi, .app, .dmg, and macOS --universal binaries with Ed25519 signed OTA updates.",
    docSlug: "bundling",
  },
  {
    title: "Full Desktop UX Parity",
    description:
      "Multi-window lifecycle, on_close interception, dark/light theme events, native context menus, system tray, file drop, and single-instance lock.",
    docSlug: "desktop-polish",
  },
];

// The first six are what phones show before "Show all".
export const PLUGINS: PluginItem[] = [
  {
    name: "SQLite",
    module: "SqlitePlugin",
    category: "Storage",
    description: "Sandboxed local database with migrations, full-text search, and vector search.",
  },
  {
    name: "OS Keychain Vault",
    module: "VaultPlugin",
    category: "Storage",
    description: "Store secrets securely in macOS Keychain, Windows Credential Manager, or Secret Service.",
  },
  {
    name: "HTTP Client",
    module: "HttpPlugin",
    category: "Network & Shell",
    description: "Allow-listed, CORS-free HTTP requests with SSRF redirect protection.",
  },
  {
    name: "Managed Sidecars",
    module: "SidecarPlugin",
    category: "Network & Shell",
    description: "Run local servers such as llama-server or Ollama with health checks and clean shutdown.",
  },
  {
    name: "Auto-Updater",
    module: "UpdaterPlugin",
    category: "Distribution",
    description: "Ed25519 signature-verified OTA updates using latest.json manifests.",
  },
  {
    name: "Dialog",
    module: "DialogPlugin",
    category: "System",
    description: "Native OS file open, save, folder picker, and message dialogs.",
  },
  {
    name: "Clipboard",
    module: "ClipboardPlugin",
    category: "System",
    description: "Cross-platform text clipboard read and write.",
  },
  {
    name: "Notification",
    module: "NotificationPlugin",
    category: "System",
    description: "Native desktop notifications across Linux, Windows, and macOS.",
  },
  {
    name: "Global Shortcuts",
    module: "GlobalShortcutPlugin",
    category: "System",
    description: "Register system-wide hotkeys that trigger Rust or JS events.",
  },
  {
    name: "Autostart",
    module: "AutostartPlugin",
    category: "System",
    description: "Zero-extra-dependency launch-at-login registration.",
  },
  {
    name: "Opener",
    module: "OpenerPlugin",
    category: "System",
    description: "Safe external URL and file opening with scheme checks.",
  },
  {
    name: "Deep Links",
    module: "DeepLinkPlugin",
    category: "System",
    description: "Handle custom URI schemes like myapp:// across platforms.",
  },
  {
    name: "App Filesystem",
    module: "AppFsPlugin",
    category: "Storage",
    description: "Canonical symlink-safe sandboxed text and binary app storage.",
  },
  {
    name: "KV Store",
    module: "StorePlugin",
    category: "Storage",
    description: "Atomic JSON key-value persistence with zero extra dependencies.",
  },
  {
    name: "Rolling Logger",
    module: "LogPlugin",
    category: "Storage",
    description: "Structured rolling file logs and crash report capture.",
  },
  {
    name: "Shell Commands",
    module: "ShellPlugin",
    category: "Network & Shell",
    description: "Allow-listed subprocess execution with execute, spawn, and live stdout/stderr streaming.",
  },
];

export const COMPARISON_ROWS = [
  {
    dimension: "Rendering Engine",
    forgeWebview: "OS WebView (WRY)",
    forgeCef: "Chromium 158 (CEF Views)",
    tauri: "OS WebView",
    electron: "Embedded Chromium",
  },
  {
    dimension: "Switch Runtime Without Code Changes",
    forgeWebview: "Yes (--runtime cef)",
    forgeCef: "Yes (--runtime webview)",
    tauri: "No",
    electron: "No",
  },
  {
    dimension: "Backend Language",
    forgeWebview: "Rust (zero proc-macros)",
    forgeCef: "Rust (zero proc-macros)",
    tauri: "Rust (proc-macros)",
    electron: "Node.js / JS",
  },
  {
    dimension: "Typical Bundle Size",
    forgeWebview: "~2–6 MB",
    forgeCef: "Self-contained Chromium",
    tauri: "~2–6 MB",
    electron: "~80–150 MB+",
  },
  {
    dimension: "Sub-ms Headless Testing",
    forgeWebview: "Built-in (0.68 ms/boot)",
    forgeCef: "Built-in (0.68 ms/boot)",
    tauri: "Partial / WebDriver",
    electron: "External (Playwright)",
  },
  {
    dimension: "Default Security Posture",
    forgeWebview: "Deny-by-default + CSRF token",
    forgeCef: "Deny-by-default + CSRF token",
    tauri: "Capabilities",
    electron: "Opt-in (contextIsolation)",
  },
];

export const BUNDLE_TARGETS = [
  { os: "Linux", formats: [".deb", ".AppImage", ".tar.gz", "SHA256SUMS"] },
  { os: "Windows", formats: ["NSIS .exe", "WiX v4 .msi", ".zip", "Authenticode Signing"] },
  { os: "macOS", formats: [".app", ".dmg", "--universal fat binary", "Notarization"] },
];
