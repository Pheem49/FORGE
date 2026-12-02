use std::collections::BTreeMap;
use std::sync::Arc;

use forge::{App, DisplayInfo, MenuItemConfig, Theme, ThemePreference};
use serde_json::{Value, json};

// ---------------------------------------------------------------------------
// 1. Dark / Light Theme
// ---------------------------------------------------------------------------

#[tokio::test]
async fn theme_api_reads_manifest_preference_overrides_theme_and_emits_events() {
    let app = App::new()
        .configure(|cfg| {
            cfg.with_memory_asset("/index.html", b"<html><head></head></html>".to_vec());
            cfg.window.theme = ThemePreference::Dark;
            cfg.permissions.allow = vec!["window.*".into()];
        })
        .headless()
        .unwrap();

    // Initial theme reflects `[window].theme = "dark"`.
    let initial: Theme = app.invoke_unit("window.theme").await.unwrap();
    assert_eq!(initial, Theme::Dark);

    // Imperative override via `window.set_theme` updates state and emits `window:theme-changed`.
    app.invoke::<_, ()>("window.set_theme", json!({ "theme": "light" }))
        .await
        .unwrap();
    let updated: Theme = app.invoke_unit("window.theme").await.unwrap();
    assert_eq!(updated, Theme::Light);

    let events = app.take_emitted_events();
    assert!(events.iter().any(|(ev, payload)| {
        ev == "window:theme-changed" && payload["label"] == "main" && payload["theme"] == "light"
    }));

    // Simulated OS theme change also updates observed theme & emits `window:theme-changed`.
    app.simulate_theme_changed("main", Theme::Dark);
    let after_os: Theme = app.invoke_unit("window.theme").await.unwrap();
    assert_eq!(after_os, Theme::Dark);
    let events2 = app.take_emitted_events();
    assert!(
        events2
            .iter()
            .any(|(ev, payload)| { ev == "window:theme-changed" && payload["theme"] == "dark" })
    );
}

// ---------------------------------------------------------------------------
// 2. Native Context Menu
// ---------------------------------------------------------------------------

#[tokio::test]
async fn context_menu_records_items_dispatches_clicks_and_builtin_actions() {
    let app = App::new()
        .configure(|cfg| {
            cfg.with_memory_asset("/index.html", b"<html><head></head></html>".to_vec());
            cfg.permissions.allow = vec!["window.*".into()];
        })
        .headless()
        .unwrap();

    let items = vec![
        MenuItemConfig::item("copy", "Copy"),
        MenuItemConfig::separator(),
        MenuItemConfig::item("forge.quit", "Quit App"),
    ];
    app.invoke::<_, ()>(
        "window.show_context_menu",
        json!({ "items": items, "x": 120, "y": 240 }),
    )
    .await
    .unwrap();

    let (recorded_items, recorded_pos) = app.last_context_menu("main").expect("context menu");
    assert_eq!(recorded_items.len(), 3);
    assert_eq!(recorded_items[0].id.as_deref(), Some("copy"));
    assert_eq!(recorded_pos, Some((120, 240)));

    app.click_context_menu("copy");
    let events = app.take_emitted_events();
    assert!(
        events
            .iter()
            .any(|(ev, payload)| { ev == "context-menu:click" && payload["id"] == "copy" })
    );

    assert!(!app.is_closed());
    app.click_context_menu("forge.quit");
    assert!(app.is_closed());
}

// ---------------------------------------------------------------------------
// 3. Screen / Display API
// ---------------------------------------------------------------------------

#[tokio::test]
async fn screen_api_returns_configured_displays_and_primary_monitor() {
    let app = App::new()
        .configure(|cfg| {
            cfg.with_memory_asset("/index.html", b"<html><head></head></html>".to_vec());
            cfg.permissions.allow = vec!["screen.*".into()];
        })
        .headless()
        .unwrap();

    // Default headless display is 1920x1080 primary.
    let primary: Option<DisplayInfo> = app.invoke_unit("screen.primary").await.unwrap();
    assert_eq!(
        primary.as_ref().map(|d| (d.width, d.height)),
        Some((1920, 1080))
    );

    // Multi-monitor HiDPI override.
    app.set_displays(vec![
        DisplayInfo {
            name: Some("External 4K".into()),
            x: 1920,
            y: 0,
            width: 3840,
            height: 2160,
            scale_factor: 2.0,
            is_primary: false,
        },
        DisplayInfo {
            name: Some("Built-in Retina".into()),
            x: 0,
            y: 0,
            width: 2560,
            height: 1600,
            scale_factor: 2.0,
            is_primary: true,
        },
    ]);

    let all: Vec<DisplayInfo> = app.invoke_unit("screen.displays").await.unwrap();
    assert_eq!(all.len(), 2);
    let p2: Option<DisplayInfo> = app.invoke_unit("screen.primary").await.unwrap();
    assert_eq!(p2.unwrap().name.as_deref(), Some("Built-in Retina"));
}

// ---------------------------------------------------------------------------
// 4. KV Store Plugin (`StorePlugin`)
// ---------------------------------------------------------------------------

#[cfg(feature = "plugin-store")]
#[tokio::test]
async fn store_plugin_persists_atomically_across_restarts() {
    use forge::plugins::StorePlugin;

    let temp = tempfile::tempdir().unwrap();

    // First session: write keys and shut down.
    {
        let app = App::new()
            .configure(|cfg| {
                cfg.with_memory_asset("/index.html", b"<html><head></head></html>".to_vec());
                cfg.permissions.allow = vec!["store.*".into()];
            })
            .plugin(StorePlugin::with_dir(temp.path()))
            .headless()
            .unwrap();

        app.invoke::<_, ()>(
            "store.set",
            json!({ "key": "editor.fontSize", "value": 15 }),
        )
        .await
        .unwrap();
        app.invoke::<_, ()>("store.set", json!({ "key": "user.theme", "value": "dark" }))
            .await
            .unwrap();

        let has_font: bool = app
            .invoke("store.has", json!({ "key": "editor.fontSize" }))
            .await
            .unwrap();
        assert!(has_font);

        let keys: Vec<String> = app.invoke_unit("store.keys").await.unwrap();
        assert_eq!(keys, vec!["editor.fontSize", "user.theme"]);

        app.shutdown();
    }

    assert!(temp.path().join("store.json").is_file());

    // Second session: reload persisted values, delete one, clear the rest.
    {
        let app = App::new()
            .configure(|cfg| {
                cfg.with_memory_asset("/index.html", b"<html><head></head></html>".to_vec());
                cfg.permissions.allow = vec!["store.*".into()];
            })
            .plugin(StorePlugin::with_dir(temp.path()))
            .headless()
            .unwrap();

        let font: Option<Value> = app
            .invoke("store.get", json!({ "key": "editor.fontSize" }))
            .await
            .unwrap();
        assert_eq!(font, Some(json!(15)));

        let deleted: bool = app
            .invoke("store.delete", json!({ "key": "editor.fontSize" }))
            .await
            .unwrap();
        assert!(deleted);

        app.invoke_unit::<()>("store.clear").await.unwrap();
        let keys: Vec<String> = app.invoke_unit("store.keys").await.unwrap();
        assert!(keys.is_empty());
    }
}

// ---------------------------------------------------------------------------
// 5. Autostart Plugin (`AutostartPlugin`)
// ---------------------------------------------------------------------------

#[cfg(feature = "plugin-autostart")]
#[tokio::test]
async fn autostart_plugin_toggles_memory_and_os_backends() {
    use forge::plugins::{AutostartPlugin, MemoryAutostartBackend};

    let mem = Arc::new(MemoryAutostartBackend::new(false));
    let app = App::new()
        .configure(|cfg| {
            cfg.with_memory_asset("/index.html", b"<html><head></head></html>".to_vec());
            cfg.permissions.allow = vec!["autostart.*".into()];
        })
        .plugin(AutostartPlugin::with_backend(mem))
        .headless()
        .unwrap();

    assert!(
        !app.invoke_unit::<bool>("autostart.is_enabled")
            .await
            .unwrap()
    );
    assert!(app.invoke_unit::<bool>("autostart.enable").await.unwrap());
    assert!(
        app.invoke_unit::<bool>("autostart.is_enabled")
            .await
            .unwrap()
    );
    assert!(!app.invoke_unit::<bool>("autostart.disable").await.unwrap());
    assert!(
        !app.invoke_unit::<bool>("autostart.is_enabled")
            .await
            .unwrap()
    );

    #[cfg(not(target_os = "windows"))]
    {
        use forge::plugins::OsAutostartBackend;
        let temp = tempfile::tempdir().unwrap();
        let os_app = App::new()
            .configure(|cfg| {
                cfg.app.name = "Forge Notes".into();
                cfg.app.identifier = "dev.forge.notes".into();
                cfg.with_memory_asset("/index.html", b"<html><head></head></html>".to_vec());
                cfg.permissions.allow = vec!["autostart.*".into()];
            })
            .plugin(
                AutostartPlugin::with_backend(Arc::new(OsAutostartBackend::with_dir(temp.path())))
                    .with_args(vec!["--minimized".into()])
                    .with_executable("/usr/bin/forge-notes"),
            )
            .headless()
            .unwrap();

        assert!(
            os_app
                .invoke_unit::<bool>("autostart.enable")
                .await
                .unwrap()
        );
        assert!(
            os_app
                .invoke_unit::<bool>("autostart.is_enabled")
                .await
                .unwrap()
        );
        assert!(
            !os_app
                .invoke_unit::<bool>("autostart.disable")
                .await
                .unwrap()
        );
        assert!(
            !os_app
                .invoke_unit::<bool>("autostart.is_enabled")
                .await
                .unwrap()
        );
    }
}

// ---------------------------------------------------------------------------
// 6. HTTP Client Plugin (`HttpPlugin`)
// ---------------------------------------------------------------------------

#[cfg(feature = "plugin-http")]
#[tokio::test]
async fn http_plugin_enforces_allow_origins_blocks_ssrf_redirects_and_supports_binary() {
    use forge::plugins::{HttpPlugin, HttpResponseRes, MemoryHttpTransport};

    let mut redirect_headers = BTreeMap::new();
    redirect_headers.insert(
        "location".to_string(),
        "https://evil.internal/metadata".to_string(),
    );

    let transport = MemoryHttpTransport::new()
        .with_response(
            "https://api.example.com/v1/status",
            200,
            BTreeMap::from([("content-type".into(), "application/json".into())]),
            br#"{"ok":true}"#.to_vec(),
        )
        .with_response(
            "https://sub.wild.example/logo.bin",
            200,
            BTreeMap::new(),
            vec![0xDE, 0xAD, 0xBE, 0xEF],
        )
        .with_response(
            "https://api.example.com/redirect-ssrf",
            302,
            redirect_headers,
            Vec::new(),
        );

    let app = App::new()
        .configure(|cfg| {
            cfg.with_memory_asset("/index.html", b"<html><head></head></html>".to_vec());
            cfg.permissions.allow = vec!["http.*".into()];
            cfg.http.allow_origins = vec![
                "https://api.example.com".into(),
                "https://*.wild.example".into(),
            ];
            cfg.http.allow_http = false;
        })
        .plugin(HttpPlugin::with_transport(transport.clone()))
        .headless()
        .unwrap();

    // Allowed exact origin succeeds.
    let res: HttpResponseRes = app
        .invoke(
            "http.request",
            json!({ "url": "https://api.example.com/v1/status" }),
        )
        .await
        .unwrap();
    assert_eq!(res.status, 200);
    assert!(res.ok);
    assert_eq!(res.body, r#"{"ok":true}"#);

    // Allowed wildcard subdomain binary request returns exact raw bytes.
    let bytes = app
        .invoke_json_to_raw(
            "http.request_bytes",
            json!({ "url": "https://sub.wild.example/logo.bin" }),
        )
        .await
        .unwrap();
    assert_eq!(bytes, vec![0xDE, 0xAD, 0xBE, 0xEF]);

    // Unlisted origin is rejected with FORGE_PERMISSION_DENIED.
    let err = app
        .invoke::<_, HttpResponseRes>(
            "http.request",
            json!({ "url": "https://blocked.example.org/data" }),
        )
        .await
        .unwrap_err();
    assert_eq!(err.code, forge::codes::PERMISSION_DENIED);

    // Plain HTTP is rejected when `allow_http = false`.
    let err_http = app
        .invoke::<_, HttpResponseRes>(
            "http.request",
            json!({ "url": "http://api.example.com/v1/status" }),
        )
        .await
        .unwrap_err();
    assert_eq!(err_http.code, forge::codes::PERMISSION_DENIED);

    // SSRF redirect to an unlisted origin is blocked!
    let err_ssrf = app
        .invoke::<_, HttpResponseRes>(
            "http.request",
            json!({ "url": "https://api.example.com/redirect-ssrf" }),
        )
        .await
        .unwrap_err();
    assert_eq!(err_ssrf.code, forge::codes::PERMISSION_DENIED);
}
