use std::collections::HashMap;
use std::marker::PhantomData;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde::Serialize;
use serde_json::json;
use tokio::sync::Notify;

use crate::error::{ForgeError, codes};
use crate::runtime::WindowHandle;

const MAX_STREAM_ID_LEN: usize = 128;

struct ActiveStream {
    window_label: String,
    cancelled: Arc<AtomicBool>,
    notify: Arc<Notify>,
}

/// Internal registry tracking live IPC streams across windows for cancellation and shutdown cleanup.
#[derive(Default)]
pub(crate) struct StreamRegistry {
    active: Mutex<HashMap<String, ActiveStream>>,
}

pub(crate) struct ActiveStreamContext {
    pub(crate) stream_id: String,
    pub(crate) cancelled: Arc<AtomicBool>,
    pub(crate) notify: Arc<Notify>,
}

pub(crate) struct StreamGuard {
    registry: Arc<StreamRegistry>,
    stream_id: String,
}

impl Drop for StreamGuard {
    fn drop(&mut self) {
        if let Ok(mut map) = self.registry.active.lock() {
            map.remove(&self.stream_id);
        }
    }
}

impl StreamRegistry {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn register(
        self: &Arc<Self>,
        window_label: &str,
        stream_id: String,
    ) -> Result<(ActiveStreamContext, StreamGuard), ForgeError> {
        let trimmed = stream_id.trim();
        if trimmed.is_empty()
            || trimmed.len() > MAX_STREAM_ID_LEN
            || !trimmed
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        {
            return Err(ForgeError::bad_request(
                codes::INVALID_PAYLOAD,
                "invalid X-Forge-Stream-Id header (must be 1..=128 ASCII [a-zA-Z0-9._-])",
            ));
        }

        let cancelled = Arc::new(AtomicBool::new(false));
        let notify = Arc::new(Notify::new());
        let key = trimmed.to_string();

        let mut map = self.active.lock().unwrap_or_else(|e| e.into_inner());
        if map.contains_key(&key) {
            return Err(ForgeError::bad_request(
                codes::INVALID_PAYLOAD,
                format!("stream id '{key}' is already active"),
            ));
        }
        map.insert(
            key.clone(),
            ActiveStream {
                window_label: window_label.to_string(),
                cancelled: Arc::clone(&cancelled),
                notify: Arc::clone(&notify),
            },
        );
        drop(map);

        let ctx = ActiveStreamContext {
            stream_id: key.clone(),
            cancelled,
            notify,
        };
        let guard = StreamGuard {
            registry: Arc::clone(self),
            stream_id: key,
        };
        Ok((ctx, guard))
    }

    /// Cancels an active stream only if it belongs to `window_label`.
    pub(crate) fn cancel(&self, window_label: &str, stream_id: &str) -> bool {
        let map = self.active.lock().unwrap_or_else(|e| e.into_inner());
        let Some(entry) = map.get(stream_id) else {
            return false;
        };
        if entry.window_label != window_label {
            return false;
        }
        entry.cancelled.store(true, Ordering::SeqCst);
        entry.notify.notify_waiters();
        true
    }

    /// Cancels every active stream owned by `window_label` (called when that window closes).
    pub(crate) fn cancel_for_window(&self, window_label: &str) {
        let map = self.active.lock().unwrap_or_else(|e| e.into_inner());
        for entry in map.values() {
            if entry.window_label == window_label {
                entry.cancelled.store(true, Ordering::SeqCst);
                entry.notify.notify_waiters();
            }
        }
    }

    /// Cancels all active streams across all windows (called during graceful shutdown).
    pub(crate) fn cancel_all(&self) {
        let map = self.active.lock().unwrap_or_else(|e| e.into_inner());
        for entry in map.values() {
            entry.cancelled.store(true, Ordering::SeqCst);
            entry.notify.notify_waiters();
        }
    }

    #[allow(dead_code)]
    pub(crate) fn active_count(&self) -> usize {
        self.active.lock().map(|m| m.len()).unwrap_or(0)
    }
}

/// Streaming IPC channel extractor (`FromContext`) that pushes ordered, strongly typed chunks
/// to the calling frontend window while supporting cooperative cancellation (`AbortSignal` / `cancel()`).
pub struct Channel<T> {
    stream_id: Arc<str>,
    window: WindowHandle,
    cancelled: Arc<AtomicBool>,
    notify: Arc<Notify>,
    seq: Arc<AtomicU64>,
    _marker: PhantomData<fn(T)>,
}

impl<T> Clone for Channel<T> {
    fn clone(&self) -> Self {
        Self {
            stream_id: Arc::clone(&self.stream_id),
            window: self.window.clone(),
            cancelled: Arc::clone(&self.cancelled),
            notify: Arc::clone(&self.notify),
            seq: Arc::clone(&self.seq),
            _marker: PhantomData,
        }
    }
}

impl<T> Channel<T> {
    pub(crate) fn new(
        stream_id: String,
        window: WindowHandle,
        cancelled: Arc<AtomicBool>,
        notify: Arc<Notify>,
    ) -> Self {
        Self {
            stream_id: Arc::from(stream_id),
            window,
            cancelled,
            notify,
            seq: Arc::new(AtomicU64::new(0)),
            _marker: PhantomData,
        }
    }

    /// Returns the opaque stream identifier associated with this invocation.
    pub fn stream_id(&self) -> &str {
        &self.stream_id
    }

    /// Returns `true` if the frontend cancelled the stream, its window closed, or the app is shutting down.
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    /// Resolves once the stream is cancelled (race-free for use in `tokio::select!`).
    pub async fn cancelled(&self) {
        loop {
            let notified = self.notify.notified();
            if self.is_cancelled() {
                return;
            }
            notified.await;
        }
    }

    /// Pushes a typed chunk to the frontend `window.forge.stream` callback.
    pub fn send(&self, item: T) -> Result<(), ForgeError>
    where
        T: Serialize,
    {
        if self.is_cancelled() {
            return Err(ForgeError::new(
                codes::STREAM_CANCELLED,
                "IPC stream was cancelled by caller or shutdown",
            ));
        }
        let seq = self.seq.fetch_add(1, Ordering::Relaxed);
        let event_name = format!("__forge:stream:{}", self.stream_id);
        let value = serde_json::to_value(item).map_err(|err| {
            ForgeError::new(
                codes::SERIALIZE_ERROR,
                format!("failed to serialize stream chunk: {err}"),
            )
        })?;
        self.window.emit(
            event_name,
            json!({
                "seq": seq,
                "kind": "data",
                "data": value,
            }),
        )
    }
}
