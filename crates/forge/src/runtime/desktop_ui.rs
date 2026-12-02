use crate::config::{MenuConfig, MenuItemConfig, TrayConfig};
use crate::error::{Error, Result};

pub(crate) const TRAY_ID_PREFIX: &str = "__tray__:";
pub(crate) const CONTEXT_ID_PREFIX: &str = "__ctx__:";

pub(crate) fn strip_tray_prefix(raw_id: &str) -> Option<&str> {
    raw_id.strip_prefix(TRAY_ID_PREFIX)
}

#[cfg(feature = "webview")]
pub(crate) fn strip_context_prefix(raw_id: &str) -> Option<&str> {
    raw_id.strip_prefix(CONTEXT_ID_PREFIX)
}

#[cfg(feature = "webview")]
pub(crate) fn build_muda_context_menu(items: &[MenuItemConfig]) -> muda::Menu {
    let menu = muda::Menu::new();
    for item in items {
        if item.separator {
            let _ = menu.append(&muda::PredefinedMenuItem::separator());
        } else {
            let _ = menu.append(&build_muda_menu_item(item, CONTEXT_ID_PREFIX));
        }
    }
    menu
}

pub(crate) fn build_muda_menu(cfg: &MenuConfig) -> muda::Menu {
    let menu = muda::Menu::new();
    for sub_cfg in &cfg.submenu {
        let submenu = muda::Submenu::new(&sub_cfg.label, true);
        for item in &sub_cfg.items {
            if item.separator {
                let _ = submenu.append(&muda::PredefinedMenuItem::separator());
            } else {
                let _ = submenu.append(&build_muda_menu_item(item, ""));
            }
        }
        let _ = menu.append(&submenu);
    }
    menu
}

pub(crate) fn build_native_tray(cfg: &TrayConfig) -> Result<tray_icon::TrayIcon> {
    let tray_menu = muda::Menu::new();
    for item in &cfg.menu {
        if item.separator {
            let _ = tray_menu.append(&muda::PredefinedMenuItem::separator());
        } else {
            let _ = tray_menu.append(&build_muda_menu_item(item, TRAY_ID_PREFIX));
        }
    }

    let icon = load_or_default_tray_icon(cfg.icon.as_deref())?;
    let mut builder = tray_icon::TrayIconBuilder::new()
        .with_icon(icon)
        .with_menu(Box::new(tray_menu));
    if let Some(tip) = &cfg.tooltip {
        builder = builder.with_tooltip(tip);
    }
    builder
        .build()
        .map_err(|e| Error::Runtime(format!("failed to initialize system tray: {e}")))
}

fn build_muda_menu_item(item: &MenuItemConfig, prefix: &str) -> muda::MenuItem {
    let label = item.label.as_deref().unwrap_or("Item");
    let raw_id = item.id.as_deref().unwrap_or(label);
    let full_id = format!("{prefix}{raw_id}");
    let accel = item
        .accelerator
        .as_deref()
        .and_then(|s| s.parse::<muda::accelerator::Accelerator>().ok());
    muda::MenuItem::with_id(full_id, label, item.enabled, accel)
}

pub(crate) fn load_or_default_tray_icon(
    icon_path: Option<&std::path::Path>,
) -> Result<tray_icon::Icon> {
    if let Some(p) = icon_path
        && p.is_file()
        && let Ok(img) = image::open(p)
    {
        let rgba = img.into_rgba8();
        let (w, h) = rgba.dimensions();
        if let Ok(ic) = tray_icon::Icon::from_rgba(rgba.into_raw(), w, h) {
            return Ok(ic);
        }
    }

    // Fallback 32x32 crisp FORGE amber-on-charcoal badge icon.
    let (w, h) = (32u32, 32u32);
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let border = !(3..29).contains(&x) || !(3..29).contains(&y);
            let (r, g, b, a) = if border {
                (24, 28, 32, 255)
            } else if (8..24).contains(&x) && (9..14).contains(&y)
                || (8..13).contains(&x) && (9..24).contains(&y)
                || (8..20).contains(&x) && (16..20).contains(&y)
            {
                (229, 133, 41, 255)
            } else {
                (24, 28, 32, 255)
            };
            rgba.extend_from_slice(&[r, g, b, a]);
        }
    }
    tray_icon::Icon::from_rgba(rgba, w, h)
        .map_err(|e| Error::Runtime(format!("failed to construct fallback tray icon: {e}")))
}

#[cfg(all(feature = "cef", target_os = "linux"))]
enum LinuxTrayMsg {
    SetTray(TrayConfig),
    Shutdown,
}

/// Dedicated GTK pump thread used by `CefHost` on Linux (`cef::run_message_loop()` runs Aura/X11
/// directly without pumping GTK on the main thread, whereas `tray-icon` requires GTK + AppIndicator).
#[cfg(all(feature = "cef", target_os = "linux"))]
#[derive(Default)]
pub(crate) struct LinuxGtkTrayThread {
    tx: Option<std::sync::mpsc::Sender<LinuxTrayMsg>>,
    handle: Option<std::thread::JoinHandle<()>>,
}

#[cfg(all(feature = "cef", target_os = "linux"))]
impl LinuxGtkTrayThread {
    pub(crate) fn set_tray(&mut self, cfg: TrayConfig) {
        if self.tx.is_none() {
            let (tx, rx) = std::sync::mpsc::channel::<LinuxTrayMsg>();
            let join = std::thread::Builder::new()
                .name("forge-gtk-tray".into())
                .spawn(move || {
                    if gtk::init().is_err() {
                        return;
                    }
                    let mut active_tray: Option<tray_icon::TrayIcon> = None;
                    loop {
                        while let Ok(msg) = rx.try_recv() {
                            match msg {
                                LinuxTrayMsg::SetTray(next_cfg) => {
                                    active_tray = None;
                                    if let Ok(built) = build_native_tray(&next_cfg) {
                                        active_tray = Some(built);
                                    }
                                }
                                LinuxTrayMsg::Shutdown => {
                                    drop(active_tray);
                                    while gtk::events_pending() {
                                        let _ = gtk::main_iteration_do(false);
                                    }
                                    return;
                                }
                            }
                        }
                        while gtk::events_pending() {
                            let _ = gtk::main_iteration_do(false);
                        }
                        std::thread::sleep(std::time::Duration::from_millis(25));
                    }
                })
                .ok();
            self.tx = Some(tx);
            self.handle = join;
        }

        if let Some(tx) = &self.tx {
            let _ = tx.send(LinuxTrayMsg::SetTray(cfg));
        }
    }

    pub(crate) fn shutdown(&mut self) {
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(LinuxTrayMsg::Shutdown);
        }
        if let Some(join) = self.handle.take() {
            let _ = join.join();
        }
    }
}

#[cfg(all(feature = "cef", target_os = "linux"))]
impl Drop for LinuxGtkTrayThread {
    fn drop(&mut self) {
        self.shutdown();
    }
}
