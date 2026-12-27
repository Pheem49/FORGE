use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io::{Cursor, Read};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use http::Uri;
use serde::{Deserialize, Serialize};

use crate::config::{AppConfig, HttpConfig};
use crate::error::{ForgeError, codes};
use crate::plugins::VaultSecretResolver;
use crate::schema::TsSchema;
use crate::stream::Channel;
use crate::{App, Plugin, RawBytes, State, impl_forge_schema};

const STREAM_READ_BUF_BYTES: usize = 8 * 1024;
const MAX_SSE_LINE_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct HttpRequestReq {
    pub url: String,
    #[serde(default)]
    pub method: Option<String>,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    /// Optional headers containing `${vault:<key>}` templates resolved strictly inside the Rust
    /// host process from `VaultPlugin` (governed by `[http.vault_key_origins]` and `[http].allow_vault_keys`) so secrets never
    /// enter the WebView JavaScript heap.
    #[serde(default)]
    pub vault_headers: BTreeMap<String, String>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub timeout_ms: Option<u64>,
}

impl_forge_schema!(struct HttpRequestReq {
    url: String,
    method?: String,
    headers?: BTreeMap<String, String>,
    vault_headers?: BTreeMap<String, String>,
    body?: String,
    timeout_ms?: u64,
});

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct HttpStreamReq {
    pub url: String,
    #[serde(default)]
    pub method: Option<String>,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    /// Optional headers containing `${vault:<key>}` templates resolved inside Rust from `VaultPlugin`.
    #[serde(default)]
    pub vault_headers: BTreeMap<String, String>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    /// Limits connecting, waiting for response headers, and each gap without incoming data.
    /// It does not limit the total stream duration. Defaults to `[http].timeout_ms`.
    pub timeout_ms: Option<u64>,
    /// When `true`, parses incoming `text/event-stream` frames into structured `Sse` events.
    #[serde(default)]
    pub sse: bool,
}

impl_forge_schema!(struct HttpStreamReq {
    url: String,
    method?: String,
    headers?: BTreeMap<String, String>,
    vault_headers?: BTreeMap<String, String>,
    body?: String,
    timeout_ms?: u64,
    sse?: bool,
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

/// Incremental event emitted by `http.stream` over `Channel<HttpStreamEvent>`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HttpStreamEvent {
    Chunk {
        text: String,
    },
    Sse {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        event: Option<String>,
        data: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
    },
}

impl TsSchema for HttpStreamEvent {
    fn ts_type() -> String {
        "HttpStreamEvent".to_string()
    }

    fn register_defs(defs: &mut BTreeMap<String, String>) {
        defs.entry("HttpStreamEvent".to_string()).or_insert_with(|| {
            "export type HttpStreamEvent = { kind: \"chunk\"; text: string } | { kind: \"sse\"; event?: string | null; data: string; id?: string | null };".to_string()
        });
    }
}

/// Final summary returned when `http.stream` completes or is cooperatively cancelled.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct HttpStreamSummary {
    pub status: u16,
    pub ok: bool,
    pub headers: BTreeMap<String, String>,
    pub chunks: u64,
    pub cancelled: bool,
}

impl_forge_schema!(
    struct HttpStreamSummary {
        status: u16,
        ok: bool,
        headers: BTreeMap<String, String>,
        chunks: u64,
        cancelled: bool,
    }
);

/// Raw validated HTTP response returned by an [`HttpTransport`].
#[derive(Debug, Clone)]
pub struct RawHttpResponse {
    pub status: u16,
    pub headers: BTreeMap<String, String>,
    pub body: Vec<u8>,
}

/// Incremental HTTP response stream returned by [`HttpTransport::send_stream`].
pub struct StreamedHttpResponse {
    pub status: u16,
    pub headers: BTreeMap<String, String>,
    pub reader: Box<dyn Read + Send>,
}

/// Validated outbound HTTP request passed into [`HttpTransport::send`] and [`HttpTransport::send_stream`].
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

    /// Executes an outbound request returning a streaming body reader.
    /// Defaults to buffering via [`Self::send`] for custom transports that only implement `send`.
    fn send_stream(&self, req: &ValidatedHttpRequest) -> Result<StreamedHttpResponse, ForgeError> {
        let raw = self.send(req)?;
        Ok(StreamedHttpResponse {
            status: raw.status,
            headers: raw.headers,
            reader: Box::new(Cursor::new(raw.body)),
        })
    }
}

/// Default `ureq`-backed HTTP transport with manual redirect handling (so every redirect hop
/// is re-validated against `[http].allow_origins`) and bounded response reads.
#[derive(Default, Clone)]
pub struct UreqHttpTransport;

impl UreqHttpTransport {
    pub fn new() -> Self {
        Self
    }

    fn run_ureq(
        req: &ValidatedHttpRequest,
        use_global_timeout: bool,
    ) -> Result<http::Response<ureq::Body>, ForgeError> {
        let mut cfg = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0);
        // Streams (e.g. long LLM completions) have no total deadline: they fail only when
        // connecting, awaiting headers, or a single read exceeds the timeout.
        if use_global_timeout {
            cfg = cfg.timeout_global(Some(req.timeout));
        } else {
            cfg = cfg
                .timeout_connect(Some(req.timeout))
                .timeout_recv_response(Some(req.timeout))
                .timeout_per_read(Some(req.timeout));
        }
        let agent: ureq::Agent = cfg.build().into();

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

        agent
            .run(http_req)
            .map_err(|e| ForgeError::internal(codes::IO_ERROR, format!("HTTP request failed: {e}")))
    }
}

impl HttpTransport for UreqHttpTransport {
    fn send(&self, req: &ValidatedHttpRequest) -> Result<RawHttpResponse, ForgeError> {
        let mut res = Self::run_ureq(req, true)?;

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

    fn send_stream(&self, req: &ValidatedHttpRequest) -> Result<StreamedHttpResponse, ForgeError> {
        let res = Self::run_ureq(req, false)?;

        let status = res.status().as_u16();
        let mut headers = BTreeMap::new();
        for (k, v) in res.headers() {
            if let Ok(val) = v.to_str() {
                headers.insert(k.as_str().to_ascii_lowercase(), val.to_string());
            }
        }

        let reader = res.into_body().into_reader();
        Ok(StreamedHttpResponse {
            status,
            headers,
            reader: Box::new(reader),
        })
    }
}

#[derive(Clone)]
struct MockStreamRoute {
    status: u16,
    headers: BTreeMap<String, String>,
    chunks: Vec<Vec<u8>>,
    chunk_delay: Duration,
}

struct ChunkedReader {
    chunks: VecDeque<Vec<u8>>,
    current: Vec<u8>,
    offset: usize,
    chunk_delay: Duration,
}

impl Read for ChunkedReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.offset >= self.current.len() {
            let Some(next) = self.chunks.pop_front() else {
                return Ok(0);
            };
            if !self.chunk_delay.is_zero() {
                std::thread::sleep(self.chunk_delay);
            }
            self.current = next;
            self.offset = 0;
        }
        let remaining = &self.current[self.offset..];
        let to_copy = remaining.len().min(buf.len());
        buf[..to_copy].copy_from_slice(&remaining[..to_copy]);
        self.offset += to_copy;
        Ok(to_copy)
    }
}

/// Deterministic mock [`HttpTransport`] for `HeadlessApp` tests.
#[derive(Default, Clone)]
pub struct MemoryHttpTransport {
    routes: Arc<Mutex<BTreeMap<String, RawHttpResponse>>>,
    stream_routes: Arc<Mutex<BTreeMap<String, MockStreamRoute>>>,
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

    /// Registers a chunked streaming route for `http.stream` headless tests.
    pub fn with_stream_chunks(
        self,
        url: impl Into<String>,
        status: u16,
        headers: BTreeMap<String, String>,
        chunks: impl IntoIterator<Item = impl Into<Vec<u8>>>,
    ) -> Self {
        self.with_stream_chunks_delayed(url, status, headers, chunks, Duration::ZERO)
    }

    /// Registers a chunked streaming route with a deterministic delay per chunk (useful for testing
    /// mid-stream cooperative cancellation in `HeadlessApp`).
    pub fn with_stream_chunks_delayed(
        self,
        url: impl Into<String>,
        status: u16,
        headers: BTreeMap<String, String>,
        chunks: impl IntoIterator<Item = impl Into<Vec<u8>>>,
        chunk_delay: Duration,
    ) -> Self {
        if let Ok(mut g) = self.stream_routes.lock() {
            g.insert(
                url.into(),
                MockStreamRoute {
                    status,
                    headers,
                    chunks: chunks.into_iter().map(Into::into).collect(),
                    chunk_delay,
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

    fn send_stream(&self, req: &ValidatedHttpRequest) -> Result<StreamedHttpResponse, ForgeError> {
        let maybe_stream = {
            let guard = self.stream_routes.lock().unwrap_or_else(|e| e.into_inner());
            guard.get(&req.url).cloned()
        };
        if let Some(route) = maybe_stream {
            if let Ok(mut g) = self.recorded.lock() {
                g.push(req.clone());
            }
            return Ok(StreamedHttpResponse {
                status: route.status,
                headers: route.headers,
                reader: Box::new(ChunkedReader {
                    chunks: route.chunks.into_iter().collect(),
                    current: Vec::new(),
                    offset: 0,
                    chunk_delay: route.chunk_delay,
                }),
            });
        }
        let raw = self.send(req)?;
        Ok(StreamedHttpResponse {
            status: raw.status,
            headers: raw.headers,
            reader: Box::new(Cursor::new(raw.body)),
        })
    }
}

struct HttpPluginState {
    transport: Arc<dyn HttpTransport>,
}

/// Allow-listed Rust HTTP client plugin (`http.request`, `http.request_bytes`, `http.stream`)
/// bypassing WebView CORS while enforcing `[http].allow_origins`, `[http].allow_localhost`,
/// HTTPS-by-default, redirect SSRF checks, response caps, and zero-key-leak `${vault:<key>}`
/// secret header injection.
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
            let http = &ctx.config().http;
            for key in &http.allow_vault_keys {
                if !http.vault_key_origins.contains_key(key) && http.allow_origins.len() > 1 {
                    eprintln!(
                        "[FORGE] warning: vault key '{key}' may be sent to every [http].allow_origins entry; bind it with [http.vault_key_origins]"
                    );
                }
            }
            ctx.insert_state(HttpPluginState { transport });
            Ok(())
        })
        .command_typed("http.request", cmd_http_request)
        .command_typed("http.request_bytes", cmd_http_request_bytes)
        .command_typed("http.stream", cmd_http_stream)
    }
}

fn is_localhost_host(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "::1" | "[::1]")
}

fn uri_origin_key(uri: &Uri) -> String {
    let scheme = uri.scheme_str().unwrap_or("").to_ascii_lowercase();
    let authority = uri.authority();
    let host = authority
        .map(|a| a.host().to_ascii_lowercase())
        .unwrap_or_default();
    let port = authority
        .and_then(|a| a.port_u16())
        .unwrap_or(if scheme == "https" { 443 } else { 80 });
    format!("{scheme}://{host}:{port}")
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

    let authority = uri.authority().ok_or_else(|| {
        ForgeError::bad_request(codes::INVALID_PAYLOAD, "HTTP URL must include a host")
    })?;
    if authority.as_str().contains('@') {
        return Err(ForgeError::forbidden(
            codes::PERMISSION_DENIED,
            "URL userinfo credentials ('user@host') are blocked by HttpPlugin",
        ));
    }

    let scheme = uri.scheme_str().unwrap_or("").to_ascii_lowercase();
    let host = authority.host().to_ascii_lowercase();
    let port = authority
        .port_u16()
        .unwrap_or(if scheme == "https" { 443 } else { 80 });
    let localhost_http = scheme == "http" && cfg.allow_localhost && is_localhost_host(&host);

    match scheme.as_str() {
        "https" => {}
        "http" if cfg.allow_http || localhost_http => {}
        "http" => {
            return Err(ForgeError::forbidden(
                codes::PERMISSION_DENIED,
                "plain HTTP is disabled by default (set [http].allow_http = true or [http].allow_localhost = true for loopback)",
            ));
        }
        other => {
            return Err(ForgeError::forbidden(
                codes::PERMISSION_DENIED,
                format!("URL scheme '{other}:' is not allowed by HttpPlugin"),
            ));
        }
    }

    let allowed = localhost_http || uri_matches_any(&uri, &cfg.allow_origins);

    if !allowed {
        return Err(ForgeError::forbidden(
            codes::PERMISSION_DENIED,
            format!("origin '{scheme}://{host}:{port}' is not allowed in [http].allow_origins"),
        ));
    }

    Ok(uri)
}

fn uri_matches_any(uri: &Uri, patterns: &[String]) -> bool {
    let Some(authority) = uri.authority() else {
        return false;
    };
    let scheme = uri.scheme_str().unwrap_or("").to_ascii_lowercase();
    let host = authority.host().to_ascii_lowercase();
    let port = authority
        .port_u16()
        .unwrap_or(if scheme == "https" { 443 } else { 80 });
    patterns
        .iter()
        .any(|pattern| origin_matches(pattern, &scheme, &host, port))
}

/// Checks that `[http]` permits sending vault `key` to `uri`.
///
/// Keys bound in `vault_key_origins` may only reach those origins. Unbound `allow_vault_keys`
/// may reach any explicit `allow_origins` entry, but never a loopback port that is reachable
/// solely through the blanket `allow_localhost` opt-in.
fn check_vault_key_origin(key: &str, uri: &Uri, cfg: &HttpConfig) -> Result<(), ForgeError> {
    let (permitted, setting) = if let Some(origins) = cfg.vault_key_origins.get(key) {
        (uri_matches_any(uri, origins), "vault_key_origins")
    } else if cfg.allow_vault_keys.iter().any(|k| k == key) {
        (uri_matches_any(uri, &cfg.allow_origins), "allow_origins")
    } else {
        return Err(ForgeError::forbidden(
            codes::PERMISSION_DENIED,
            format!(
                "vault key '{key}' is not permitted in [http.vault_key_origins] or [http].allow_vault_keys for vault_headers"
            ),
        ));
    };
    if permitted {
        return Ok(());
    }
    Err(ForgeError::forbidden(
        codes::PERMISSION_DENIED,
        format!(
            "vault key '{key}' may not be sent to '{}' (not listed for it in [http].{setting})",
            uri_origin_key(uri)
        ),
    ))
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

fn resolve_vault_headers(
    headers: &mut BTreeMap<String, String>,
    vault_headers: &BTreeMap<String, String>,
    raw_url: &str,
    cfg: &HttpConfig,
    app_identifier: &str,
    resolver: Option<&VaultSecretResolver>,
) -> Result<BTreeSet<String>, ForgeError> {
    let mut sensitive_names = BTreeSet::new();
    if vault_headers.is_empty() {
        return Ok(sensitive_names);
    }
    let uri = validate_url_against_policy(raw_url, cfg)?;

    let resolver = resolver.ok_or_else(|| {
        ForgeError::internal(
            codes::APP_ERROR,
            "VaultPlugin must be registered to resolve vault_headers (${vault:...})",
        )
    })?;

    for (name, template) in vault_headers {
        let trimmed_name = name.trim();
        if trimmed_name.is_empty()
            || trimmed_name.contains('\r')
            || trimmed_name.contains('\n')
            || trimmed_name.contains('\0')
        {
            return Err(ForgeError::bad_request(
                codes::INVALID_PAYLOAD,
                "invalid vault_headers header name",
            ));
        }

        let mut resolved = String::with_capacity(template.len());
        let mut cursor = template.as_str();
        let mut saw_placeholder = false;

        while let Some(start) = cursor.find("${vault:") {
            resolved.push_str(&cursor[..start]);
            let after_prefix = &cursor[start + "${vault:".len()..];
            let Some(end) = after_prefix.find('}') else {
                return Err(ForgeError::bad_request(
                    codes::INVALID_PAYLOAD,
                    "unterminated ${vault:...} placeholder in vault_headers",
                ));
            };
            let key = after_prefix[..end].trim();
            if key.is_empty() || key.contains('\0') {
                return Err(ForgeError::bad_request(
                    codes::INVALID_PAYLOAD,
                    "empty or invalid vault key inside ${vault:...} placeholder",
                ));
            }
            check_vault_key_origin(key, &uri, cfg)?;
            let secret = resolver.get(app_identifier, key)?.ok_or_else(|| {
                ForgeError::not_found(
                    codes::IO_ERROR,
                    format!("vault key '{key}' is not stored in the OS keychain"),
                )
            })?;
            if secret.contains('\r') || secret.contains('\n') || secret.contains('\0') {
                return Err(ForgeError::bad_request(
                    codes::INVALID_PAYLOAD,
                    format!("vault key '{key}' contains characters forbidden in HTTP headers"),
                ));
            }
            resolved.push_str(&secret);
            saw_placeholder = true;
            cursor = &after_prefix[end + 1..];
        }
        resolved.push_str(cursor);

        if !saw_placeholder {
            return Err(ForgeError::bad_request(
                codes::INVALID_PAYLOAD,
                format!(
                    "vault_headers entry '{trimmed_name}' must contain at least one ${{vault:<key>}} placeholder"
                ),
            ));
        }

        sensitive_names.insert(trimmed_name.to_ascii_lowercase());
        headers.insert(trimmed_name.to_string(), resolved);
    }

    Ok(sensitive_names)
}

fn strip_sensitive_headers_on_cross_origin(
    headers: &mut BTreeMap<String, String>,
    sensitive_vault_headers: &BTreeSet<String>,
) {
    headers.retain(|k, _| {
        let lower = k.to_ascii_lowercase();
        !matches!(
            lower.as_str(),
            "authorization" | "proxy-authorization" | "cookie" | "x-api-key"
        ) && !sensitive_vault_headers.contains(&lower)
    });
}

fn execute_with_redirects(
    transport: &Arc<dyn HttpTransport>,
    cfg: &HttpConfig,
    app_identifier: &str,
    resolver: Option<&VaultSecretResolver>,
    mut req: HttpRequestReq,
) -> Result<RawHttpResponse, ForgeError> {
    let sensitive = resolve_vault_headers(
        &mut req.headers,
        &req.vault_headers,
        &req.url,
        cfg,
        app_identifier,
        resolver,
    )?;

    let mut current_url = req.url;
    let mut method = req
        .method
        .unwrap_or_else(|| "GET".to_string())
        .to_ascii_uppercase();
    let mut headers = req.headers;
    let mut body = req.body.map(String::into_bytes);
    let timeout = Duration::from_millis(req.timeout_ms.unwrap_or(cfg.timeout_ms).max(100));
    let mut prev_origin: Option<String> = None;

    for hop in 0..=cfg.max_redirects {
        let parsed = validate_url_against_policy(&current_url, cfg)?;
        let origin = uri_origin_key(&parsed);
        if let Some(prev) = &prev_origin
            && prev != &origin
        {
            strip_sensitive_headers_on_cross_origin(&mut headers, &sensitive);
        }
        prev_origin = Some(origin);

        let validated = ValidatedHttpRequest {
            url: parsed.to_string(),
            method: method.clone(),
            headers: headers.clone(),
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

fn execute_stream_with_redirects(
    transport: &Arc<dyn HttpTransport>,
    cfg: &HttpConfig,
    app_identifier: &str,
    resolver: Option<&VaultSecretResolver>,
    mut req: HttpStreamReq,
    channel: &Channel<HttpStreamEvent>,
) -> Result<HttpStreamSummary, ForgeError> {
    let sensitive = resolve_vault_headers(
        &mut req.headers,
        &req.vault_headers,
        &req.url,
        cfg,
        app_identifier,
        resolver,
    )?;

    let mut current_url = req.url;
    let mut method = req
        .method
        .unwrap_or_else(|| "GET".to_string())
        .to_ascii_uppercase();
    let mut headers = req.headers;
    let mut body = req.body.map(String::into_bytes);
    let timeout = Duration::from_millis(req.timeout_ms.unwrap_or(cfg.timeout_ms).max(100));
    let mut prev_origin: Option<String> = None;

    let mut opened = None;
    for hop in 0..=cfg.max_redirects {
        let parsed = validate_url_against_policy(&current_url, cfg)?;
        let origin = uri_origin_key(&parsed);
        if let Some(prev) = &prev_origin
            && prev != &origin
        {
            strip_sensitive_headers_on_cross_origin(&mut headers, &sensitive);
        }
        prev_origin = Some(origin);

        let validated = ValidatedHttpRequest {
            url: parsed.to_string(),
            method: method.clone(),
            headers: headers.clone(),
            body: body.clone(),
            timeout,
            max_response_bytes: cfg.max_response_bytes,
        };
        let res = transport.send_stream(&validated)?;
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
        opened = Some(res);
        break;
    }

    let mut stream_res = opened.ok_or_else(|| {
        ForgeError::internal(
            codes::IO_ERROR,
            "HTTP redirect loop terminated unexpectedly",
        )
    })?;

    let status = stream_res.status;
    let ok = (200..300).contains(&status);
    let resp_headers = stream_res.headers;
    let mut chunks_emitted: u64 = 0;
    let mut cancelled = false;
    let mut buf = [0u8; STREAM_READ_BUF_BYTES];
    let mut utf8_pending = Vec::new();
    let mut sse_parser = SseParser::default();

    loop {
        if channel.is_cancelled() {
            cancelled = true;
            break;
        }
        let n = stream_res.reader.read(&mut buf).map_err(|e| {
            ForgeError::internal(codes::IO_ERROR, format!("HTTP stream read failed: {e}"))
        })?;
        if n == 0 {
            break;
        }
        if channel.is_cancelled() {
            cancelled = true;
            break;
        }

        let text = decode_utf8_incremental(&mut utf8_pending, &buf[..n]);
        if text.is_empty() {
            continue;
        }

        if req.sse {
            for event in sse_parser.push(&text)? {
                if channel.is_cancelled() {
                    cancelled = true;
                    break;
                }
                if channel.send(event).is_err() {
                    cancelled = true;
                    break;
                }
                chunks_emitted = chunks_emitted.saturating_add(1);
            }
            if cancelled {
                break;
            }
        } else {
            if channel.send(HttpStreamEvent::Chunk { text }).is_err() {
                cancelled = true;
                break;
            }
            chunks_emitted = chunks_emitted.saturating_add(1);
        }
    }

    // Flush any remaining partial UTF-8 bytes or final SSE frame on clean EOF.
    if !cancelled {
        let tail = if utf8_pending.is_empty() {
            String::new()
        } else {
            String::from_utf8_lossy(&utf8_pending).into_owned()
        };
        if req.sse {
            if !tail.is_empty() {
                for event in sse_parser.push(&tail)? {
                    if channel.send(event).is_err() {
                        cancelled = true;
                        break;
                    }
                    chunks_emitted = chunks_emitted.saturating_add(1);
                }
            }
            if !cancelled && let Some(event) = sse_parser.finish() {
                if channel.send(event).is_err() {
                    cancelled = true;
                } else {
                    chunks_emitted = chunks_emitted.saturating_add(1);
                }
            }
        } else if !tail.is_empty() {
            if channel.send(HttpStreamEvent::Chunk { text: tail }).is_err() {
                cancelled = true;
            } else {
                chunks_emitted = chunks_emitted.saturating_add(1);
            }
        }
    }

    Ok(HttpStreamSummary {
        status,
        ok,
        headers: resp_headers,
        chunks: chunks_emitted,
        cancelled,
    })
}

/// Decodes valid UTF-8 prefixes incrementally while holding incomplete multi-byte trailing sequences
/// in `pending` until the next network read arrives.
fn decode_utf8_incremental(pending: &mut Vec<u8>, chunk: &[u8]) -> String {
    pending.extend_from_slice(chunk);
    let mut out = String::new();
    loop {
        match std::str::from_utf8(pending) {
            Ok(valid) => {
                out.push_str(valid);
                pending.clear();
                break;
            }
            Err(err) => {
                let valid_up_to = err.valid_up_to();
                if valid_up_to > 0 {
                    out.push_str(
                        std::str::from_utf8(&pending[..valid_up_to]).expect("valid prefix"),
                    );
                }
                match err.error_len() {
                    Some(invalid_len) => {
                        out.push(char::REPLACEMENT_CHARACTER);
                        pending.drain(..valid_up_to + invalid_len);
                    }
                    None => {
                        // Incomplete multi-byte sequence at end of chunk; preserve for next read.
                        pending.drain(..valid_up_to);
                        break;
                    }
                }
            }
        }
    }
    out
}

#[derive(Default)]
struct SseParser {
    line_buf: String,
    event: Option<String>,
    data_lines: Vec<String>,
    id: Option<String>,
    last_was_cr: bool,
}

impl SseParser {
    fn push(&mut self, text: &str) -> Result<Vec<HttpStreamEvent>, ForgeError> {
        let mut events = Vec::new();
        for ch in text.chars() {
            if self.last_was_cr {
                self.last_was_cr = false;
                if ch == '\n' {
                    continue;
                }
            }
            match ch {
                '\r' => {
                    self.last_was_cr = true;
                    if let Some(ev) = self.process_line() {
                        events.push(ev);
                    }
                }
                '\n' => {
                    if let Some(ev) = self.process_line() {
                        events.push(ev);
                    }
                }
                other => {
                    if self.line_buf.len() >= MAX_SSE_LINE_BYTES {
                        return Err(ForgeError::bad_request(
                            codes::INVALID_PAYLOAD,
                            "SSE line exceeded maximum safety length",
                        ));
                    }
                    self.line_buf.push(other);
                }
            }
        }
        Ok(events)
    }

    fn finish(&mut self) -> Option<HttpStreamEvent> {
        if !self.line_buf.is_empty()
            && let Some(ev) = self.process_line()
        {
            return Some(ev);
        }
        self.dispatch()
    }

    fn process_line(&mut self) -> Option<HttpStreamEvent> {
        let line = std::mem::take(&mut self.line_buf);
        if line.is_empty() {
            return self.dispatch();
        }
        if line.starts_with(':') {
            // SSE comment / heartbeat line
            return None;
        }
        let (field, raw_value) = match line.split_once(':') {
            Some((f, v)) => (f, v.strip_prefix(' ').unwrap_or(v)),
            None => (line.as_str(), ""),
        };
        match field {
            "event" => self.event = Some(raw_value.to_string()),
            "data" => self.data_lines.push(raw_value.to_string()),
            "id" if !raw_value.contains('\0') => self.id = Some(raw_value.to_string()),
            _ => {}
        }
        None
    }

    fn dispatch(&mut self) -> Option<HttpStreamEvent> {
        if self.data_lines.is_empty() && self.event.is_none() {
            return None;
        }
        let data = std::mem::take(&mut self.data_lines).join("\n");
        let event = self.event.take();
        let id = self.id.clone();
        Some(HttpStreamEvent::Sse { event, data, id })
    }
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
    vault: Option<State<VaultSecretResolver>>,
    req: HttpRequestReq,
) -> Result<HttpResponseRes, ForgeError> {
    let transport = Arc::clone(&state.transport);
    let http_cfg = cfg.http.clone();
    let app_id = cfg.app.identifier.clone();
    let raw = tokio::task::spawn_blocking(move || {
        execute_with_redirects(&transport, &http_cfg, &app_id, vault.as_deref(), req)
    })
    .await
    .map_err(|e| ForgeError::internal(codes::APP_ERROR, format!("http task failed: {e}")))??;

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
    vault: Option<State<VaultSecretResolver>>,
    req: HttpRequestReq,
) -> Result<RawBytes, ForgeError> {
    let transport = Arc::clone(&state.transport);
    let http_cfg = cfg.http.clone();
    let app_id = cfg.app.identifier.clone();
    let raw = tokio::task::spawn_blocking(move || {
        execute_with_redirects(&transport, &http_cfg, &app_id, vault.as_deref(), req)
    })
    .await
    .map_err(|e| ForgeError::internal(codes::APP_ERROR, format!("http task failed: {e}")))??;
    Ok(RawBytes(raw.body))
}

async fn cmd_http_stream(
    cfg: AppConfig,
    state: State<HttpPluginState>,
    vault: Option<State<VaultSecretResolver>>,
    channel: Channel<HttpStreamEvent>,
    req: HttpStreamReq,
) -> Result<HttpStreamSummary, ForgeError> {
    let transport = Arc::clone(&state.transport);
    let http_cfg = cfg.http.clone();
    let app_id = cfg.app.identifier.clone();
    tokio::task::spawn_blocking(move || {
        execute_stream_with_redirects(
            &transport,
            &http_cfg,
            &app_id,
            vault.as_deref(),
            req,
            &channel,
        )
    })
    .await
    .map_err(|e| ForgeError::internal(codes::APP_ERROR, format!("http stream failed: {e}")))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::time::Instant;

    /// Serves one response, writing one body byte per 50 ms, then stalls if `hang`.
    fn serve_slowly(bytes: usize, hang: bool) -> ValidatedHttpRequest {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/stream", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let _ = sock.read(&mut [0u8; 4096]);
            let total = bytes + usize::from(hang);
            let _ = write!(sock, "HTTP/1.1 200 OK\r\nContent-Length: {total}\r\n\r\n");
            for _ in 0..bytes {
                std::thread::sleep(Duration::from_millis(50));
                let _ = sock.write_all(b"x");
            }
            if hang {
                std::thread::sleep(Duration::from_secs(5));
            }
        });
        ValidatedHttpRequest {
            url,
            method: "GET".to_string(),
            headers: BTreeMap::new(),
            body: None,
            timeout: Duration::from_millis(500),
            max_response_bytes: 1024,
        }
    }

    #[test]
    fn stream_outlives_timeout_while_data_flows_but_fails_when_stalled() {
        let transport = UreqHttpTransport::new();

        // ~1 s of steady data with a 500 ms timeout.
        let req = serve_slowly(20, false);
        let started = Instant::now();
        let mut body = Vec::new();
        let mut res = transport.send_stream(&req).unwrap();
        res.reader.read_to_end(&mut body).unwrap();
        assert_eq!(body.len(), 20);
        assert!(started.elapsed() > req.timeout);

        let req = serve_slowly(1, true);
        let started = Instant::now();
        let mut res = transport.send_stream(&req).unwrap();
        res.reader
            .read_to_end(&mut Vec::new())
            .expect_err("stalled stream must time out");
        assert!(started.elapsed() < Duration::from_secs(4));

        // Buffered requests keep their total deadline.
        transport
            .send(&serve_slowly(20, false))
            .expect_err("http.request total deadline");
    }
}
