export type ThemeId = "obsidian" | "daylight";

export interface ThemeSpec {
  id: ThemeId;
  label: string;
  swatch: string;
  isLight: boolean;
  three: {
    clearHex: number;
    hemiSky: number;
    hemiGround: number;
    hemiIntensity: number;
    keyIntensity: number;
    fillIntensity: number;
    gridCenter: number;
    gridLines: number;
    baseWire: number;
    baseWireOpacity: number;
    headWire: number;
    headNeutral: number;
    unchangedRgb: [number, number, number];
    legalityOk: number;
    probeColor: number;
  };
}

export const THEMES: Record<ThemeId, ThemeSpec> = {
  obsidian: {
    id: "obsidian",
    label: "Obsidian",
    swatch: "#18181b",
    isLight: false,
    three: {
      clearHex: 0x0b0c0f,
      hemiSky: 0xf4f4f5,
      hemiGround: 0x18181b,
      hemiIntensity: 0.92,
      keyIntensity: 1.45,
      fillIntensity: 0.65,
      gridCenter: 0x2c2d34,
      gridLines: 0x191a1f,
      baseWire: 0xa1a1aa,
      baseWireOpacity: 0.28,
      headWire: 0xe4e4e7,
      headNeutral: 0xd4d4d8,
      unchangedRgb: [0.27, 0.3, 0.36],
      legalityOk: 0x52525b,
      probeColor: 0xf4f4f5,
    },
  },
  daylight: {
    id: "daylight",
    label: "Light",
    swatch: "#f5f5f4",
    isLight: true,
    three: {
      clearHex: 0xebedf0,
      hemiSky: 0xffffff,
      hemiGround: 0xd4d4d8,
      hemiIntensity: 1.25,
      keyIntensity: 1.3,
      fillIntensity: 0.72,
      gridCenter: 0xb8bec8,
      gridLines: 0xd5d9e0,
      baseWire: 0x52525b,
      baseWireOpacity: 0.34,
      headWire: 0x18181b,
      headNeutral: 0x64748b,
      unchangedRgb: [0.56, 0.6, 0.66],
      legalityOk: 0x71717a,
      probeColor: 0x18181b,
    },
  },
};

export const THEME_LIST = Object.values(THEMES);

const STORAGE_KEY = "talosci-theme";

export function loadSavedTheme(): ThemeId {
  try {
    if (window.localStorage.getItem(STORAGE_KEY) === "daylight") return "daylight";
  } catch {
    // ignore
  }
  return "obsidian";
}

export function saveTheme(id: ThemeId): void {
  try {
    window.localStorage.setItem(STORAGE_KEY, id);
  } catch {
    // ignore
  }
}
