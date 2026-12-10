use std::sync::Arc;

use http::header::{HeaderName, HeaderValue};
use http::{HeaderMap, Method, StatusCode, Uri};
use tokio::sync::mpsc;

use crate::config::RuntimeKind;
#[cfg(not(all(feature = "webview", feature = "cef")))]
use crate::error::Error;
use crate::error::Result;
use crate::kernel::ForgeKernel;

pub(crate) mod windows;

#[cfg(all(feature = "desktop-ui", any(feature = "webview", feature = "cef")))]
pub(crate) mod desktop_ui;

#[cfg(feature = "webview")]
pub(crate) mod webview;

#[cfg(feature = "cef")]
pub(crate) mod cef;

#[cfg(any(feature = "webview", feature = "cef"))]
pub(crate) use windows::WindowSpec;
pub use windows::{AppHandle, WindowHandle, WindowOptions};
pub(crate) use windows::{CloseDisposition, HostCommand, HostEvent, WindowOp, WindowRegistry};

/// Engine-neutral HTTP-like request passed across the internal runtime seam.
#[derive(Debug)]
pub(crate) struct ProtocolRequest {
    pub window: String,
    pub method: Method,
    pub uri: Uri,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

/// Engine-neutral HTTP-like response produced by [`ForgeKernel`].
#[derive(Debug)]
pub(crate) struct ProtocolResponse {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

/// Outcome of the Phase 1 subprocess pre-initialization gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProcessDisposition {
    ContinueAsHost,
    #[allow(dead_code)]
    SubprocessExited(i32),
}

/// Internal seam satisfied by concrete desktop engine adapters (`WebViewHost`, `CefHost`).
#[allow(dead_code)]
pub(crate) trait RuntimeHost {
    fn enter_process() -> Result<ProcessDisposition> {
        Ok(ProcessDisposition::ContinueAsHost)
    }

    fn run_host(
        kernel: Arc<ForgeKernel>,
        commands: mpsc::UnboundedReceiver<HostCommand>,
    ) -> Result<()>;
}

#[cfg(any(feature = "webview", feature = "cef"))]
pub(crate) fn emit_script(event: &str, payload_json: &str) -> Option<String> {
    serde_json::to_string(event).ok().map(|event_js| {
        format!(
            "if (window.__forge_dispatch) {{ window.__forge_dispatch({event_js}, {payload_json}); }}"
        )
    })
}

/// Converts raw header multimap entries (such as CEF `Request::header_map`) plus optional fallback
/// single-value lookups (`header_by_name`) into an engine-neutral [`HeaderMap`].
///
/// Forwarding every valid header guarantees parity between `WebViewHost` and `CefHost` for
/// `X-Forge-Token`, `X-Forge-Meta`, `X-Forge-Stream-Id`, `Range`, `Sec-Fetch-Site`, and any
/// future protocol headers.
#[allow(dead_code)]
pub(crate) fn build_protocol_headers<M, F>(multimap_entries: M, fallback_entries: F) -> HeaderMap
where
    M: IntoIterator<Item = (String, Vec<String>)>,
    F: IntoIterator<Item = (&'static str, String)>,
{
    let mut headers = HeaderMap::new();
    for (raw_name, values) in multimap_entries {
        let Ok(hn) = HeaderName::from_bytes(raw_name.trim().as_bytes()) else {
            continue;
        };
        for raw_val in values {
            if raw_val.is_empty() {
                continue;
            }
            if let Ok(hv) = HeaderValue::from_str(&raw_val) {
                headers.append(hn.clone(), hv);
            }
        }
    }
    for (name, val) in fallback_entries {
        if val.is_empty() {
            continue;
        }
        let Ok(hn) = HeaderName::from_bytes(name.as_bytes()) else {
            continue;
        };
        if headers.contains_key(&hn) {
            continue;
        }
        if let Ok(hv) = HeaderValue::from_str(&val) {
            headers.insert(hn, hv);
        }
    }
    headers
}

pub(crate) fn enter_process(kind: RuntimeKind) -> Result<ProcessDisposition> {
    match kind {
        RuntimeKind::Webview => {
            #[cfg(feature = "webview")]
            {
                webview::WebViewHost::enter_process()
            }
            #[cfg(not(feature = "webview"))]
            {
                Err(Error::RuntimeUnavailable {
                    requested: RuntimeKind::Webview,
                    reason: "Cargo feature 'forge/webview' is not enabled".into(),
                })
            }
        }
        RuntimeKind::Cef => {
            #[cfg(feature = "cef")]
            {
                cef::CefHost::enter_process()
            }
            #[cfg(not(feature = "cef"))]
            {
                Err(Error::RuntimeUnavailable {
                    requested: RuntimeKind::Cef,
                    reason: "Cargo feature 'forge/cef' is not enabled (run via `forge dev --runtime cef` or pass `--features forge/cef`)".into(),
                })
            }
        }
    }
}

pub(crate) fn run_host(
    kind: RuntimeKind,
    kernel: Arc<ForgeKernel>,
    commands: mpsc::UnboundedReceiver<HostCommand>,
) -> Result<()> {
    match kind {
        RuntimeKind::Webview => {
            #[cfg(feature = "webview")]
            {
                webview::WebViewHost::run_host(kernel, commands)
            }
            #[cfg(not(feature = "webview"))]
            {
                let _ = (kernel, commands);
                Err(Error::RuntimeUnavailable {
                    requested: RuntimeKind::Webview,
                    reason: "Cargo feature 'forge/webview' is not enabled".into(),
                })
            }
        }
        RuntimeKind::Cef => {
            #[cfg(feature = "cef")]
            {
                cef::CefHost::run_host(kernel, commands)
            }
            #[cfg(not(feature = "cef"))]
            {
                let _ = (kernel, commands);
                Err(Error::RuntimeUnavailable {
                    requested: RuntimeKind::Cef,
                    reason: "Cargo feature 'forge/cef' is not enabled".into(),
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::build_protocol_headers;

    #[test]
    fn build_protocol_headers_forwards_all_headers_and_fills_missing_fallbacks() {
        let headers = build_protocol_headers(
            vec![
                ("X-Forge-Token".to_string(), vec!["secret-tok".to_string()]),
                ("Range".to_string(), vec!["bytes=0-15".to_string()]),
                (
                    "X-Forge-Stream-Id".to_string(),
                    vec!["s_1_abcdef".to_string()],
                ),
                (
                    "Accept".to_string(),
                    vec!["text/html".to_string(), "*/*".to_string()],
                ),
                ("Bad Header\r\n".to_string(), vec!["ignored".to_string()]),
            ],
            vec![
                ("x-forge-token", "fallback-ignored".to_string()),
                ("x-forge-meta", "uri:%7B%7D".to_string()),
                ("range", "bytes=99-100".to_string()),
                ("content-type", "".to_string()),
            ],
        );

        assert_eq!(headers.get("x-forge-token").unwrap(), "secret-tok");
        assert_eq!(headers.get("range").unwrap(), "bytes=0-15");
        assert_eq!(headers.get("x-forge-stream-id").unwrap(), "s_1_abcdef");
        assert_eq!(headers.get("x-forge-meta").unwrap(), "uri:%7B%7D");
        assert!(headers.get("content-type").is_none());
        let accepts: Vec<&str> = headers
            .get_all("accept")
            .iter()
            .map(|v| v.to_str().unwrap())
            .collect();
        assert_eq!(accepts, vec!["text/html", "*/*"]);
    }
}
