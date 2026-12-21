use super::*;
use crate::cas::InMemoryChunkStore;

struct FallbackChunks<'a> {
    primary: &'a FsChunkStore,
    temp: &'a InMemoryChunkStore,
}

impl ChunkSource for FallbackChunks<'_> {
    fn get(&self, hash: &Hash) -> Result<Vec<u8>> {
        if self.temp.exists(hash) {
            self.temp.get(hash)
        } else {
            self.primary.get(hash)
        }
    }

    fn exists(&self, hash: &Hash) -> bool {
        self.temp.exists(hash) || self.primary.exists(hash)
    }
}

impl TalosRepo {
    pub(in crate::repo) fn geometry_diff(
        &self,
        old: &Artifact,
        new: &Artifact,
        heatmap: bool,
    ) -> Result<Option<MeshGeomDiff>> {
        if old.kind != ArtifactKind::CadStl || new.kind != ArtifactKind::CadStl {
            return Ok(None);
        }
        let meta = |art: &Artifact| -> Option<MeshSemanticMeta> {
            serde_json::from_value(art.semantic_meta.clone()?).ok()
        };
        Ok(diff_stl_layouts(
            &self.load_layout(&old.content_hash)?,
            &self.load_layout(&new.content_hash)?,
            meta(old).as_ref(),
            meta(new).as_ref(),
            &self.chunks,
            heatmap,
        )
        .ok())
    }

    pub(in crate::repo) fn geometry_diff_workspace(
        &self,
        path: &str,
        old: &Artifact,
        disk: &Path,
        heatmap: bool,
    ) -> Result<Option<MeshGeomDiff>> {
        if old.kind != ArtifactKind::CadStl {
            return Ok(None);
        }
        let bytes = fs::read(disk)?;
        if ArtifactKind::classify(path, &bytes) != ArtifactKind::CadStl {
            return Ok(None);
        }
        let temp = InMemoryChunkStore::new();
        let out = encode_file(
            path,
            ArtifactKind::CadStl,
            &bytes,
            &self.config.mesh_codec_config(),
            &temp,
        )?;
        let old_meta = old
            .semantic_meta
            .clone()
            .and_then(|v| serde_json::from_value::<MeshSemanticMeta>(v).ok());
        let source = FallbackChunks {
            primary: &self.chunks,
            temp: &temp,
        };
        Ok(diff_stl_layouts(
            &self.load_layout(&old.content_hash)?,
            &out.layout,
            old_meta.as_ref(),
            out.semantic_meta.as_ref(),
            &source,
            heatmap,
        )
        .ok())
    }

    pub fn diff(
        &self,
        base_rev: &str,
        head_rev: &str,
        include_heatmap: bool,
    ) -> Result<RepoDiffReport> {
        let value = self.compare(Some(base_rev), Some(head_rev), false, &[], include_heatmap)?;
        Ok(serde_json::from_value(value)?)
    }
}
