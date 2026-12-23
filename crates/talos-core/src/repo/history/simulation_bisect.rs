use super::*;
use crate::index::GcPinKind;
use serde_json::{json, Value};

const BISECT: &str = "BISECT";

#[derive(Serialize, Deserialize)]
struct Search {
    version: u32,
    chain: Vec<Hash>,
    good: usize,
    bad: usize,
    runs: usize,
    max_runs: usize,
    runner: Option<Value>,
    pending: Option<Hash>,
    results: BTreeMap<Hash, bool>,
}

fn invalid(reason: &str) -> TalosError {
    TalosError::InvalidOperation(reason.into())
}

impl Search {
    fn report(&self) -> Value {
        let finished = self.bad - self.good == 1;
        let candidate = (!finished).then(|| self.chain[self.good + (self.bad - self.good) / 2]);
        json!({
            "status": if finished { "complete" } else if self.runs >= self.max_runs { "exhausted" } else { "active" },
            "good": self.chain[self.good], "bad": self.chain[self.bad],
            "first_bad": finished.then_some(self.chain[self.bad]),
            "candidate": candidate, "pending": self.pending,
            "runs": self.runs, "max_runs": self.max_runs,
            "runner": self.runner, "results": self.results,
        })
    }
}

impl TalosRepo {
    pub fn bisect_lock(&self) -> Result<File> {
        let file = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.talos_dir.join("bisect.lock"))?;
        fs2::FileExt::try_lock_exclusive(&file)
            .map_err(|e| TalosError::InvalidOperation(format!("bisect already running: {e}")))?;
        Ok(file)
    }

    fn read_bisect(&self) -> Result<Search> {
        let bytes = fs::read(self.talos_dir.join(BISECT)).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                invalid("no bisect in progress")
            } else {
                e.into()
            }
        })?;
        let search: Search = serde_json::from_slice(&bytes)?;
        if search.version != 1 || search.good >= search.bad || search.bad >= search.chain.len() {
            return Err(invalid("invalid bisect state"));
        }
        Ok(search)
    }

    fn save_bisect(&self, search: &Search) -> Result<Value> {
        atomic_write(&self.talos_dir.join(BISECT), &serde_json::to_vec(search)?)?;
        Ok(search.report())
    }

    fn bisect_pin(&self) -> String {
        format!("bisect:{}", self.index.workspace_id())
    }

    pub fn bisect_start(&self, good: &str, bad: &str, max_runs: usize) -> Result<Value> {
        let _guard = self.bisect_lock()?;
        self.transition(|_| {
            if self.talos_dir.join(BISECT).try_exists()? {
                return Err(invalid("reset the existing bisect before starting another"));
            }
            let good = self.resolve_rev(good)?;
            let bad = self.resolve_rev(bad)?;
            if good == bad || max_runs == 0 {
                return Err(invalid(
                    "provide distinct good and bad endpoints and a positive run budget",
                ));
            }
            let mut id = bad;
            let mut chain = vec![bad];
            while id != good {
                let snapshot: Snapshot = self.objects.get(&id)?;
                id = *snapshot
                    .parents
                    .first()
                    .ok_or_else(|| invalid("good is not on the first-parent history of bad"))?;
                chain.push(id);
            }
            chain.reverse();
            self.index
                .pin_gc(&self.bisect_pin(), GcPinKind::Snapshot, &bad)?;
            self.save_bisect(&Search {
                version: 1,
                good: 0,
                bad: chain.len() - 1,
                chain,
                runs: 0,
                max_runs,
                runner: None,
                pending: None,
                results: BTreeMap::new(),
            })
        })
    }

    pub fn bisect_status(&self) -> Result<Value> {
        let _guard = self.write_lock()?;
        Ok(self.read_bisect()?.report())
    }

    pub fn bisect_next(&self, runner: Value) -> Result<Value> {
        self.transition(|_| {
            let mut search = self.read_bisect()?;
            if search.runner.as_ref().is_some_and(|prior| prior != &runner) {
                return Err(invalid(
                    "bisect runner differs from the persisted command or simulation settings",
                ));
            }
            let report = search.report();
            if report["status"] != "active" {
                return Ok(report);
            }
            search.runner = Some(runner);
            search.pending = Some(serde_json::from_value(report["candidate"].clone())?);
            search.runs += 1;
            self.save_bisect(&search)?;
            Ok(json!({"status":"probe","candidate":search.pending,"runs":search.runs}))
        })
    }

    pub fn bisect_result(&self, id: Hash, passed: bool) -> Result<Value> {
        self.transition(|_| {
            let mut search = self.read_bisect()?;
            if search.pending != Some(id) {
                return Err(invalid("result is not for the pending bisect revision"));
            }
            let at = search.good + (search.bad - search.good) / 2;
            if passed {
                search.good = at;
            } else {
                search.bad = at;
            }
            search.pending = None;
            search.results.insert(id, passed);
            self.save_bisect(&search)
        })
    }

    pub fn bisect_reset(&self) -> Result<()> {
        let _guard = self.bisect_lock()?;
        self.transition(|_| {
            fs::remove_file(self.talos_dir.join(BISECT))?;
            self.index.unpin_gc(&self.bisect_pin())
        })
    }

    pub fn bisect_materialize(&self, id: Hash, directory: &Path) -> Result<()> {
        let _guard = self.write_lock()?;
        if self.read_bisect()?.pending != Some(id)
            || directory.read_dir()?.next().transpose()?.is_some()
        {
            return Err(invalid(
                "bisect materialization needs the pending revision and an empty directory",
            ));
        }
        let root = directory.canonicalize()?;
        if self
            .registered_worktrees()?
            .iter()
            .any(|(_, tree)| root.starts_with(tree))
        {
            return Err(invalid("bisect probes need a separate scratch directory"));
        }
        let probe = Self::init(root, true)?;
        fs::remove_file(probe.root.join(".talosignore"))?;
        let snapshot: Snapshot = self.objects.get(&id)?;
        let entries = self.entries(Some(id))?;
        for hash in [id, snapshot.tree_id] {
            probe.import_raw_blob("object", &hash, &self.export_raw_blob("object", &hash)?)?;
        }
        for entry in entries.values() {
            let artifact = entry.artifact_id;
            if probe.objects.exists(&artifact) {
                continue;
            }
            probe.import_raw_blob(
                "object",
                &artifact,
                &self.export_raw_blob("object", &artifact)?,
            )?;
            let content = self.get_artifact(&artifact)?.content_hash;
            let layout = self.load_layout(&content)?;
            probe.import_raw_blob(
                "layout",
                &content,
                &self.export_raw_blob("layout", &content)?,
            )?;
            for chunk in layout.referenced_chunks() {
                if !probe.chunks.exists(&chunk) {
                    probe.import_raw_blob(
                        "chunk",
                        &chunk,
                        &self.export_raw_blob("chunk", &chunk)?,
                    )?;
                }
            }
        }
        probe.index_imported_snapshot(&id)?;
        probe.transition(|work| {
            probe.replace_tree(work, &entries, false, false)?;
            probe.publish_confirmed_head(None, id, "checkout")
        })?;
        Ok(())
    }
}
