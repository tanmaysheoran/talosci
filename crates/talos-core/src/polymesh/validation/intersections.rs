//! Broad-phase spatial grid and narrow-phase SAT intersection and containment tests for convex cells.

use std::collections::{BTreeSet, HashMap, HashSet};

use crate::polymesh::validation::geometry::{cross, dot, norm, sub};
use crate::polymesh::validation::{CheckRecord, CheckStatus, ValidationWitness};
use crate::polymesh::view::SemanticMeshView;

const MAX_BUCKET_CELLS: usize = 256;
const MAX_CELL_BUCKETS: usize = 512;

struct CellHull {
    vertex_ids: BTreeSet<u32>,
    points: Vec<[f64; 3]>,
    normals: Vec<[f64; 3]>,
    edges: Vec<[f64; 3]>,
    min: [f64; 3],
    max: [f64; 3],
}

fn build_cell_hull(view: &SemanticMeshView, faces: &[u32], cell: u32) -> CellHull {
    let mut vertex_ids = BTreeSet::new();
    let mut normals = Vec::new();
    let mut edges = Vec::new();
    let mut seen_edges = BTreeSet::new();

    for &f_u32 in faces {
        let f = f_u32 as usize;
        let mut loop_v = view.faces.face_vertices(f);
        if view.incidence.owner(f) != cell {
            loop_v.reverse();
        }
        for &v in &loop_v {
            vertex_ids.insert(v);
        }
        let p0 = view.points.point(loop_v[0] as usize);
        let p1 = view.points.point(loop_v[1] as usize);
        let p2 = view.points.point(loop_v[2] as usize);
        let c = cross(sub(p1, p0), sub(p2, p0));
        let cn = norm(c);
        if cn > 1e-18 {
            normals.push([c[0] / cn, c[1] / cn, c[2] / cn]);
        }
        for k in 0..loop_v.len() {
            let u = loop_v[k];
            let v = loop_v[(k + 1) % loop_v.len()];
            let canon = if u < v { (u, v) } else { (v, u) };
            if seen_edges.insert(canon) {
                let d = sub(
                    view.points.point(canon.1 as usize),
                    view.points.point(canon.0 as usize),
                );
                let dn = norm(d);
                if dn > 1e-18 {
                    edges.push([d[0] / dn, d[1] / dn, d[2] / dn]);
                }
            }
        }
    }

    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    let mut points = Vec::with_capacity(vertex_ids.len());
    for &v in &vertex_ids {
        let p = view.points.point(v as usize);
        for axis in 0..3 {
            min[axis] = min[axis].min(p[axis]);
            max[axis] = max[axis].max(p[axis]);
        }
        points.push(p);
    }

    CellHull {
        vertex_ids,
        points,
        normals,
        edges,
        min,
        max,
    }
}

fn aabb_overlaps(a: &CellHull, b: &CellHull, eps: f64) -> bool {
    a.min[0] <= b.max[0] + eps
        && b.min[0] <= a.max[0] + eps
        && a.min[1] <= b.max[1] + eps
        && b.min[1] <= a.max[1] + eps
        && a.min[2] <= b.max[2] + eps
        && b.min[2] <= a.max[2] + eps
}

fn project(points: &[[f64; 3]], origin: [f64; 3], axis: [f64; 3]) -> (f64, f64) {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for &p in points {
        let v = dot(sub(p, origin), axis);
        if v < lo {
            lo = v;
        }
        if v > hi {
            hi = v;
        }
    }
    (lo, hi)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ContactResult {
    Disjoint,
    BoundaryTouch,
    PositiveOverlap,
}

fn sat_convex_cells(a: &CellHull, b: &CellHull) -> ContactResult {
    let origin = a.points[0];
    let mut min_penetration = f64::INFINITY;
    let mut max_span = 1e-6_f64;

    let mut test_axis = |raw_axis: [f64; 3]| -> Option<bool> {
        let n = norm(raw_axis);
        if n <= 1e-12 {
            return None;
        }
        let u = [raw_axis[0] / n, raw_axis[1] / n, raw_axis[2] / n];
        let (min_a, max_a) = project(&a.points, origin, u);
        let (min_b, max_b) = project(&b.points, origin, u);
        let span = (max_a - min_a).max(max_b - min_b);
        if span > max_span {
            max_span = span;
        }
        let pen = max_a.min(max_b) - min_a.max(min_b);
        if pen < min_penetration {
            min_penetration = pen;
        }
        let sep_eps = 1e-8 * span.max(1e-6);
        Some(pen < -sep_eps)
    };

    for &n in &a.normals {
        if test_axis(n) == Some(true) {
            return ContactResult::Disjoint;
        }
    }
    for &n in &b.normals {
        if test_axis(n) == Some(true) {
            return ContactResult::Disjoint;
        }
    }
    for &ea in &a.edges {
        for &eb in &b.edges {
            if test_axis(cross(ea, eb)) == Some(true) {
                return ContactResult::Disjoint;
            }
        }
    }

    let touch_eps = 1e-8 * max_span;
    if min_penetration > touch_eps {
        ContactResult::PositiveOverlap
    } else if min_penetration >= -touch_eps {
        ContactResult::BoundaryTouch
    } else {
        ContactResult::Disjoint
    }
}

/// Detect spatial cell intersections, containment, and unconnected contacts.
pub(crate) fn check_intersections(
    view: &SemanticMeshView,
    changed_cells: Option<&[u32]>,
) -> (CheckRecord, Vec<ValidationWitness>, Vec<(u32, u32)>) {
    let n_cells = view.incidence.cell_count();
    if n_cells <= 1 {
        return (
            CheckRecord {
                name: "spatial_compatibility".into(),
                version: 1,
                status: CheckStatus::Pass,
                reason_code: None,
                message: "single-cell mesh has no cell-pair intersections".into(),
                entity_ids: Vec::new(),
                metrics: serde_json::json!({ "pairs_tested": 0 }),
            },
            Vec::new(),
            Vec::new(),
        );
    }

    let adj = view.incidence.build_cell_faces();
    let hulls: Vec<CellHull> = (0..n_cells)
        .map(|c| build_cell_hull(view, adj.cell_faces(c), c as u32))
        .collect();

    let mut diags: Vec<f64> = hulls
        .iter()
        .map(|h| norm(sub(h.max, h.min)))
        .filter(|d| d.is_finite() && *d > 0.0)
        .collect();
    diags.sort_by(|a, b| a.total_cmp(b));
    let cell_size = diags.get(diags.len() / 2).copied().unwrap_or(1.0).max(1e-6);
    let global_origin = hulls[0].min;

    let mut grid: HashMap<(i64, i64, i64), Vec<u32>> = HashMap::new();
    let mut cell_keys: Vec<Vec<(i64, i64, i64)>> = Vec::with_capacity(n_cells);
    let mut resource_capped = false;

    for (cid, hull) in hulls.iter().enumerate() {
        let lo = [
            ((hull.min[0] - global_origin[0]) / cell_size).floor() as i64,
            ((hull.min[1] - global_origin[1]) / cell_size).floor() as i64,
            ((hull.min[2] - global_origin[2]) / cell_size).floor() as i64,
        ];
        let hi = [
            ((hull.max[0] - global_origin[0]) / cell_size).floor() as i64,
            ((hull.max[1] - global_origin[1]) / cell_size).floor() as i64,
            ((hull.max[2] - global_origin[2]) / cell_size).floor() as i64,
        ];
        let span_count = (hi[0] - lo[0] + 1)
            .saturating_mul(hi[1] - lo[1] + 1)
            .saturating_mul(hi[2] - lo[2] + 1);
        if span_count as usize > MAX_CELL_BUCKETS {
            resource_capped = true;
            break;
        }
        let mut keys = Vec::with_capacity(span_count as usize);
        for gx in lo[0]..=hi[0] {
            for gy in lo[1]..=hi[1] {
                for gz in lo[2]..=hi[2] {
                    let key = (gx, gy, gz);
                    let bucket = grid.entry(key).or_default();
                    if bucket.len() >= MAX_BUCKET_CELLS {
                        resource_capped = true;
                        break;
                    }
                    bucket.push(cid as u32);
                    keys.push(key);
                }
                if resource_capped {
                    break;
                }
            }
            if resource_capped {
                break;
            }
        }
        cell_keys.push(keys);
        if resource_capped {
            break;
        }
    }

    if resource_capped {
        return (
            CheckRecord {
                name: "spatial_compatibility".into(),
                version: 1,
                status: CheckStatus::Inconclusive,
                reason_code: Some("resource_limit".into()),
                message: "spatial grid bucket cap exceeded on skewed geometry".into(),
                entity_ids: Vec::new(),
                metrics: serde_json::json!({ "cells": n_cells }),
            },
            Vec::new(),
            Vec::new(),
        );
    }

    let query_cells: Vec<u32> = match changed_cells {
        Some(list) if !list.is_empty() => list.to_vec(),
        _ => (0..n_cells as u32).collect(),
    };

    let mut tested: HashSet<(u32, u32)> = HashSet::new();
    let mut intersections = Vec::new();
    let mut witnesses = Vec::new();
    let aabb_eps = 1e-8 * cell_size;

    for &cid in &query_cells {
        let Some(keys) = cell_keys.get(cid as usize) else {
            continue;
        };
        for key in keys {
            if let Some(bucket) = grid.get(key) {
                for &other in bucket {
                    if other == cid {
                        continue;
                    }
                    let pair = if cid < other {
                        (cid, other)
                    } else {
                        (other, cid)
                    };
                    if !tested.insert(pair) {
                        continue;
                    }
                    let ha = &hulls[pair.0 as usize];
                    let hb = &hulls[pair.1 as usize];
                    if !aabb_overlaps(ha, hb, aabb_eps) {
                        continue;
                    }
                    let shared_verts = ha
                        .vertex_ids
                        .iter()
                        .filter(|v| hb.vertex_ids.contains(v))
                        .count();
                    let contact = sat_convex_cells(ha, hb);
                    let invalid = match contact {
                        ContactResult::PositiveOverlap => true,
                        ContactResult::BoundaryTouch => shared_verts == 0,
                        ContactResult::Disjoint => false,
                    };
                    if invalid {
                        intersections.push(pair);
                        if witnesses.len() < 16 {
                            witnesses.push(ValidationWitness {
                                check: "spatial_compatibility".into(),
                                reason_code: "intersection".into(),
                                entity_kind: "cell_pair".into(),
                                entity_ids: vec![pair.0, pair.1],
                                actual: shared_verts as f64,
                                expected: "disjoint or conforming topological contact".into(),
                                message: format!(
                                    "cells {} and {} intersect or collide without legal shared interface",
                                    pair.0, pair.1
                                ),
                            });
                        }
                    }
                }
            }
        }
    }

    intersections.sort_unstable();
    let check = if !intersections.is_empty() {
        let entity_ids: Vec<u32> = intersections
            .iter()
            .flat_map(|&(a, b)| [a, b])
            .take(32)
            .collect();
        CheckRecord {
            name: "spatial_compatibility".into(),
            version: 1,
            status: CheckStatus::Fail,
            reason_code: Some("intersection".into()),
            message: format!(
                "{} intersecting or colliding cell pairs detected",
                intersections.len()
            ),
            entity_ids,
            metrics: serde_json::json!({
                "pairs_tested": tested.len(),
                "intersections": intersections.len(),
            }),
        }
    } else {
        CheckRecord {
            name: "spatial_compatibility".into(),
            version: 1,
            status: CheckStatus::Pass,
            reason_code: None,
            message: format!(
                "verified spatial compatibility across {} candidate cell pairs",
                tested.len()
            ),
            entity_ids: Vec::new(),
            metrics: serde_json::json!({ "pairs_tested": tested.len() }),
        }
    };

    (check, witnesses, intersections)
}
