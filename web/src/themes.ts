export type ThemeId = "obsidian" | "daylight" | "pitwall" | "blueprint";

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
    label: "Daylight CAD",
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
  pitwall: {
    id: "pitwall",
    label: "Carbon Pitwall",
    swatch: "#f97316",
    isLight: false,
    three: {
      clearHex: 0x090a0c,
      hemiSky: 0xfafaf9,
      hemiGround: 0x1c1917,
      hemiIntensity: 0.88,
      keyIntensity: 1.5,
      fillIntensity: 0.6,
      gridCenter: 0x2e2a27,
      gridLines: 0x1a1816,
      baseWire: 0xa8a29e,
      baseWireOpacity: 0.28,
      headWire: 0xf5f5f4,
      headNeutral: 0xd6d3d1,
      unchangedRgb: [0.28, 0.29, 0.32],
      legalityOk: 0x57534e,
      probeColor: 0xf97316,
    },
  },
  blueprint: {
    id: "blueprint",
    label: "Blueprint Slate",
    swatch: "#1e3a5f",
    isLight: false,
    three: {
      clearHex: 0x0e1520,
      hemiSky: 0xe2ecfb,
      hemiGround: 0x162030,
      hemiIntensity: 0.95,
      keyIntensity: 1.4,
      fillIntensity: 0.72,
      gridCenter: 0x263852,
      gridLines: 0x172335,
      baseWire: 0x94a3b8,
      baseWireOpacity: 0.3,
      headWire: 0xe2e8f0,
      headNeutral: 0xcbd5e1,
      unchangedRgb: [0.3, 0.37, 0.48],
      legalityOk: 0x476282,
      probeColor: 0x60a5fa,
    },
  },
};

export const THEME_LIST: ThemeSpec[] = [
  THEMES.obsidian,
  THEMES.daylight,
  THEMES.pitwall,
  THEMES.blueprint,
];

const STORAGE_KEY = "talosci-theme";

export function loadSavedTheme(): ThemeId {
  try {
    const v = window.localStorage.getItem(STORAGE_KEY) as ThemeId | null;
    if (v && v in THEMES) return v;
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
