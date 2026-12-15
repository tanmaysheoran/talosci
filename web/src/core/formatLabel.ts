/**
 * Human-readable engineering label formatters for identifiers, dot-paths,
 * pipeline stages, gates, and circuit names. Raw keys stay accessible via
 * `title` tooltips and search filtering.
 */

const EXACT_LABELS: Record<string, string> = {
  // Gates
  geometry_watertight: "Watertight geometry",
  legality_box_compliant: "Legality box compliance",
  solver_converged: "Solver convergence",
  aero_balance_window: "Aero balance window",
  lap_time_regression: "Lap time regression",
  downforce_target: "Downforce target",
  drag_budget: "Drag budget",

  // Aero & CFD
  cd: "Drag coefficient (CD)",
  cl: "Lift coefficient (CL)",
  cm: "Pitching moment (CM)",
  cm_pitch: "Pitching moment (CM)",
  cp: "Pressure coefficient (Cp)",
  l_over_d: "Efficiency (L/D)",
  cd_grid: "Drag map (CD grid)",
  cl_grid: "Lift map (CL grid)",
  cm_grid: "Moment map (CM grid)",
  front_balance_grid: "Front balance map",
  rear_balance_grid: "Rear balance map",
  front_balance_pct: "Front balance (%)",
  rear_balance_pct: "Rear balance (%)",
  aoa_deg: "Angle of attack (°)",
  slot_gap_mm: "Slot gap (mm)",
  slot_overlap_mm: "Slot overlap (mm)",
  chord_mm: "Chord (mm)",
  span_mm: "Span (mm)",
  ride_height_mm: "Ride height (mm)",
  ride_heights_mm: "Ride heights (mm)",
  yaw_deg: "Yaw angle (°)",
  yaw_angle_deg: "Yaw angle (°)",
  yaw_angles_deg: "Yaw angles (°)",
  points: "Aero sweep points",
  grid_source: "Grid source",
  drag_n: "Drag (N)",
  downforce_n: "Downforce (N)",
  drag_n_at_v: "Drag at ref speed (N)",
  downforce_n_at_v: "Downforce at ref speed (N)",
  semantic_meta: "Geometry metadata",
  freestream_ms: "Freestream speed (m/s)",
  air_density_kg_m3: "Air density (kg/m³)",
  residual_p_final: "Final pressure residual",
  residual_ux_final: "Final Ux residual",
  residual_uy_final: "Final Uy residual",
  residual_uz_final: "Final Uz residual",
  converged: "Solver converged",

  // Geometry
  watertight: "Watertight manifold",
  legality_violations: "Legality violations",
  surface_area_mm2: "Surface area (mm²)",
  frontal_area_m2: "Frontal area (m²)",
  volume_cm3: "Volume (cm³)",
  triangle_count: "Triangle count",
  vertex_count: "Vertex count",
  max_dev_mm: "Max deviation (mm)",
  p95_dev_mm: "95th percentile deviation (mm)",
  mean_dev_mm: "Mean deviation (mm)",
  bbox_min_mm: "Bounding box min (mm)",
  bbox_max_mm: "Bounding box max (mm)",
  bbox_delta_mm: "Bounding box delta (mm)",

  // Lap simulation & circuits
  weighted_lap_time_s: "Weighted lap time (s)",
  lap_time_s: "Lap time (s)",
  sector_times_s: "Sector times (s)",
  top_speed_kmh: "Top speed (km/h)",
  top_speed_ms: "Top speed (m/s)",
  avg_speed_kmh: "Average speed (km/h)",
  avg_speed_ms: "Average speed (m/s)",
  min_speed_kmh: "Minimum speed (km/h)",
  min_speed_ms: "Minimum speed (m/s)",
  max_lat_g: "Peak lateral (g)",
  max_brake_g: "Peak braking (g)",
  max_accel_g: "Peak acceleration (g)",
  track_length_m: "Track length (m)",

  // Pipeline & compute
  wall_seconds: "Wall time (s)",
  cpu_core_hours: "CPU core-hours",
  atr_units: "ATR units",
  mesh_cells: "Mesh cells",
  aero_map: "Aero map",
  aero_polar: "Aero polar",
  lap_sim: "Lap simulation",
  lap_results: "Lap results",
  lap_traces: "Lap traces",
  geometry_check: "Geometry check",
  surface_field: "3D surface field",
  rear_wing_stl: "Rear wing STL",
  rear_wing: "Rear wing",
  front_wing: "Front wing",
  mainplane: "Mainplane",
  endplate: "Endplate",
};

const COMPACT_LABELS: Record<string, string> = {
  cd: "CD",
  cl: "CL",
  cm: "CM",
  cm_pitch: "CM",
  l_over_d: "L/D",
  cd_grid: "CD grid",
  cl_grid: "CL grid",
  cm_grid: "CM grid",
  front_balance_grid: "Front balance grid",
  front_balance_pct: "Front balance (%)",
  rear_balance_pct: "Rear balance (%)",
  aoa_deg: "AoA (°)",
  slot_gap_mm: "Slot gap (mm)",
  ride_height_mm: "Ride height (mm)",
  yaw_deg: "Yaw (°)",
  yaw_angle_deg: "Yaw (°)",
  weighted_lap_time_s: "Weighted lap (s)",
  lap_time_s: "Lap time (s)",
  top_speed_kmh: "Top speed (km/h)",
  max_lat_g: "Peak lat (g)",
  max_brake_g: "Peak brake (g)",
  max_accel_g: "Peak accel (g)",
  surface_area_mm2: "Surface area (mm²)",
  frontal_area_m2: "Frontal area (m²)",
  drag_n: "Drag (N)",
  downforce_n: "Downforce (N)",
  drag_n_at_v: "Drag at Vref (N)",
  downforce_n_at_v: "Downforce at Vref (N)",
};

const UNIT_SUFFIXES: Array<[string, string]> = [
  ["_kg_m3", "kg/m³"],
  ["_mm2", "mm²"],
  ["_cm3", "cm³"],
  ["_m2", "m²"],
  ["_m3", "m³"],
  ["_kmh", "km/h"],
  ["_deg", "°"],
  ["_pct", "%"],
  ["_rad", "rad"],
  ["_mm", "mm"],
  ["_cm", "cm"],
  ["_ms", "m/s"],
  ["_kg", "kg"],
  ["_pa", "Pa"],
  ["_hz", "Hz"],
  ["_rpm", "RPM"],
  ["_au", "AU"],
  ["_s", "s"],
  ["_m", "m"],
  ["_g", "g"],
  ["_n", "N"],
];

const ACRONYMS: Record<string, string> = {
  cd: "CD",
  cl: "CL",
  cm: "CM",
  cp: "Cp",
  aoa: "AoA",
  cfd: "CFD",
  stl: "STL",
  step: "STEP",
  cad: "CAD",
  atr: "ATR",
  fsae: "FSAE",
  fia: "FIA",
  f1: "F1",
  gt3: "GT3",
  lmp: "LMP",
  vlm: "VLM",
  qss: "QSS",
  rk2: "RK2",
  rpm: "RPM",
  cg: "CG",
  cop: "CoP",
  ux: "Ux",
  uy: "Uy",
  uz: "Uz",
  id: "ID",
  p95: "p95",
  au: "AU",
  ci: "CI",
  pr: "PR",
  v1: "v1",
  v2: "v2",
  x: "X",
  y: "Y",
  z: "Z",
};

const PROFILE_LABELS: Record<string, string> = {
  "f1-2026": "F1 2026",
  f1_2026: "F1 2026",
  "fsae-2026": "FSAE 2026",
  fsae_2026: "FSAE 2026",
  "gt3-2026": "GT3 2026",
  gt3_2026: "GT3 2026",
  "mesh-cells-v1": "Mesh Cells v1",
  talos_mesh_v1: "Talos Mesh v1",
  cfd_single_point: "Single-point CFD",
  neuralfoil_vlm: "NeuralFoil VLM",
};

function formatToken(token: string, isFirst: boolean): string {
  const lower = token.toLowerCase();
  if (lower in ACRONYMS) return ACRONYMS[lower];
  if (/^\d+$/.test(token)) return token;
  if (isFirst) {
    return lower.charAt(0).toUpperCase() + lower.slice(1);
  }
  return lower;
}

/**
 * Convert a single snake_case, kebab-case, or camelCase identifier into a
 * clean human-readable engineering label with units formatted in parentheses.
 */
export function humanizeIdentifier(raw: string, options?: { compact?: boolean }): string {
  const trimmed = raw.trim();
  if (!trimmed) return "";
  if (trimmed === "$" || trimmed === "(root)") return "Root";

  const lower = trimmed.toLowerCase();
  if (options?.compact && lower in COMPACT_LABELS) return COMPACT_LABELS[lower];
  if (lower in EXACT_LABELS) return EXACT_LABELS[lower];
  if (lower in PROFILE_LABELS) return PROFILE_LABELS[lower];

  let stem = trimmed;
  let unit = "";
  for (const [suffix, display] of UNIT_SUFFIXES) {
    if (lower.endsWith(suffix) && stem.length > suffix.length) {
      stem = stem.slice(0, stem.length - suffix.length);
      unit = display;
      break;
    }
  }

  const splitCamel = stem.replace(/([a-z0-9])([A-Z])/g, "$1 $2");
  const tokens = splitCamel.split(/[_\-\s]+/).filter(Boolean);
  if (tokens.length === 0) return trimmed;

  const phrase = tokens.map((tok, idx) => formatToken(tok, idx === 0)).join(" ");
  return unit ? `${phrase} (${unit})` : phrase;
}

/**
 * Format a dot-separated parameter path (e.g. `flap.aoa_deg` or
 * `circuits.monaco.lap_time_s`) into human-readable breadcrumb segments.
 */
export function humanizeKeyPath(keyPath: string, options?: { compact?: boolean }): string {
  const trimmed = keyPath.trim();
  if (!trimmed || trimmed === "$" || trimmed === "(root)") return "Root";
  if (!trimmed.includes(".")) {
    return humanizeIdentifier(trimmed, options);
  }
  const parts = trimmed.split(".").filter(Boolean);
  return parts
    .map((part, idx) => {
      const isLast = idx === parts.length - 1;
      return humanizeIdentifier(part, { compact: options?.compact && isLast });
    })
    .join(" · ");
}

/**
 * Format a gate's enforcement severity so it never reads as "fail" under a passing gate.
 */
export function humanizeGateSeverity(severity?: string | null): string {
  if (!severity) return "";
  const lower = severity.toLowerCase();
  if (lower === "fail" || lower === "error" || lower === "blocking") return "Blocking";
  if (lower === "warn" || lower === "warning" || lower === "advisory") return "Advisory";
  return humanizeIdentifier(severity);
}

/**
 * Humanize gate evaluation status badge text.
 */
export function humanizeGateStatus(status: string): string {
  switch (status.toLowerCase()) {
    case "pass":
      return "Passed";
    case "warn":
      return "Warning";
    case "fail":
      return "Failed";
    case "skipped":
      return "Skipped";
    case "none":
      return "No results";
    default:
      return humanizeIdentifier(status);
  }
}

/**
 * Cleanly capitalize a gate evaluation detail message and format inline
 * `delta.<metric>=<value>` fragments into readable labels.
 */
export function humanizeSentence(text: string): string {
  const trimmed = text.trim();
  if (!trimmed) return "";
  const formatted = trimmed.replace(
    /\bdelta\.([a-zA-Z0-9_]+)=([+-]?\d+(?:\.\d+)?)/g,
    (_match, key: string, val: string) => `${humanizeIdentifier(key, { compact: true })} ${val}`,
  );
  return formatted.charAt(0).toUpperCase() + formatted.slice(1);
}

/**
 * Short source tag for disambiguating identically named parameters from different files.
 */
export function humanizeFileTag(filePath: string): string {
  const base = (filePath.split("/").pop() ?? filePath).replace(/\.[^.]+$/, "");
  const lower = base.toLowerCase();
  if (lower === "aero_map") return "Full car";
  if (lower === "aero_polar") return "Wing polar";
  if (lower === "geometry_check") return "Geometry";
  if (lower === "lap_results") return "Lap sim";
  return humanizeIdentifier(base);
}

/**
 * Format a circuit or track name (title-cased with motorsport acronyms preserved).
 */
export function humanizeCircuit(name: string): string {
  const trimmed = name.trim();
  if (!trimmed) return "";
  const tokens = trimmed.split(/[_\-\s]+/).filter(Boolean);
  return tokens
    .map((tok) => {
      const lower = tok.toLowerCase();
      if (lower in ACRONYMS) return ACRONYMS[lower];
      return lower.charAt(0).toUpperCase() + lower.slice(1);
    })
    .join(" ");
}

/**
 * Format a stage name (`aero_map` -> `Aero map`, `lap_sim` -> `Lap simulation`).
 */
export function humanizeStage(stage: string): string {
  return humanizeIdentifier(stage);
}

/**
 * Format a regulation profile or storage codec (`fsae-2026` -> `FSAE 2026`).
 */
export function humanizeProfile(profile: string): string {
  const lower = profile.trim().toLowerCase();
  if (lower in PROFILE_LABELS) return PROFILE_LABELS[lower];
  return humanizeIdentifier(profile);
}
