use std::fs;
use std::path::{Path, PathBuf};

use crate::bundle::macos::cef_bundle::{
    MacCefBundleMeta, MacCefLinkMode, stage_macos_cef_frameworks, xml_escape,
};
use crate::bundle::staged::{StagedApp, create_dir_all, set_executable};
use crate::bundle::target::BundleTarget;
use crate::dev::ProcessRunner;
use crate::{CliError, Result, RuntimeChoice};

pub struct MacAppTarget;

impl BundleTarget for MacAppTarget {
    fn id(&self) -> &'static str {
        "app"
    }

    fn supported_on_host(&self) -> bool {
        cfg!(target_os = "macos")
    }

    fn package(
        &self,
        app: &StagedApp,
        runner: &dyn ProcessRunner,
        out_dir: &Path,
    ) -> Result<PathBuf> {
        let bundle_name = format!("{}.app", app.manifest.window.title);
        let app_bundle = out_dir.join(bundle_name);
        if app_bundle.exists() {
            let _ = fs::remove_dir_all(&app_bundle);
        }

        let contents = app_bundle.join("Contents");
        let macos_dir = contents.join("MacOS");
        let resources_dir = contents.join("Resources");
        create_dir_all(&macos_dir)?;
        create_dir_all(&resources_dir)?;

        let dst_bin = macos_dir.join(&app.bin_name);
        fs::copy(&app.binary_path, &dst_bin).map_err(|e| CliError::Io {
            path: dst_bin.clone(),
            message: format!("failed to copy macOS binary: {e}"),
        })?;
        set_executable(&dst_bin);

        fs::copy(&app.icons.icns_path, resources_dir.join("icon.icns")).map_err(|e| {
            CliError::Io {
                path: resources_dir.join("icon.icns"),
                message: format!("failed to copy icon.icns: {e}"),
            }
        })?;

        let copyright = app
            .manifest
            .bundle
            .copyright
            .as_deref()
            .unwrap_or("Copyright (c) FORGE App");
        let url_types_xml = if app.manifest.app.schemes.is_empty() {
            String::new()
        } else {
            let schemes_xml: String = app
                .manifest
                .app
                .schemes
                .iter()
                .map(|s| format!("        <string>{}</string>\n", xml_escape(s)))
                .collect();
            format!(
                "  <key>CFBundleURLTypes</key>\n  <array>\n    <dict>\n      <key>CFBundleURLName</key>\n      <string>{}</string>\n      <key>CFBundleURLSchemes</key>\n      <array>\n{schemes_xml}      </array>\n    </dict>\n  </array>\n",
                xml_escape(&app.manifest.app.identifier)
            )
        };
        let info_plist = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDisplayName</key>
  <string>{title}</string>
  <key>CFBundleExecutable</key>
  <string>{exe}</string>
  <key>CFBundleIconFile</key>
  <string>icon.icns</string>
  <key>CFBundleIdentifier</key>
  <string>{identifier}</string>
  <key>CFBundleName</key>
  <string>{title}</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>{version}</string>
  <key>CFBundleVersion</key>
  <string>{version}</string>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>NSHumanReadableCopyright</key>
  <string>{copyright}</string>
{url_types_xml}</dict>
</plist>
"#,
            title = xml_escape(&app.manifest.window.title),
            exe = xml_escape(&app.bin_name),
            identifier = xml_escape(&app.manifest.app.identifier),
            version = xml_escape(&app.manifest.app.version),
            copyright = xml_escape(copyright),
            url_types_xml = url_types_xml,
        );

        let plist_path = contents.join("Info.plist");
        fs::write(&plist_path, info_plist).map_err(|e| CliError::Io {
            path: plist_path,
            message: format!("failed to write Info.plist: {e}"),
        })?;

        if app.runtime == RuntimeChoice::Cef
            && let Some(cef_dir) = &app.cef_dir
        {
            let _ = runner;
            let meta = MacCefBundleMeta {
                bin_name: &app.bin_name,
                display_name: &app.manifest.window.title,
                identifier: &app.manifest.app.identifier,
                version: &app.manifest.app.version,
            };
            stage_macos_cef_frameworks(
                &app_bundle,
                &dst_bin,
                cef_dir,
                &meta,
                MacCefLinkMode::Copy,
            )?;
        }

        Ok(app_bundle)
    }
}
