use std::fs;
use std::path::{Path, PathBuf};

use crate::bundle::staged::{copy_dir_all, create_dir_all, set_executable};
use crate::{CliError, Result};

/// Standard CEF macOS framework directory name inside `Contents/Frameworks/`.
pub const MACOS_CEF_FRAMEWORK_NAME: &str = "Chromium Embedded Framework.framework";

/// All five Chromium Helper `.app` bundles required by CEF on macOS.
///
/// Each tuple is `(helper_suffix, bundle_id_suffix)` matching `cef::build_util::mac::HELPERS`.
pub const MACOS_CEF_HELPERS: &[(&str, &str)] = &[
    ("Helper (GPU)", "helper.gpu"),
    ("Helper (Renderer)", "helper.renderer"),
    ("Helper (Plugin)", "helper.plugin"),
    ("Helper (Alerts)", "helper.alerts"),
    ("Helper", "helper"),
];

/// Metadata required to generate macOS CEF main and helper `Info.plist` files.
#[derive(Debug, Clone, Copy)]
pub struct MacCefBundleMeta<'a> {
    pub bin_name: &'a str,
    pub display_name: &'a str,
    pub identifier: &'a str,
    pub version: &'a str,
}

/// Strategy for staging `Chromium Embedded Framework.framework` inside `Contents/Frameworks/`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MacCefLinkMode {
    /// Full recursive copy (used by `forge build` for self-contained distributable `.app` bundles).
    Copy,
    /// Symlink `Chromium Embedded Framework.framework` from the local CEF cache (used by
    /// `forge dev --runtime cef` on macOS for fast rebuild cycles).
    SymlinkFramework,
}

/// Populates `Contents/Frameworks/Chromium Embedded Framework.framework` and all five
/// `<bin_name> Helper*.app` bundles required for Chromium CEF execution on macOS.
pub fn stage_macos_cef_frameworks(
    app_bundle: &Path,
    main_executable: &Path,
    cef_dir: &Path,
    meta: &MacCefBundleMeta<'_>,
    mode: MacCefLinkMode,
) -> Result<()> {
    let frameworks_dir = app_bundle.join("Contents").join("Frameworks");
    create_dir_all(&frameworks_dir)?;

    let fw_src = cef_dir.join(MACOS_CEF_FRAMEWORK_NAME);
    let fw_dst = frameworks_dir.join(MACOS_CEF_FRAMEWORK_NAME);
    if fw_src.is_dir() {
        remove_existing_path(&fw_dst)?;
        match mode {
            MacCefLinkMode::Copy => {
                copy_dir_all(&fw_src, &fw_dst)?;
            }
            MacCefLinkMode::SymlinkFramework => {
                #[cfg(unix)]
                {
                    std::os::unix::fs::symlink(&fw_src, &fw_dst).map_err(|e| CliError::Io {
                        path: fw_dst.clone(),
                        message: format!("failed to symlink CEF framework: {e}"),
                    })?;
                }
                #[cfg(not(unix))]
                {
                    copy_dir_all(&fw_src, &fw_dst)?;
                }
            }
        }
    }

    for &(helper_suffix, id_suffix) in MACOS_CEF_HELPERS {
        let helper_exec_name = format!("{} {}", meta.bin_name, helper_suffix);
        let helper_app_dir = frameworks_dir.join(format!("{helper_exec_name}.app"));
        let helper_contents = helper_app_dir.join("Contents");
        let helper_macos = helper_contents.join("MacOS");
        create_dir_all(&helper_macos)?;

        let helper_bin_dst = helper_macos.join(&helper_exec_name);
        if main_executable.is_file() {
            fs::copy(main_executable, &helper_bin_dst).map_err(|e| CliError::Io {
                path: helper_bin_dst.clone(),
                message: format!("failed to copy macOS CEF helper binary: {e}"),
            })?;
            set_executable(&helper_bin_dst);
        }

        let helper_plist = render_helper_info_plist(
            &helper_exec_name,
            &format!("{}.{id_suffix}", meta.identifier),
            meta.version,
        );
        let plist_path = helper_contents.join("Info.plist");
        fs::write(&plist_path, helper_plist).map_err(|e| CliError::Io {
            path: plist_path,
            message: format!("failed to write macOS CEF helper Info.plist: {e}"),
        })?;
    }

    Ok(())
}

/// Stages a lightweight dev `.app` bundle on macOS (`<staging_root>/<display_name>.app`) so
/// `forge dev --runtime cef` launches inside a valid CEF bundle hierarchy without copying the
/// multi-hundred-megabyte Chromium framework on every rebuild.
pub fn stage_macos_cef_dev_bundle(
    staging_root: &Path,
    built_binary: &Path,
    cef_dir: &Path,
    meta: &MacCefBundleMeta<'_>,
) -> Result<PathBuf> {
    let app_bundle = staging_root.join(format!("{}.app", meta.display_name));
    let contents = app_bundle.join("Contents");
    let macos_dir = contents.join("MacOS");
    let resources_dir = contents.join("Resources");
    create_dir_all(&macos_dir)?;
    create_dir_all(&resources_dir)?;

    let main_dst = macos_dir.join(meta.bin_name);
    fs::copy(built_binary, &main_dst).map_err(|e| CliError::Io {
        path: main_dst.clone(),
        message: format!("failed to copy macOS CEF dev executable: {e}"),
    })?;
    set_executable(&main_dst);

    let plist_path = contents.join("Info.plist");
    fs::write(&plist_path, render_dev_main_info_plist(meta)).map_err(|e| CliError::Io {
        path: plist_path,
        message: format!("failed to write macOS CEF dev Info.plist: {e}"),
    })?;

    stage_macos_cef_frameworks(
        &app_bundle,
        &main_dst,
        cef_dir,
        meta,
        MacCefLinkMode::SymlinkFramework,
    )?;

    Ok(main_dst)
}

fn remove_existing_path(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || meta.is_file() {
                fs::remove_file(path).map_err(|e| CliError::Io {
                    path: path.to_path_buf(),
                    message: format!("failed to remove existing path: {e}"),
                })?;
            } else if meta.is_dir() {
                fs::remove_dir_all(path).map_err(|e| CliError::Io {
                    path: path.to_path_buf(),
                    message: format!("failed to remove existing directory: {e}"),
                })?;
            }
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(CliError::Io {
            path: path.to_path_buf(),
            message: format!("failed to inspect existing path: {e}"),
        }),
    }
}

fn render_helper_info_plist(exec_name: &str, identifier: &str, version: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleDisplayName</key>
  <string>{exec}</string>
  <key>CFBundleExecutable</key>
  <string>{exec}</string>
  <key>CFBundleIdentifier</key>
  <string>{id}</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>{exec}</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>{ver}</string>
  <key>CFBundleSignature</key>
  <string>????</string>
  <key>CFBundleVersion</key>
  <string>{ver}</string>
  <key>LSBackgroundOnly</key>
  <true/>
  <key>LSEnvironment</key>
  <dict>
    <key>MallocNanoZone</key>
    <string>0</string>
  </dict>
  <key>LSUIElement</key>
  <string>1</string>
  <key>NSSupportsAutomaticGraphicsSwitching</key>
  <true/>
</dict>
</plist>
"#,
        exec = xml_escape(exec_name),
        id = xml_escape(identifier),
        ver = xml_escape(version),
    )
}

fn render_dev_main_info_plist(meta: &MacCefBundleMeta<'_>) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleDisplayName</key>
  <string>{title}</string>
  <key>CFBundleExecutable</key>
  <string>{exe}</string>
  <key>CFBundleIdentifier</key>
  <string>{id}</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>{title}</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>{ver}</string>
  <key>CFBundleSignature</key>
  <string>????</string>
  <key>CFBundleVersion</key>
  <string>{ver}</string>
  <key>LSEnvironment</key>
  <dict>
    <key>MallocNanoZone</key>
    <string>0</string>
  </dict>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>NSSupportsAutomaticGraphicsSwitching</key>
  <true/>
</dict>
</plist>
"#,
        title = xml_escape(meta.display_name),
        exe = xml_escape(meta.bin_name),
        id = xml_escape(meta.identifier),
        ver = xml_escape(meta.version),
    )
}

pub(crate) fn xml_escape(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
