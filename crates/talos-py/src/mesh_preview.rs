use super::*;
use talos_core::cas::{Layout, LayoutBody};
use talos_core::mesh::preview::{preview_stl_with_colors, PreviewMesh};
use talos_core::mesh::DEFAULT_MAX_MESH_BYTES;
use talos_core::TalosError;

const MAX_JSON_TRIANGLES: u32 = 200_000;
const MAX_PREVIEW_TRIANGLES: u32 = 2_000_000;
const WORD: usize = 4;

pyo3::create_exception!(
    talos_ci._native,
    PreviewLimitError,
    PyRuntimeError,
    "The requested preview exceeds a size limit."
);

#[derive(serde::Serialize)]
struct Metadata {
    schema: &'static str,
    original_triangle_count: u32,
    preview_triangle_count: u32,
    vertex_count: u32,
    decimated: bool,
    bbox_min: [f32; 3],
    bbox_max: [f32; 3],
    has_vertex_colors: bool,
}

/// A decoded preview that can be rendered as JSON or as a packed binary payload.
#[pyclass(frozen)]
pub(super) struct MeshPreview {
    mesh: PreviewMesh,
    budget: u32,
}

#[pymethods]
impl MeshPreview {
    /// Return the preview fields and arrays as a JSON object.
    fn to_json(&self, py: Python<'_>) -> PyResult<String> {
        self.check_count(self.budget.max(MAX_JSON_TRIANGLES))?;
        py.allow_threads(|| json(&self.mesh))
    }

    /// Return length-prefixed JSON metadata followed by aligned little-endian arrays.
    fn to_bytes<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyBytes>> {
        self.check_count(self.budget)?;
        let mesh = &self.mesh;
        py.allow_threads(|| check_arrays(mesh))
            .map_err(PyRuntimeError::new_err)?;

        let metadata = serde_json::to_vec(&Metadata {
            schema: "talos.mesh-preview.v1",
            original_triangle_count: mesh.original_triangle_count,
            preview_triangle_count: mesh.preview_triangle_count,
            vertex_count: mesh.vertex_count,
            decimated: mesh.decimated,
            bbox_min: mesh.bbox_min,
            bbox_max: mesh.bbox_max,
            has_vertex_colors: mesh.vertex_colors.is_some(),
        })
        .map_err(to_py_err)?;
        let metadata_length = u32::try_from(metadata.len()).map_err(to_py_err)?;
        let start = (WORD + metadata.len()).next_multiple_of(WORD);
        let words = mesh.positions.len()
            + mesh.normals.len()
            + mesh.indices.len()
            + mesh.vertex_colors.as_ref().map_or(0, Vec::len);

        PyBytes::new_with(py, start + words * WORD, |out| {
            out[..WORD].copy_from_slice(&metadata_length.to_le_bytes());
            out[WORD..WORD + metadata.len()].copy_from_slice(&metadata);
            let vectors = mesh.positions.iter().chain(&mesh.normals);
            let colors = mesh.vertex_colors.iter().flatten();
            let packed = vectors
                .map(|value| value.to_le_bytes())
                .chain(mesh.indices.iter().map(|value| value.to_le_bytes()))
                .chain(colors.map(|value| value.to_le_bytes()));
            for (slot, word) in out[start..].chunks_exact_mut(WORD).zip(packed) {
                slot.copy_from_slice(&word);
            }
            Ok(())
        })
    }
}

impl MeshPreview {
    fn check_count(&self, limit: u32) -> PyResult<()> {
        let count = self.mesh.preview_triangle_count;
        if count <= limit {
            return Ok(());
        }
        Err(PreviewLimitError::new_err(format!(
            "The mesh could not be reduced to {limit} triangles; the smallest preview has {count}."
        )))
    }

    fn accept(mesh: PreviewMesh, budget: u32, original: bool) -> PyResult<Self> {
        if original {
            if mesh.original_triangle_count > budget {
                return Err(PreviewLimitError::new_err(over_budget(
                    u64::from(mesh.original_triangle_count),
                    budget,
                )));
            }
            if mesh.decimated || mesh.preview_triangle_count != mesh.original_triangle_count {
                return Err(PreviewLimitError::new_err(
                    "The original mesh has triangles that cannot be displayed exactly.",
                ));
            }
        }
        Ok(Self { mesh, budget })
    }
}

fn over_budget(triangles: u64, budget: u32) -> String {
    format!("The original mesh has {triangles} triangles, above the requested limit of {budget}.")
}

fn over_size(bytes: u64) -> String {
    format!(
        "The mesh is {bytes} bytes, above the preview source limit of {DEFAULT_MAX_MESH_BYTES}."
    )
}

fn check_budget(max_triangles: u32) -> PyResult<()> {
    if (1..=MAX_PREVIEW_TRIANGLES).contains(&max_triangles) {
        return Ok(());
    }
    Err(PyValueError::new_err(format!(
        "max_triangles must be between 1 and {MAX_PREVIEW_TRIANGLES}"
    )))
}

fn refusal(layout: &Layout, budget: u32, original: bool) -> Option<String> {
    let (triangles, source_bytes) = match &layout.body {
        LayoutBody::MeshCellsV1 { triangle_count, .. } => {
            (Some(u64::from(*triangle_count)), layout.size_bytes)
        }
        LayoutBody::RawCdc { .. } | LayoutBody::AdaptiveStreamsV1 { .. } => {
            (None, layout.size_bytes)
        }
        LayoutBody::UgridV1 { grid, .. } => (
            Some(u64::from(grid.triangles) + 2 * u64::from(grid.quads)),
            0,
        ),
        LayoutBody::PolyMeshDeltaV1 { .. } => (None, 0),
    };
    if let Some(count) = triangles.filter(|count| original && *count > u64::from(budget)) {
        return Some(over_budget(count, budget));
    }
    (source_bytes > DEFAULT_MAX_MESH_BYTES as u64).then(|| over_size(source_bytes))
}

fn check_arrays(mesh: &PreviewMesh) -> Result<(), &'static str> {
    let components = mesh.vertex_count as usize * 3;
    if mesh.positions.len() != components
        || mesh.normals.len() != components
        || mesh.indices.len() != mesh.preview_triangle_count as usize * 3
        || mesh
            .vertex_colors
            .as_ref()
            .is_some_and(|colors| colors.len() != components)
    {
        return Err("The preview arrays do not match their declared counts.");
    }
    if mesh.indices.iter().any(|index| *index >= mesh.vertex_count) {
        return Err("The preview refers to a missing vertex.");
    }
    let mut coordinates = mesh
        .positions
        .iter()
        .chain(&mesh.normals)
        .chain(&mesh.bbox_min)
        .chain(&mesh.bbox_max);
    if !coordinates.all(|value| value.is_finite()) {
        return Err("The preview contains non-finite coordinates.");
    }
    let mut colors = mesh.vertex_colors.iter().flatten();
    if !colors.all(|value| (0.0..=1.0).contains(value)) {
        return Err("The preview contains invalid vertex colors.");
    }
    Ok(())
}

/// Preview a binary STL held in memory.
#[pyfunction]
#[pyo3(signature = (data, max_triangles, original=false, *, face_rgb=None))]
pub(super) fn preview_stl(
    py: Python<'_>,
    data: &[u8],
    max_triangles: u32,
    original: bool,
    face_rgb: Option<&[u8]>,
) -> PyResult<MeshPreview> {
    check_budget(max_triangles)?;
    if data.len() > DEFAULT_MAX_MESH_BYTES {
        return Err(PreviewLimitError::new_err(over_size(data.len() as u64)));
    }
    let declared = data
        .get(80..84)
        .and_then(|raw| raw.try_into().ok())
        .map(u32::from_le_bytes);
    if let Some(count) = declared.filter(|count| original && *count > max_triangles) {
        return Err(PreviewLimitError::new_err(over_budget(
            u64::from(count),
            max_triangles,
        )));
    }
    let mesh = py
        .allow_threads(|| preview_stl_with_colors(data, max_triangles, face_rgb))
        .map_err(repo_err)?;
    MeshPreview::accept(mesh, max_triangles, original)
}

#[pymethods]
impl NativeRepo {
    /// Preview a mesh file recorded in a snapshot.
    #[pyo3(signature = (rev, rel_path, max_triangles, original=false))]
    fn preview_at_rev(
        &self,
        py: Python<'_>,
        rev: &str,
        rel_path: &str,
        max_triangles: u32,
        original: bool,
    ) -> PyResult<MeshPreview> {
        check_budget(max_triangles)?;
        let built = py.allow_threads(|| {
            self.call(|repo| {
                let path = repo.normalize_rel_path(rel_path)?;
                let tree = repo.snapshot_tree(rev)?;
                let entry = tree
                    .entries
                    .iter()
                    .find(|entry| entry.path == path)
                    .ok_or_else(|| TalosError::ObjectNotFound(format!("{rev}:{path}")))?;
                let content = repo.get_artifact(&entry.artifact_id)?.content_hash;
                if let Some(reason) = refusal(&repo.load_layout(&content)?, max_triangles, original)
                {
                    return Ok(Err(reason));
                }
                repo.mesh_preview_at_rev(rev, &path, max_triangles).map(Ok)
            })
        })?;
        let mesh = built.map_err(PreviewLimitError::new_err)?;
        MeshPreview::accept(mesh, max_triangles, original)
    }

    /// Preview stored mesh content by its content hash.
    #[pyo3(signature = (content_hash, max_triangles, original=false))]
    fn preview_content(
        &self,
        py: Python<'_>,
        content_hash: &str,
        max_triangles: u32,
        original: bool,
    ) -> PyResult<MeshPreview> {
        check_budget(max_triangles)?;
        let content = parse_hash(content_hash)?;
        let built = py.allow_threads(|| {
            self.call(|repo| {
                if let Some(reason) = refusal(&repo.load_layout(&content)?, max_triangles, original)
                {
                    return Ok(Err(reason));
                }
                repo.mesh_preview(content_hash, max_triangles).map(Ok)
            })
        })?;
        let mesh = built.map_err(PreviewLimitError::new_err)?;
        MeshPreview::accept(mesh, max_triangles, original)
    }
}
