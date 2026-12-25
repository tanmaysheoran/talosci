use std::collections::HashSet;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use super::directories::{containing_directory, create_directories, DirectoryChain};
use super::failure::{failure, StoragePhase};
use super::{checkpoint, confirm_contents, observe, write_temporary, Event};
use crate::error::{Result, TalosError};

/// Concurrent file syncs. A file system commits syncs that arrive together as one.
const WRITERS: usize = 32;

/// Install or confirm independent files, then sync each directory that names one once.
///
/// A member without bytes must already exist. Nothing is durable until this returns.
pub(crate) fn install_batch(
    root: &Path,
    members: &[(PathBuf, Option<Vec<u8>>)],
    check: impl Fn(usize, &[u8]) -> Result<()> + Sync,
) -> Result<()> {
    let mut chain = DirectoryChain::new(root);
    let mut known = HashSet::new();
    for (file, bytes) in members {
        chain.cover(file)?;
        if bytes.is_some() {
            create_directories(root, containing_directory(file)?, &mut known)?;
        }
    }
    run_all(members, WRITERS, |index, (file, bytes)| {
        if let Some(bytes) = bytes {
            let temp = write_temporary(containing_directory(file)?, file, |temp| {
                temp.write_all(bytes)
            })?;
            match observe(Event::Install, file, || {
                temp.persist_noclobber(file).map_err(|error| error.error)
            }) {
                Ok(_) => return Ok(()),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                Err(error) => return Err(failure(StoragePhase::Install, file, false, error)),
            }
        }
        confirm_contents(file, |existing| check(index, existing))
    })?;
    checkpoint(Event::GroupInstalled, root)?;
    chain.sync_together()?;
    checkpoint(Event::GroupConfirmed, root)
}

/// Run `work` on every item with up to `threads` threads and wait for all of them. After a failure
/// no further items start, and the error of the earliest failed item is returned.
pub(super) fn run_all<T: Sync>(
    items: &[T],
    threads: usize,
    work: impl Fn(usize, &T) -> Result<()> + Sync,
) -> Result<()> {
    let next = AtomicUsize::new(0);
    let failed = Mutex::new(None::<(usize, TalosError)>);
    let drain = || {
        while let Some((index, item)) = {
            let index = next.fetch_add(1, Ordering::Relaxed);
            items.get(index).map(|item| (index, item))
        } {
            if let Err(error) = work(index, item) {
                next.store(items.len(), Ordering::Relaxed);
                let mut failed = failed.lock().expect("lock poisoned");
                if failed.as_ref().is_none_or(|(first, _)| index < *first) {
                    *failed = Some((index, error));
                }
            }
        }
    };
    std::thread::scope(|scope| {
        for _ in 1..threads.min(items.len()) {
            scope.spawn(drain);
        }
        drain();
    });
    match failed.into_inner().expect("lock poisoned") {
        Some((_, error)) => Err(error),
        None => Ok(()),
    }
}
