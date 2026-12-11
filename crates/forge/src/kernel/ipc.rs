use std::future::Future;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use http::{Method, StatusCode};
use serde_json::{Value, json};

use super::ForgeKernel;
use super::assets::percent_decode;
use super::http::{binary_ok_response, json_error_response, json_ok_response};
use crate::error::{ForgeError, codes};
use crate::handler::{InvokeContext, IpcBody};
use crate::router::{CommandContext, CommandOutcome};
use crate::runtime::{AppHandle, ProtocolRequest, ProtocolResponse};
use crate::util::constant_time_eq;

impl ForgeKernel {
    pub(super) async fn handle_ipc(
        &self,
        encoded_cmd: &str,
        req: ProtocolRequest,
    ) -> ProtocolResponse {
        let csp = self.active_csp();
        if req.method != Method::POST {
            return json_error_response(
                StatusCode::METHOD_NOT_ALLOWED,
                &ForgeError::bad_request(codes::METHOD_NOT_ALLOWED, "IPC endpoints require POST"),
                csp,
            );
        }

        if let Some(site) = req
            .headers
            .get("sec-fetch-site")
            .and_then(|v| v.to_str().ok())
            && site != "same-origin"
            && site != "none"
        {
            return json_error_response(
                StatusCode::FORBIDDEN,
                &ForgeError::forbidden(
                    codes::FORBIDDEN,
                    format!("rejected cross-origin Sec-Fetch-Site '{site}'"),
                ),
                csp,
            );
        }

        let provided_token = req
            .headers
            .get("x-forge-token")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        if !constant_time_eq(provided_token.as_bytes(), self.launch_token.as_bytes()) {
            return json_error_response(
                StatusCode::FORBIDDEN,
                &ForgeError::forbidden(
                    codes::FORBIDDEN,
                    "missing or invalid X-Forge-Token capability header",
                ),
                csp,
            );
        }

        // Strict window resolution: never fall back to `"main"` if a secondary window closed or
        // an unmapped frame issued a request, preventing per-window permission escalation.
        let Some(window) = self.registry.window_handle(&req.window) else {
            return json_error_response(
                StatusCode::NOT_FOUND,
                &ForgeError::not_found(
                    codes::WINDOW_NOT_FOUND,
                    format!("calling window '{}' is not open", req.window),
                ),
                csp,
            );
        };

        let cmd_name = percent_decode(encoded_cmd);
        if cmd_name == "__forge_drain_events" {
            let events = window.mark_js_ready_and_drain_early();
            return json_ok_response(&json!(events), csp);
        }
        if cmd_name == "__forge_complete_file_drop" {
            // Security invariant: ignore `req.body` completely so untrusted JS cannot spoof OS paths.
            let dropped = self.registry.complete_pending_file_drop(window.label());
            return json_ok_response(&json!({ "dropped": dropped.len() }), csp);
        }
        if cmd_name == "__forge_cancel_file_drag" {
            let cancelled = self.registry.cancel_pending_file_drag(window.label());
            return json_ok_response(&json!({ "cancelled": cancelled }), csp);
        }
        if cmd_name == "__forge_cancel_stream" {
            let stream_id = serde_json::from_slice::<Value>(&req.body)
                .ok()
                .and_then(|v| v.get("stream_id").and_then(Value::as_str).map(String::from))
                .unwrap_or_default();
            let cancelled = self.streams.cancel(window.label(), &stream_id);
            return json_ok_response(&json!({ "cancelled": cancelled }), csp);
        }
        if self.smoke_test_enabled && cmd_name == "__forge_smoke_stream" {
            let Some(raw_stream_id) = req
                .headers
                .get("x-forge-stream-id")
                .and_then(|v| v.to_str().ok())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                return json_error_response(
                    StatusCode::BAD_REQUEST,
                    &ForgeError::bad_request(
                        codes::INVALID_PAYLOAD,
                        "missing X-Forge-Stream-Id header on __forge_smoke_stream",
                    ),
                    csp,
                );
            };
            let (active, _guard) = match self
                .streams
                .register(window.label(), raw_stream_id.to_string())
            {
                Ok(pair) => pair,
                Err(err) => return json_error_response(err.status_code(), &err, csp),
            };
            let sid = active.stream_id.clone();
            let ev_name = format!("__forge:stream:{sid}");
            let _ = window.emit(&ev_name, json!({ "kind": "data", "data": { "seq": 1 } }));
            let _ = window.emit(&ev_name, json!({ "kind": "data", "data": { "seq": 2 } }));
            let _ = window.emit(&ev_name, json!({ "kind": "end" }));
            return json_ok_response(&json!({ "ok": true, "stream_id": sid, "chunks": 2 }), csp);
        }
        if self.smoke_test_enabled && cmd_name == "__forge_ready" {
            let parsed = serde_json::from_slice::<Value>(&req.body).ok();
            let ua = parsed
                .as_ref()
                .and_then(|v| v.get("ua").and_then(Value::as_str))
                .unwrap_or_default();
            let range_status = parsed
                .as_ref()
                .and_then(|v| v.get("range_status").and_then(Value::as_u64));
            let stream_ok = parsed
                .as_ref()
                .and_then(|v| v.get("stream_ok").and_then(Value::as_bool));
            if let Some(status) = range_status
                && status != 206
            {
                eprintln!(
                    "[FORGE_SMOKE_TEST] parity failure: expected Range status 206, got {status}"
                );
                std::process::exit(1);
            }
            if stream_ok == Some(false) {
                eprintln!(
                    "[FORGE_SMOKE_TEST] parity failure: X-Forge-Stream-Id smoke probe failed"
                );
                std::process::exit(1);
            }
            println!(
                "[FORGE_SMOKE_TEST] ready runtime={} range={} stream={} ua={ua}",
                self.config.runtime.default,
                range_status
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| "skip".to_string()),
                stream_ok
                    .map(|ok| if ok { "ok" } else { "fail" })
                    .unwrap_or("skip"),
            );
            self.registry.quit();
            // The readiness contract was already verified above. Chromium on macOS can
            // hang inside its own teardown after the window closes (its watchdog then
            // aborts with exit code 2), so bound the graceful shutdown and exit cleanly.
            std::thread::Builder::new()
                .name("forge-smoke-exit".into())
                .spawn(|| {
                    std::thread::sleep(std::time::Duration::from_secs(3));
                    eprintln!("[FORGE_SMOKE_TEST] graceful shutdown exceeded 3s; exiting 0");
                    std::process::exit(0);
                })
                .ok();
            return json_ok_response(&json!({ "ok": true }), csp);
        }

        // Single permission choke point: evaluated for every command (user, plugin, and built-in).
        if let Err(perm_err) = self.permissions.check(window.label(), &cmd_name) {
            return json_error_response(perm_err.status_code(), &perm_err, csp);
        }

        let Some(command) = self.commands.get(cmd_name.as_str()) else {
            return json_error_response(
                StatusCode::NOT_FOUND,
                &ForgeError::not_found(
                    codes::UNKNOWN_COMMAND,
                    format!("unknown command '{cmd_name}'"),
                ),
                csp,
            );
        };

        let is_octet_stream = req
            .headers
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|ct| {
                ct.split(';')
                    .next()
                    .is_some_and(|m| m.trim().eq_ignore_ascii_case("application/octet-stream"))
            });

        let ipc_body = if is_octet_stream {
            IpcBody::Bytes(req.body)
        } else if req.body.is_empty() {
            IpcBody::Json(Value::Null)
        } else {
            match serde_json::from_slice(&req.body) {
                Ok(v) => IpcBody::Json(v),
                Err(err) => {
                    return json_error_response(
                        StatusCode::BAD_REQUEST,
                        &ForgeError::bad_request(
                            codes::INVALID_PAYLOAD,
                            format!("malformed JSON body: {err}"),
                        ),
                        csp,
                    );
                }
            }
        };

        let (stream_ctx, _stream_guard) = if let Some(raw_stream_id) = req
            .headers
            .get("x-forge-stream-id")
            .and_then(|v| v.to_str().ok())
        {
            match self
                .streams
                .register(window.label(), raw_stream_id.to_string())
            {
                Ok((active, guard)) => (Some(Arc::new(active)), Some(guard)),
                Err(err) => return json_error_response(err.status_code(), &err, csp),
            }
        } else {
            (None, None)
        };

        let end_stream_info = stream_ctx
            .as_ref()
            .map(|s| (window.clone(), s.stream_id.clone()));

        let has_mw = !self.middlewares.is_empty();
        let mw_start = if has_mw {
            Some(std::time::Instant::now())
        } else {
            None
        };
        let window_label_for_mw = if has_mw {
            Some(window.label().to_string())
        } else {
            None
        };
        let is_stream = stream_ctx.is_some();

        if has_mw {
            let mw_ctx = CommandContext {
                window: window_label_for_mw.as_deref().unwrap_or("main"),
                command: &cmd_name,
                is_binary: is_octet_stream,
                is_stream,
                config: &self.config,
            };
            for mw in &self.middlewares {
                let before_res =
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| mw.before(&mw_ctx)));
                let failed_err = match before_res {
                    Ok(Ok(())) => None,
                    Ok(Err(err)) => Some(err),
                    Err(panic_payload) => {
                        let panic_msg = extract_panic_message(panic_payload);
                        Some(ForgeError::internal(
                            codes::HANDLER_PANIC,
                            format!("middleware panicked before '{cmd_name}': {panic_msg}"),
                        ))
                    }
                };
                if let Some(err) = failed_err {
                    let status = err.status_code();
                    let outcome = CommandOutcome {
                        status,
                        duration: mw_start.map(|t| t.elapsed()).unwrap_or_default(),
                        error_code: Some(err.code.to_string()),
                    };
                    for after_mw in self.middlewares.iter().rev() {
                        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            after_mw.after(&mw_ctx, &outcome);
                        }));
                    }
                    if let Some((win, sid)) = end_stream_info {
                        let _ = win.emit(format!("__forge:stream:{sid}"), json!({ "kind": "end" }));
                    }
                    return json_error_response(status, &err, csp);
                }
            }
        }

        let ctx = InvokeContext {
            states: Arc::clone(&self.states),
            config: Arc::clone(&self.config),
            app_handle: AppHandle::new(Arc::clone(&self.registry)),
            window,
            headers: req.headers,
            stream: stream_ctx,
        };

        let fut = command.call(ctx, ipc_body);
        let (response, mw_error_code) = match CatchUnwindFuture(fut).await {
            Ok(Ok(IpcBody::Json(reply_value))) => (json_ok_response(&reply_value, csp), None),
            Ok(Ok(IpcBody::Bytes(reply_bytes))) => (binary_ok_response(reply_bytes, csp), None),
            Ok(Err(forge_err)) => {
                let code = if has_mw {
                    Some(forge_err.code.to_string())
                } else {
                    None
                };
                (
                    json_error_response(forge_err.status_code(), &forge_err, csp),
                    code,
                )
            }
            Err(panic_payload) => {
                let panic_msg = extract_panic_message(panic_payload);
                #[cfg(feature = "plugin-log")]
                if let Some(logger) = self.states.get::<crate::plugins::log::Logger>() {
                    logger.log(
                        crate::manifest::LogLevel::Error,
                        "forge::ipc",
                        format!("command '{cmd_name}' panicked: {panic_msg}"),
                        None,
                    );
                }
                let err = ForgeError::internal(
                    codes::HANDLER_PANIC,
                    format!("command '{cmd_name}' panicked: {panic_msg}"),
                );
                let code = if has_mw {
                    Some(err.code.to_string())
                } else {
                    None
                };
                (
                    json_error_response(StatusCode::INTERNAL_SERVER_ERROR, &err, csp),
                    code,
                )
            }
        };

        if has_mw {
            let mw_ctx = CommandContext {
                window: window_label_for_mw.as_deref().unwrap_or("main"),
                command: &cmd_name,
                is_binary: is_octet_stream,
                is_stream,
                config: &self.config,
            };
            let outcome = CommandOutcome {
                status: response.status,
                duration: mw_start.map(|t| t.elapsed()).unwrap_or_default(),
                error_code: mw_error_code,
            };
            for after_mw in self.middlewares.iter().rev() {
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    after_mw.after(&mw_ctx, &outcome);
                }));
            }
        }

        if let Some((win, sid)) = end_stream_info {
            let _ = win.emit(format!("__forge:stream:{sid}"), json!({ "kind": "end" }));
        }
        response
    }
}

struct CatchUnwindFuture<F>(F);

impl<F: Future + Unpin> Future for CatchUnwindFuture<F> {
    type Output = std::thread::Result<F::Output>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let inner = &mut self.0;
        match catch_unwind(AssertUnwindSafe(|| Pin::new(inner).poll(cx))) {
            Ok(Poll::Ready(val)) => Poll::Ready(Ok(val)),
            Ok(Poll::Pending) => Poll::Pending,
            Err(panic_err) => Poll::Ready(Err(panic_err)),
        }
    }
}

fn extract_panic_message(payload: Box<dyn std::any::Any + Send>) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "unknown panic".to_string()
    }
}
