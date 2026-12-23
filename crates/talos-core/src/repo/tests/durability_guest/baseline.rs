use super::*;
use crate::remote::{LocalFsRemote, RemoteBackend};

pub(super) const EDITS: [(&str, &str); 2] = [("a.txt", "a2.txt"), ("dir/new.bin", "new.bin")];
pub(super) const INDEPENDENT_EDIT: &str = "independent.txt";

pub(super) fn write(guest: &Guest, site: &Site, files: &[(&str, &str)]) -> Vec<String> {
    for (path, fixture) in files {
        site.write(path, &guest.fixture(fixture));
    }
    files.iter().map(|(path, _)| path.to_string()).collect()
}

fn stage(guest: &Guest, site: &Site, files: &[(&str, &str)], raw: bool) {
    let paths = write(guest, site, files);
    let options = AddOptions {
        force_raw_cdc: raw,
        ..AddOptions::default()
    };
    site.repo().add(&paths, &options).unwrap();
}

fn history(guest: &Guest, site: &Site) {
    let repo = site.repo();
    write(guest, site, &[("tool.sh", "tool.sh")]);
    make_executable(&site.work().join("tool.sh"));
    repo.add(&["tool.sh".into()], &AddOptions::default())
        .unwrap();
    stage(
        guest,
        site,
        &[("a.txt", "a.txt"), ("data.bin", "data.bin")],
        false,
    );
    stage(guest, site, &[("cad/one.stl", "wing.stl")], true);
    commit(&repo, "base").unwrap();
    repo.branch_create("side", None).unwrap();
    repo.checkout("side", false, false).unwrap();
    stage(guest, site, &[("side.txt", "side.txt")], false);
    commit(&repo, "side").unwrap();
    repo.checkout("main", false, false).unwrap();
    stage(guest, site, &[("cad/two.stl", "wing.stl")], true);
    let input = repo
        .ingest_bytes("in.bin", &guest.fixture("receipt-in.bin"))
        .unwrap();
    let output = repo
        .ingest_bytes("out.bin", &guest.fixture("receipt-out.bin"))
        .unwrap();
    let id = repo
        .record_derivation(&receipt(input.artifact_id, output.artifact_id))
        .unwrap();
    repo.commit("receipt", None, ActorType::Human, vec![id], None, vec![])
        .unwrap();
    repo.merge("side", Some("Tester")).unwrap();
    repo.tag_create("light", None, None).unwrap();
    repo.branch_create(BRANCH, None).unwrap();
    repo.checkout(BRANCH, false, false).unwrap();
}

#[cfg(unix)]
fn make_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) {}

fn connect(repo: &mut TalosRepo, site: &Site) {
    let url = format!("file://{}", site.base().join("remote").display());
    repo.remote_add("origin", &url, None, None).unwrap();
}

pub(super) fn prepare(guest: &Guest) {
    let local = guest.site("local");
    fs::create_dir_all(local.work()).unwrap();
    TalosRepo::init(local.work(), true).unwrap();
    history(guest, &local);
    connect(&mut local.repo(), &local);
    local
        .repo()
        .push_local_remote("origin", Some(BRANCH))
        .unwrap();
    LocalFsRemote::open_or_create(local.base().join("ssh")).unwrap();
    let receiver = local.base().join("receiver");
    fs::create_dir(&receiver).unwrap();
    connect(&mut TalosRepo::init(&receiver, true).unwrap(), &local);
    let source = format!("file://{}", local.base().join("remote").display());
    TalosRepo::clone_subset(
        &source,
        &local.base().join("partial"),
        BRANCH,
        Some(1),
        true,
    )
    .unwrap();

    let derive = |name: &str| {
        let site = guest.site(name);
        fs::create_dir(site.base()).unwrap();
        local.copy_to(&site.base());
        site
    };
    let staged = derive("staged");
    stage(guest, &staged, &EDITS, false);
    crate::cas::atomic_write(
        &staged.work().join(INDEPENDENT_EDIT),
        &guest.fixture("independent.txt"),
    )
    .unwrap();

    let ahead = derive("ahead");
    stage(guest, &ahead, &EDITS, false);
    commit(&ahead.repo(), "ahead").unwrap();
    ahead
        .repo()
        .tag_create(TAG, None, Some("first release"))
        .unwrap();

    let rewritten = derive("rewritten");
    rewritten.repo().reset("HEAD~1", "hard").unwrap();
    stage(guest, &rewritten, &EDITS, false);
    commit(&rewritten.repo(), "rewritten").unwrap();

    let mut sites = serde_json::Map::new();
    let source_tip = LocalFsRemote::open(local.base().join("remote"))
        .get_ref(REMOTE_REF)
        .unwrap()
        .unwrap();
    assert_eq!(local.repo().read_head().unwrap().1, Some(source_tip));
    for name in ["local", "staged", "ahead", "rewritten"] {
        let site = guest.site(name);
        let mut repositories = serde_json::Map::new();
        for directory in ["work", "receiver", "partial"] {
            let repo = TalosRepo::open(site.base().join(directory)).unwrap();
            let report = serde_json::to_value(TalosRepo::fsck(&repo.root).unwrap()).unwrap();
            assert_eq!(report["errors"], json!([]));
            let mut entry = json!({"state": describe(&repo), "deferred": report["deferred"]});
            if name == "local" && directory == "receiver" {
                entry["source_tip"] = json!(source_tip);
            }
            repositories.insert(directory.into(), entry);
            let index = repo.index.connection();
            index
                .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
                .unwrap();
        }
        sites.insert(name.into(), repositories.into());
    }
    guest.emit("manifest", json!({ "sites": sites }));
}
