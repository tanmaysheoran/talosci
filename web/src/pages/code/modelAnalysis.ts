import type { GeometryCheckReport, PreviewMeshData } from "../../types";
export interface CadPartSummary {
  id: string;
  name: string;
  stl_file: string;
  triangle_count: number;
  vertex_count: number;
  watertight: boolean;
  bbox_min_mm: [number, number, number];
  bbox_max_mm: [number, number, number];
  surface_area_mm2: number;
}

export interface ModelAnalysis {
  rev: string;
  path: string;
  artifact_id: string;
  cad_format?: "stl" | "step" | "iges";
  tessellation_quality?: "draft" | "standard" | "fine" | null;
  parts?: CadPartSummary[] | null;
  missing_reason:
    | "ascii_stl"
    | "too_large"
    | "unsupported_format"
    | "step_backend_missing"
    | "step_tessellation_failed"
    | null;
  mesh: {
    triangle_count: number;
    vertex_count: number;
    watertight: boolean;
    bbox_min_mm: [number, number, number];
    bbox_max_mm: [number, number, number];
    surface_area_mm2: number;
    volume_cm3: number;
    frontal_area_m2: number;
    degenerate_count: number;
    duplicate_count: number;
    non_finite_count: number;
  } | null;
  dimensions: {
    chord_mm: number;
    span_mm: number;
    height_mm: number;
  } | null;
  storage: {
    size_bytes: number;
    content_hash: string | null;
    encoding: string | null;
    fallback_reason: string | null;
    compression_ratio: number | null;
  };
  unit_hint: "meters" | "inches" | null;
  regulation_profile: string;
  legality: {
    known: boolean;
    regulation_profile: string;
    legality_box_mm: {
      x: [number, number];
      y: [number, number];
      z: [number, number];
    } | null;
    keepout_boxes_mm?: Array<{
      name: string;
      x: [number, number];
      y: [number, number];
      z: [number, number];
    }>;
    margins_mm: Record<"x" | "y" | "z", { min_margin_mm: number; max_margin_mm: number }> | null;
    violations: string[];
    compliant: boolean | null;
  } | null;
  cfd?: {
    ready: boolean;
    blockers: string[];
    warnings: string[];
  };
}

