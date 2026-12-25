use std::fs::{self, File};
use std::io::{self, ErrorKind, Write};
use std::path::Path;

use tempfile::NamedTempFile;

use crate::error::Result;

mod batch;
mod directories;
mod failure;
mod group;
#[cfg(test)]
pub(crate) mod oracle;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) mod trace;

pub(crate) use batch::install_batch;
use directories::{barrier, containing_directory, invalid_path};
pub(crate) use directories::{
    create_dir_all_durable, ensure_directory, establish_directory, sync_directory,
    sync_parent_chain, DirectoryChain,
};
pub(crate) use failure::after_commit;
use failure::failure;
pub use failure::{StorageFailure, StoragePhase};
pub(crate) use group::{install_group, GroupInstall};

#[cfg(test)]
use trace::observe;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Event {
    CreateDirectory,
    OpenDirectory,
    SyncDirectory,
    WriteTemp,
    SyncFile,
    Install,
    ConfirmExisting,
    GroupInstalled,
    GroupConfirmed,
    ChunkStored,
    ObjectStored,
    LayoutSelected,
    StagingWritten,
    SnapshotIndexed,
    DerivationIndexed,
    PromisesSaved,
    EvidenceStored,
    HeadWritten,
    WorkspaceMarked,
    WorkspaceCommitted,
    WorkspaceRecovered,
    RefPublished,
    TrackingUpdated,
}

#[cfg(not(test))]
fn observe<T>(_event: Event, _path: &Path, run: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    run()
}

pub(crate) fn checkpoint(event: Event, path: &Path) -> Result<()> {
    Ok(observe(event, path, || Ok(()))?)
}

#[must_use]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InstallOutcome {
    Installed,
    AlreadyPresent,
}

fn write_temporary(
    directory: &Path,
    target: &Path,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> Result<NamedTempFile> {
    let refuse = |phase| move |error| failure(phase, target, false, error);
    let mut temp = NamedTempFile::new_in(directory).map_err(refuse(StoragePhase::WriteTemp))?;
    observe(Event::WriteTemp, target, || write(temp.as_file_mut()))
        .map_err(refuse(StoragePhase::WriteTemp))?;
    observe(Event::SyncFile, target, || temp.as_file().sync_all())
        .map_err(refuse(StoragePhase::SyncFile))?;
    Ok(temp)
}

pub(crate) fn install_immutable(root: &Path, file: &Path, bytes: &[u8]) -> Result<InstallOutcome> {
    install_with(root, file, |temp| temp.write_all(bytes))
}

fn install_with(
    root: &Path,
    file: &Path,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> Result<InstallOutcome> {
    let parent = containing_directory(file)?;
    create_dir_all_durable(root, parent)?;
    let temp = write_temporary(parent, file, write)?;
    match observe(Event::Install, file, || {
        temp.persist_noclobber(file).map_err(|error| error.error)
    }) {
        Ok(_) => {
            sync_parent_chain(file, root)?;
            Ok(InstallOutcome::Installed)
        }
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            Ok(InstallOutcome::AlreadyPresent)
        }
        Err(error) => Err(failure(StoragePhase::Install, file, false, error)),
    }
}

fn persist_over(temp: NamedTempFile, file: &Path) -> Result<()> {
    observe(Event::Install, file, || {
        temp.persist(file).map_err(|error| error.error)
    })
    .map_err(|error| failure(StoragePhase::Install, file, false, error))?;
    Ok(())
}

pub(crate) fn replace_file(file: &Path, bytes: &[u8]) -> Result<()> {
    let parent = containing_directory(file)?;
    ensure_directory(parent)?;
    let temp = write_temporary(parent, file, |temp| temp.write_all(bytes))?;
    persist_over(temp, file)?;
    barrier(parent, StoragePhase::SyncParent, true)
}

/// Replace `file` and sync each directory from its parent through `boundary`.
///
/// Missing directories below `boundary` are created. `boundary` must already exist.
pub fn replace_owned_file(file: &Path, bytes: &[u8], boundary: &Path) -> Result<()> {
    create_dir_all_durable(boundary, containing_directory(file)?)?;
    replace_file(file, bytes)?;
    sync_parent_chain(file, boundary)
}

pub(crate) fn replace_from(source: &Path, root: &Path, file: &Path, bytes: &[u8]) -> Result<()> {
    create_dir_all_durable(root, containing_directory(file)?)?;
    let temp = write_temporary(source, file, |temp| temp.write_all(bytes))?;
    persist_over(temp, file)?;
    sync_parent_chain(file, root)?;
    barrier(source, StoragePhase::SyncRefSource, true)
}

pub(crate) fn publish_directory(source: &Path, destination: &Path) -> Result<()> {
    let parent = containing_directory(destination)?;
    observe(Event::Install, destination, || {
        fs::rename(source, destination)
    })
    .map_err(|error| failure(StoragePhase::Install, destination, false, error))?;
    barrier(parent, StoragePhase::SyncParent, true)?;
    barrier(
        containing_directory(source)?,
        StoragePhase::SyncAncestor,
        true,
    )
}

pub(crate) fn entry_present(file: &Path) -> Result<bool> {
    match fs::symlink_metadata(file) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(failure(StoragePhase::ConfirmExisting, file, false, error)),
    }
}

pub(crate) fn require_regular_file(file: &Path) -> Result<()> {
    let refuse = |error| failure(StoragePhase::ConfirmExisting, file, true, error);
    if fs::symlink_metadata(file).map_err(refuse)?.is_file() {
        return Ok(());
    }
    Err(refuse(invalid_path("not a regular file")))
}

pub(crate) fn confirm_contents(file: &Path, check: impl FnOnce(&[u8]) -> Result<()>) -> Result<()> {
    let refuse = |error| failure(StoragePhase::ConfirmExisting, file, true, error);
    require_regular_file(file)?;
    let mut handle = File::open(file).map_err(refuse)?;
    let mut bytes = Vec::new();
    io::Read::read_to_end(&mut handle, &mut bytes).map_err(refuse)?;
    check(&bytes)?;
    observe(Event::ConfirmExisting, file, || handle.sync_all()).map_err(refuse)
}
