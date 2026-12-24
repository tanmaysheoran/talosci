use std::io::Write;
use std::sync::Mutex;

use serde_json::{json, Value};

use super::durability::{
    commit, completed, loose_references, protected_objects, receipt, within, Site,
};
use super::*;
use crate::cas::durability::trace::{Action, Outcome, Record, Trace};
use crate::cas::durability::Event;

mod baseline;
mod expectations;
mod operations;
mod recovery;
mod scenarios;
mod transfers;

const BRANCH: &str = "team/wing";
const REMOTE_REF: &str = "refs/heads/team/wing";
const TAG: &str = "release/v1";

struct Guest {
    case: String,
    nonce: String,
    data: PathBuf,
    fixtures: PathBuf,
    events: Mutex<File>,
}

impl Guest {
    fn from_environment() -> Self {
        let read = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"));
        Self {
            case: read("TALOS_GUEST_CASE"),
            nonce: read("TALOS_GUEST_NONCE"),
            data: read("TALOS_GUEST_DATA").into(),
            fixtures: read("TALOS_GUEST_FIXTURES").into(),
            events: Mutex::new(
                File::options()
                    .append(true)
                    .open(read("TALOS_GUEST_EVENTS"))
                    .unwrap(),
            ),
        }
    }

    fn emit(&self, event: &str, mut fields: Value) {
        fields["event"] = event.into();
        fields["nonce"] = self.nonce.as_str().into();
        fields["case_id"] = self.case.as_str().into();
        let mut events = self.events.lock().unwrap();
        events
            .write_all(format!("TALOS {fields}\n").as_bytes())
            .unwrap();
        events.flush().unwrap();
    }

    fn site(&self, name: &str) -> Site {
        Site::at(self.data.join(name))
    }

    fn fixture(&self, name: &str) -> Vec<u8> {
        fs::read(self.fixtures.join(name)).unwrap()
    }

    fn expected(&self) -> Value {
        serde_json::from_slice(&self.fixture("expected.json")).unwrap()
    }
}

#[test]
#[ignore = "runs inside the crash qualification guest"]
fn crash_guest() {
    let guest = std::sync::Arc::new(Guest::from_environment());
    match std::env::var("TALOS_GUEST_MODE").unwrap().as_str() {
        "prepare" => baseline::prepare(&guest),
        "exercise" => scenarios::exercise(&guest),
        "restore" => recovery::restore(&guest),
        "verify" => recovery::verify(&guest),
        "damage" => recovery::remove_required_chunk(&guest),
        mode => panic!("unknown guest mode '{mode}'"),
    }
}

fn describe(repo: &TalosRepo) -> Value {
    let (branch, tip) = repo.read_head().unwrap();
    let refs: BTreeMap<String, Hash> = repo
        .index
        .list_refs(None)
        .unwrap()
        .into_iter()
        .map(|row| (row.name, row.target_snapshot_id))
        .collect();
    let staging: BTreeMap<String, Value> = repo
        .index
        .list_staging()
        .unwrap()
        .into_iter()
        .map(|row| (row.path, json!([row.artifact_id, row.mode])))
        .collect();
    let layouts: BTreeMap<String, Hash> = repo
        .index
        .list_layouts()
        .unwrap()
        .into_iter()
        .map(|row| (row.content_hash.to_hex(), row.layout_id))
        .collect();
    let mut snapshots = BTreeMap::new();
    let mut pending: Vec<Hash> = refs.values().copied().chain(tip).collect();
    let promises = repo.promises().unwrap();
    while let Some(id) = pending.pop() {
        if snapshots.contains_key(&id.to_hex()) || !repo.objects.exists(&id) {
            continue;
        }
        let snapshot: Snapshot = repo.objects.get(&id).unwrap();
        pending.extend(
            snapshot
                .parents
                .iter()
                .filter(|parent| !promises.parent(&id, parent)),
        );
        let tree: Tree = repo.objects.get(&snapshot.tree_id).unwrap();
        let files: BTreeMap<&str, Value> = tree
            .entries
            .iter()
            .map(|entry| {
                let artifact = repo.get_artifact(&entry.artifact_id).unwrap();
                let fields = json!([entry.mode, artifact.content_hash, artifact.size_bytes]);
                (entry.path.as_str(), fields)
            })
            .collect();
        snapshots.insert(
            id.to_hex(),
            json!({
                "tree": snapshot.tree_id, "parents": snapshot.parents, "files": files,
                "derivations": snapshot.derivations, "message": snapshot.message
            }),
        );
    }
    json!({
        "branch": branch, "tip": tip, "refs": refs, "staging": staging, "layouts": layouts,
        "snapshots": snapshots, "tags": repo.tag_list().unwrap()
    })
}

#[cfg(unix)]
mod tests {
    use super::*;
    use crate::remote::object_key;
    use std::panic::{catch_unwind, AssertUnwindSafe};

    fn fixture_guest(case: &str) -> (tempfile::TempDir, Guest) {
        let scratch = tempfile::tempdir().unwrap();
        let data = scratch.path().join("data");
        let fixtures = scratch.path().join("fixtures");
        fs::create_dir(&data).unwrap();
        fs::create_dir(&fixtures).unwrap();
        for name in [
            "tool.sh",
            "a.txt",
            "a2.txt",
            "data.bin",
            "wing.stl",
            "side.txt",
            "receipt-in.bin",
            "receipt-out.bin",
            "new.bin",
            "independent.txt",
        ] {
            fs::write(fixtures.join(name), format!("fixture {name}\n")).unwrap();
        }
        let guest = Guest {
            case: case.into(),
            nonce: "test".into(),
            data,
            fixtures,
            events: Mutex::new(tempfile::tempfile().unwrap()),
        };
        baseline::prepare(&guest);
        (scratch, guest)
    }

    fn rejects(reason: &str, verify: impl FnOnce()) {
        let error = catch_unwind(AssertUnwindSafe(verify)).unwrap_err();
        let text = error
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| error.downcast_ref::<&str>().copied())
            .unwrap();
        assert!(text.contains(reason), "{text}");
    }

    #[test]
    fn c12_checks_rollback_of_real_journal_changes_and_keeps_independent_edits() {
        let (_scratch, guest) = fixture_guest("C12");
        let site = guest.site("staged");
        let repo = site.repo();
        let base = describe(&repo);
        let trace = Trace::install(&site.base());
        let edited = site.work().join("a.txt");
        let journal = repo.talos_dir.join("transition/journal.json");
        let temporary = guest.fixture("a.txt");
        trace.once(Event::WorkspaceMarked, Action::Fail(5), move |_| {
            assert_eq!(fs::read(&edited).unwrap(), temporary);
            let journal: Value = serde_json::from_slice(&fs::read(&journal).unwrap()).unwrap();
            assert_eq!(journal["changes"][0]["path"], "a.txt");
            true
        });
        let error = operations::commit_with_workspace_change(&guest, &site, &repo).unwrap_err();
        assert!(
            matches!(&error, TalosError::Io(io) if io.raw_os_error() == Some(5)),
            "unexpected checkpoint failure: {error}"
        );
        assert_eq!(describe(&site.repo()), base);
        expectations::check_rolled_back_workspace(&guest, &site.work());
        let independent = site.work().join(baseline::INDEPENDENT_EDIT);
        fs::remove_file(independent).unwrap();
        rejects("workspace independent.txt", || {
            expectations::check_rolled_back_workspace(&guest, &site.work());
        });
    }

    #[test]
    fn c19_rejects_missing_displaced_history_with_an_intact_new_tip() {
        let (_scratch, guest) = fixture_guest("C19");
        let site = guest.site("rewritten");
        let repo = site.repo();
        let previous = repo
            .get_ref(&format!("refs/remotes/origin/{BRANCH}"))
            .unwrap()
            .unwrap();
        let base = describe(&repo);
        let output = operations::push_leased(&guest, &site, &repo).unwrap();
        let expected = json!({
            "baseline": base, "output": output, "published": describe(&guest.site("local").repo())
        });
        let known = expectations::Fixtures::load(&guest, &expected);
        expectations::check(&guest, &site, &repo, &expected, &known);
        fs::remove_file(site.base().join("remote").join(object_key(&previous))).unwrap();
        rejects("the displaced revision must be fetchable", || {
            expectations::check(&guest, &site, &repo, &expected, &known);
        });
    }

    #[test]
    fn transfer_acknowledgments_require_original_frames_and_the_right_tip() {
        let (_scratch, mut guest) = fixture_guest("C30");
        let site = guest.site("local");
        let repo = site.repo();
        let mut expected = json!({"baseline": describe(&repo)});
        let known = expectations::Fixtures::load(&guest, &expected);
        expected["output"] = transfers::install(&guest, &site, &repo).unwrap();
        expectations::check(&guest, &site, &repo, &expected, &known);
        let first: Hash = serde_json::from_value(expected["output"]["chunks"][0].clone()).unwrap();
        fs::remove_file(repo.chunks.chunk_path(&first)).unwrap();
        rejects("ChunkNotFound", || {
            expectations::check(&guest, &site, &repo, &expected, &known);
        });

        guest.case = "C32".into();
        let trace = Trace::install(&site.base());
        trace.once(Event::LayoutSelected, Action::Fail(5), |_| true);
        transfers::publish(&guest, &site, &repo).unwrap_err();
        drop(trace);
        expectations::check(&guest, &site, &repo, &expected, &known);

        guest.case = "C33".into();
        expected["source_tip"] = json!(guest.site("ahead").repo().read_head().unwrap().1);
        expected["output"] = transfers::publish(&guest, &site, &repo).unwrap();
        let mut wrong = expected.clone();
        wrong["source_tip"] = expected["baseline"]["tip"].clone();
        rejects(
            "the prepared publication tip must match the returned revision",
            || {
                expectations::check(&guest, &site, &repo, &wrong, &known);
            },
        );
        expectations::check(&guest, &site, &repo, &expected, &known);

        guest.case = "C34".into();
        let receiver = TalosRepo::open(site.base().join("receiver")).unwrap();
        expected = json!({
            "baseline": describe(&receiver), "source_tip": repo.read_head().unwrap().1,
            "published": describe(&repo)
        });
        expected["output"] = transfers::acquire(&guest, &site, &receiver).unwrap();
        expectations::check(&guest, &site, &receiver, &expected, &known);
    }

    #[test]
    fn c22_rejects_a_fetch_and_tracking_ref_that_agree_on_the_wrong_ancestor() {
        let (_scratch, guest) = fixture_guest("C22");
        let site = guest.site("local");
        let source = describe(&site.repo());
        let tip = source["tip"].as_str().unwrap();
        let parent = source["snapshots"][tip]["parents"][0].as_str().unwrap();
        let receiver = TalosRepo::open(site.base().join("receiver")).unwrap();
        let mut expected = json!({
            "baseline": describe(&receiver), "source_tip": tip, "published": source
        });
        let known = expectations::Fixtures::load(&guest, &expected);
        expected["output"] = operations::fetch(&guest, &site, &receiver).unwrap();
        expectations::check(&guest, &site, &receiver, &expected, &known);
        fs::write(
            site.base().join("remote").join(REMOTE_REF),
            format!("{parent}\n"),
        )
        .unwrap();
        expected["output"] = operations::fetch(&guest, &site, &receiver).unwrap();
        assert_eq!(expected["output"]["candidate"], parent);
        rejects("fetch returned an unexpected source tip", || {
            expectations::check(&guest, &site, &receiver, &expected, &known);
        });
    }
}
