#![cfg(unix)]

use std::fs::{self, File};
use std::io::Write;
use std::os::unix::fs::{symlink, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;

use rusqlite::Connection;
use talos_core::cas::Hash;
use talos_core::objects::ActorType;
use talos_core::repo::{AddOptions, TalosRepo};
use talos_core::Result;

const LARGE: usize = 256 * 1024;
const SMALL: usize = 32 * 1024;

fn content(seed: u8, len: usize) -> Vec<u8> {
    let mut bytes = vec![0; len];
    blake3::Hasher::new()
        .update(&[seed])
        .finalize_xof()
        .fill(&mut bytes);
    bytes
}

fn commit(repo: &TalosRepo, message: &str) -> Hash {
    repo.add(&[".".into()], &AddOptions::default()).unwrap();
    commit_staged(repo, message)
}

fn commit_staged(repo: &TalosRepo, message: &str) -> Hash {
    repo.commit(
        message,
        Some("Engineer"),
        ActorType::Human,
        vec![],
        None,
        vec![],
    )
    .unwrap()
}

fn overwrite_keeping_stat(path: &Path, bytes: &[u8]) {
    let before = fs::metadata(path).unwrap();
    assert_eq!(before.len(), bytes.len() as u64);
    let mut file = File::options().write(true).open(path).unwrap();
    file.write_all(bytes).unwrap();
    file.set_modified(before.modified().unwrap()).unwrap();
    let after = fs::metadata(path).unwrap();
    assert_eq!(after.modified().unwrap(), before.modified().unwrap());
    assert_eq!(after.ino(), before.ino());
}

fn set_mode(path: &Path, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

struct Fixture {
    _dir: tempfile::TempDir,
    repo: TalosRepo,
    root: PathBuf,
    old: Hash,
    main: Hash,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let repo = TalosRepo::init(dir.path().join("work"), false).unwrap();
        let root = repo.root().to_path_buf();
        let write = |name: &str, seed, len| fs::write(root.join(name), content(seed, len)).unwrap();
        write("a.bin", 1, LARGE);
        write("fresh.bin", 2, LARGE);
        write("keep.bin", 3, LARGE);
        write("m.bin", 4, LARGE);
        write("z.bin", 5, SMALL);
        let old = commit(&repo, "old");
        repo.branch_create("old", None).unwrap();
        write("a.bin", 11, LARGE);
        fs::remove_file(root.join("fresh.bin")).unwrap();
        write("gone.bin", 12, LARGE);
        write("m.bin", 14, LARGE);
        write("z.bin", 15, SMALL);
        let main = commit(&repo, "main");
        Self {
            _dir: dir,
            repo,
            root,
            old,
            main,
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    fn assert_on_main(&self, edited: &str) {
        for _ in 0..2 {
            let repo = TalosRepo::open(&self.root).unwrap();
            assert_eq!(
                repo.read_head().unwrap(),
                (Some("main".into()), Some(self.main))
            );
            assert_eq!(repo.resolve_rev("old").unwrap(), self.old);
            assert!(repo.audit_verify().unwrap().valid);
        }
        assert!(!self.root.join(".talos/transition").exists());
        for (name, seed, len) in [
            ("a.bin", 11, LARGE),
            ("gone.bin", 12, LARGE),
            ("keep.bin", 3, LARGE),
            ("m.bin", 14, LARGE),
            ("z.bin", 15, SMALL),
        ] {
            if name != edited {
                assert!(
                    fs::read(self.path(name)).unwrap() == content(seed, len),
                    "{name}"
                );
            }
        }
        if edited != "fresh.bin" {
            assert!(!self.path("fresh.bin").exists());
        }
    }

    fn assert_on_old(&self) {
        assert_eq!(
            self.repo.read_head().unwrap(),
            (Some("old".into()), Some(self.old))
        );
        for (name, seed, len) in [
            ("a.bin", 1, LARGE),
            ("fresh.bin", 2, LARGE),
            ("keep.bin", 3, LARGE),
            ("m.bin", 4, LARGE),
            ("z.bin", 5, SMALL),
        ] {
            assert!(
                fs::read(self.path(name)).unwrap() == content(seed, len),
                "{name}"
            );
        }
        assert!(!self.path("gone.bin").exists());
        let status = self.repo.status().unwrap();
        assert!(status.modified.is_empty() && status.deleted.is_empty());
        assert!(status.untracked.is_empty() && status.staged.is_empty());
    }

    fn checkout_with_edit(&self, edit: impl FnOnce() + Send) -> Result<Hash> {
        let chunk = self
            .repo
            .chunks()
            .chunk_path(&Hash::of_bytes(&content(5, SMALL)));
        let framed = fs::read(&chunk).unwrap();
        let held = chunk.with_extension("held");
        fs::rename(&chunk, &held).unwrap();
        assert!(Command::new("mkfifo")
            .arg(&chunk)
            .status()
            .unwrap()
            .success());
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let mut reader = File::options().write(true).open(&chunk).unwrap();
                edit();
                fs::rename(&held, &chunk).unwrap();
                reader.write_all(&framed).unwrap();
            });
            self.repo.checkout("old", false, false)
        })
    }

    fn refuses_edit(&self, edited: &str, edit: impl FnOnce() + Send) {
        let error = self.checkout_with_edit(edit).unwrap_err().to_string();
        assert!(error.contains(edited), "{error}");
        self.assert_on_main(edited);
    }
}

#[test]
fn same_size_edits_with_restored_times_stop_replacements_and_removals() {
    for name in ["a.bin", "m.bin", "gone.bin"] {
        let site = Fixture::new();
        let path = site.path(name);
        let original = fs::read(&path).unwrap();
        let edit = content(99, LARGE);
        let untouched = fs::metadata(site.path("keep.bin")).unwrap().ino();
        site.refuses_edit(name, || overwrite_keeping_stat(&path, &edit));
        assert!(fs::read(&path).unwrap() == edit, "{name}");
        assert_eq!(
            fs::metadata(site.path("keep.bin")).unwrap().ino(),
            untouched
        );
        fs::write(&path, original).unwrap();
        site.repo.checkout("old", false, false).unwrap();
        site.assert_on_old();
    }
}

#[test]
fn an_edit_hidden_before_the_switch_is_refused_and_kept() {
    for name in ["a.bin", "m.bin", "gone.bin", "keep.bin"] {
        let site = Fixture::new();
        let edit = content(98, LARGE);
        overwrite_keeping_stat(&site.path(name), &edit);
        assert!(site.repo.status().unwrap().modified.is_empty());
        let error = site.repo.checkout("old", false, false).unwrap_err();
        assert!(error.to_string().contains(name), "{error}");
        site.assert_on_main(name);
        assert!(fs::read(site.path(name)).unwrap() == edit);
    }
}

#[test]
fn mode_type_and_name_changes_after_preparation_are_kept() {
    let site = Fixture::new();
    let path = site.path("a.bin");
    site.refuses_edit("a.bin", || set_mode(&path, 0o755));
    assert!(fs::read(&path).unwrap() == content(11, LARGE));
    assert_ne!(fs::metadata(&path).unwrap().mode() & 0o111, 0);

    let site = Fixture::new();
    let path = site.path("a.bin");
    site.refuses_edit("a.bin", || {
        fs::remove_file(&path).unwrap();
        symlink("keep.bin", &path).unwrap();
    });
    assert_eq!(fs::read_link(&path).unwrap(), Path::new("keep.bin"));

    let site = Fixture::new();
    let path = site.path("a.bin");
    site.refuses_edit("a.bin", || {
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        fs::write(path.join("part"), b"nested").unwrap();
    });
    assert_eq!(fs::read(path.join("part")).unwrap(), b"nested");

    let site = Fixture::new();
    let path = site.path("a.bin");
    let moved = site.path("renamed.bin");
    site.refuses_edit("a.bin", || fs::rename(&path, &moved).unwrap());
    assert!(!path.exists());
    assert!(fs::read(&moved).unwrap() == content(11, LARGE));

    let site = Fixture::new();
    let path = site.path("gone.bin");
    site.refuses_edit("gone.bin", || fs::remove_file(&path).unwrap());
    assert!(!path.exists());

    let site = Fixture::new();
    let path = site.path("fresh.bin");
    let error = site
        .checkout_with_edit(|| fs::write(&path, b"untracked").unwrap())
        .unwrap_err();
    assert!(error.to_string().contains("external edit at fresh.bin"));
    for _ in 0..2 {
        let error = TalosRepo::open(&site.root).err().unwrap();
        assert!(error.to_string().contains("external edit at fresh.bin"));
        assert_eq!(fs::read(&path).unwrap(), b"untracked");
    }
    let aside = site.path("aside.bin");
    fs::rename(&path, &aside).unwrap();
    site.assert_on_main("");
    assert_eq!(fs::read(&aside).unwrap(), b"untracked");
}

#[test]
fn an_undisturbed_switch_round_trips() {
    let site = Fixture::new();
    let kept = fs::metadata(site.path("keep.bin")).unwrap();
    site.checkout_with_edit(|| {}).unwrap();
    site.assert_on_old();
    let after = fs::metadata(site.path("keep.bin")).unwrap();
    assert_eq!(
        (kept.ino(), kept.mtime_nsec()),
        (after.ino(), after.mtime_nsec())
    );
    site.repo.checkout("main", false, false).unwrap();
    site.assert_on_main("");
}

#[test]
fn an_unreadable_outgoing_artifact_falls_back_to_inspection() {
    let site = Fixture::new();
    let tree = site.repo.snapshot_tree("main").unwrap();
    let entry = tree.entries.iter().find(|e| e.path == "a.bin").unwrap();
    fs::remove_file(site.repo.objects().object_path(&entry.artifact_id)).unwrap();
    site.repo.checkout("old", false, false).unwrap();
    site.assert_on_old();
}

#[test]
fn forced_switches_discard_tracked_edits_only() {
    let site = Fixture::new();
    overwrite_keeping_stat(&site.path("a.bin"), &content(97, LARGE));
    fs::write(site.path("m.bin"), b"visible edit").unwrap();
    fs::remove_file(site.path("keep.bin")).unwrap();
    set_mode(&site.path("z.bin"), 0o755);
    let error = site.repo.checkout("old", false, false).unwrap_err();
    assert!(error.to_string().contains("uncommitted changes"));
    site.repo.checkout("old", false, true).unwrap();
    site.assert_on_old();
    assert_eq!(fs::metadata(site.path("z.bin")).unwrap().mode() & 0o111, 0);

    fs::write(site.path("gone.bin"), b"mine").unwrap();
    let error = site.repo.checkout("main", false, true).unwrap_err();
    assert!(error.to_string().contains("untracked file"));
    assert_eq!(fs::read(site.path("gone.bin")).unwrap(), b"mine");
    assert_eq!(site.repo.read_head().unwrap().1, Some(site.old));
}

#[test]
fn another_owner_and_a_dirty_index_block_the_switch() {
    let site = Fixture::new();
    site.repo.lock("a.bin", Some("Other"), "editing").unwrap();
    let error = site.repo.checkout("old", false, false).unwrap_err();
    assert!(error.to_string().contains("Other"), "{error}");
    site.assert_on_main("");
    site.repo.unlock("a.bin", true).unwrap();

    fs::write(site.path("a.bin"), content(96, LARGE)).unwrap();
    site.repo
        .add(&["a.bin".into()], &AddOptions::default())
        .unwrap();
    assert!(site.repo.checkout("old", false, false).is_err());
    site.assert_on_main("a.bin");
    assert_eq!(site.repo.status().unwrap().staged.len(), 1);
}

#[test]
fn mode_changes_and_directory_swaps_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let repo = TalosRepo::init(dir.path(), false).unwrap();
    let root = repo.root().to_path_buf();
    let tool = root.join("tool.bin");
    let node = root.join("node");
    fs::write(&tool, content(1, LARGE)).unwrap();
    fs::write(&node, content(2, LARGE)).unwrap();
    commit(&repo, "file");
    repo.branch_create("old", None).unwrap();
    set_mode(&tool, 0o755);
    fs::remove_file(&node).unwrap();
    fs::create_dir(&node).unwrap();
    fs::write(node.join("child"), content(3, LARGE)).unwrap();
    commit(&repo, "directory");

    for _ in 0..2 {
        repo.checkout("old", false, false).unwrap();
        assert_eq!(fs::metadata(&tool).unwrap().mode() & 0o111, 0);
        assert!(fs::read(&node).unwrap() == content(2, LARGE));
        repo.checkout("main", false, false).unwrap();
        assert_ne!(fs::metadata(&tool).unwrap().mode() & 0o111, 0);
        assert!(fs::read(node.join("child")).unwrap() == content(3, LARGE));
    }

    fs::write(node.join("notes"), b"untracked").unwrap();
    let error = repo.checkout("old", false, false).unwrap_err();
    assert!(error.to_string().contains("path collision at node"));
    assert_eq!(fs::read(node.join("notes")).unwrap(), b"untracked");
    assert!(fs::read(node.join("child")).unwrap() == content(3, LARGE));
}

#[test]
fn sparse_and_lazy_removals_check_the_bytes_they_remove() {
    let site = Fixture::new();
    overwrite_keeping_stat(&site.path("m.bin"), &content(95, LARGE));
    let keep = ["a.bin".to_string()];
    let error = site.repo.set_sparse_patterns(&keep).unwrap_err();
    assert!(error.to_string().contains("m.bin"));
    site.assert_on_main("m.bin");
    assert!(site.repo.sparse_patterns().unwrap().is_empty());
    fs::write(site.path("m.bin"), content(14, LARGE)).unwrap();
    site.repo.set_sparse_patterns(&keep).unwrap();
    assert!(!site.path("m.bin").exists() && site.path("a.bin").exists());
    assert_eq!(site.repo.status().unwrap().modified.len(), 0);
    site.repo.set_sparse_patterns(&[]).unwrap();
    site.assert_on_main("");

    let model = site.path("model.bin");
    fs::write(&model, content(20, LARGE)).unwrap();
    let lazy = AddOptions {
        lazy: true,
        ..AddOptions::default()
    };
    site.repo.add(&["model.bin".into()], &lazy).unwrap();
    let tip = commit_staged(&site.repo, "lazy model");
    let edit = content(94, LARGE);
    overwrite_keeping_stat(&model, &edit);
    assert!(site.repo.checkout("main", true, false).is_err());
    assert!(fs::read(&model).unwrap() == edit);
    fs::write(&model, content(20, LARGE)).unwrap();
    site.repo.checkout("main", true, false).unwrap();
    assert!(!model.exists());
    assert_eq!(site.repo.read_head().unwrap().1, Some(tip));
    assert_eq!(site.repo.status().unwrap().lazy_unhydrated, ["model.bin"]);
    site.repo.checkout("old", true, false).unwrap();
    site.assert_on_old();
}

#[test]
fn linked_worktrees_guard_their_own_files() {
    let site = Fixture::new();
    let linked = tempfile::tempdir().unwrap();
    site.repo
        .worktree_add(linked.path(), "old", false, false)
        .unwrap();
    let other = TalosRepo::open(linked.path()).unwrap();
    let file = other.root().join("a.bin");
    let edit = content(93, LARGE);
    overwrite_keeping_stat(&file, &edit);
    let main = site.main.to_hex();
    assert!(other.checkout(&main, false, false).is_err());
    assert!(fs::read(&file).unwrap() == edit);
    assert_eq!(other.read_head().unwrap().1, Some(site.old));
    site.assert_on_main("");
    fs::write(&file, content(1, LARGE)).unwrap();
    other.checkout(&main, false, false).unwrap();
    assert!(fs::read(&file).unwrap() == content(11, LARGE));
}

#[test]
fn a_journaled_expectation_never_replaces_an_unmoved_edit() {
    let site = Fixture::new();
    let transition = site.root.join(".talos/transition");
    fs::create_dir(&transition).unwrap();
    fs::rename(site.path("gone.bin"), transition.join("old-0")).unwrap();
    fs::write(transition.join("new-1"), content(1, LARGE)).unwrap();
    let edit = content(92, LARGE);
    overwrite_keeping_stat(&site.path("a.bin"), &edit);
    let journal = serde_json::json!({
        "state": {"HEAD": fs::read_to_string(site.root.join(".talos/HEAD")).unwrap()},
        "changes": [
            {"path": "gone.bin", "before": Hash::of_bytes(&content(12, LARGE)), "after": null},
            {
                "path": "a.bin",
                "before": Hash::of_bytes(&content(11, LARGE)),
                "after": Hash::of_bytes(&content(1, LARGE)),
            },
        ],
    });
    fs::write(transition.join("journal.json"), journal.to_string()).unwrap();
    Connection::open(site.root.join(".talos/index.sqlite"))
        .unwrap()
        .execute("DELETE FROM workspace_commit", [])
        .unwrap();
    site.assert_on_main("a.bin");
    assert!(fs::read(site.path("a.bin")).unwrap() == edit);
}

#[cfg(target_os = "linux")]
#[test]
fn each_original_is_read_once_per_switch() {
    const SIZE: usize = 4 * 1024 * 1024;
    const SLACK: u64 = 512 * 1024;
    let read_bytes = || -> u64 {
        fs::read_to_string("/proc/thread-self/io")
            .unwrap()
            .lines()
            .find_map(|line| line.strip_prefix("rchar: "))
            .unwrap()
            .parse()
            .unwrap()
    };
    let dir = tempfile::tempdir().unwrap();
    let repo = TalosRepo::init(dir.path(), false).unwrap();
    let write = |name: &str, bytes: &[u8]| fs::write(repo.root().join(name), bytes).unwrap();
    write("changed.bin", b"small");
    write("unchanged.bin", &content(1, SIZE));
    commit(&repo, "old");
    repo.branch_create("old", None).unwrap();
    write("changed.bin", &content(2, SIZE));
    write("removed.bin", &content(3, SIZE));
    commit(&repo, "main");

    let start = read_bytes();
    repo.checkout("old", false, false).unwrap();
    let read = read_bytes() - start;
    let floor = 3 * SIZE as u64;
    assert!(
        (floor..floor + SLACK).contains(&read),
        "read {read} bytes to guard {floor} bytes"
    );

    let start = read_bytes();
    repo.checkout("old", false, false).unwrap();
    let read = read_bytes() - start;
    let floor = SIZE as u64;
    assert!(
        (floor..floor + SLACK).contains(&read),
        "read {read} bytes to guard {floor} unchanged bytes"
    );
}
