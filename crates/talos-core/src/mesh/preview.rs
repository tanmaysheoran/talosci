//! Triangle previews for STL and UGRID surfaces. Meshes within the triangle budget keep their
//! source faces; larger meshes are reduced by edge collapses that preserve their topology.

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::cas::{AuxStreamLayout, CellLayoutEntry, ChunkSource, HeadRef, Layout, LayoutBody};
use crate::error::{Result, TalosError};
use crate::mesh::aux::{decode_aux_section_body, scan_section_ranges};
use crate::mesh::cell::{decode_cell_geom, DecodedCellGeom};
use crate::mesh::head::decode_head_blob;
use crate::mesh::stl::parse_binary_stl;
use crate::mesh::ugrid;

use color::{face_colors, Rgb8};
use surface::{bounds, Bounds, Surface};

mod adjacency;
mod collapse;
mod color;
mod quadric;
mod simplify;
mod surface;
#[cfg(test)]
mod tests;

const MIN_TARGET_TRIANGLES: u32 = 12;

/// Lightweight indexed triangle mesh ready for direct Three.js `BufferGeometry` upload.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreviewMesh {
    pub original_triangle_count: u32,
    pub preview_triangle_count: u32,
    pub vertex_count: u32,
    /// Whether any source triangle is missing from the preview.
    pub decimated: bool,
    pub bbox_min: [f32; 3],
    pub bbox_max: [f32; 3],
    /// Flat `[x0, y0, z0, x1, y1, z1, ...]` vertex coordinates.
    pub positions: Vec<f32>,
    /// Flat `[i0, i1, i2, ...]` triangle indices into `positions`.
    pub indices: Vec<u32>,
    /// Flat `[nx0, ny0, nz0, ...]` smooth vertex normals.
    pub normals: Vec<f32>,
    /// Flat `[r0, g0, b0, ...]` sRGB vertex colors in `0..=1`. Present only when the source uses a
    /// recognized STL color convention. Vertices are repeated where differently colored faces meet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vertex_colors: Option<Vec<f32>>,
}

/// Decode a preview mesh aiming for at most `max_triangles`, with a minimum budget of 12.
///
/// Meshes within the budget keep their exact source coordinates and faces. Larger meshes are
/// simplified without closing openings, joining separate shells or folding faces over. The result
/// can exceed the budget when no further safe reduction exists. Triangles with non-finite
/// coordinates are omitted. `ugrid-v1` layouts preview their boundary surface only.
pub fn decode_preview<S: ChunkSource + ?Sized>(
    layout: &Layout,
    source: &S,
    max_triangles: u32,
) -> Result<PreviewMesh> {
    match &layout.body {
        LayoutBody::MeshCellsV1 {
            triangle_count,
            head,
            cells,
            aux,
            ..
        } => {
            let decoded: Vec<DecodedCellGeom> = cells
                .par_iter()
                .map(|cell| decode_cell_geom(&source.get(&cell.geom)?))
                .collect::<Result<_>>()?;
            let total: usize = decoded.iter().map(|cell| cell.triangles.len()).sum();
            if total != *triangle_count as usize {
                return Err(TalosError::MeshCodec(format!(
                    "GEOM cells hold {total} triangles, layout declares {triangle_count}"
                )));
            }
            let colors = cell_colors(head, aux, &decoded, source)?;
            let (points, faces) = join_cells(&decoded)?;
            let surface = Surface::weld(&points, faces, colors)?;
            finish(surface, *triangle_count, cell_bounds(cells), max_triangles)
        }
        LayoutBody::PolyMeshDeltaV1 { .. } => Err(TalosError::MeshCodec(
            "preview is unavailable for OpenFOAM polyMesh layouts".into(),
        )),
        LayoutBody::UgridV1 { grid, .. } => {
            let triangles = ugrid::boundary_triangles(layout, source)?;
            let count = grid.triangles + 2 * grid.quads;
            soup_preview(&triangles, None, count, max_triangles)
        }
        LayoutBody::RawCdc { .. } | LayoutBody::AdaptiveStreamsV1 { .. } => {
            let raw = match &layout.body {
                LayoutBody::RawCdc { chunks } => source.get_stream(chunks)?,
                _ => crate::streams::decode_bytes(layout, source)?,
            };
            if ugrid::looks_like_ugrid(&raw) {
                return Err(TalosError::MeshCodec(
                    "preview is unavailable for UGRID files stored as raw-cdc".into(),
                ));
            }
            preview_binary_stl(&raw, max_triangles)
        }
    }
}

/// Build a preview directly from binary STL bytes, with the same guarantees as [`decode_preview`].
pub fn preview_binary_stl(bytes: &[u8], max_triangles: u32) -> Result<PreviewMesh> {
    preview_stl_with_colors(bytes, max_triangles, None)
}

/// Preview binary STL with optional source-ordered sRGB8 triples from a CAD tessellator.
/// An explicit palette takes precedence over the lower precision STL attribute word.
pub fn preview_stl_with_colors(
    bytes: &[u8],
    max_triangles: u32,
    face_rgb: Option<&[u8]>,
) -> Result<PreviewMesh> {
    let stl = parse_binary_stl(bytes)?;
    let colors = match face_rgb {
        Some(rgb) if rgb.len() == stl.vertices.len() * 3 => {
            Some(rgb.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect())
        }
        Some(_) => {
            return Err(TalosError::MeshCodec(
                "expected one RGB triple per face".into(),
            ))
        }
        None => face_colors(&stl.header, &stl.attrs),
    };
    let triangles: Vec<[[f32; 3]; 3]> = stl
        .vertices
        .par_iter()
        .map(|triangle| triangle.map(|point| point.map(f32::from_bits)))
        .collect();
    soup_preview(&triangles, colors, stl.declared_count, max_triangles)
}

fn soup_preview(
    triangles: &[[[f32; 3]; 3]],
    colors: Option<Vec<Rgb8>>,
    original: u32,
    max_triangles: u32,
) -> Result<PreviewMesh> {
    let points = triangles.as_flattened();
    if points.len() >= u32::MAX as usize {
        return Err(too_large());
    }
    let faces = (0..triangles.len() as u32)
        .map(|t| [3 * t, 3 * t + 1, 3 * t + 2])
        .collect();
    let source_bounds = bounds(points.iter());
    let surface = Surface::weld(points, faces, colors)?;
    finish(surface, original, source_bounds, max_triangles)
}

fn finish(
    mut surface: Surface,
    original: u32,
    source_bounds: Bounds,
    max_triangles: u32,
) -> Result<PreviewMesh> {
    let target = max_triangles.max(MIN_TARGET_TRIANGLES) as usize;
    if surface.faces.len() > target {
        surface.drop_redundant_faces();
        if surface.faces.is_empty() {
            return Err(TalosError::MeshCodec(
                "mesh has no triangles with distinct corners to preview".into(),
            ));
        }
        simplify::simplify(&mut surface, target);
    }
    Ok(surface.into_preview(original, source_bounds))
}

type CellGeometry = (Vec<[f32; 3]>, Vec<[u32; 3]>);

fn join_cells(cells: &[DecodedCellGeom]) -> Result<CellGeometry> {
    let total: usize = cells.iter().map(|cell| cell.vertices.len()).sum();
    if total >= u32::MAX as usize {
        return Err(too_large());
    }
    let mut points = Vec::with_capacity(total);
    let mut faces = Vec::with_capacity(cells.iter().map(|cell| cell.triangles.len()).sum());
    for cell in cells {
        let base = points.len() as u32;
        points.extend(cell.vertices.iter().map(|bits| bits.map(f32::from_bits)));
        faces.extend(cell.triangles.iter().map(|face| face.map(|v| base + v)));
    }
    Ok((points, faces))
}

fn cell_bounds(cells: &[CellLayoutEntry]) -> Bounds {
    bounds(
        cells
            .iter()
            .flat_map(|cell| [&cell.bbox_min, &cell.bbox_max]),
    )
}

fn cell_colors<S: ChunkSource + ?Sized>(
    head: &HeadRef,
    aux: &AuxStreamLayout,
    cells: &[DecodedCellGeom],
    source: &S,
) -> Result<Option<Vec<Rgb8>>> {
    let header = decode_head_blob(&source.get(&head.hash)?)?.header;
    let total = cells.iter().map(|cell| cell.triangles.len()).sum();
    let attrs = match aux {
        AuxStreamLayout::Trivial => vec![0; total],
        AuxStreamLayout::Stream { size, chunks } => {
            let stream = source.get_stream(chunks)?;
            if stream.len() as u64 != *size {
                return Err(TalosError::MeshCodec("AUX stream size mismatch".into()));
            }
            let ranges = scan_section_ranges(&stream, cells.len())?;
            let sections: Vec<Vec<u16>> = cells
                .par_iter()
                .zip(ranges)
                .map(|(cell, (start, end))| {
                    let count = cell.triangles.len() as u32;
                    Ok(decode_aux_section_body(&stream[start..end], count)?.attrs)
                })
                .collect::<Result<_>>()?;
            sections.concat()
        }
    };
    Ok(face_colors(&header, &attrs))
}

fn too_large() -> TalosError {
    TalosError::MeshCodec("mesh has too many vertices to preview".into())
}
