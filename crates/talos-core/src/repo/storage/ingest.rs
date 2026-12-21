use super::*;

impl TalosRepo {
    /// Ingest raw bytes directly into CAS + Artifact objects without writing to the workspace.
    pub fn ingest_bytes(&self, rel_path: &str, bytes: &[u8]) -> Result<AddedFileReport> {
        let codec_cfg = self.config.mesh_codec_config();
        let (artifact_id, artifact, encoding, fallback_reason) =
            self.ingest_bytes_with_config(rel_path, bytes, &codec_cfg)?;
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
        let kind = ArtifactKind::classify(rel_path, bytes);
        let outcome = encode_file(rel_path, kind, bytes, codec_cfg, &self.chunks)?;
        let fallback = outcome
            .fallback_reason
            .map(|reason| reason.as_str().to_string());
        self.store_ingested_layout(kind, outcome.layout, outcome.semantic_meta, fallback)
    }

    pub(in crate::repo) fn store_ingested_layout(
        &self,
        kind: ArtifactKind,
        layout: Layout,
        semantic_meta: Option<MeshSemanticMeta>,
        fallback_reason: Option<String>,
    ) -> Result<(Hash, Artifact, String, Option<String>)> {
        let layout_id = self.objects.put(&layout)?;
        let encoding = layout.encoding_name().to_string();
        self.index.upsert_layout(
            &layout.content_hash,
            &encoding,
            &layout_id,
            fallback_reason.as_deref(),
        )?;

        let artifact = Artifact::new(
            kind,
            layout.size_bytes,
            layout.content_hash,
            semantic_meta.map(serde_json::to_value).transpose()?,
        );
        let artifact_id = self.objects.put(&artifact)?;
        Ok((artifact_id, artifact, encoding, fallback_reason))
    }

    /// Ingest a workspace file into CAS + Layout + Artifact without modifying staging.
    pub fn ingest_workspace_file(&self, raw_path: &str) -> Result<AddedFileReport> {
        let rel = self.normalize_rel_path(raw_path)?;
        let abs = self.abs_path(&rel);
        let meta = fs::metadata(&abs)?;
        let size_bytes = meta.len();
        let mapped = mapped_file(&abs, size_bytes)?;
        let bytes = mapped.as_deref().unwrap_or_default();
        let cfg = self.config.mesh_codec_config();
        let (artifact_id, artifact, encoding, fallback_reason) =
            self.ingest_bytes_with_config(&rel, bytes, &cfg)?;
        Ok(AddedFileReport {
            path: rel,
            artifact_id,
            content_hash: artifact.content_hash,
            size_bytes,
            kind: artifact.kind,
            encoding,
            hydration: if size_bytes >= self.config.repo.lazy_threshold_bytes {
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
        let abs = self.abs_path(&rel);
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
