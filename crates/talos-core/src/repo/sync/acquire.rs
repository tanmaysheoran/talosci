use super::frontier::{Frontier, ObjectKind, Policy};
use super::receive::Receiver;
use super::*;
use crate::remote::validate_ref;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BlobKind {
    Object,
    Layout,
    Chunk,
}

impl BlobKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Object => "object",
            Self::Layout => "layout",
            Self::Chunk => "chunk",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Object, Self::Layout, Self::Chunk]
            .into_iter()
            .find(|kind| kind.as_str() == name)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BlobKey {
    pub kind: BlobKind,
    pub hash: Hash,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum AcquisitionSelection {
    Full {
        #[serde(default)]
        lazy: bool,
    },
    Subset {
        #[serde(default)]
        depth: Option<usize>,
        #[serde(default)]
        blobless: bool,
    },
    Deepen {
        depth: usize,
        #[serde(default)]
        blobless: bool,
    },
    Unshallow {
        #[serde(default)]
        blobless: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AcquisitionLimits {
    pub max_probe_keys: usize,
    pub max_records: usize,
    pub max_page_bytes: usize,
    pub max_tracked_keys: usize,
    pub max_layout_bytes: u64,
}

impl Default for AcquisitionLimits {
    fn default() -> Self {
        Self {
            max_probe_keys: 2048,
            max_records: 512,
            max_page_bytes: 64 << 20,
            max_tracked_keys: 4_000_000,
            max_layout_bytes: 2 << 30,
        }
    }
}

impl AcquisitionLimits {
    fn validate(&self) -> Result<()> {
        let most = Self::default();
        if !(1..=most.max_probe_keys).contains(&self.max_probe_keys)
            || !(1..=most.max_records).contains(&self.max_records)
            || !(1..=most.max_page_bytes).contains(&self.max_page_bytes)
            || !(1..=most.max_tracked_keys).contains(&self.max_tracked_keys)
            || !(1..=most.max_layout_bytes).contains(&self.max_layout_bytes)
        {
            return Err(invalid("invalid acquisition limits"));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AcquisitionSpec {
    pub remote: String,
    pub branch: String,
    pub expected: Option<Hash>,
    pub target: Hash,
    pub selection: AcquisitionSelection,
    #[serde(default)]
    pub limits: AcquisitionLimits,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AcquisitionRequest {
    Probe(Vec<BlobKey>),
    Read(Vec<BlobKey>),
    Ready,
}

#[derive(PartialEq, Eq)]
struct Binding {
    common: PathBuf,
    workspace: PathBuf,
    #[cfg(unix)]
    inode: (u64, u64),
}

impl Binding {
    fn of(repo: &TalosRepo) -> Result<Self> {
        #[cfg(unix)]
        let inode = {
            use std::os::unix::fs::MetadataExt;
            let meta = fs::metadata(&repo.common_dir)?;
            (meta.dev(), meta.ino())
        };
        Ok(Self {
            common: repo.common_dir.clone(),
            workspace: repo.talos_dir.clone(),
            #[cfg(unix)]
            inode,
        })
    }

    fn check(&self, repo: &TalosRepo) -> Result<()> {
        if *self != Self::of(repo)? {
            return Err(invalid("acquisition belongs to another repository"));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Objects,
    Candidates,
    Layouts,
    Chunks,
    Ready,
}

#[derive(Clone, Copy)]
enum Need {
    Object(Hash, ObjectKind),
    Layout(Hash),
    Chunk(Hash),
}

impl Need {
    fn key(&self) -> BlobKey {
        let (kind, hash) = match *self {
            Self::Object(hash, _) => (BlobKind::Object, hash),
            Self::Layout(hash) => (BlobKind::Layout, hash),
            Self::Chunk(hash) => (BlobKind::Chunk, hash),
        };
        BlobKey { kind, hash }
    }
}

struct Subset {
    depth: Option<usize>,
    blobless: bool,
}

pub struct Acquisition {
    binding: Binding,
    spec: AcquisitionSpec,
    tracking: String,
    remote_url: Option<String>,
    subset: Option<Subset>,
    previous: Promises,
    frontier: Frontier,
    receiver: Receiver,
    phase: Phase,
    pending: VecDeque<Need>,
    issued: usize,
    probing: bool,
    closed: bool,
}

impl TalosRepo {
    pub fn start_acquisition(&self, spec: AcquisitionSpec) -> Result<Acquisition> {
        validate_ref(&format!("refs/heads/{}", spec.branch))?;
        if spec.remote.trim().is_empty() || spec.remote.chars().any(char::is_control) {
            return Err(invalid("invalid remote name"));
        }
        spec.limits.validate()?;
        let (depth, blobless, deepen, lazy) = match spec.selection {
            AcquisitionSelection::Full { lazy } => (None, false, false, lazy),
            AcquisitionSelection::Subset { depth, blobless } => (depth, blobless, false, false),
            AcquisitionSelection::Deepen { depth, blobless } => {
                (Some(depth), blobless, true, false)
            }
            AcquisitionSelection::Unshallow { blobless: false } => (None, false, true, false),
            AcquisitionSelection::Unshallow { blobless: true } => {
                return Err(invalid("unshallow requires the complete history"));
            }
        };
        Promises::require_depth(depth)?;
        let tracking = format!("refs/remotes/{}/{}", spec.remote, spec.branch);
        let _guard = self.write_lock()?;
        if self.get_ref(&tracking)? != spec.expected {
            return Err(moved(&tracking));
        }
        if deepen {
            let tip = spec
                .expected
                .ok_or_else(|| invalid("no tracking snapshot to deepen; fetch first"))?;
            if tip != spec.target {
                return Err(invalid("deepen must target the recorded tracking snapshot"));
            }
        }
        let remote_url = self
            .remote_list()
            .remove(&spec.remote)
            .map(|remote| remote.url);
        if let Some(url) = &remote_url {
            self.check_remote_allowed(url)?;
        }
        let previous = self.promises()?;
        let subset = match spec.selection {
            AcquisitionSelection::Full { .. } => None,
            _ => {
                let (depth, blobless) = previous.selection(&tracking, depth, blobless, deepen)?;
                Some(Subset { depth, blobless })
            }
        };
        let policy = Policy {
            depth: subset.as_ref().and_then(|subset| subset.depth),
            blobless: subset.as_ref().is_some_and(|subset| subset.blobless),
            lazy,
        };
        Ok(Acquisition {
            binding: Binding::of(self)?,
            frontier: Frontier::new(spec.target, policy),
            receiver: Receiver::new(&spec),
            spec,
            tracking,
            remote_url,
            subset,
            previous,
            phase: Phase::Objects,
            pending: VecDeque::new(),
            issued: 0,
            probing: false,
            closed: false,
        })
    }
}

impl Acquisition {
    pub fn next_requests(&mut self, repo: &TalosRepo) -> Result<AcquisitionRequest> {
        self.step(repo, |this| {
            while this.pending.is_empty() {
                if this.phase == Phase::Ready {
                    return Ok(AcquisitionRequest::Ready);
                }
                this.advance(repo)?;
            }
            if this.issued == 0 {
                let most = if this.probing {
                    this.spec.limits.max_probe_keys
                } else {
                    this.spec.limits.max_records
                };
                this.issued = this.pending.len().min(most);
            }
            let keys = this.pending.iter().take(this.issued);
            let keys = keys.map(Need::key).collect();
            Ok(if this.probing {
                AcquisitionRequest::Probe(keys)
            } else {
                AcquisitionRequest::Read(keys)
            })
        })
    }

    pub fn accept_probe(&mut self, repo: &TalosRepo, present: &[bool]) -> Result<()> {
        self.step(repo, |this| {
            if !this.probing || this.issued == 0 || present.len() != this.issued {
                return Err(invalid("probe answers do not match the request"));
            }
            this.issued = 0;
            for (need, present) in this.pending.drain(..present.len()).zip(present) {
                if !present {
                    this.receiver.mark_unavailable(need.key().hash);
                }
            }
            Ok(())
        })
    }

    pub fn accept_page(&mut self, repo: &TalosRepo, records: &[(BlobKey, &[u8])]) -> Result<()> {
        self.step(repo, |this| {
            this.check_page(records)?;
            let needs: Vec<Need> = this.pending.drain(..records.len()).collect();
            this.issued -= records.len();
            for (need, (_, raw)) in needs.iter().zip(records) {
                match need {
                    Need::Object(id, kind) => {
                        repo.import_locked_blob("object", id, raw)?;
                        let visits = this.frontier.visit(id, *kind, raw)?;
                        this.receiver.count_object(visits, raw.len(), true)?;
                    }
                    Need::Layout(id) => {
                        let size = this.frontier.content_size(id)?;
                        this.receiver.hold_layout(repo, id, size, raw)?;
                    }
                    Need::Chunk(id) => {
                        repo.import_locked_blob("chunk", id, raw)?;
                        this.receiver.count_chunk(raw.len())?;
                    }
                }
                this.check_ceiling()?;
            }
            Ok(())
        })
    }

    pub fn finish(mut self, repo: &TalosRepo) -> Result<SyncReport> {
        self.require_open()?;
        if self.phase != Phase::Ready || !self.pending.is_empty() {
            return Err(invalid("acquisition still has outstanding requests"));
        }
        let _guard = repo.write_lock()?;
        self.binding.check(repo)?;
        let current = repo
            .remote_list()
            .remove(&self.spec.remote)
            .map(|remote| remote.url);
        if current != self.remote_url {
            return Err(invalid("remote changed during acquisition"));
        }
        if let Some(url) = &current {
            repo.check_remote_allowed(url)?;
        }
        if repo.get_ref(&self.tracking)? != self.spec.expected {
            return Err(moved(&self.tracking));
        }
        if repo.promises()? != self.previous {
            return Err(invalid(
                "deferred history changed during the transfer; retry the fetch",
            ));
        }
        let objects = self.frontier.objects();
        let snapshots = &self.frontier.snapshots;
        let index = || -> Result<()> {
            for id in snapshots {
                repo.index_confirmed_snapshot(id)?;
            }
            for id in &self.frontier.derivations {
                repo.index_confirmed_derivation(id)?;
            }
            Ok(())
        };
        let proven = if let Some(subset) = &self.subset {
            let mut promises = self.previous.clone();
            for (child, parents) in &self.frontier.omitted {
                promises.parents.entry(*child).or_default().extend(parents);
            }
            let proven = self.receiver.install(repo, &objects, Some(&mut promises))?;
            promises.record_policy(&self.tracking, subset.depth, subset.blobless);
            repo.publish_subset(&self.previous, promises, snapshots, index)?;
            proven
        } else {
            let proven = self.receiver.install(repo, &objects, None)?;
            index()?;
            proven
        };
        if !repo.record_tracking_ref(
            &self.spec.remote,
            &self.spec.branch,
            self.spec.expected.as_ref(),
            &self.spec.target,
            &proven,
        )? {
            return Err(moved(&self.tracking));
        }
        Ok(self.receiver.report)
    }

    fn step<T>(
        &mut self,
        repo: &TalosRepo,
        operation: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        self.require_open()?;
        let _guard = repo.write_lock()?;
        self.binding.check(repo)?;
        let result = operation(self);
        if result.is_err() {
            self.closed = true;
            self.pending = VecDeque::new();
            self.receiver.release();
        }
        result
    }

    fn require_open(&self) -> Result<()> {
        if self.closed {
            return Err(invalid("acquisition is closed"));
        }
        Ok(())
    }

    fn check_page(&self, records: &[(BlobKey, &[u8])]) -> Result<()> {
        if self.probing || records.is_empty() || records.len() > self.issued {
            return Err(invalid("page does not match the outstanding request"));
        }
        let mut total = 0_usize;
        for (need, (key, raw)) in self.pending.iter().zip(records) {
            if need.key() != *key {
                return Err(invalid(format!(
                    "unexpected {} {} in page",
                    key.kind.as_str(),
                    key.hash
                )));
            }
            if raw.is_empty() {
                return Err(invalid(format!("empty payload for {}", key.hash)));
            }
            total = total.saturating_add(raw.len());
        }
        if total > self.spec.limits.max_page_bytes {
            return Err(invalid("page exceeds the acquisition byte limit"));
        }
        Ok(())
    }

    fn check_ceiling(&self) -> Result<()> {
        let tracked = self.frontier.tracked() + self.receiver.tracked() + self.pending.len();
        if tracked > self.spec.limits.max_tracked_keys {
            return Err(invalid("history exceeds the acquisition metadata limit"));
        }
        Ok(())
    }

    fn advance(&mut self, repo: &TalosRepo) -> Result<()> {
        let contents = &self.frontier.contents;
        let needs: Vec<Need> = match self.phase {
            Phase::Objects => return self.advance_objects(repo),
            Phase::Candidates => {
                self.probing = true;
                self.phase = Phase::Layouts;
                let probes = self.receiver.inspect_layouts(repo, contents)?;
                probes.into_iter().map(Need::Chunk).collect()
            }
            Phase::Layouts => {
                self.probing = false;
                self.phase = Phase::Chunks;
                let layouts = self.receiver.choose_layouts(repo)?;
                layouts.into_iter().map(Need::Layout).collect()
            }
            Phase::Chunks => {
                self.phase = Phase::Ready;
                let chunks = self.receiver.choose_chunks(repo, contents)?;
                chunks.into_iter().map(Need::Chunk).collect()
            }
            Phase::Ready => Vec::new(),
        };
        self.pending.extend(needs);
        self.check_ceiling()
    }

    fn advance_objects(&mut self, repo: &TalosRepo) -> Result<()> {
        let Some(wave) = self.frontier.next_wave()? else {
            self.phase = Phase::Candidates;
            return Ok(());
        };
        for (id, kind) in wave {
            if repo.has_raw_blob("object", &id)? {
                let raw = repo.export_raw_blob("object", &id)?;
                let actual = Hash::of_bytes(&raw);
                if actual != id {
                    return Err(TalosError::ChunkCorrupted {
                        expected: id.to_hex(),
                        actual: actual.to_hex(),
                    });
                }
                let visits = self.frontier.visit(&id, kind, &raw)?;
                self.receiver.count_object(visits, raw.len(), false)?;
            } else {
                self.pending.push_back(Need::Object(id, kind));
            }
            self.check_ceiling()?;
        }
        Ok(())
    }
}

pub(super) fn invalid(message: impl Into<String>) -> TalosError {
    TalosError::InvalidOperation(message.into())
}

fn moved(tracking: &str) -> TalosError {
    invalid(format!("tracking ref '{tracking}' changed during fetch"))
}
