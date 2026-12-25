use std::collections::HashMap;

use rayon::prelude::*;

use super::color::Rgb8;
use super::quadric::{face_normal, normalized};
use super::PreviewMesh;
use crate::error::Result;

pub(super) type Bounds = ([f32; 3], [f32; 3]);

pub(super) struct Surface {
    pub(super) positions: Vec<[f32; 3]>,
    pub(super) faces: Vec<[u32; 3]>,
    pub(super) colors: Option<Vec<Rgb8>>,
}

impl Surface {
    pub(super) fn weld(
        points: &[[f32; 3]],
        faces: Vec<[u32; 3]>,
        colors: Option<Vec<Rgb8>>,
    ) -> Result<Self> {
        if points.len() >= u32::MAX as usize || faces.len() >= (u32::MAX / 3) as usize {
            return Err(super::too_large());
        }
        let finite: Vec<bool> = points
            .par_iter()
            .map(|p| p.iter().all(|x| x.is_finite()))
            .collect();
        let keep: Vec<bool> = faces
            .par_iter()
            .map(|face| face.iter().all(|&v| finite[v as usize]))
            .collect();
        let mut surface = Self {
            positions: Vec::new(),
            faces,
            colors,
        };
        surface.retain(&keep);

        let mut order: Vec<([u32; 3], u32)> = points
            .par_iter()
            .enumerate()
            .map(|(index, p)| (p.map(|x| (x + 0.0).to_bits()), index as u32))
            .collect();
        order.par_sort_unstable();
        let mut representative = vec![0u32; points.len()];
        for run in order.chunk_by(|a, b| a.0 == b.0) {
            for &(_, index) in run {
                representative[index as usize] = run[0].1;
            }
        }

        let mut ids = vec![u32::MAX; points.len()];
        for v in surface.faces.iter_mut().flatten() {
            let source = representative[*v as usize] as usize;
            if ids[source] == u32::MAX {
                ids[source] = surface.positions.len() as u32;
                surface.positions.push(points[source]);
            }
            *v = ids[source];
        }
        Ok(surface)
    }

    pub(super) fn retain(&mut self, keep: &[bool]) {
        let mut flags = keep.iter();
        self.faces.retain(|_| *flags.next().unwrap());
        if let Some(colors) = &mut self.colors {
            let mut flags = keep.iter();
            colors.retain(|_| *flags.next().unwrap());
        }
    }

    pub(super) fn drop_redundant_faces(&mut self) {
        let mut order: Vec<([u32; 3], u32)> = self
            .faces
            .par_iter()
            .enumerate()
            .map(|(index, &[a, b, c])| {
                let key = if a <= b && a <= c {
                    [a, b, c]
                } else if b <= a && b <= c {
                    [b, c, a]
                } else {
                    [c, a, b]
                };
                (key, index as u32)
            })
            .collect();
        order.par_sort_unstable();
        let mut keep = vec![false; self.faces.len()];
        for run in order.chunk_by(|a, b| a.0 == b.0) {
            let ([a, b, c], first) = run[0];
            keep[first as usize] = a != b && b != c && c != a;
        }
        self.retain(&keep);
    }

    pub(super) fn into_preview(self, original: u32, (bbox_min, bbox_max): Bounds) -> PreviewMesh {
        let normals = smooth_normals(&self.positions, &self.faces);
        let mut mesh = PreviewMesh {
            original_triangle_count: original,
            preview_triangle_count: self.faces.len() as u32,
            vertex_count: 0,
            decimated: self.faces.len() != original as usize,
            bbox_min,
            bbox_max,
            positions: Vec::new(),
            indices: Vec::with_capacity(self.faces.len() * 3),
            normals: Vec::new(),
            vertex_colors: None,
        };
        let mut render = RenderVertices {
            surface: &self,
            normals: &normals,
            primary: vec![None; self.positions.len()],
            splits: HashMap::new(),
            colors: Vec::new(),
        };
        for (index, face) in self.faces.iter().enumerate() {
            let color = self.colors.as_ref().map(|colors| colors[index]);
            for &v in face {
                let id = render.vertex(v, color.unwrap_or_default(), &mut mesh);
                mesh.indices.push(id);
            }
        }
        mesh.vertex_count = (mesh.positions.len() / 3) as u32;
        mesh.vertex_colors = self.colors.is_some().then_some(render.colors);
        mesh
    }
}

struct RenderVertices<'a> {
    surface: &'a Surface,
    normals: &'a [[f32; 3]],
    primary: Vec<Option<(Rgb8, u32)>>,
    splits: HashMap<(u32, Rgb8), u32>,
    colors: Vec<f32>,
}

impl RenderVertices<'_> {
    fn vertex(&mut self, v: u32, color: Rgb8, mesh: &mut PreviewMesh) -> u32 {
        let next = (mesh.positions.len() / 3) as u32;
        let slot = &mut self.primary[v as usize];
        let id = match slot {
            Some((own, id)) if *own == color => *id,
            Some(_) => *self.splits.entry((v, color)).or_insert(next),
            None => slot.insert((color, next)).1,
        };
        if id == next {
            mesh.positions
                .extend_from_slice(&self.surface.positions[v as usize]);
            mesh.normals.extend_from_slice(&self.normals[v as usize]);
            if self.surface.colors.is_some() {
                self.colors.extend(color.map(|c| f32::from(c) / 255.0));
            }
        }
        id
    }
}

pub(super) fn bounds<'a>(points: impl Iterator<Item = &'a [f32; 3]>) -> Bounds {
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for point in points {
        for axis in 0..3 {
            if point[axis].is_finite() {
                min[axis] = min[axis].min(point[axis]);
                max[axis] = max[axis].max(point[axis]);
            }
        }
    }
    for axis in 0..3 {
        if !min[axis].is_finite() {
            min[axis] = 0.0;
            max[axis] = 0.0;
        }
    }
    (min, max)
}

fn smooth_normals(positions: &[[f32; 3]], faces: &[[u32; 3]]) -> Vec<[f32; 3]> {
    let mut sums = vec![[0.0f64; 3]; positions.len()];
    for face in faces {
        let normal = face_normal(face.map(|v| positions[v as usize].map(f64::from)));
        for &v in face {
            for axis in 0..3 {
                sums[v as usize][axis] += normal[axis];
            }
        }
    }
    sums.into_iter()
        .map(|sum| match normalized(sum) {
            Some((unit, _)) => unit.map(|x| x as f32),
            None => [0.0, 0.0, 1.0],
        })
        .collect()
}
