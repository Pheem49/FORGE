# Cross-OS Verification, Windows MSI, macOS Universal & Wayland Notes

FORGE `v0.8` expands distribution and verification across all three desktop operating systems (**Linux, Windows, macOS**) and both runtimes (**System WebView** and **Chromium CEF**).

---

## 1. Windows Enterprise MSI (`forge build --format msi`)

Produce native Windows `.msi` installers powered by **WiX Toolset v4** (`wix` CLI):

```bash
# Install WiX Toolset v4 (one-time)
dotnet tool install --global wix

# Build and optionally Authenticode-sign the MSI
forge build --format msi
```

### Features
- **Deterministic `UpgradeCode`:** Derived via RFC 4122 UUIDv5-shaped SHA-256 of `[app].identifier` so future releases seamlessly upgrade prior installations.
- **SemVer Normalization:** Pre-release tags (e.g. `0.8.0-rc.1`) are normalized to MSI-compliant numeric `major.minor.patch`.
- **Shortcuts & Deep Links:** Generates Start Menu & Desktop shortcuts using FORGE's auto-generated `.ico` and registers `[app].schemes` under `HKCU\Software\Classes\<scheme>`.
- **Authenticode Signing & `SHA256SUMS`:** Automatically signs the resulting `.msi` with `signtool` when `[bundle.windows]` signing is configured and records it in `dist/SHA256SUMS`.

---

## 2. macOS Universal Binary (`forge build --universal`)

Build a single fat Mach-O binary supporting both **Apple Silicon (`aarch64-apple-darwin`)** and **Intel (`x86_64-apple-darwin`)** Macs:

```bash
# Ensure both Rust targets are installed (one-time)
rustup target add aarch64-apple-darwin x86_64-apple-darwin

# Build universal .app + .dmg (with optional codesign & notarization)
forge build --runtime webview --universal --format all
```

> [!NOTE]
> `--universal` is supported for `--runtime webview`. Because `Chromium Embedded Framework.framework` is architecture-specific, `--runtime cef` builds should be packaged per architecture (`aarch64` and `x86_64`).

---

## 3. Linux Wayland / X11 Runtime Notes & `forge doctor`

Run `forge doctor` on any host to inspect your Rust toolchain, active Linux display server (`Wayland` / `X11` / `Headless`), CEF cache, and OS packaging/signing tools (`dpkg-deb`, `patchelf`, `appimagetool`, `makensis`, `wix`, `signtool`, `hdiutil`, `lipo`, `codesign`, `xcrun`):

```bash
forge doctor
```

- **CEF on Linux Wayland/X11:** `CefHost` automatically passes `--ozone-platform-hint=auto` (overridable via `FORGE_CEF_OZONE_PLATFORM=wayland|x11`).
- **Headless CI Smoke Tests (`FORGE_SMOKE_TEST=1`):** Under Linux Xvfb containers, `CefHost` automatically enables `--no-sandbox --disable-gpu --disable-dev-shm-usage` for deterministic headless Chromium verification.
- **WebKitGTK on Wayland GPU Drivers:** If WebKitGTK exhibits blank frames under specific NVIDIA/Wayland drivers, set `WEBKIT_DISABLE_DMABUF_RENDERER=1`.

---

## 4. 3-OS Live Smoke Test CI Matrix (6 Targets: 3 OSes × 2 Runtimes)

`.github/workflows/ci.yml` continuously verifies real native window creation, `__forge_ready` IPC round-trips, HTTP `206 Range` seeking, and `X-Forge-Stream-Id` streaming parity on every push and PR:

| CI Job | Runner | Runtime | Verification |
| :--- | :--- | :--- | :--- |
| `smoke-linux` | `ubuntu-24.04` (`xvfb-run`) | `webview` (WebKitGTK) | `forge dev` + packaged release tarball binary (`Range 206` + stream + IPC) |
| `smoke-linux-cef` | `ubuntu-24.04` (`xvfb-run` + CEF cache) | `cef` (Chromium 156) | Real Chromium Views window (`Range 206` + stream + IPC) |
| `smoke-windows-webview` | `windows-latest` | `webview` (WebView2) | Real WebView2 window (`Range 206` + stream + IPC) |
| `smoke-windows-cef` | `windows-latest` (CEF cache) | `cef` (Chromium 156) | Real Windows Chromium CEF window (`Range 206` + stream + IPC) |
| `smoke-macos-webview` | `macos-latest` | `webview` (WKWebView) | Real WKWebView window (`Range 206` + stream + IPC) |
| `smoke-macos-cef` | `macos-latest` (CEF cache) | `cef` (Chromium 156) | Staged dev `.app` + packaged release `.app` (without `CEF_PATH`) |
