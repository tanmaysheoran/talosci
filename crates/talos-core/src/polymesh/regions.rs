//! Deterministic connected-component region graph and influence classification.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::cas::{serialize_canonical, Hash};
use crate::polymesh::changes::{decode_triple, PointChangeSet, VertexEditKind};
use crate::polymesh::view::SemanticMeshView;

/// Engineering classification of a connected merge region.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RegionSeverity {
    Conflict,
    InteractingReview,
    Agreed,
    IndependentOurs,
    IndependentTheirs,
}

/// Explicit resolution choice applicable to a single region.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RegionChoice {
    Ours,
    Theirs,
    Base,
}

/// One deterministic connected component of edits and their support cells.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MergeRegion {
    pub region_id: String,
    pub label: String,
    pub severity: RegionSeverity,
    pub causes: Vec<String>,
    pub base_points: Vec<u32>,
    pub ours_points: Vec<u32>,
    pub theirs_points: Vec<u32>,
    pub divergent_points: Vec<u32>,
    pub agreed_points: Vec<u32>,
    pub affected_cells: Vec<u32>,
    pub affected_patches: Vec<String>,
    pub bounds: [[f64; 3]; 2],
    pub resolution_options: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolution: Option<RegionChoice>,
}

/// Full region decomposition result for a three-way comparison.
#[derive(Debug, Clone)]
pub struct RegionAnalysis {
    pub regions: Vec<MergeRegion>,
    pub interacting_cells: usize,
    pub has_conflicts: bool,
    pub has_cross_side_interactions: bool,
}

struct UnionFind {
    parent: Vec<usize>,
}

impl UnionFind {
    fn new(n: usize) -> Self {
        Self {
            parent: (0..n).collect(),
        }
    }

    fn find(&mut self, mut x: usize) -> usize {
        while self.parent[x] != x {
            self.parent[x] = self.parent[self.parent[x]];
            x = self.parent[x];
        }
        x
    }

    fn union(&mut self, a: usize, b: usize) {
        let ra = self.find(a);
        let rb = self.find(b);
        if ra != rb {
            if ra < rb {
                self.parent[rb] = ra;
            } else {
                self.parent[ra] = rb;
            }
        }
    }
}

/// Build deterministic independent, interacting, and conflicting regions from exact point edits.
pub fn analyze_regions(
    comparison_id: &Hash,
    base: &SemanticMeshView,
    changes: &PointChangeSet,
    extra_cell_interactions: &[(u32, u32, String)],
) -> RegionAnalysis {
    let n_nodes = changes.edits.len();
    if n_nodes == 0 {
        return RegionAnalysis {
            regions: Vec::new(),
            interacting_cells: 0,
            has_conflicts: changes.framing_conflict,
            has_cross_side_interactions: false,
        };
    }

    let mut point_to_node = vec![u32::MAX; base.points.count()];
    for (idx, edit) in changes.edits.iter().enumerate() {
        point_to_node[edit.base_point as usize] = idx as u32;
    }

    let mut direct_cell_triples: Vec<(u32, usize)> = Vec::new();
    let mut node_patches: Vec<BTreeSet<String>> = vec![BTreeSet::new(); n_nodes];
    let mut node_direct_cells: Vec<BTreeSet<u32>> = vec![BTreeSet::new(); n_nodes];

    for f in 0..base.faces.face_count() {
        let verts = base.faces.face_vertices(f);
        let mut touched_nodes = Vec::new();
        for v in verts {
            let node = point_to_node[v as usize];
            if node != u32::MAX {
                touched_nodes.push(node as usize);
            }
        }
        if touched_nodes.is_empty() {
            continue;
        }
        let own = base.incidence.owner(f);
        let nei = base.incidence.neighbour(f);
        let patch = base.boundary.patch_for_face(f).map(|p| p.name.clone());
        for &node in &touched_nodes {
            direct_cell_triples.push((own, node));
            node_direct_cells[node].insert(own);
            if let Some(n_cell) = nei {
                direct_cell_triples.push((n_cell, node));
                node_direct_cells[node].insert(n_cell);
            }
            if let Some(ref patch_name) = patch {
                node_patches[node].insert(patch_name.clone());
            }
        }
    }

    let mut uf = UnionFind::new(n_nodes);
    direct_cell_triples.sort_unstable();
    direct_cell_triples.dedup();

    let mut shared_direct_cells: BTreeSet<u32> = BTreeSet::new();
    let mut cell_to_first_node: BTreeMap<u32, usize> = BTreeMap::new();

    let mut i = 0;
    while i < direct_cell_triples.len() {
        let cell = direct_cell_triples[i].0;
        let first_node = direct_cell_triples[i].1;
        cell_to_first_node.insert(cell, first_node);
        let mut saw_ours = false;
        let mut saw_theirs = false;
        let mut j = i;
        while j < direct_cell_triples.len() && direct_cell_triples[j].0 == cell {
            let node = direct_cell_triples[j].1;
            uf.union(first_node, node);
            match changes.edits[node].kind {
                VertexEditKind::OursOnly => saw_ours = true,
                VertexEditKind::TheirsOnly => saw_theirs = true,
                VertexEditKind::Identical | VertexEditKind::Divergent => {
                    saw_ours = true;
                    saw_theirs = true;
                }
                VertexEditKind::Unchanged => {}
            }
            j += 1;
        }
        if saw_ours && saw_theirs {
            shared_direct_cells.insert(cell);
        }
        i = j;
    }

    let mut quality_adjacent_cells: BTreeSet<u32> = BTreeSet::new();
    for f in 0..base.incidence.internal_faces() {
        let own = base.incidence.owner(f);
        let nei = base.incidence.neighbour(f).unwrap();
        if let (Some(&na), Some(&nb)) = (cell_to_first_node.get(&own), cell_to_first_node.get(&nei))
        {
            let ka = changes.edits[na].kind;
            let kb = changes.edits[nb].kind;
            let cross = matches!(
                (ka, kb),
                (VertexEditKind::OursOnly, VertexEditKind::TheirsOnly)
                    | (VertexEditKind::TheirsOnly, VertexEditKind::OursOnly)
            );
            if cross {
                uf.union(na, nb);
                quality_adjacent_cells.insert(own);
                quality_adjacent_cells.insert(nei);
            }
        }
    }

    let mut extra_causes_by_node: BTreeMap<usize, BTreeSet<String>> = BTreeMap::new();
    for (ca, cb, cause) in extra_cell_interactions {
        if let (Some(&na), Some(&nb)) = (cell_to_first_node.get(ca), cell_to_first_node.get(cb)) {
            uf.union(na, nb);
            extra_causes_by_node
                .entry(na)
                .or_default()
                .insert(cause.clone());
            extra_causes_by_node
                .entry(nb)
                .or_default()
                .insert(cause.clone());
        } else if let Some(&na) = cell_to_first_node.get(ca) {
            extra_causes_by_node
                .entry(na)
                .or_default()
                .insert(cause.clone());
        } else if let Some(&nb) = cell_to_first_node.get(cb) {
            extra_causes_by_node
                .entry(nb)
                .or_default()
                .insert(cause.clone());
        }
    }

    let mut components: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for node in 0..n_nodes {
        components.entry(uf.find(node)).or_default().push(node);
    }

    let mut regions = Vec::with_capacity(components.len());
    let mut has_conflicts = changes.framing_conflict;
    let mut has_cross_side_interactions = false;

    for (comp_idx, (_, nodes)) in components.into_iter().enumerate() {
        let mut base_points = Vec::new();
        let mut ours_points = Vec::new();
        let mut theirs_points = Vec::new();
        let mut divergent_points = Vec::new();
        let mut agreed_points = Vec::new();
        let mut affected_cells = BTreeSet::new();
        let mut affected_patches = BTreeSet::new();
        let mut causes = BTreeSet::new();
        let mut bmin = [f64::INFINITY; 3];
        let mut bmax = [f64::NEG_INFINITY; 3];

        for &node in &nodes {
            let edit = changes.edits[node];
            base_points.push(edit.base_point);
            match edit.kind {
                VertexEditKind::OursOnly => ours_points.push(edit.base_point),
                VertexEditKind::TheirsOnly => theirs_points.push(edit.base_point),
                VertexEditKind::Identical => agreed_points.push(edit.base_point),
                VertexEditKind::Divergent => {
                    divergent_points.push(edit.base_point);
                    causes.insert("same_vertex_different_value".to_string());
                }
                VertexEditKind::Unchanged => {}
            }
            for raw in [&edit.base_raw, &edit.ours_raw, &edit.theirs_raw] {
                let pt = decode_triple(raw);
                for axis in 0..3 {
                    bmin[axis] = bmin[axis].min(pt[axis]);
                    bmax[axis] = bmax[axis].max(pt[axis]);
                }
            }
            affected_cells.extend(&node_direct_cells[node]);
            affected_patches.extend(node_patches[node].iter().cloned());
            if let Some(extra) = extra_causes_by_node.get(&node) {
                causes.extend(extra.iter().cloned());
            }
        }

        base_points.sort_unstable();
        ours_points.sort_unstable();
        theirs_points.sort_unstable();
        divergent_points.sort_unstable();
        agreed_points.sort_unstable();

        let has_shared_direct = affected_cells
            .iter()
            .any(|c| shared_direct_cells.contains(c));
        let has_quality_adj = affected_cells
            .iter()
            .any(|c| quality_adjacent_cells.contains(c));
        let cross_exclusive = !ours_points.is_empty() && !theirs_points.is_empty();
        let has_extra_conflict = causes
            .iter()
            .any(|c| c == "intersection" || c == "inverted_cell");

        if (has_shared_direct || has_quality_adj) && cross_exclusive {
            causes.insert("shared_cell_influence".into());
        }

        let severity = if !divergent_points.is_empty() || has_extra_conflict {
            has_conflicts = true;
            RegionSeverity::Conflict
        } else if cross_exclusive
            || (has_shared_direct
                && (!ours_points.is_empty() || !theirs_points.is_empty())
                && !agreed_points.is_empty())
        {
            has_cross_side_interactions = true;
            RegionSeverity::InteractingReview
        } else if !agreed_points.is_empty() && ours_points.is_empty() && theirs_points.is_empty() {
            RegionSeverity::Agreed
        } else if !ours_points.is_empty() {
            RegionSeverity::IndependentOurs
        } else {
            RegionSeverity::IndependentTheirs
        };

        let affected_cells_vec: Vec<u32> = affected_cells.into_iter().collect();
        let affected_patches_vec: Vec<String> = affected_patches.into_iter().collect();
        let region_key_payload = (
            "talos-polymesh-region-v1",
            comparison_id,
            &base_points,
            &affected_cells_vec,
        );
        let region_id = serialize_canonical(&region_key_payload)
            .map(|(h, _)| h.to_hex())
            .unwrap_or_else(|_| format!("region-{comp_idx}"));

        let label = if let Some(first_patch) = affected_patches_vec.first() {
            format!("{first_patch} • region {}", comp_idx + 1)
        } else {
            format!("interior • region {}", comp_idx + 1)
        };

        let resolution_options = match severity {
            RegionSeverity::Conflict => vec!["ours".into(), "theirs".into(), "base".into()],
            RegionSeverity::InteractingReview => {
                vec![
                    "accept".into(),
                    "ours".into(),
                    "theirs".into(),
                    "base".into(),
                ]
            }
            _ => vec!["keep".into()],
        };

        regions.push(MergeRegion {
            region_id,
            label,
            severity,
            causes: causes.into_iter().collect(),
            base_points,
            ours_points,
            theirs_points,
            divergent_points,
            agreed_points,
            affected_cells: affected_cells_vec,
            affected_patches: affected_patches_vec,
            bounds: [bmin, bmax],
            resolution_options,
            resolution: None,
        });
    }

    regions.sort_by(|a, b| {
        a.severity
            .cmp(&b.severity)
            .then_with(|| a.base_points.first().cmp(&b.base_points.first()))
            .then_with(|| a.region_id.cmp(&b.region_id))
    });

    let interacting_cells = shared_direct_cells.union(&quality_adjacent_cells).count();
    RegionAnalysis {
        regions,
        interacting_cells,
        has_conflicts,
        has_cross_side_interactions,
    }
}
