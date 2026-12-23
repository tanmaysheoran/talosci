//! Opt-in directory prepass for `TalosRepo::add` over eligible OpenFOAM `polyMesh` groups.

use std::collections::{BTreeMap, BTreeSet};

use super::{AddOptions, TalosRepo, TreeEntry};
use crate::cas::{Layout, PolyMeshRole};
use crate::error::Result;

pub(crate) mod anchor;
pub(crate) mod cost;
pub(crate) mod selection;
pub(crate) mod synthetic;
pub(crate) mod topology_plan;

#[cfg(test)]
mod tests;

impl TalosRepo {
    pub(super) fn prepare_polymesh_layouts(
        &self,
        targets: &BTreeSet<String>,
        head: &BTreeMap<String, TreeEntry>,
        branch: &str,
        opts: &AddOptions,
    ) -> Result<BTreeMap<String, Layout>> {
        let mut layouts = BTreeMap::new();
        if opts.force_raw_cdc || !self.config.codec.polymesh_delta {
            return Ok(layouts);
        }
        let promises = self.promises()?;
        for points in targets {
            let Some((dir, "points")) = points.rsplit_once('/') else {
                continue;
            };
            if dir.rsplit('/').next() != Some("polyMesh") {
                continue;
            }
            let members = PolyMeshRole::BASE_NAMES.map(|name| format!("{dir}/{name}"));
            if !members.iter().all(|rel| targets.contains(rel)) {
                continue;
            }
            let (planned, report) =
                self.plan_polymesh_dir(dir, members, head, branch, &promises)?;
            tracing::debug!(
                dir = report.dir,
                reason = ?report.reason,
                winning_cost = report.winning_cost_bytes,
                raw_cost = report.raw_cost_bytes,
                skipped = report.skipped_alternatives,
                "polyMesh storage plan"
            );
            layouts.extend(planned);
        }
        Ok(layouts)
    }
}
