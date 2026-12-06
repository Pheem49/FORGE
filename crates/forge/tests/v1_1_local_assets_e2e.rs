use std::fs;

use forge::App;
use http::{Method, Request, StatusCode};

fn encode_asset_url(path: &std::path::Path) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");
    let mut encoded = String::with_capacity(raw.len() * 2);
    for &b in raw.as_bytes() {
        let safe = b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~');
        if safe {
            encoded.push(b as char);
        } else {
            encoded.push_str(&format!("%{b:02X}"));
        }
    }
    format!("/__forge_asset/{encoded}")
}

#[tokio::test]
async fn local_assets_deny_by_default_and_enforce_scope_range_and_sandbox() {
    let allowed_dir = tempfile::tempdir().unwrap();
    let outside_dir = tempfile::tempdir().unwrap();

    let media_file = allowed_dir.path().join("sample.mp4");
    let media_bytes: Vec<u8> = (0u8..100).collect();
    fs::write(&media_file, &media_bytes).unwrap();

    let html_file = allowed_dir.path().join("untrusted.html");
    fs::write(&html_file, b"<html><head></head><body>hi</body></html>").unwrap();

    let secret_file = outside_dir.path().join("secret.txt");
    fs::write(&secret_file, b"top-secret").unwrap();

    // 1. Empty `[assets].scope` denies all local asset requests by default.
    let denied_app = App::new()
        .configure(|cfg| {
            cfg.with_memory_asset("/index.html", b"<h1>hi</h1>".to_vec());
        })
        .headless()
        .unwrap();

    let res = denied_app.get_asset(&encode_asset_url(&media_file)).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);

    // 2. Dynamic runtime grant (`allow_asset_file`) authorizes ONLY that single file.
    denied_app
        .app_handle()
        .allow_asset_file(&media_file)
        .unwrap();
    let res = denied_app.get_asset(&encode_asset_url(&media_file)).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.body, media_bytes);
    assert_eq!(
        res.headers
            .get("content-type")
            .and_then(|v| v.to_str().ok()),
        Some("video/mp4")
    );
    assert_eq!(
        res.headers
            .get("content-security-policy")
            .and_then(|v| v.to_str().ok()),
        Some("default-src 'none'; sandbox")
    );

    // Sibling file in the same directory remains forbidden until explicitly allowed.
    let sibling_res = denied_app.get_asset(&encode_asset_url(&html_file)).await;
    assert_eq!(sibling_res.status, StatusCode::FORBIDDEN);

    // 3. Declarative `[assets].scope` authorizes the whole directory with Range support.
    let scope_dir = allowed_dir.path().to_string_lossy().into_owned();
    let app = App::new()
        .configure(move |cfg| {
            cfg.with_memory_asset("/index.html", b"<h1>hi</h1>".to_vec());
            cfg.assets.scope = vec![scope_dir];
        })
        .headless()
        .unwrap();

    // Full 200 OK
    let ok = app.get_asset(&encode_asset_url(&media_file)).await;
    assert_eq!(ok.status, StatusCode::OK);
    assert_eq!(
        ok.headers
            .get("accept-ranges")
            .and_then(|v| v.to_str().ok()),
        Some("bytes")
    );

    // RFC 9110 Range 206 Partial Content
    let range_req = Request::builder()
        .method(Method::GET)
        .uri(encode_asset_url(&media_file))
        .header("range", "bytes=10-19")
        .body(Vec::new())
        .unwrap();
    let partial = app.raw_exchange(range_req).await;
    assert_eq!(partial.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(partial.body, &media_bytes[10..=19]);
    assert_eq!(
        partial
            .headers
            .get("content-range")
            .and_then(|v| v.to_str().ok()),
        Some("bytes 10-19/100")
    );

    // Out-of-bounds Range 416
    let bad_range_req = Request::builder()
        .method(Method::GET)
        .uri(encode_asset_url(&media_file))
        .header("range", "bytes=500-600")
        .body(Vec::new())
        .unwrap();
    let bad_range = app.raw_exchange(bad_range_req).await;
    assert_eq!(bad_range.status, StatusCode::RANGE_NOT_SATISFIABLE);

    // Untrusted HTML file MUST NOT undergo bootstrap.js injection and MUST carry sandbox CSP.
    let html_res = app.get_asset(&encode_asset_url(&html_file)).await;
    assert_eq!(html_res.status, StatusCode::OK);
    let html_str = String::from_utf8_lossy(&html_res.body);
    assert!(
        !html_str.contains("/__forge/bootstrap.js"),
        "scoped user HTML must never receive bootstrap.js injection"
    );
    assert_eq!(
        html_res
            .headers
            .get("content-security-policy")
            .and_then(|v| v.to_str().ok()),
        Some("default-src 'none'; sandbox")
    );

    // Outside-scope file is forbidden (403).
    let outside_res = app.get_asset(&encode_asset_url(&secret_file)).await;
    assert_eq!(outside_res.status, StatusCode::FORBIDDEN);

    // Missing file inside allowed dir returns 404 (not 403).
    let missing_in_scope = allowed_dir.path().join("does-not-exist.png");
    let missing_res = app.get_asset(&encode_asset_url(&missing_in_scope)).await;
    assert_eq!(missing_res.status, StatusCode::NOT_FOUND);

    // Traversal `..` escaping allowed_dir into outside_dir is blocked (403).
    let traversal = allowed_dir
        .path()
        .join("..")
        .join(outside_dir.path().file_name().unwrap())
        .join("secret.txt");
    let traversal_res = app.get_asset(&encode_asset_url(&traversal)).await;
    assert_eq!(traversal_res.status, StatusCode::FORBIDDEN);

    // Symlink escape on Unix is blocked (403).
    #[cfg(unix)]
    {
        let symlink_path = allowed_dir.path().join("escape_link.txt");
        std::os::unix::fs::symlink(&secret_file, &symlink_path).unwrap();
        let sym_res = app.get_asset(&encode_asset_url(&symlink_path)).await;
        assert_eq!(sym_res.status, StatusCode::FORBIDDEN);
    }

    // Bootstrap exposes `convertFileSrc`.
    let bootstrap = app.get_asset("/__forge/bootstrap.js").await;
    assert_eq!(bootstrap.status, StatusCode::OK);
    let bs_text = String::from_utf8_lossy(&bootstrap.body);
    assert!(bs_text.contains("convertFileSrc"));
}
