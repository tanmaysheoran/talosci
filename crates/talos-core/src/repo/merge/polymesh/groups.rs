//! Three-tree `polyMesh` group discovery, unambiguous merge-base computation, and relocation detection.

use std::collections::{BTreeMap, BTreeSet};

use crate::cas::Hash;
use crate::error::Result;
use crate::objects::TreeEntry;
use crate::polymesh::revision::{
    discover_group_dir, GenerationEvidence, MeshGroupKey, MeshRevision,
};
use crate::repo::TalosRepo;

/// Result of computing minimal common ancestors for semantic mesh merging.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MeshMergeBase {
    None,
    Unique(Hash),
    Equivalent { chosen: Hash, candidates: Vec<Hash> },
    Ambiguous { candidates: Vec<Hash> },
}

/// One discovered `polyMesh` directory across the union of `base`, `ours`, and `theirs`.
#[derive(Debug, Clone)]
pub struct DiscoveredMeshGroup {
    pub dir_path: String,
    pub group_key: MeshGroupKey,
    pub base: Option<MeshRevision>,
    pub ours: Option<MeshRevision>,
    pub theirs: Option<MeshRevision>,
    pub base_entries: BTreeMap<String, TreeEntry>,
    pub ours_entries: BTreeMap<String, TreeEntry>,
    pub theirs_entries: BTreeMap<String, TreeEntry>,
    pub all_paths: BTreeSet<String>,
    pub has_symlink_or_unsupported_mode: bool,
    pub coupled_with: Vec<String>,
    pub relocated_from: Option<String>,
}

/// Discovery output covering every `polyMesh` group across three pinned trees.
#[derive(Debug, Clone)]
pub struct MeshDiscovery {
    pub groups: Vec<DiscoveredMeshGroup>,
    pub consumed_paths: BTreeSet<String>,
}

impl TalosRepo {
    /// Compute minimal common ancestors and verify unambiguous merge base for semantic mesh merging.
    pub(crate) fn find_mesh_merge_base(&self, a: Hash, b: Hash) -> Result<MeshMergeBase> {
        let dists_a = self.ancestor_distances(a)?;
        let dists_b = self.ancestor_distances(b)?;
        if dists_a.contains_key(&b) {
            return Ok(MeshMergeBase::Unique(b));
        }
        if dists_b.contains_key(&a) {
            return Ok(MeshMergeBase::Unique(a));
        }
        let common: Vec<Hash> = dists_a
            .keys()
            .filter(|id| dists_b.contains_key(id))
            .copied()
            .collect();
        if common.is_empty() {
            return Ok(MeshMergeBase::None);
        }
        if common.len() == 1 {
            return Ok(MeshMergeBase::Unique(common[0]));
        }

        let mut dominated = BTreeSet::new();
        for c in &common {
            let snapshot: crate::objects::Snapshot = self.objects.get(c)?;
            dominated.extend(snapshot.parents);
        }
        let mut best: Vec<Hash> = common
            .into_iter()
            .filter(|id| !dominated.contains(id))
            .collect();
        best.sort();

        if best.len() == 1 {
            return Ok(MeshMergeBase::Unique(best[0]));
        }

        let first_mesh = self.mesh_inventories_for_snapshot(best[0])?;
        let mut all_equal = true;
        for &cand in &best[1..] {
            if self.mesh_inventories_for_snapshot(cand)? != first_mesh {
                all_equal = false;
                break;
            }
        }
        if all_equal {
            Ok(MeshMergeBase::Equivalent {
                chosen: best[0],
                candidates: best,
            })
        } else {
            Ok(MeshMergeBase::Ambiguous { candidates: best })
        }
    }

    fn mesh_inventories_for_snapshot(&self, snap: Hash) -> Result<BTreeMap<String, Hash>> {
        let entries = self.entries(Some(snap))?;
        let mut dirs = BTreeSet::new();
        for path in entries.keys() {
            if let Some((dir, _)) = discover_group_dir(path) {
                dirs.insert(dir);
            }
        }
        let mut digests = BTreeMap::new();
        for dir in dirs {
            if let Some(rev) =
                self.read_mesh_revision(&entries, &dir, GenerationEvidence::default())?
            {
                digests.insert(dir, rev.revision_digest);
            }
        }
        Ok(digests)
    }

    /// Discover all logical `polyMesh` groups across the union of `base`, `ours`, and `theirs`.
    pub(crate) fn discover_mesh_groups(
        &self,
        base: &BTreeMap<String, TreeEntry>,
        ours: &BTreeMap<String, TreeEntry>,
        theirs: &BTreeMap<String, TreeEntry>,
    ) -> Result<MeshDiscovery> {
        let mut dir_paths: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for path in base.keys().chain(ours.keys()).chain(theirs.keys()) {
            if let Some((dir, _)) = discover_group_dir(path) {
                dir_paths.entry(dir).or_default().insert(path.clone());
            }
        }

        let mut consumed_paths = BTreeSet::new();
        let mut groups = Vec::with_capacity(dir_paths.len());

        for (dir_path, paths) in dir_paths {
            let Some(group_key) = MeshGroupKey::from_dir(&dir_path) else {
                continue;
            };
            let mut base_entries = BTreeMap::new();
            let mut ours_entries = BTreeMap::new();
            let mut theirs_entries = BTreeMap::new();
            let mut bad_mode = false;

            for path in &paths {
                consumed_paths.insert(path.clone());
                if let Some(e) = base.get(path) {
                    if !matches!(e.mode.as_str(), "0644" | "0755") {
                        bad_mode = true;
                    }
                    base_entries.insert(path.clone(), e.clone());
                }
                if let Some(e) = ours.get(path) {
                    if !matches!(e.mode.as_str(), "0644" | "0755") {
                        bad_mode = true;
                    }
                    ours_entries.insert(path.clone(), e.clone());
                }
                if let Some(e) = theirs.get(path) {
                    if !matches!(e.mode.as_str(), "0644" | "0755") {
                        bad_mode = true;
                    }
                    theirs_entries.insert(path.clone(), e.clone());
                }
            }

            let base_rev =
                self.read_mesh_revision(&base_entries, &dir_path, GenerationEvidence::default())?;
            let ours_rev =
                self.read_mesh_revision(&ours_entries, &dir_path, GenerationEvidence::default())?;
            let theirs_rev =
                self.read_mesh_revision(&theirs_entries, &dir_path, GenerationEvidence::default())?;

            groups.push(DiscoveredMeshGroup {
                dir_path,
                group_key,
                base: base_rev,
                ours: ours_rev,
                theirs: theirs_rev,
                base_entries,
                ours_entries,
                theirs_entries,
                all_paths: paths,
                has_symlink_or_unsupported_mode: bad_mode,
                coupled_with: Vec::new(),
                relocated_from: None,
            });
        }

        let mut deleted_by_digest: BTreeMap<Hash, Vec<String>> = BTreeMap::new();
        for g in &groups {
            if let Some(b) = &g.base {
                if g.ours.is_none() || g.theirs.is_none() {
                    deleted_by_digest
                        .entry(b.revision_digest)
                        .or_default()
                        .push(g.dir_path.clone());
                }
            }
        }
        for g in &mut groups {
            if g.base.is_none() {
                let candidate_digest = g
                    .ours
                    .as_ref()
                    .map(|r| r.revision_digest)
                    .or_else(|| g.theirs.as_ref().map(|r| r.revision_digest));
                if let Some(dig) = candidate_digest {
                    if let Some(origins) = deleted_by_digest.get(&dig) {
                        if origins.len() == 1 {
                            g.relocated_from = Some(origins[0].clone());
                        }
                    }
                }
            }
        }

        let by_case: BTreeMap<String, Vec<usize>> = {
            let mut map: BTreeMap<String, Vec<usize>> = BTreeMap::new();
            for (idx, g) in groups.iter().enumerate() {
                map.entry(g.group_key.case_root.clone())
                    .or_default()
                    .push(idx);
            }
            map
        };
        for indices in by_case.values() {
            if indices.len() <= 1 {
                continue;
            }
            let has_partitions = indices
                .iter()
                .any(|&i| groups[i].group_key.partition.is_some());
            let has_time_points_only = indices.iter().any(|&i| {
                groups[i].group_key.instance != "constant"
                    && [
                        groups[i].base.as_ref(),
                        groups[i].ours.as_ref(),
                        groups[i].theirs.as_ref(),
                    ]
                    .into_iter()
                    .flatten()
                    .any(|rev| rev.member("points").is_some() && rev.member("faces").is_none())
            });
            let changed_ours = indices
                .iter()
                .any(|&i| groups[i].ours_entries != groups[i].base_entries);
            let changed_theirs = indices
                .iter()
                .any(|&i| groups[i].theirs_entries != groups[i].base_entries);
            if (has_partitions || has_time_points_only) && changed_ours && changed_theirs {
                let peers: Vec<String> = indices
                    .iter()
                    .map(|&i| groups[i].dir_path.clone())
                    .collect();
                for &i in indices {
                    groups[i].coupled_with = peers
                        .iter()
                        .filter(|p| **p != groups[i].dir_path)
                        .cloned()
                        .collect();
                }
            }
        }

        Ok(MeshDiscovery {
            groups,
            consumed_paths,
        })
    }
}
