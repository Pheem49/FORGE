use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub use crate::cef_sandbox::{
    CefSandboxDecision, CefSandboxStatus, decide_cef_sandbox, evaluate_linux_sandbox_probe,
    probe_os_cef_sandbox,
};
use crate::error::{Error, Result};
pub use crate::kernel::permissions::{
    PermissionAudit, PermissionDecision, audit_permissions, explain_permissions,
};

/// Desktop rendering engine selected for the application.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum RuntimeKind {
    #[default]
    #[serde(alias = "wry")]
    Webview,
    #[serde(alias = "chromium")]
    Cef,
}

impl RuntimeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Webview => "webview",
            Self::Cef => "cef",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "webview" | "wry" => Some(Self::Webview),
            "cef" | "chromium" => Some(Self::Cef),
            _ => None,
        }
    }

    /// Resolves the concrete browser rendering engine used for this runtime on `os`
    /// (`"linux"`, `"windows"`, `"macos"`).
    pub fn engine_for_os(self, os: &str) -> RuntimeEngine {
        match self {
            Self::Cef => RuntimeEngine::Cef,
            Self::Webview => match os {
                "windows" => RuntimeEngine::WebView2,
                "macos" => RuntimeEngine::WkWebView,
                _ => RuntimeEngine::WebKitGtk,
            },
        }
    }

    /// Resolves the concrete browser rendering engine on the current host OS.
    pub fn engine_for_current_os(self) -> RuntimeEngine {
        self.engine_for_os(std::env::consts::OS)
    }
}

impl fmt::Display for RuntimeKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Concrete browser rendering engine executing the FORGE frontend UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RuntimeEngine {
    /// Microsoft Edge WebView2 (Chromium/Blink) on Windows.
    WebView2,
    /// Apple WKWebView (WebKit) on macOS.
    WkWebView,
    /// WebKitGTK (WebKit) on Linux.
    WebKitGtk,
    /// Bundled Chromium Embedded Framework (Blink/V8) on any desktop OS.
    Cef,
}

impl RuntimeEngine {
    /// Lowercase wire identifier exposed to JS (`window.forge.engine`) and CLI JSON output.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::WebView2 => "webview2",
            Self::WkWebView => "wkwebview",
            Self::WebKitGtk => "webkitgtk",
            Self::Cef => "cef",
        }
    }

    /// Human-readable display label (for `forge runtime`, `forge doctor`, and `forge build`).
    pub fn display_name(self) -> String {
        match self {
            Self::WebView2 => "Edge WebView2 (Chromium)".to_string(),
            Self::WkWebView => "Apple WKWebView (WebKit)".to_string(),
            Self::WebKitGtk => "WebKitGTK (WebKit)".to_string(),
            Self::Cef => format!("Chromium {CHROMIUM_MAJOR_VERSION} (CEF)"),
        }
    }

    /// Returns `true` when the active engine is Blink/Chromium-based (`WebView2` or `Cef`).
    pub fn is_chromium(self) -> bool {
        matches!(self, Self::WebView2 | Self::Cef)
    }
}

impl fmt::Display for RuntimeEngine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Provenance explaining why a particular [`RuntimeKind`] was selected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeSource {
    /// Explicitly forced via CLI `--runtime <webview|cef>`.
    CliFlag,
    /// Overridden via `FORGE_RUNTIME` environment variable.
    EnvVar,
    /// Selected by `[runtime].linux` in `forge.toml`.
    OsOverrideLinux,
    /// Selected by `[runtime].windows` in `forge.toml`.
    OsOverrideWindows,
    /// Selected by `[runtime].macos` in `forge.toml`.
    OsOverrideMacos,
    /// Fell back to `[runtime].default` in `forge.toml`.
    Default,
}

impl RuntimeSource {
    /// Human-readable source label (e.g., `"[runtime].linux"` or `"--runtime"`).
    pub fn label(self) -> &'static str {
        match self {
            Self::CliFlag => "--runtime",
            Self::EnvVar => "FORGE_RUNTIME",
            Self::OsOverrideLinux => "[runtime].linux",
            Self::OsOverrideWindows => "[runtime].windows",
            Self::OsOverrideMacos => "[runtime].macos",
            Self::Default => "[runtime].default",
        }
    }
}

/// Detailed runtime resolution outcome for a specific host OS.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeResolution {
    pub os: String,
    pub kind: RuntimeKind,
    pub engine: RuntimeEngine,
    pub is_chromium: bool,
    pub source: RuntimeSource,
}

/// One row of the declarative 3-OS runtime matrix (`linux`, `windows`, `macos`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeMatrixEntry {
    pub os: String,
    pub kind: RuntimeKind,
    pub engine: RuntimeEngine,
    pub is_chromium: bool,
    pub source: RuntimeSource,
    pub is_current_host: bool,
}

fn default_true() -> bool {
    true
}

fn default_entry_url() -> String {
    "/index.html".to_string()
}

/// Action taken when the user clicks a window's native close button (`[window].on_close`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum CloseBehavior {
    /// Destroys the window immediately (default desktop behavior).
    #[default]
    Close,
    /// Cancels destruction and hides the window instead (ideal for background tray apps).
    #[serde(alias = "hide_to_tray")]
    Hide,
    /// Cancels destruction and emits `window:close-requested` (`{ label }`) so UI/Rust can confirm and call `destroy()`.
    #[serde(alias = "emit_event", alias = "confirm")]
    Emit,
}

/// Active OS or window appearance theme (`"light"` or `"dark"`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Light,
    Dark,
}

/// Declarative window theme preference (`[window].theme`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemePreference {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemePreference {
    pub fn to_explicit_theme(self) -> Option<Theme> {
        match self {
            Self::System => None,
            Self::Light => Some(Theme::Light),
            Self::Dark => Some(Theme::Dark),
        }
    }
}

/// Connected physical display metadata returned by `screen.displays` / `screen.primary`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DisplayInfo {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale_factor: f64,
    pub is_primary: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppMetaConfig {
    pub name: String,
    pub version: String,
    pub description: Option<String>,
    pub identifier: String,
    pub assets: PathBuf,
    pub icon: Option<PathBuf>,
    pub single_instance: bool,
    #[serde(default = "default_true")]
    pub exit_on_last_window_close: bool,
    /// Custom URI schemes registered with the OS (`[app] schemes = ["myapp"]` -> `myapp://...`).
    pub schemes: Vec<String>,
    /// When `true`, unmatched non-asset GET/HEAD paths (e.g. `/settings/profile`) fall back to `/index.html`.
    pub spa_fallback: bool,
}

impl Default for AppMetaConfig {
    fn default() -> Self {
        Self {
            name: "forge-app".to_string(),
            version: "0.1.0".to_string(),
            description: None,
            identifier: "dev.forge.app".to_string(),
            assets: PathBuf::from("ui"),
            icon: None,
            single_instance: false,
            exit_on_last_window_close: true,
            schemes: Vec::new(),
            spa_fallback: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowConfig {
    #[serde(default = "default_entry_url")]
    pub url: String,
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub min_width: Option<u32>,
    pub min_height: Option<u32>,
    pub x: Option<i32>,
    pub y: Option<i32>,
    #[serde(default = "default_true")]
    pub resizable: bool,
    #[serde(default = "default_true")]
    pub decorations: bool,
    #[serde(default = "default_true")]
    pub visible: bool,
    pub always_on_top: bool,
    pub on_close: CloseBehavior,
    pub theme: ThemePreference,
    #[serde(default = "default_true")]
    pub devtools: bool,
    pub remember_state: bool,
    #[serde(default = "default_true")]
    pub create_on_startup: bool,
}

impl Default for WindowConfig {
    fn default() -> Self {
        Self {
            url: default_entry_url(),
            title: "FORGE App".to_string(),
            width: 1024,
            height: 768,
            min_width: None,
            min_height: None,
            x: None,
            y: None,
            resizable: true,
            decorations: true,
            visible: true,
            always_on_top: false,
            on_close: CloseBehavior::Close,
            theme: ThemePreference::System,
            devtools: true,
            remember_state: false,
            create_on_startup: true,
        }
    }
}

/// Canonical pinned CEF crate/distribution version (`<crate-version>+<chromium-cef-version>`).
///
/// Shared across `forge-app`, `forge-app-cli`, and CI cache keys as the single source of truth.
pub const DEFAULT_CEF_VERSION: &str = "156.7.0+156.0.31";

/// Chromium major version corresponding to [`DEFAULT_CEF_VERSION`].
pub const CHROMIUM_MAJOR_VERSION: u32 = 156;

/// OS process sandbox policy for the Chromium Embedded Framework (`--runtime cef`) engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum CefSandboxMode {
    /// Enable the Chromium OS process sandbox when the host environment supports it; fall back
    /// to unsandboxed mode with a startup warning in restricted containers or unsupported setups.
    #[default]
    Auto,
    /// Fail startup immediately if the Chromium OS process sandbox cannot be enabled.
    Enforce,
    /// Explicitly disable the Chromium OS process sandbox (`no_sandbox = 1`).
    #[serde(alias = "off", alias = "none")]
    Disabled,
}

impl CefSandboxMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Enforce => "enforce",
            Self::Disabled => "disabled",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(Self::Auto),
            "enforce" | "strict" | "required" => Some(Self::Enforce),
            "disabled" | "off" | "none" | "false" => Some(Self::Disabled),
            _ => None,
        }
    }
}

impl fmt::Display for CefSandboxMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Chromium Embedded Framework (`cef`) specific configuration (`[runtime.cef]` in `forge.toml`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CefConfig {
    /// Process sandbox enforcement policy (`"auto"` | `"enforce"` | `"disabled"`).
    pub sandbox: CefSandboxMode,
    /// Optional CEF distribution version override (defaults to [`DEFAULT_CEF_VERSION`]).
    pub version: Option<String>,
}

/// Desktop rendering runtime configuration (`[runtime]` in `forge.toml`).
///
/// Supports per-OS overrides so apps can ship lightweight OS WebViews on Windows/macOS while
/// selecting Chromium (`cef`) on Linux (or vice versa) from a single `forge.toml`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RuntimeConfig {
    pub default: RuntimeKind,
    /// Optional runtime override when running or bundling on Linux (`"webview"` | `"cef"`).
    pub linux: Option<RuntimeKind>,
    /// Optional runtime override when running or bundling on Windows (`"webview"` | `"cef"`).
    pub windows: Option<RuntimeKind>,
    /// Optional runtime override when running or bundling on macOS (`"webview"` | `"cef"`).
    pub macos: Option<RuntimeKind>,
    /// Chromium Embedded Framework (`cef`) runtime settings (`[runtime.cef]`).
    pub cef: CefConfig,
}

impl RuntimeConfig {
    /// Resolves the effective [`RuntimeKind`] for the specified target OS (`"linux"`, `"windows"`, `"macos"`).
    pub fn resolve_for_os(&self, os: &str) -> RuntimeKind {
        match os {
            "linux" => self.linux.unwrap_or(self.default),
            "windows" => self.windows.unwrap_or(self.default),
            "macos" => self.macos.unwrap_or(self.default),
            _ => self.default,
        }
    }

    /// Resolves the effective [`RuntimeKind`] for the current host OS (`std::env::consts::OS`).
    pub fn resolve_for_current_os(&self) -> RuntimeKind {
        self.resolve_for_os(std::env::consts::OS)
    }

    /// Returns the configured CEF distribution version or [`DEFAULT_CEF_VERSION`].
    pub fn effective_cef_version(&self) -> &str {
        self.cef
            .version
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .unwrap_or(DEFAULT_CEF_VERSION)
    }

    /// Returns `true` when the resolved runtimes across Linux, Windows, and macOS mix
    /// `webview` and `cef` (Per-OS Hybrid Runtime).
    pub fn is_hybrid(&self) -> bool {
        let l = self.resolve_for_os("linux");
        let w = self.resolve_for_os("windows");
        let m = self.resolve_for_os("macos");
        !(l == w && w == m)
    }

    /// Resolves the effective runtime, concrete browser engine, and provenance for `os`,
    /// applying precedence: `cli_override > env_override > [runtime].<os> > [runtime].default`.
    pub fn resolve_detailed(
        &self,
        os: &str,
        cli_override: Option<RuntimeKind>,
        env_override: Option<RuntimeKind>,
    ) -> RuntimeResolution {
        let (kind, source) = if let Some(k) = cli_override {
            (k, RuntimeSource::CliFlag)
        } else if let Some(k) = env_override {
            (k, RuntimeSource::EnvVar)
        } else {
            match os {
                "linux" => match self.linux {
                    Some(k) => (k, RuntimeSource::OsOverrideLinux),
                    None => (self.default, RuntimeSource::Default),
                },
                "windows" => match self.windows {
                    Some(k) => (k, RuntimeSource::OsOverrideWindows),
                    None => (self.default, RuntimeSource::Default),
                },
                "macos" => match self.macos {
                    Some(k) => (k, RuntimeSource::OsOverrideMacos),
                    None => (self.default, RuntimeSource::Default),
                },
                _ => (self.default, RuntimeSource::Default),
            }
        };
        let engine = kind.engine_for_os(os);
        RuntimeResolution {
            os: os.to_string(),
            kind,
            engine,
            is_chromium: engine.is_chromium(),
            source,
        }
    }

    /// Builds the 3-OS declarative runtime matrix (`linux`, `windows`, `macos`) with the
    /// `current_os` row flagged as active.
    pub fn matrix_for_host(&self, current_os: &str) -> [RuntimeMatrixEntry; 3] {
        ["linux", "windows", "macos"].map(|os| {
            let res = self.resolve_detailed(os, None, None);
            RuntimeMatrixEntry {
                os: os.to_string(),
                kind: res.kind,
                engine: res.engine,
                is_chromium: res.is_chromium,
                source: res.source,
                is_current_host: os == current_os,
            }
        })
    }
}

/// Optional frontend dev-server and Rust auto-rebuild settings (`[dev]` in `forge.toml`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DevConfig {
    pub url: Option<String>,
    pub before_dev_command: Option<String>,
    pub before_build_command: Option<String>,
    /// Seconds to wait for `[dev].url` to accept TCP connections (defaults to `20`).
    pub dev_timeout_secs: Option<u64>,
    /// Paths watched by `forge dev` for Rust auto-rebuild (defaults to `src`, `Cargo.toml`, `Cargo.lock`, `forge.toml`).
    #[serde(default)]
    pub watch_paths: Vec<String>,
    /// Directory names or path segments ignored by the Rust watcher (merged with built-in ignores).
    #[serde(default)]
    pub ignore_paths: Vec<String>,
}

/// Opt-in local filesystem scope for `window.forge.convertFileSrc()` (`/__forge_asset/*`).
/// Empty `scope` denies all local asset streaming requests by default unless granted dynamically
/// at runtime via `AppHandle::allow_asset_file` or `AppHandle::allow_asset_dir`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AssetsConfig {
    #[serde(default)]
    pub scope: Vec<String>,
}

/// Declarative menu item inside `[tray].menu` or `[[menu.submenu]].items`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MenuItemConfig {
    pub id: Option<String>,
    pub label: Option<String>,
    pub accelerator: Option<String>,
    pub separator: bool,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl Default for MenuItemConfig {
    fn default() -> Self {
        Self {
            id: None,
            label: None,
            accelerator: None,
            separator: false,
            enabled: true,
        }
    }
}

impl MenuItemConfig {
    pub fn item(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: Some(id.into()),
            label: Some(label.into()),
            accelerator: None,
            separator: false,
            enabled: true,
        }
    }

    pub fn separator() -> Self {
        Self {
            separator: true,
            ..Self::default()
        }
    }

    pub fn with_accelerator(mut self, accel: impl Into<String>) -> Self {
        self.accelerator = Some(accel.into());
        self
    }
}

/// Declarative system tray configuration (`[tray]` in `forge.toml`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrayConfig {
    pub icon: Option<PathBuf>,
    pub tooltip: Option<String>,
    pub menu: Vec<MenuItemConfig>,
}

/// Top-level application submenu (`[[menu.submenu]]` in `forge.toml`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SubmenuConfig {
    pub label: String,
    pub items: Vec<MenuItemConfig>,
}

/// Declarative application menu bar (`[menu]` in `forge.toml`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MenuConfig {
    pub submenu: Vec<SubmenuConfig>,
}

/// Enforcement mode for `[permissions]` in `forge.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum PermissionMode {
    /// Default strict capability enforcement: commands not matched by `allow` are rejected with `403`.
    #[default]
    Enforce,
    /// Development escape hatch: allows registered commands unless matched by `deny`.
    Permissive,
}

/// Audited least-privilege capability preset expanded into `[permissions]` rules at compile time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PermissionPreset {
    /// Core desktop windowing, events, and screen info (`window.*`, `event.*`, `screen.*`).
    DesktopCore,
    /// `desktop-core` plus native dialogs, clipboard, notifications, and safe URL opener.
    StandardUi,
    /// Sandboxed app filesystem, KV store, and SQLite (`fs.*`, `store.*`, `sqlite.*`).
    LocalStorage,
    /// Local-first AI apps (`sqlite.query/execute/vector_search`, `http.stream`, `vault.set/delete`,
    /// `sidecar.*`) with automatic zero-key-leak `deny = ["vault.get"]`.
    LocalAi,
}

impl PermissionPreset {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DesktopCore => "desktop-core",
            Self::StandardUi => "standard-ui",
            Self::LocalStorage => "local-storage",
            Self::LocalAi => "local-ai",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "desktop-core" | "desktop_core" => Some(Self::DesktopCore),
            "standard-ui" | "standard_ui" => Some(Self::StandardUi),
            "local-storage" | "local_storage" => Some(Self::LocalStorage),
            "local-ai" | "local_ai" => Some(Self::LocalAi),
            _ => None,
        }
    }

    pub fn all() -> &'static [Self] {
        &[
            Self::DesktopCore,
            Self::StandardUi,
            Self::LocalStorage,
            Self::LocalAi,
        ]
    }

    pub fn summary(self) -> &'static str {
        match self {
            Self::DesktopCore => "Window controls, push events, and screen/display metadata",
            Self::StandardUi => {
                "desktop-core + native dialogs, clipboard, notifications, and safe URL opener"
            }
            Self::LocalStorage => "Sandboxed app filesystem, atomic KV store, and SQLite",
            Self::LocalAi => {
                "SQLite FTS5/vector, SSE http.stream, vault.set/delete, sidecars, and automatic deny on vault.get"
            }
        }
    }

    /// Least-privilege command allow patterns expanded by this preset.
    pub fn allow_rules(self) -> &'static [&'static str] {
        match self {
            Self::DesktopCore => &["window.*", "event.*", "screen.*"],
            Self::StandardUi => &[
                "window.*",
                "event.*",
                "screen.*",
                "dialog.*",
                "clipboard.*",
                "notification.*",
                "opener.open_url",
            ],
            Self::LocalStorage => &[
                "fs.*",
                "store.*",
                "sqlite.query",
                "sqlite.execute",
                "sqlite.transaction",
                "sqlite.vector_search",
            ],
            Self::LocalAi => &[
                "sqlite.query",
                "sqlite.execute",
                "sqlite.vector_search",
                "http.stream",
                "vault.set",
                "vault.delete",
                "sidecar.*",
            ],
        }
    }

    /// Automatic security deny rules enforced by this preset (deny always wins over allow).
    pub fn deny_rules(self) -> &'static [&'static str] {
        match self {
            Self::LocalAi => &["vault.get"],
            _ => &[],
        }
    }
}

impl fmt::Display for PermissionPreset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Per-window capability override (`[permissions.windows.<label>]`), replacing global `allow` for that window.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowPermissionOverride {
    pub presets: Vec<PermissionPreset>,
    pub allow: Vec<String>,
    pub deny: Vec<String>,
}

impl WindowPermissionOverride {
    pub fn effective_allow(&self) -> Vec<String> {
        expand_preset_rules(&self.presets, &self.allow, true)
    }

    pub fn effective_deny(&self) -> Vec<String> {
        expand_preset_rules(&self.presets, &self.deny, false)
    }
}

/// Declarative command capability policy (`[permissions]` in `forge.toml`).
/// Defaults to `mode = "enforce"` with an empty `allow` list (deny-by-default).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PermissionsConfig {
    pub mode: PermissionMode,
    /// Named least-privilege capability presets expanded before explicit `allow` / `deny` rules.
    pub presets: Vec<PermissionPreset>,
    pub allow: Vec<String>,
    pub deny: Vec<String>,
    pub windows: BTreeMap<String, WindowPermissionOverride>,
}

impl PermissionsConfig {
    /// Returns all effective global `allow` patterns (expanded from `presets` + explicit `allow`).
    pub fn effective_allow(&self) -> Vec<String> {
        expand_preset_rules(&self.presets, &self.allow, true)
    }

    /// Returns all effective global `deny` patterns (expanded from `presets` + explicit `deny`).
    pub fn effective_deny(&self) -> Vec<String> {
        expand_preset_rules(&self.presets, &self.deny, false)
    }

    /// Convenience helper allowing all registered commands (`allow = ["*"]`).
    pub fn allow_all(&mut self) -> &mut Self {
        self.allow = vec!["*".to_string()];
        self
    }

    /// Switches `[permissions]` into `permissive` mode.
    pub fn set_permissive(&mut self) -> &mut Self {
        self.mode = PermissionMode::Permissive;
        self
    }
}

fn expand_preset_rules(
    presets: &[PermissionPreset],
    explicit: &[String],
    is_allow: bool,
) -> Vec<String> {
    let mut out = Vec::new();
    for preset in presets {
        let rules = if is_allow {
            preset.allow_rules()
        } else {
            preset.deny_rules()
        };
        for rule in rules {
            if !out.iter().any(|existing| existing == rule) {
                out.push((*rule).to_string());
            }
        }
    }
    for rule in explicit {
        if !out.iter().any(|existing| existing == rule) {
            out.push(rule.clone());
        }
    }
    out
}

/// Named TypeScript declaration exported by a typed FORGE command (`export interface Foo { ... }`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamedTsType {
    pub name: String,
    pub declaration: String,
}

/// Command metadata exported when `FORGE_EXPORT_COMMANDS=<path>` is set (used by `forge permissions init` and `forge bindings`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedCommand {
    pub name: String,
    pub builtin: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload_ts: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result_ts: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_item_ts: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub types: Vec<NamedTsType>,
}

/// Minimum severity level for `[logging]` and `LogPlugin`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Trace,
    Debug,
    #[default]
    Info,
    Warn,
    Error,
}

impl LogLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Trace => "TRACE",
            Self::Debug => "DEBUG",
            Self::Info => "INFO",
            Self::Warn => "WARN",
            Self::Error => "ERROR",
        }
    }
}

impl fmt::Display for LogLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

fn default_log_max_file_bytes() -> u64 {
    5 * 1024 * 1024
}

fn default_log_max_files() -> usize {
    5
}

/// Declarative structured logging and crash reporting configuration (`[logging]` in `forge.toml`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LoggingConfig {
    pub level: LogLevel,
    #[serde(default = "default_true")]
    pub to_stderr: bool,
    #[serde(default = "default_true")]
    pub to_file: bool,
    #[serde(default = "default_log_max_file_bytes")]
    pub max_file_bytes: u64,
    #[serde(default = "default_log_max_files")]
    pub max_files: usize,
    #[serde(default = "default_true")]
    pub crash_reports: bool,
}

impl Default for LoggingConfig {
    fn default() -> Self {
        Self {
            level: LogLevel::Info,
            to_stderr: true,
            to_file: true,
            max_file_bytes: default_log_max_file_bytes(),
            max_files: default_log_max_files(),
            crash_reports: true,
        }
    }
}

/// Declarative allow-listed external command or sidecar rule (`[[shell.commands]]` in `forge.toml`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShellCommandRule {
    /// Logical command name invoked from JS (`shell.execute` / `shell.spawn`).
    pub name: String,
    /// Executable name or relative sidecar path.
    pub program: PathBuf,
    /// Fixed argument template. Use `"${arg}"` for each caller-supplied positional argument.
    pub args: Vec<String>,
    /// Confines `program` resolution strictly inside the application's executable directory.
    pub sidecar: bool,
    /// Permits `"${arg}"` values starting with `'-'` (`false` by default to prevent flag injection).
    pub allow_flags: bool,
}

/// Declarative shell & sidecar execution policy (`[shell]` in `forge.toml`).
/// Empty by default (all process execution denied unless explicitly declared).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShellConfig {
    pub commands: Vec<ShellCommandRule>,
}

/// macOS code-signing and Apple Notarization configuration (`[bundle.macos]` in `forge.toml`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MacOsSignConfig {
    /// Apple Developer ID Application certificate name (or overridden via `APPLE_SIGNING_IDENTITY`).
    pub signing_identity: Option<String>,
    /// Optional path to a custom `entitlements.plist` relative to project root.
    pub entitlements: Option<PathBuf>,
    /// `xcrun notarytool` stored keychain profile name (or overridden via `APPLE_NOTARY_PROFILE`).
    #[serde(alias = "notary_keychain_profile")]
    pub notary_profile: Option<String>,
}

/// Windows Authenticode code-signing configuration (`[bundle.windows]` in `forge.toml`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowsSignConfig {
    /// SHA-1 certificate thumbprint in the Windows certificate store (or `WINDOWS_CERTIFICATE_THUMBPRINT`).
    pub certificate_thumbprint: Option<String>,
    /// RFC 3161 timestamp server URL (defaults to `http://timestamp.digicert.com`).
    pub timestamp_url: Option<String>,
}

/// Optional installer and package metadata (`[bundle]` in `forge.toml`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BundleConfig {
    pub publisher: Option<String>,
    pub category: Option<String>,
    pub copyright: Option<String>,
    pub homepage: Option<String>,
    pub macos: MacOsSignConfig,
    pub windows: WindowsSignConfig,
}

/// Declarative Ed25519-verified auto-updater configuration (`[updater]` in `forge.toml`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdaterConfig {
    /// Static `latest.json` endpoint URLs (`https://...`).
    pub endpoints: Vec<String>,
    /// Base64-encoded 32-byte Ed25519 public key generated by `forge signer keygen`.
    pub pubkey: Option<String>,
}

/// Per-platform signed artifact entry inside `latest.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdatePlatformEntry {
    pub url: String,
    pub sha256: String,
    /// Base64-encoded 64-byte Ed25519 signature over [`canonical_update_signing_payload`].
    pub signature: String,
}

/// Static release manifest (`latest.json`) produced by `forge build` and consumed by `UpdaterPlugin`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateReleaseManifest {
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pub_date: Option<String>,
    pub platforms: BTreeMap<String, UpdatePlatformEntry>,
}

/// Returns the canonical `<os>-<arch>` key used in `latest.json` (`linux-x86_64`, `windows-x86_64`, `darwin-aarch64`, etc.).
pub fn updater_platform_key(os: &str, arch: &str) -> String {
    let norm_os = match os {
        "macos" => "darwin",
        other => other,
    };
    format!("{norm_os}-{arch}")
}

/// Returns the canonical updater platform key for the current target binary.
pub fn current_updater_platform_key() -> String {
    updater_platform_key(std::env::consts::OS, std::env::consts::ARCH)
}

/// Constructs the deterministic metadata-bound message signed by `forge signer` and verified by `UpdaterPlugin`,
/// binding `version`, `platform`, `url`, and lowercase `sha256_hex` together to prevent downgrade, URL-swap,
/// or cross-platform replay attacks.
pub fn canonical_update_signing_payload(
    version: &str,
    platform: &str,
    url: &str,
    sha256_hex: &str,
) -> Vec<u8> {
    format!(
        "v1\n{}\n{}\n{}\n{}",
        version.trim(),
        platform.trim(),
        url.trim(),
        sha256_hex.trim().to_ascii_lowercase()
    )
    .into_bytes()
}

fn default_http_timeout_ms() -> u64 {
    30_000
}

fn default_http_max_response_bytes() -> usize {
    10 * 1024 * 1024
}

fn default_http_max_redirects() -> usize {
    5
}

/// Declarative origin allow-list and safety limits for `HttpPlugin` (`[http]` in `forge.toml`).
/// Empty `allow_origins` denies all outbound requests by default unless `allow_localhost = true`
/// permits loopback (`127.0.0.1` / `localhost` / `[::1]`) local AI servers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HttpConfig {
    pub allow_origins: Vec<String>,
    pub allow_http: bool,
    /// Opt-in allowance for plain HTTP requests to loopback hosts (`127.0.0.1`, `localhost`, `[::1]`)
    /// such as local Ollama, `llama-server`, vLLM, or LM Studio without relaxing HTTPS for external hosts.
    pub allow_localhost: bool,
    /// Explicit allow-list of `VaultPlugin` secret keys permitted inside `vault_headers`
    /// (`${vault:<key>}`) interpolation. Empty by default to prevent secret exfiltration.
    ///
    /// Keys listed only here may be sent to *any* entry of `allow_origins`. Prefer
    /// `vault_key_origins`, which binds each key to the origins that need it.
    pub allow_vault_keys: Vec<String>,
    /// Binds a vault key to the only origins it may be sent to, using `allow_origins` pattern
    /// syntax. Takes precedence over `allow_vault_keys`; listing a key here is sufficient to
    /// permit it. The request URL must still be allowed by `allow_origins` / `allow_localhost`.
    pub vault_key_origins: BTreeMap<String, Vec<String>>,
    #[serde(default = "default_http_timeout_ms")]
    pub timeout_ms: u64,
    #[serde(default = "default_http_max_response_bytes")]
    pub max_response_bytes: usize,
    #[serde(default = "default_http_max_redirects")]
    pub max_redirects: usize,
}

impl Default for HttpConfig {
    fn default() -> Self {
        Self {
            allow_origins: Vec::new(),
            allow_http: false,
            allow_localhost: false,
            allow_vault_keys: Vec::new(),
            vault_key_origins: BTreeMap::new(),
            timeout_ms: default_http_timeout_ms(),
            max_response_bytes: default_http_max_response_bytes(),
            max_redirects: default_http_max_redirects(),
        }
    }
}

/// Shared declarative `forge.toml` schema consumed by both the FORGE runtime and `forge-cli`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Manifest {
    pub app: AppMetaConfig,
    pub window: WindowConfig,
    pub windows: BTreeMap<String, WindowConfig>,
    pub runtime: RuntimeConfig,
    pub dev: DevConfig,
    pub assets: AssetsConfig,
    pub permissions: PermissionsConfig,
    pub tray: Option<TrayConfig>,
    pub menu: Option<MenuConfig>,
    pub bundle: BundleConfig,
    pub updater: UpdaterConfig,
    pub shell: ShellConfig,
    pub logging: LoggingConfig,
    pub http: HttpConfig,
}

const RESERVED_SCHEMES: &[&str] = &[
    "about",
    "blob",
    "chrome",
    "data",
    "file",
    "forge",
    "ftp",
    "http",
    "https",
    "javascript",
    "mailto",
    "tel",
    "vbscript",
    "ws",
    "wss",
];

/// Validates a custom URI scheme name (`[app].schemes`) per RFC 3986 (`ALPHA *( ALPHA / DIGIT / "+" / "-" / "." )`)
/// and blocks reserved browser/system schemes.
pub fn validate_custom_scheme(scheme: &str) -> std::result::Result<(), String> {
    if scheme.is_empty() {
        return Err("custom URI scheme in [app].schemes cannot be empty".into());
    }
    if scheme != scheme.to_ascii_lowercase() {
        return Err(format!(
            "custom URI scheme '{scheme}' must be lowercase ASCII"
        ));
    }
    let mut chars = scheme.chars();
    let Some(first) = chars.next() else {
        return Err("custom URI scheme cannot be empty".into());
    };
    if !first.is_ascii_lowercase() {
        return Err(format!(
            "custom URI scheme '{scheme}' must start with a lowercase ASCII letter"
        ));
    }
    if !chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '+' | '-' | '.'))
    {
        return Err(format!(
            "custom URI scheme '{scheme}' contains invalid characters (allowed: a-z, 0-9, '+', '-', '.')"
        ));
    }
    if RESERVED_SCHEMES.contains(&scheme) {
        return Err(format!(
            "custom URI scheme '{scheme}' is reserved and cannot be registered in [app].schemes"
        ));
    }
    Ok(())
}

impl Manifest {
    /// Validates semantic invariants on a parsed [`Manifest`].
    pub fn validate(&self, source_path: Option<&Path>) -> Result<()> {
        for scheme in &self.app.schemes {
            if let Err(msg) = validate_custom_scheme(scheme) {
                return Err(Error::Config {
                    path: source_path.map(Path::to_path_buf),
                    message: msg,
                });
            }
        }
        Ok(())
    }

    /// Parses a `forge.toml` string into a strongly typed [`Manifest`].
    pub fn parse(raw_toml: &str) -> Result<Self> {
        let parsed = toml::from_str::<Self>(raw_toml).map_err(|e| Error::Config {
            path: None,
            message: e.to_string(),
        })?;
        parsed.validate(None)?;
        Ok(parsed)
    }

    /// Reads and parses `forge.toml` from an explicit file path (or `<dir>/forge.toml` if a directory is given).
    pub fn load(path_or_dir: &Path) -> Result<Self> {
        let manifest_path = if path_or_dir.is_dir() {
            path_or_dir.join("forge.toml")
        } else {
            path_or_dir.to_path_buf()
        };
        let content = std::fs::read_to_string(&manifest_path).map_err(|e| Error::Config {
            path: Some(manifest_path.clone()),
            message: format!("failed to read file: {e}"),
        })?;
        let parsed = toml::from_str::<Self>(&content).map_err(|e| Error::Config {
            path: Some(manifest_path.clone()),
            message: e.to_string(),
        })?;
        parsed.validate(Some(&manifest_path))?;
        Ok(parsed)
    }
}
