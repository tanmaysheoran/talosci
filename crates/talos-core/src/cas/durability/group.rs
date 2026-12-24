use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use super::directories::{containing_directory, create_dir_all_durable, DirectoryChain};
use super::failure::{failure, StoragePhase};
use super::{checkpoint, confirm_contents, entry_present, observe, write_temporary, Event};
use crate::error::{Result, TalosError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageRejection {
    pub index: usize,
    pub conflict: bool,
}

pub type GroupInstall = std::result::Result<Vec<bool>, PageRejection>;

pub(crate) fn install_group(
    root: &Path,
    members: &[(PathBuf, &[u8])],
    check: impl Fn(usize, &[u8]) -> Result<()>,
) -> Result<GroupInstall> {
    let mut chain = DirectoryChain::new(root);
    let mut stored = Vec::with_capacity(members.len());
    let mut rejection = None;
    for (index, (file, bytes)) in members.iter().enumerate() {
        let present = entry_present(file)?;
        if !present {
            match check(index, bytes) {
                Ok(()) => {}
                Err(TalosError::ChunkCorrupted { .. }) => {
                    rejection = Some(PageRejection {
                        index,
                        conflict: false,
                    });
                    break;
                }
                Err(error) => return Err(error),
            }
            let parent = containing_directory(file)?;
            create_dir_all_durable(root, parent)?;
            let temp = write_temporary(parent, file, |temp| temp.write_all(bytes))?;
            match observe(Event::Install, file, || {
                temp.persist_noclobber(file).map_err(|error| error.error)
            }) {
                Ok(_) => {
                    chain.cover(file)?;
                    stored.push(true);
                    continue;
                }
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                Err(error) => return Err(failure(StoragePhase::Install, file, false, error)),
            }
        }
        let mut conflict = false;
        let confirmed = confirm_contents(file, |existing| {
            if existing != *bytes {
                if !present {
                    check(index, existing)?;
                }
                conflict = true;
                return Err(TalosError::InvalidOperation(
                    "existing immutable bytes differ".into(),
                ));
            }
            check(index, existing)
        });
        if conflict || (!present && matches!(confirmed, Err(TalosError::ChunkCorrupted { .. }))) {
            rejection = Some(PageRejection { index, conflict });
            break;
        }
        confirmed?;
        chain.cover(file)?;
        stored.push(false);
    }
    checkpoint(Event::GroupInstalled, root)?;
    chain.sync()?;
    checkpoint(Event::GroupConfirmed, root)?;
    Ok(rejection.map_or(Ok(stored), Err))
}
