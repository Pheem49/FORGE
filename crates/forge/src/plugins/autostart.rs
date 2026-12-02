use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::error::{ForgeError, codes};
#[cfg(not(target_os = "windows"))]
use crate::sandbox::Sandbox;
use crate::{App, Plugin, State};

/// Metadata describing the application entry registered for OS launch-at-login.
#[derive(Debug, Clone)]
pub struct AutostartSpec {
    pub app_name: String,
    pub identifier: String,
    pub executable: PathBuf,
    pub args: Vec<String>,
}

/// Seam for querying, enabling, and disabling OS launch-at-login registration.
pub trait AutostartBackend: Send + Sync + 'static {
    fn is_enabled(&self, spec: &AutostartSpec) -> Result<bool, ForgeError>;
    fn enable(&self, spec: &AutostartSpec) -> Result<(), ForgeError>;
    fn disable(&self, spec: &AutostartSpec) -> Result<(), ForgeError>;
}

/// Default OS launch-at-login backend:
/// - **Linux:** `~/.config/autostart/<identifier>.desktop` (XDG Autostart)
/// - **macOS:** `~/Library/LaunchAgents/<identifier>.plist`
/// - **Windows:** `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` via `reg.exe`
#[derive(Default, Clone)]
pub struct OsAutostartBackend {
    #[cfg_attr(target_os = "windows", allow(dead_code))]
    explicit_dir: Option<PathBuf>,
}

impl OsAutostartBackend {
    pub fn new() -> Self {
        Self::default()
    }

    /// Overrides the autostart directory on Linux/macOS (useful for deterministic temp-dir tests).
    pub fn with_dir(dir: impl Into<PathBuf>) -> Self {
        Self {
            explicit_dir: Some(dir.into()),
        }
    }

    #[cfg(not(target_os = "windows"))]
    fn resolve_dir(&self) -> Result<PathBuf, ForgeError> {
        if let Some(dir) = &self.explicit_dir {
            return Ok(dir.clone());
        }
        #[cfg(target_os = "macos")]
        {
            let home = dirs::home_dir().ok_or_else(|| {
                ForgeError::internal(codes::IO_ERROR, "could not locate user home directory")
            })?;
            Ok(home.join("Library").join("LaunchAgents"))
        }
        #[cfg(not(target_os = "macos"))]
        {
            let cfg = dirs::config_dir().ok_or_else(|| {
                ForgeError::internal(codes::IO_ERROR, "could not locate XDG config directory")
            })?;
            Ok(cfg.join("autostart"))
        }
    }
}

fn sanitize_identifier(id: &str) -> String {
    let cleaned: String = id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "forge-app".to_string()
    } else {
        cleaned
    }
}

#[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
fn render_linux_desktop_entry(spec: &AutostartSpec) -> String {
    let mut exec_parts = vec![quote_desktop_arg(&spec.executable.to_string_lossy())];
    for arg in &spec.args {
        exec_parts.push(quote_desktop_arg(arg));
    }
    let safe_name = spec.app_name.replace(['\r', '\n'], " ");
    format!(
        "[Desktop Entry]\nType=Application\nVersion=1.0\nName={safe_name}\nExec={}\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
        exec_parts.join(" ")
    )
}

#[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
fn quote_desktop_arg(arg: &str) -> String {
    let escaped = arg.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{escaped}\"")
}

#[cfg(target_os = "macos")]
fn render_macos_launch_agent_plist(spec: &AutostartSpec) -> String {
    let label = xml_escape(&sanitize_identifier(&spec.identifier));
    let mut args_xml = format!(
        "    <string>{}</string>\n",
        xml_escape(&spec.executable.to_string_lossy())
    );
    for arg in &spec.args {
        args_xml.push_str(&format!("    <string>{}</string>\n", xml_escape(arg)));
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n\
         <dict>\n\
           <key>Label</key>\n\
           <string>{label}</string>\n\
           <key>ProgramArguments</key>\n\
           <array>\n\
         {args_xml}\
           </array>\n\
           <key>RunAtLoad</key>\n\
           <true/>\n\
         </dict>\n\
         </plist>\n"
    )
}

#[cfg(target_os = "macos")]
fn xml_escape(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

#[cfg(not(target_os = "windows"))]
fn entry_filename(spec: &AutostartSpec) -> String {
    let id = sanitize_identifier(&spec.identifier);
    #[cfg(target_os = "macos")]
    {
        format!("{id}.plist")
    }
    #[cfg(not(target_os = "macos"))]
    {
        format!("{id}.desktop")
    }
}

#[cfg(not(target_os = "windows"))]
fn entry_contents(spec: &AutostartSpec) -> String {
    #[cfg(target_os = "macos")]
    {
        render_macos_launch_agent_plist(spec)
    }
    #[cfg(not(target_os = "macos"))]
    {
        render_linux_desktop_entry(spec)
    }
}

impl AutostartBackend for OsAutostartBackend {
    fn is_enabled(&self, spec: &AutostartSpec) -> Result<bool, ForgeError> {
        #[cfg(target_os = "windows")]
        {
            let value_name = sanitize_identifier(&spec.identifier);
            let output = std::process::Command::new("reg.exe")
                .args([
                    "query",
                    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                    "/v",
                    &value_name,
                ])
                .output()
                .map_err(|e| ForgeError::internal(codes::IO_ERROR, e.to_string()))?;
            Ok(output.status.success())
        }
        #[cfg(not(target_os = "windows"))]
        {
            let dir = self.resolve_dir()?;
            if !dir.exists() {
                return Ok(false);
            }
            let sandbox = Sandbox::new(&dir).map_err(ForgeError::from)?;
            match sandbox.resolve_existing_file(&entry_filename(spec)) {
                Ok(p) => Ok(p.is_file()),
                Err(e) if e.code == "FS_NOT_FOUND" => Ok(false),
                Err(e) => Err(e),
            }
        }
    }

    fn enable(&self, spec: &AutostartSpec) -> Result<(), ForgeError> {
        #[cfg(target_os = "windows")]
        {
            let value_name = sanitize_identifier(&spec.identifier);
            let mut cmd_str = format!("\"{}\"", spec.executable.to_string_lossy());
            for arg in &spec.args {
                cmd_str.push(' ');
                cmd_str.push('"');
                cmd_str.push_str(&arg.replace('"', "\\\""));
                cmd_str.push('"');
            }
            let status = std::process::Command::new("reg.exe")
                .args([
                    "add",
                    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                    "/v",
                    &value_name,
                    "/t",
                    "REG_SZ",
                    "/d",
                    &cmd_str,
                    "/f",
                ])
                .status()
                .map_err(|e| ForgeError::internal(codes::IO_ERROR, e.to_string()))?;
            if !status.success() {
                return Err(ForgeError::internal(
                    codes::IO_ERROR,
                    "reg.exe failed to register autostart entry",
                ));
            }
            Ok(())
        }
        #[cfg(not(target_os = "windows"))]
        {
            let dir = self.resolve_dir()?;
            let sandbox = Sandbox::new(&dir).map_err(ForgeError::from)?;
            let dest = sandbox.prepare_write_path(&entry_filename(spec))?;
            std::fs::write(dest, entry_contents(spec)).map_err(ForgeError::from)?;
            Ok(())
        }
    }

    fn disable(&self, spec: &AutostartSpec) -> Result<(), ForgeError> {
        #[cfg(target_os = "windows")]
        {
            let value_name = sanitize_identifier(&spec.identifier);
            let _ = std::process::Command::new("reg.exe")
                .args([
                    "delete",
                    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                    "/v",
                    &value_name,
                    "/f",
                ])
                .status();
            Ok(())
        }
        #[cfg(not(target_os = "windows"))]
        {
            let dir = self.resolve_dir()?;
            if !dir.exists() {
                return Ok(());
            }
            let sandbox = Sandbox::new(&dir).map_err(ForgeError::from)?;
            match sandbox.resolve_existing_file(&entry_filename(spec)) {
                Ok(p) => {
                    let _ = std::fs::remove_file(p);
                    Ok(())
                }
                Err(e) if e.code == "FS_NOT_FOUND" => Ok(()),
                Err(e) => Err(e),
            }
        }
    }
}

/// Deterministic in-memory [`AutostartBackend`] for `HeadlessApp` tests.
#[derive(Default)]
pub struct MemoryAutostartBackend {
    enabled: AtomicBool,
}

impl MemoryAutostartBackend {
    pub fn new(initial: bool) -> Self {
        Self {
            enabled: AtomicBool::new(initial),
        }
    }
}

impl AutostartBackend for MemoryAutostartBackend {
    fn is_enabled(&self, _spec: &AutostartSpec) -> Result<bool, ForgeError> {
        Ok(self.enabled.load(Ordering::SeqCst))
    }

    fn enable(&self, _spec: &AutostartSpec) -> Result<(), ForgeError> {
        self.enabled.store(true, Ordering::SeqCst);
        Ok(())
    }

    fn disable(&self, _spec: &AutostartSpec) -> Result<(), ForgeError> {
        self.enabled.store(false, Ordering::SeqCst);
        Ok(())
    }
}

struct AutostartState {
    backend: Arc<dyn AutostartBackend>,
    spec: AutostartSpec,
}

/// Cross-OS Launch-at-Login plugin (`autostart.is_enabled`, `autostart.enable`, `autostart.disable`).
#[derive(Default)]
pub struct AutostartPlugin {
    backend: Option<Arc<dyn AutostartBackend>>,
    args: Vec<String>,
    explicit_exe: Option<PathBuf>,
}

impl AutostartPlugin {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_backend(backend: Arc<dyn AutostartBackend>) -> Self {
        Self {
            backend: Some(backend),
            args: Vec::new(),
            explicit_exe: None,
        }
    }

    pub fn with_args(mut self, args: Vec<String>) -> Self {
        self.args = args;
        self
    }

    pub fn with_executable(mut self, exe: impl AsRef<Path>) -> Self {
        self.explicit_exe = Some(exe.as_ref().to_path_buf());
        self
    }
}

impl Plugin for AutostartPlugin {
    fn apply(self, app: App) -> App {
        let backend = self
            .backend
            .unwrap_or_else(|| Arc::new(OsAutostartBackend::new()));
        let args = self.args;
        let explicit_exe = self.explicit_exe;

        app.setup(move |ctx| {
            let exe = explicit_exe
                .or_else(|| std::env::current_exe().ok())
                .unwrap_or_else(|| PathBuf::from(&ctx.config().app.name));
            let spec = AutostartSpec {
                app_name: ctx.config().app.name.clone(),
                identifier: ctx.config().app.identifier.clone(),
                executable: exe,
                args,
            };
            ctx.insert_state(AutostartState { backend, spec });
            Ok(())
        })
        .command_typed("autostart.is_enabled", cmd_autostart_is_enabled)
        .command_typed("autostart.enable", cmd_autostart_enable)
        .command_typed("autostart.disable", cmd_autostart_disable)
    }
}

async fn cmd_autostart_is_enabled(state: State<AutostartState>) -> Result<bool, ForgeError> {
    state.backend.is_enabled(&state.spec)
}

async fn cmd_autostart_enable(state: State<AutostartState>) -> Result<bool, ForgeError> {
    state.backend.enable(&state.spec)?;
    Ok(true)
}

async fn cmd_autostart_disable(state: State<AutostartState>) -> Result<bool, ForgeError> {
    state.backend.disable(&state.spec)?;
    Ok(false)
}
