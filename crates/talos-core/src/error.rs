use std::path::PathBuf;
use thiserror::Error;

use crate::cas::StorageFailure;

pub type Result<T> = std::result::Result<T, TalosError>;

#[derive(Debug, Error)]
pub enum TalosError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),

    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("YAML error: {0}")]
    Yaml(#[from] serde_yaml::Error),

    #[error("TOML deserialization error: {0}")]
    TomlDe(#[from] toml::de::Error),

    #[error("TOML serialization error: {0}")]
    TomlSer(#[from] toml::ser::Error),

    #[error("invalid hex hash '{0}'")]
    InvalidHash(String),

    #[error("chunk not found: {0}")]
    ChunkNotFound(String),

    #[error("chunk corrupted: expected {expected}, got {actual}")]
    ChunkCorrupted { expected: String, actual: String },

    #[error("object not found: {0}")]
    ObjectNotFound(String),

    #[error("layout not found for content hash: {0}")]
    LayoutNotFound(String),

    #[error("content hash mismatch on restore: expected {expected}, got {actual}")]
    ContentHashMismatch { expected: String, actual: String },

    #[error("mesh codec error: {0}")]
    MeshCodec(String),

    #[error("repository not found at or above {0}")]
    RepoNotFound(PathBuf),

    #[error("repository already initialized at {0}")]
    RepoAlreadyExists(PathBuf),

    #[error("ref not found: {0}")]
    RefNotFound(String),

    #[error("ref already exists: {0}")]
    RefAlreadyExists(String),

    #[error("path is locked by {owner} on branch {branch}: {path}")]
    PathLocked {
        path: String,
        owner: String,
        branch: String,
    },

    #[error("unresolved merge conflicts: {0}")]
    MergeConflict(String),

    #[error("offline mode active: {0}")]
    OfflineMode(String),

    #[error("invalid operation: {0}")]
    InvalidOperation(String),
}

impl TalosError {
    /// Persistence context when this error came from storing or confirming a file.
    pub fn storage_failure(&self) -> Option<&StorageFailure> {
        match self {
            Self::Io(error) => error.get_ref()?.downcast_ref(),
            _ => None,
        }
    }
}
