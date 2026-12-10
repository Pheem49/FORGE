use std::collections::BTreeMap;
use std::fs;
use std::net::TcpStream;
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use forge::manifest::{DevConfig, Manifest};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde::Deserialize;

use crate::cef_provisioner::CefProvisioner;
use crate::{CliError, Result, RuntimeChoice};

/// Executable invocation prepared by CLI commands and passed across [`ProcessRunner`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandSpec {
    pub program: String,
    pub args: Vec<String>,
    pub current_dir: PathBuf,
    pub env: BTreeMap<String, String>,
}

/// Seam abstracting child process execution (`cargo run` / `cargo build` / `patchelf`) for CLI testing.
pub trait ProcessRunner {
    fn run(&self, spec: &CommandSpec) -> Result<i32>;

    /// Spawns a background dev-server process (e.g., `npm run dev`).
    /// Production runners return `Ok(Some(Child))`; test runners can record the spec and return `Ok(None)`.
    fn spawn_background(&self, _spec: &CommandSpec) -> Result<Option<Child>> {
        Ok(None)
    }

    /// Spawns a managed foreground process (e.g., `cargo run`) so `forge dev` watch mode can
    /// terminate and restart it when Rust sources change without restarting the frontend dev server.
    /// Test runners default to `Ok(None)`, falling back to synchronous [`ProcessRunner::run`].
    fn spawn_foreground(&self, _spec: &CommandSpec) -> Result<Option<Child>> {
        Ok(None)
    }

    /// Checks whether an auxiliary CLI tool (`strip`, `patchelf`, `dpkg-deb`) is installed.
    fn has_tool(&self, name: &str) -> bool {
        self.probe_tool(name, &["--version"])
    }

    /// Runs a read-only probe command (`pkg-config --exists ...`, `<tool> --version`) and returns
    /// `true` when it exits with status `0`. Test runners default to `false` so no real OS
    /// processes are spawned unless explicitly simulated.
    fn probe_tool(&self, _program: &str, _args: &[&str]) -> bool {
        false
    }
}

/// Default OS child-process adapter inheriting stdio streams.
#[derive(Debug, Default, Clone, Copy)]
pub struct OsProcessRunner;

impl ProcessRunner for OsProcessRunner {
    fn probe_tool(&self, program: &str, args: &[&str]) -> bool {
        Command::new(program)
            .args(args)
            .output()
            .is_ok_and(|o| o.status.success())
    }
    fn run(&self, spec: &CommandSpec) -> Result<i32> {
        let status = Command::new(&spec.program)
            .args(&spec.args)
            .current_dir(&spec.current_dir)
            .envs(&spec.env)
            .status()
            .map_err(|e| CliError::Io {
                path: spec.current_dir.clone(),
                message: format!("failed to spawn `{}`: {e}", spec.program),
            })?;

        Ok(status.code().unwrap_or(1))
    }

    fn spawn_background(&self, spec: &CommandSpec) -> Result<Option<Child>> {
        let mut cmd = Command::new(&spec.program);
        cmd.args(&spec.args)
            .current_dir(&spec.current_dir)
            .envs(&spec.env)
            // Detach stdin so interactive dev servers (e.g. Vite readline) do not attach to the
            // user's TTY and trigger `Error: read EIO` or raw-mode corruption.
            .stdin(Stdio::null());

        #[cfg(unix)]
        {
            // Place the shell and all its descendants (`npm`, `node`, `vite`) in their own
            // process group so `DevServerGuard` can terminate the entire tree cleanly on exit.
            cmd.process_group(0);
        }

        let child = cmd.spawn().map_err(|e| CliError::Io {
            path: spec.current_dir.clone(),
            message: format!("failed to spawn background `{}`: {e}", spec.program),
        })?;
        Ok(Some(child))
    }

    fn spawn_foreground(&self, spec: &CommandSpec) -> Result<Option<Child>> {
        let mut cmd = Command::new(&spec.program);
        cmd.args(&spec.args)
            .current_dir(&spec.current_dir)
            .envs(&spec.env);

        #[cfg(unix)]
        {
            // Isolate `cargo run` and the desktop binary it spawns into their own process group
            // so watch-mode restarts terminate both `cargo` and the running app window cleanly.
            cmd.process_group(0);
        }

        let child = cmd.spawn().map_err(|e| CliError::Io {
            path: spec.current_dir.clone(),
            message: format!("failed to spawn `{}`: {e}", spec.program),
        })?;
        Ok(Some(child))
    }
}

#[derive(Debug, Clone)]
pub struct DevOptions {
    pub manifest_path: Option<PathBuf>,
    pub runtime_override: Option<RuntimeChoice>,
    pub release: bool,
    pub watch: bool,
    pub run_before_dev: bool,
    pub app_args: Vec<String>,
}

impl Default for DevOptions {
    fn default() -> Self {
        Self {
            manifest_path: None,
            runtime_override: None,
            release: false,
            watch: true,
            run_before_dev: true,
            app_args: Vec::new(),
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct PartialCargoToml {
    pub package: Option<PartialCargoPackage>,
    #[serde(default)]
    pub bin: Vec<PartialCargoBin>,
    pub features: BTreeMap<String, toml::Value>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct PartialCargoPackage {
    pub name: String,
}

#[derive(Debug, Deserialize)]
pub(crate) struct PartialCargoBin {
    pub name: String,
}

#[cfg(unix)]
mod unix_proc {
    use std::process::Child;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    static INTERRUPTED: AtomicBool = AtomicBool::new(false);

    struct SignalState {
        active: usize,
        prev_sigint: Option<libc::sigaction>,
        prev_sigterm: Option<libc::sigaction>,
    }

    static SIGNAL_STATE: Mutex<SignalState> = Mutex::new(SignalState {
        active: 0,
        prev_sigint: None,
        prev_sigterm: None,
    });

    extern "C" fn handle_termination_signal(_sig: libc::c_int) {
        INTERRUPTED.store(true, Ordering::SeqCst);
    }

    /// Reference-counted scoped guard that catches `SIGINT` and `SIGTERM` while `forge dev`
    /// manages a background process group. Caught handlers are automatically reset to `SIG_DFL`
    /// on `execve()`, so child `cargo` receives normal Ctrl+C termination while `forge dev`
    /// unwinds cleanly and drops `DevServerGuard` to terminate the background process group.
    pub(super) struct SignalGuard;

    impl SignalGuard {
        pub(super) fn install() -> Self {
            let mut state = SIGNAL_STATE.lock().unwrap_or_else(|e| e.into_inner());
            if state.active == 0 {
                INTERRUPTED.store(false, Ordering::SeqCst);
                // SAFETY: `handle_termination_signal` is async-signal-safe (single atomic store).
                unsafe {
                    let mut action: libc::sigaction = std::mem::zeroed();
                    action.sa_sigaction = handle_termination_signal as *const () as usize;
                    libc::sigemptyset(&mut action.sa_mask);
                    action.sa_flags = 0;

                    let mut prev_sigint: libc::sigaction = std::mem::zeroed();
                    if libc::sigaction(libc::SIGINT, &action, &mut prev_sigint) == 0 {
                        state.prev_sigint = Some(prev_sigint);
                    }
                    let mut prev_sigterm: libc::sigaction = std::mem::zeroed();
                    if libc::sigaction(libc::SIGTERM, &action, &mut prev_sigterm) == 0 {
                        state.prev_sigterm = Some(prev_sigterm);
                    }
                }
            }
            state.active += 1;
            Self
        }
    }

    impl Drop for SignalGuard {
        fn drop(&mut self) {
            let mut state = SIGNAL_STATE.lock().unwrap_or_else(|e| e.into_inner());
            state.active = state.active.saturating_sub(1);
            if state.active == 0 {
                // SAFETY: restoring previously saved `sigaction` structs.
                unsafe {
                    if let Some(prev) = state.prev_sigint.take() {
                        libc::sigaction(libc::SIGINT, &prev, std::ptr::null_mut());
                    }
                    if let Some(prev) = state.prev_sigterm.take() {
                        libc::sigaction(libc::SIGTERM, &prev, std::ptr::null_mut());
                    }
                }
            }
        }
    }

    pub(super) fn is_interrupted() -> bool {
        INTERRUPTED.load(Ordering::SeqCst)
    }

    pub(super) fn terminate_process_group(child: &mut Child) {
        let Ok(pgid) = libc::pid_t::try_from(child.id()) else {
            let _ = child.kill();
            let _ = child.wait();
            return;
        };

        // 1. Ask the entire process group (shell + npm + vite) to shut down gracefully.
        // SAFETY: negative pid targets the process group with id `pgid`.
        unsafe {
            libc::kill(-pgid, libc::SIGTERM);
        }

        // 2. Give descendants a brief grace window to exit cleanly.
        let deadline = Instant::now() + Duration::from_millis(500);
        while Instant::now() < deadline {
            let _ = child.try_wait();
            // `kill(-pgid, 0)` returns -1 with ESRCH once every process in the group has exited.
            let group_alive = unsafe { libc::kill(-pgid, 0) == 0 };
            if !group_alive {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }

        // 3. Force-kill any remaining stragglers in the process group.
        unsafe {
            libc::kill(-pgid, libc::SIGKILL);
        }

        // 4. Fallback kill (in case a custom runner did not create a process group) and reap.
        let _ = child.kill();
        let _ = child.wait();
    }
}

struct DevServerGuard {
    child: Option<Child>,
    #[cfg(unix)]
    _signal_guard: Option<unix_proc::SignalGuard>,
}

impl DevServerGuard {
    fn new(child: Option<Child>) -> Self {
        #[cfg(unix)]
        let signal_guard = child.as_ref().map(|_| unix_proc::SignalGuard::install());
        Self {
            child,
            #[cfg(unix)]
            _signal_guard: signal_guard,
        }
    }
}

fn terminate_managed_child(child: &mut Child) {
    #[cfg(unix)]
    {
        unix_proc::terminate_process_group(child);
    }
    #[cfg(windows)]
    {
        let _ = Command::new("taskkill")
            .args(["/PID", &child.id().to_string(), "/T", "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let _ = child.kill();
        let _ = child.wait();
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = child.kill();
        let _ = child.wait();
    }
}

impl Drop for DevServerGuard {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            terminate_managed_child(&mut child);
        }
    }
}

/// Validates `forge.toml`, optionally launches `[dev].before_dev_command`, enables live reload
/// and Rust auto-rebuild, provisions CEF when needed, and runs the project.
pub fn run_dev<P, R>(opts: &DevOptions, provisioner: &P, runner: &R) -> Result<()>
where
    P: CefProvisioner,
    R: ProcessRunner,
{
    let (manifest_file, project_root, parsed) = load_manifest(opts.manifest_path.as_deref())?;

    let has_dev_url = parsed
        .dev
        .url
        .as_ref()
        .is_some_and(|u| !u.trim().is_empty());

    if !has_dev_url {
        let assets_dir = if parsed.app.assets.is_absolute() {
            parsed.app.assets.clone()
        } else {
            project_root.join(&parsed.app.assets)
        };
        if !assets_dir.is_dir() {
            return Err(CliError::Manifest {
                path: manifest_file,
                message: format!(
                    "UI assets directory '{}' does not exist",
                    assets_dir.display()
                ),
            });
        }
    }

    let active_runtime = resolve_runtime(&parsed, opts.runtime_override);

    let cargo_toml_path = project_root.join("Cargo.toml");
    if !cargo_toml_path.is_file() {
        return Err(CliError::Manifest {
            path: cargo_toml_path,
            message: "Cargo.toml not found alongside forge.toml".into(),
        });
    }

    // Spawn frontend dev server (e.g. Vite) through the injected `ProcessRunner` seam.
    // Wrap the child in `DevServerGuard` immediately so timeouts or Ctrl+C during startup
    // still tear down the entire background process group.
    let timeout_secs = parsed.dev.dev_timeout_secs.unwrap_or(20);
    let _dev_server = if opts.run_before_dev
        && let Some(cmd_str) = parsed
            .dev
            .before_dev_command
            .as_deref()
            .filter(|s| !s.trim().is_empty())
    {
        let bg_spec = shell_command_spec(cmd_str, &project_root);
        let mut guard = DevServerGuard::new(runner.spawn_background(&bg_spec)?);
        if guard.child.is_some()
            && let Some(dev_url) = parsed.dev.url.as_deref().filter(|s| !s.trim().is_empty())
        {
            wait_for_dev_port(
                dev_url,
                Duration::from_secs(timeout_secs),
                guard.child.as_mut(),
            )?;
        }
        guard
    } else {
        DevServerGuard::new(None)
    };

    let feature_args = resolve_cargo_feature_args(&cargo_toml_path, active_runtime)?;
    let mut args = vec!["run".to_string()];
    args.extend(feature_args);
    if opts.release {
        args.push("--release".to_string());
    }
    if !opts.app_args.is_empty() {
        args.push("--".to_string());
        args.extend(opts.app_args.iter().cloned());
    }

    let mut env = BTreeMap::new();
    env.insert(
        "FORGE_MANIFEST_DIR".to_string(),
        project_root.to_string_lossy().into_owned(),
    );
    env.insert(
        "FORGE_RUNTIME".to_string(),
        active_runtime.as_str().to_string(),
    );
    env.insert("FORGE_DEV_WATCH".to_string(), "1".to_string());

    if let Some(dev_url) = parsed.dev.url.as_deref().filter(|s| !s.trim().is_empty()) {
        env.insert("FORGE_DEV_URL".to_string(), dev_url.trim().to_string());
    }

    let maybe_cef_dir = if active_runtime == RuntimeChoice::Cef {
        let cef_dir =
            provisioner.ensure_cef_ready_for_version(parsed.runtime.cef.version.as_deref())?;
        let cef_str = cef_dir.to_string_lossy().into_owned();
        env.insert("CEF_PATH".to_string(), cef_str.clone());
        inject_library_search_path(&mut env, &cef_str);
        Some(cef_dir)
    } else {
        None
    };

    #[cfg(target_os = "macos")]
    if active_runtime == RuntimeChoice::Cef
        && let Some(cef_dir) = maybe_cef_dir.as_deref()
    {
        return run_macos_cef_dev(
            &project_root,
            &cargo_toml_path,
            &parsed,
            opts,
            cef_dir,
            env,
            runner,
        );
    }
    #[cfg(not(target_os = "macos"))]
    let _ = maybe_cef_dir;

    let spec = CommandSpec {
        program: "cargo".to_string(),
        args,
        current_dir: project_root.clone(),
        env,
    };

    let smoke_test_active = std::env::var("FORGE_SMOKE_TEST").ok().as_deref() == Some("1");
    if opts.watch && !smoke_test_active {
        // Only engage watch mode when the runner supports managed foreground children.
        // Test runners return `Ok(None)` and fall back to synchronous `runner.run(&spec)`.
        if let Some(first_child) = runner.spawn_foreground(&spec)? {
            let (_watcher, change_rx) = start_rust_watcher(&project_root, &parsed.dev)?;
            return run_dev_watch_loop(first_child, &spec, runner, &change_rx);
        }
    }

    let code = runner.run(&spec)?;
    if code != 0 {
        return Err(CliError::ProcessFailed {
            command: format!("cargo {}", spec.args.join(" ")),
            code,
        });
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn run_macos_cef_dev<R: ProcessRunner>(
    project_root: &Path,
    cargo_toml_path: &Path,
    parsed: &Manifest,
    opts: &DevOptions,
    cef_dir: &Path,
    env: BTreeMap<String, String>,
    runner: &R,
) -> Result<()> {
    use crate::bundle::macos::cef_bundle::{MacCefBundleMeta, stage_macos_cef_dev_bundle};
    use crate::bundle::{infer_binary_name, resolve_cargo_target_dir};

    let cargo_meta = parse_cargo_toml(cargo_toml_path)?;
    let bin_name = infer_binary_name(&cargo_meta, &parsed.app.name);
    let feature_args = resolve_cargo_feature_args(cargo_toml_path, RuntimeChoice::Cef)?;
    let mut build_args = vec!["build".to_string()];
    build_args.extend(feature_args);
    if opts.release {
        build_args.push("--release".to_string());
    }

    let build_spec = CommandSpec {
        program: "cargo".to_string(),
        args: build_args,
        current_dir: project_root.to_path_buf(),
        env: env.clone(),
    };

    let profile = if opts.release { "release" } else { "debug" };
    let target_dir = resolve_cargo_target_dir(project_root);
    let built_binary = target_dir.join(profile).join(&bin_name);
    let staging_root = target_dir.join("forge-dev-cef");
    let meta = MacCefBundleMeta {
        bin_name: &bin_name,
        display_name: &parsed.window.title,
        identifier: &parsed.app.identifier,
        version: &parsed.app.version,
    };

    let build_and_stage = || -> Result<CommandSpec> {
        let code = runner.run(&build_spec)?;
        if code != 0 {
            return Err(CliError::ProcessFailed {
                command: format!("cargo {}", build_spec.args.join(" ")),
                code,
            });
        }
        let staged_exe = if built_binary.is_file() {
            stage_macos_cef_dev_bundle(&staging_root, &built_binary, cef_dir, &meta)?
        } else {
            // In mocked ProcessRunner tests where `cargo build` does not write a real binary,
            // fall back to the expected bundle executable path.
            staging_root
                .join(format!("{}.app", meta.display_name))
                .join("Contents/MacOS")
                .join(&bin_name)
        };
        Ok(CommandSpec {
            program: staged_exe.to_string_lossy().into_owned(),
            args: opts.app_args.clone(),
            current_dir: project_root.to_path_buf(),
            env: env.clone(),
        })
    };

    let run_spec = build_and_stage()?;
    let smoke_test_active = std::env::var("FORGE_SMOKE_TEST").ok().as_deref() == Some("1");
    if opts.watch && !smoke_test_active {
        if let Some(first_child) = runner.spawn_foreground(&run_spec)? {
            let (_watcher, change_rx) = start_rust_watcher(project_root, &parsed.dev)?;
            let _signal_guard = unix_proc::SignalGuard::install();
            let mut running = Some(DevServerGuard::new(Some(first_child)));

            loop {
                if unix_proc::is_interrupted() {
                    drop(running.take());
                    return Ok(());
                }

                let mut restart_requested = false;
                while change_rx.try_recv().is_ok() {
                    restart_requested = true;
                }

                if restart_requested {
                    eprintln!(
                        "[forge dev] Rust source changed — rebuilding macOS CEF bundle and restarting app..."
                    );
                    drop(running.take());
                    match build_and_stage() {
                        Ok(next_spec) => match runner.spawn_foreground(&next_spec)? {
                            Some(child) => running = Some(DevServerGuard::new(Some(child))),
                            None => return Ok(()),
                        },
                        Err(err) => {
                            eprintln!(
                                "[forge dev] rebuild failed ({err}) — watching for Rust changes..."
                            );
                        }
                    }
                    continue;
                }

                if let Some(guard) = running.as_mut()
                    && let Some(child) = guard.child.as_mut()
                    && let Ok(Some(status)) = child.try_wait()
                {
                    guard.child = None;
                    running = None;
                    if status.success() || unix_proc::is_interrupted() {
                        return Ok(());
                    }
                    eprintln!(
                        "[forge dev] app exited with status {} — watching for Rust changes to rebuild...",
                        status.code().unwrap_or(1)
                    );
                }

                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }

    let code = runner.run(&run_spec)?;
    if code != 0 {
        return Err(CliError::ProcessFailed {
            command: run_spec.program,
            code,
        });
    }
    Ok(())
}

fn run_dev_watch_loop<R: ProcessRunner>(
    first_child: Child,
    spec: &CommandSpec,
    runner: &R,
    change_rx: &mpsc::Receiver<()>,
) -> Result<()> {
    #[cfg(unix)]
    let _signal_guard = unix_proc::SignalGuard::install();

    let mut running = Some(DevServerGuard::new(Some(first_child)));

    loop {
        #[cfg(unix)]
        if unix_proc::is_interrupted() {
            drop(running.take());
            return Ok(());
        }

        // Drain any coalesced change events.
        let mut restart_requested = false;
        while change_rx.try_recv().is_ok() {
            restart_requested = true;
        }

        if restart_requested {
            eprintln!("[forge dev] Rust source changed — rebuilding and restarting app...");
            drop(running.take());
            match runner.spawn_foreground(spec)? {
                Some(child) => running = Some(DevServerGuard::new(Some(child))),
                None => return Ok(()),
            }
            continue;
        }

        if let Some(guard) = running.as_mut()
            && let Some(child) = guard.child.as_mut()
        {
            match child.try_wait() {
                Ok(Some(status)) => {
                    // Direct child already exited; clear without killing.
                    guard.child = None;
                    running = None;
                    if status.success() {
                        // User closed the app window normally -> exit `forge dev` cleanly.
                        return Ok(());
                    }
                    #[cfg(unix)]
                    if unix_proc::is_interrupted() {
                        return Ok(());
                    }
                    eprintln!(
                        "[forge dev] app exited with status {} — watching for Rust changes to rebuild...",
                        status.code().unwrap_or(1)
                    );
                }
                Ok(None) => {}
                Err(_) => {}
            }
        }

        std::thread::sleep(Duration::from_millis(50));
    }
}

const DEFAULT_WATCH_PATHS: &[&str] = &["src", "Cargo.toml", "Cargo.lock", "forge.toml"];
const DEFAULT_IGNORE_SEGMENTS: &[&str] = &["target", "dist", "node_modules", ".git"];

fn should_ignore_watch_path(path: &Path, extra_ignores: &[String]) -> bool {
    if let Some(name) = path.file_name().and_then(|n| n.to_str())
        && (name.ends_with('~')
            || name.ends_with(".swp")
            || name.ends_with(".swo")
            || name.ends_with(".tmp")
            || name.starts_with(".#"))
    {
        return true;
    }

    for comp in path.components() {
        if let Some(seg) = comp.as_os_str().to_str() {
            if DEFAULT_IGNORE_SEGMENTS.contains(&seg) {
                return true;
            }
            if extra_ignores.iter().any(|ig| ig.trim() == seg) {
                return true;
            }
        }
    }
    false
}

fn start_rust_watcher(
    project_root: &Path,
    dev_cfg: &DevConfig,
) -> Result<(RecommendedWatcher, mpsc::Receiver<()>)> {
    let (raw_tx, raw_rx) = mpsc::channel::<()>();
    let (debounced_tx, debounced_rx) = mpsc::channel::<()>();
    let extra_ignores = dev_cfg.ignore_paths.clone();

    let mut watcher = notify::recommended_watcher(move |res: notify::Result<Event>| {
        let Ok(event) = res else {
            return;
        };
        let interesting = matches!(
            event.kind,
            EventKind::Modify(_) | EventKind::Create(_) | EventKind::Remove(_)
        );
        if !interesting {
            return;
        }
        let any_relevant = event
            .paths
            .iter()
            .any(|p| !should_ignore_watch_path(p, &extra_ignores));
        if any_relevant {
            let _ = raw_tx.send(());
        }
    })
    .map_err(|e| CliError::Io {
        path: project_root.to_path_buf(),
        message: format!("failed to initialize Rust file watcher: {e}"),
    })?;

    let watch_entries: Vec<PathBuf> = if dev_cfg.watch_paths.is_empty() {
        DEFAULT_WATCH_PATHS
            .iter()
            .map(|rel| project_root.join(rel))
            .collect()
    } else {
        dev_cfg
            .watch_paths
            .iter()
            .map(|p| {
                let path = PathBuf::from(p);
                if path.is_absolute() {
                    path
                } else {
                    project_root.join(path)
                }
            })
            .collect()
    };

    for target in watch_entries {
        if target.exists() {
            let mode = if target.is_dir() {
                RecursiveMode::Recursive
            } else {
                RecursiveMode::NonRecursive
            };
            let _ = watcher.watch(&target, mode);
        }
    }

    // Coalesce rapid editor save bursts into a single restart trigger after 250ms of quiet.
    std::thread::spawn(move || {
        let debounce = Duration::from_millis(250);
        while raw_rx.recv().is_ok() {
            while raw_rx.recv_timeout(debounce).is_ok() {}
            if debounced_tx.send(()).is_err() {
                break;
            }
        }
    });

    Ok((watcher, debounced_rx))
}

pub(crate) fn load_manifest(manifest_opt: Option<&Path>) -> Result<(PathBuf, PathBuf, Manifest)> {
    let manifest_file = match manifest_opt {
        Some(p) => {
            if p.is_dir() {
                p.join("forge.toml")
            } else {
                p.to_path_buf()
            }
        }
        None => PathBuf::from("forge.toml"),
    };

    if !manifest_file.is_file() {
        return Err(CliError::Manifest {
            path: manifest_file,
            message:
                "manifest file not found (run inside a FORGE project or pass `--manifest-path`)"
                    .into(),
        });
    }

    let manifest_file = manifest_file.canonicalize().map_err(|e| CliError::Io {
        path: manifest_file,
        message: format!("failed to resolve manifest path: {e}"),
    })?;
    let project_root = manifest_file
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| CliError::Manifest {
            path: manifest_file.clone(),
            message: "manifest has no parent directory".into(),
        })?;

    let parsed = Manifest::load(&manifest_file).map_err(|e| CliError::Manifest {
        path: manifest_file.clone(),
        message: e.to_string(),
    })?;

    Ok((manifest_file, project_root, parsed))
}

pub(crate) fn resolve_runtime(
    parsed: &Manifest,
    override_choice: Option<RuntimeChoice>,
) -> RuntimeChoice {
    override_choice.unwrap_or_else(|| RuntimeChoice::from(parsed.runtime.resolve_for_current_os()))
}

pub(crate) fn resolve_cargo_feature_args(
    cargo_toml_path: &Path,
    runtime: RuntimeChoice,
) -> Result<Vec<String>> {
    let parsed = parse_cargo_toml(cargo_toml_path)?;
    let rt_name = runtime.as_str();
    if parsed.features.contains_key(rt_name) {
        Ok(vec![
            "--no-default-features".to_string(),
            "--features".to_string(),
            rt_name.to_string(),
        ])
    } else {
        Ok(vec!["--features".to_string(), format!("forge/{rt_name}")])
    }
}

pub(crate) fn parse_cargo_toml(cargo_toml_path: &Path) -> Result<PartialCargoToml> {
    let content = fs::read_to_string(cargo_toml_path).map_err(|e| CliError::Io {
        path: cargo_toml_path.to_path_buf(),
        message: format!("failed to read Cargo.toml: {e}"),
    })?;
    toml::from_str(&content).map_err(|e| CliError::Manifest {
        path: cargo_toml_path.to_path_buf(),
        message: format!("invalid Cargo.toml: {e}"),
    })
}

pub(crate) fn inject_library_search_path(env: &mut BTreeMap<String, String>, cef_dir: &str) {
    #[cfg(target_os = "windows")]
    const LOADER_VAR: &str = "PATH";
    #[cfg(target_os = "windows")]
    const SEP: &str = ";";

    #[cfg(target_os = "macos")]
    const LOADER_VAR: &str = "DYLD_FALLBACK_LIBRARY_PATH";
    #[cfg(target_os = "macos")]
    const SEP: &str = ":";

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    const LOADER_VAR: &str = "LD_LIBRARY_PATH";
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    const SEP: &str = ":";

    let combined = match std::env::var(LOADER_VAR) {
        Ok(existing) if !existing.is_empty() => format!("{cef_dir}{SEP}{existing}"),
        _ => cef_dir.to_string(),
    };
    env.insert(LOADER_VAR.to_string(), combined);
}

pub(crate) fn shell_command_spec(cmd_line: &str, cwd: &Path) -> CommandSpec {
    #[cfg(target_os = "windows")]
    let (program, args) = (
        "cmd".to_string(),
        vec!["/C".to_string(), cmd_line.to_string()],
    );
    #[cfg(not(target_os = "windows"))]
    let (program, args) = (
        "sh".to_string(),
        vec!["-c".to_string(), cmd_line.to_string()],
    );

    CommandSpec {
        program,
        args,
        current_dir: cwd.to_path_buf(),
        env: BTreeMap::new(),
    }
}

fn wait_for_dev_port(
    dev_url: &str,
    timeout: Duration,
    mut bg_child: Option<&mut Child>,
) -> Result<()> {
    let stripped = dev_url
        .trim()
        .trim_start_matches("http://")
        .trim_start_matches("https://");
    let host_port = stripped.split('/').next().unwrap_or("127.0.0.1:5173");
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        #[cfg(unix)]
        if unix_proc::is_interrupted() {
            return Err(CliError::InvalidArgument(
                "interrupted while waiting for frontend dev server".into(),
            ));
        }
        if let Some(child) = bg_child.as_deref_mut()
            && let Ok(Some(status)) = child.try_wait()
        {
            return Err(CliError::ProcessFailed {
                command: format!("before_dev_command (expected {dev_url})"),
                code: status.code().unwrap_or(1),
            });
        }
        if TcpStream::connect(host_port).is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(120));
    }
    Err(CliError::InvalidArgument(format!(
        "frontend dev server at '{dev_url}' did not accept connections within {}s",
        timeout.as_secs()
    )))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn pid_is_alive(pid: u32) -> bool {
        let Ok(raw_pid) = libc::pid_t::try_from(pid) else {
            return false;
        };
        unsafe { libc::kill(raw_pid, 0) == 0 }
    }

    fn wait_for_pid_file(pid_file: &Path, timeout: Duration) -> u32 {
        let deadline = Instant::now() + timeout;
        loop {
            if let Ok(content) = fs::read_to_string(pid_file)
                && let Ok(pid) = content.trim().parse::<u32>()
            {
                return pid;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for grandchild PID file at '{}' (stdin may have blocked)",
                pid_file.display()
            );
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    #[test]
    fn dropping_dev_server_guard_terminates_grandchild_processes_and_detaches_stdin() {
        let temp = tempfile::tempdir().unwrap();
        let pid_file = temp.path().join("grandchild.pid");
        let stdin_file = temp.path().join("stdin.txt");

        let cmd = format!(
            "if read -r _line; then echo readable > '{stdin}'; else echo eof > '{stdin}'; fi; \
             sleep 60 & echo $! > '{pid}'; wait",
            stdin = stdin_file.display(),
            pid = pid_file.display(),
        );

        let runner = OsProcessRunner;
        let spec = shell_command_spec(&cmd, temp.path());
        let child = runner
            .spawn_background(&spec)
            .expect("spawn_background should succeed")
            .expect("OsProcessRunner should return Some(Child)");

        let guard = DevServerGuard::new(Some(child));
        let grandchild_pid = wait_for_pid_file(&pid_file, Duration::from_secs(2));

        assert!(
            pid_is_alive(grandchild_pid),
            "grandchild process {grandchild_pid} should be alive before dropping guard"
        );
        assert_eq!(
            fs::read_to_string(&stdin_file).unwrap().trim(),
            "eof",
            "background dev server stdin should be detached (Stdio::null)"
        );

        // Drop the guard — this must terminate both `sh` and its grandchild `sleep 60`.
        drop(guard);

        let kill_deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < kill_deadline && pid_is_alive(grandchild_pid) {
            std::thread::sleep(Duration::from_millis(25));
        }

        let still_alive = pid_is_alive(grandchild_pid);
        if still_alive && let Ok(raw_pid) = libc::pid_t::try_from(grandchild_pid) {
            unsafe {
                libc::kill(raw_pid, libc::SIGKILL);
            }
        }
        assert!(
            !still_alive,
            "grandchild process {grandchild_pid} survived DevServerGuard::drop (orphaned!)"
        );
    }

    #[test]
    fn dropping_dev_server_guard_force_kills_sigterm_ignoring_grandchild() {
        let temp = tempfile::tempdir().unwrap();
        let pid_file = temp.path().join("stubborn.pid");

        // Spawn a grandchild shell that ignores SIGTERM to verify SIGTERM -> SIGKILL escalation.
        let cmd = format!(
            "sh -c 'trap \"\" TERM; echo $$ > \"{pid}\"; sleep 60' & wait",
            pid = pid_file.display(),
        );

        let runner = OsProcessRunner;
        let spec = shell_command_spec(&cmd, temp.path());
        let child = runner
            .spawn_background(&spec)
            .expect("spawn_background should succeed")
            .expect("OsProcessRunner should return Some(Child)");

        let guard = DevServerGuard::new(Some(child));
        let grandchild_pid = wait_for_pid_file(&pid_file, Duration::from_secs(2));
        assert!(pid_is_alive(grandchild_pid));

        drop(guard);

        let kill_deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < kill_deadline && pid_is_alive(grandchild_pid) {
            std::thread::sleep(Duration::from_millis(25));
        }

        let still_alive = pid_is_alive(grandchild_pid);
        if still_alive && let Ok(raw_pid) = libc::pid_t::try_from(grandchild_pid) {
            unsafe {
                libc::kill(raw_pid, libc::SIGKILL);
            }
        }
        assert!(
            !still_alive,
            "SIGTERM-ignoring grandchild {grandchild_pid} should be force-killed via SIGKILL"
        );
    }

    #[test]
    fn wait_for_dev_port_fails_fast_when_dev_server_exits_early() {
        let temp = tempfile::tempdir().unwrap();
        let runner = OsProcessRunner;
        let spec = shell_command_spec("exit 42", temp.path());
        let mut child = runner.spawn_background(&spec).unwrap().unwrap();

        let started = Instant::now();
        let err = wait_for_dev_port(
            "http://127.0.0.1:1",
            Duration::from_secs(10),
            Some(&mut child),
        )
        .expect_err("should fail immediately when before_dev_command exits");

        assert!(
            started.elapsed() < Duration::from_secs(2),
            "expected fail-fast error, took {:?}",
            started.elapsed()
        );
        match err {
            CliError::ProcessFailed { code, .. } => assert_eq!(code, 42),
            other => panic!("expected ProcessFailed(42), got {other:?}"),
        }
    }

    #[test]
    fn watch_loop_restarts_app_on_change_retries_compile_error_and_exits_on_zero() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        struct ScriptedWatchRunner {
            spawns: AtomicUsize,
            cwd: PathBuf,
        }

        impl ProcessRunner for ScriptedWatchRunner {
            fn run(&self, _spec: &CommandSpec) -> Result<i32> {
                Ok(0)
            }

            fn spawn_foreground(&self, _spec: &CommandSpec) -> Result<Option<Child>> {
                let n = self.spawns.fetch_add(1, Ordering::SeqCst);
                let cmd = match n {
                    // 1st run: stays alive until watch event triggers restart
                    0 => "sleep 60",
                    // 2nd run: simulates compile error (non-zero exit)
                    1 => "exit 101",
                    // 3rd run: simulates user closing app normally (exit 0)
                    _ => "exit 0",
                };
                let spec = shell_command_spec(cmd, &self.cwd);
                OsProcessRunner.spawn_foreground(&spec)
            }
        }

        let temp = tempfile::tempdir().unwrap();
        let runner = ScriptedWatchRunner {
            spawns: AtomicUsize::new(0),
            cwd: temp.path().to_path_buf(),
        };
        let dummy_spec = CommandSpec {
            program: "cargo".into(),
            args: vec!["run".into()],
            current_dir: temp.path().to_path_buf(),
            env: BTreeMap::new(),
        };

        let first = runner.spawn_foreground(&dummy_spec).unwrap().unwrap();
        let (tx, rx) = mpsc::channel();

        // Trigger 1st restart (kills `sleep 60` -> launches failing build `exit 101`),
        // then trigger 2nd restart (launches `exit 0` -> exits watch loop cleanly).
        let driver = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(120));
            let _ = tx.send(());
            std::thread::sleep(Duration::from_millis(250));
            let _ = tx.send(());
        });

        run_dev_watch_loop(first, &dummy_spec, &runner, &rx)
            .expect("watch loop should exit cleanly after exit 0");
        driver.join().unwrap();

        assert_eq!(runner.spawns.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn should_ignore_watch_path_filters_target_and_editor_swaps() {
        let extra = vec!["generated".to_string()];
        assert!(should_ignore_watch_path(
            Path::new("/proj/target/debug/app"),
            &extra
        ));
        assert!(should_ignore_watch_path(
            Path::new("/proj/src/main.rs.swp"),
            &extra
        ));
        assert!(should_ignore_watch_path(
            Path::new("/proj/generated/schema.rs"),
            &extra
        ));
        assert!(!should_ignore_watch_path(
            Path::new("/proj/src/main.rs"),
            &extra
        ));
        assert!(!should_ignore_watch_path(
            Path::new("/proj/Cargo.toml"),
            &extra
        ));
    }
}
