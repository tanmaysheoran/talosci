use std::io;
use std::path::{Path, PathBuf};

use super::decode_layout_to_file;
use crate::cas::polymesh_delta::scratch::{explain, require};
use crate::cas::polymesh_delta::{decode_raw_to, PolyMeshDecoder};
use crate::cas::{ChunkSource, Hash, Layout, LayoutBody, PolyMeshRole};
use crate::error::{Result, TalosError};
use crate::repo::config::GpuBackend;

struct ScratchSource<'a, S: ?Sized> {
    chunks: &'a S,
    scratch: &'a Path,
}

impl<S: ChunkSource + ?Sized> ChunkSource for ScratchSource<'_, S> {
    fn get(&self, hash: &Hash) -> Result<Vec<u8>> {
        self.chunks.get(hash)
    }

    fn exists(&self, hash: &Hash) -> bool {
        self.chunks.exists(hash)
    }

    fn gpu_preference(&self) -> Option<bool> {
        self.chunks.gpu_preference()
    }

    fn gpu_backend(&self) -> GpuBackend {
        self.chunks.gpu_backend()
    }

    fn cuda_preference(&self) -> Option<bool> {
        self.chunks.cuda_preference()
    }

    fn scratch_directory(&self) -> Option<&Path> {
        Some(self.scratch)
    }
}

pub(crate) type LayoutOrder = Option<(Hash, bool, Hash)>;

pub(crate) fn layout_order(layout: &Layout) -> LayoutOrder {
    let LayoutBody::PolyMeshDeltaV1 {
        role, base, patch, ..
    } = &layout.body
    else {
        return None;
    };
    Some((
        base.first()?.hash,
        *role == PolyMeshRole::Points,
        patch.hash,
    ))
}

pub(crate) struct LayoutVerifier<'a, S: ?Sized> {
    source: ScratchSource<'a, S>,
    polymesh: PolyMeshDecoder,
    base_points: Option<Hash>,
}

impl<'a, S: ChunkSource + ?Sized> LayoutVerifier<'a, S> {
    pub(crate) fn new(chunks: &'a S, scratch: &'a Path) -> Self {
        Self {
            source: ScratchSource { chunks, scratch },
            polymesh: PolyMeshDecoder::default(),
            base_points: None,
        }
    }

    pub(crate) fn verify(&mut self, layout: &Layout) -> Result<()> {
        let base_points = layout_order(layout).map(|(base, ..)| base);
        if self.base_points != base_points {
            self.polymesh = PolyMeshDecoder::default();
            self.base_points = base_points;
        }
        match &layout.body {
            LayoutBody::RawCdc { chunks } => {
                decode_raw_to(layout, chunks, &self.source, &mut io::sink())
            }
            LayoutBody::PolyMeshDeltaV1 { .. } => self.polymesh.verify(layout, &self.source),
            LayoutBody::AdaptiveStreamsV1 { .. } => {
                crate::streams::decode_to(layout, &self.source, &mut io::sink())
            }
            LayoutBody::UgridV1 { .. } | LayoutBody::MeshCellsV1 { .. } => self
                .verify_file(layout)
                .map_err(|error| explain(error, self.source.scratch)),
        }
    }

    fn verify_file(&self, layout: &Layout) -> Result<()> {
        let scratch = tempfile::tempdir_in(self.source.scratch)?;
        require(scratch.path(), "decoded file", &[layout.size_bytes])?;
        decode_layout_to_file(layout, &self.source, &scratch.path().join("decoded"))?;
        scratch.close()?;
        Ok(())
    }
}

pub(crate) fn scratch_root(protected: &[&Path]) -> Result<PathBuf> {
    let root = std::env::temp_dir().canonicalize()?;
    for path in protected {
        if root.starts_with(path.canonicalize()?) {
            return Err(TalosError::InvalidOperation(format!(
                "temporary directory '{}' is inside the repository being checked; \
                 set TMPDIR to a directory outside it",
                root.display()
            )));
        }
    }
    Ok(root)
}
