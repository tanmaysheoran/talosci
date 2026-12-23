use super::*;

#[test]
fn r15_linked_worktree_failure_targets_the_common_store() {
    let site = Site::with_history(&[("a.txt", b"one\n")]);
    site.repo().branch_create("side", None).unwrap();
    let linked = site.base().join("linked");
    site.repo()
        .worktree_add(&linked, "side", false, false)
        .unwrap();
    site.stage(&[("staged.txt", b"pending\n")]);
    fs::write(linked.join("b.bin"), noise(5, 70_000)).unwrap();
    let side = TalosRepo::open(&linked).unwrap();
    side.add(&["b.bin".into()], &AddOptions::default()).unwrap();
    let main = site.state();
    let before = state(&side);
    let common = site
        .work()
        .canonicalize()
        .unwrap()
        .join(".talos/store/objects");

    let barrier = common.clone();
    let (error, _) = failing(
        &site.base(),
        Event::SyncDirectory,
        0,
        move |path| path.starts_with(&barrier),
        || commit(&side, "linked"),
    );
    assert!(error.storage_failure().unwrap().path().starts_with(&common));
    assert_eq!(state(&TalosRepo::open(&linked).unwrap()), before);
    assert_eq!(site.state(), main);

    let tip = commit(&side, "linked").unwrap();
    assert_eq!(site.repo().resolve_rev("side").unwrap(), tip);
    assert_eq!(site.repo().index.list_staging().unwrap().len(), 1);
    site.recovered();
}
