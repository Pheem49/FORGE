import { getBridge } from "./index.js";

export interface DisplayInfo {
  name?: string | null;
  x: number;
  y: number;
  width: number;
  height: number;
  scale_factor: number;
  is_primary: boolean;
}

/** Returns metadata for all connected physical displays. */
export function displays(): Promise<DisplayInfo[]> {
  return getBridge().screen.displays() as Promise<DisplayInfo[]>;
}

/** Returns metadata for the primary display, if available. */
export function primary(): Promise<DisplayInfo | null> {
  return getBridge().screen.primary() as Promise<DisplayInfo | null>;
}
