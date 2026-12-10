use http::{Method, StatusCode};

use super::ForgeKernel;
use super::http::{build_response, plain_response};
use crate::runtime::ProtocolResponse;

const BOOTSTRAP_TEMPLATE: &str = include_str!("bootstrap.js");

impl ForgeKernel {
    pub(super) fn serve_bootstrap(&self, method: &Method, window_label: &str) -> ProtocolResponse {
        if *method != Method::GET && *method != Method::HEAD {
            return plain_response(
                StatusCode::METHOD_NOT_ALLOWED,
                b"Method Not Allowed".to_vec(),
                self.active_csp(),
            );
        }

        let token_js = serde_json::to_string(&self.launch_token).unwrap_or_else(|_| "\"\"".into());
        let active_runtime = self.config.runtime.default;
        let active_engine = active_runtime.engine_for_current_os();
        let runtime_js =
            serde_json::to_string(active_runtime.as_str()).unwrap_or_else(|_| "\"webview\"".into());
        let engine_js = serde_json::to_string(active_engine.as_str())
            .unwrap_or_else(|_| "\"webkitgtk\"".into());
        let is_chromium_js = if active_engine.is_chromium() {
            "true"
        } else {
            "false"
        };
        let window_js = serde_json::to_string(window_label).unwrap_or_else(|_| "\"main\"".into());
        let smoke_js = if std::env::var("FORGE_SMOKE_TEST").ok().as_deref() == Some("1") {
            "true"
        } else {
            "false"
        };

        let script = BOOTSTRAP_TEMPLATE
            .replace("__FORGE_TOKEN__", &token_js)
            .replace("__FORGE_RUNTIME__", &runtime_js)
            .replace("__FORGE_ENGINE__", &engine_js)
            .replace("__FORGE_IS_CHROMIUM__", is_chromium_js)
            .replace("__FORGE_WINDOW__", &window_js)
            .replace("__FORGE_SMOKE__", smoke_js);

        let content_len = script.len();
        let body = if *method == Method::HEAD {
            Vec::new()
        } else {
            script.into_bytes()
        };

        build_response(
            StatusCode::OK,
            "text/javascript; charset=utf-8",
            body,
            content_len,
            true,
            self.active_csp(),
        )
    }
}
