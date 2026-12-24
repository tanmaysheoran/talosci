use rusqlite::Connection;

use super::expectations::{Fixtures, Verified};
use super::*;

fn inspect(root: &Path) -> Value {
    let control = root.join(".talos");
    let scratch = tempfile::tempdir().unwrap();
    let copy = scratch.path().join("index.sqlite");
    fs::copy(control.join("index.sqlite"), &copy).unwrap();
    let wal = control.join("index.sqlite-wal");
    if wal.exists() {
        fs::copy(&wal, scratch.path().join("index.sqlite-wal")).unwrap();
    }
    let index = Connection::open(&copy).unwrap();
    let text = |query: &str| -> String { index.query_row(query, [], |row| row.get(0)).unwrap() };
    let count = |query: &str| -> i64 { index.query_row(query, [], |row| row.get(0)).unwrap() };
    json!({
        "head": fs::read_to_string(control.join("HEAD")).unwrap(),
        "journal": control.join("transition/journal.json").exists(),
        "wal_bytes": fs::metadata(wal).map_or(0, |meta| meta.len()),
        "quick_check": text("PRAGMA quick_check"),
        "integrity_check": text("PRAGMA integrity_check"),
        "workspace_marker": count("SELECT COUNT(*) FROM workspace_commit"),
        "snapshots": count("SELECT COUNT(*) FROM snapshots")
    })
}

fn reopen(guest: &Guest, root: &Path) -> Value {
    let repo = TalosRepo::open(root).unwrap();
    drop(repo.write_lock().unwrap());
    if guest.case == "C12" {
        expectations::check_rolled_back_workspace(guest, root);
    }
    describe(&repo)
}

fn leftovers(site: &Site) -> Vec<String> {
    walkdir::WalkDir::new(site.base())
        .into_iter()
        .map(|entry| entry.unwrap())
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(".tmp"))
        .map(|entry| {
            let path = entry.path().strip_prefix(site.base()).unwrap();
            path.display().to_string()
        })
        .collect()
}

fn stale_locks(site: &Site) -> Vec<PathBuf> {
    fs::read_dir(site.base().join("remote/.talos-sync/locks"))
        .map(|locks| locks.map(|lock| lock.unwrap().path()).collect())
        .unwrap_or_default()
}

fn missing(repo: &TalosRepo, allowed: &BTreeSet<String>) -> Vec<String> {
    let mut missing = BTreeSet::new();
    for id in protected_objects(repo, &repo.promises().unwrap()) {
        if repo.objects.get::<Value>(&id).is_err() {
            missing.insert(format!("object {id}"));
        }
        let Ok(artifact) = repo.get_artifact(&id) else {
            continue;
        };
        match repo.load_layout(&artifact.content_hash) {
            Ok(layout) => {
                for chunk in layout.referenced_chunks() {
                    if repo.chunks.get(&chunk).is_err() {
                        missing.insert(format!("chunk {chunk}"));
                    }
                }
            }
            Err(_) => {
                missing.insert(format!("layout {}", artifact.content_hash));
            }
        }
    }
    missing.difference(allowed).cloned().collect()
}

pub(super) fn restore(guest: &Guest) {
    let expected = guest.expected();
    let known = Fixtures::load(guest, &expected);
    let mut verified = Verified::default();
    for (name, repositories) in expected["sites"].as_object().unwrap() {
        for (directory, manifest) in repositories.as_object().unwrap() {
            let repo = TalosRepo::open(guest.site(name).base().join(directory)).unwrap();
            assert_eq!(describe(&repo), manifest["state"]);
            let report = serde_json::to_value(TalosRepo::fsck(&repo.root).unwrap()).unwrap();
            assert_eq!(report["errors"], json!([]));
            assert_eq!(report["deferred"], manifest["deferred"]);
            if directory != "partial" {
                known.history(&repo, &mut verified);
            }
        }
    }
    guest.emit(
        "restored",
        json!({"verified_files": verified.files, "verified_bytes": verified.bytes}),
    );
}

pub(super) fn verify(guest: &Guest) {
    let expected = guest.expected();
    let scenario = scenarios::scenario(&guest.case);
    let site = guest.site(scenario.site);
    let root = site.base().join(scenario.repository);
    let raw = inspect(&root);
    guest.emit(
        "inspected",
        json!({"raw": raw, "leftovers": leftovers(&site)}),
    );
    assert_eq!(raw["quick_check"], "ok");
    assert_eq!(raw["integrity_check"], "ok");
    if guest.case == "C12" {
        assert_eq!(raw["journal"], true);
        assert_eq!(raw["workspace_marker"], 0);
    }

    assert_eq!(
        reopen(guest, &root),
        reopen(guest, &root),
        "recovery is not idempotent"
    );
    assert!(!root.join(".talos/transition").exists());
    if guest.case == "C23" {
        fs::remove_dir_all(site.base().join("scratch")).unwrap();
    }
    let repo = TalosRepo::open(&root).unwrap();
    let known = Fixtures::load(guest, &expected);
    let (selected, mut verified) = expectations::check(guest, &site, &repo, &expected, &known);

    let report = serde_json::to_value(TalosRepo::fsck(&root).unwrap()).unwrap();
    let errors: BTreeSet<String> = serde_json::from_value(report["errors"].clone()).unwrap();
    let explained = loose_references(&repo);
    let unexpected: Vec<&String> = errors.difference(&explained).collect();
    let deferred: BTreeSet<String> = serde_json::from_value(report["deferred"].clone()).unwrap();
    let allowed = expectations::deferred(&repo, &expected);
    let required_missing = missing(&repo, &allowed);
    guest.emit(
        "integrity",
        json!({
            "report": report, "orphan_explanations": explained, "unexpected": unexpected,
            "expected_deferred": allowed, "stale_locks": stale_locks(&site),
            "required_missing": required_missing
        }),
    );
    assert!(
        unexpected.is_empty(),
        "unexplained integrity errors: {unexpected:?}"
    );
    assert_eq!(deferred, allowed);
    assert_eq!(required_missing, Vec::<String>::new());
    let published = !matches!(
        guest.case.as_str(),
        "C01" | "C02" | "C03" | "C04" | "C05" | "C07"
    ) && !matches!(guest.case.as_str(), "C10" | "C11" | "C12");
    if published {
        assert!(
            errors.is_empty(),
            "acknowledged state has integrity errors: {errors:?}"
        );
    }
    if scenario.repository != "partial" {
        known.history(&repo, &mut verified);
    }
    guest.emit(
        "verified",
        json!({
            "recovered_tip": selected, "verified_files": verified.files,
            "verified_bytes": verified.bytes
        }),
    );
    drop(repo);
    retry(guest, &scenario, &site, &known);
}

fn retry(guest: &Guest, scenario: &scenarios::Scenario, site: &Site, known: &Fixtures) {
    let copy = guest.site("retry");
    fs::create_dir(copy.base()).unwrap();
    site.copy_to(&copy.base());
    let repo = TalosRepo::open(copy.base().join(scenario.repository)).unwrap();
    let interrupted = matches!(
        guest.case.as_str(),
        "C01"
            | "C02"
            | "C03"
            | "C04"
            | "C05"
            | "C07"
            | "C10"
            | "C11"
            | "C12"
            | "C16"
            | "C17"
            | "C18"
            | "C25"
            | "C26"
            | "C27"
            | "C28"
            | "C29"
            | "C30"
            | "C31"
            | "C32"
    );
    let locks = stale_locks(&copy);
    if interrupted {
        if !locks.is_empty() {
            let error = (scenario.run)(guest, &copy, &repo).unwrap_err();
            assert!(
                error.to_string().contains("locked by another writer"),
                "{error}"
            );
            for lock in &locks {
                fs::remove_dir_all(lock).unwrap();
            }
        }
        (scenario.run)(guest, &copy, &repo).unwrap();
        if matches!(
            guest.case.as_str(),
            "C25" | "C26" | "C27" | "C28" | "C29" | "C30" | "C31" | "C32"
        ) {
            transfers::check_chunks(guest, &repo, &mut Verified::default(), true);
        }
    }
    let mut verified = Verified::default();
    let collected = scenario.repository == "work";
    if collected {
        repo.gc_with_options(false, true, true, &[]).unwrap();
        known.history(&repo, &mut verified);
        assert_eq!(TalosRepo::fsck(&repo.root).unwrap().errors, BTreeSet::new());
    }
    guest.emit(
        "retried",
        json!({
            "repeated": interrupted, "collected": collected, "cleared_locks": locks.len(),
            "verified_files": verified.files
        }),
    );
}

pub(super) fn remove_required_chunk(guest: &Guest) {
    let site = guest.site(scenarios::scenario(&guest.case).site);
    let repo = site.repo();
    let layout = repo
        .load_layout(&Hash::of_bytes(&guest.fixture("data.bin")))
        .unwrap();
    let chunk = layout.referenced_chunks()[0];
    fs::remove_file(repo.chunks.chunk_path(&chunk)).unwrap();
    guest.emit("damaged", json!({"chunk": chunk}));
}
