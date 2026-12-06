use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};

use http::header::RANGE;
use http::{HeaderMap, Method, StatusCode};

use super::ForgeKernel;
use super::http::{
    SCOPED_ASSET_CSP, build_asset_response, plain_response, range_not_satisfiable_response,
};
use crate::runtime::ProtocolResponse;

const BOOTSTRAP_TAG: &str = r#"<script src="/__forge/bootstrap.js"></script>"#;

enum AssetSource<'a> {
    Memory(&'a [u8]),
    Disk(PathBuf),
}

enum ParsedRange {
    /// Inclusive byte range `start..=end`.
    Satisfiable { start: u64, end: u64 },
    /// Syntactically valid `bytes=` range that falls outside `0..total_len`.
    Unsatisfiable,
    /// Unsupported or malformed header — per RFC 9110 §14.2, ignore and serve full `200 OK`.
    Ignore,
}

impl ForgeKernel {
    pub(super) fn serve_static_asset(
        &self,
        method: &Method,
        raw_path: &str,
        req_headers: &HeaderMap,
    ) -> ProtocolResponse {
        let csp = self.active_csp();
        if *method != Method::GET && *method != Method::HEAD {
            return plain_response(
                StatusCode::METHOD_NOT_ALLOWED,
                b"Method Not Allowed".to_vec(),
                csp,
            );
        }

        let Some(clean_rel) = sanitize_asset_path(raw_path) else {
            return plain_response(StatusCode::FORBIDDEN, b"Forbidden".to_vec(), csp);
        };

        let (resolved_rel, source) = match self.locate_asset(&clean_rel) {
            Ok(Some(src)) => (clean_rel, src),
            Ok(None) => {
                if self.config.app.spa_fallback && is_spa_route_candidate(&clean_rel) {
                    match self.locate_asset("index.html") {
                        Ok(Some(src)) => ("index.html".to_string(), src),
                        Ok(None) => {
                            return plain_response(
                                StatusCode::NOT_FOUND,
                                b"Not Found".to_vec(),
                                csp,
                            );
                        }
                        Err(status) => {
                            return plain_response(status, b"Forbidden".to_vec(), csp);
                        }
                    }
                } else {
                    return plain_response(StatusCode::NOT_FOUND, b"Not Found".to_vec(), csp);
                }
            }
            Err(status) => {
                return plain_response(status, b"Forbidden".to_vec(), csp);
            }
        };

        let mime = detect_mime(&resolved_rel);
        let range_header = req_headers.get(RANGE).and_then(|v| v.to_str().ok());

        // HTML assets undergo bootstrap injection so we materialize the injected bytes first.
        if mime.starts_with("text/html") {
            let raw_bytes = match source {
                AssetSource::Memory(slice) => slice.to_vec(),
                AssetSource::Disk(path) => match std::fs::read(&path) {
                    Ok(b) => b,
                    Err(_) => {
                        return plain_response(StatusCode::NOT_FOUND, b"Not Found".to_vec(), csp);
                    }
                },
            };
            let final_bytes = inject_bootstrap_script(&raw_bytes);
            return serve_memory_slice(method, mime, &final_bytes, range_header, csp);
        }

        match source {
            AssetSource::Memory(slice) => {
                serve_memory_slice(method, mime, slice, range_header, csp)
            }
            AssetSource::Disk(path) => serve_disk_file(method, mime, &path, range_header, csp),
        }
    }

    /// Serves a local file authorized by [`AssetScope`] (`/__forge_asset/<encoded-path>`).
    ///
    /// Supports RFC 9110 `Range` (`206`/`416`) streaming for `<video>`/`<audio>`/`<img>`,
    /// never injects `bootstrap.js`, and enforces `SCOPED_ASSET_CSP` (`default-src 'none'; sandbox`).
    pub(super) fn serve_scoped_asset(
        &self,
        method: &Method,
        encoded_path: &str,
        req_headers: &HeaderMap,
    ) -> ProtocolResponse {
        if *method != Method::GET && *method != Method::HEAD {
            return plain_response(
                StatusCode::METHOD_NOT_ALLOWED,
                b"Method Not Allowed".to_vec(),
                SCOPED_ASSET_CSP,
            );
        }

        let canon_path = match self.asset_scope.resolve(encoded_path) {
            Ok(p) => p,
            Err(status) => {
                let msg = match status {
                    StatusCode::BAD_REQUEST => b"Bad Request".to_vec(),
                    StatusCode::NOT_FOUND => b"Not Found".to_vec(),
                    _ => b"Forbidden".to_vec(),
                };
                return plain_response(status, msg, SCOPED_ASSET_CSP);
            }
        };

        let mime = detect_mime(&canon_path.to_string_lossy());
        let range_header = req_headers.get(RANGE).and_then(|v| v.to_str().ok());
        serve_disk_file(method, mime, &canon_path, range_header, SCOPED_ASSET_CSP)
    }

    fn locate_asset(&self, clean_rel: &str) -> Result<Option<AssetSource<'_>>, StatusCode> {
        if let Some(mem_map) = &self.config.in_memory_assets {
            let key = format!("/{clean_rel}");
            return Ok(mem_map.get(&key).map(|b| AssetSource::Memory(b.as_slice())));
        }
        let Some(canon_root) = &self.canonical_assets_root else {
            return Ok(None);
        };
        let candidate = canon_root.join(clean_rel);
        let Ok(canon_target) = candidate.canonicalize() else {
            return Ok(None);
        };
        if !canon_target.starts_with(canon_root) {
            return Err(StatusCode::FORBIDDEN);
        }
        if !canon_target.is_file() {
            return Ok(None);
        }
        Ok(Some(AssetSource::Disk(canon_target)))
    }
}

fn is_spa_route_candidate(clean_rel: &str) -> bool {
    if clean_rel.starts_with("__forge") {
        return false;
    }
    Path::new(clean_rel).extension().is_none()
}

fn parse_single_byte_range(header: &str, total_len: u64) -> ParsedRange {
    let Some(spec) = header.trim().strip_prefix("bytes=") else {
        return ParsedRange::Ignore;
    };
    let spec = spec.trim();
    // Multi-range requests (comma-separated) are ignored in favor of full 200 OK per RFC 9110.
    if spec.is_empty() || spec.contains(',') {
        return ParsedRange::Ignore;
    }
    let Some((start_str, end_str)) = spec.split_once('-') else {
        return ParsedRange::Ignore;
    };
    let start_str = start_str.trim();
    let end_str = end_str.trim();

    if total_len == 0 {
        return ParsedRange::Unsatisfiable;
    }

    if start_str.is_empty() {
        // Suffix byte range: `bytes=-<suffix>`
        let Ok(suffix) = end_str.parse::<u64>() else {
            return ParsedRange::Ignore;
        };
        if suffix == 0 {
            return ParsedRange::Unsatisfiable;
        }
        let start = total_len.saturating_sub(suffix);
        return ParsedRange::Satisfiable {
            start,
            end: total_len - 1,
        };
    }

    let Ok(start) = start_str.parse::<u64>() else {
        return ParsedRange::Ignore;
    };
    if start >= total_len {
        return ParsedRange::Unsatisfiable;
    }

    let end = if end_str.is_empty() {
        total_len - 1
    } else {
        let Ok(parsed_end) = end_str.parse::<u64>() else {
            return ParsedRange::Ignore;
        };
        if parsed_end < start {
            return ParsedRange::Ignore;
        }
        parsed_end.min(total_len - 1)
    };

    ParsedRange::Satisfiable { start, end }
}

fn serve_memory_slice(
    method: &Method,
    mime: &'static str,
    bytes: &[u8],
    range_header: Option<&str>,
    csp: &'static str,
) -> ProtocolResponse {
    let total = bytes.len() as u64;
    if let Some(raw_range) = range_header {
        match parse_single_byte_range(raw_range, total) {
            ParsedRange::Satisfiable { start, end } => {
                let slice = &bytes[start as usize..=end as usize];
                let content_len = slice.len();
                let body = if *method == Method::HEAD {
                    Vec::new()
                } else {
                    slice.to_vec()
                };
                return build_asset_response(
                    StatusCode::PARTIAL_CONTENT,
                    mime,
                    body,
                    content_len,
                    Some(format!("bytes {start}-{end}/{total}")),
                    csp,
                );
            }
            ParsedRange::Unsatisfiable => {
                return range_not_satisfiable_response(total, csp);
            }
            ParsedRange::Ignore => {}
        }
    }

    let content_len = bytes.len();
    let body = if *method == Method::HEAD {
        Vec::new()
    } else {
        bytes.to_vec()
    };
    build_asset_response(StatusCode::OK, mime, body, content_len, None, csp)
}

fn serve_disk_file(
    method: &Method,
    mime: &'static str,
    path: &Path,
    range_header: Option<&str>,
    csp: &'static str,
) -> ProtocolResponse {
    let Ok(mut file) = File::open(path) else {
        return plain_response(StatusCode::NOT_FOUND, b"Not Found".to_vec(), csp);
    };
    let Ok(meta) = file.metadata() else {
        return plain_response(StatusCode::NOT_FOUND, b"Not Found".to_vec(), csp);
    };
    let total = meta.len();

    if let Some(raw_range) = range_header {
        match parse_single_byte_range(raw_range, total) {
            ParsedRange::Satisfiable { start, end } => {
                let slice_len = (end - start + 1) as usize;
                let body = if *method == Method::HEAD {
                    Vec::new()
                } else {
                    if file.seek(SeekFrom::Start(start)).is_err() {
                        return plain_response(
                            StatusCode::INTERNAL_SERVER_ERROR,
                            b"Seek Failed".to_vec(),
                            csp,
                        );
                    }
                    let mut buf = Vec::with_capacity(slice_len);
                    if file.take(slice_len as u64).read_to_end(&mut buf).is_err() {
                        return plain_response(
                            StatusCode::INTERNAL_SERVER_ERROR,
                            b"Read Failed".to_vec(),
                            csp,
                        );
                    }
                    buf
                };
                return build_asset_response(
                    StatusCode::PARTIAL_CONTENT,
                    mime,
                    body,
                    slice_len,
                    Some(format!("bytes {start}-{end}/{total}")),
                    csp,
                );
            }
            ParsedRange::Unsatisfiable => {
                return range_not_satisfiable_response(total, csp);
            }
            ParsedRange::Ignore => {}
        }
    }

    let content_len = total as usize;
    let body = if *method == Method::HEAD {
        Vec::new()
    } else {
        let mut buf = Vec::with_capacity(content_len);
        if file.read_to_end(&mut buf).is_err() {
            return plain_response(StatusCode::NOT_FOUND, b"Not Found".to_vec(), csp);
        }
        buf
    };
    build_asset_response(StatusCode::OK, mime, body, content_len, None, csp)
}

pub(super) fn sanitize_asset_path(raw_path: &str) -> Option<String> {
    let decoded = percent_decode(raw_path);
    if decoded.contains('\0') || decoded.contains('\\') {
        return None;
    }
    let trimmed = decoded.trim_start_matches('/');
    if trimmed.is_empty() {
        return Some("index.html".to_string());
    }

    let path = Path::new(trimmed);
    let mut parts = Vec::new();
    for comp in path.components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg.to_str()?;
                parts.push(s);
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }

    if parts.is_empty() {
        Some("index.html".to_string())
    } else {
        Some(parts.join("/"))
    }
}

pub(super) fn inject_bootstrap_script(html_bytes: &[u8]) -> Vec<u8> {
    let Ok(html) = std::str::from_utf8(html_bytes) else {
        return html_bytes.to_vec();
    };
    if html.contains("/__forge/bootstrap.js") {
        return html_bytes.to_vec();
    }

    let lower = html.to_ascii_lowercase();
    if let Some(head_idx) = lower.find("<head")
        && let Some(rel_close) = lower[head_idx..].find('>')
    {
        let insert_pos = head_idx + rel_close + 1;
        let mut out = String::with_capacity(html.len() + BOOTSTRAP_TAG.len() + 1);
        out.push_str(&html[..insert_pos]);
        out.push_str(BOOTSTRAP_TAG);
        out.push_str(&html[insert_pos..]);
        return out.into_bytes();
    }

    let mut out = String::with_capacity(html.len() + BOOTSTRAP_TAG.len());
    out.push_str(BOOTSTRAP_TAG);
    out.push_str(html);
    out.into_bytes()
}

pub(super) fn detect_mime(rel_path: &str) -> &'static str {
    match Path::new(rel_path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .as_deref()
    {
        Some("html" | "htm") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("avif") => "image/avif",
        Some("bmp") => "image/bmp",
        Some("ico") => "image/x-icon",
        Some("woff2") => "font/woff2",
        Some("woff") => "font/woff",
        Some("ttf") => "font/ttf",
        Some("wasm") => "application/wasm",
        Some("txt") => "text/plain; charset=utf-8",
        Some("pdf") => "application/pdf",
        Some("mp4" | "m4v") => "video/mp4",
        Some("webm") => "video/webm",
        Some("mov") => "video/quicktime",
        Some("ogg") => "audio/ogg",
        Some("mp3") => "audio/mpeg",
        Some("wav") => "audio/wav",
        Some("flac") => "audio/flac",
        Some("aac") => "audio/aac",
        Some("m4a") => "audio/mp4",
        _ => "application/octet-stream",
    }
}

pub(crate) fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}
