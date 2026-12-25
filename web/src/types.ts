export interface GateSummary {
  passed: number;
  warned: number;
  failed: number;
}

export interface BranchInfo {
  name: string;
  target: string;
  is_current: boolean;
}

export interface SnapshotLogEntry {
  matched_paths?: string[];
  rewrites?: { original: string; validation_required: boolean; operation: string }[];
  id: string;
  parents: string[];
  timestamp: string;
  author: string;
  actor_type: string;
  message: string;
  tags: string[];
  gate_summary: GateSummary;
  derivation_count: number;
}

export interface SnapshotRecord {
  id: string;
  snapshot: {
    type: string;
    tree: string;
    parents: string[];
    author: string;
    actor_type: string;
    timestamp: string;
    message: string;
    derivations: string[];
    gate_summary: GateSummary;
    tags: string[];
  };
}

export interface RepoStatusPayload {
  repo_root: string;
  status: {
    branch: string | null;
    head_snapshot: string | null;
    staged: Array<{ path: string; op: string; hydration: string }>;
    modified: string[];
    deleted: string[];
    untracked: string[];
    lazy_unhydrated: string[];
    locks: Array<{ path: string; owner: string; branch: string; reason: string }>;
    conflicts: Array<{ path: string; kind: string }>;
  };
  branches: BranchInfo[];
  pipeline: {
    project: { name: string; regulation_profile: string };
    budgets: {
      run_max_atr_units: number;
      agent_max_atr_units: number;
      monthly_atr_cap: number;
    };
    profiles: string[];
    stages: string[];
  } | null;
}

export interface SnapshotsPayload {
  branch: string | null;
  branches: BranchInfo[];
  snapshots: SnapshotLogEntry[];
}

export interface MetricDelta {
  base: number | null;
  head: number | null;
  delta: number | null;
  pct: number | null;
}

export interface ParamDiff {
  key_path: string;
  change: "added" | "removed" | "modified";
  old_value?: unknown;
  new_value?: unknown;
  numeric_delta?: number | null;
  pct_delta?: number | null;
}

export interface MeshGeomDiff {
  encoding_a: string;
  encoding_b: string;
  geometry_identical: boolean;
  triangle_count_a: number;
  triangle_count_b: number;
  added_triangles: number;
  removed_triangles: number;
  cells_total_b: number;
  cells_reused: number;
  cells_decoded_a: number;
  cells_decoded_b: number;
  cell_reuse_ratio: number;
  geom_bytes_reused: number;
  geom_bytes_total_b: number;
  bbox_delta_mm: [number, number, number];
  frontal_area_a_m2: number;
  frontal_area_b_m2: number;
  frontal_area_delta_pct: number | null;
  volume_a_cm3: number;
  volume_b_cm3: number;
  volume_delta_pct: number | null;
  watertight_a: boolean;
  watertight_b: boolean;
  watertight_regression: boolean;
  max_dev_mm: number;
  p95_dev_mm: number;
  mean_dev_mm: number;
  change_bbox_min?: [number, number, number] | null;
  change_bbox_max?: [number, number, number] | null;
  heatmap_samples?: Array<[[number, number, number], number]>;
}

export interface FileDiff {
  patch?: string | null;
  path: string;
  status: string;
  kind: string;
  param_diffs?: ParamDiff[] | null;
  mesh_diff?: MeshGeomDiff | null;
}

export interface GeometryCheckReport {
  regulation_profile: string;
  legality_box_mm: {
    x: [number, number];
    y: [number, number];
    z: [number, number];
  };
  keepout_boxes_mm?: Array<{
    name: string;
    x: [number, number];
    y: [number, number];
    z: [number, number];
  }>;
  violations: string[];
  semantic_meta?: {
    bbox_min_mm: [number, number, number];
    bbox_max_mm: [number, number, number];
    watertight: boolean;
    triangle_count: number;
    frontal_area_m2: number;
  };
}

export interface CircuitDiffRow {
  circuit: string;
  category: string;
  track_length_m: number | null;
  base_lap_time_s: number | null;
  head_lap_time_s: number | null;
  delta_lap_time_s: number | null;
  delta_pct: number | null;
  base_sectors_s: number[];
  head_sectors_s: number[];
  delta_sectors_s: number[];
  base_top_speed_kmh: number | null;
  head_top_speed_kmh: number | null;
  delta_top_speed_kmh: number | null;
  base_max_lat_g: number | null;
  head_max_lat_g: number | null;
}

export interface TraceDiffPoint {
  distance_m: number;
  x_m: number;
  y_m: number;
  base_speed_kmh: number;
  head_speed_kmh: number;
  delta_speed_kmh: number;
  base_time_s: number;
  head_time_s: number;
  delta_time_s: number;
  base_ax_g: number;
  base_ay_g: number;
  head_ax_g: number;
  head_ay_g: number;
  base_downforce_n: number;
  head_downforce_n: number;
}

export interface GateEval {
  name: string;
  stage: string;
  severity: "fail" | "warn";
  expression: string;
  status: "pass" | "warn" | "fail" | "skipped";
  compare_to?: string | null;
  detail: string;
}

export interface EnrichedDiffPayload {
  base_rev: string;
  head_rev: string;
  base_snapshot: SnapshotRecord;
  head_snapshot: SnapshotRecord;
  mesh_paths: string[];
  files: FileDiff[];
  aero_delta?: {
    wing: {
      cl: MetricDelta | null;
      cd: MetricDelta | null;
      l_over_d: MetricDelta | null;
    };
    full_car: {
      cl: MetricDelta | null;
      cd: MetricDelta | null;
      l_over_d: MetricDelta | null;
      front_balance_pct: MetricDelta | null;
      rear_balance_pct: MetricDelta | null;
    };
  } | null;
  geometry_check?: {
    base: GeometryCheckReport | null;
    head: GeometryCheckReport | null;
  } | null;
  weighted_lap_time_s?: MetricDelta | null;
  circuits?: CircuitDiffRow[];
  traces?: Record<string, TraceDiffPoint[]>;
  gates: GateEval[];
  gate_summary: GateSummary;
}

export interface PreviewMeshData {
  original_triangle_count: number;
  preview_triangle_count: number;
  vertex_count: number;
  decimated: boolean;
  bbox_min: [number, number, number];
  bbox_max: [number, number, number];
  positions: number[] | Float32Array;
  indices: number[] | Uint32Array;
  normals: number[] | Float32Array;
  vertex_colors?: number[] | Float32Array | null;
}

export interface SurfaceFieldScalar {
  label: string;
  unit: string;
  min: number | null;
  max: number | null;
  values: (number | null)[];
}

export interface SurfaceFieldMesh {
  name: string;
  vertex_count: number;
  triangle_count: number;
  positions: number[];
  indices: number[];
  bbox_min: [number, number, number];
  bbox_max: [number, number, number];
  fields: Record<string, SurfaceFieldScalar>;
}

export interface SurfaceFieldBundle {
  format: string;
  units: string;
  freestream_ms?: number;
  air_density_kg_m3?: number;
  surface: SurfaceFieldMesh | null;
  slices: SurfaceFieldMesh[];
  dry_run?: boolean;
}

export interface ResidualSample {
  iteration: number;
  p?: number;
  Ux?: number;
  Uy?: number;
  Uz?: number;
  k?: number;
  omega?: number;
  [key: string]: number | undefined;
}

export interface ForceSample {
  iteration: number;
  cl: number;
  cd: number;
  cm_pitch?: number;
  l_over_d: number;
}

export interface DagNode {
  id: string;
  rank: number;
  worker: string;
  derivation_id: string | null;
  derivation_key: string | null;
  profile: string | null;
  solver: { name: string; version: string; digest: string } | null;
  inputs: Record<string, string>;
  input_artifacts: Record<string, string>;
  outputs: Record<string, string>;
  output_artifacts: Record<string, string>;
  metrics: Record<string, unknown>;
  compute: {
    wall_seconds?: number;
    cpu_core_hours?: number;
    mesh_cells?: number;
    atr_units?: number;
  };
  actor: { type: string; id: string } | null;
  created_at: string | null;
}

export interface DagEdge {
  from: string;
  to: string;
  label: string;
}

export interface DagPayload {
  rev: string;
  snapshot: SnapshotRecord;
  project: { name: string; regulation_profile: string } | null;
  nodes: DagNode[];
  edges: DagEdge[];
}

export interface AuditEntry {
  derivation_id: string;
  derivation_key: string | null;
  stage: string;
  profile: string | null;
  solver: string | null;
  solver_version: string | null;
  actor_type: string;
  actor_id: string;
  atr_units: number;
  wall_seconds: number;
  mesh_cells: number;
  created_at: string | null;
}

export interface AuditPayload {
  budgets: {
    run_max_atr_units: number;
    agent_max_atr_units: number;
    monthly_atr_cap: number;
  };
  total_derivations: number;
  total_atr_units: number;
  total_wall_seconds: number;
  monthly_utilization_pct: number;
  by_actor: Record<
    string,
    { count: number; atr_units: number; wall_seconds: number }
  >;
  entries: AuditEntry[];
}

export interface StaticDemoBundle {
  mode: "static_demo";
  generated_at: string;
  default_base: string;
  default_head: string;
  status: RepoStatusPayload;
  snapshots: SnapshotsPayload;
  diff: EnrichedDiffPayload;
  meshes: Record<string, { base?: PreviewMeshData; head?: PreviewMeshData }>;
  dag: DagPayload;
  audit: AuditPayload;
  report_markdown: string;
  report_fsae_design?: string;
}
