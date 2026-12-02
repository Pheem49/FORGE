use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::bundle::staged::StagedApp;
use crate::bundle::target::BundleTarget;
use crate::dev::{CommandSpec, ProcessRunner};
use crate::{CliError, Result, RuntimeChoice};

/// Windows MSI installer bundler using WiX Toolset v4 (`wix build`).
pub struct MsiTarget;

impl BundleTarget for MsiTarget {
    fn id(&self) -> &'static str {
        "msi"
    }

    fn supported_on_host(&self) -> bool {
        cfg!(target_os = "windows")
    }

    fn required_tool(&self) -> Option<&'static str> {
        Some("wix")
    }

    fn package(
        &self,
        app: &StagedApp,
        runner: &dyn ProcessRunner,
        out_dir: &Path,
    ) -> Result<PathBuf> {
        let out_msi = out_dir.join(format!(
            "{}-{}-{}.msi",
            app.manifest.app.name,
            app.manifest.app.version,
            std::env::consts::ARCH
        ));
        let wxs_path = app
            .staging_dir
            .join(format!("{}-installer.wxs", app.manifest.app.name));

        let wxs_xml = render_wix_v4_xml(app);
        fs::write(&wxs_path, wxs_xml).map_err(|e| CliError::Io {
            path: wxs_path.clone(),
            message: format!("failed to write WiX v4 .wxs manifest: {e}"),
        })?;

        let spec = CommandSpec {
            program: "wix".to_string(),
            args: vec![
                "build".to_string(),
                "-o".to_string(),
                out_msi.to_string_lossy().into_owned(),
                wxs_path.to_string_lossy().into_owned(),
            ],
            current_dir: app.app_dir.clone(),
            env: BTreeMap::new(),
        };
        let code = runner.run(&spec)?;
        if code != 0 {
            return Err(CliError::ProcessFailed {
                command: format!("wix {}", spec.args.join(" ")),
                code,
            });
        }
        Ok(out_msi)
    }
}

/// Computes a deterministic RFC 4122 UUIDv5-shaped UpgradeCode from `[app].identifier`
/// so subsequent MSI releases cleanly upgrade prior installations.
pub fn deterministic_upgrade_code(identifier: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"forge.msi.upgrade:");
    hasher.update(identifier.trim().as_bytes());
    let digest = hasher.finalize();
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    // Set version = 5 (name-based) and RFC 4122 variant bits.
    bytes[6] = (bytes[6] & 0x0f) | 0x50;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15],
    )
}

/// Normalizes a SemVer string (`"0.8.0-rc.1"`) into MSI-compliant numeric `"major.minor.patch"`.
pub fn normalize_msi_version(raw: &str) -> String {
    let core = raw.split(['-', '+']).next().unwrap_or("0.1.0");
    let parts: Vec<u16> = core
        .split('.')
        .take(3)
        .filter_map(|p| p.parse::<u16>().ok())
        .collect();
    match parts.as_slice() {
        [a, b, c] => format!("{a}.{b}.{c}"),
        [a, b] => format!("{a}.{b}.0"),
        [a] => format!("{a}.0.0"),
        _ => "0.1.0".to_string(),
    }
}

pub fn render_wix_v4_xml(app: &StagedApp) -> String {
    let name = xml_escape(&app.manifest.app.name);
    let version = normalize_msi_version(&app.manifest.app.version);
    let publisher = xml_escape(
        app.manifest
            .bundle
            .publisher
            .as_deref()
            .unwrap_or(&app.manifest.app.name),
    );
    let upgrade_code = deterministic_upgrade_code(&app.manifest.app.identifier);
    let bin_filename = xml_escape(
        app.binary_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(&app.bin_name),
    );
    let bin_source = xml_escape(&app.binary_path.to_string_lossy());
    let ico_source = xml_escape(&app.icons.ico_path.to_string_lossy());

    let extra_files_block = if app.runtime == RuntimeChoice::Cef {
        let dir_glob = xml_escape(&app.app_dir.join("**").to_string_lossy());
        format!(
            "      <Component Id=\"CefRuntimeFiles\" Guid=\"*\">\n        <Files Include=\"{dir_glob}\" />\n      </Component>\n"
        )
    } else {
        String::new()
    };

    let mut scheme_block = String::new();
    for (idx, scheme) in app.manifest.app.schemes.iter().enumerate() {
        let esc_scheme = xml_escape(scheme);
        scheme_block.push_str(&format!(
            "      <Component Id=\"UriScheme{idx}\" Guid=\"*\">\n\
             \x20       <RegistryKey Root=\"HKCU\" Key=\"Software\\Classes\\{esc_scheme}\">\n\
             \x20         <RegistryValue Type=\"string\" Value=\"URL:{name} Protocol\" />\n\
             \x20         <RegistryValue Name=\"URL Protocol\" Type=\"string\" Value=\"\" />\n\
             \x20         <RegistryKey Key=\"shell\\open\\command\">\n\
             \x20           <RegistryValue Type=\"string\" Value=\"&quot;[INSTALLFOLDER]{bin_filename}&quot; &quot;%1&quot;\" />\n\
             \x20         </RegistryKey>\n\
             \x20       </RegistryKey>\n\
             \x20     </Component>\n"
        ));
    }

    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<Wix xmlns="http://wixtoolset.org/schemas/v4/wxs">
  <Package Name="{name}" Manufacturer="{publisher}" Version="{version}" UpgradeCode="{upgrade_code}" Scope="perUser">
    <MajorUpgrade DowngradeErrorMessage="A newer version of {name} is already installed." />
    <MediaTemplate EmbedCab="yes" />
    <Icon Id="AppIcon.ico" SourceFile="{ico_source}" />
    <Property Id="ARPPRODUCTICON" Value="AppIcon.ico" />

    <StandardDirectory Id="LocalAppDataFolder">
      <Directory Id="INSTALLFOLDER" Name="{name}" />
    </StandardDirectory>

    <StandardDirectory Id="ProgramMenuFolder">
      <Directory Id="AppProgramsFolder" Name="{name}" />
    </StandardDirectory>

    <StandardDirectory Id="DesktopFolder" />

    <ComponentGroup Id="ProductComponents" Directory="INSTALLFOLDER">
      <Component Id="MainExecutable" Guid="*">
        <File Id="MainExe" Source="{bin_source}" KeyPath="yes" />
        <Shortcut Id="StartMenuShortcut" Directory="AppProgramsFolder" Name="{name}" WorkingDirectory="INSTALLFOLDER" Icon="AppIcon.ico" Advertise="no" />
        <Shortcut Id="DesktopShortcut" Directory="DesktopFolder" Name="{name}" WorkingDirectory="INSTALLFOLDER" Icon="AppIcon.ico" Advertise="no" />
      </Component>
{extra_files_block}{scheme_block}    </ComponentGroup>

    <Feature Id="MainFeature" Title="{name}" Level="1">
      <ComponentGroupRef Id="ProductComponents" />
    </Feature>
  </Package>
</Wix>
"#
    )
}

fn xml_escape(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}
