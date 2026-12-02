use std::collections::BTreeMap;
use std::io::Read;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use http::Uri;
use serde::{Deserialize, Serialize};

use crate::config::{AppConfig, HttpConfig};
use crate::error::{ForgeError, codes};
use crate::{App, Plugin, RawBytes, State, impl_forge_schema};

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct HttpRequestReq {
    pub url: String,
    #[serde(default)]
    pub method: Option<String>,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub timeout_ms: Option<u64>,
}

impl_forge_schema!(struct HttpRequestReq {
    url: String,
    method?: String,
    headers?: BTreeMap<String, String>,
    body?: String,
    timeout_ms?: u64,
});

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct HttpResponseRes {
    pub status: u16,
    pub ok: bool,
    pub headers: BTreeMap<String, String>,
    pub body: String,
}

impl_forge_schema!(
    struct HttpResponseRes {
        status: u16,
        ok: bool,
        headers: BTreeMap<String, String>,
        body: String,
    }
);

/// Raw validated HTTP response returned by an [`HttpTransport`].
#[derive(Debug, Clone)]
pub struct RawHttpResponse {
    pub status: u16,
    pub headers: BTreeMap<String, String>,
    pub body: Vec<u8>,
}

/// Validated outbound HTTP request passed into [`HttpTransport::send`].
#[derive(Debug, Clone)]
pub struct ValidatedHttpRequest {
    pub url: String,
    pub method: String,
    pub headers: BTreeMap<String, String>,
    pub body: Option<Vec<u8>>,
    pub timeout: Duration,
    pub max_response_bytes: usize,
}

/// Seam for executing validated outbound HTTP requests (`UreqHttpTransport` or `MemoryHttpTransport`).
pub trait HttpTransport: Send + Sync + 'static {
    fn send(&self, req: &ValidatedHttpRequest) -> Result<RawHttpResponse, ForgeError>;
}

/// Default `ureq`-backed HTTP transport with manual redirect handling (so every redirect hop
/// is re-validated against `[http].allow_origins`) and bounded response reads.
#[derive(Default, Clone)]
pub struct UreqHttpTransport;

impl UreqHttpTransport {
    pub fn new() -> Self {
        Self
    }
}

impl HttpTransport for UreqHttpTransport {
    fn send(&self, req: &ValidatedHttpRequest) -> Result<RawHttpResponse, ForgeError> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .timeout_global(Some(req.timeout))
            .build()
            .into();

        let method = http::Method::from_bytes(req.method.as_bytes()).map_err(|_| {
            ForgeError::bad_request(
                codes::INVALID_PAYLOAD,
                format!("unsupported HTTP method '{}'", req.method),
            )
        })?;

        let mut builder = http::Request::builder().method(method).uri(&req.url);
        for (k, v) in &req.headers {
            builder = builder.header(k.as_str(), v.as_str());
        }
        let http_req = builder
            .body(req.body.clone().unwrap_or_default())
            .map_err(|e| ForgeError::bad_request(codes::INVALID_PAYLOAD, e.to_string()))?;

        let mut res = agent.run(http_req).map_err(|e| {
            ForgeError::internal(codes::IO_ERROR, format!("HTTP request failed: {e}"))
        })?;

        let status = res.status().as_u16();
        let mut headers = BTreeMap::new();
        for (k, v) in res.headers() {
            if let Ok(val) = v.to_str() {
                headers.insert(k.as_str().to_ascii_lowercase(), val.to_string());
            }
        }

        let mut body = Vec::new();
        let mut reader = res.body_mut().as_reader();
        reader
            .by_ref()
            .take((req.max_response_bytes as u64).saturating_add(1))
            .read_to_end(&mut body)
            .map_err(|e| {
                ForgeError::internal(codes::IO_ERROR, format!("HTTP body read failed: {e}"))
            })?;
        if body.len() > req.max_response_bytes {
            return Err(ForgeError::bad_request(
                codes::INVALID_PAYLOAD,
                format!(
                    "HTTP response exceeded {} byte safety limit",
                    req.max_response_bytes
                ),
            ));
        }

        Ok(RawHttpResponse {
            status,
            headers,
            body,
        })
    }
}

/// Deterministic mock [`HttpTransport`] for `HeadlessApp` tests.
#[derive(Default, Clone)]
pub struct MemoryHttpTransport {
    routes: Arc<Mutex<BTreeMap<String, RawHttpResponse>>>,
    recorded: Arc<Mutex<Vec<ValidatedHttpRequest>>>,
}

impl MemoryHttpTransport {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_response(
        self,
        url: impl Into<String>,
        status: u16,
        headers: BTreeMap<String, String>,
        body: impl Into<Vec<u8>>,
    ) -> Self {
        if let Ok(mut g) = self.routes.lock() {
            g.insert(
                url.into(),
                RawHttpResponse {
                    status,
                    headers,
                    body: body.into(),
                },
            );
        }
        self
    }

    pub fn recorded_requests(&self) -> Vec<ValidatedHttpRequest> {
        self.recorded.lock().map(|g| g.clone()).unwrap_or_default()
    }
}

impl HttpTransport for MemoryHttpTransport {
    fn send(&self, req: &ValidatedHttpRequest) -> Result<RawHttpResponse, ForgeError> {
        if let Ok(mut g) = self.recorded.lock() {
            g.push(req.clone());
        }
        let guard = self.routes.lock().unwrap_or_else(|e| e.into_inner());
        let Some(res) = guard.get(&req.url).cloned() else {
            return Err(ForgeError::not_found(
                codes::IO_ERROR,
                format!("no mock HTTP route for '{}'", req.url),
            ));
        };
        if res.body.len() > req.max_response_bytes {
            return Err(ForgeError::bad_request(
                codes::INVALID_PAYLOAD,
                format!(
                    "HTTP response exceeded {} byte safety limit",
                    req.max_response_bytes
                ),
            ));
        }
        Ok(res)
    }
}

struct HttpPluginState {
    transport: Arc<dyn HttpTransport>,
}

/// Allow-listed Rust HTTP client plugin (`http.request`, `http.request_bytes`) bypassing WebView CORS
/// while enforcing `[http].allow_origins`, HTTPS-by-default, redirect SSRF checks, and response caps.
#[derive(Default)]
pub struct HttpPlugin {
    transport: Option<Arc<dyn HttpTransport>>,
}

impl HttpPlugin {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_transport(transport: impl HttpTransport) -> Self {
        Self {
            transport: Some(Arc::new(transport)),
        }
    }
}

impl Plugin for HttpPlugin {
    fn apply(self, app: App) -> App {
        let transport: Arc<dyn HttpTransport> = self
            .transport
            .unwrap_or_else(|| Arc::new(UreqHttpTransport::new()));

        app.setup(move |ctx| {
            ctx.insert_state(HttpPluginState { transport });
            Ok(())
        })
        .command_typed("http.request", cmd_http_request)
        .command_typed("http.request_bytes", cmd_http_request_bytes)
    }
}

fn validate_url_against_policy(raw_url: &str, cfg: &HttpConfig) -> Result<Uri, ForgeError> {
    if raw_url.trim().is_empty() || raw_url.contains('\0') {
        return Err(ForgeError::bad_request(
            codes::INVALID_PAYLOAD,
            "HTTP URL cannot be empty or contain null bytes",
        ));
    }
    let uri: Uri = raw_url.parse().map_err(|e| {
        ForgeError::bad_request(codes::INVALID_PAYLOAD, format!("invalid HTTP URL: {e}"))
    })?;

    let scheme = uri.scheme_str().unwrap_or("").to_ascii_lowercase();
    match scheme.as_str() {
        "https" => {}
        "http" if cfg.allow_http => {}
        "http" => {
            return Err(ForgeError::forbidden(
                codes::PERMISSION_DENIED,
                "plain HTTP is disabled by default (set [http].allow_http = true to permit)",
            ));
        }
        other => {
            return Err(ForgeError::forbidden(
                codes::PERMISSION_DENIED,
                format!("URL scheme '{other}:' is not allowed by HttpPlugin"),
            ));
        }
    }

    let authority = uri.authority().ok_or_else(|| {
        ForgeError::bad_request(codes::INVALID_PAYLOAD, "HTTP URL must include a host")
    })?;
    if authority.as_str().contains('@') {
        return Err(ForgeError::forbidden(
            codes::PERMISSION_DENIED,
            "URL userinfo credentials ('user@host') are blocked by HttpPlugin",
        ));
    }

    let host = authority.host().to_ascii_lowercase();
    let port = authority
        .port_u16()
        .unwrap_or(if scheme == "https" { 443 } else { 80 });

    let allowed = cfg
        .allow_origins
        .iter()
        .any(|pattern| origin_matches(pattern, &scheme, &host, port));

    if !allowed {
        return Err(ForgeError::forbidden(
            codes::PERMISSION_DENIED,
            format!("origin '{scheme}://{host}:{port}' is not allowed in [http].allow_origins"),
        ));
    }

    Ok(uri)
}

fn origin_matches(pattern: &str, scheme: &str, host: &str, port: u16) -> bool {
    let trimmed = pattern.trim().trim_end_matches('/');
    let Some((pat_scheme, rest)) = trimmed.split_once("://") else {
        return false;
    };
    if !pat_scheme.eq_ignore_ascii_case(scheme) {
        return false;
    }
    let host_port = rest.split('/').next().unwrap_or("");
    let (pat_host, pat_port) = match host_port.rsplit_once(':') {
        Some((h, p)) => (h.to_ascii_lowercase(), Some(p)),
        None => (host_port.to_ascii_lowercase(), None),
    };

    let port_ok = match pat_port {
        Some("*") => true,
        Some(p) => p.parse::<u16>().ok() == Some(port),
        None => {
            let default_port = if scheme == "https" { 443 } else { 80 };
            port == default_port
        }
    };
    if !port_ok {
        return false;
    }

    if let Some(suffix) = pat_host.strip_prefix("*.") {
        host.ends_with(&format!(".{suffix}")) && host.len() > suffix.len() + 1
    } else {
        host == pat_host
    }
}

fn execute_with_redirects(
    transport: &Arc<dyn HttpTransport>,
    cfg: &HttpConfig,
    req: HttpRequestReq,
) -> Result<RawHttpResponse, ForgeError> {
    let mut current_url = req.url;
    let mut method = req
        .method
        .unwrap_or_else(|| "GET".to_string())
        .to_ascii_uppercase();
    let mut body = req.body.map(String::into_bytes);
    let timeout = Duration::from_millis(req.timeout_ms.unwrap_or(cfg.timeout_ms).max(100));

    for hop in 0..=cfg.max_redirects {
        let parsed = validate_url_against_policy(&current_url, cfg)?;
        let validated = ValidatedHttpRequest {
            url: parsed.to_string(),
            method: method.clone(),
            headers: req.headers.clone(),
            body: body.clone(),
            timeout,
            max_response_bytes: cfg.max_response_bytes,
        };
        let res = transport.send(&validated)?;
        if matches!(res.status, 301 | 302 | 303 | 307 | 308)
            && let Some(location) = res.headers.get("location")
        {
            if hop == cfg.max_redirects {
                return Err(ForgeError::internal(
                    codes::IO_ERROR,
                    format!("exceeded maximum redirects ({})", cfg.max_redirects),
                ));
            }
            current_url = resolve_redirect_url(&parsed, location)?;
            if res.status == 303 {
                method = "GET".to_string();
                body = None;
            }
            continue;
        }
        return Ok(res);
    }

    Err(ForgeError::internal(
        codes::IO_ERROR,
        "HTTP redirect loop terminated unexpectedly",
    ))
}

fn resolve_redirect_url(base: &Uri, location: &str) -> Result<String, ForgeError> {
    if location.contains("://") {
        return Ok(location.to_string());
    }
    let scheme = base.scheme_str().unwrap_or("https");
    let authority = base
        .authority()
        .ok_or_else(|| ForgeError::bad_request(codes::INVALID_PAYLOAD, "missing base authority"))?;
    if location.starts_with('/') {
        Ok(format!("{scheme}://{authority}{location}"))
    } else {
        Ok(format!("{scheme}://{authority}/{location}"))
    }
}

async fn cmd_http_request(
    cfg: AppConfig,
    state: State<HttpPluginState>,
    req: HttpRequestReq,
) -> Result<HttpResponseRes, ForgeError> {
    let transport = Arc::clone(&state.transport);
    let http_cfg = cfg.http.clone();
    let raw =
        tokio::task::spawn_blocking(move || execute_with_redirects(&transport, &http_cfg, req))
            .await
            .map_err(|e| {
                ForgeError::internal(codes::APP_ERROR, format!("http task failed: {e}"))
            })??;

    Ok(HttpResponseRes {
        status: raw.status,
        ok: (200..300).contains(&raw.status),
        headers: raw.headers,
        body: String::from_utf8_lossy(&raw.body).into_owned(),
    })
}

async fn cmd_http_request_bytes(
    cfg: AppConfig,
    state: State<HttpPluginState>,
    req: HttpRequestReq,
) -> Result<RawBytes, ForgeError> {
    let transport = Arc::clone(&state.transport);
    let http_cfg = cfg.http.clone();
    let raw =
        tokio::task::spawn_blocking(move || execute_with_redirects(&transport, &http_cfg, req))
            .await
            .map_err(|e| {
                ForgeError::internal(codes::APP_ERROR, format!("http task failed: {e}"))
            })??;
    Ok(RawBytes(raw.body))
}
