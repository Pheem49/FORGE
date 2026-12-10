use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::config::AppConfig;
use crate::error::{ForgeError, codes};
use crate::sandbox::Sandbox;
use crate::{App, AppHandle, Plugin, State, impl_forge_schema};

const DEFAULT_STARTUP_TIMEOUT: Duration = Duration::from_secs(30);
const HEALTH_POLL_INITIAL_MS: u64 = 50;
const HEALTH_POLL_MAX_MS: u64 = 500;

/// Declarative specification for a managed background daemon sidecar
/// (such as `llama-server`, `whisper-server`, `ollama`, or a local Python/MCP server).
#[derive(Debug, Clone)]
pub struct SidecarSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub health_url: Option<String>,
    pub startup_timeout: Duration,
    /// When `true`, resolves `program` strictly inside the executable's sidecar directory via `Sandbox`.
    pub bundled_sidecar: bool,
    /// When `true`, looks up `program` as a named `[[shell.commands]]` rule from `forge.toml`.
    pub from_shell_rule: bool,
    /// When `true`, allocates a free ephemeral localhost port and substitutes `${port}`.
    pub allocate_port: bool,
    /// When `false` (default), rejects caller-supplied `${var}` values starting with `'-'`
    /// to prevent CLI flag injection (matching `ShellCommandRule::allow_flags`).
    pub allow_flags: bool,
}

impl SidecarSpec {
    /// Creates a new sidecar daemon spec for `program` (never invoked through a shell).
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
            env: BTreeMap::new(),
            health_url: None,
            startup_timeout: DEFAULT_STARTUP_TIMEOUT,
            bundled_sidecar: false,
            from_shell_rule: false,
            allocate_port: true,
            allow_flags: false,
        }
    }

    /// Creates a sidecar spec backed by a declared `[[shell.commands]]` rule in `forge.toml`.
    pub fn from_shell_command(rule_name: impl Into<String>) -> Self {
        Self {
            program: PathBuf::from(rule_name.into()),
            args: Vec::new(),
            env: BTreeMap::new(),
            health_url: None,
            startup_timeout: DEFAULT_STARTUP_TIMEOUT,
            bundled_sidecar: false,
            from_shell_rule: true,
            allocate_port: true,
            allow_flags: false,
        }
    }

    /// Sets the command-line argument templates (supporting `${port}` and `${var_name}`).
    pub fn args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.args = args.into_iter().map(Into::into).collect();
        self
    }

    /// Adds an environment variable template (supporting `${port}` and `${var_name}`).
    pub fn env(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.env.insert(key.into(), value.into());
        self
    }

    /// Configures a loopback HTTP readiness endpoint (e.g. `"http://127.0.0.1:${port}/health"`).
    pub fn health_url(mut self, url: impl Into<String>) -> Self {
        self.health_url = Some(url.into());
        self
    }

    /// Sets the maximum duration to wait for readiness during `sidecar.start`.
    pub fn startup_timeout(mut self, timeout: Duration) -> Self {
        self.startup_timeout = timeout;
        self
    }

    /// Confines `program` strictly inside the application's sidecar directory via canonical `Sandbox`.
    pub fn bundled_sidecar(mut self, enabled: bool) -> Self {
        self.bundled_sidecar = enabled;
        self
    }

    /// Controls whether an ephemeral `127.0.0.1` port is automatically allocated for `${port}`.
    pub fn allocate_port(mut self, enabled: bool) -> Self {
        self.allocate_port = enabled;
        self
    }

    /// Permits caller-supplied `${var}` values starting with `'-'` (`false` by default).
    pub fn allow_flags(mut self, enabled: bool) -> Self {
        self.allow_flags = enabled;
        self
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SidecarStartReq {
    pub name: String,
    #[serde(default)]
    pub vars: BTreeMap<String, String>,
}

impl_forge_schema!(struct SidecarStartReq {
    name: String,
    vars?: BTreeMap<String, String>,
});

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SidecarNameReq {
    pub name: String,
}

impl_forge_schema!(
    struct SidecarNameReq {
        name: String,
    }
);

/// Current lifecycle state of a managed sidecar daemon.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct SidecarStatus {
    pub name: String,
    pub running: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
}

impl_forge_schema!(struct SidecarStatus {
    name: String,
    running: bool,
    port?: u16,
    pid?: u32,
    base_url?: String,
});

/// Structured stdout/stderr line emitted on the `"sidecar:log"` event bus.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct SidecarLogEvent {
    pub name: String,
    pub stream: String,
    pub line: String,
}

impl_forge_schema!(
    struct SidecarLogEvent {
        name: String,
        stream: String,
        line: String,
    }
);

/// Fully resolved, shell-free daemon launch command passed to [`SidecarBackend::spawn`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedSidecarLaunch {
    pub name: String,
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub port: Option<u16>,
    pub health_url: Option<String>,
}

/// Callback invoked for each stdout/stderr line emitted by a running sidecar process.
pub type SidecarLogCallback = Arc<dyn Fn(SidecarLogEvent) + Send + Sync>;

/// Running sidecar process handle returned by [`SidecarBackend::spawn`].
pub trait ManagedProcess: Send + Sync {
    fn pid(&self) -> u32;
    fn is_running(&self) -> bool;
    fn terminate(&self) -> Result<(), ForgeError>;
}

/// Seam for spawning, probing, and terminating managed sidecar daemons
/// (`OsSidecarBackend` in production, `MemorySidecarBackend` in headless tests).
pub trait SidecarBackend: Send + Sync + 'static {
    fn allocate_port(&self) -> Result<u16, ForgeError>;

    fn spawn(
        &self,
        launch: &ResolvedSidecarLaunch,
        on_log: SidecarLogCallback,
    ) -> Result<Box<dyn ManagedProcess>, ForgeError>;

    fn probe_health(&self, url: &str, timeout: Duration) -> Result<bool, ForgeError>;
}

struct OsManagedProcess {
    pid: u32,
    child: Mutex<Child>,
    terminated: AtomicBool,
}

impl OsManagedProcess {
    fn new(child: Child) -> Self {
        let pid = child.id();
        Self {
            pid,
            child: Mutex::new(child),
            terminated: AtomicBool::new(false),
        }
    }
}

impl ManagedProcess for OsManagedProcess {
    fn pid(&self) -> u32 {
        self.pid
    }

    fn is_running(&self) -> bool {
        if self.terminated.load(Ordering::Acquire) {
            return false;
        }
        let Ok(mut guard) = self.child.lock() else {
            return false;
        };
        matches!(guard.try_wait(), Ok(None))
    }

    fn terminate(&self) -> Result<(), ForgeError> {
        if self.terminated.swap(true, Ordering::AcqRel) {
            return Ok(());
        }
        let mut guard = self
            .child
            .lock()
            .map_err(|_| ForgeError::internal(codes::APP_ERROR, "sidecar process lock poisoned"))?;

        if matches!(guard.try_wait(), Ok(Some(_))) {
            return Ok(());
        }

        #[cfg(unix)]
        {
            let pgid = -(self.pid as libc::pid_t);
            // SAFETY: sending SIGTERM to the isolated process group created via `process_group(0)`.
            unsafe {
                libc::kill(pgid, libc::SIGTERM);
            }
            let deadline = Instant::now() + Duration::from_secs(2);
            while Instant::now() < deadline {
                if matches!(guard.try_wait(), Ok(Some(_))) {
                    return Ok(());
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            // Escalate to SIGKILL on the entire process group to prevent orphan GPU/worker processes.
            unsafe {
                libc::kill(pgid, libc::SIGKILL);
            }
            let _ = guard.kill();
            let _ = guard.wait();
        }

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            let _ = Command::new("taskkill")
                .args(["/PID", &self.pid.to_string(), "/T", "/F"])
                .creation_flags(CREATE_NO_WINDOW)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            let _ = guard.kill();
            let _ = guard.wait();
        }

        #[cfg(not(any(unix, windows)))]
        {
            let _ = guard.kill();
            let _ = guard.wait();
        }

        Ok(())
    }
}

impl Drop for OsManagedProcess {
    fn drop(&mut self) {
        let _ = self.terminate();
    }
}

/// Default OS sidecar backend with ephemeral localhost port reservation, process-group isolation,
/// stdout/stderr streaming, HTTP loopback readiness probes, and zero-orphan teardown.
#[derive(Default, Clone, Copy)]
pub struct OsSidecarBackend;

impl OsSidecarBackend {
    pub fn new() -> Self {
        Self
    }
}

impl SidecarBackend for OsSidecarBackend {
    fn allocate_port(&self) -> Result<u16, ForgeError> {
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| {
            ForgeError::internal(
                codes::IO_ERROR,
                format!("failed to allocate ephemeral localhost port: {e}"),
            )
        })?;
        listener.local_addr().map(|a| a.port()).map_err(|e| {
            ForgeError::internal(
                codes::IO_ERROR,
                format!("failed to read allocated port: {e}"),
            )
        })
    }

    fn spawn(
        &self,
        launch: &ResolvedSidecarLaunch,
        on_log: SidecarLogCallback,
    ) -> Result<Box<dyn ManagedProcess>, ForgeError> {
        let mut cmd = Command::new(&launch.program);
        cmd.args(&launch.args)
            .envs(&launch.env)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = cmd.spawn().map_err(|e| {
            ForgeError::internal(
                codes::IO_ERROR,
                format!("failed to spawn sidecar '{}': {e}", launch.name),
            )
        })?;

        if let Some(stdout) = child.stdout.take() {
            let name = launch.name.clone();
            let cb = Arc::clone(&on_log);
            std::thread::spawn(move || {
                let reader = BufReader::new(stdout);
                for line in reader.lines().map_while(Result::ok) {
                    cb(SidecarLogEvent {
                        name: name.clone(),
                        stream: "stdout".to_string(),
                        line,
                    });
                }
            });
        }

        if let Some(stderr) = child.stderr.take() {
            let name = launch.name.clone();
            let cb = Arc::clone(&on_log);
            std::thread::spawn(move || {
                let reader = BufReader::new(stderr);
                for line in reader.lines().map_while(Result::ok) {
                    cb(SidecarLogEvent {
                        name: name.clone(),
                        stream: "stderr".to_string(),
                        line,
                    });
                }
            });
        }

        Ok(Box::new(OsManagedProcess::new(child)))
    }

    fn probe_health(&self, url: &str, timeout: Duration) -> Result<bool, ForgeError> {
        let uri: http::Uri = url.parse().map_err(|e| {
            ForgeError::bad_request(codes::INVALID_PAYLOAD, format!("invalid health_url: {e}"))
        })?;
        let scheme = uri.scheme_str().unwrap_or("");
        if !scheme.eq_ignore_ascii_case("http") {
            return Err(ForgeError::forbidden(
                codes::PERMISSION_DENIED,
                "sidecar health_url must use http:// on loopback",
            ));
        }
        let authority = uri.authority().ok_or_else(|| {
            ForgeError::bad_request(codes::INVALID_PAYLOAD, "health_url missing host")
        })?;
        let host = authority.host().to_ascii_lowercase();
        if !matches!(host.as_str(), "127.0.0.1" | "localhost") {
            return Err(ForgeError::forbidden(
                codes::PERMISSION_DENIED,
                "sidecar health_url must target loopback (127.0.0.1 or localhost)",
            ));
        }
        let port = authority.port_u16().unwrap_or(80);
        let addr: SocketAddr = ([127, 0, 0, 1], port).into();

        let Ok(mut stream) = TcpStream::connect_timeout(&addr, timeout) else {
            return Ok(false);
        };
        let _ = stream.set_read_timeout(Some(timeout));
        let _ = stream.set_write_timeout(Some(timeout));
        let path = uri.path_and_query().map(|p| p.as_str()).unwrap_or("/");
        let req =
            format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
        if stream.write_all(req.as_bytes()).is_err() {
            return Ok(false);
        }
        let mut buf = [0u8; 64];
        let Ok(n) = stream.read(&mut buf) else {
            return Ok(false);
        };
        if n == 0 {
            return Ok(false);
        }
        let head = String::from_utf8_lossy(&buf[..n]);
        let status_code = head
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or(0);
        Ok((200..300).contains(&status_code))
    }
}

struct MemoryManagedProcess {
    name: String,
    pid: u32,
    running: AtomicBool,
    stopped_log: Arc<Mutex<Vec<String>>>,
}

impl ManagedProcess for MemoryManagedProcess {
    fn pid(&self) -> u32 {
        self.pid
    }

    fn is_running(&self) -> bool {
        self.running.load(Ordering::Acquire)
    }

    fn terminate(&self) -> Result<(), ForgeError> {
        if self.running.swap(false, Ordering::AcqRel)
            && let Ok(mut g) = self.stopped_log.lock()
        {
            g.push(self.name.clone());
        }
        Ok(())
    }
}

/// Deterministic in-memory [`SidecarBackend`] for `< 1 ms` `App::headless()` tests.
#[derive(Clone)]
pub struct MemorySidecarBackend {
    next_port: Arc<AtomicU32>,
    next_pid: Arc<AtomicU32>,
    health_ready_after_polls: Arc<AtomicU32>,
    poll_count: Arc<AtomicU32>,
    fail_health: Arc<AtomicBool>,
    scripted_logs: Arc<Mutex<BTreeMap<String, Vec<String>>>>,
    started: Arc<Mutex<Vec<ResolvedSidecarLaunch>>>,
    stopped: Arc<Mutex<Vec<String>>>,
}

impl Default for MemorySidecarBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl MemorySidecarBackend {
    pub fn new() -> Self {
        Self {
            next_port: Arc::new(AtomicU32::new(18_080)),
            next_pid: Arc::new(AtomicU32::new(42_000)),
            health_ready_after_polls: Arc::new(AtomicU32::new(1)),
            poll_count: Arc::new(AtomicU32::new(0)),
            fail_health: Arc::new(AtomicBool::new(false)),
            scripted_logs: Arc::new(Mutex::new(BTreeMap::new())),
            started: Arc::new(Mutex::new(Vec::new())),
            stopped: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// Configures synthetic stdout lines emitted immediately upon spawning `service_name`.
    pub fn with_logs(
        self,
        service_name: impl Into<String>,
        lines: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        if let Ok(mut g) = self.scripted_logs.lock() {
            g.insert(
                service_name.into(),
                lines.into_iter().map(Into::into).collect(),
            );
        }
        self
    }

    /// Configures how many `probe_health` calls occur before reporting ready (default `1`).
    pub fn ready_after_polls(self, polls: u32) -> Self {
        self.health_ready_after_polls
            .store(polls.max(1), Ordering::Release);
        self
    }

    /// Forces `probe_health` to always return `false` so startup timeout paths can be tested.
    pub fn fail_health_probes(self, fail: bool) -> Self {
        self.fail_health.store(fail, Ordering::Release);
        self
    }

    pub fn started_launches(&self) -> Vec<ResolvedSidecarLaunch> {
        self.started.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn stopped_services(&self) -> Vec<String> {
        self.stopped.lock().map(|g| g.clone()).unwrap_or_default()
    }
}

impl SidecarBackend for MemorySidecarBackend {
    fn allocate_port(&self) -> Result<u16, ForgeError> {
        let port = self.next_port.fetch_add(1, Ordering::AcqRel);
        Ok(port as u16)
    }

    fn spawn(
        &self,
        launch: &ResolvedSidecarLaunch,
        on_log: SidecarLogCallback,
    ) -> Result<Box<dyn ManagedProcess>, ForgeError> {
        if let Ok(mut g) = self.started.lock() {
            g.push(launch.clone());
        }
        if let Ok(g) = self.scripted_logs.lock()
            && let Some(lines) = g.get(&launch.name)
        {
            for line in lines {
                on_log(SidecarLogEvent {
                    name: launch.name.clone(),
                    stream: "stdout".to_string(),
                    line: line.clone(),
                });
            }
        }
        let pid = self.next_pid.fetch_add(1, Ordering::AcqRel);
        Ok(Box::new(MemoryManagedProcess {
            name: launch.name.clone(),
            pid,
            running: AtomicBool::new(true),
            stopped_log: Arc::clone(&self.stopped),
        }))
    }

    fn probe_health(&self, _url: &str, _timeout: Duration) -> Result<bool, ForgeError> {
        if self.fail_health.load(Ordering::Acquire) {
            return Ok(false);
        }
        let count = self.poll_count.fetch_add(1, Ordering::AcqRel) + 1;
        Ok(count >= self.health_ready_after_polls.load(Ordering::Acquire))
    }
}

struct RunningSidecar {
    port: Option<u16>,
    process: Box<dyn ManagedProcess>,
}

struct SidecarManagerInner {
    specs: BTreeMap<String, SidecarSpec>,
    backend: Arc<dyn SidecarBackend>,
    explicit_sidecar_dir: Option<PathBuf>,
    app_handle: AppHandle,
    running: Mutex<BTreeMap<String, RunningSidecar>>,
}

impl SidecarManagerInner {
    fn stop_all(&self) {
        let drained: Vec<(String, RunningSidecar)> = {
            let mut guard = self.running.lock().unwrap_or_else(|e| e.into_inner());
            let keys: Vec<String> = guard.keys().cloned().collect();
            keys.into_iter()
                .filter_map(|k| guard.remove(&k).map(|v| (k, v)))
                .collect()
        };
        // Stop in reverse order (LIFO) for clean teardown.
        for (_name, proc_entry) in drained.into_iter().rev() {
            let _ = proc_entry.process.terminate();
        }
    }
}

impl Drop for SidecarManagerInner {
    fn drop(&mut self) {
        self.stop_all();
    }
}

/// Shared state (`State<SidecarManager>`) registered by [`SidecarPlugin`] for controlling
/// managed background daemons from Rust commands or `App::setup`.
#[derive(Clone)]
pub struct SidecarManager {
    inner: Arc<SidecarManagerInner>,
}

impl SidecarManager {
    /// Starts the named sidecar daemon (returning its current status immediately if already running).
    pub fn start(
        &self,
        cfg: &crate::config::Config,
        name: &str,
        vars: &BTreeMap<String, String>,
    ) -> Result<SidecarStatus, ForgeError> {
        let spec = self.inner.specs.get(name).ok_or_else(|| {
            ForgeError::not_found(
                codes::PERMISSION_DENIED,
                format!("sidecar service '{name}' is not registered"),
            )
        })?;

        // Check if already running.
        {
            let mut guard = self.inner.running.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(existing) = guard.get(name) {
                if existing.process.is_running() {
                    return Ok(make_status(name, Some(existing)));
                }
                guard.remove(name);
            }
        }

        let port = if spec.allocate_port {
            Some(self.inner.backend.allocate_port()?)
        } else {
            None
        };

        let launch = resolve_sidecar_launch(
            name,
            spec,
            cfg,
            self.inner.explicit_sidecar_dir.as_deref(),
            port,
            vars,
        )?;

        let app_handle = self.inner.app_handle.clone();
        let on_log: SidecarLogCallback = Arc::new(move |ev| {
            let _ = app_handle.emit_all("sidecar:log", &ev);
        });

        let proc_handle = self.inner.backend.spawn(&launch, on_log)?;

        if let Some(health_url) = &launch.health_url {
            let deadline = Instant::now() + spec.startup_timeout;
            let mut backoff_ms = HEALTH_POLL_INITIAL_MS;
            let mut ready = false;
            while Instant::now() <= deadline {
                if !proc_handle.is_running() {
                    let _ = proc_handle.terminate();
                    return Err(ForgeError::internal(
                        codes::IO_ERROR,
                        format!("sidecar '{name}' exited before passing health check"),
                    ));
                }
                let remaining = deadline.saturating_duration_since(Instant::now());
                let probe_timeout = remaining
                    .min(Duration::from_secs(1))
                    .max(Duration::from_millis(50));
                match self.inner.backend.probe_health(health_url, probe_timeout) {
                    Ok(true) => {
                        ready = true;
                        break;
                    }
                    Ok(false) => {}
                    Err(err) => {
                        let _ = proc_handle.terminate();
                        return Err(err);
                    }
                }
                if Instant::now() >= deadline {
                    break;
                }
                std::thread::sleep(Duration::from_millis(backoff_ms).min(remaining));
                backoff_ms = (backoff_ms * 2).min(HEALTH_POLL_MAX_MS);
            }
            if !ready {
                let _ = proc_handle.terminate();
                return Err(ForgeError::internal(
                    codes::IO_ERROR,
                    format!(
                        "sidecar '{name}' did not become healthy at '{health_url}' within {:?}",
                        spec.startup_timeout
                    ),
                ));
            }
        }

        let running_entry = RunningSidecar {
            port,
            process: proc_handle,
        };
        let status = make_status(name, Some(&running_entry));
        let mut guard = self.inner.running.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(prev) = guard.insert(name.to_string(), running_entry) {
            let _ = prev.process.terminate();
        }
        Ok(status)
    }

    /// Stops the named sidecar daemon cleanly (no-op if already stopped).
    pub fn stop(&self, name: &str) -> Result<SidecarStatus, ForgeError> {
        if !self.inner.specs.contains_key(name) {
            return Err(ForgeError::not_found(
                codes::PERMISSION_DENIED,
                format!("sidecar service '{name}' is not registered"),
            ));
        }
        let removed = {
            let mut guard = self.inner.running.lock().unwrap_or_else(|e| e.into_inner());
            guard.remove(name)
        };
        if let Some(entry) = removed {
            entry.process.terminate()?;
        }
        Ok(make_status(name, None))
    }

    /// Stops (if running) and re-starts the named sidecar daemon.
    pub fn restart(
        &self,
        cfg: &crate::config::Config,
        name: &str,
        vars: &BTreeMap<String, String>,
    ) -> Result<SidecarStatus, ForgeError> {
        self.stop(name)?;
        self.start(cfg, name, vars)
    }

    /// Returns the current lifecycle status of a single registered sidecar daemon.
    pub fn status(&self, name: &str) -> Result<SidecarStatus, ForgeError> {
        if !self.inner.specs.contains_key(name) {
            return Err(ForgeError::not_found(
                codes::PERMISSION_DENIED,
                format!("sidecar service '{name}' is not registered"),
            ));
        }
        let mut guard = self.inner.running.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = guard.get(name) {
            if entry.process.is_running() {
                return Ok(make_status(name, Some(entry)));
            }
            guard.remove(name);
        }
        Ok(make_status(name, None))
    }

    /// Lists statuses for all registered sidecar services.
    pub fn list(&self) -> Vec<SidecarStatus> {
        let mut guard = self.inner.running.lock().unwrap_or_else(|e| e.into_inner());
        let mut out = Vec::with_capacity(self.inner.specs.len());
        for name in self.inner.specs.keys() {
            let active = match guard.get(name) {
                Some(entry) if entry.process.is_running() => Some(entry),
                Some(_) => {
                    guard.remove(name);
                    None
                }
                None => None,
            };
            out.push(make_status(name, active));
        }
        out
    }

    /// Terminates every currently running sidecar daemon in reverse (LIFO) order.
    pub fn stop_all(&self) {
        self.inner.stop_all();
    }
}

fn make_status(name: &str, entry: Option<&RunningSidecar>) -> SidecarStatus {
    match entry {
        Some(e) => SidecarStatus {
            name: name.to_string(),
            running: true,
            port: e.port,
            pid: Some(e.process.pid()),
            base_url: e.port.map(|p| format!("http://127.0.0.1:{p}")),
        },
        None => SidecarStatus {
            name: name.to_string(),
            running: false,
            port: None,
            pid: None,
            base_url: None,
        },
    }
}

fn substitute_template(
    template: &str,
    port: Option<u16>,
    vars: &BTreeMap<String, String>,
    allow_flags: bool,
) -> Result<String, ForgeError> {
    let mut out = String::with_capacity(template.len());
    let mut cursor = template;
    while let Some(start) = cursor.find("${") {
        out.push_str(&cursor[..start]);
        let rest = &cursor[start + 2..];
        let Some(end) = rest.find('}') else {
            return Err(ForgeError::bad_request(
                codes::INVALID_PAYLOAD,
                format!("unterminated placeholder in sidecar template '{template}'"),
            ));
        };
        let key = rest[..end].trim();
        if key == "port" {
            let p = port.ok_or_else(|| {
                ForgeError::bad_request(
                    codes::INVALID_PAYLOAD,
                    "sidecar template references ${port} but allocate_port is disabled",
                )
            })?;
            out.push_str(&p.to_string());
        } else {
            let val = vars.get(key).ok_or_else(|| {
                ForgeError::bad_request(
                    codes::INVALID_PAYLOAD,
                    format!("missing required sidecar launch variable '${{{key}}}'"),
                )
            })?;
            if val.contains('\0') {
                return Err(ForgeError::bad_request(
                    codes::INVALID_PAYLOAD,
                    format!("sidecar variable '{key}' must not contain null bytes"),
                ));
            }
            if !allow_flags && val.trim_start().starts_with('-') {
                return Err(ForgeError::bad_request(
                    codes::INVALID_PAYLOAD,
                    format!("sidecar variable '{key}' starts with '-' but allow_flags = false"),
                ));
            }
            out.push_str(val);
        }
        cursor = &rest[end + 1..];
    }
    out.push_str(cursor);
    Ok(out)
}

fn resolve_sidecar_launch(
    name: &str,
    spec: &SidecarSpec,
    cfg: &crate::config::Config,
    explicit_sidecar_dir: Option<&std::path::Path>,
    port: Option<u16>,
    vars: &BTreeMap<String, String>,
) -> Result<ResolvedSidecarLaunch, ForgeError> {
    let (raw_program, is_bundled, allow_flags) = if spec.from_shell_rule {
        let rule_name = spec.program.to_string_lossy();
        let rule = cfg
            .shell
            .commands
            .iter()
            .find(|r| r.name == rule_name.as_ref())
            .ok_or_else(|| {
                ForgeError::forbidden(
                    codes::PERMISSION_DENIED,
                    format!(
                        "sidecar '{name}' references shell rule '{rule_name}' which is not declared in [shell.commands]"
                    ),
                )
            })?;
        (rule.program.clone(), rule.sidecar, rule.allow_flags)
    } else {
        (spec.program.clone(), spec.bundled_sidecar, spec.allow_flags)
    };

    let program = if is_bundled {
        let base_dir = match explicit_sidecar_dir {
            Some(d) => d.to_path_buf(),
            None => std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(std::path::Path::to_path_buf))
                .ok_or_else(|| {
                    ForgeError::internal(
                        codes::IO_ERROR,
                        "unable to determine executable directory for sidecar resolution",
                    )
                })?,
        };
        let sandbox = Sandbox::new(&base_dir)?;
        let rel = raw_program.to_str().ok_or_else(|| {
            ForgeError::bad_request(codes::INVALID_PAYLOAD, "non-UTF-8 sidecar program path")
        })?;
        match sandbox.resolve_existing_file(rel) {
            Ok(found) => found,
            Err(err) if cfg!(windows) && !rel.ends_with(".exe") => {
                let with_exe = format!("{rel}.exe");
                sandbox.resolve_existing_file(&with_exe).map_err(|_| err)?
            }
            Err(err) => return Err(err),
        }
    } else {
        raw_program
    };

    let mut args = Vec::with_capacity(spec.args.len());
    for tpl in &spec.args {
        args.push(substitute_template(tpl, port, vars, allow_flags)?);
    }

    let mut env = BTreeMap::new();
    for (k, v) in &spec.env {
        env.insert(k.clone(), substitute_template(v, port, vars, true)?);
    }

    let health_url = spec
        .health_url
        .as_deref()
        .map(|u| substitute_template(u, port, vars, false))
        .transpose()?;

    Ok(ResolvedSidecarLaunch {
        name: name.to_string(),
        program,
        args,
        env,
        port,
        health_url,
    })
}

/// Managed local background daemon plugin (`sidecar.start`, `sidecar.stop`, `sidecar.restart`,
/// `sidecar.status`, `sidecar.list`) with ephemeral localhost port allocation, HTTP health probes,
/// `sidecar:log` streaming, process-group isolation, and automatic `App::on_exit` LIFO cleanup.
pub struct SidecarPlugin {
    specs: BTreeMap<String, SidecarSpec>,
    backend: Arc<dyn SidecarBackend>,
    explicit_sidecar_dir: Option<PathBuf>,
}

impl Default for SidecarPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl SidecarPlugin {
    pub fn new() -> Self {
        Self {
            specs: BTreeMap::new(),
            backend: Arc::new(OsSidecarBackend::new()),
            explicit_sidecar_dir: None,
        }
    }

    /// Registers a named sidecar service (for example `"llm"`, `"whisper"`, or `"mcp"`).
    pub fn service(mut self, name: impl Into<String>, spec: SidecarSpec) -> Self {
        self.specs.insert(name.into(), spec);
        self
    }

    /// Overrides the execution backend (for example [`MemorySidecarBackend`] in headless tests).
    pub fn with_backend(mut self, backend: impl SidecarBackend) -> Self {
        self.backend = Arc::new(backend);
        self
    }

    /// Overrides the directory used to confine `bundled_sidecar = true` binaries.
    pub fn with_sidecar_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.explicit_sidecar_dir = Some(dir.into());
        self
    }
}

impl Plugin for SidecarPlugin {
    fn apply(self, app: App) -> App {
        let specs = self.specs;
        let backend = self.backend;
        let explicit_sidecar_dir = self.explicit_sidecar_dir;

        app.setup(move |ctx| {
            let manager = SidecarManager {
                inner: Arc::new(SidecarManagerInner {
                    specs,
                    backend,
                    explicit_sidecar_dir,
                    app_handle: ctx.app_handle(),
                    running: Mutex::new(BTreeMap::new()),
                }),
            };
            ctx.insert_state(manager);
            ctx.on_exit(|shutdown| {
                if let Some(mgr) = shutdown.state::<SidecarManager>() {
                    mgr.stop_all();
                }
            });
            Ok(())
        })
        .command_typed("sidecar.start", cmd_sidecar_start)
        .command_typed("sidecar.stop", cmd_sidecar_stop)
        .command_typed("sidecar.restart", cmd_sidecar_restart)
        .command_typed("sidecar.status", cmd_sidecar_status)
        .command_typed("sidecar.list", cmd_sidecar_list)
    }
}

async fn cmd_sidecar_start(
    cfg: AppConfig,
    mgr: State<SidecarManager>,
    req: SidecarStartReq,
) -> Result<SidecarStatus, ForgeError> {
    let mgr = mgr.clone();
    tokio::task::spawn_blocking(move || mgr.start(&cfg, &req.name, &req.vars))
        .await
        .map_err(|e| ForgeError::internal(codes::APP_ERROR, format!("sidecar start failed: {e}")))?
}

async fn cmd_sidecar_stop(
    mgr: State<SidecarManager>,
    req: SidecarNameReq,
) -> Result<SidecarStatus, ForgeError> {
    let mgr = mgr.clone();
    tokio::task::spawn_blocking(move || mgr.stop(&req.name))
        .await
        .map_err(|e| ForgeError::internal(codes::APP_ERROR, format!("sidecar stop failed: {e}")))?
}

async fn cmd_sidecar_restart(
    cfg: AppConfig,
    mgr: State<SidecarManager>,
    req: SidecarStartReq,
) -> Result<SidecarStatus, ForgeError> {
    let mgr = mgr.clone();
    tokio::task::spawn_blocking(move || mgr.restart(&cfg, &req.name, &req.vars))
        .await
        .map_err(|e| {
            ForgeError::internal(codes::APP_ERROR, format!("sidecar restart failed: {e}"))
        })?
}

async fn cmd_sidecar_status(
    mgr: State<SidecarManager>,
    req: SidecarNameReq,
) -> Result<SidecarStatus, ForgeError> {
    mgr.status(&req.name)
}

async fn cmd_sidecar_list(mgr: State<SidecarManager>) -> Result<Vec<SidecarStatus>, ForgeError> {
    Ok(mgr.list())
}
