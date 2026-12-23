use std::thread;

use super::*;

fn matches(path: &Path) -> impl Fn(&Path) -> bool + Send + Sync + 'static {
    let expected = path.to_path_buf();
    move |path| path == expected
}

#[test]
fn d14_losing_installer_confirms_the_winner() {
    for writer in WRITERS {
        let stores = Stores::new();
        let trace = stores.trace();
        let path = writer.path(&stores);
        let gate = trace.pause(Event::SyncFile, matches(&path));
        thread::scope(|scope| {
            let loser = scope.spawn(|| {
                writer.put(&stores).unwrap();
                thread::current().id()
            });
            gate.wait_reached();
            writer.put(&stores).unwrap();
            gate.release();
            let loser = loser.join().unwrap();
            let own: Vec<_> = trace
                .take()
                .into_iter()
                .filter(|record| record.writer == loser)
                .collect();
            assert!(own.iter().any(|record| {
                record.event == Event::ConfirmExisting && record.outcome == Outcome::Succeeded
            }));
            assert_durable(&own, &stores, writer);
        });
        writer.verify(&stores);
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }
}

#[test]
fn d15_reuse_of_an_unconfirmed_key_stands_on_its_own_proof() {
    for (first_fails, second_fails) in [(true, false), (false, true), (false, false)] {
        for writer in [Writer::Compressed, Writer::Json] {
            let stores = Stores::new();
            let trace = stores.trace();
            let path = writer.path(&stores);
            let gate = trace.pause(Event::Install, matches(&path));
            thread::scope(|scope| {
                let first = scope.spawn(|| writer.put(&stores));
                gate.wait_reached();
                if second_fails {
                    trace.once(Event::ConfirmExisting, Action::Fail(EIO), matches(&path));
                }
                assert_eq!(writer.put(&stores).is_err(), second_fails);
                if first_fails {
                    trace.once(
                        Event::SyncDirectory,
                        Action::Fail(EIO),
                        matches(path.parent().unwrap()),
                    );
                }
                gate.release();
                assert_eq!(first.join().unwrap().is_err(), first_fails);
            });
            assert!(path.is_file());
            writer.put(&stores).unwrap();
            writer.verify(&stores);
        }
    }
}

#[test]
fn d16_siblings_created_together_reach_separate_boundaries() {
    let [_, _, left, right] = shard_siblings();
    let stores = Stores::new();
    let trace = stores.trace();
    let left_path = stores.chunks.chunk_path(&Hash::of_bytes(&left));
    let right_path = stores.chunks.chunk_path(&Hash::of_bytes(&right));
    let gate = trace.pause(Event::CreateDirectory, matches(left_path.parent().unwrap()));
    thread::scope(|scope| {
        let first = scope.spawn(|| stores.chunks.put(&left).map(drop));
        gate.wait_reached();
        stores.chunks.put(&right).unwrap();
        gate.release();
        first.join().unwrap().unwrap();
    });
    let records = trace.take();
    for path in [left_path, right_path] {
        check_durable(&records, stores.chunks.root(), &path, |record| {
            stored(record) && record.path == path
        })
        .unwrap();
    }
}
