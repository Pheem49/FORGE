use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::config::{AppConfig, ShellCommandRule};
use crate::error::{ForgeError, codes};
use crate::impl_forge_schema;
use crate::sandbox::Sandbox;
use crate::{App, Plugin, State};

const MAX_SHELL_OUTPUT_BYTES: usize = 4 * 1024 * 1024;
const DEFAULT_SHELL_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ShellInvokeReq {
    pub name: String,
    #[serde(default)]
    pub args: Option<Vec<String>>,
}

impl_forge_schema!(struct ShellInvokeReq {
    name: String,
    args?: Vec<String>,
});

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct ShellOutput {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl_forge_schema!(
    struct ShellOutput {
        code: i32,
        stdout: String,
        stderr: String,
    }
);

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct ShellSpawnResult {
    pub pid: u32,
}

impl_forge_schema!(
    struct ShellSpawnResult {
        pid: u32,
    }
);

/// Validated, shell-free subprocess specification produced after matching `[shell.commands]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedShellCall {
    pub name: String,
    pub program: PathBuf,
    pub args: Vec<String>,
    pub sidecar: bool,
}

/// Seam for executing or spawning validated `[shell.commands]` rules.
pub trait ShellExecutor: Send + Sync + 'static {
    fn execute(&self, call: &ResolvedShellCall) -> Result<ShellOutput, ForgeError>;
    fn spawn(&self, call: &ResolvedShellCall) -> Result<u32, ForgeError>;
}

/// Default OS subprocess executor invoking `std::process::Command` directly (never `/bin/sh -c`
/// or `cmd.exe /C`), capping captured output at 4 MiB and enforcing an execution timeout.
#[derive(Clone, Debug)]
pub struct OsShellExecutor {
    timeout: Duration,
}

impl Default for OsShellExecutor {
    fn default() -> Self {
        Self {
            timeout: DEFAULT_SHELL_TIMEOUT,
        }
    }
}

impl OsShellExecutor {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }
}

impl ShellExecutor for OsShellExecutor {
    fn execute(&self, call: &ResolvedShellCall) -> Result<ShellOutput, ForgeError> {
        let mut child = Command::new(&call.program)
            .args(&call.args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| {
                ForgeError::internal(
                    codes::IO_ERROR,
                    format!("failed to execute '{}': {e}", call.name),
                )
            })?;

        let stdout_pipe = child.stdout.take();
        let stderr_pipe = child.stderr.take();

        let out_handle = std::thread::spawn(move || read_capped_stream(stdout_pipe));
        let err_handle = std::thread::spawn(move || read_capped_stream(stderr_pipe));

        let deadline = Instant::now() + self.timeout;
        let status = loop {
            match child.try_wait() {
                Ok(Some(st)) => break st,
                Ok(None) => {
                    if Instant::now() >= deadline {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err(ForgeError::internal(
                            codes::IO_ERROR,
                            format!(
                                "shell command '{}' timed out after {}ms",
                                call.name,
                                self.timeout.as_millis()
                            ),
                        ));
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(e) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(ForgeError::internal(
                        codes::IO_ERROR,
                        format!("failed waiting on '{}': {e}", call.name),
                    ));
                }
            }
        };

        let stdout_bytes = out_handle
            .join()
            .map_err(|_| ForgeError::internal(codes::IO_ERROR, "stdout reader panicked"))??;
        let stderr_bytes = err_handle
            .join()
            .map_err(|_| ForgeError::internal(codes::IO_ERROR, "stderr reader panicked"))??;

        Ok(ShellOutput {
            code: status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&stdout_bytes).into_owned(),
            stderr: String::from_utf8_lossy(&stderr_bytes).into_owned(),
        })
    }

    fn spawn(&self, call: &ResolvedShellCall) -> Result<u32, ForgeError> {
        let mut child = Command::new(&call.program)
            .args(&call.args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| {
                ForgeError::internal(
                    codes::IO_ERROR,
                    format!("failed to spawn '{}': {e}", call.name),
                )
            })?;
        let pid = child.id();
        // Reap detached child asynchronously to prevent zombie processes on Unix.
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(pid)
    }
}

fn read_capped_stream<R: Read>(stream: Option<R>) -> Result<Vec<u8>, ForgeError> {
    let Some(reader) = stream else {
        return Ok(Vec::new());
    };
    let mut buf = Vec::new();
    reader
        .take((MAX_SHELL_OUTPUT_BYTES + 1) as u64)
        .read_to_end(&mut buf)
        .map_err(|e| ForgeError::internal(codes::IO_ERROR, format!("pipe read failed: {e}")))?;
    if buf.len() > MAX_SHELL_OUTPUT_BYTES {
        return Err(ForgeError::internal(
            codes::IO_ERROR,
            format!("subprocess output exceeded {MAX_SHELL_OUTPUT_BYTES} byte safety limit"),
        ));
    }
    Ok(buf)
}

/// Deterministic [`ShellExecutor`] test double recording all validated calls without spawning OS processes.
#[derive(Clone)]
pub struct RecordedShellExecutor {
    calls: Arc<Mutex<Vec<ResolvedShellCall>>>,
    canned_output: ShellOutput,
    canned_pid: u32,
}

impl Default for RecordedShellExecutor {
    fn default() -> Self {
        Self::new()
    }
}

impl RecordedShellExecutor {
    pub fn new() -> Self {
        Self {
            calls: Arc::new(Mutex::new(Vec::new())),
            canned_output: ShellOutput {
                code: 0,
                stdout: String::new(),
                stderr: String::new(),
            },
            canned_pid: 4242,
        }
    }

    pub fn with_output(
        mut self,
        code: i32,
        stdout: impl Into<String>,
        stderr: impl Into<String>,
    ) -> Self {
        self.canned_output = ShellOutput {
            code,
            stdout: stdout.into(),
            stderr: stderr.into(),
        };
        self
    }

    pub fn with_pid(mut self, pid: u32) -> Self {
        self.canned_pid = pid;
        self
    }

    pub fn calls(&self) -> Vec<ResolvedShellCall> {
        self.calls.lock().map(|g| g.clone()).unwrap_or_default()
    }
}

impl ShellExecutor for RecordedShellExecutor {
    fn execute(&self, call: &ResolvedShellCall) -> Result<ShellOutput, ForgeError> {
        if let Ok(mut guard) = self.calls.lock() {
            guard.push(call.clone());
        }
        Ok(self.canned_output.clone())
    }

    fn spawn(&self, call: &ResolvedShellCall) -> Result<u32, ForgeError> {
        if let Ok(mut guard) = self.calls.lock() {
            guard.push(call.clone());
        }
        Ok(self.canned_pid)
    }
}

struct ShellState {
    executor: Arc<dyn ShellExecutor>,
    explicit_sidecar_dir: Option<PathBuf>,
}

/// Capability-scoped subprocess & sidecar execution plugin (`shell.execute`, `shell.spawn`).
///
/// Only logical command names explicitly declared in `[shell.commands]` (`forge.toml`) can be
/// invoked, and dynamic caller arguments are substituted strictly into `"${arg}"` slots with
/// leading `'-'` flag injection blocked by default (`allow_flags = false`).
pub struct ShellPlugin {
    executor: Arc<dyn ShellExecutor>,
    explicit_sidecar_dir: Option<PathBuf>,
}

impl Default for ShellPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl ShellPlugin {
    pub fn new() -> Self {
        Self {
            executor: Arc::new(OsShellExecutor::new()),
            explicit_sidecar_dir: None,
        }
    }

    pub fn with_executor(mut self, executor: impl ShellExecutor) -> Self {
        self.executor = Arc::new(executor);
        self
    }

    /// Overrides the directory used to confine `sidecar = true` binaries (defaults to `current_exe().parent()`).
    pub fn with_sidecar_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.explicit_sidecar_dir = Some(dir.into());
        self
    }
}

impl Plugin for ShellPlugin {
    fn apply(self, app: App) -> App {
        let executor = self.executor;
        let explicit_sidecar_dir = self.explicit_sidecar_dir;
        app.setup(move |ctx| {
            ctx.insert_state(ShellState {
                executor,
                explicit_sidecar_dir,
            });
            Ok(())
        })
        .command_typed("shell.execute", shell_execute)
        .command_typed("shell.spawn", shell_spawn)
    }
}

fn resolve_shell_call(
    rules: &[ShellCommandRule],
    explicit_sidecar_dir: Option<&std::path::Path>,
    req: &ShellInvokeReq,
) -> Result<ResolvedShellCall, ForgeError> {
    let requested_name = req.name.trim();
    if requested_name.is_empty() || req.name.contains('\0') {
        return Err(ForgeError::bad_request(
            codes::INVALID_PAYLOAD,
            "shell command name must be a non-empty string without null bytes",
        ));
    }

    let rule = rules
        .iter()
        .find(|r| r.name == requested_name)
        .ok_or_else(|| {
            ForgeError::forbidden(
                codes::PERMISSION_DENIED,
                format!("shell command '{requested_name}' is not declared in [shell.commands]"),
            )
        })?;

    let prog_lossy = rule.program.to_string_lossy();
    if prog_lossy.trim().is_empty() || prog_lossy.contains('\0') {
        return Err(ForgeError::internal(
            codes::APP_ERROR,
            format!(
                "shell command '{}' has an empty or invalid program path",
                rule.name
            ),
        ));
    }

    let placeholder_count = rule.args.iter().filter(|a| a.as_str() == "${arg}").count();
    let supplied = req.args.as_deref().unwrap_or(&[]);
    if supplied.len() != placeholder_count {
        return Err(ForgeError::bad_request(
            codes::INVALID_PAYLOAD,
            format!(
                "shell command '{}' expects {placeholder_count} positional argument(s), got {}",
                rule.name,
                supplied.len()
            ),
        ));
    }

    let mut supplied_iter = supplied.iter();
    let mut resolved_args = Vec::with_capacity(rule.args.len());
    for template in &rule.args {
        if template == "${arg}" {
            let val = supplied_iter.next().expect("checked length above");
            if val.contains('\0') {
                return Err(ForgeError::bad_request(
                    codes::INVALID_PAYLOAD,
                    "shell arguments must not contain null bytes",
                ));
            }
            if !rule.allow_flags && val.trim_start().starts_with('-') {
                return Err(ForgeError::bad_request(
                    codes::INVALID_PAYLOAD,
                    format!(
                        "argument '{val}' starts with '-' but allow_flags = false for '{}'",
                        rule.name
                    ),
                ));
            }
            resolved_args.push(val.clone());
        } else {
            resolved_args.push(template.clone());
        }
    }

    let resolved_program = if rule.sidecar {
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
        let rel = rule.program.to_str().ok_or_else(|| {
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
        rule.program.clone()
    };

    Ok(ResolvedShellCall {
        name: rule.name.clone(),
        program: resolved_program,
        args: resolved_args,
        sidecar: rule.sidecar,
    })
}

async fn shell_execute(
    cfg: AppConfig,
    state: State<ShellState>,
    req: ShellInvokeReq,
) -> Result<ShellOutput, ForgeError> {
    let call = resolve_shell_call(
        &cfg.shell.commands,
        state.explicit_sidecar_dir.as_deref(),
        &req,
    )?;
    let executor = Arc::clone(&state.executor);
    tokio::task::spawn_blocking(move || executor.execute(&call))
        .await
        .map_err(|e| ForgeError::internal(codes::APP_ERROR, format!("shell task failed: {e}")))?
}

async fn shell_spawn(
    cfg: AppConfig,
    state: State<ShellState>,
    req: ShellInvokeReq,
) -> Result<ShellSpawnResult, ForgeError> {
    let call = resolve_shell_call(
        &cfg.shell.commands,
        state.explicit_sidecar_dir.as_deref(),
        &req,
    )?;
    let executor = Arc::clone(&state.executor);
    let pid = tokio::task::spawn_blocking(move || executor.spawn(&call))
        .await
        .map_err(|e| ForgeError::internal(codes::APP_ERROR, format!("shell task failed: {e}")))??;
    Ok(ShellSpawnResult { pid })
}
