# Desktop Polish: Dark/Light Theme, Native Context Menus & Screen API

FORGE `v0.7` adds built-in desktop UX primitives with parity across **System WebView (`webview`)**, **Chromium (`cef`)**, and **`HeadlessApp`**.

---

## 1. Dark / Light Theme

### Declarative Configuration (`forge.toml`)

```toml
[window]
theme = "system" # "system" | "light" | "dark"
```

### Frontend & Rust API

```ts
const current = await window.forge.window.theme(); // "light" | "dark"
await window.forge.window.setTheme("dark");        // override ("light" | "dark" | null for OS default)

const unlisten = window.forge.listen("window:theme-changed", ({ label, theme }) => {
  document.documentElement.dataset.theme = theme;
});
```

In Rust, call `window.theme()` and `window.set_theme(Some(Theme::Dark))` on [`WindowHandle`](file:///home/pheem49/vscode/Project/FORGE/crates/forge/src/runtime/windows.rs). In tests, simulate OS theme switches with `app.simulate_theme_changed("main", Theme::Dark)`.

---

## 2. Native Context Menus

Display native right-click popup menus using FORGE's existing `MenuItemConfig` items (rendered via `muda::ContextMenu` on `webview` and CEF Views `Window::show_menu` on `cef`):

```ts
window.addEventListener("contextmenu", async (ev) => {
  ev.preventDefault();
  await window.forge.window.showContextMenu(
    [
      { id: "copy", label: "Copy" },
      { separator: true },
      { id: "forge.quit", label: "Quit" },
    ],
    { x: Math.round(ev.clientX), y: Math.round(ev.clientY) }
  );
});

window.forge.listen("context-menu:click", ({ id }) => {
  console.log("Context menu clicked:", id);
});
```

Built-in `forge.*` actions (`forge.quit`, `forge.show-main`, `forge.hide-main`, `forge.fullscreen`) work inside context menus just like native menu bars and tray menus.

---

## 3. Screen / Display API

Query connected monitors, positions, resolutions, and HiDPI scale factors (gated by `screen.*` in `[permissions]`):

```ts
const displays = await window.forge.screen.displays();
const primary = await window.forge.screen.primary();
// DisplayInfo: { name?: string | null, x, y, width, height, scale_factor, is_primary }
```

In Rust, call `app_handle.displays()` or `app_handle.primary_display()`. In headless tests, configure mock multi-monitor setups via `app.set_displays(...)`.
