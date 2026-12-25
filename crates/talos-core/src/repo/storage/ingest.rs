use super::planner::CodecPolicy;
use super::*;
use crate::cas::durability::{checkpoint, Event};
use crate::cas::{ENCODING_MESH_CELLS_V1, ENCODING_RAW_CDC};
use crate::mesh::canon::canonicalize_and_sort;
use crate::mesh::meta::{compute_semantic_meta_from_canonical, compute_semantic_meta_from_stl};
use crate::mesh::stl::parse_binary_stl;
use crate::repo::config::AdaptiveScope;
use workspace::file_mode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::repo) enum ChunkOrigin {
    Encoder,
    Prepared,
}

impl TalosRepo {
    pub(in crate::repo) fn reusable_layout(
        &self,
        content_hash: &Hash,
        expected_size: u64,
    ) -> Result<Option<(Layout, Option<String>)>> {
        let Some(row) = self.index.get_layout(content_hash)? else {
            return Ok(None);
        };
        let layout = self.load_layout(content_hash)?;
        if layout.size_bytes != expected_size {
            return Err(TalosError::InvalidOperation(format!(
                "indexed layout size {} disagrees with expected size {} for {}",
                layout.size_bytes, expected_size, content_hash
            )));
        }
        for chunk in layout.referenced_chunks() {
            if !self.has_raw_blob("chunk", &chunk)? {
                return Ok(None);
            }
        }
        Ok(Some((layout, row.fallback_reason)))
    }

    pub(in crate::repo) fn ingest_link(
        &self,
        rel: &str,
        target: &[u8],
    ) -> Result<(Hash, Artifact, String, Option<String>)> {
        self.validate_link(rel, target)?;
        let kind = ArtifactKind::GenericText;
        let result = encode_file(
            "link.txt",
            kind,
            target,
            &self.config.mesh_codec_config(),
            &self.chunks,
        )?;
        self.store_ingested_layout(kind, result.layout, None, None, ChunkOrigin::Encoder)
    }

    /// Ingest raw bytes directly into CAS + Artifact objects without writing to the workspace.
    pub fn ingest_bytes(&self, rel_path: &str, bytes: &[u8]) -> Result<AddedFileReport> {
        let _guard = self.write_lock()?;
        self.ingest_locked_bytes(rel_path, bytes)
    }

    pub(in crate::repo) fn ingest_locked_bytes(
        &self,
        rel_path: &str,
        bytes: &[u8],
    ) -> Result<AddedFileReport> {
        let codec_cfg = self.config.mesh_codec_config();
        let (artifact_id, artifact, encoding, fallback_reason) =
            self.ingest_bytes_with_policy(rel_path, bytes, &codec_cfg, false)?;
        Ok(AddedFileReport {
            path: rel_path.to_string(),
            artifact_id,
            content_hash: artifact.content_hash,
            size_bytes: artifact.size_bytes,
            kind: artifact.kind,
            encoding,
            hydration: Hydration::Eager,
            fallback_reason,
        })
    }

    /// Ingest raw bytes into CAS + Layout + Artifact objects (atomic crash-safe ordering!).
    pub fn ingest_bytes_with_config(
        &self,
        rel_path: &str,
        bytes: &[u8],
        codec_cfg: &MeshCodecConfig,
    ) -> Result<(Hash, Artifact, String, Option<String>)> {
        let _guard = self.write_lock()?;
        let policy = CodecPolicy {
            mesh: codec_cfg,
            adaptive: AdaptiveScope::None,
            replace_layout: false,
        };
        self.ingest_selected(rel_path, bytes, policy)
    }

    pub(in crate::repo) fn ingest_bytes_with_policy(
        &self,
        rel_path: &str,
        bytes: &[u8],
        codec_cfg: &MeshCodecConfig,
        force_replace_layout: bool,
    ) -> Result<(Hash, Artifact, String, Option<String>)> {
        let policy = CodecPolicy {
            mesh: codec_cfg,
            adaptive: if force_replace_layout {
                AdaptiveScope::None
            } else {
                self.config.codec.adaptive_scope()
            },
            replace_layout: force_replace_layout,
        };
        self.ingest_selected(rel_path, bytes, policy)
    }

    fn ingest_selected(
        &self,
        rel_path: &str,
        bytes: &[u8],
        policy: CodecPolicy<'_>,
    ) -> Result<(Hash, Artifact, String, Option<String>)> {
        let kind = ArtifactKind::classify(rel_path, bytes);
        if !policy.replace_layout {
            let content_hash = Hash::of_bytes(bytes);
            if let Some((existing, fallback_reason)) =
                self.reusable_layout(&content_hash, bytes.len() as u64)?
            {
                let reuse = existing.encoding_name() != ENCODING_RAW_CDC
                    || !policy.wants_mesh_codec(rel_path, kind, fallback_reason.as_deref());
                if reuse && self.adopt_layout(&existing)? {
                    let semantic_meta = (kind == ArtifactKind::CadStl)
                        .then(|| parse_binary_stl(bytes).ok())
                        .flatten()
                        .map(|stl| {
                            let canonical = existing.encoding_name() == ENCODING_MESH_CELLS_V1
                                || matches!(
                                    fallback_reason.as_deref(),
                                    Some("candidate_limit" | "no_size_gain" | "roundtrip_mismatch")
                                );
                            if canonical {
                                compute_semantic_meta_from_canonical(&canonicalize_and_sort(&stl))
                            } else {
                                compute_semantic_meta_from_stl(&stl)
                            }
                        });
                    let artifact = Artifact::new(
                        kind,
                        existing.size_bytes,
                        existing.content_hash,
                        semantic_meta.map(serde_json::to_value).transpose()?,
                    );
                    let artifact_id = self.objects.put(&artifact)?;
                    return Ok((
                        artifact_id,
                        artifact,
                        existing.encoding_name().to_string(),
                        fallback_reason,
                    ));
                }
            }
        }
        let outcome = policy.encode(rel_path, kind, bytes, &self.chunks)?;
        let fallback = outcome
            .fallback_reason
            .map(|reason| reason.as_str().to_string());
        self.store_ingested_layout(
            kind,
            outcome.layout,
            outcome.semantic_meta,
            fallback,
            ChunkOrigin::Encoder,
        )
    }

    pub(in crate::repo) fn store_ingested_layout(
        &self,
        kind: ArtifactKind,
        layout: Layout,
        semantic_meta: Option<MeshSemanticMeta>,
        fallback_reason: Option<String>,
        origin: ChunkOrigin,
    ) -> Result<(Hash, Artifact, String, Option<String>)> {
        layout.validate()?;
        let required = layout.referenced_chunks();
        match origin {
            ChunkOrigin::Encoder => {
                if let Some(missing) = required.iter().find(|chunk| !self.chunks.exists(chunk)) {
                    return Err(TalosError::ChunkNotFound(missing.to_hex()));
                }
            }
            ChunkOrigin::Prepared => self.chunks.confirm(&required)?,
        }
        let layout_id = self.objects.put(&layout)?;
        let encoding = layout.encoding_name().to_string();
        let artifact = Artifact::new(
            kind,
            layout.size_bytes,
            layout.content_hash,
            semantic_meta.map(serde_json::to_value).transpose()?,
        );
        let artifact_id = self.objects.put(&artifact)?;
        self.index.upsert_layout(
            &layout.content_hash,
            &encoding,
            &layout_id,
            fallback_reason.as_deref(),
        )?;
        checkpoint(Event::LayoutSelected, &self.objects.object_path(&layout_id))?;
        Ok((artifact_id, artifact, encoding, fallback_reason))
    }

    fn adopt_layout(&self, layout: &Layout) -> Result<bool> {
        match self.chunks.confirm(&layout.referenced_chunks()) {
            Ok(()) => {}
            Err(TalosError::ChunkNotFound(_)) => return Ok(false),
            Err(error) => return Err(error),
        }
        self.confirm_raw_blobs("layout", &[layout.content_hash])?;
        Ok(true)
    }

    /// Ingest a workspace file into CAS + Layout + Artifact without modifying staging.
    pub fn ingest_workspace_file(&self, raw_path: &str) -> Result<AddedFileReport> {
        let _guard = self.write_lock()?;
        self.ingest_locked_file(raw_path)
    }

    pub(in crate::repo) fn ingest_locked_file(&self, raw_path: &str) -> Result<AddedFileReport> {
        let rel = self.normalize_rel_path(raw_path)?;
        let abs = self.checked_leaf(&rel)?;
        let meta = fs::symlink_metadata(&abs)?;
        let mode = file_mode::mode(&meta)?;
        let size_bytes = meta.len();
        let (artifact_id, artifact, encoding, fallback_reason) = if mode == file_mode::LINK {
            self.ingest_link(&rel, &file_mode::link_bytes(&abs)?)?
        } else {
            let mapped = mapped_file(&abs, size_bytes)?;
            let bytes = mapped.as_deref().unwrap_or_default();
            self.ingest_bytes_with_policy(&rel, bytes, &self.config.mesh_codec_config(), false)?
        };
        Ok(AddedFileReport {
            path: rel,
            artifact_id,
            content_hash: artifact.content_hash,
            size_bytes,
            kind: artifact.kind,
            encoding,
            hydration: if mode != file_mode::LINK
                && size_bytes >= self.config.repo.lazy_threshold_bytes
            {
                Hydration::Lazy
            } else {
                Hydration::Eager
            },
            fallback_reason,
        })
    }

    /// Materialize a stored `Artifact` by ID into a workspace-relative path (used on DAG cache hits).
    pub fn materialize_artifact_to_path(&self, artifact_id: &Hash, raw_path: &str) -> Result<()> {
        let rel = self.normalize_rel_path(raw_path)?;
        let art: Artifact = self.objects.get(artifact_id)?;
        let layout = self.load_layout(&art.content_hash)?;
        let abs = self.checked_file(&rel)?;
        let already = abs.exists()
            && fs::metadata(&abs)
                .map(|m| m.len() == art.size_bytes)
                .unwrap_or(false)
            && hash_file(&abs)
                .map(|h| h == art.content_hash)
                .unwrap_or(false);
        if !already {
            decode_layout_to_file(&layout, &self.chunks, &abs)?;
        }
        Ok(())
    }
}
