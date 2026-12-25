use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use rayon::prelude::*;

use super::durability::{
    confirm_contents, ensure_directory, entry_present, establish_directory, install_batch,
    install_group, install_immutable, sync_parent_chain, DirectoryChain, GroupInstall,
    InstallOutcome,
};
use crate::error::Result;

#[cfg(test)]
mod tests;

pub(crate) const CONFIRM_BATCH: usize = 1024;

#[derive(Debug, Clone)]
pub(crate) struct ImmutableRoot {
    path: PathBuf,
    owner: Option<PathBuf>,
    established: Arc<AtomicBool>,
}

impl ImmutableRoot {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self {
            path,
            owner: None,
            established: Arc::default(),
        }
    }

    pub(crate) fn create(path: PathBuf) -> Result<Self> {
        ensure_directory(&path)?;
        Ok(Self::new(path))
    }

    pub(crate) fn owned_by(path: PathBuf, owner: PathBuf) -> Result<Self> {
        Ok(Self {
            owner: Some(owner),
            ..Self::create(path)?
        })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn establish(&self) -> Result<()> {
        if self.established.load(Ordering::Acquire) {
            return Ok(());
        }
        match &self.owner {
            Some(owner) => sync_parent_chain(&self.path.canonicalize()?, owner)?,
            None if self.path.is_dir() => establish_directory(&self.path.canonicalize()?)?,
            None => establish_directory(&self.path)?,
        }
        self.established.store(true, Ordering::Release);
        Ok(())
    }

    pub(crate) fn put(
        &self,
        file: &Path,
        encode: impl FnOnce() -> Vec<u8>,
        check: impl Fn(&[u8]) -> Result<()> + Sync,
    ) -> Result<()> {
        self.establish()?;
        if !entry_present(file)? {
            match install_immutable(&self.path, file, &encode())? {
                InstallOutcome::Installed => return Ok(()),
                InstallOutcome::AlreadyPresent => {}
            }
        }
        self.confirm(&[file], |_, bytes| check(bytes))
    }

    /// Put independent files that share their directory barriers. Members without bytes must exist.
    pub(crate) fn put_batch(
        &self,
        members: &[(PathBuf, Option<Vec<u8>>)],
        check: impl Fn(usize, &[u8]) -> Result<()> + Sync,
    ) -> Result<()> {
        self.establish()?;
        install_batch(&self.path, members, check)
    }

    pub(crate) fn put_group(
        &self,
        members: &[(PathBuf, &[u8])],
        check: impl Fn(usize, &[u8]) -> Result<()>,
    ) -> Result<GroupInstall> {
        self.establish()?;
        install_group(&self.path, members, check)
    }

    pub(crate) fn confirm<P: AsRef<Path> + Sync>(
        &self,
        files: &[P],
        check: impl Fn(usize, &[u8]) -> Result<()> + Sync,
    ) -> Result<()> {
        if files.is_empty() {
            return Ok(());
        }
        self.establish()?;
        for (batch, files) in files.chunks(CONFIRM_BATCH).enumerate() {
            let inspect = |(position, file): (usize, &P)| {
                confirm_contents(file.as_ref(), |bytes| {
                    check(batch * CONFIRM_BATCH + position, bytes)
                })
            };
            match files {
                [file] => inspect((0, file))?,
                _ => files
                    .par_iter()
                    .enumerate()
                    .map(inspect)
                    .collect::<Result<()>>()?,
            }
            let mut chain = DirectoryChain::new(&self.path);
            for file in files {
                chain.cover(file.as_ref())?;
            }
            chain.sync()?;
        }
        Ok(())
    }
}
