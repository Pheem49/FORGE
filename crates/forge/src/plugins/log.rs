use std::backtrace::Backtrace;
use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{Error, ForgeError, codes};
use crate::manifest::{LogLevel, LoggingConfig};
use crate::sandbox::Sandbox;
use crate::{App, Plugin, State, impl_forge_schema};

const MAX_RING_BUFFER_ENTRIES: usize = 500;
const LOG_FILE_NAME: &str = "app.log";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LogEntry {
    pub timestamp_ms: u64,
    pub level: LogLevel,
    pub target: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fields: Option<Value>,
}

impl_forge_schema!(struct LogEntry {
    timestamp_ms: u64,
    level: LogLevel,
    target: String,
    message: String,
    fields?: Value,
});

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct LogWriteReq {
    pub level: LogLevel,
    #[serde(default)]
    pub target: Option<String>,
    pub message: String,
    #[serde(default)]
    pub fields: Option<Value>,
}

impl_forge_schema!(struct LogWriteReq {
    level: LogLevel,
    target?: String,
    message: String,
    fields?: Value,
});

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct LogRecentReq {
    #[serde(default)]
    pub limit: Option<usize>,
}

impl_forge_schema!(struct LogRecentReq {
    limit?: usize,
});

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct LogPathRes {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir: Option<String>,
}

impl_forge_schema!(struct LogPathRes {
    dir?: String,
});

/// Seam for persisting structured log records and crash reports.
pub trait LogSink: Send + Sync + 'static {
    fn write_entry(&self, entry: &LogEntry, formatted_line: &str);
    fn flush(&self);
    fn log_dir(&self) -> Option<PathBuf> {
        None
    }
    fn write_crash_report(
        &self,
        _filename: &str,
        _report: &str,
    ) -> Result<Option<PathBuf>, String> {
        Ok(None)
    }
}

/// Canonical sandboxed rolling-file log sink (`app.log` -> `app.log.1..N` + `crashes/`).
pub struct RollingFileLogSink {
    sandbox: Sandbox,
    max_file_bytes: u64,
    max_files: usize,
    writer: Mutex<Option<BufWriter<File>>>,
}

impl RollingFileLogSink {
    pub fn new(
        root_dir: impl AsRef<Path>,
        max_file_bytes: u64,
        max_files: usize,
    ) -> std::io::Result<Self> {
        let sandbox = Sandbox::new(root_dir)?;
        let sink = Self {
            sandbox,
            max_file_bytes: max_file_bytes.max(1024),
            max_files: max_files.max(1),
            writer: Mutex::new(None),
        };
        Ok(sink)
    }

    pub fn default_log_dir(identifier: &str) -> PathBuf {
        let safe_id: String = identifier
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let base = dirs::data_local_dir().unwrap_or_else(std::env::temp_dir);
        base.join(if safe_id.is_empty() {
            "forge-app"
        } else {
            &safe_id
        })
        .join("logs")
    }

    fn open_active_writer(&self) -> std::io::Result<BufWriter<File>> {
        let path = self
            .sandbox
            .prepare_write_path(LOG_FILE_NAME)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::PermissionDenied, e.message))?;
        let file = OpenOptions::new().create(true).append(true).open(path)?;
        Ok(BufWriter::new(file))
    }

    fn rotate_if_needed(&self, guard: &mut Option<BufWriter<File>>, incoming_bytes: u64) {
        let Ok(active_path) = self.sandbox.prepare_write_path(LOG_FILE_NAME) else {
            return;
        };
        let current_len = std::fs::metadata(&active_path)
            .map(|m| m.len())
            .unwrap_or(0);
        if current_len.saturating_add(incoming_bytes) <= self.max_file_bytes {
            return;
        }

        if let Some(mut w) = guard.take() {
            let _ = w.flush();
        }

        for idx in (1..self.max_files).rev() {
            let src_name = format!("{LOG_FILE_NAME}.{idx}");
            let dst_name = format!("{LOG_FILE_NAME}.{}", idx + 1);
            if let (Ok(src), Ok(dst)) = (
                self.sandbox.resolve_existing_file(&src_name),
                self.sandbox.prepare_write_path(&dst_name),
            ) {
                let _ = std::fs::rename(src, dst);
            }
        }

        if let (Ok(src), Ok(dst)) = (
            self.sandbox.resolve_existing_file(LOG_FILE_NAME),
            self.sandbox
                .prepare_write_path(&format!("{LOG_FILE_NAME}.1")),
        ) {
            let _ = std::fs::rename(src, dst);
        }
    }
}

impl LogSink for RollingFileLogSink {
    fn write_entry(&self, _entry: &LogEntry, formatted_line: &str) {
        let Ok(mut guard) = self.writer.lock() else {
            return;
        };
        let line_bytes = formatted_line.len() as u64 + 1;
        if let Some(w) = guard.as_mut() {
            let _ = w.flush();
        }
        self.rotate_if_needed(&mut guard, line_bytes);
        if guard.is_none() {
            *guard = self.open_active_writer().ok();
        }
        if let Some(w) = guard.as_mut() {
            let _ = writeln!(w, "{formatted_line}");
            let _ = w.flush();
        }
    }

    fn flush(&self) {
        if let Ok(mut guard) = self.writer.lock()
            && let Some(w) = guard.as_mut()
        {
            let _ = w.flush();
        }
    }

    fn log_dir(&self) -> Option<PathBuf> {
        Some(self.sandbox.root().to_path_buf())
    }

    fn write_crash_report(&self, filename: &str, report: &str) -> Result<Option<PathBuf>, String> {
        let rel = format!("crashes/{filename}");
        let dest = self
            .sandbox
            .prepare_write_path(&rel)
            .map_err(|e| e.message)?;
        std::fs::write(&dest, report.as_bytes()).map_err(|e| e.to_string())?;
        Ok(Some(dest))
    }
}

/// Deterministic in-memory log sink for `HeadlessApp` tests.
#[derive(Default)]
pub struct MemoryLogSink {
    entries: Mutex<Vec<LogEntry>>,
    lines: Mutex<Vec<String>>,
    crashes: Mutex<Vec<(String, String)>>,
    flushed: Mutex<usize>,
}

impl MemoryLogSink {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn entries(&self) -> Vec<LogEntry> {
        self.entries.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn lines(&self) -> Vec<String> {
        self.lines.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn crash_reports(&self) -> Vec<(String, String)> {
        self.crashes.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn flush_count(&self) -> usize {
        self.flushed.lock().map(|g| *g).unwrap_or(0)
    }
}

impl LogSink for MemoryLogSink {
    fn write_entry(&self, entry: &LogEntry, formatted_line: &str) {
        if let Ok(mut g) = self.entries.lock() {
            g.push(entry.clone());
        }
        if let Ok(mut g) = self.lines.lock() {
            g.push(formatted_line.to_string());
        }
    }

    fn flush(&self) {
        if let Ok(mut g) = self.flushed.lock() {
            *g += 1;
        }
    }

    fn write_crash_report(&self, filename: &str, report: &str) -> Result<Option<PathBuf>, String> {
        if let Ok(mut g) = self.crashes.lock() {
            g.push((filename.to_string(), report.to_string()));
        }
        Ok(None)
    }
}

/// Shared structured logger registered as `State<Logger>` by [`LogPlugin`].
#[derive(Clone)]
pub struct Logger {
    config: LoggingConfig,
    app_name: String,
    app_version: String,
    runtime_name: &'static str,
    sink: Option<Arc<dyn LogSink>>,
    ring: Arc<Mutex<VecDeque<LogEntry>>>,
}

impl Logger {
    pub fn log(
        &self,
        level: LogLevel,
        target: impl Into<String>,
        message: impl Into<String>,
        fields: Option<Value>,
    ) {
        if level < self.config.level {
            return;
        }
        let timestamp_ms = unix_timestamp_ms();
        let entry = LogEntry {
            timestamp_ms,
            level,
            target: target.into(),
            message: message.into(),
            fields,
        };
        let formatted = format_log_line(&entry);

        if self.config.to_stderr {
            eprintln!("{formatted}");
        }
        if let Some(sink) = &self.sink {
            sink.write_entry(&entry, &formatted);
        }
        if let Ok(mut ring) = self.ring.lock() {
            if ring.len() >= MAX_RING_BUFFER_ENTRIES {
                ring.pop_front();
            }
            ring.push_back(entry);
        }
    }

    pub fn trace(&self, target: impl Into<String>, message: impl Into<String>) {
        self.log(LogLevel::Trace, target, message, None);
    }

    pub fn debug(&self, target: impl Into<String>, message: impl Into<String>) {
        self.log(LogLevel::Debug, target, message, None);
    }

    pub fn info(&self, target: impl Into<String>, message: impl Into<String>) {
        self.log(LogLevel::Info, target, message, None);
    }

    pub fn warn(&self, target: impl Into<String>, message: impl Into<String>) {
        self.log(LogLevel::Warn, target, message, None);
    }

    pub fn error(&self, target: impl Into<String>, message: impl Into<String>) {
        self.log(LogLevel::Error, target, message, None);
    }

    pub fn recent(&self, limit: usize) -> Vec<LogEntry> {
        let Ok(ring) = self.ring.lock() else {
            return Vec::new();
        };
        let take_n = limit.min(ring.len());
        ring.iter().skip(ring.len() - take_n).cloned().collect()
    }

    pub fn log_dir(&self) -> Option<PathBuf> {
        self.sink.as_ref().and_then(|s| s.log_dir())
    }

    pub fn flush(&self) {
        if let Some(sink) = &self.sink {
            sink.flush();
        }
    }

    /// Formats and persists a structured crash report with captured backtrace.
    pub fn record_crash(
        &self,
        thread_name: &str,
        location: Option<&str>,
        panic_message: &str,
    ) -> Result<Option<PathBuf>, String> {
        let ts = unix_timestamp_ms();
        let bt = Backtrace::force_capture();
        let report = format!(
            "FORGE CRASH REPORT\n\
             timestamp_ms: {ts}\n\
             app: {} {}\n\
             runtime: {}\n\
             os: {} ({})\n\
             thread: {thread_name}\n\
             location: {}\n\
             message: {panic_message}\n\n\
             backtrace:\n{bt}\n",
            self.app_name,
            self.app_version,
            self.runtime_name,
            std::env::consts::OS,
            std::env::consts::ARCH,
            location.unwrap_or("<unknown>"),
        );
        self.log(
            LogLevel::Error,
            "forge::crash",
            format!("unhandled panic on thread '{thread_name}': {panic_message}"),
            None,
        );
        self.flush();
        let filename = format!("crash-{ts}.log");
        match &self.sink {
            Some(sink) => sink.write_crash_report(&filename, &report),
            None => Ok(None),
        }
    }
}

/// Built-in structured logging and crash-reporting plugin (`log.write`, `log.recent`, `log.path`).
#[derive(Default)]
pub struct LogPlugin {
    custom_sink: Option<Arc<dyn LogSink>>,
    explicit_dir: Option<PathBuf>,
    install_panic_hook: Option<bool>,
}

impl LogPlugin {
    pub fn new() -> Self {
        Self::default()
    }

    /// Injects a custom [`LogSink`] (for example [`MemoryLogSink`] in headless tests).
    pub fn with_sink(sink: Arc<dyn LogSink>) -> Self {
        Self {
            custom_sink: Some(sink),
            explicit_dir: None,
            install_panic_hook: Some(false),
        }
    }

    /// Overrides the directory used by [`RollingFileLogSink`].
    pub fn with_dir(dir: impl Into<PathBuf>) -> Self {
        Self {
            custom_sink: None,
            explicit_dir: Some(dir.into()),
            install_panic_hook: Some(false),
        }
    }

    /// Explicitly enables or disables installing the global process panic hook.
    pub fn with_panic_hook(mut self, enabled: bool) -> Self {
        self.install_panic_hook = Some(enabled);
        self
    }
}

impl Plugin for LogPlugin {
    fn apply(self, app: App) -> App {
        let custom_sink = self.custom_sink;
        let explicit_dir = self.explicit_dir;
        let panic_hook_override = self.install_panic_hook;

        app.setup(move |ctx| {
            let cfg = ctx.config();
            let log_cfg = cfg.logging.clone();

            let sink: Option<Arc<dyn LogSink>> = if let Some(s) = custom_sink {
                Some(s)
            } else if log_cfg.to_file || log_cfg.crash_reports {
                let dir = explicit_dir
                    .unwrap_or_else(|| RollingFileLogSink::default_log_dir(&cfg.app.identifier));
                let file_sink =
                    RollingFileLogSink::new(&dir, log_cfg.max_file_bytes, log_cfg.max_files)
                        .map_err(|e| {
                            Error::SetupFailed(format!(
                                "failed to initialize log directory '{}': {e}",
                                dir.display()
                            ))
                        })?;
                Some(Arc::new(file_sink))
            } else {
                None
            };

            let logger = Logger {
                config: log_cfg.clone(),
                app_name: cfg.app.name.clone(),
                app_version: cfg.app.version.clone(),
                runtime_name: cfg.runtime.default.as_str(),
                sink,
                ring: Arc::new(Mutex::new(VecDeque::with_capacity(64))),
            };

            let should_install_hook = panic_hook_override.unwrap_or(log_cfg.crash_reports);
            if should_install_hook {
                install_chained_panic_hook(logger.clone());
            }

            let flush_logger = logger.clone();
            ctx.on_exit(move |_| {
                flush_logger.flush();
            });
            ctx.insert_state(logger);
            Ok(())
        })
        .command_typed("log.write", cmd_log_write)
        .command_typed("log.recent", cmd_log_recent)
        .command_typed("log.path", cmd_log_path)
    }
}

async fn cmd_log_write(logger: State<Logger>, req: LogWriteReq) -> Result<(), ForgeError> {
    if req.message.len() > 64 * 1024 {
        return Err(ForgeError::bad_request(
            codes::INVALID_PAYLOAD,
            "log message exceeds 64 KiB limit",
        ));
    }
    let target = req.target.unwrap_or_else(|| "frontend".to_string());
    logger.log(req.level, target, req.message, req.fields);
    Ok(())
}

async fn cmd_log_recent(
    logger: State<Logger>,
    req: LogRecentReq,
) -> Result<Vec<LogEntry>, ForgeError> {
    let limit = req.limit.unwrap_or(100).min(MAX_RING_BUFFER_ENTRIES);
    Ok(logger.recent(limit))
}

async fn cmd_log_path(logger: State<Logger>) -> Result<LogPathRes, ForgeError> {
    Ok(LogPathRes {
        dir: logger.log_dir().map(|p| p.display().to_string()),
    })
}

fn install_chained_panic_hook(logger: Logger) {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let thread_name = thread.name().unwrap_or("<unnamed>");
        let location = info
            .location()
            .map(|loc| format!("{}:{}:{}", loc.file(), loc.line(), loc.column()));
        let msg = if let Some(s) = info.payload().downcast_ref::<&str>() {
            (*s).to_string()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "unknown panic".to_string()
        };
        let _ = logger.record_crash(thread_name, location.as_deref(), &msg);
        prev(info);
    }));
}

fn format_log_line(entry: &LogEntry) -> String {
    match &entry.fields {
        Some(fields) if !fields.is_null() => format!(
            "{} [{}] [{}] {} {}",
            entry.timestamp_ms, entry.level, entry.target, entry.message, fields
        ),
        _ => format!(
            "{} [{}] [{}] {}",
            entry.timestamp_ms, entry.level, entry.target, entry.message
        ),
    }
}

fn unix_timestamp_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
