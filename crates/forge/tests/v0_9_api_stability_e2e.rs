use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use forge::{
    App, AppConfig, AppHandle, Channel, CloseBehavior, Config, DisplayInfo, Error, ErrorKind,
    ForgeError, LogLevel, Manifest, Meta, PermissionMode, RawBytes, RuntimeKind, ShutdownContext,
    State, Theme, ThemePreference, TsSchema, VERSION, WindowHandle, WindowOptions,
    impl_forge_schema,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize, Serialize)]
struct ContractReq {
    input: String,
}

impl_forge_schema!(
    struct ContractReq {
        input: String,
    }
);

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
struct ContractRes {
    version: String,
    window: String,
    output: String,
}

impl_forge_schema!(
    struct ContractRes {
        version: String,
        window: String,
        output: String,
    }
);

struct ContractState {
    prefix: String,
}

async fn cmd_contract(
    state: State<ContractState>,
    cfg: AppConfig,
    win: WindowHandle,
    _app: AppHandle,
    req: ContractReq,
) -> Result<ContractRes, ForgeError> {
    Ok(ContractRes {
        version: VERSION.to_string(),
        window: win.label().to_string(),
        output: format!("{}:{}:{}", state.prefix, cfg.app.name, req.input),
    })
}

async fn cmd_binary_meta(meta: Meta<ContractReq>, raw: RawBytes) -> Result<RawBytes, ForgeError> {
    let mut out = meta.0.input.into_bytes();
    out.extend_from_slice(&raw);
    Ok(RawBytes::new(out))
}

async fn cmd_stream_contract(chan: Channel<String>, req: ContractReq) -> Result<usize, ForgeError> {
    chan.send(req.input)?;
    Ok(1)
}

#[test]
fn v1_public_api_surface_and_semver_contracts_hold() {
    assert!(!VERSION.is_empty());

    // Verify fixed-domain enums remain exhaustively matchable.
    let _ = match RuntimeKind::Webview {
        RuntimeKind::Webview => "webview",
        RuntimeKind::Cef => "cef",
    };
    let _ = match Theme::Light {
        Theme::Light => "light",
        Theme::Dark => "dark",
    };
    let _ = match ThemePreference::System {
        ThemePreference::System => "system",
        ThemePreference::Light => "light",
        ThemePreference::Dark => "dark",
    };
    let _ = match CloseBehavior::Close {
        CloseBehavior::Close => "close",
        CloseBehavior::Hide => "hide",
        CloseBehavior::Emit => "emit",
    };
    let _ = match PermissionMode::Enforce {
        PermissionMode::Enforce => "enforce",
        PermissionMode::Permissive => "permissive",
    };
    let _ = match LogLevel::Info {
        LogLevel::Trace => 0,
        LogLevel::Debug => 1,
        LogLevel::Info => 2,
        LogLevel::Warn => 3,
        LogLevel::Error => 4,
    };

    // Verify `Error` & `ErrorKind` support wildcard matching (enforced by `#[non_exhaustive]`).
    let err = Error::NotMainThread;
    assert!(matches!(err, Error::NotMainThread));
    let kind = ErrorKind::BadRequest;
    assert_eq!(
        match kind {
            ErrorKind::BadRequest => 400,
            _ => 500,
        },
        400
    );

    // Verify `Manifest` -> `Config` round-trip and `TsSchema` exports.
    let manifest = Manifest::default();
    let cfg = Config::from(manifest);
    assert_eq!(cfg.permissions.mode, PermissionMode::Enforce);
    assert_eq!(DisplayInfo::ts_type(), "DisplayInfo");
    assert_eq!(Theme::ts_type(), "\"light\" | \"dark\"");

    // Verify `App` builder + `WindowOptions` + `ShutdownContext` contract.
    let shutdown_ran = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&shutdown_ran);
    let app = App::new()
        .configure(|c| {
            c.app.name = "contract-app".into();
            c.with_memory_asset("/index.html", b"<html><head></head></html>".to_vec());
            c.permissions.allow = vec!["contract.*".into()];
        })
        .state(ContractState {
            prefix: "ok".into(),
        })
        .command_typed("contract.json", cmd_contract)
        .command_typed("contract.bin", cmd_binary_meta)
        .command_typed("contract.stream", cmd_stream_contract)
        .on_exit(move |ctx: &ShutdownContext<'_>| {
            assert_eq!(ctx.config().app.name, "contract-app");
            assert!(ctx.state::<ContractState>().is_some());
            flag.store(true, Ordering::SeqCst);
        })
        .headless()
        .unwrap();

    let _opts = WindowOptions::new("/index.html").title("Secondary");
    app.shutdown();
    assert!(shutdown_ran.load(Ordering::SeqCst));
}
