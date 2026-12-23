use super::*;
use crate::cas::durability::{checkpoint, Event};

impl TalosRepo {
    pub fn record_derivation(&self, deriv: &Derivation) -> Result<Hash> {
        let _guard = self.write_lock()?;
        let id = self.objects.put(deriv)?;
        let mut dependencies = Confirmation::new(self, Scope::Local)?;
        dependencies.derivation_artifacts(deriv)?;
        dependencies.finish()?;
        self.index.upsert_derivation(&id, deriv)?;
        checkpoint(Event::DerivationIndexed, &self.objects.object_path(&id))?;

        let compute_json = serde_json::to_string(&deriv.compute).unwrap_or_else(|_| "{}".into());
        let _ = self.audit.append(&NewAuditEvent {
            event_kind: "derivation".into(),
            actor_type: deriv.actor.actor_type.as_str().into(),
            actor_id: deriv.actor.id.clone(),
            snapshot_id: String::new(),
            derivation_id: id.to_hex(),
            derivation_key: deriv.derivation_key.to_hex(),
            stage: deriv.stage.clone(),
            solver_digest: deriv.solver.digest.clone(),
            atr_units: deriv.compute.atr_units,
            cpu_core_hours: deriv.compute.cpu_core_hours,
            wall_seconds: deriv.compute.wall_seconds,
            mesh_cells: deriv.compute.mesh_cells,
            compute_json,
            gate_json: "{}".into(),
        })?;
        Ok(id)
    }

    pub fn lookup_derivation(&self, key: &Hash) -> Result<Option<(Hash, Derivation)>> {
        match self.index.lookup_derivation_by_key(key)? {
            Some(id) => {
                let d: Derivation = self.objects.get(&id)?;
                Ok(Some((id, d)))
            }
            None => Ok(None),
        }
    }

    /// Return all `Derivation` records attached to the snapshot resolved by `rev` (e.g. `main`).
    pub fn snapshot_derivations(&self, rev: &str) -> Result<Vec<(Hash, Derivation)>> {
        let snap_id = self.resolve_rev(rev)?;
        let snap: Snapshot = self.objects.get(&snap_id)?;
        let mut out = Vec::with_capacity(snap.derivations.len());
        for did in snap.derivations {
            if let Ok(d) = self.objects.get::<Derivation>(&did) {
                out.push((did, d));
            }
        }
        Ok(out)
    }

    /// List all stored `Derivation` objects in the index (for Audit & Compute Ledger views).
    pub fn list_all_derivations(&self) -> Result<Vec<(Hash, Derivation)>> {
        let ids = self.index.list_derivation_ids()?;
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            if let Ok(d) = self.objects.get::<Derivation>(&id) {
                out.push((id, d));
            }
        }
        out.sort_by(|a, b| b.1.created_at.cmp(&a.1.created_at));
        Ok(out)
    }

    /// Trace backward (upstream) and forward (downstream) through the Derivation DAG
    /// starting from a workspace path (resolved in HEAD) or an artifact/derivation hash.
    pub fn lineage(&self, target: &str) -> Result<LineageReport> {
        let target_hash = self.resolve_artifact_or_hash(target)?;

        let mut upstream = Vec::new();
        let mut seen_up_derivs: HashSet<Hash> = HashSet::new();
        let mut up_queue: VecDeque<Hash> = VecDeque::new();
        up_queue.push_back(target_hash);

        while let Some(art_id) = up_queue.pop_front() {
            for edge in self.index.edges_for_artifact(&art_id, "out")? {
                if seen_up_derivs.insert(edge.derivation_id) {
                    let d: Derivation = self.objects.get(&edge.derivation_id)?;
                    for &in_aid in d.inputs.values() {
                        up_queue.push_back(in_aid);
                    }
                    upstream.push(LineageNode {
                        derivation_id: edge.derivation_id,
                        stage: d.stage,
                        profile: d.profile,
                        solver: format!("{}@{}", d.solver.name, d.solver.version),
                        inputs: d.inputs,
                        outputs: d.outputs,
                        metrics: d.metrics,
                        created_at: d.created_at,
                    });
                }
            }
        }

        let mut downstream = Vec::new();
        let mut seen_down_derivs: HashSet<Hash> = HashSet::new();
        let mut down_queue: VecDeque<Hash> = VecDeque::new();
        down_queue.push_back(target_hash);

        while let Some(art_id) = down_queue.pop_front() {
            for edge in self.index.edges_for_artifact(&art_id, "in")? {
                if seen_down_derivs.insert(edge.derivation_id) {
                    let d: Derivation = self.objects.get(&edge.derivation_id)?;
                    for &out_aid in d.outputs.values() {
                        down_queue.push_back(out_aid);
                    }
                    downstream.push(LineageNode {
                        derivation_id: edge.derivation_id,
                        stage: d.stage,
                        profile: d.profile,
                        solver: format!("{}@{}", d.solver.name, d.solver.version),
                        inputs: d.inputs,
                        outputs: d.outputs,
                        metrics: d.metrics,
                        created_at: d.created_at,
                    });
                }
            }
        }

        Ok(LineageReport {
            target: target.to_string(),
            target_hash,
            upstream,
            downstream,
        })
    }
}
