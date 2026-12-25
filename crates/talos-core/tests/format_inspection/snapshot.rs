use std::fs;

use talos_core::cas::Hash;
use talos_core::formats::{Confidence, Limits, ReferenceState, Status, WarningCode};
use talos_core::objects::{ActorType, ArtifactKind};
use talos_core::repo::{AddOptions, TalosRepo};

use super::support::warns;

const SCENE: &[u8] = b"//Maya ASCII 2024 scene\nrequires maya \"2024\";\n\
    file -rdi 1 -ns \"b\" -rfn \"bRN\" \"lib/bolt.ma\";\n";
const BOLT: &[u8] = b"//Maya ASCII 2023 scene\ncreateNode transform -n \"bolt\";\n";

fn commit(repo: &TalosRepo, paths: &[&str]) -> String {
    let paths: Vec<_> = paths.iter().map(|path| path.to_string()).collect();
    repo.add(&paths, &AddOptions::default()).unwrap();
    let author = Some("Fixture");
    repo.commit("Scene", author, ActorType::Human, vec![], None, vec![])
        .unwrap();
    repo.resolve_rev("HEAD").unwrap().to_hex()
}

#[test]
fn reports_are_pinned_to_the_requested_revision() {
    let temp = tempfile::tempdir().unwrap();
    let repo = TalosRepo::init(temp.path(), true).unwrap();
    fs::create_dir_all(temp.path().join("art/lib")).unwrap();
    fs::write(temp.path().join("art/car.ma"), SCENE).unwrap();
    let first = commit(&repo, &["art"]);
    fs::write(temp.path().join("art/lib/bolt.ma"), BOLT).unwrap();
    commit(&repo, &["art"]);
    fs::write(temp.path().join("art/car.ma"), b"edited in the workspace").unwrap();

    let old = repo.inspect_format_at_rev(&first, "art/car.ma").unwrap();
    assert_eq!(old.snapshot.as_deref(), Some(first.as_str()));
    assert_eq!(old.references[0].state, ReferenceState::Missing);
    let new = repo.inspect_format_at_rev("HEAD", "art/./car.ma").unwrap();
    assert_eq!(new.path, "art/car.ma");
    assert_eq!(new.references[0].path.as_deref(), Some("art/lib/bolt.ma"));
    assert_eq!(new.content_hash, Some(Hash::of_bytes(SCENE).to_hex()));
    assert_eq!(new.artifact_kind, Some(ArtifactKind::GenericText));
    assert_eq!(new.confidence, Confidence::Confirmed);

    assert!(repo.inspect_format_at_rev("HEAD", "art/none.ma").is_err());
    assert!(repo.inspect_format_at_rev("HEAD", "../car.ma").is_err());
    assert!(repo.inspect_format_at_rev("absent", "art/car.ma").is_err());
    let kept = fs::read(temp.path().join("art/car.ma")).unwrap();
    assert_eq!(kept, b"edited in the workspace");
}

#[test]
fn missing_content_and_size_limits_leave_only_name_hints() {
    let temp = tempfile::tempdir().unwrap();
    let repo = TalosRepo::init(temp.path(), true).unwrap();
    fs::write(temp.path().join("car.ma"), SCENE).unwrap();
    commit(&repo, &["car.ma"]);
    let small = Limits {
        input_bytes: 8,
        ..Limits::default()
    };
    let source = repo.load_inspection_source("HEAD", "car.ma", &small);
    let limited = source.unwrap().inspect();
    assert_eq!(limited.confidence, Confidence::Candidate);
    assert_eq!(limited.size_bytes, SCENE.len() as u64);
    assert!(warns(&limited, WarningCode::Limit));

    let layout = repo.load_layout(&Hash::of_bytes(SCENE)).unwrap();
    let chunk = repo.chunks().chunk_path(&layout.referenced_chunks()[0]);
    let framed = fs::read(&chunk).unwrap();
    fs::remove_file(&chunk).unwrap();
    let lazy = repo.inspect_format_at_rev("HEAD", "car.ma").unwrap();
    assert_eq!(lazy.status, Status::Unavailable);
    assert_eq!(lazy.candidates, ["native/maya-ascii"]);
    assert!(warns(&lazy, WarningCode::Lazy));
    assert!(!chunk.exists());

    let mut damaged = framed;
    *damaged.last_mut().unwrap() ^= 1;
    fs::write(&chunk, damaged).unwrap();
    assert!(repo.inspect_format_at_rev("HEAD", "car.ma").is_err());
}

#[cfg(unix)]
#[test]
fn symbolic_links_are_described_but_not_followed() {
    let temp = tempfile::tempdir().unwrap();
    let repo = TalosRepo::init(temp.path(), true).unwrap();
    fs::write(temp.path().join("car.ma"), SCENE).unwrap();
    std::os::unix::fs::symlink("car.ma", temp.path().join("alias.ma")).unwrap();
    commit(&repo, &["car.ma", "alias.ma"]);
    let report = repo.inspect_format_at_rev("HEAD", "alias.ma").unwrap();
    assert_eq!(report.confidence, Confidence::Candidate);
    assert_eq!(report.status, Status::Unavailable);
    assert!(warns(&report, WarningCode::BlockedReference));
}
