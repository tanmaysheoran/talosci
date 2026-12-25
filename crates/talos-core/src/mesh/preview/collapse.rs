use super::adjacency::Adjacency;
use super::color::Rgb8;
use super::quadric::{cross, dot, face_normal, normalized, sub, Quadric, Vec3};

const MAX_REMOVED_VALENCE: usize = 64;
const MAX_TARGETS_TRIED: usize = 8;
const MIN_NORMAL_COSINE: f64 = 0.25;
const NEEDLE_NORMAL_SQUARED: f64 = 1e-22;
const FEATURE_EDGE_WEIGHT: f64 = 10.0;
const LENGTH_TIE_WEIGHT: f64 = 1e-9;

pub(super) struct Candidate {
    pub(super) cost: f64,
    pub(super) from: u32,
    pub(super) to: u32,
    pub(super) removed_faces: usize,
}

#[derive(Default)]
pub(super) struct Scratch {
    edges: Vec<(u32, u32, u32)>,
    ring: Vec<u32>,
    ring_faces: Vec<u32>,
    seams: Vec<usize>,
    targets: Vec<(f64, usize)>,
}

pub(super) struct Evaluator<'a> {
    pub(super) points: &'a [Vec3],
    pub(super) faces: &'a [[u32; 3]],
    pub(super) seam_colors: Option<&'a [Rgb8]>,
    pub(super) adjacency: &'a Adjacency,
    pub(super) quadrics: &'a [Quadric],
    pub(super) max_error: f64,
}

impl Evaluator<'_> {
    pub(super) fn best(&self, u: u32, scratch: &mut Scratch) -> Option<Candidate> {
        let closed = self.walk_ring(u, scratch)?;
        self.find_seams(closed, scratch);
        let ring = &scratch.ring;
        let targets = &mut scratch.targets;
        targets.clear();
        match (scratch.seams.as_slice(), closed) {
            ([], true) => targets.extend((0..ring.len()).map(|at| (0.0, at))),
            ([], false) => targets.extend([(0.0, 0), (0.0, ring.len() - 1)]),
            (&[a, b], true) => targets.extend([(0.0, a), (0.0, b)]),
            _ => return None,
        }
        let origin = self.points[u as usize];
        targets.retain_mut(|(cost, at)| {
            let v = ring[*at];
            let point = self.points[v as usize];
            let error = self.quadrics[u as usize].mean_error(&self.quadrics[v as usize], point);
            let edge = sub(point, origin);
            let spread = self.adjacency.valence(v) as f64;
            *cost = error + LENGTH_TIE_WEIGHT * dot(edge, edge) * spread;
            error <= self.max_error
        });
        targets.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(ring[a.1].cmp(&ring[b.1])));
        scratch
            .targets
            .iter()
            .take(MAX_TARGETS_TRIED)
            .find(|&&(_, at)| {
                self.keeps_topology(at, closed, scratch) && self.keeps_orientation(u, at, scratch)
            })
            .map(|&(cost, at)| Candidate {
                cost,
                from: u,
                to: scratch.ring[at],
                removed_faces: if closed { 2 } else { 1 },
            })
    }

    fn walk_ring(&self, u: u32, scratch: &mut Scratch) -> Option<bool> {
        let star = self.adjacency.faces(u);
        if star.len() < 2 || star.len() > MAX_REMOVED_VALENCE {
            return None;
        }
        let mut ends = 0;
        let mut start = None;
        for run in self.adjacency.neighbors(u).chunk_by(|a, b| a == b) {
            match run.len() {
                1 => {
                    ends += 1;
                    start = start.or(Some(run[0]));
                }
                2 => {}
                _ => return None,
            }
        }
        let closed = ends == 0;
        if (closed && star.len() < 3) || (!closed && ends != 2) {
            return None;
        }

        let edges = &mut scratch.edges;
        edges.clear();
        edges.extend(star.iter().map(|&index| {
            let [a, b, c] = self.faces[index as usize];
            if a == u {
                (b, c, index)
            } else if b == u {
                (c, a, index)
            } else {
                (a, b, index)
            }
        }));
        let mut current = start.unwrap_or(edges[0].0);
        scratch.ring.clear();
        scratch.ring_faces.clear();
        scratch.ring.push(current);
        while let Some(at) = edges.iter().position(|e| e.0 == current || e.1 == current) {
            let (a, b, index) = edges.swap_remove(at);
            current = if a == current { b } else { a };
            scratch.ring.push(current);
            scratch.ring_faces.push(index);
        }
        if !edges.is_empty() {
            return None;
        }
        if closed {
            scratch.ring.pop();
        }
        Some(closed)
    }

    fn find_seams(&self, closed: bool, scratch: &mut Scratch) {
        scratch.seams.clear();
        let Some(colors) = self.seam_colors else {
            return;
        };
        let faces = &scratch.ring_faces;
        let color = |at: usize| colors[faces[at] as usize];
        if closed && color(faces.len() - 1) != color(0) {
            scratch.seams.push(0);
        }
        scratch
            .seams
            .extend((1..faces.len()).filter(|&at| color(at - 1) != color(at)));
    }

    fn keeps_topology(&self, at: usize, closed: bool, scratch: &Scratch) -> bool {
        let ring = &scratch.ring;
        let v = ring[at];
        let last = ring.len() - 1;
        let adjacent =
            |other: usize| other.abs_diff(at) == 1 || (closed && other.abs_diff(at) == last);
        for (other, &w) in ring.iter().enumerate() {
            if other != at && !adjacent(other) && self.adjacency.edge_faces(v, w) > 0 {
                return false;
            }
        }
        if closed && ring.len() == 3 && !self.can_cap(ring[0], ring[1], ring[2]) {
            return false;
        }
        scratch
            .seams
            .iter()
            .all(|&other| other == at || !adjacent(other) || !self.is_seam(v, ring[other]))
    }

    fn can_cap(&self, a: u32, b: u32, c: u32) -> bool {
        if [(a, b), (b, c), (c, a)]
            .iter()
            .any(|&(x, y)| self.adjacency.edge_faces(x, y) > 2)
        {
            return false;
        }
        let mut corners = [a, b, c];
        corners.sort_unstable_by_key(|&v| self.adjacency.valence(v));
        !self.adjacency.faces(corners[0]).iter().any(|&index| {
            let face = &self.faces[index as usize];
            face.contains(&corners[1]) && face.contains(&corners[2])
        })
    }

    fn is_seam(&self, a: u32, b: u32) -> bool {
        let Some(colors) = self.seam_colors else {
            return false;
        };
        let (near, far) = self.adjacency.smaller_star(a, b);
        let mut shared = self
            .adjacency
            .faces(near)
            .iter()
            .filter(|&&index| self.faces[index as usize].contains(&far))
            .map(|&index| colors[index as usize]);
        let first = shared.next();
        shared.any(|color| Some(color) != first)
    }

    fn keeps_orientation(&self, u: u32, at: usize, scratch: &Scratch) -> bool {
        let v = scratch.ring[at];
        let target = self.points[v as usize];
        let corners = |index: u32| self.faces[index as usize].map(|w| self.points[w as usize]);
        let mut star_normal = None;
        scratch.ring_faces.iter().all(|&index| {
            let face = self.faces[index as usize];
            if face.contains(&v) {
                return true;
            }
            let before = corners(index);
            let mut after = before;
            for (corner, &w) in after.iter_mut().zip(&face) {
                if w == u {
                    *corner = target;
                }
            }
            let mut reference = face_normal(before);
            if dot(reference, reference) <= NEEDLE_NORMAL_SQUARED {
                reference = *star_normal.get_or_insert_with(|| {
                    scratch.ring_faces.iter().fold([0.0; 3], |sum, &index| {
                        let normal = face_normal(corners(index));
                        [sum[0] + normal[0], sum[1] + normal[1], sum[2] + normal[2]]
                    })
                });
            }
            let normal = face_normal(after);
            let scale = (dot(reference, reference) * dot(normal, normal)).sqrt();
            scale > 0.0 && dot(reference, normal) > MIN_NORMAL_COSINE * scale
        })
    }
}

pub(super) fn vertex_quadric(
    v: u32,
    points: &[Vec3],
    faces: &[[u32; 3]],
    colors: Option<&[Rgb8]>,
    adjacency: &Adjacency,
) -> Quadric {
    let mut quadric = Quadric::default();
    let origin = points[v as usize];
    let mut spokes = Vec::with_capacity(2 * adjacency.valence(v));
    for &index in adjacency.faces(v) {
        let face = faces[index as usize];
        let color = colors.map_or([0; 3], |colors| colors[index as usize]);
        spokes.extend(face.iter().filter(|&&w| w != v).map(|&w| (w, color, index)));
        if let Some((unit, area)) = normalized(face_normal(face.map(|w| points[w as usize]))) {
            quadric.add_face(unit, origin, area);
        }
    }
    spokes.sort_unstable();
    for run in spokes.chunk_by(|a, b| a.0 == b.0) {
        if run.len() == 2 && run[0].1 == run[1].1 {
            continue;
        }
        let edge = sub(points[run[0].0 as usize], origin);
        for &(_, _, index) in run {
            let normal = face_normal(faces[index as usize].map(|w| points[w as usize]));
            if let Some((unit, _)) = normalized(cross(edge, normal)) {
                quadric.add_plane(unit, origin, FEATURE_EDGE_WEIGHT * dot(edge, edge));
            }
        }
    }
    quadric
}
