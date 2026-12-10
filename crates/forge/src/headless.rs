use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use http::header::HeaderValue;
use http::{HeaderMap, Method, Request, StatusCode, Uri};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::sync::mpsc;

use crate::ExitHook;
use crate::config::{
    Config, DisplayInfo, ExportedCommand, MenuConfig, MenuItemConfig, Theme, TrayConfig,
};
use crate::error::{ErrorKind, ForgeError, codes};
use crate::kernel::ForgeKernel;
use crate::runtime::{
    AppHandle, CloseDisposition, HostCommand, HostEvent, ProtocolRequest, WindowOp,
};
use crate::single_instance::SecondInstancePayload;

/// Observable HTTP-like response returned by [`HeadlessApp::get_asset`] and [`HeadlessApp::raw_exchange`].
#[derive(Debug, Clone)]
pub struct RawResponse {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

impl RawResponse {
    pub fn text(&self) -> Result<&str, std::str::Utf8Error> {
        std::str::from_utf8(&self.body)
    }
}

/// Recorded IPC invocation trace entry captured by [`HeadlessApp::ipc_trace`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IpcTraceEntry {
    pub window: String,
    pub command: String,
    pub status: u16,
    pub duration_us: u64,
    pub error_code: Option<String>,
}

/// Deterministic zero-GUI application harness created via [`crate::App::headless`] or
/// [`crate::App::test_harness`].
pub struct HeadlessApp {
    kernel: Arc<ForgeKernel>,
    commands_rx: Mutex<mpsc::UnboundedReceiver<HostCommand>>,
    exit_hooks: Mutex<Vec<ExitHook>>,
    exported_commands: Vec<ExportedCommand>,
    emitted_events: Mutex<Vec<(String, Value)>>,
    window_events: Mutex<HashMap<String, Vec<(String, Value)>>>,
    ipc_trace: Mutex<Vec<IpcTraceEntry>>,
    closed: Mutex<bool>,
    _owned_runtime: Option<tokio::runtime::Runtime>,
}

impl HeadlessApp {
    pub(crate) fn new(
        kernel: Arc<ForgeKernel>,
        commands_rx: mpsc::UnboundedReceiver<HostCommand>,
        exit_hooks: Vec<ExitHook>,
        exported_commands: Vec<ExportedCommand>,
        owned_runtime: Option<tokio::runtime::Runtime>,
    ) -> Self {
        Self {
            kernel,
            commands_rx: Mutex::new(commands_rx),
            exit_hooks: Mutex::new(exit_hooks),
            exported_commands,
            emitted_events: Mutex::new(Vec::new()),
            window_events: Mutex::new(HashMap::new()),
            ipc_trace: Mutex::new(Vec::new()),
            closed: Mutex::new(false),
            _owned_runtime: owned_runtime,
        }
    }

    /// Executes FORGE's graceful shutdown sequence (cancels active streams and runs all
    /// `App::on_exit` / `SetupContext::on_exit` hooks in LIFO order) deterministically.
    pub fn shutdown(self) {
        let hooks = self
            .exit_hooks
            .lock()
            .map(|mut g| std::mem::take(&mut *g))
            .unwrap_or_default();
        crate::run_exit_hooks(&self.kernel, hooks);
    }

    pub fn config(&self) -> &Config {
        &self.kernel.config
    }

    /// Returns any non-fatal permission diagnostics emitted during startup validation.
    pub fn permission_warnings(&self) -> &[String] {
        &self.kernel.permission_warnings
    }

    /// Returns an [`AppHandle`] bound to this headless instance.
    pub fn app_handle(&self) -> AppHandle {
        AppHandle::new(Arc::clone(&self.kernel.registry))
    }

    pub async fn invoke<P, R>(&self, cmd: &str, payload: P) -> Result<R, ForgeError>
    where
        P: Serialize,
        R: DeserializeOwned,
    {
        self.invoke_as("main", cmd, payload).await
    }

    /// Invokes an async command as originating from a specific window `window_label`.
    pub async fn invoke_as<P, R>(
        &self,
        window_label: &str,
        cmd: &str,
        payload: P,
    ) -> Result<R, ForgeError>
    where
        P: Serialize,
        R: DeserializeOwned,
    {
        let body = serde_json::to_vec(&payload).map_err(|e| {
            ForgeError::bad_request(
                codes::INVALID_PAYLOAD,
                format!("failed to serialize payload: {e}"),
            )
        })?;
        let raw = self
            .invoke_ipc_raw(window_label, cmd, "application/json", None, body)
            .await?;
        serde_json::from_slice::<R>(&raw).map_err(|e| {
            ForgeError::new(
                codes::DESERIALIZE_ERROR,
                format!("failed to deserialize command response: {e}"),
            )
        })
    }

    pub async fn invoke_unit<R>(&self, cmd: &str) -> Result<R, ForgeError>
    where
        R: DeserializeOwned,
    {
        self.invoke(cmd, Value::Null).await
    }

    /// Invokes a binary command (`application/octet-stream` in -> `application/octet-stream` out) from `"main"`.
    pub async fn invoke_raw(
        &self,
        cmd: &str,
        bytes: impl Into<Vec<u8>>,
    ) -> Result<Vec<u8>, ForgeError> {
        self.invoke_raw_as("main", cmd, bytes).await
    }

    /// Invokes a binary command originating from `window_label`.
    pub async fn invoke_raw_as(
        &self,
        window_label: &str,
        cmd: &str,
        bytes: impl Into<Vec<u8>>,
    ) -> Result<Vec<u8>, ForgeError> {
        self.invoke_ipc_raw(
            window_label,
            cmd,
            "application/octet-stream",
            None,
            bytes.into(),
        )
        .await
    }

    /// Invokes a binary command with a structured `X-Forge-Meta` JSON header (`Meta<M>`) and decodes a JSON reply.
    pub async fn invoke_raw_with_meta<M, R>(
        &self,
        cmd: &str,
        meta: M,
        bytes: impl Into<Vec<u8>>,
    ) -> Result<R, ForgeError>
    where
        M: Serialize,
        R: DeserializeOwned,
    {
        let meta_json = serde_json::to_string(&meta).map_err(|e| {
            ForgeError::bad_request(
                codes::INVALID_PAYLOAD,
                format!("failed to serialize meta header: {e}"),
            )
        })?;
        let encoded_meta = format!("uri:{}", percent_encode_segment(&meta_json));
        let raw = self
            .invoke_ipc_raw(
                "main",
                cmd,
                "application/octet-stream",
                Some(&encoded_meta),
                bytes.into(),
            )
            .await?;
        serde_json::from_slice::<R>(&raw).map_err(|e| {
            ForgeError::new(
                codes::DESERIALIZE_ERROR,
                format!("failed to deserialize command response: {e}"),
            )
        })
    }

    /// Invokes a command accepting a JSON payload (`P`) and returning raw binary bytes (`RawBytes`).
    pub async fn invoke_json_to_raw<P>(&self, cmd: &str, payload: P) -> Result<Vec<u8>, ForgeError>
    where
        P: Serialize,
    {
        let body = serde_json::to_vec(&payload).map_err(|e| {
            ForgeError::bad_request(
                codes::INVALID_PAYLOAD,
                format!("failed to serialize payload: {e}"),
            )
        })?;
        self.invoke_ipc_raw("main", cmd, "application/json", None, body)
            .await
    }

    /// Invokes a streaming command (`Channel<Item>`) from `"main"` and returns `(chunks, result)`.
    pub async fn invoke_stream<P, Item, R>(
        &self,
        cmd: &str,
        payload: P,
    ) -> (Vec<Item>, Result<R, ForgeError>)
    where
        P: Serialize,
        Item: DeserializeOwned,
        R: DeserializeOwned,
    {
        let stream_id = format!(
            "headless-stream-{}",
            crate::util::random_hex_token::<8>().unwrap_or_else(|_| "0".into())
        );
        self.invoke_stream_with_id("main", &stream_id, cmd, payload)
            .await
    }

    /// Invokes a streaming command with an explicit `stream_id` and `window_label`, returning `(chunks, result)`.
    pub async fn invoke_stream_with_id<P, Item, R>(
        &self,
        window_label: &str,
        stream_id: &str,
        cmd: &str,
        payload: P,
    ) -> (Vec<Item>, Result<R, ForgeError>)
    where
        P: Serialize,
        Item: DeserializeOwned,
        R: DeserializeOwned,
    {
        let body = match serde_json::to_vec(&payload) {
            Ok(b) => b,
            Err(e) => {
                return (
                    Vec::new(),
                    Err(ForgeError::bad_request(
                        codes::INVALID_PAYLOAD,
                        format!("failed to serialize payload: {e}"),
                    )),
                );
            }
        };

        let raw_res = self
            .invoke_ipc_raw_with_stream(
                window_label,
                cmd,
                "application/json",
                None,
                Some(stream_id),
                body,
            )
            .await;

        let stream_event = format!("__forge:stream:{stream_id}");
        let mut items = Vec::new();
        for (ev, val) in self.take_emitted_events_for(window_label) {
            if ev == stream_event
                && val.get("kind").and_then(Value::as_str) == Some("data")
                && let Some(data) = val.get("data")
                && let Ok(parsed) = serde_json::from_value::<Item>(data.clone())
            {
                items.push(parsed);
            }
        }

        let result = raw_res.and_then(|raw| {
            serde_json::from_slice::<R>(&raw).map_err(|e| {
                ForgeError::new(
                    codes::DESERIALIZE_ERROR,
                    format!("failed to deserialize command response: {e}"),
                )
            })
        });
        (items, result)
    }

    /// Sends `__forge_cancel_stream` for `stream_id` originating from `window_label`.
    pub async fn cancel_stream(
        &self,
        window_label: &str,
        stream_id: &str,
    ) -> Result<bool, ForgeError> {
        let reply: Value = self
            .invoke_as(
                window_label,
                "__forge_cancel_stream",
                serde_json::json!({ "stream_id": stream_id }),
            )
            .await?;
        Ok(reply
            .get("cancelled")
            .and_then(Value::as_bool)
            .unwrap_or(false))
    }

    async fn invoke_ipc_raw(
        &self,
        window_label: &str,
        cmd: &str,
        content_type: &'static str,
        x_forge_meta: Option<&str>,
        body: Vec<u8>,
    ) -> Result<Vec<u8>, ForgeError> {
        self.invoke_ipc_raw_with_stream(window_label, cmd, content_type, x_forge_meta, None, body)
            .await
    }

    async fn invoke_ipc_raw_with_stream(
        &self,
        window_label: &str,
        cmd: &str,
        content_type: &'static str,
        x_forge_meta: Option<&str>,
        x_forge_stream_id: Option<&str>,
        body: Vec<u8>,
    ) -> Result<Vec<u8>, ForgeError> {
        let uri: Uri = format!(
            "forge://localhost/__forge_ipc/{}",
            percent_encode_segment(cmd)
        )
        .parse()
        .map_err(|e| ForgeError::bad_request(codes::INVALID_COMMAND, format!("{e}")))?;

        let mut headers = HeaderMap::new();
        headers.insert("content-type", HeaderValue::from_static(content_type));
        headers.insert(
            "x-forge-token",
            HeaderValue::from_str(&self.kernel.launch_token)
                .map_err(|e| ForgeError::internal(codes::APP_ERROR, e.to_string()))?,
        );
        headers.insert("sec-fetch-site", HeaderValue::from_static("same-origin"));
        if let Some(meta_val) = x_forge_meta {
            headers.insert(
                "x-forge-meta",
                HeaderValue::from_str(meta_val).map_err(|e| {
                    ForgeError::bad_request(codes::INVALID_PAYLOAD, format!("invalid meta: {e}"))
                })?,
            );
        }
        if let Some(stream_id) = x_forge_stream_id {
            headers.insert(
                "x-forge-stream-id",
                HeaderValue::from_str(stream_id).map_err(|e| {
                    ForgeError::bad_request(
                        codes::INVALID_PAYLOAD,
                        format!("invalid stream id: {e}"),
                    )
                })?,
            );
        }

        let started = Instant::now();
        let res = self
            .kernel
            .handle_request(ProtocolRequest {
                window: window_label.to_string(),
                method: Method::POST,
                uri,
                headers,
                body,
            })
            .await;
        let duration_us = started.elapsed().as_micros().min(u128::from(u64::MAX)) as u64;

        self.drain_commands();

        if res.status.is_success() {
            if let Ok(mut trace) = self.ipc_trace.lock() {
                trace.push(IpcTraceEntry {
                    window: window_label.to_string(),
                    command: cmd.to_string(),
                    status: res.status.as_u16(),
                    duration_us,
                    error_code: None,
                });
            }
            Ok(res.body)
        } else {
            let kind = ErrorKind::from_status(res.status);
            let err = serde_json::from_slice::<ForgeError>(&res.body)
                .map(|e| e.set_kind(kind))
                .unwrap_or_else(|_| {
                    ForgeError::with_kind(
                        kind,
                        codes::APP_ERROR,
                        format!("IPC failed with HTTP status {}", res.status),
                    )
                });
            if let Ok(mut trace) = self.ipc_trace.lock() {
                trace.push(IpcTraceEntry {
                    window: window_label.to_string(),
                    command: cmd.to_string(),
                    status: res.status.as_u16(),
                    duration_us,
                    error_code: Some(err.code.to_string()),
                });
            }
            Err(err)
        }
    }

    pub async fn get_asset(&self, path: &str) -> RawResponse {
        self.get_asset_for("main", path).await
    }

    pub async fn get_asset_for(&self, window_label: &str, path: &str) -> RawResponse {
        let normalized = if path.starts_with('/') {
            format!("forge://localhost{path}")
        } else {
            format!("forge://localhost/{path}")
        };
        let uri: Uri = normalized
            .parse()
            .unwrap_or_else(|_| Uri::from_static("forge://localhost/"));
        let res = self
            .kernel
            .handle_request(ProtocolRequest {
                window: window_label.to_string(),
                method: Method::GET,
                uri,
                headers: HeaderMap::new(),
                body: Vec::new(),
            })
            .await;
        self.drain_commands();
        RawResponse {
            status: res.status,
            headers: res.headers,
            body: res.body,
        }
    }

    pub async fn raw_exchange(&self, req: Request<Vec<u8>>) -> RawResponse {
        let (parts, body) = req.into_parts();
        let res = self
            .kernel
            .handle_request(ProtocolRequest {
                window: "main".to_string(),
                method: parts.method,
                uri: parts.uri,
                headers: parts.headers,
                body,
            })
            .await;
        self.drain_commands();
        RawResponse {
            status: res.status,
            headers: res.headers,
            body: res.body,
        }
    }

    /// Drains and returns all Rust-to-JS push events emitted across windows.
    pub fn take_emitted_events(&self) -> Vec<(String, Value)> {
        self.drain_commands();
        self.emitted_events
            .lock()
            .map(|mut g| std::mem::take(&mut *g))
            .unwrap_or_default()
    }

    /// Drains and returns Rust-to-JS push events delivered specifically to `window_label`.
    pub fn take_emitted_events_for(&self, window_label: &str) -> Vec<(String, Value)> {
        self.drain_commands();
        self.window_events
            .lock()
            .ok()
            .and_then(|mut map| map.remove(window_label))
            .unwrap_or_default()
    }

    /// Non-destructively returns all currently buffered payloads for `event_name`.
    pub fn events_named(&self, event_name: &str) -> Vec<Value> {
        self.drain_commands();
        self.emitted_events
            .lock()
            .map(|events| {
                events
                    .iter()
                    .filter(|(ev, _)| ev == event_name)
                    .map(|(_, payload)| payload.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Asserts that `event_name` was emitted at least once and deserializes the most recent
    /// payload as `T`. Panics with a readable summary of all actually emitted events if absent.
    pub fn assert_emitted<T: DeserializeOwned>(&self, event_name: &str) -> T {
        self.drain_commands();
        let events = self
            .emitted_events
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        let Some((_, payload)) = events.iter().rev().find(|(ev, _)| ev == event_name) else {
            let seen: Vec<&str> = events.iter().map(|(ev, _)| ev.as_str()).collect();
            panic!(
                "expected FORGE event '{event_name}' to be emitted, but observed events were: {seen:?}"
            );
        };
        serde_json::from_value::<T>(payload.clone()).unwrap_or_else(|e| {
            panic!("failed to deserialize payload of event '{event_name}' ({payload}): {e}")
        })
    }

    /// Asserts that `[permissions]` allows `"main"` to invoke `command`.
    pub fn assert_allowed(&self, command: &str) {
        self.assert_allowed_as("main", command);
    }

    /// Asserts that `[permissions]` allows `window_label` to invoke `command`.
    pub fn assert_allowed_as(&self, window_label: &str, command: &str) {
        if let Err(err) = self.kernel.permissions.check(window_label, command) {
            panic!(
                "expected command '{command}' to be ALLOWED for window '{window_label}', but got {}: {}",
                err.code, err.message
            );
        }
    }

    /// Asserts that `[permissions]` denies `"main"` from invoking `command`.
    pub fn assert_denied(&self, command: &str) {
        self.assert_denied_as("main", command);
    }

    /// Asserts that `[permissions]` denies `window_label` from invoking `command`.
    pub fn assert_denied_as(&self, window_label: &str, command: &str) {
        if self.kernel.permissions.check(window_label, command).is_ok() {
            panic!(
                "expected command '{command}' to be DENIED for window '{window_label}', but permission policy allowed it"
            );
        }
    }

    /// Returns the sorted names of every registered command (user, router, plugin, and built-in).
    pub fn registered_commands(&self) -> Vec<String> {
        self.exported_commands
            .iter()
            .map(|c| c.name.clone())
            .collect()
    }

    /// Returns the full exported command metadata (including TypeScript schemas) for this app.
    pub fn exported_commands(&self) -> &[ExportedCommand] {
        &self.exported_commands
    }

    /// Returns a chronological trace of every IPC command executed through this [`HeadlessApp`].
    pub fn ipc_trace(&self) -> Vec<IpcTraceEntry> {
        self.ipc_trace.lock().map(|g| g.clone()).unwrap_or_default()
    }

    /// Clears the recorded IPC call trace.
    pub fn clear_ipc_trace(&self) {
        if let Ok(mut g) = self.ipc_trace.lock() {
            g.clear();
        }
    }

    pub fn windows(&self) -> Vec<String> {
        self.drain_commands();
        self.kernel.registry.window_labels()
    }

    pub fn tray(&self) -> Option<TrayConfig> {
        self.drain_commands();
        self.kernel.registry.tray()
    }

    pub fn menu(&self) -> Option<MenuConfig> {
        self.drain_commands();
        self.kernel.registry.menu()
    }

    /// Simulates a user clicking a menu item `id`, routing through the exact same registry
    /// dispatch path (`forge.*` native actions + `menu:click` broadcast) as a real OS menu click.
    pub fn click_menu(&self, id: &str) {
        let should_exit = self
            .kernel
            .registry
            .handle_host_event(HostEvent::MenuClicked { id: id.to_string() });
        if should_exit && let Ok(mut closed) = self.closed.lock() {
            *closed = true;
        }
        self.drain_commands();
    }

    /// Simulates a user clicking a system tray menu item `id`.
    pub fn click_tray(&self, id: &str) {
        let should_exit = self
            .kernel
            .registry
            .handle_host_event(HostEvent::TrayClicked { id: id.to_string() });
        if should_exit && let Ok(mut closed) = self.closed.lock() {
            *closed = true;
        }
        self.drain_commands();
    }

    pub fn window_title(&self) -> String {
        self.window_title_for("main").unwrap_or_default()
    }

    pub fn window_title_for(&self, label: &str) -> Option<String> {
        self.drain_commands();
        self.kernel
            .registry
            .window_handle(label)
            .map(|w| w.snapshot_state().title)
    }

    pub fn window_size(&self) -> (u32, u32) {
        self.drain_commands();
        self.kernel
            .registry
            .window_handle("main")
            .map(|w| w.snapshot_state().size)
            .unwrap_or((0, 0))
    }

    pub fn window_position(&self) -> Option<(i32, i32)> {
        self.drain_commands();
        self.kernel
            .registry
            .window_handle("main")
            .and_then(|w| w.snapshot_state().position)
    }

    pub fn is_minimized(&self) -> bool {
        self.drain_commands();
        self.kernel
            .registry
            .window_handle("main")
            .is_some_and(|w| w.snapshot_state().minimized)
    }

    pub fn is_maximized(&self) -> bool {
        self.drain_commands();
        self.kernel
            .registry
            .window_handle("main")
            .is_some_and(|w| w.snapshot_state().maximized)
    }

    /// Simulates a user clicking the native OS close button (`[X]`) on `window_label`.
    pub fn request_close(&self, window_label: &str) {
        if self.kernel.registry.request_close(window_label) == CloseDisposition::DestroyNow {
            let should_exit = self.kernel.registry.handle_host_event(HostEvent::Closed {
                label: window_label.to_string(),
            });
            if should_exit && let Ok(mut closed) = self.closed.lock() {
                *closed = true;
            }
        }
        self.drain_commands();
    }

    /// Simulates pressing a registered global shortcut `accelerator`.
    pub fn trigger_shortcut(&self, accelerator: &str) {
        let _ = self
            .kernel
            .registry
            .handle_host_event(HostEvent::ShortcutTriggered {
                accelerator: accelerator.to_string(),
            });
        self.drain_commands();
    }

    /// Simulates a macOS/OS URL open event (`tao::event::Event::Opened { urls }`).
    pub fn simulate_urls_opened(&self, urls: Vec<String>) {
        let _ = self
            .kernel
            .registry
            .handle_host_event(HostEvent::UrlsOpened { urls });
        self.drain_commands();
    }

    /// Simulates dragging OS files over `"main"` (`window:file-hover`).
    pub fn simulate_file_hover(&self, paths: Vec<std::path::PathBuf>) {
        self.simulate_file_hover_for("main", paths);
    }

    /// Simulates dragging OS files over `window_label` (`window:file-hover`), also caching
    /// `pending_drag_paths` so CEF two-phase drop completion can be tested deterministically.
    pub fn simulate_file_hover_for(&self, window_label: &str, paths: Vec<std::path::PathBuf>) {
        self.kernel
            .registry
            .set_pending_drag_paths(window_label, paths.clone());
        let _ = self
            .kernel
            .registry
            .handle_host_event(HostEvent::FileHovered {
                label: window_label.to_string(),
                paths,
            });
        self.drain_commands();
    }

    /// Simulates cancelling an active OS file drag over `"main"` (`window:file-hover-cancelled`).
    pub fn simulate_file_hover_cancelled(&self) {
        self.simulate_file_hover_cancelled_for("main");
    }

    /// Simulates cancelling an active OS file drag over `window_label` (`window:file-hover-cancelled`).
    pub fn simulate_file_hover_cancelled_for(&self, window_label: &str) {
        let _ = self
            .kernel
            .registry
            .handle_host_event(HostEvent::FileHoverCancelled {
                label: window_label.to_string(),
            });
        self.drain_commands();
    }

    /// Simulates dropping OS files onto `"main"` (`window:file-drop`).
    pub fn simulate_file_drop(&self, paths: Vec<std::path::PathBuf>) {
        self.simulate_file_drop_for("main", paths);
    }

    /// Simulates dropping OS files onto `window_label` (`window:file-drop`).
    pub fn simulate_file_drop_for(&self, window_label: &str, paths: Vec<std::path::PathBuf>) {
        let _ = self
            .kernel
            .registry
            .handle_host_event(HostEvent::FilesDropped {
                label: window_label.to_string(),
                paths,
            });
        self.drain_commands();
    }

    /// Simulates an OS theme change (`window:theme-changed`) on `window_label`.
    pub fn simulate_theme_changed(&self, window_label: &str, theme: Theme) {
        let _ = self
            .kernel
            .registry
            .handle_host_event(HostEvent::ThemeChanged {
                label: window_label.to_string(),
                theme,
            });
        self.drain_commands();
    }

    /// Simulates clicking a native context menu item (`context-menu:click` or built-in `forge.*` action).
    pub fn click_context_menu(&self, id: &str) {
        let should_exit = self
            .kernel
            .registry
            .handle_host_event(HostEvent::ContextMenuClicked { id: id.to_string() });
        if should_exit && let Ok(mut closed) = self.closed.lock() {
            *closed = true;
        }
        self.drain_commands();
    }

    /// Returns the last context menu items and optional `(x, y)` coordinates requested on `window_label`.
    #[allow(clippy::type_complexity)]
    pub fn last_context_menu(
        &self,
        window_label: &str,
    ) -> Option<(Vec<MenuItemConfig>, Option<(i32, i32)>)> {
        self.drain_commands();
        self.kernel
            .registry
            .window_handle(window_label)
            .and_then(|w| w.snapshot_state().last_context_menu)
    }

    /// Overrides the reported physical display list for deterministic `screen.displays` / `screen.primary` tests.
    pub fn set_displays(&self, displays: Vec<DisplayInfo>) {
        self.kernel.registry.set_displays(displays);
    }

    /// Simulates a secondary process launch forwarding CLI `args` and `cwd` over `SingleInstanceGuard`.
    pub fn simulate_second_instance(&self, args: Vec<String>, cwd: std::path::PathBuf) {
        let payload = SecondInstancePayload { args, cwd };
        let app_handle = self.app_handle();
        if let Some(main_win) = app_handle.window("main") {
            main_win.show();
            main_win.focus();
        }
        self.kernel.registry.dispatch_second_instance(&payload);
        let _ = app_handle.emit_all("app:second-instance", payload);
        self.drain_commands();
    }

    pub fn is_visible_for(&self, label: &str) -> bool {
        self.drain_commands();
        self.kernel
            .registry
            .window_handle(label)
            .is_some_and(|w| w.snapshot_state().visible)
    }

    pub fn is_always_on_top(&self) -> bool {
        self.is_always_on_top_for("main")
    }

    pub fn is_always_on_top_for(&self, label: &str) -> bool {
        self.drain_commands();
        self.kernel
            .registry
            .window_handle(label)
            .is_some_and(|w| w.snapshot_state().always_on_top)
    }

    pub fn is_fullscreen(&self) -> bool {
        self.drain_commands();
        self.kernel
            .registry
            .window_handle("main")
            .is_some_and(|w| w.snapshot_state().fullscreen)
    }

    pub fn is_closed(&self) -> bool {
        self.drain_commands();
        self.closed.lock().map(|g| *g).unwrap_or(false)
    }

    fn drain_commands(&self) {
        let mut pending = Vec::new();
        if let Ok(mut rx) = self.commands_rx.lock() {
            while let Ok(cmd) = rx.try_recv() {
                pending.push(cmd);
            }
        }
        for cmd in pending {
            match cmd {
                HostCommand::Window {
                    label,
                    op:
                        WindowOp::Emit {
                            event,
                            payload_json,
                        },
                } => {
                    if let Ok(val) = serde_json::from_str::<Value>(&payload_json) {
                        if let Ok(mut global) = self.emitted_events.lock() {
                            global.push((event.clone(), val.clone()));
                        }
                        if let Ok(mut per_win) = self.window_events.lock() {
                            per_win.entry(label).or_default().push((event, val));
                        }
                    }
                }
                HostCommand::Window {
                    label,
                    op: WindowOp::Close,
                } => {
                    if self.kernel.registry.request_close(&label) == CloseDisposition::DestroyNow {
                        let should_exit = self
                            .kernel
                            .registry
                            .handle_host_event(HostEvent::Closed { label });
                        if should_exit && let Ok(mut closed) = self.closed.lock() {
                            *closed = true;
                        }
                    }
                }
                HostCommand::Window {
                    label,
                    op: WindowOp::Destroy,
                } => {
                    let should_exit = self
                        .kernel
                        .registry
                        .handle_host_event(HostEvent::Closed { label });
                    if should_exit && let Ok(mut closed) = self.closed.lock() {
                        *closed = true;
                    }
                }
                HostCommand::Quit => {
                    if let Ok(mut closed) = self.closed.lock() {
                        *closed = true;
                    }
                }
                _ => {}
            }
        }
    }
}

fn percent_encode_segment(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => {
                use std::fmt::Write as _;
                let _ = write!(&mut out, "%{b:02X}");
            }
        }
    }
    out
}
