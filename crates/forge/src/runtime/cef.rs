use std::cell::RefCell;
use std::collections::HashMap;
use std::os::raw::c_int;
use std::ptr;
use std::sync::{Arc, Mutex};

use cef::{
    App, AxisAlignment, BoxLayoutSettings, Browser, BrowserSettings, BrowserView, Callback,
    CefString, CefStringList, CefStringMultimap, Client, CommandLine, DragData, DragHandler,
    DragOperationsMask, DraggableRegion, EventFlags, Frame, ImplApp, ImplBoxLayout, ImplBrowser,
    ImplBrowserView, ImplButtonDelegate, ImplCallback, ImplClient, ImplCommandLine, ImplDragData,
    ImplDragHandler, ImplFrame, ImplLifeSpanHandler, ImplMenuButton, ImplMenuButtonDelegate,
    ImplMenuModel, ImplMenuModelDelegate, ImplPanel, ImplPanelDelegate, ImplPostData,
    ImplPostDataElement, ImplRequest, ImplResourceHandler, ImplResponse, ImplSchemeHandlerFactory,
    ImplSchemeRegistrar, ImplTask, ImplView, ImplViewDelegate, ImplWindow, ImplWindowDelegate,
    Insets, LifeSpanHandler, LogSeverity, MenuAnchorPosition, MenuButton, MenuButtonDelegate,
    MenuButtonPressedLock, MenuModel, MenuModelDelegate, Panel, Point, PostDataElement, Rect,
    Request, ResourceHandler, ResourceReadCallback, Response, SchemeHandlerFactory, SchemeOptions,
    SchemeRegistrar, Settings, Size, Task, ThreadId, View, Window, WindowDelegate, WrapApp,
    WrapClient, WrapDragHandler, WrapLifeSpanHandler, WrapMenuButtonDelegate,
    WrapMenuModelDelegate, WrapResourceHandler, WrapSchemeHandlerFactory, WrapTask,
    WrapWindowDelegate, args::Args, rc::Rc,
};
use http::header::CONTENT_TYPE;
use http::{Method, Uri};
use tokio::sync::mpsc;
use tokio::task::AbortHandle;

use crate::cef_sandbox::{CefSandboxDecision, decide_cef_sandbox, probe_os_cef_sandbox};
use crate::config::{MenuConfig, TrayConfig};
use crate::error::{Error, Result};
use crate::kernel::ForgeKernel;
use crate::runtime::{
    CloseDisposition, HostCommand, HostEvent, ProcessDisposition, ProtocolRequest,
    ProtocolResponse, RuntimeHost, WindowOp, WindowSpec, build_protocol_headers, emit_script,
};

struct CefWindowEntry {
    window: Window,
    #[allow(dead_code)]
    browser_view: BrowserView,
    #[allow(dead_code)]
    menubar_panel: Option<Panel>,
    browser: Option<Browser>,
}

#[derive(Default)]
struct CefHostState {
    windows: HashMap<String, CefWindowEntry>,
    browser_id_to_label: HashMap<c_int, String>,
    quit_when_browsers_closed: bool,
}

#[derive(Default)]
struct CefUiThreadState {
    #[cfg(all(feature = "desktop-ui", target_os = "linux"))]
    linux_tray: super::desktop_ui::LinuxGtkTrayThread,
    #[cfg(all(feature = "desktop-ui", not(target_os = "linux")))]
    native_tray: Option<tray_icon::TrayIcon>,
    #[cfg(all(feature = "desktop-ui", target_os = "macos"))]
    active_menus: Vec<muda::Menu>,
    #[cfg(feature = "plugin-shortcut")]
    hotkey_mgr: Option<global_hotkey::GlobalHotKeyManager>,
    #[cfg(feature = "plugin-shortcut")]
    active_hotkeys: HashMap<u32, (global_hotkey::hotkey::HotKey, String)>,
}

impl CefUiThreadState {
    fn shutdown(&mut self) {
        #[cfg(feature = "plugin-shortcut")]
        {
            if let Some(mgr) = &self.hotkey_mgr {
                for (_, (hk, _)) in self.active_hotkeys.drain() {
                    let _ = mgr.unregister(hk);
                }
            }
            self.hotkey_mgr = None;
        }
        #[cfg(all(feature = "desktop-ui", target_os = "linux"))]
        self.linux_tray.shutdown();
        #[cfg(all(feature = "desktop-ui", not(target_os = "linux")))]
        {
            self.native_tray = None;
        }
        #[cfg(all(feature = "desktop-ui", target_os = "macos"))]
        self.active_menus.clear();
    }
}

thread_local! {
    static CEF_UI_STATE: RefCell<CefUiThreadState> = RefCell::new(CefUiThreadState::default());
}

fn apply_cef_tray(tray_cfg: TrayConfig) {
    #[cfg(feature = "desktop-ui")]
    CEF_UI_STATE.with(|cell| {
        let mut st = cell.borrow_mut();
        #[cfg(target_os = "linux")]
        {
            st.linux_tray.set_tray(tray_cfg);
        }
        #[cfg(not(target_os = "linux"))]
        {
            if let Ok(built) = super::desktop_ui::build_native_tray(&tray_cfg) {
                st.native_tray = Some(built);
            }
        }
    });
    #[cfg(not(feature = "desktop-ui"))]
    let _ = tray_cfg;
}

pub(crate) struct CefHost;

impl RuntimeHost for CefHost {
    fn enter_process() -> Result<ProcessDisposition> {
        init_cef_api_version()?;

        let args = Args::new();

        #[cfg(target_os = "macos")]
        let _macos_sandbox = maybe_init_macos_helper_sandbox(&args);

        let mut app = ForgeCefApp::new(false);
        let code = cef::execute_process(Some(args.as_main_args()), Some(&mut app), ptr::null_mut());
        if code >= 0 {
            Ok(ProcessDisposition::SubprocessExited(code))
        } else {
            Ok(ProcessDisposition::ContinueAsHost)
        }
    }

    fn run_host(
        kernel: Arc<ForgeKernel>,
        mut commands: mpsc::UnboundedReceiver<HostCommand>,
    ) -> Result<()> {
        init_cef_api_version()?;

        let sandbox_probe = probe_os_cef_sandbox();
        let sandbox_decision = decide_cef_sandbox(
            kernel.config.runtime.cef.sandbox,
            &sandbox_probe,
            kernel.smoke_test_enabled,
        )
        .map_err(Error::Runtime)?;

        let sandbox_enabled = match sandbox_decision {
            CefSandboxDecision::Enabled => true,
            CefSandboxDecision::Disabled { warning } => {
                if let Some(msg) = warning {
                    eprintln!("[FORGE] {msg}");
                }
                false
            }
        };

        let args = Args::new();
        let mut app = ForgeCefApp::new(sandbox_enabled);

        let cache_dir = resolve_profile_cache_dir(&kernel.config.app.identifier);
        let _ = std::fs::create_dir_all(&cache_dir);
        let cache_str = cache_dir.to_string_lossy().into_owned();

        let settings = Settings {
            no_sandbox: c_int::from(!sandbox_enabled),
            root_cache_path: CefString::from(cache_str.as_str()),
            cache_path: CefString::from(cache_str.as_str()),
            log_severity: LogSeverity::WARNING,
            ..Default::default()
        };

        if cef::initialize(
            Some(args.as_main_args()),
            Some(&settings),
            Some(&mut app),
            ptr::null_mut(),
        ) == 0
        {
            return Err(Error::Runtime(
                "cef::initialize failed (verify CEF_PATH / runtime resources)".into(),
            ));
        }

        let host_state = Arc::new(Mutex::new(CefHostState::default()));

        let mut scheme_factory =
            ForgeSchemeFactory::new(Arc::clone(&kernel), Arc::clone(&host_state));
        if cef::register_scheme_handler_factory(
            Some(&CefString::from("forge")),
            Some(&CefString::from("localhost")),
            Some(&mut scheme_factory),
        ) == 0
        {
            cef::shutdown();
            return Err(Error::Runtime(
                "failed to register forge://localhost custom scheme factory in CEF".into(),
            ));
        }

        #[cfg(feature = "desktop-ui")]
        {
            let kernel_for_menu = Arc::clone(&kernel);
            muda::MenuEvent::set_event_handler(Some(Arc::new(move |event: muda::MenuEvent| {
                let mut ui_task =
                    MenuActivatedUiTask::new(Arc::clone(&kernel_for_menu), event.id().0.clone());
                cef::post_task(ThreadId::UI, Some(&mut ui_task));
            })));

            if let Some(tray_cfg) = kernel.registry.tray() {
                apply_cef_tray(tray_cfg);
            }

            #[cfg(target_os = "macos")]
            if let Some(menu_cfg) = kernel.registry.menu() {
                let menu = super::desktop_ui::build_muda_menu(&menu_cfg);
                menu.init_for_nsapp();
                CEF_UI_STATE.with(|cell| cell.borrow_mut().active_menus.push(menu));
            }
        }

        #[cfg(feature = "plugin-shortcut")]
        let shortcut_stop = {
            CEF_UI_STATE.with(|cell| {
                if let Ok(mgr) = global_hotkey::GlobalHotKeyManager::new() {
                    cell.borrow_mut().hotkey_mgr = Some(mgr);
                }
            });
            let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let stop_flag = Arc::clone(&stop);
            let kernel_for_hk = Arc::clone(&kernel);
            std::thread::Builder::new()
                .name("forge-cef-hotkey".into())
                .spawn(move || {
                    let rx = global_hotkey::GlobalHotKeyEvent::receiver();
                    while !stop_flag.load(std::sync::atomic::Ordering::SeqCst) {
                        if let Ok(ev) = rx.recv_timeout(std::time::Duration::from_millis(50))
                            && ev.state == global_hotkey::HotKeyState::Pressed
                        {
                            let mut ui_task =
                                HotKeyPressedUiTask::new(Arc::clone(&kernel_for_hk), ev.id);
                            cef::post_task(ThreadId::UI, Some(&mut ui_task));
                        }
                    }
                })
                .ok();
            stop
        };

        let state_for_cmds = Arc::clone(&host_state);
        let kernel_for_cmds = Arc::clone(&kernel);
        let forwarder = kernel.tokio_handle.spawn(async move {
            while let Some(cmd) = commands.recv().await {
                let mut ui_task = HostCommandUiTask::new(
                    Arc::clone(&kernel_for_cmds),
                    Arc::clone(&state_for_cmds),
                    cmd,
                );
                cef::post_task(ThreadId::UI, Some(&mut ui_task));
            }
        });

        for (label, spec) in kernel.registry.startup_windows() {
            create_views_window(&kernel, &host_state, &label, &spec)?;
        }

        cef::run_message_loop();

        #[cfg(feature = "plugin-shortcut")]
        shortcut_stop.store(true, std::sync::atomic::Ordering::SeqCst);

        CEF_UI_STATE.with(|cell| cell.borrow_mut().shutdown());

        #[cfg(feature = "desktop-ui")]
        muda::MenuEvent::set_event_handler(None);

        if let Ok(mut guard) = host_state.lock() {
            guard.windows.clear();
            guard.browser_id_to_label.clear();
        }
        forwarder.abort();
        // Ensure the Tokio task has stopped posting CEF UI tasks before CEF tears
        // down its threads. Dropping the JoinHandle after abort would leave this
        // cancellation racing with cef::shutdown().
        let _ = kernel.tokio_handle.block_on(forwarder);
        cef::shutdown();
        Ok(())
    }
}

fn create_views_window(
    kernel: &Arc<ForgeKernel>,
    host_state: &Arc<Mutex<CefHostState>>,
    label: &str,
    spec: &WindowSpec,
) -> Result<()> {
    let life_span = ForgeLifeSpanHandler::new(label.to_string(), Arc::clone(host_state));
    let drag_handler = ForgeDragHandler::new(
        label.to_string(),
        Arc::clone(kernel),
        Arc::clone(host_state),
    );
    let mut client = ForgeClient::new(life_span, drag_handler);
    let browser_settings = BrowserSettings::default();
    let clean_path = spec.url.trim_start_matches('/');
    let rel = if clean_path.is_empty() {
        "index.html"
    } else {
        clean_path
    };
    let entry_url = CefString::from(format!("forge://localhost/{rel}").as_str());

    let browser_view = cef::browser_view_create(
        Some(&mut client),
        Some(&entry_url),
        Some(&browser_settings),
        None,
        None,
        None,
    )
    .ok_or_else(|| {
        Error::Runtime(format!(
            "failed to create CEF BrowserView for window '{label}'"
        ))
    })?;

    let menubar_panel = if !cfg!(target_os = "macos") && label == "main" {
        cef::panel_create(None)
    } else {
        None
    };

    let mut win_delegate = ForgeWindowDelegate::new(
        label.to_string(),
        spec.clone(),
        browser_view.clone(),
        menubar_panel.clone(),
        Arc::clone(kernel),
        Arc::clone(host_state),
    );
    let window = cef::window_create_top_level(Some(&mut win_delegate)).ok_or_else(|| {
        Error::Runtime(format!(
            "failed to create top-level CEF Views Window for '{label}'"
        ))
    })?;

    let initial_browser = browser_view.browser();
    if let Ok(mut guard) = host_state.lock() {
        guard.windows.insert(
            label.to_string(),
            CefWindowEntry {
                window,
                browser_view,
                menubar_panel,
                browser: initial_browser,
            },
        );
    }

    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn populate_cef_menubar(menubar: &Panel, cfg: &MenuConfig, kernel: &Arc<ForgeKernel>) {
    menubar.remove_all_child_views();
    if cfg.submenu.is_empty() {
        menubar.set_visible(0);
        return;
    }

    let cmd_to_id: Arc<Mutex<HashMap<c_int, String>>> = Arc::new(Mutex::new(HashMap::new()));
    let mut next_cid: c_int = 1;

    for sub_cfg in &cfg.submenu {
        let mut model_delegate =
            ForgeMenuModelDelegate::new(Arc::clone(kernel), Arc::clone(&cmd_to_id), false);
        let Some(model) = cef::menu_model_create(Some(&mut model_delegate)) else {
            continue;
        };

        for item in &sub_cfg.items {
            if item.separator {
                let _ = model.add_separator();
            } else {
                let cid = next_cid;
                next_cid = next_cid.saturating_add(1);
                let label = item.label.as_deref().unwrap_or("Item");
                let raw_id = item.id.as_deref().unwrap_or(label).to_string();
                let display = match &item.accelerator {
                    Some(accel) if !accel.trim().is_empty() => format!("{label}  ({accel})"),
                    _ => label.to_string(),
                };
                if let Ok(mut map) = cmd_to_id.lock() {
                    map.insert(cid, raw_id);
                }
                let _ = model.add_item(cid, Some(&CefString::from(display.as_str())));
                if !item.enabled {
                    let _ = model.set_enabled(cid, 0);
                }
            }
        }

        let mut btn_delegate = ForgeMenuButtonDelegate::new(model);
        let btn_text = CefString::from(format!(" {} ", sub_cfg.label).as_str());
        if let Some(btn) = cef::menu_button_create(Some(&mut btn_delegate), Some(&btn_text)) {
            let mut btn_view = View::from(&btn);
            menubar.add_child_view(Some(&mut btn_view));
        }
    }

    menubar.set_visible(1);
}

fn init_cef_api_version() -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        use std::path::PathBuf;
        use std::sync::OnceLock;

        static MACOS_CEF_LOADED: OnceLock<()> = OnceLock::new();
        if MACOS_CEF_LOADED.get().is_none() {
            const FRAMEWORK_REL: &str =
                "Chromium Embedded Framework.framework/Chromium Embedded Framework";
            let mut candidates: Vec<PathBuf> = Vec::new();
            if let Ok(exe) = std::env::current_exe()
                && let Some(dir) = exe.parent()
            {
                candidates.push(dir.join("../Frameworks").join(FRAMEWORK_REL));
                candidates.push(dir.join("../../..").join(FRAMEWORK_REL));
            }
            if let Some(cef_dir) = cef::sys::get_cef_dir() {
                candidates.push(cef_dir.join(cef::sys::FRAMEWORK_PATH));
            }

            let framework_path = candidates
                .into_iter()
                .find(|p| p.exists())
                .ok_or_else(|| {
                    Error::Runtime(
                        "macOS Chromium Embedded Framework.framework not found (checked app bundle Contents/Frameworks and CEF_PATH)"
                            .into(),
                    )
                })?
                .canonicalize()
                .map_err(|e| Error::Runtime(format!("failed to resolve CEF framework: {e}")))?;

            let c_path = CString::new(framework_path.as_os_str().as_bytes())
                .map_err(|e| Error::Runtime(format!("invalid framework path: {e}")))?;
            if unsafe { cef::sys::cef_load_library(c_path.as_ptr().cast()) } != 1 {
                return Err(Error::Runtime("failed to load macOS CEF framework".into()));
            }
            let _ = MACOS_CEF_LOADED.set(());
        }
    }

    let _ = cef::api_hash(cef::sys::CEF_API_VERSION_LAST, 0);
    Ok(())
}

#[cfg(target_os = "macos")]
fn maybe_init_macos_helper_sandbox(args: &Args) -> Option<cef::sandbox::Sandbox> {
    let raw_args: Vec<String> = std::env::args().collect();
    let is_subprocess = raw_args.iter().any(|a| a.starts_with("--type="));
    let disabled = raw_args.iter().any(|a| a == "--no-sandbox");
    if !is_subprocess || disabled {
        return None;
    }
    let exe_dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let dylib = exe_dir
        .join("../../../Chromium Embedded Framework.framework/Libraries/libcef_sandbox.dylib");
    if !dylib.is_file() {
        return None;
    }
    let mut sandbox = cef::sandbox::Sandbox::new();
    sandbox.initialize(args.as_main_args());
    Some(sandbox)
}

fn resolve_profile_cache_dir(identifier: &str) -> std::path::PathBuf {
    let safe_id = crate::util::sanitize_identifier(identifier);
    dirs::cache_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("forge")
        .join("profiles")
        .join(safe_id)
}

cef::wrap_app! {
    struct ForgeCefApp {
        sandbox_enabled: bool,
    }

    impl App {
        fn on_before_command_line_processing(
            &self,
            _process_type: Option<&CefString>,
            command_line: Option<&mut CommandLine>,
        ) {
            #[cfg(target_os = "linux")]
            if let Some(cmd) = command_line {
                if !self.sandbox_enabled {
                    cmd.append_switch(Some(&CefString::from("disable-gpu-sandbox")));
                }
                let ozone_val = std::env::var("FORGE_CEF_OZONE_PLATFORM")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| "auto".to_string());
                cmd.append_switch_with_value(
                    Some(&CefString::from("ozone-platform-hint")),
                    Some(&CefString::from(ozone_val.as_str())),
                );
                if std::env::var("FORGE_SMOKE_TEST").ok().as_deref() == Some("1") {
                    cmd.append_switch(Some(&CefString::from("no-sandbox")));
                    cmd.append_switch(Some(&CefString::from("disable-gpu")));
                    cmd.append_switch(Some(&CefString::from("disable-dev-shm-usage")));
                }
            }
            #[cfg(not(target_os = "linux"))]
            {
                if !self.sandbox_enabled
                    && let Some(cmd) = command_line
                {
                    cmd.append_switch(Some(&CefString::from("no-sandbox")));
                }
            }
        }

        fn on_register_custom_schemes(&self, registrar: Option<&mut SchemeRegistrar>) {
            if let Some(reg) = registrar {
                let opts = (SchemeOptions::STANDARD.get_raw()
                    | SchemeOptions::DISPLAY_ISOLATED.get_raw()
                    | SchemeOptions::SECURE.get_raw()
                    | SchemeOptions::CORS_ENABLED.get_raw()
                    | SchemeOptions::FETCH_ENABLED.get_raw()) as c_int;
                reg.add_custom_scheme(Some(&CefString::from("forge")), opts);
            }
        }
    }
}

cef::wrap_menu_model_delegate! {
    struct ForgeMenuModelDelegate {
        kernel: Arc<ForgeKernel>,
        cmd_to_id: Arc<Mutex<HashMap<c_int, String>>>,
        is_context_menu: bool,
    }

    impl MenuModelDelegate {
        fn execute_command(
            &self,
            _menu_model: Option<&mut MenuModel>,
            command_id: c_int,
            _event_flags: EventFlags,
        ) {
            let item_id = self
                .cmd_to_id
                .lock()
                .ok()
                .and_then(|m| m.get(&command_id).cloned());
            if let Some(id) = item_id {
                let event = if self.is_context_menu {
                    HostEvent::ContextMenuClicked { id }
                } else {
                    HostEvent::MenuClicked { id }
                };
                let should_exit = self.kernel.registry.handle_host_event(event);
                if should_exit {
                    cef::quit_message_loop();
                }
            }
        }
    }
}

fn build_cef_context_menu_model(
    kernel: &Arc<ForgeKernel>,
    items: &[crate::config::MenuItemConfig],
) -> Option<MenuModel> {
    let cmd_to_id: Arc<Mutex<HashMap<c_int, String>>> = Arc::new(Mutex::new(HashMap::new()));
    let mut delegate =
        ForgeMenuModelDelegate::new(Arc::clone(kernel), Arc::clone(&cmd_to_id), true);
    let model = cef::menu_model_create(Some(&mut delegate))?;
    let mut next_cmd: c_int = 20_000;
    for item in items {
        if item.separator {
            model.add_separator();
            continue;
        }
        let label = item.label.as_deref().unwrap_or("Item");
        let id = item.id.as_deref().unwrap_or(label).to_string();
        let cmd_id = next_cmd;
        next_cmd += 1;
        if let Ok(mut map) = cmd_to_id.lock() {
            map.insert(cmd_id, id);
        }
        model.add_item(cmd_id, Some(&CefString::from(label)));
        model.set_enabled(cmd_id, c_int::from(item.enabled));
    }
    Some(model)
}

#[cfg(not(target_os = "macos"))]
cef::wrap_menu_button_delegate! {
    struct ForgeMenuButtonDelegate {
        menu_model: MenuModel,
    }

    impl ViewDelegate {}
    impl ButtonDelegate {}

    impl MenuButtonDelegate {
        fn on_menu_button_pressed(
            &self,
            menu_button: Option<&mut MenuButton>,
            screen_point: Option<&Point>,
            _button_pressed_lock: Option<&mut MenuButtonPressedLock>,
        ) {
            if let Some(btn) = menu_button {
                let bounds = btn.bounds_in_screen();
                let anchor_pt = Point {
                    x: bounds.x,
                    y: bounds.y + bounds.height,
                };
                let _ = screen_point;
                let mut model = self.menu_model.clone();
                btn.show_menu(
                    Some(&mut model),
                    Some(&anchor_pt),
                    MenuAnchorPosition::TOPLEFT,
                );
            }
        }
    }
}

cef::wrap_window_delegate! {
    struct ForgeWindowDelegate {
        label: String,
        spec: WindowSpec,
        browser_view: BrowserView,
        menubar_panel: Option<Panel>,
        kernel: Arc<ForgeKernel>,
        host_state: Arc<Mutex<CefHostState>>,
    }

    impl ViewDelegate {
        fn preferred_size(&self, _view: Option<&mut View>) -> Size {
            Size {
                width: self.spec.width as c_int,
                height: self.spec.height as c_int,
            }
        }

        fn minimum_size(&self, _view: Option<&mut View>) -> Size {
            Size {
                width: self.spec.min_width.unwrap_or(200) as c_int,
                height: self.spec.min_height.unwrap_or(150) as c_int,
            }
        }
    }

    impl PanelDelegate {}

    impl WindowDelegate {
        fn on_window_created(&self, window: Option<&mut Window>) {
            let Some(win) = window else {
                return;
            };

            #[cfg(not(target_os = "macos"))]
            if let Some(ref menubar) = self.menubar_panel {
                let v_settings = BoxLayoutSettings {
                    horizontal: 0,
                    cross_axis_alignment: AxisAlignment::STRETCH,
                    ..Default::default()
                };
                let box_layout = win.set_to_box_layout(Some(&v_settings));

                let h_settings = BoxLayoutSettings {
                    horizontal: 1,
                    inside_border_insets: Insets {
                        top: 2,
                        left: 6,
                        bottom: 2,
                        right: 6,
                    },
                    between_child_spacing: 4,
                    cross_axis_alignment: AxisAlignment::CENTER,
                    ..Default::default()
                };
                let _ = menubar.set_to_box_layout(Some(&h_settings));
                if let Some(menu_cfg) = self.kernel.registry.menu() {
                    populate_cef_menubar(menubar, &menu_cfg, &self.kernel);
                } else {
                    menubar.set_visible(0);
                }

                let mut menu_view = View::from(menubar);
                win.add_child_view(Some(&mut menu_view));

                let mut child = View::from(&self.browser_view);
                win.add_child_view(Some(&mut child));
                if let Some(bl) = box_layout {
                    bl.set_flex_for_view(Some(&mut child), 1);
                }
            } else {
                let mut child = View::from(&self.browser_view);
                win.add_child_view(Some(&mut child));
            }

            #[cfg(target_os = "macos")]
            {
                let _ = &self.menubar_panel;
                let mut child = View::from(&self.browser_view);
                win.add_child_view(Some(&mut child));
            }

            win.set_title(Some(&CefString::from(self.spec.title.as_str())));

            let size = Size {
                width: self.spec.width as c_int,
                height: self.spec.height as c_int,
            };
            win.set_size(Some(&size));
            if let (Some(x), Some(y)) = (self.spec.x, self.spec.y) {
                let pos = Point { x, y };
                win.set_position(Some(&pos));
            } else {
                win.center_window(Some(&size));
            }

            if self.spec.always_on_top {
                win.set_always_on_top(1);
            }
            if self.spec.visible {
                win.show();
            }
            if self.spec.maximized {
                win.maximize();
            }
        }

        fn on_window_bounds_changed(&self, _window: Option<&mut Window>, new_bounds: Option<&Rect>) {
            if let Some(b) = new_bounds {
                if b.width > 0 && b.height > 0 {
                    let _ = self.kernel.registry.handle_host_event(HostEvent::Resized {
                        label: self.label.clone(),
                        width: b.width as u32,
                        height: b.height as u32,
                    });
                }
                let _ = self.kernel.registry.handle_host_event(HostEvent::Moved {
                    label: self.label.clone(),
                    x: b.x,
                    y: b.y,
                });
            }
        }

        fn on_window_activation_changed(&self, _window: Option<&mut Window>, active: c_int) {
            let _ = self.kernel.registry.handle_host_event(HostEvent::Focused {
                label: self.label.clone(),
                focused: active != 0,
            });
        }

        fn on_window_destroyed(&self, _window: Option<&mut Window>) {
            if let Ok(mut guard) = self.host_state.lock() {
                // Keep browser_id_to_label entries until OnBeforeClose. On macOS the
                // Views window can be destroyed before Chromium finishes closing its
                // browser; CefShutdown must wait for those callbacks before it runs.
                guard.windows.remove(&self.label);
            }
            let should_exit = self.kernel.registry.handle_host_event(HostEvent::Closed {
                label: self.label.clone(),
            });
            if should_exit {
                let browsers_pending = if let Ok(mut guard) = self.host_state.lock() {
                    if guard.browser_id_to_label.is_empty() {
                        false
                    } else {
                        guard.quit_when_browsers_closed = true;
                        true
                    }
                } else {
                    false
                };
                if !browsers_pending {
                    cef::quit_message_loop();
                }
            }
        }

        fn is_frameless(&self, _window: Option<&mut Window>) -> c_int {
            c_int::from(!self.spec.decorations)
        }

        fn can_resize(&self, _window: Option<&mut Window>) -> c_int {
            c_int::from(self.spec.resizable)
        }

        fn can_maximize(&self, _window: Option<&mut Window>) -> c_int {
            c_int::from(self.spec.resizable)
        }

        fn can_minimize(&self, _window: Option<&mut Window>) -> c_int {
            1
        }

        fn can_close(&self, _window: Option<&mut Window>) -> c_int {
            c_int::from(
                self.kernel.registry.request_close(&self.label) == CloseDisposition::DestroyNow,
            )
        }
    }
}

cef::wrap_drag_handler! {
    struct ForgeDragHandler {
        label: String,
        kernel: Arc<ForgeKernel>,
        host_state: Arc<Mutex<CefHostState>>,
    }

    impl DragHandler {
        fn on_drag_enter(
            &self,
            _browser: Option<&mut Browser>,
            drag_data: Option<&mut DragData>,
            _mask: DragOperationsMask,
        ) -> c_int {
            if let Some(drag) = drag_data
                && drag.is_file() != 0
            {
                let mut list = CefStringList::new();
                if drag.file_paths(Some(&mut list)) != 0 {
                    let paths: Vec<std::path::PathBuf> =
                        list.into_iter().map(std::path::PathBuf::from).collect();
                    if !paths.is_empty() {
                        self.kernel
                            .registry
                            .set_pending_drag_paths(&self.label, paths.clone());
                        let _ = self.kernel.registry.handle_host_event(HostEvent::FileHovered {
                            label: self.label.clone(),
                            paths,
                        });
                    }
                }
            }
            0
        }

        fn on_draggable_regions_changed(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            regions: Option<&[DraggableRegion]>,
        ) {
            if frame.is_some_and(|f| f.is_main() != 0)
                && let Ok(guard) = self.host_state.lock()
                && let Some(entry) = guard.windows.get(&self.label)
            {
                entry.window.set_draggable_regions(regions);
            }
        }
    }
}

cef::wrap_life_span_handler! {
    struct ForgeLifeSpanHandler {
        label: String,
        host_state: Arc<Mutex<CefHostState>>,
    }

    impl LifeSpanHandler {
        fn on_after_created(&self, browser: Option<&mut Browser>) {
            if let Some(b) = browser
                && let Ok(mut guard) = self.host_state.lock()
            {
                let bid = b.identifier();
                guard.browser_id_to_label.insert(bid, self.label.clone());
                if let Some(entry) = guard.windows.get_mut(&self.label) {
                    entry.browser = Some(b.clone());
                }
            }
        }

        fn on_before_close(&self, browser: Option<&mut Browser>) {
            let should_quit = if let Some(b) = browser {
                if let Ok(mut guard) = self.host_state.lock() {
                    guard.browser_id_to_label.remove(&b.identifier());
                    let should_quit = guard.quit_when_browsers_closed
                        && guard.browser_id_to_label.is_empty();
                    if should_quit {
                        guard.quit_when_browsers_closed = false;
                    }
                    should_quit
                } else {
                    false
                }
            } else {
                false
            };
            if should_quit {
                cef::quit_message_loop();
            }
        }
    }
}

cef::wrap_client! {
    struct ForgeClient {
        life_span: LifeSpanHandler,
        drag_handler: DragHandler,
    }

    impl Client {
        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(self.life_span.clone())
        }

        fn drag_handler(&self) -> Option<DragHandler> {
            Some(self.drag_handler.clone())
        }
    }
}

#[cfg(feature = "desktop-ui")]
cef::wrap_task! {
    struct MenuActivatedUiTask {
        kernel: Arc<ForgeKernel>,
        raw_id: String,
    }

    impl Task {
        fn execute(&self) {
            let should_exit =
                if let Some(tray_id) = super::desktop_ui::strip_tray_prefix(&self.raw_id) {
                self.kernel.registry.handle_host_event(HostEvent::TrayClicked {
                    id: tray_id.to_string(),
                })
            } else {
                self.kernel.registry.handle_host_event(HostEvent::MenuClicked {
                    id: self.raw_id.clone(),
                })
            };
            if should_exit {
                cef::quit_message_loop();
            }
        }
    }
}

#[cfg(feature = "plugin-shortcut")]
cef::wrap_task! {
    struct HotKeyPressedUiTask {
        kernel: Arc<ForgeKernel>,
        hotkey_id: u32,
    }

    impl Task {
        fn execute(&self) {
            let accel = CEF_UI_STATE.with(|cell| {
                cell.borrow()
                    .active_hotkeys
                    .get(&self.hotkey_id)
                    .map(|(_, a)| a.clone())
            });
            if let Some(accelerator) = accel {
                let _ = self
                    .kernel
                    .registry
                    .handle_host_event(HostEvent::ShortcutTriggered { accelerator });
            }
        }
    }
}

cef::wrap_task! {
    struct HostCommandUiTask {
        kernel: Arc<ForgeKernel>,
        host_state: Arc<Mutex<CefHostState>>,
        command: HostCommand,
    }

    impl Task {
        fn execute(&self) {
            match &self.command {
                HostCommand::CreateWindow { label, spec } => {
                    let exists = self
                        .host_state
                        .lock()
                        .map(|g| g.windows.contains_key(label))
                        .unwrap_or(false);
                    if !exists {
                        let _ = create_views_window(&self.kernel, &self.host_state, label, spec);
                    }
                }
                HostCommand::Window { label, op } => {
                    let entry_pair = self.host_state.lock().ok().and_then(|g| {
                        g.windows.get(label).map(|e| {
                            (
                                e.window.clone(),
                                e.browser.clone().or_else(|| e.browser_view.browser()),
                            )
                        })
                    });
                    let Some((window, browser)) = entry_pair else {
                        return;
                    };
                    match op {
                        WindowOp::SetTitle(title) => {
                            window.set_title(Some(&CefString::from(title.as_str())));
                        }
                        WindowOp::SetSize { width, height } => {
                            let sz = Size {
                                width: *width as c_int,
                                height: *height as c_int,
                            };
                            window.set_size(Some(&sz));
                        }
                        WindowOp::SetPosition { x, y } => {
                            let pt = Point { x: *x, y: *y };
                            window.set_position(Some(&pt));
                        }
                        WindowOp::Minimize(minimized) => {
                            if *minimized {
                                window.minimize();
                            } else {
                                window.restore();
                            }
                        }
                        WindowOp::Maximize(maximized) => {
                            if *maximized {
                                window.maximize();
                            } else {
                                window.restore();
                            }
                        }
                        WindowOp::Fullscreen(fullscreen) => {
                            window.set_fullscreen(c_int::from(*fullscreen));
                        }
                        WindowOp::AlwaysOnTop(on_top) => {
                            window.set_always_on_top(c_int::from(*on_top));
                        }
                        WindowOp::SetTheme(_theme) => {
                            window.theme_changed();
                        }
                        WindowOp::ShowContextMenu { items, position } => {
                            if let Some(mut model) = build_cef_context_menu_model(&self.kernel, items) {
                                let bounds = window.bounds();
                                let (dx, dy) = position.unwrap_or((16, 16));
                                let screen_pt = cef::Point {
                                    x: bounds.x.saturating_add(dx),
                                    y: bounds.y.saturating_add(dy),
                                };
                                window.show_menu(
                                    Some(&mut model),
                                    Some(&screen_pt),
                                    cef::MenuAnchorPosition::TOPLEFT,
                                );
                            }
                        }
                        WindowOp::Show => {
                            window.show();
                        }
                        WindowOp::Hide => {
                            window.hide();
                        }
                        WindowOp::Focus => {
                            window.activate();
                        }
                        WindowOp::Drag => {}
                        WindowOp::Emit {
                            event,
                            payload_json,
                        } => {
                            if let Some(b) = browser
                                && let Some(frame) = b.main_frame()
                                && let Some(raw_script) = emit_script(event, payload_json)
                            {
                                let script = CefString::from(raw_script.as_str());
                                frame.execute_java_script(Some(&script), None, 0);
                            }
                        }
                        WindowOp::Close | WindowOp::Destroy => {
                            window.close();
                        }
                    }
                }
                HostCommand::SetTray(tray_cfg) => {
                    apply_cef_tray(tray_cfg.clone());
                }
                HostCommand::SetMenu(menu_cfg) => {
                    #[cfg(all(feature = "desktop-ui", target_os = "macos"))]
                    {
                        let menu = super::desktop_ui::build_muda_menu(menu_cfg);
                        menu.init_for_nsapp();
                        CEF_UI_STATE.with(|cell| cell.borrow_mut().active_menus.push(menu));
                    }
                    #[cfg(all(not(feature = "desktop-ui"), target_os = "macos"))]
                    let _ = menu_cfg;

                    #[cfg(not(target_os = "macos"))]
                    {
                        let pair = self.host_state.lock().ok().and_then(|g| {
                            g.windows
                                .get("main")
                                .and_then(|e| e.menubar_panel.clone().map(|p| (e.window.clone(), p)))
                        });
                        if let Some((main_win, menubar)) = pair {
                            populate_cef_menubar(&menubar, menu_cfg, &self.kernel);
                            main_win.layout();
                        }
                    }
                }
                HostCommand::RegisterShortcut(accelerator) => {
                    #[cfg(feature = "plugin-shortcut")]
                    CEF_UI_STATE.with(|cell| {
                        let mut st = cell.borrow_mut();
                        if let Some(mgr) = &st.hotkey_mgr
                            && let Ok(hk) = accelerator.parse::<global_hotkey::hotkey::HotKey>()
                            && mgr.register(hk).is_ok()
                        {
                            st.active_hotkeys.insert(hk.id(), (hk, accelerator.clone()));
                        }
                    });
                    #[cfg(not(feature = "plugin-shortcut"))]
                    let _ = accelerator;
                }
                HostCommand::UnregisterShortcut(accelerator) => {
                    #[cfg(feature = "plugin-shortcut")]
                    CEF_UI_STATE.with(|cell| {
                        let mut st = cell.borrow_mut();
                        if let Ok(parsed) = accelerator.parse::<global_hotkey::hotkey::HotKey>()
                            && let Some((hk, _)) = st.active_hotkeys.remove(&parsed.id())
                            && let Some(mgr) = &st.hotkey_mgr
                        {
                            let _ = mgr.unregister(hk);
                        }
                    });
                    #[cfg(not(feature = "plugin-shortcut"))]
                    let _ = accelerator;
                }
                HostCommand::UnregisterAllShortcuts => {
                    #[cfg(feature = "plugin-shortcut")]
                    CEF_UI_STATE.with(|cell| {
                        let mut st = cell.borrow_mut();
                        let drained: Vec<_> = st.active_hotkeys.drain().collect();
                        if let Some(mgr) = &st.hotkey_mgr {
                            for (_, (hk, _)) in drained {
                                let _ = mgr.unregister(hk);
                            }
                        }
                    });
                }
                HostCommand::Quit => {
                    let windows: Vec<Window> = self
                        .host_state
                        .lock()
                        .map(|g| g.windows.values().map(|e| e.window.clone()).collect())
                        .unwrap_or_default();
                    if windows.is_empty() {
                        cef::quit_message_loop();
                    } else {
                        for win in windows {
                            win.close();
                        }
                    }
                }
            }
        }
    }
}

cef::wrap_scheme_handler_factory! {
    struct ForgeSchemeFactory {
        kernel: Arc<ForgeKernel>,
        host_state: Arc<Mutex<CefHostState>>,
    }

    impl SchemeHandlerFactory {
        fn create(
            &self,
            browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _scheme_name: Option<&CefString>,
            _request: Option<&mut Request>,
        ) -> Option<ResourceHandler> {
            let window_label = match browser.as_ref().map(|b| b.identifier()) {
                Some(bid) => self
                    .host_state
                    .lock()
                    .ok()
                    .and_then(|g| g.browser_id_to_label.get(&bid).cloned())
                    .unwrap_or_else(|| "__closed__".to_string()),
                None => "main".to_string(),
            };

            Some(ForgeResourceHandler::new(
                Arc::clone(&self.kernel),
                window_label,
                Arc::new(Mutex::new(ResourceState::default())),
            ))
        }
    }
}

#[derive(Default)]
struct ResourceState {
    response: Option<ProtocolResponse>,
    offset: usize,
    abort_handle: Option<AbortHandle>,
}

cef::wrap_resource_handler! {
    struct ForgeResourceHandler {
        kernel: Arc<ForgeKernel>,
        window_label: String,
        state: Arc<Mutex<ResourceState>>,
    }

    impl ResourceHandler {
        fn open(
            &self,
            request: Option<&mut Request>,
            handle_request: Option<&mut c_int>,
            callback: Option<&mut Callback>,
        ) -> c_int {
            let Some(req) = request else {
                return 0;
            };
            let Some(handle_request) = handle_request else {
                return 0;
            };
            let Some(callback) = callback else {
                return 0;
            };

            let proto_req = extract_protocol_request(req, self.window_label.clone());
            *handle_request = 0;
            let cb = callback.clone();
            let state_slot = Arc::clone(&self.state);

            let abort = self.kernel.dispatch_async(proto_req, move |proto_res| {
                if let Ok(mut guard) = state_slot.lock() {
                    guard.response = Some(proto_res);
                    guard.offset = 0;
                }
                cb.cont();
            });

            if let Ok(mut guard) = self.state.lock() {
                guard.abort_handle = Some(abort);
            }

            1
        }

        fn response_headers(
            &self,
            response: Option<&mut Response>,
            response_length: Option<&mut i64>,
            _redirect_url: Option<&mut CefString>,
        ) {
            let Some(response) = response else {
                return;
            };
            let Ok(guard) = self.state.lock() else {
                return;
            };
            let Some(proto_res) = &guard.response else {
                response.set_status(500);
                if let Some(len) = response_length {
                    *len = 0;
                }
                return;
            };

            response.set_status(proto_res.status.as_u16() as c_int);
            if let Some(reason) = proto_res.status.canonical_reason() {
                response.set_status_text(Some(&CefString::from(reason)));
            }

            let full_ct = proto_res
                .headers
                .get(CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("application/octet-stream");
            let bare_mime = full_ct.split(';').next().unwrap_or(full_ct).trim();
            response.set_mime_type(Some(&CefString::from(bare_mime)));

            let mut multimap = CefStringMultimap::new();
            for (name, val) in &proto_res.headers {
                if let Ok(v_str) = val.to_str() {
                    multimap.append(name.as_str(), v_str);
                }
            }
            response.set_header_map(Some(&mut multimap));

            if let Some(len) = response_length {
                *len = proto_res.body.len() as i64;
            }
        }

        #[allow(clippy::not_unsafe_ptr_arg_deref)]
        fn read(
            &self,
            data_out: *mut u8,
            bytes_to_read: c_int,
            bytes_read: Option<&mut c_int>,
            _callback: Option<&mut ResourceReadCallback>,
        ) -> c_int {
            if bytes_to_read <= 0 || data_out.is_null() {
                return 0;
            }
            let Some(bytes_read) = bytes_read else {
                return 0;
            };
            let Ok(mut guard) = self.state.lock() else {
                *bytes_read = 0;
                return 0;
            };
            let offset = guard.offset;
            let Some(proto_res) = &guard.response else {
                *bytes_read = 0;
                return 0;
            };

            if offset >= proto_res.body.len() {
                *bytes_read = 0;
                return 0;
            }

            let remaining = proto_res.body.len() - offset;
            let to_copy = remaining.min(bytes_to_read as usize);
            unsafe {
                ptr::copy_nonoverlapping(proto_res.body.as_ptr().add(offset), data_out, to_copy);
            }
            guard.offset = offset + to_copy;
            *bytes_read = to_copy as c_int;
            1
        }

        fn cancel(&self) {
            if let Ok(mut guard) = self.state.lock()
                && let Some(handle) = guard.abort_handle.take()
            {
                handle.abort();
            }
        }
    }
}

fn extract_protocol_request(req: &mut Request, window_label: String) -> ProtocolRequest {
    let raw_url = CefString::from(&req.url()).to_string();
    let uri: Uri = raw_url
        .parse()
        .unwrap_or_else(|_| Uri::from_static("forge://localhost/"));

    let raw_method = CefString::from(&req.method()).to_string();
    let method = Method::from_bytes(raw_method.as_bytes()).unwrap_or(Method::GET);

    let mut raw_multimap = CefStringMultimap::new();
    req.header_map(Some(&mut raw_multimap));

    let fallbacks = [
        "x-forge-token",
        "content-type",
        "sec-fetch-site",
        "x-forge-meta",
        "x-forge-stream-id",
        "range",
        "if-none-match",
    ]
    .into_iter()
    .map(|name| {
        let userfree = req.header_by_name(Some(&CefString::from(name)));
        (name, CefString::from(&userfree).to_string())
    });

    let headers = build_protocol_headers(raw_multimap, fallbacks);

    let mut body = Vec::new();
    if let Some(post_data) = req.post_data() {
        let count = post_data.element_count();
        if count > 0 {
            let mut elements: Vec<Option<PostDataElement>> = vec![None; count];
            post_data.elements(Some(&mut elements));
            for elem in elements.into_iter().flatten() {
                let len = elem.bytes_count();
                if len > 0 {
                    let mut chunk = vec![0u8; len];
                    let actual = elem.bytes(len, chunk.as_mut_ptr());
                    chunk.truncate(actual);
                    body.extend_from_slice(&chunk);
                }
            }
        }
    }

    ProtocolRequest {
        window: window_label,
        method,
        uri,
        headers,
        body,
    }
}
