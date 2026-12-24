use serde::de::DeserializeOwned;

use super::acquire::invalid;
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ObjectKind {
    Snapshot,
    Tree,
    Derivation,
    Artifact,
}

impl ObjectKind {
    fn name(self) -> &'static str {
        match self {
            Self::Snapshot => "snapshot",
            Self::Tree => "tree",
            Self::Derivation => "derivation",
            Self::Artifact => "artifact",
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Policy {
    pub(super) depth: Option<usize>,
    pub(super) blobless: bool,
    pub(super) lazy: bool,
}

#[derive(Clone, Copy)]
enum Stage {
    Snapshots,
    Trees,
    Artifacts,
    Done,
}

#[derive(Clone, Copy)]
struct Uses {
    visits: usize,
    defer: bool,
}

pub(super) struct Frontier {
    policy: Policy,
    stage: Stage,
    level: usize,
    upcoming: BTreeSet<Hash>,
    trees: BTreeMap<Hash, usize>,
    artifacts: BTreeMap<Hash, Uses>,
    omitted_edges: usize,
    pub(super) snapshots: BTreeSet<Hash>,
    pub(super) derivations: BTreeSet<Hash>,
    pub(super) omitted: BTreeMap<Hash, BTreeSet<Hash>>,
    pub(super) contents: BTreeMap<Hash, (u64, bool)>,
}

impl Frontier {
    pub(super) fn new(target: Hash, policy: Policy) -> Self {
        Self {
            policy,
            stage: Stage::Snapshots,
            level: 0,
            upcoming: BTreeSet::from([target]),
            trees: BTreeMap::new(),
            artifacts: BTreeMap::new(),
            omitted_edges: 0,
            snapshots: BTreeSet::new(),
            derivations: BTreeSet::new(),
            omitted: BTreeMap::new(),
            contents: BTreeMap::new(),
        }
    }

    pub(super) fn tracked(&self) -> usize {
        self.upcoming.len()
            + self.trees.len()
            + self.artifacts.len()
            + self.omitted_edges
            + self.snapshots.len()
            + self.derivations.len()
            + self.contents.len()
    }

    pub(super) fn objects(&self) -> BTreeSet<Hash> {
        self.snapshots
            .iter()
            .chain(self.trees.keys())
            .chain(&self.derivations)
            .chain(self.artifacts.keys())
            .copied()
            .collect()
    }

    pub(super) fn content_size(&self, content: &Hash) -> Result<u64> {
        self.contents
            .get(content)
            .map(|(size, _)| *size)
            .ok_or_else(|| TalosError::LayoutNotFound(content.to_hex()))
    }

    pub(super) fn next_wave(&mut self) -> Result<Option<Vec<(Hash, ObjectKind)>>> {
        loop {
            let wave: Vec<_> = match self.stage {
                Stage::Snapshots if self.upcoming.is_empty() => {
                    self.stage = Stage::Trees;
                    continue;
                }
                Stage::Snapshots => {
                    self.level += 1;
                    let ids = std::mem::take(&mut self.upcoming);
                    self.snapshots.extend(&ids);
                    ids.into_iter()
                        .map(|id| (id, ObjectKind::Snapshot))
                        .collect()
                }
                Stage::Trees => {
                    self.stage = Stage::Artifacts;
                    let mut records = self.derivations.iter();
                    if let Some(id) = records.find(|id| self.trees.contains_key(*id)) {
                        return Err(unexpected(id, ObjectKind::Derivation));
                    }
                    let trees = self.trees.keys().map(|id| (*id, ObjectKind::Tree));
                    let records = self.derivations.iter();
                    trees
                        .chain(records.map(|id| (*id, ObjectKind::Derivation)))
                        .collect()
                }
                Stage::Artifacts => {
                    self.stage = Stage::Done;
                    let ids = self.artifacts.keys();
                    ids.map(|id| (*id, ObjectKind::Artifact)).collect()
                }
                Stage::Done => return Ok(None),
            };
            if !wave.is_empty() {
                return Ok(Some(wave));
            }
        }
    }

    pub(super) fn visit(&mut self, id: &Hash, kind: ObjectKind, raw: &[u8]) -> Result<usize> {
        match kind {
            ObjectKind::Snapshot => {
                self.visit_snapshot(id, decode(id, kind, raw)?);
                Ok(1)
            }
            ObjectKind::Tree => {
                let visits = self.trees.get(id).copied().unwrap_or(1);
                let tree: Tree = decode(id, kind, raw)?;
                for entry in tree.entries {
                    let defer = self.policy.blobless
                        || (self.policy.lazy && entry.hydration == Hydration::Lazy);
                    self.use_artifact(entry.artifact_id, visits, defer)?;
                }
                Ok(visits)
            }
            ObjectKind::Derivation => {
                let record: Derivation = decode(id, kind, raw)?;
                for artifact in record.inputs.values().chain(record.outputs.values()) {
                    self.use_artifact(*artifact, 1, self.policy.blobless)?;
                }
                Ok(1)
            }
            ObjectKind::Artifact => {
                let uses = self.artifacts.get(id).copied();
                let uses = uses.ok_or_else(|| TalosError::ObjectNotFound(id.to_hex()))?;
                let artifact: Artifact = decode(id, kind, raw)?;
                let known = self
                    .contents
                    .entry(artifact.content_hash)
                    .or_insert((artifact.size_bytes, uses.defer));
                if known.0 != artifact.size_bytes {
                    return Err(invalid(format!(
                        "inconsistent artifact size for {}",
                        artifact.content_hash
                    )));
                }
                known.1 &= uses.defer;
                Ok(uses.visits)
            }
        }
    }

    fn visit_snapshot(&mut self, id: &Hash, snapshot: Snapshot) {
        let boundary = self.policy.depth.is_some_and(|depth| self.level >= depth);
        for parent in snapshot.parents {
            if boundary {
                if self.omitted.entry(*id).or_default().insert(parent) {
                    self.omitted_edges += 1;
                }
            } else if !self.snapshots.contains(&parent) {
                self.upcoming.insert(parent);
            }
        }
        *self.trees.entry(snapshot.tree_id).or_insert(0) += 1;
        self.derivations.extend(snapshot.derivations);
    }

    fn use_artifact(&mut self, id: Hash, visits: usize, defer: bool) -> Result<()> {
        let uses = self.artifacts.entry(id).or_insert(Uses {
            visits: 0,
            defer: true,
        });
        uses.visits = uses
            .visits
            .checked_add(visits)
            .ok_or_else(|| invalid("artifact count overflow"))?;
        uses.defer &= defer;
        Ok(())
    }
}

fn unexpected(id: &Hash, kind: ObjectKind) -> TalosError {
    invalid(format!("expected {} object {id}", kind.name()))
}

fn decode<T: DeserializeOwned>(id: &Hash, kind: ObjectKind, raw: &[u8]) -> Result<T> {
    #[derive(Deserialize)]
    struct Header<'a> {
        #[serde(rename = "type")]
        kind: &'a str,
    }
    if serde_json::from_slice::<Header<'_>>(raw)?.kind != kind.name() {
        return Err(unexpected(id, kind));
    }
    Ok(serde_json::from_slice(raw)?)
}
