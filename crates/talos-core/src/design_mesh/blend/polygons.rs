use super::super::{Result, Scene, MAX_TRIANGLES, MAX_VERTICES};
use super::archive::{Archive, Record};
use super::custom_data::{read_corner_verts, read_material_indices, read_positions};
use super::failure::Failure;
use super::triangulate::triangulate;
use std::collections::{BTreeMap, BTreeSet};

const MAX_POLYGON: usize = 128;
const MAX_LOOPS: usize = 3 * MAX_TRIANGLES;

type Decoded<T> = std::result::Result<T, Failure>;
type Triangles = BTreeMap<u32, Vec<[u32; 3]>>;

pub(super) struct Mesh {
    pub vertices: Vec<[f64; 3]>,
    pub materials: Triangles,
    pub polygon_count: usize,
}

fn first_count(record: Record<'_, '_>, names: &[&str], limit: usize) -> Decoded<usize> {
    let Some(name) = names.iter().find(|name| record.has(name)) else {
        return Ok(0);
    };
    let count =
        usize::try_from(record.i32(name)?).map_err(|_| format!("Blender {name} is negative"))?;
    if count > limit {
        return Err(Failure::File(format!(
            "Blender {name} exceeds the scene limit"
        )));
    }
    Ok(count)
}

fn opt_ptr(record: Record<'_, '_>, name: &str) -> Result<u64> {
    if record.has(name) {
        record.pointer(&[name])
    } else {
        Ok(0)
    }
}

fn check_vertices(source_vertices: &mut usize, vertex_count: usize) -> Decoded<()> {
    let total = source_vertices
        .checked_add(vertex_count)
        .filter(|&v| v <= MAX_VERTICES)
        .ok_or_else(|| {
            Failure::File("Blender source vertex work exceeds the scene limit".into())
        })?;
    *source_vertices = total;
    Ok(())
}

impl Mesh {
    pub fn has_faces(record: Record<'_, '_>) -> Decoded<bool> {
        Ok(
            first_count(record, &["faces_num", "totpoly"], MAX_TRIANGLES)? != 0
                || first_count(record, &["totface"], MAX_TRIANGLES)? != 0,
        )
    }

    pub fn read(
        archive: &Archive<'_>,
        record: Record<'_, '_>,
        source_vertices: &mut usize,
        scene: &mut Scene,
    ) -> Decoded<Self> {
        let graceful = archive.version >= 280;
        let vertex_count = first_count(record, &["verts_num", "totvert"], MAX_VERTICES)?;
        let offset_ptr = ["face_offset_indices", "poly_offset_indices"]
            .into_iter()
            .find(|name| record.has(name))
            .map(|name| record.pointer(&[name]))
            .transpose()?
            .unwrap_or(0);
        if offset_ptr != 0 {
            return Self::read_offsets(
                record,
                vertex_count,
                offset_ptr,
                source_vertices,
                graceful,
                scene,
            );
        }
        let (mpoly_ptr, mloop_ptr) = (opt_ptr(record, "mpoly")?, opt_ptr(record, "mloop")?);
        let polygon_count = first_count(record, &["faces_num", "totpoly"], MAX_TRIANGLES)?;
        if polygon_count != 0 && mpoly_ptr != 0 && mloop_ptr != 0 {
            return Self::read_polys(
                record,
                vertex_count,
                polygon_count,
                mpoly_ptr,
                mloop_ptr,
                source_vertices,
                graceful,
                scene,
            );
        }
        let face_count = first_count(record, &["totface"], MAX_TRIANGLES)?;
        let mut mesh = Self::empty(face_count);
        if face_count == 0 {
            return Ok(mesh);
        }
        check_vertices(source_vertices, vertex_count)?;
        mesh.vertices = read_positions(record, vertex_count)?;
        let mut emitted = 0;
        for face in record.array(record.pointer(&["mface"])?, "MFace", face_count)? {
            let c = [
                face.uint("v1")?,
                face.uint("v2")?,
                face.uint("v3")?,
                face.uint("v4")?,
            ];
            let arity = if c[3] == 0 { 3 } else { 4 };
            mesh.face(
                &c[..arity],
                face.uint("mat_nr")?,
                &mut emitted,
                graceful,
                scene,
            )?;
        }
        Ok(mesh)
    }

    fn read_offsets(
        record: Record<'_, '_>,
        vertex_count: usize,
        offset_ptr: u64,
        source_vertices: &mut usize,
        graceful: bool,
        scene: &mut Scene,
    ) -> Decoded<Self> {
        let face_count = first_count(record, &["faces_num", "totpoly"], MAX_TRIANGLES)?;
        let mut mesh = Self::empty(face_count);
        if face_count == 0 {
            return Ok(mesh);
        }
        check_vertices(source_vertices, vertex_count)?;
        mesh.vertices = read_positions(record, vertex_count)?;
        let loop_count = first_count(record, &["corners_num", "totloop"], MAX_LOOPS)?;
        let offsets = record.raw_i32s(offset_ptr, face_count + 1)?;
        if offsets[0] != 0
            || offsets.windows(2).any(|w| w[0] < 0 || w[1] < w[0])
            || offsets[face_count] as usize != loop_count
        {
            return Err("invalid Blender face_offset_indices range table".into());
        }
        let corner_verts = read_corner_verts(record, loop_count)?;
        let mat_indices = read_material_indices(record, face_count)?;
        let mut emitted = 0;
        let mut corners = Vec::new();
        for (face_idx, window) in offsets.windows(2).enumerate() {
            let (start, end) = (window[0] as usize, window[1] as usize);
            if end - start > MAX_POLYGON {
                if graceful {
                    scene.warn("Oversized Blender polygon faces were skipped.");
                    continue;
                }
                return Err("Blender face corner count exceeds the scene limit".into());
            }
            corners.clear();
            for &vertex in &corner_verts[start..end] {
                corners.push(
                    u32::try_from(vertex)
                        .map_err(|_| "Blender face references a negative vertex index")?,
                );
            }
            let slot = match &mat_indices {
                Some(values) => u32::try_from(values[face_idx])
                    .map_err(|_| "Blender face references a negative material slot")?,
                None => 0,
            };
            mesh.face(&corners, slot, &mut emitted, graceful, scene)?;
        }
        Ok(mesh)
    }

    #[allow(clippy::too_many_arguments)]
    fn read_polys(
        record: Record<'_, '_>,
        vertex_count: usize,
        polygon_count: usize,
        mpoly_ptr: u64,
        mloop_ptr: u64,
        source_vertices: &mut usize,
        graceful: bool,
        scene: &mut Scene,
    ) -> Decoded<Self> {
        let mut mesh = Self::empty(polygon_count);
        check_vertices(source_vertices, vertex_count)?;
        mesh.vertices = read_positions(record, vertex_count)?;
        let loop_count = first_count(record, &["corners_num", "totloop"], MAX_LOOPS)?;
        let loops = record
            .array(mloop_ptr, "MLoop", loop_count)?
            .map(|edge| edge.uint("v"))
            .collect::<Result<Vec<_>>>()?;
        let mut used = vec![false; loop_count];
        let mut emitted = 0;
        for polygon in record.array(mpoly_ptr, "MPoly", polygon_count)? {
            let start = polygon.uint("loopstart")? as usize;
            let arity = polygon.uint("totloop")? as usize;
            let end = start
                .checked_add(arity)
                .ok_or("Blender polygon loop range overflows")?;
            let loop_indices = loops
                .get(start..end)
                .ok_or("Blender polygon references absent loops")?;
            let flags = &mut used[start..end];
            if flags.iter().any(|&flag| flag) {
                return Err("Blender polygon loop ranges overlap".into());
            }
            flags.fill(true);
            if arity > MAX_POLYGON {
                if graceful {
                    scene.warn("Oversized Blender polygon faces were skipped.");
                    continue;
                }
                return Err("Blender totloop exceeds the scene limit".into());
            }
            mesh.face(
                loop_indices,
                polygon.uint("mat_nr")?,
                &mut emitted,
                graceful,
                scene,
            )?;
        }
        if used.contains(&false) {
            if graceful {
                scene.warn("Unused Blender polygon loops were ignored.");
            } else {
                return Err("unused Blender polygon loops".into());
            }
        }
        Ok(mesh)
    }

    fn empty(polygon_count: usize) -> Self {
        Self {
            vertices: Vec::new(),
            materials: BTreeMap::new(),
            polygon_count,
        }
    }

    fn face(
        &mut self,
        corners: &[u32],
        slot: u32,
        emitted: &mut usize,
        graceful: bool,
        scene: &mut Scene,
    ) -> Decoded<()> {
        let points = corners
            .iter()
            .map(|index| {
                self.vertices
                    .get(*index as usize)
                    .copied()
                    .ok_or("Blender face references an absent vertex".into())
            })
            .collect::<Result<Vec<_>>>()?;
        if corners.len() < 3
            || corners.iter().copied().collect::<BTreeSet<_>>().len() != corners.len()
        {
            if graceful {
                scene.warn("Degenerate Blender polygon faces were skipped.");
                return Ok(());
            }
            return Err("invalid Blender polygon with fewer than three distinct corners or repeated indices".into());
        }
        let mut local = Vec::with_capacity(corners.len() - 2);
        if let Err(err) = triangulate(corners, &points, &mut local) {
            if graceful {
                scene.warn("Degenerate or unsupported Blender polygon faces were skipped.");
                return Ok(());
            }
            return Err(err.into());
        }
        let total = emitted
            .checked_add(local.len())
            .filter(|&t| t <= MAX_TRIANGLES)
            .ok_or_else(|| Failure::File("Blender mesh triangle limit exceeded".into()))?;
        *emitted = total;
        self.materials.entry(slot).or_default().extend(local);
        Ok(())
    }
}

pub(super) fn count(record: Record<'_, '_>, name: &str, limit: usize) -> Result<usize> {
    let count = record.uint(name)? as usize;
    if count > limit {
        return Err(format!("Blender {name} exceeds the scene limit"));
    }
    Ok(count)
}
