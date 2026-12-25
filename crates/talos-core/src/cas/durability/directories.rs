use std::cmp::Reverse;
use std::collections::{BTreeMap, HashSet};
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::path::{Component, Path, PathBuf};

use super::batch::run_all;
use super::failure::{failure, StoragePhase};
use super::{observe, Event};
use crate::error::Result;

#[cfg(unix)]
mod platform {
    use super::*;

    pub(super) type Directory = File;

    pub(super) fn open(dir: &Path) -> io::Result<Directory> {
        let handle = File::open(dir)?;
        if handle.metadata()?.is_dir() {
            return Ok(handle);
        }
        Err(not_a_directory())
    }

    pub(super) fn flush(directory: &Directory) -> io::Result<()> {
        directory.sync_all()
    }
}

#[cfg(not(unix))]
mod platform {
    use super::*;

    pub(super) type Directory = ();

    pub(super) fn open(dir: &Path) -> io::Result<Directory> {
        if fs::metadata(dir)?.is_dir() {
            return Ok(());
        }
        Err(not_a_directory())
    }

    pub(super) fn flush(_directory: &Directory) -> io::Result<()> {
        Ok(())
    }
}

fn not_a_directory() -> io::Error {
    io::Error::new(ErrorKind::InvalidInput, "not a directory")
}

pub(super) fn invalid_path(reason: &str) -> io::Error {
    io::Error::new(ErrorKind::InvalidInput, reason)
}

fn named(dir: &Path) -> &Path {
    if dir.as_os_str().is_empty() {
        return Path::new(".");
    }
    dir
}

pub(super) fn containing_directory(file: &Path) -> Result<&Path> {
    if file.file_name().is_none() {
        return Err(failure(
            StoragePhase::WriteTemp,
            file,
            false,
            invalid_path("path has no file name"),
        ));
    }
    Ok(named(file.parent().unwrap_or(Path::new(""))))
}

pub(super) fn barrier(dir: &Path, phase: StoragePhase, installed: bool) -> Result<()> {
    let dir = named(dir);
    let handle = observe(Event::OpenDirectory, dir, || platform::open(dir))
        .map_err(|error| failure(StoragePhase::OpenDirectory, dir, installed, error))?;
    observe(Event::SyncDirectory, dir, || platform::flush(&handle))
        .map_err(|error| failure(phase, dir, installed, error))
}

pub(crate) fn sync_directory(dir: &Path) -> Result<()> {
    barrier(dir, StoragePhase::SyncParent, false)
}

fn owned_directory(path: &Path) -> Result<bool> {
    let refuse = |error| failure(StoragePhase::CreateDirectory, path, false, error);
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => Ok(true),
        Ok(_) => Err(refuse(invalid_path("unsafe directory component"))),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(refuse(error)),
    }
}

fn create_directory(dir: &Path) -> Result<()> {
    match observe(Event::CreateDirectory, dir, || fs::create_dir(dir)) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::AlreadyExists && owned_directory(dir)? => Ok(()),
        Err(error) => Err(failure(StoragePhase::CreateDirectory, dir, false, error)),
    }
}

fn establish_edge(parent: &Path, child: &Path) -> Result<()> {
    create_directory(child)?;
    sync_directory(child)?;
    sync_directory(parent)
}

fn owned_components<'a>(base: &Path, dir: &'a Path) -> Result<Vec<&'a OsStr>> {
    let refuse = |reason| {
        failure(
            StoragePhase::CreateDirectory,
            dir,
            false,
            invalid_path(reason),
        )
    };
    dir.strip_prefix(base)
        .map_err(|_| refuse("path leaves its owned directory"))?
        .components()
        .map(|component| match component {
            Component::Normal(name) => Ok(name),
            _ => Err(refuse("unsafe directory component")),
        })
        .collect()
}

pub(crate) fn create_dir_all_durable(base: &Path, dir: &Path) -> Result<()> {
    let mut current = base.to_path_buf();
    let mut existing = true;
    for name in owned_components(base, dir)? {
        let child = current.join(name);
        if !owned_directory(&child)? {
            if existing && current != base {
                sync_parent_chain(&current, base)?;
            }
            establish_edge(&current, &child)?;
            existing = false;
        }
        current = child;
    }
    Ok(())
}

/// Create the missing directories from `base` through `dir` without syncing them. The caller must
/// sync the whole chain before anything depends on it.
pub(super) fn create_directories(
    base: &Path,
    dir: &Path,
    known: &mut HashSet<PathBuf>,
) -> Result<()> {
    if known.contains(dir) {
        return Ok(());
    }
    let mut current = base.to_path_buf();
    for name in owned_components(base, dir)? {
        current.push(name);
        if known.contains(&current) {
            continue;
        }
        if !owned_directory(&current)? {
            create_directory(&current)?;
        }
        known.insert(current.clone());
    }
    Ok(())
}

pub(crate) fn ensure_directory(dir: &Path) -> Result<()> {
    if named(dir).is_dir() {
        return Ok(());
    }
    establish_directory(dir)
}

pub(crate) fn establish_directory(dir: &Path) -> Result<()> {
    let mut base = named(dir);
    let mut missing = Vec::new();
    loop {
        match fs::metadata(base) {
            Ok(meta) if meta.is_dir() => break,
            Ok(_) => {
                return Err(failure(
                    StoragePhase::CreateDirectory,
                    base,
                    false,
                    not_a_directory(),
                ))
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {
                missing.push(base);
                base = containing_directory(base)?;
            }
            Err(error) => return Err(failure(StoragePhase::CreateDirectory, base, false, error)),
        }
    }
    if base.file_name().is_some() {
        sync_directory(containing_directory(base)?)?;
    }
    for child in missing.into_iter().rev() {
        establish_edge(containing_directory(child)?, child)?;
    }
    Ok(())
}

/// Concurrent directory syncs at one depth.
const SYNCS: usize = 8;

#[derive(Debug)]
pub(crate) struct DirectoryChain {
    through: PathBuf,
    directories: BTreeMap<(Reverse<usize>, PathBuf), StoragePhase>,
}

impl DirectoryChain {
    pub(crate) fn new(through: &Path) -> Self {
        Self {
            through: named(through).to_path_buf(),
            directories: BTreeMap::new(),
        }
    }

    pub(crate) fn cover(&mut self, file: &Path) -> Result<()> {
        let parent = containing_directory(file)?;
        let depth = owned_components(&self.through, parent)?.len();
        for (distance, dir) in parent.ancestors().take(depth + 1).enumerate() {
            let phase = if distance == 0 {
                StoragePhase::SyncParent
            } else {
                StoragePhase::SyncAncestor
            };
            self.directories
                .entry((Reverse(depth - distance), dir.to_path_buf()))
                .and_modify(|current| {
                    if phase == StoragePhase::SyncParent {
                        *current = phase;
                    }
                })
                .or_insert(phase);
        }
        Ok(())
    }

    pub(crate) fn sync(self) -> Result<()> {
        self.directories
            .iter()
            .try_for_each(|((_, dir), phase)| self.confirm(dir, *phase))
    }

    /// Sync each depth in parallel, and finish it before starting on the directories above.
    pub(super) fn sync_together(self) -> Result<()> {
        let directories: Vec<_> = self.directories.iter().collect();
        for level in directories.chunk_by(|((a, _), _), ((b, _), _)| a == b) {
            run_all(level, SYNCS, |_, ((_, dir), phase)| {
                self.confirm(dir, **phase)
            })?;
        }
        Ok(())
    }

    fn confirm(&self, dir: &Path, phase: StoragePhase) -> Result<()> {
        if dir != self.through && !owned_directory(dir)? {
            return Err(failure(phase, dir, true, ErrorKind::NotFound.into()));
        }
        barrier(dir, phase, true)
    }
}

pub(crate) fn sync_parent_chain(file: &Path, through: &Path) -> Result<()> {
    let mut chain = DirectoryChain::new(through);
    chain.cover(file)?;
    chain.sync()
}
