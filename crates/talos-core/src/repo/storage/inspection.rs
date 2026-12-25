use super::*;

impl TalosRepo {
    pub fn mesh_inspect(&self, path_or_hash: &str) -> Result<MeshInspectReport> {
        let ch = self.resolve_content_hash(path_or_hash)?;
        let row = self
            .index
            .get_layout(&ch)?
            .ok_or_else(|| TalosError::LayoutNotFound(ch.to_hex()))?;
        let layout = self.load_layout(&ch)?;
        Ok(inspect_layout(&layout, row.fallback_reason))
    }

    pub fn mesh_verify(&self, path_or_hash: &str) -> Result<VerifyReport> {
        let ch = self.resolve_content_hash(path_or_hash)?;
        let layout = self.load_layout(&ch)?;
        match &layout.body {
            LayoutBody::RawCdc { chunks } => {
                crate::cas::polymesh_delta::decode_raw_to(
                    &layout,
                    chunks,
                    &self.chunks,
                    &mut std::io::sink(),
                )?;
            }
            LayoutBody::PolyMeshDeltaV1 { .. } => {
                PolyMeshDecoder::default().verify(&layout, &self.chunks)?;
            }
            LayoutBody::UgridV1 { .. } => {
                ugrid::decode_to(&layout, &self.chunks, &mut std::io::sink())?;
            }
            LayoutBody::AdaptiveStreamsV1 { .. } => {
                crate::streams::decode_to(&layout, &self.chunks, &mut std::io::sink())?;
            }
            _ => {
                decode_layout(&layout, &self.chunks)?;
            }
        }
        Ok(VerifyReport {
            content_hash: ch,
            encoding: layout.encoding_name().to_string(),
            size_bytes: layout.size_bytes,
            ok: true,
        })
    }

    pub fn mesh_preview(&self, path_or_hash: &str, max_triangles: u32) -> Result<PreviewMesh> {
        let ch = self.resolve_content_hash(path_or_hash)?;
        let layout = self.load_layout(&ch)?;
        self.preview_layout(path_or_hash, &layout, max_triangles)
    }

    pub(in crate::repo) fn preview_layout(
        &self,
        path: &str,
        layout: &Layout,
        max_triangles: u32,
    ) -> Result<PreviewMesh> {
        if matches!(layout.body, LayoutBody::RawCdc { .. }) && ugrid::is_ugrid_path(path) {
            return Err(TalosError::MeshCodec(
                "preview is unavailable for UGRID files stored as raw-cdc".into(),
            ));
        }
        decode_preview(layout, &self.chunks, max_triangles)
    }
}
