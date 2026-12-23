use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use crate::error::TalosError;

/// Persistence step that failed while storing or confirming a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoragePhase {
    CreateDirectory,
    OpenDirectory,
    WriteTemp,
    SyncFile,
    Install,
    SyncParent,
    SyncAncestor,
    ConfirmExisting,
    SyncRefSource,
}

impl StoragePhase {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::CreateDirectory => "create_directory",
            Self::OpenDirectory => "open_directory",
            Self::WriteTemp => "write_temp",
            Self::SyncFile => "sync_file",
            Self::Install => "install",
            Self::SyncParent => "sync_parent",
            Self::SyncAncestor => "sync_ancestor",
            Self::ConfirmExisting => "confirm_existing",
            Self::SyncRefSource => "sync_ref_source",
        }
    }

    fn action(self) -> &'static str {
        match self {
            Self::CreateDirectory => "create directory",
            Self::OpenDirectory => "open directory",
            Self::WriteTemp => "write the temporary file for",
            Self::SyncFile => "sync the temporary file for",
            Self::Install => "install",
            Self::SyncParent | Self::SyncAncestor => "sync directory",
            Self::ConfirmExisting => "confirm the existing file",
            Self::SyncRefSource => "sync the reference lock directory",
        }
    }
}

/// Context attached to an I/O error raised while making a file durable.
#[derive(Debug)]
pub struct StorageFailure {
    phase: StoragePhase,
    path: PathBuf,
    installed: bool,
    recorded: bool,
    source: io::Error,
}

impl StorageFailure {
    pub fn phase(&self) -> StoragePhase {
        self.phase
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Whether the final name was already visible when the step failed.
    pub fn installed(&self) -> bool {
        self.installed
    }

    /// Whether the repository change was already committed when the step failed.
    pub fn recorded(&self) -> bool {
        self.recorded
    }

    pub fn os_code(&self) -> Option<i32> {
        self.source.raw_os_error()
    }

    pub fn kind(&self) -> io::ErrorKind {
        self.source.kind()
    }
}

impl fmt::Display for StorageFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "could not {} '{}': {}",
            self.phase.action(),
            self.path.display(),
            self.source
        )?;
        formatter.write_str(if self.recorded {
            "; the change was recorded, so reopen the repository to finish recovery"
        } else if self.installed {
            "; the file is visible but its persistence is unconfirmed, so keep it and retry"
        } else {
            "; nothing was published by this step"
        })
    }
}

impl std::error::Error for StorageFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.source)
    }
}

pub(super) fn failure(
    phase: StoragePhase,
    path: &Path,
    installed: bool,
    source: io::Error,
) -> TalosError {
    let kind = source.kind();
    TalosError::Io(io::Error::new(
        kind,
        StorageFailure {
            phase,
            path: path.to_path_buf(),
            installed,
            recorded: false,
            source,
        },
    ))
}

pub(crate) fn after_commit(error: TalosError) -> TalosError {
    let detail = error.to_string();
    let TalosError::Io(error) = error else {
        return recorded_change(&detail);
    };
    let kind = error.kind();
    match error
        .into_inner()
        .and_then(|inner| inner.downcast::<StorageFailure>().ok())
    {
        Some(mut context) => {
            context.recorded = true;
            TalosError::Io(io::Error::new(kind, *context))
        }
        None => recorded_change(&detail),
    }
}

fn recorded_change(detail: &str) -> TalosError {
    TalosError::InvalidOperation(format!(
        "the change was recorded, but recovery did not finish; reopen the repository: {detail}"
    ))
}
