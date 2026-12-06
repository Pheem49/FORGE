import { getBridge } from "./index.js";

export type CloseBehavior = "close" | "hide" | "emit";
export type Theme = "light" | "dark";
export type ThemePreference = "system" | "light" | "dark";

export interface MenuItem {
  id?: string;
  label?: string;
  accelerator?: string;
  separator?: boolean;
  enabled?: boolean;
}

export interface ContextMenuPosition {
  x?: number;
  y?: number;
}

export interface WindowCreateOptions {
  label: string;
  url?: string;
  title?: string;
  width?: number;
  height?: number;
  min_width?: number;
  min_height?: number;
  x?: number;
  y?: number;
  resizable?: boolean;
  decorations?: boolean;
  visible?: boolean;
  always_on_top?: boolean;
  on_close?: CloseBehavior;
  theme?: ThemePreference;
  devtools?: boolean;
  remember_state?: boolean;
}

export interface CurrentWindow {
  readonly label: string;
  close(): Promise<void>;
  destroy(): Promise<void>;
  minimize(minimized?: boolean): Promise<void>;
  maximize(maximized?: boolean): Promise<void>;
  toggleFullscreen(fullscreen?: boolean): Promise<void>;
  setAlwaysOnTop(alwaysOnTop?: boolean): Promise<void>;
  setOnClose(onClose: CloseBehavior): Promise<void>;
  setTitle(title: string): Promise<void>;
  theme(): Promise<Theme>;
  setTheme(theme?: ThemePreference | null): Promise<void>;
  showContextMenu(items: MenuItem[], pos?: ContextMenuPosition): Promise<void>;
  show(): Promise<void>;
  hide(): Promise<void>;
  focus(): Promise<void>;
  startDragging(): Promise<void>;
}

/** Returns the typed controller for the current FORGE window. */
export function getCurrentWindow(): CurrentWindow {
  const win = getBridge().window;
  return {
    get label() {
      return win.label;
    },
    close: () => win.close(),
    destroy: () => win.destroy(),
    minimize: (minimized) => win.minimize(minimized),
    maximize: (maximized) => win.maximize(maximized),
    toggleFullscreen: (fullscreen) => win.toggleFullscreen(fullscreen),
    setAlwaysOnTop: (alwaysOnTop) => win.setAlwaysOnTop(alwaysOnTop),
    setOnClose: (onClose) => win.setOnClose(onClose),
    setTitle: (title) => win.setTitle(title),
    theme: () => win.theme(),
    setTheme: (theme) => win.setTheme(theme),
    showContextMenu: (items, pos) => win.showContextMenu(items, pos),
    show: () => win.show(),
    hide: () => win.hide(),
    focus: () => win.focus(),
    startDragging: () => win.startDragging()
  };
}

/** Opens a new application window dynamically. */
export function createWindow(opts: WindowCreateOptions): Promise<{ label: string }> {
  return getBridge().window.create(opts as unknown as Record<string, unknown>);
}

/** Returns the sorted list of currently open window labels. */
export function listWindows(): Promise<string[]> {
  return getBridge().window.list();
}
