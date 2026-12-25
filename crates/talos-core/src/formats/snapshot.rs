use super::input::Limits;
use super::references::{EntryKind, SnapshotFiles};
use super::registry::{inspect_bytes, inspect_name, Source};
use super::report::{InspectionReport, WarningCode};
use crate::cas::{ChunkSource, Hash};
use crate::error::{Result, TalosError};
use crate::mesh::decode_layout;
use crate::objects::{Artifact, Tree};
use crate::repo::TalosRepo;

const LINK_MODE: &str = "120000";

enum Content {
    Ready(Vec<u8>),
    Withheld(WarningCode, &'static str),
}

/// One file pinned to a resolved snapshot, detached from the repository.
///
/// Loading needs the repository. Inspection does not, so callers can release their
/// repository lock before parsing.
pub struct SnapshotSource {
    snapshot: Hash,
    path: String,
    artifact: Artifact,
    content: Content,
    files: SnapshotFiles,
    limits: Limits,
}

impl TalosRepo {
    /// Pin `path` at `rev` and read its verified bytes when they are local and within limits.
    ///
    /// Symbolic links, oversized files and content that was never downloaded stay unread.
    pub fn load_inspection_source(
        &self,
        rev: &str,
        path: &str,
        limits: &Limits,
    ) -> Result<SnapshotSource> {
        let path = self.normalize_rel_path(path)?;
        let (snapshot, record) = self.get_snapshot(rev)?;
        let tree: Tree = self.objects().get(&record.tree_id)?;
        let entry = tree.entries.iter().find(|entry| entry.path == path);
        let entry = entry.ok_or_else(|| TalosError::ObjectNotFound(format!("{rev}:{path}")))?;
        let artifact = self.get_artifact(&entry.artifact_id)?;
        let content = if entry.mode == LINK_MODE {
            let text = "symbolic links are not followed";
            Content::Withheld(WarningCode::BlockedReference, text)
        } else if artifact.size_bytes > limits.input_bytes {
            let text = "the file exceeds the inspection limit";
            Content::Withheld(WarningCode::Limit, text)
        } else {
            local_content(self, &artifact)?
        };
        let files = tree.entries.into_iter().map(|entry| {
            let link = entry.mode == LINK_MODE;
            let kind = if link {
                EntryKind::Link
            } else {
                EntryKind::File
            };
            (entry.path, kind)
        });
        Ok(SnapshotSource {
            snapshot,
            path,
            artifact,
            content,
            files: SnapshotFiles::new(files),
            limits: limits.clone(),
        })
    }

    /// Inspect one file at a revision without changing the repository or the workspace.
    pub fn inspect_format_at_rev(&self, rev: &str, path: &str) -> Result<InspectionReport> {
        let source = self.load_inspection_source(rev, path, &Limits::default())?;
        Ok(source.inspect())
    }
}

fn local_content(repo: &TalosRepo, artifact: &Artifact) -> Result<Content> {
    let lazy = Content::Withheld(
        WarningCode::Lazy,
        "the file content is not available locally",
    );
    let layout = match repo.load_layout(&artifact.content_hash) {
        Ok(layout) => layout,
        Err(TalosError::LayoutNotFound(_) | TalosError::ObjectNotFound(_)) => return Ok(lazy),
        Err(error) => return Err(error),
    };
    if layout.size_bytes != artifact.size_bytes {
        return Err(TalosError::InvalidOperation(
            "the stored layout disagrees with the artifact size".into(),
        ));
    }
    let chunks = layout.referenced_chunks();
    if !chunks.iter().all(|chunk| repo.chunks().exists(chunk)) {
        return Ok(lazy);
    }
    let bytes = decode_layout(&layout, repo.chunks())?;
    let actual = Hash::of_bytes(&bytes);
    if actual != artifact.content_hash {
        return Err(TalosError::ContentHashMismatch {
            expected: artifact.content_hash.to_hex(),
            actual: actual.to_hex(),
        });
    }
    Ok(Content::Ready(bytes))
}

impl SnapshotSource {
    /// Parse the pinned bytes. References resolve only against paths in the same snapshot.
    pub fn inspect(&self) -> InspectionReport {
        let mut report = match &self.content {
            Content::Ready(bytes) => {
                let source = Source {
                    path: &self.path,
                    bytes,
                    files: Some(&self.files),
                };
                inspect_bytes(source, &self.limits)
            }
            Content::Withheld(code, message) => {
                inspect_name(&self.path, self.artifact.size_bytes, *code, message)
            }
        };
        report.snapshot = Some(self.snapshot.to_hex());
        report.content_hash = Some(self.artifact.content_hash.to_hex());
        report.artifact_kind = Some(self.artifact.kind);
        report
    }
}
