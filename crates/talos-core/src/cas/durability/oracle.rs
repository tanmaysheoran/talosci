use std::path::{Path, PathBuf};
use std::thread::ThreadId;

use super::trace::{Outcome, Record};
use super::Event;

fn succeeded(record: &Record, event: Event, path: &Path) -> bool {
    record.event == event && record.path == path && record.outcome == Outcome::Succeeded
}

fn next(
    trace: &[Record],
    writer: ThreadId,
    after: usize,
    event: Event,
    path: &Path,
) -> Option<usize> {
    (after..trace.len())
        .find(|&at| trace[at].writer == writer && succeeded(&trace[at], event, path))
}

fn next_joined(trace: &[Record], after: usize, path: &Path) -> Option<usize> {
    (after..trace.len()).find(|&at| {
        succeeded(&trace[at], Event::SyncDirectory, path)
            && trace[after..at].iter().any(|record| {
                record.writer == trace[at].writer
                    && record.event == Event::SyncDirectory
                    && record.path == path
                    && record.outcome == Outcome::Entered
            })
    })
}

fn required_directories(boundary: &Path, file: &Path) -> Result<Vec<PathBuf>, String> {
    let parent = file.parent().ok_or("file has no parent")?;
    let mut chain = Vec::new();
    for dir in parent.ancestors() {
        chain.push(dir.to_path_buf());
        if dir == boundary {
            return Ok(chain);
        }
    }
    Err(format!("{} is outside its boundary", file.display()))
}

fn created_edges(
    trace: &[Record],
    writer: ThreadId,
    installed: usize,
    boundary: &Path,
    chain: &[PathBuf],
) -> Result<(), String> {
    for (at, record) in trace[..installed].iter().enumerate() {
        if record.writer != writer
            || record.event != Event::CreateDirectory
            || record.outcome != Outcome::Succeeded
            || record.path == boundary
            || !chain.contains(&record.path)
        {
            continue;
        }
        let parent = record.path.parent().ok_or("created root")?;
        next(trace, writer, at, Event::SyncDirectory, &record.path)
            .and_then(|child| next(trace, writer, child, Event::SyncDirectory, parent))
            .filter(|&confirmed| confirmed < installed)
            .ok_or_else(|| format!("unconfirmed new edge {}", record.path.display()))?;
    }
    Ok(())
}

fn proof_from(
    trace: &[Record],
    observed: usize,
    boundary: &Path,
    file: &Path,
) -> Result<usize, String> {
    let writer = trace[observed].writer;
    let chain = required_directories(boundary, file)?;
    let reused = trace[observed].event == Event::ConfirmExisting;
    let grouped =
        (observed..trace.len()).find(|&at| succeeded(&trace[at], Event::GroupInstalled, boundary));
    if trace[observed].event == Event::Install {
        let synced = (0..observed)
            .rev()
            .find(|&at| trace[at].writer == writer && succeeded(&trace[at], Event::SyncFile, file))
            .ok_or("installed before its file sync")?;
        (0..synced)
            .rev()
            .find(|&at| trace[at].writer == writer && succeeded(&trace[at], Event::WriteTemp, file))
            .ok_or("file sync without a preceding payload write")?;
        if grouped.is_none() {
            created_edges(trace, writer, observed, boundary, &chain)?;
        }
    }
    let mut at = observed;
    for dir in &chain {
        let done = next(trace, writer, at, Event::SyncDirectory, dir)
            .or_else(|| next_joined(trace, at, dir).filter(|_| reused))
            .or_else(|| next_joined(trace, at.max(grouped?), dir))
            .ok_or_else(|| format!("no barrier for {} after install", dir.display()))?;
        if trace[at..done].iter().any(|record| {
            (record.writer == writer || grouped.is_some())
                && matches!(record.outcome, Outcome::Failed(_))
                && chain.contains(&record.path)
        }) {
            return Err(format!("ignored failed barrier for {}", dir.display()));
        }
        at = done;
    }
    Ok(at)
}

pub(crate) fn check_durable(
    trace: &[Record],
    boundary: &Path,
    file: &Path,
    depends: impl Fn(&Record) -> bool,
) -> Result<(), String> {
    let used = trace
        .iter()
        .position(|record| record.outcome == Outcome::Succeeded && depends(record))
        .ok_or("no dependent use recorded")?;
    let mut reason = format!("{} was never installed or confirmed", file.display());
    for observed in 0..trace.len() {
        if !succeeded(&trace[observed], Event::Install, file)
            && !succeeded(&trace[observed], Event::ConfirmExisting, file)
        {
            continue;
        }
        match proof_from(trace, observed, boundary, file) {
            Ok(complete) if complete < used => return Ok(()),
            Ok(_) => reason = "dependent use precedes the completed barrier chain".into(),
            Err(error) => reason = error,
        }
    }
    Err(reason)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Event::{ChunkStored, ConfirmExisting, CreateDirectory, Install, SyncDirectory};
    use Event::{SyncFile, WriteTemp};

    const FILE: &str = "/r/chunks/ab/cd/k";

    fn record(event: Event, path: &str) -> Record {
        Record {
            event,
            path: path.into(),
            outcome: Outcome::Succeeded,
            writer: std::thread::current().id(),
        }
    }

    fn trace(steps: &[(Event, &str)]) -> Vec<Record> {
        steps
            .iter()
            .map(|(event, path)| record(*event, path))
            .collect()
    }

    fn check(trace: &[Record]) -> Result<(), String> {
        check_durable(trace, Path::new("/r/chunks"), Path::new(FILE), |record| {
            record.event == ChunkStored
        })
    }

    fn valid() -> Vec<(Event, &'static str)> {
        vec![
            (CreateDirectory, "/r/chunks/ab/cd"),
            (SyncDirectory, "/r/chunks/ab/cd"),
            (SyncDirectory, "/r/chunks/ab"),
            (WriteTemp, FILE),
            (SyncFile, FILE),
            (Install, FILE),
            (SyncDirectory, "/r/chunks/ab/cd"),
            (SyncDirectory, "/r/chunks/ab"),
            (SyncDirectory, "/r/chunks"),
            (ChunkStored, FILE),
        ]
    }

    #[test]
    fn accepts_fresh_reused_and_interleaved_publication() {
        check(&trace(&valid())).unwrap();
        check(&trace(&[
            (ConfirmExisting, FILE),
            (SyncDirectory, "/r/chunks/ab/cd"),
            (SyncDirectory, "/r/chunks/ab"),
            (SyncDirectory, "/r/chunks"),
            (ChunkStored, FILE),
        ]))
        .unwrap();

        let other = std::thread::spawn(|| std::thread::current().id())
            .join()
            .unwrap();
        let mut interleaved = Vec::new();
        for step in trace(&valid()) {
            let mut sibling = step.clone();
            sibling.writer = other;
            sibling.path = PathBuf::from(step.path.to_string_lossy().replace("cd", "ef"));
            if step.event != ChunkStored {
                interleaved.push(sibling);
            }
            interleaved.push(step);
        }
        check(&interleaved).unwrap();
    }

    #[test]
    fn rejects_every_incomplete_or_misordered_trace() {
        let without = |at: usize| {
            let mut steps = valid();
            steps.remove(at);
            trace(&steps)
        };
        assert!(check(&without(6)).is_err(), "missing leaf sync");
        assert!(check(&without(7)).is_err(), "missing ancestor sync");
        assert!(check(&without(8)).is_err(), "missing root sync");
        assert!(check(&without(4)).is_err(), "missing file sync");
        assert!(check(&without(2)).is_err(), "unconfirmed new edge");

        let mut wrong = valid();
        wrong[6].1 = "/r/other/chunks/ab/cd";
        assert!(check(&trace(&wrong)).is_err(), "wrong directory");

        let mut early = valid();
        early.swap(5, 6);
        assert!(check(&trace(&early)).is_err(), "sync before rename");

        let mut acknowledged = valid();
        acknowledged.swap(8, 9);
        assert!(check(&trace(&acknowledged)).is_err(), "early use");

        let mut ignored = trace(&valid());
        let mut failure = ignored[6].clone();
        failure.outcome = Outcome::Failed(Some(5));
        ignored.insert(6, failure);
        assert!(check(&ignored).is_err(), "ignored failure");
    }
}
