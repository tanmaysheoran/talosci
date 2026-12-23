export type MeshPreviewSide = "base" | "ours" | "theirs" | "result";

export interface MeshMergePermissions {
  can_write: boolean;
  can_approve: boolean;
  can_abort: boolean;
}

export interface MeshEditCounts {
  unchanged: number;
  ours_only: number;
  theirs_only: number;
  identical: number;
  divergent: number;
}

export interface MeshGroupSummary {
  path: string;
  comparison_generation: number;
  origin: string;
  change_kinds: [string, string];
  identity: string;
  outcome: string;
  reason_codes: string[];
  candidate_id?: string | null;
  draft_id?: string | null;
  approved: boolean;
  counts: MeshEditCounts;
  region_count: number;
  validation: {
    mandatory?: string;
    report_digest?: string;
    quality?: {
      status?: string;
      max_non_orthogonality_deg?: number;
      max_skewness?: number;
    };
  };
  stale_inputs?: string[];
  recipe_profile?: string | null;
  next_actions: string[];
}

export interface MeshMergeReport {
  operation_id: string;
  kind: string;
  generation: number;
  phase: string;
  base: string | null;
  ours: string | null;
  theirs: string | null;
  target_ref: string | null;
  source_ref: string | null;
  policy_digest: string;
  groups: MeshGroupSummary[];
}

export interface PendingMergeState {
  schema_version?: number;
  status: string;
  pending?: boolean;
  published_snapshot?: string | null;
  branch?: string;
  parent?: string;
  source?: string;
  source_branch?: string;
  strategy?: string;
  actor?: string;
  pr_number?: number | null;
  operation_id?: string | null;
  generation?: number;
  conflicts: { path: string; kind: string; text?: string }[];
  mesh_merge?: MeshMergeReport | null;
  permissions?: MeshMergePermissions;
}

export interface MeshMergeRegion {
  region_id: string;
  severity: "conflict" | "interacting_review" | "independent_ours" | "independent_theirs" | "agreed" | string;
  causes: string[];
  ours_points: number[];
  theirs_points: number[];
  divergent_points: number[];
  agreed_points: number[];
  affected_cells: number[];
  affected_patches: string[];
  bounds: [[number, number, number], [number, number, number]];
  resolution?: string | null;
}

export interface MeshRegionsPage {
  operation_id: string;
  generation: number;
  group_key: string;
  candidate_or_draft_id: string | null;
  total: number;
  next_cursor: number | null;
  regions: MeshMergeRegion[];
}

export interface MeshMergePreviewPayload {
  group_key: string;
  side: MeshPreviewSide | string;
  candidate_id: string | null;
  positions: number[];
  indices: number[];
  face_source_ids: number[];
  face_region_indices: number[];
  region_sources?: number[];
  exact_face_count: number;
  displayed_face_count: number;
  exact_triangle_count: number;
  displayed_triangle_count: number;
  truncated: boolean;
  bounds: [[number, number, number], [number, number, number]];
}

const SEVERITY_ORDER: Record<string, number> = {
  conflict: 0,
  interacting_review: 1,
  independent_ours: 2,
  independent_theirs: 3,
  agreed: 4,
};

export function sortRegionsBySeverity(regions: MeshMergeRegion[]): MeshMergeRegion[] {
  return [...regions].sort((a, b) => {
    const rankA = SEVERITY_ORDER[a.severity] ?? 99;
    const rankB = SEVERITY_ORDER[b.severity] ?? 99;
    if (rankA !== rankB) return rankA - rankB;
    return a.region_id.localeCompare(b.region_id);
  });
}

export function validationBadgeClass(mandatory: string | undefined): string {
  if (mandatory === "pass") return "mesh-badge-pass";
  if (mandatory === "fail") return "mesh-badge-fail";
  return "mesh-badge-warn";
}

export function sourceColorRgb(sourceId: number): [number, number, number] {
  if (sourceId === 1) return [0.145, 0.388, 0.922];
  if (sourceId === 2) return [0.086, 0.639, 0.29];
  if (sourceId === 3) return [0.863, 0.149, 0.149];
  return [0.58, 0.639, 0.722];
}
