use std::collections::HashMap;
use std::sync::Arc;

use tao::dpi::{LogicalPosition, LogicalSize};
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopWindowTarget};
use tao::platform::run_return::EventLoopExtRunReturn;
use tao::window::{Fullscreen, Window, WindowBuilder, WindowId};
use tokio::sync::mpsc;
use wry::{WebView, WebViewBuilder};

#[cfg(feature = "desktop-ui")]
use crate::config::MenuConfig;
use crate::error::{Error, Result};
use crate::kernel::ForgeKernel;
#[cfg(feature = "desktop-ui")]
use crate::runtime::desktop_ui::{
    build_muda_context_menu, build_muda_menu, build_native_tray, strip_context_prefix,
    strip_tray_prefix,
};
use crate::runtime::{
    CloseDisposition, HostCommand, HostEvent, ProtocolRequest, RuntimeHost, WindowOp, WindowSpec,
    emit_script,
};
use crate::window_state::{MonitorBounds, SavedWindowGeometry};

enum LoopMessage {
    Host(HostCommand),
    #[cfg(feature = "desktop-ui")]
    MenuActivated(String),
    #[cfg(feature = "plugin-shortcut")]
    HotKeyPressed(u32),
}

pub(crate) struct WebViewHost;

impl RuntimeHost for WebViewHost {
    fn run_host(
        kernel: Arc<ForgeKernel>,
        mut commands: mpsc::UnboundedReceiver<HostCommand>,
    ) -> Result<()> {
        let mut event_loop = EventLoopBuilder::<LoopMessage>::with_user_event().build();
        let proxy = event_loop.create_proxy();

        #[cfg(feature = "desktop-ui")]
        {
            let menu_proxy = event_loop.create_proxy();
            muda::MenuEvent::set_event_handler(Some(Arc::new(move |event: muda::MenuEvent| {
                let _ = menu_proxy.send_event(LoopMessage::MenuActivated(event.id().0.clone()));
            })));
        }

        #[cfg(feature = "plugin-shortcut")]
        let shortcut_stop = {
            let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let stop_flag = Arc::clone(&stop);
            let hk_proxy = event_loop.create_proxy();
            std::thread::spawn(move || {
                let rx = global_hotkey::GlobalHotKeyEvent::receiver();
                while !stop_flag.load(std::sync::atomic::Ordering::SeqCst) {
                    if let Ok(ev) = rx.recv_timeout(std::time::Duration::from_millis(50))
                        && ev.state == global_hotkey::HotKeyState::Pressed
                        && hk_proxy
                            .send_event(LoopMessage::HotKeyPressed(ev.id))
                            .is_err()
                    {
                        break;
                    }
                }
            });
            stop
        };

        let forwarder = kernel.tokio_handle.spawn(async move {
            while let Some(cmd) = commands.recv().await {
                if proxy.send_event(LoopMessage::Host(cmd)).is_err() {
                    break;
                }
            }
        });

        let mut windows: HashMap<String, (Window, WebView)> = HashMap::new();
        let mut id_to_label: HashMap<WindowId, String> = HashMap::new();
        #[cfg(feature = "desktop-ui")]
        let mut active_tray: Option<tray_icon::TrayIcon> = None;
        #[cfg(feature = "desktop-ui")]
        let mut active_menus: Vec<muda::Menu> = Vec::new();
        #[cfg(feature = "plugin-shortcut")]
        let mut hotkey_mgr: Option<global_hotkey::GlobalHotKeyManager> = None;
        #[cfg(feature = "plugin-shortcut")]
        let mut active_hotkeys: HashMap<u32, (global_hotkey::hotkey::HotKey, String)> =
            HashMap::new();
        let mut boot_error: Option<Error> = None;

        event_loop.run_return(|event, window_target, control_flow| {
            *control_flow = ControlFlow::Wait;

            match event {
                Event::NewEvents(StartCause::Init) => {
                    sync_webview_displays(window_target, &kernel.registry);
                    #[cfg(feature = "plugin-shortcut")]
                    if let Ok(mgr) = global_hotkey::GlobalHotKeyManager::new() {
                        hotkey_mgr = Some(mgr);
                    }

                    #[cfg(feature = "desktop-ui")]
                    if let Some(tray_cfg) = kernel.registry.tray()
                        && let Ok(t) = build_native_tray(&tray_cfg)
                    {
                        active_tray = Some(t);
                    }

                    let startup = kernel.registry.startup_windows();
                    let initial_menu = kernel.registry.menu();
                    #[cfg(not(feature = "desktop-ui"))]
                    let _ = &initial_menu;

                    for (label, spec) in startup {
                        match spawn_window(
                            window_target,
                            &kernel,
                            &label,
                            &spec,
                            #[cfg(feature = "desktop-ui")]
                            if label == "main" {
                                initial_menu.as_ref()
                            } else {
                                None
                            },
                            #[cfg(feature = "desktop-ui")]
                            &mut active_menus,
                        ) {
                            Ok((win, wv)) => {
                                id_to_label.insert(win.id(), label.clone());
                                windows.insert(label, (win, wv));
                            }
                            Err(err) => {
                                boot_error = Some(err);
                                *control_flow = ControlFlow::Exit;
                                return;
                            }
                        }
                    }
                }
                Event::WindowEvent {
                    window_id, event, ..
                } => {
                    let Some(label) = id_to_label.get(&window_id).cloned() else {
                        return;
                    };
                    match event {
                        WindowEvent::CloseRequested => {
                            if kernel.registry.request_close(&label) == CloseDisposition::DestroyNow
                            {
                                id_to_label.remove(&window_id);
                                windows.remove(&label);
                                if kernel
                                    .registry
                                    .handle_host_event(HostEvent::Closed { label })
                                {
                                    *control_flow = ControlFlow::Exit;
                                }
                            }
                        }
                        WindowEvent::Resized(phys) => {
                            let scale = windows
                                .get(&label)
                                .map(|(w, _)| w.scale_factor())
                                .unwrap_or(1.0);
                            let logical = phys.to_logical::<u32>(scale);
                            let _ = kernel.registry.handle_host_event(HostEvent::Resized {
                                label,
                                width: logical.width,
                                height: logical.height,
                            });
                        }
                        WindowEvent::Moved(phys) => {
                            let scale = windows
                                .get(&label)
                                .map(|(w, _)| w.scale_factor())
                                .unwrap_or(1.0);
                            let logical = phys.to_logical::<i32>(scale);
                            let _ = kernel.registry.handle_host_event(HostEvent::Moved {
                                label,
                                x: logical.x,
                                y: logical.y,
                            });
                        }
                        WindowEvent::Focused(focused) => {
                            let _ = kernel
                                .registry
                                .handle_host_event(HostEvent::Focused { label, focused });
                        }
                        WindowEvent::ThemeChanged(tao_theme) => {
                            let theme = match tao_theme {
                                tao::window::Theme::Dark => crate::config::Theme::Dark,
                                _ => crate::config::Theme::Light,
                            };
                            let _ = kernel
                                .registry
                                .handle_host_event(HostEvent::ThemeChanged { label, theme });
                        }
                        _ => {}
                    }
                }
                #[cfg(feature = "desktop-ui")]
                Event::UserEvent(LoopMessage::MenuActivated(raw_id)) => {
                    let should_exit = if let Some(tray_id) = strip_tray_prefix(&raw_id) {
                        kernel.registry.handle_host_event(HostEvent::TrayClicked {
                            id: tray_id.to_string(),
                        })
                    } else if let Some(ctx_id) = strip_context_prefix(&raw_id) {
                        kernel
                            .registry
                            .handle_host_event(HostEvent::ContextMenuClicked {
                                id: ctx_id.to_string(),
                            })
                    } else {
                        kernel
                            .registry
                            .handle_host_event(HostEvent::MenuClicked { id: raw_id })
                    };
                    if should_exit {
                        *control_flow = ControlFlow::Exit;
                    }
                }
                #[cfg(feature = "plugin-shortcut")]
                Event::UserEvent(LoopMessage::HotKeyPressed(hk_id)) => {
                    if let Some((_, accel)) = active_hotkeys.get(&hk_id) {
                        let _ = kernel
                            .registry
                            .handle_host_event(HostEvent::ShortcutTriggered {
                                accelerator: accel.clone(),
                            });
                    }
                }
                Event::UserEvent(LoopMessage::Host(cmd)) => match cmd {
                    HostCommand::CreateWindow { label, spec } => {
                        if !windows.contains_key(&label)
                            && let Ok((win, wv)) = spawn_window(
                                window_target,
                                &kernel,
                                &label,
                                &spec,
                                #[cfg(feature = "desktop-ui")]
                                None,
                                #[cfg(feature = "desktop-ui")]
                                &mut active_menus,
                            )
                        {
                            id_to_label.insert(win.id(), label.clone());
                            windows.insert(label, (win, wv));
                        }
                    }
                    HostCommand::Window { label, op } => match op {
                        WindowOp::Close => {
                            if kernel.registry.request_close(&label) == CloseDisposition::DestroyNow
                            {
                                if let Some((win, _)) = windows.remove(&label) {
                                    id_to_label.remove(&win.id());
                                }
                                if kernel
                                    .registry
                                    .handle_host_event(HostEvent::Closed { label })
                                {
                                    *control_flow = ControlFlow::Exit;
                                }
                            }
                        }
                        WindowOp::Destroy => {
                            if let Some((win, _)) = windows.remove(&label) {
                                id_to_label.remove(&win.id());
                            }
                            if kernel
                                .registry
                                .handle_host_event(HostEvent::Closed { label })
                            {
                                *control_flow = ControlFlow::Exit;
                            }
                        }
                        other => {
                            if let Some((window, webview)) = windows.get(&label) {
                                apply_window_op(window, webview, other);
                            }
                        }
                    },
                    HostCommand::SetTray(tray_cfg) => {
                        #[cfg(feature = "desktop-ui")]
                        if let Ok(t) = build_native_tray(&tray_cfg) {
                            active_tray = Some(t);
                        }
                        #[cfg(not(feature = "desktop-ui"))]
                        let _ = tray_cfg;
                    }
                    HostCommand::SetMenu(menu_cfg) => {
                        #[cfg(feature = "desktop-ui")]
                        if let Some((main_win, _)) = windows.get("main")
                            && let Ok(m) = attach_native_menu(main_win, &menu_cfg)
                        {
                            active_menus.push(m);
                        }
                        #[cfg(not(feature = "desktop-ui"))]
                        let _ = menu_cfg;
                    }
                    HostCommand::RegisterShortcut(accelerator) => {
                        #[cfg(feature = "plugin-shortcut")]
                        if let Some(mgr) = &hotkey_mgr
                            && let Ok(hk) = accelerator.parse::<global_hotkey::hotkey::HotKey>()
                            && mgr.register(hk).is_ok()
                        {
                            active_hotkeys.insert(hk.id(), (hk, accelerator));
                        }
                        #[cfg(not(feature = "plugin-shortcut"))]
                        let _ = accelerator;
                    }
                    HostCommand::UnregisterShortcut(accelerator) => {
                        #[cfg(feature = "plugin-shortcut")]
                        if let Ok(parsed) = accelerator.parse::<global_hotkey::hotkey::HotKey>()
                            && let Some((hk, _)) = active_hotkeys.remove(&parsed.id())
                            && let Some(mgr) = &hotkey_mgr
                        {
                            let _ = mgr.unregister(hk);
                        }
                        #[cfg(not(feature = "plugin-shortcut"))]
                        let _ = accelerator;
                    }
                    HostCommand::UnregisterAllShortcuts =>
                    {
                        #[cfg(feature = "plugin-shortcut")]
                        if let Some(mgr) = &hotkey_mgr {
                            for (_, (hk, _)) in active_hotkeys.drain() {
                                let _ = mgr.unregister(hk);
                            }
                        }
                    }
                    HostCommand::Quit => {
                        *control_flow = ControlFlow::Exit;
                    }
                },
                Event::Opened { urls } => {
                    let raw_urls: Vec<String> = urls.into_iter().map(|u| u.to_string()).collect();
                    if !raw_urls.is_empty() {
                        let _ = kernel
                            .registry
                            .handle_host_event(HostEvent::UrlsOpened { urls: raw_urls });
                    }
                }
                _ => {}
            }
        });

        #[cfg(feature = "plugin-shortcut")]
        {
            shortcut_stop.store(true, std::sync::atomic::Ordering::SeqCst);
            if let Some(mgr) = &hotkey_mgr {
                for (_, (hk, _)) in active_hotkeys.drain() {
                    let _ = mgr.unregister(hk);
                }
            }
            drop(hotkey_mgr);
        }

        #[cfg(feature = "desktop-ui")]
        {
            drop(active_tray);
            drop(active_menus);
            muda::MenuEvent::set_event_handler(None);
        }

        forwarder.abort();
        if let Some(err) = boot_error {
            return Err(err);
        }
        Ok(())
    }
}

/// Holds a value whose destructor must not run on a Tokio worker thread.
///
/// wry's responder owns the engine's request object (`WebKitURISchemeRequest` on Linux), which may
/// only be released on the main thread. Answering a request hands it back to the main thread, but
/// Tokio drops unfinished commands on its own workers at shutdown, risking memory corruption.
/// Dropping this wrapper without calling [`Self::into_inner`] therefore leaks the value; that only
/// happens for requests abandoned while the process is exiting.
struct MainThreadOnly<T>(std::mem::ManuallyDrop<T>);

impl<T> MainThreadOnly<T> {
    fn new(value: T) -> Self {
        Self(std::mem::ManuallyDrop::new(value))
    }

    fn into_inner(self) -> T {
        std::mem::ManuallyDrop::into_inner(self.0)
    }
}

fn entry_url(path: &str) -> String {
    let clean = path.trim_start_matches('/');
    let rel = if clean.is_empty() {
        "index.html"
    } else {
        clean
    };
    #[cfg(target_os = "windows")]
    {
        format!("https://forge.localhost/{rel}")
    }
    #[cfg(not(target_os = "windows"))]
    {
        format!("forge://localhost/{rel}")
    }
}

fn spawn_window(
    window_target: &EventLoopWindowTarget<LoopMessage>,
    kernel: &Arc<ForgeKernel>,
    label: &str,
    spec: &WindowSpec,
    #[cfg(feature = "desktop-ui")] menu_cfg: Option<&MenuConfig>,
    #[cfg(feature = "desktop-ui")] active_menus: &mut Vec<muda::Menu>,
) -> Result<(Window, WebView)> {
    let mut geom = SavedWindowGeometry {
        x: spec.x,
        y: spec.y,
        width: spec.width,
        height: spec.height,
        maximized: spec.maximized,
    };

    if let Some(mon) = window_target
        .primary_monitor()
        .or_else(|| window_target.available_monitors().next())
    {
        let scale = mon.scale_factor();
        let pos = mon.position().to_logical::<i32>(scale);
        let size = mon.size().to_logical::<u32>(scale);
        geom = geom.clamp_to_monitor(MonitorBounds {
            x: pos.x,
            y: pos.y,
            width: size.width,
            height: size.height,
        });
    }

    let mut window_builder = WindowBuilder::new()
        .with_title(&spec.title)
        .with_inner_size(LogicalSize::new(geom.width, geom.height))
        .with_resizable(spec.resizable)
        .with_decorations(spec.decorations)
        .with_always_on_top(spec.always_on_top)
        .with_maximized(geom.maximized)
        .with_visible(spec.visible);

    if let (Some(x), Some(y)) = (geom.x, geom.y) {
        window_builder = window_builder.with_position(LogicalPosition::new(x, y));
    }
    if let (Some(min_w), Some(min_h)) = (spec.min_width, spec.min_height) {
        window_builder = window_builder.with_min_inner_size(LogicalSize::new(min_w, min_h));
    }

    let window = window_builder
        .build(window_target)
        .map_err(|e| Error::Runtime(format!("failed to create native OS window '{label}': {e}")))?;

    #[cfg(feature = "desktop-ui")]
    if let Some(mcfg) = menu_cfg
        && let Ok(menu) = attach_native_menu(&window, mcfg)
    {
        active_menus.push(menu);
    }

    let kernel_for_proto = Arc::clone(kernel);
    let label_owned = label.to_string();
    let kernel_for_dnd = Arc::clone(kernel);
    let label_for_dnd = label.to_string();
    let builder = WebViewBuilder::new()
        .with_devtools(spec.devtools)
        .with_drag_drop_handler(move |event| {
            match event {
                wry::DragDropEvent::Enter { paths, .. } => {
                    let _ = kernel_for_dnd
                        .registry
                        .handle_host_event(HostEvent::FileHovered {
                            label: label_for_dnd.clone(),
                            paths,
                        });
                }
                wry::DragDropEvent::Drop { paths, .. } => {
                    let _ = kernel_for_dnd
                        .registry
                        .handle_host_event(HostEvent::FilesDropped {
                            label: label_for_dnd.clone(),
                            paths,
                        });
                }
                wry::DragDropEvent::Leave => {
                    let _ =
                        kernel_for_dnd
                            .registry
                            .handle_host_event(HostEvent::FileHoverCancelled {
                                label: label_for_dnd.clone(),
                            });
                }
                _ => {}
            }
            true
        })
        .with_asynchronous_custom_protocol(
            "forge".into(),
            move |_webview_id, request, responder| {
                let (parts, body) = request.into_parts();
                let proto_req = ProtocolRequest {
                    window: label_owned.clone(),
                    method: parts.method,
                    uri: parts.uri,
                    headers: parts.headers,
                    body,
                };
                let responder = MainThreadOnly::new(responder);
                kernel_for_proto.dispatch_async(proto_req, move |proto_res| {
                    let mut res_builder = http::Response::builder().status(proto_res.status);
                    if let Some(headers_mut) = res_builder.headers_mut() {
                        *headers_mut = proto_res.headers;
                    }
                    let http_res = res_builder
                        .body(proto_res.body)
                        .unwrap_or_else(|_| http::Response::new(Vec::new()));
                    responder.into_inner().respond(http_res);
                });
            },
        );

    #[cfg(target_os = "windows")]
    let builder = {
        use wry::WebViewBuilderExtWindows;
        builder.with_https_scheme(true)
    };

    let url = entry_url(&spec.url);
    let builder = builder.with_url(&url);

    #[cfg(any(
        target_os = "windows",
        target_os = "macos",
        target_os = "ios",
        target_os = "android"
    ))]
    let webview = builder
        .build(&window)
        .map_err(|e| Error::Runtime(format!("failed to initialize system WebView: {e}")))?;

    #[cfg(not(any(
        target_os = "windows",
        target_os = "macos",
        target_os = "ios",
        target_os = "android"
    )))]
    let webview = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        let vbox = window.default_vbox().ok_or_else(|| {
            Error::Runtime("GTK window missing default vertical container".into())
        })?;
        builder
            .build_gtk(vbox)
            .map_err(|e| Error::Runtime(format!("failed to initialize GTK WebView: {e}")))?
    };

    Ok((window, webview))
}

fn apply_window_op(window: &Window, webview: &WebView, op: WindowOp) {
    match op {
        WindowOp::SetTitle(new_title) => {
            window.set_title(&new_title);
        }
        WindowOp::SetSize { width, height } => {
            window.set_inner_size(LogicalSize::new(width, height));
        }
        WindowOp::SetPosition { x, y } => {
            window.set_outer_position(LogicalPosition::new(x, y));
        }
        WindowOp::Minimize(minimized) => {
            window.set_minimized(minimized);
        }
        WindowOp::Maximize(maximized) => {
            window.set_maximized(maximized);
        }
        WindowOp::Fullscreen(fullscreen) => {
            let mode = if fullscreen {
                Some(Fullscreen::Borderless(None))
            } else {
                None
            };
            window.set_fullscreen(mode);
        }
        WindowOp::AlwaysOnTop(on_top) => {
            window.set_always_on_top(on_top);
        }
        WindowOp::SetTheme(theme) => {
            let tao_theme = theme.map(|t| match t {
                crate::config::Theme::Dark => tao::window::Theme::Dark,
                crate::config::Theme::Light => tao::window::Theme::Light,
            });
            window.set_theme(tao_theme);
        }
        WindowOp::ShowContextMenu { items, position } => {
            #[cfg(feature = "desktop-ui")]
            show_native_context_menu(window, &items, position);
            #[cfg(not(feature = "desktop-ui"))]
            let _ = (items, position);
        }
        WindowOp::Show => {
            window.set_visible(true);
        }
        WindowOp::Hide => {
            window.set_visible(false);
        }
        WindowOp::Focus => {
            window.set_focus();
        }
        WindowOp::Drag => {
            let _ = window.drag_window();
        }
        WindowOp::Emit {
            event,
            payload_json,
        } => {
            if let Some(script) = emit_script(&event, &payload_json) {
                let _ = webview.evaluate_script(&script);
            }
        }
        WindowOp::Close | WindowOp::Destroy => {}
    }
}

#[cfg(feature = "desktop-ui")]
fn attach_native_menu(window: &Window, cfg: &MenuConfig) -> Result<muda::Menu> {
    let menu = build_muda_menu(cfg);

    #[cfg(target_os = "linux")]
    {
        use tao::platform::unix::WindowExtUnix;
        let _ = menu.init_for_gtk_window(window.gtk_window(), window.default_vbox());
    }
    #[cfg(target_os = "windows")]
    unsafe {
        use tao::platform::windows::WindowExtWindows;
        let _ = menu.init_for_hwnd(window.hwnd());
    }
    #[cfg(target_os = "macos")]
    {
        let _ = window;
        menu.init_for_nsapp();
    }

    Ok(menu)
}

fn sync_webview_displays(
    window_target: &EventLoopWindowTarget<LoopMessage>,
    registry: &crate::runtime::WindowRegistry,
) {
    let primary_pos = window_target.primary_monitor().map(|m| m.position());
    let mut displays = Vec::new();
    for monitor in window_target.available_monitors() {
        let pos = monitor.position();
        let size = monitor.size();
        let is_primary = primary_pos.is_some_and(|p| p == pos);
        displays.push(crate::config::DisplayInfo {
            name: monitor.name(),
            x: pos.x,
            y: pos.y,
            width: size.width,
            height: size.height,
            scale_factor: monitor.scale_factor(),
            is_primary,
        });
    }
    if !displays.is_empty() {
        registry.set_displays(displays);
    }
}

#[cfg(feature = "desktop-ui")]
fn show_native_context_menu(
    window: &Window,
    items: &[crate::config::MenuItemConfig],
    position: Option<(i32, i32)>,
) {
    use muda::ContextMenu;
    let menu = build_muda_context_menu(items);
    let pos = position.map(|(x, y)| {
        muda::dpi::Position::Logical(muda::dpi::LogicalPosition::new(f64::from(x), f64::from(y)))
    });

    #[cfg(target_os = "linux")]
    {
        use gtk::prelude::Cast;
        use tao::platform::unix::WindowExtUnix;
        let gtk_win: &gtk::Window = window.gtk_window().upcast_ref();
        let _ = menu.show_context_menu_for_gtk_window(gtk_win, pos);
    }
    #[cfg(target_os = "windows")]
    {
        use tao::platform::windows::WindowExtWindows;
        unsafe {
            let _ = menu.show_context_menu_for_hwnd(window.hwnd(), pos);
        }
    }
    #[cfg(target_os = "macos")]
    {
        use tao::platform::macos::WindowExtMacOS;
        unsafe {
            let _ = menu.show_context_menu_for_nsview(window.ns_view().cast_const(), pos);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::MainThreadOnly;
    use std::sync::Arc;

    #[test]
    fn abandoned_responder_is_not_released_when_its_task_is_dropped() {
        let request = Arc::new(());

        let abandoned = MainThreadOnly::new(Arc::clone(&request));
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.spawn(async move {
            std::future::pending::<()>().await;
            drop(abandoned.into_inner());
        });
        drop(rt);
        assert_eq!(Arc::strong_count(&request), 2, "must not be released");

        drop(MainThreadOnly::new(Arc::clone(&request)).into_inner());
        assert_eq!(
            Arc::strong_count(&request),
            2,
            "answered: released normally"
        );
    }
}
