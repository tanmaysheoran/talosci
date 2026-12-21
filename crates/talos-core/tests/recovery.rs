use std::fs;

use rusqlite::{params, Connection};
use talos_core::cas::Hash;
use talos_core::index::GcPinKind;
use talos_core::objects::ActorType;
use talos_core::repo::{AddOptions, TalosRepo};

fn commit(repo: &TalosRepo, path: &str, content: &str) -> Hash {
    fs::write(repo.root().join(path), content).unwrap();
    repo.add(&[path.to_string()], &AddOptions::default())
        .unwrap();
    repo.commit(
        content,
        Some("Aero Engineer"),
        ActorType::Human,
        vec![],
        None,
        vec![],
    )
    .unwrap()
}

fn abandoned_snapshot(repo: &TalosRepo, name: &str) -> (Hash, Hash) {
    let parent = repo.read_head().unwrap().1.unwrap();
    repo.branch_create(name, None).unwrap();
    repo.checkout(name, false, false).unwrap();
    let abandoned = commit(repo, "experiment.txt", name);
    repo.checkout("main", false, false).unwrap();
    assert!(repo.branch_delete(name).is_err());
    repo.branch_delete_with_force(name, true).unwrap();
    (parent, abandoned)
}

#[test]
fn deleted_branch_is_recoverable_before_retention_expires() {
    let dir = tempfile::tempdir().unwrap();
    let repo = TalosRepo::init(dir.path(), false).unwrap();
    commit(&repo, "base.txt", "baseline");
    let (parent, abandoned) = abandoned_snapshot(&repo, "experiment");
    assert_eq!(repo.resolve_rev("HEAD@{1}").unwrap(), abandoned);
    assert_eq!(repo.resolve_rev("experiment@{0}~1").unwrap(), parent);
    assert_eq!(repo.resolve_rev("experiment@{0}^1").unwrap(), parent);
    assert_eq!(repo.resolve_rev("experiment@{0}^0").unwrap(), abandoned);
    assert!(repo.resolve_rev("experiment@{0}^2").is_err());
    let newest = &repo.reflog(Some("experiment"), false).unwrap()[0];
    assert_eq!(newest.operation, "branch_delete");
    assert_eq!(newest.old_snapshot, Some(abandoned));
    assert_eq!(newest.new_snapshot, None);
    assert_eq!(repo.gc(false).unwrap().snapshots_removed, 0);
    assert_eq!(
        repo.branch_create("recovered", Some("HEAD@{1}")).unwrap(),
        abandoned
    );
    repo.branch_delete_with_force("recovered", true).unwrap();
    assert!(repo.gc_with_options(false, true, false, &[]).is_err());

    let database = Connection::open(repo.talos_dir().join("index.sqlite")).unwrap();
    database
        .execute(
            "UPDATE gc_retention SET changed_at = 0 WHERE snapshot_id = ?1",
            [abandoned.to_hex()],
        )
        .unwrap();
    assert_eq!(repo.gc(true).unwrap().snapshots_removed, 1);
    assert_eq!(repo.gc(false).unwrap().snapshots_removed, 1);
    assert!(!repo.objects().exists(&abandoned));
    assert!(repo.resolve_rev("experiment@{0}").is_err());
    assert_eq!(
        repo.reflog(Some("experiment"), false).unwrap()[0].old_snapshot,
        Some(abandoned)
    );
    assert_eq!(repo.gc(false).unwrap().snapshots_removed, 0);
    assert!(repo.audit_verify().unwrap().valid);
}

#[test]
fn gc_preserves_live_tags_stashes_pins_and_hosted_roots() {
    let dir = tempfile::tempdir().unwrap();
    let repo = TalosRepo::init(dir.path(), false).unwrap();
    commit(&repo, "base.txt", "baseline");
    let (_, review) = abandoned_snapshot(&repo, "review");
    let (_, active_run) = abandoned_snapshot(&repo, "run");
    let (_, tag) = abandoned_snapshot(&repo, "tagged");
    let (base, stash) = abandoned_snapshot(&repo, "stashed");
    let (_, pin) = abandoned_snapshot(&repo, "transfer");
    let (_, garbage) = abandoned_snapshot(&repo, "garbage");
    repo.tag_create("v1", Some(&tag.to_hex()), Some("Engineering release"))
        .unwrap();
    repo.pin_gc("transfer", GcPinKind::Snapshot, &pin).unwrap();

    let workbench = repo.talos_dir().join("workbench");
    fs::create_dir(&workbench).unwrap();
    let reviews = Connection::open(workbench.join("collab.sqlite")).unwrap();
    reviews
        .execute_batch(
            "CREATE TABLE pull_requests(head_snapshot TEXT, base_snapshot TEXT, state TEXT)",
        )
        .unwrap();
    reviews
        .execute(
            "INSERT INTO pull_requests VALUES (?1, ?2, 'open')",
            params![review.to_hex(), base.to_hex()],
        )
        .unwrap();
    let runs = Connection::open(workbench.join("runs.sqlite")).unwrap();
    runs.execute_batch("CREATE TABLE runs(rev TEXT, state TEXT)")
        .unwrap();
    runs.execute(
        "INSERT INTO runs VALUES (?1, 'running')",
        [active_run.to_hex()],
    )
    .unwrap();
    let index = Connection::open(repo.talos_dir().join("index.sqlite")).unwrap();
    index.execute(
        "INSERT INTO stashes(base, staged, workspace, message, created_at) VALUES (?1, ?2, ?2, 'WIP', ?3)",
        params![base.to_hex(), stash.to_hex(), "2026-12-21T00:00:00Z"],
    ).unwrap();

    runs.execute("UPDATE runs SET rev = 'unreadable'", [])
        .unwrap();
    assert!(repo.gc_with_options(false, true, true, &[]).is_err());
    assert!(repo.objects().exists(&garbage));
    runs.execute("UPDATE runs SET rev = ?1", [active_run.to_hex()])
        .unwrap();
    repo.pin_gc("scratch", GcPinKind::Workspace, &base).unwrap();
    assert!(repo.gc_with_options(false, true, true, &[]).is_err());
    assert!(repo.objects().exists(&garbage));
    repo.unpin_gc("scratch").unwrap();
    assert_eq!(
        repo.gc_with_options(false, true, true, &[])
            .unwrap()
            .snapshots_removed,
        1
    );
    for id in [review, active_run, tag, stash, pin] {
        assert!(repo.objects().exists(&id));
    }
    assert!(!repo.objects().exists(&garbage));
}

#[test]
fn branch_rename_preserves_tracking_and_tags_cannot_be_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let repo = TalosRepo::init(dir.path(), false).unwrap();
    let base = commit(&repo, "base.txt", "baseline");
    repo.branch_create("experiment", None).unwrap();
    repo.checkout("experiment", false, false).unwrap();
    let tip = commit(&repo, "experiment.txt", "new geometry");
    repo.set_remote_ref("origin", "experiment", &base).unwrap();
    repo.branch_set_upstream("experiment", "origin", "experiment")
        .unwrap();
    assert_eq!(repo.branch_rename("experiment", "analysis").unwrap(), tip);
    assert_eq!(
        repo.read_head().unwrap(),
        (Some("analysis".into()), Some(tip))
    );
    assert!(repo.branch_upstream("experiment").unwrap().is_none());
    let tracking = repo.branch_tracking("analysis").unwrap().unwrap();
    assert_eq!((tracking.ahead, tracking.behind), (1, 0));
    assert_eq!(tracking.upstream.branch, "experiment");
    assert_eq!(repo.resolve_rev("experiment@{0}").unwrap(), tip);
    assert!(repo.branch_delete_with_force("analysis", true).is_err());
    repo.tag_create("v1", None, Some("Measured configuration"))
        .unwrap();
    assert!(repo.tag_create("v1", Some(&base.to_hex()), None).is_err());
    let tags = repo.tag_list().unwrap();
    assert_eq!(tags[0].target, tip);
    assert_eq!(
        tags[0].annotation.as_ref().unwrap().message,
        "Measured configuration"
    );
    repo.tag_delete("v1").unwrap();
    assert!(repo.resolve_rev("v1").is_err());
    assert_eq!(repo.resolve_rev("v1@{0}").unwrap(), tip);
}
