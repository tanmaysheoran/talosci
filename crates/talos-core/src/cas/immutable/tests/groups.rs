use std::collections::BTreeSet;
use std::thread;

use super::*;
use crate::cas::durability::GroupInstall;
use crate::cas::store::verify_frame;

type Member = (Hash, Vec<u8>);

fn raw(bytes: &[u8]) -> Vec<u8> {
    [&[0_u8][..], bytes].concat()
}

fn page(payloads: &[Vec<u8>]) -> Vec<Member> {
    payloads
        .iter()
        .map(|bytes| (Hash::of_bytes(bytes), raw(bytes)))
        .collect()
}

fn three() -> Vec<Member> {
    page(&[b"one".to_vec(), b"two".to_vec(), b"three".to_vec()])
}

fn paths(stores: &Stores, members: &[Member]) -> Vec<PathBuf> {
    members
        .iter()
        .map(|(hash, _)| stores.chunks.chunk_path(hash))
        .collect()
}

fn visible(files: &[PathBuf]) -> Vec<bool> {
    files.iter().map(|file| file.exists()).collect()
}

fn install(stores: &Stores, members: &[Member]) -> Result<GroupInstall> {
    let files: Vec<(PathBuf, &[u8])> = members
        .iter()
        .map(|(hash, framed)| (stores.chunks.chunk_path(hash), framed.as_slice()))
        .collect();
    stores
        .chunks
        .immutable_root()
        .put_group(&files, |index, framed| {
            verify_frame(framed, &members[index].0)
        })
}

fn rejected(outcome: Result<GroupInstall>) -> (usize, bool) {
    let rejection = outcome.unwrap().unwrap_err();
    (rejection.index, rejection.conflict)
}

fn confirmed(record: &Record) -> bool {
    record.event == Event::GroupConfirmed && record.outcome == Outcome::Succeeded
}

fn assert_confirmed(records: &[Record], stores: &Stores, members: &[Member]) {
    for file in paths(stores, members) {
        check_durable(records, stores.chunks.root(), &file, confirmed)
            .unwrap_or_else(|reason| panic!("{}: {reason}", file.display()));
    }
}

fn assert_only_chunks(stores: &Stores) {
    for entry in walkdir::WalkDir::new(stores.chunks.root()) {
        let entry = entry.unwrap();
        let chunk = entry.path().extension().is_some_and(|kind| kind == "chk");
        assert!(entry.file_type().is_dir() || chunk, "{:?}", entry.path());
    }
}

fn final_barriers(records: &[Record]) -> Vec<PathBuf> {
    let installed = records
        .iter()
        .position(|record| record.event == Event::GroupInstalled)
        .expect("every member was visited");
    records[installed..]
        .iter()
        .filter(|record| {
            record.event == Event::SyncDirectory && record.outcome == Outcome::Succeeded
        })
        .map(|record| record.path.clone())
        .collect()
}

fn directories(stores: &Stores, files: &[PathBuf]) -> BTreeSet<PathBuf> {
    let root = stores.chunks.root();
    files
        .iter()
        .flat_map(|file| {
            file.ancestors()
                .skip(1)
                .take_while(move |dir| dir.starts_with(root))
        })
        .map(Path::to_path_buf)
        .collect()
}

#[test]
fn g01_every_member_is_covered_by_one_final_barrier_per_directory() {
    let siblings: BTreeSet<Vec<u8>> = shard_siblings().into_iter().collect();
    let siblings: Vec<Vec<u8>> = siblings.into_iter().collect();
    let mut members = page(&siblings);
    let source = Stores::new();
    let packed = source.chunks.put(&[0; 4096]).unwrap().hash;
    members.push((packed, source.chunks.get_framed(&packed).unwrap()));

    let stores = Stores::new();
    let reused = stores.chunks.put(&siblings[1]).unwrap().hash;
    let files = paths(&stores, &members);
    let trace = stores.trace();
    for fresh in [true, false] {
        let expected: Vec<bool> = members
            .iter()
            .map(|(hash, _)| fresh && *hash != reused)
            .collect();
        assert_eq!(install(&stores, &members).unwrap(), Ok(expected));
        let records = trace.take();
        assert_confirmed(&records, &stores, &members);
        let synced = final_barriers(&records);
        let required = directories(&stores, &files);
        assert_eq!(synced.len(), required.len());
        assert_eq!(BTreeSet::from_iter(synced), required);
    }
    for ((_, framed), file) in members.iter().zip(&files) {
        assert_eq!(&fs::read(file).unwrap(), framed);
    }
    assert_only_chunks(&stores);
}

#[test]
fn g02_failures_report_their_step_and_a_replay_confirms_the_visible_prefix() {
    let members = three();
    let stages = [
        (Event::WriteTemp, StoragePhase::WriteTemp, false),
        (Event::SyncFile, StoragePhase::SyncFile, false),
        (Event::Install, StoragePhase::Install, false),
        (Event::OpenDirectory, StoragePhase::OpenDirectory, true),
        (Event::SyncDirectory, StoragePhase::SyncParent, true),
        (Event::SyncDirectory, StoragePhase::SyncAncestor, true),
    ];
    for (event, phase, installed) in stages {
        for code in [EIO, 28, 95] {
            let mut stores = Stores::new();
            let files = paths(&stores, &members);
            for file in &files {
                fs::create_dir_all(file.parent().unwrap()).unwrap();
            }
            let target = match phase {
                StoragePhase::SyncAncestor => stores.chunks.root().to_path_buf(),
                StoragePhase::OpenDirectory | StoragePhase::SyncParent => {
                    files[2].parent().unwrap().to_path_buf()
                }
                _ => files[2].clone(),
            };
            let trace = stores.trace();
            let fault = target.clone();
            trace.always(event, Action::Fail(code), move |path| path == fault);
            for _ in 0..2 {
                let error = install(&stores, &members).unwrap_err();
                let failure = error.storage_failure().expect("typed storage failure");
                assert_eq!((failure.phase(), failure.path()), (phase, target.as_path()));
                assert_eq!(failure.os_code(), Some(code));
                assert_eq!(failure.installed(), installed);
                assert_eq!(visible(&files), [true, true, installed]);
                assert!(!trace.take().iter().any(confirmed));
                stores.reopen();
            }
            trace.clear_rules();
            let replayed = install(&stores, &members).unwrap();
            assert_eq!(replayed, Ok(vec![false, false, !installed]));
            assert_confirmed(&trace.take(), &stores, &members);
            assert_only_chunks(&stores);
        }
    }
}

#[test]
fn g03_an_interrupted_new_shard_is_established_again() {
    let members = three();
    let stores = Stores::new();
    let files = paths(&stores, &members);
    let trace = stores.trace();
    trace.once(Event::SyncDirectory, Action::Fail(EIO), {
        let shard = files[1].parent().unwrap().to_path_buf();
        move |path| path == shard
    });
    let error = install(&stores, &members).unwrap_err();
    assert!(!error.storage_failure().unwrap().installed());
    assert_eq!(visible(&files), [true, false, false]);
    assert!(!trace.take().iter().any(confirmed));
    let replayed = install(&stores, &members).unwrap();
    assert_eq!(replayed, Ok(vec![false, true, true]));
    assert_confirmed(&trace.take(), &stores, &members);
}

#[test]
fn g04_a_rejection_confirms_its_prefix_and_never_hides_a_failed_barrier() {
    let members = three();
    for refused in 0..members.len() {
        let mut damaged = members.clone();
        damaged[refused].1 = raw(b"damaged");
        let stores = Stores::new();
        let files = paths(&stores, &members);
        let trace = stores.trace();
        assert_eq!(rejected(install(&stores, &damaged)), (refused, false));
        assert_confirmed(&trace.take(), &stores, &members[..refused]);
        let prefix: Vec<bool> = (0..3).map(|position| position < refused).collect();
        assert_eq!(visible(&files), prefix);
        let remaining: Vec<bool> = prefix.iter().map(|held| !held).collect();
        assert_eq!(install(&stores, &members).unwrap(), Ok(remaining));

        let root = stores.chunks.root().to_path_buf();
        trace.always(Event::SyncDirectory, Action::Fail(EIO), move |path| {
            path == root
        });
        let outcome = install(&stores, &damaged);
        if refused == 0 {
            assert_eq!(rejected(outcome), (0, true));
        } else {
            assert!(outcome.unwrap_err().storage_failure().is_some());
        }
    }
}

#[test]
fn g05_existing_bytes_must_match_exactly_and_still_verify() {
    let bytes = vec![7; 4096];
    let members = page(&[b"one".to_vec(), bytes.clone()]);
    let stores = Stores::new();
    let file = stores.chunks.chunk_path(&members[1].0);
    stores.chunks.put(&bytes).unwrap();
    let winner = fs::read(&file).unwrap();
    assert_ne!(winner, members[1].1);
    assert_eq!(rejected(install(&stores, &members)), (1, true));
    assert_eq!(fs::read(&file).unwrap(), winner);

    let mut damaged = members.clone();
    damaged[1].1 = raw(b"damaged");
    fs::write(&file, &damaged[1].1).unwrap();
    assert!(matches!(
        install(&stores, &damaged),
        Err(TalosError::ChunkCorrupted { .. })
    ));
    assert_eq!(rejected(install(&stores, &members)), (1, true));
    assert_eq!(fs::read(&file).unwrap(), damaged[1].1);
}

#[test]
fn g06_a_racing_winner_is_confirmed_or_refused_and_never_replaced() {
    let bytes = vec![7; 4096];
    for identical in [true, false] {
        let members = page(&[b"one".to_vec(), bytes.clone()]);
        let (hash, framed) = &members[1];
        let stores = Stores::new();
        let file = stores.chunks.chunk_path(hash);
        let trace = stores.trace();
        let gate = trace.pause(Event::SyncFile, {
            let file = file.clone();
            move |path| path == file
        });
        thread::scope(|scope| {
            let group = scope.spawn(|| (install(&stores, &members), thread::current().id()));
            gate.wait_reached();
            if identical {
                stores.chunks.put_framed_verified(hash, framed).unwrap();
            } else {
                stores.chunks.put(&bytes).unwrap();
            }
            let winner = fs::read(&file).unwrap();
            gate.release();
            let (outcome, writer) = group.join().unwrap();
            let mut own = trace.take();
            own.retain(|record| record.writer == writer);
            if identical {
                assert_eq!(outcome.unwrap(), Ok(vec![true, false]));
                assert_confirmed(&own, &stores, &members);
            } else {
                assert_eq!(rejected(outcome), (1, true));
                assert_confirmed(&own, &stores, &members[..1]);
            }
            assert_eq!(fs::read(&file).unwrap(), winner);
        });
        assert_only_chunks(&stores);
    }
}

#[test]
fn g07_a_corrupt_racing_winner_is_not_an_alternate_encoding() {
    let stores = Stores::new();
    let members = three();
    let files = paths(&stores, &members);
    let trace = stores.trace();
    let gate = trace.pause(Event::SyncFile, {
        let file = files[2].clone();
        move |path| path == file
    });
    thread::scope(|scope| {
        let group = scope.spawn(|| install(&stores, &members));
        gate.wait_reached();
        fs::write(&files[2], raw(b"corrupt winner")).unwrap();
        gate.release();
        assert_eq!(rejected(group.join().unwrap()), (2, false));
    });
    assert_confirmed(&trace.take(), &stores, &members[..2]);
    assert_eq!(fs::read(&files[2]).unwrap(), raw(b"corrupt winner"));
    assert_only_chunks(&stores);
}
