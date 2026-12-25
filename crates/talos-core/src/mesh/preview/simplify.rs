use rayon::prelude::*;

use super::adjacency::Adjacency;
use super::collapse::{vertex_quadric, Candidate, Evaluator, Scratch};
use super::quadric::{Quadric, Vec3};
use super::surface::{bounds, Surface};

const MAX_RELATIVE_ERROR: f64 = 0.05;
const PASS_FRACTION: usize = 3;
const PASS_COST_SLACK: f64 = 1.5;
const WORK_PER_FACE: usize = 48;
const MIN_WORK: usize = 4_000_000;

pub(super) fn simplify(surface: &mut Surface, target: usize) {
    if surface.faces.len() <= target {
        return;
    }
    let points = unit_points(&surface.positions);
    let mut work = MIN_WORK.max(surface.faces.len().saturating_mul(WORK_PER_FACE));
    let mut adjacency = Adjacency::build(points.len(), &surface.faces);
    let policies: &[bool] = if surface.colors.is_some() {
        &[true, false]
    } else {
        &[false]
    };
    for &keep_seams in policies {
        if surface.faces.len() <= target {
            break;
        }
        let seam_colors = surface.colors.as_deref().filter(|_| keep_seams);
        let mut quadrics: Vec<Quadric> = (0..points.len() as u32)
            .into_par_iter()
            .map(|v| vertex_quadric(v, &points, &surface.faces, seam_colors, &adjacency))
            .collect();
        while surface.faces.len() > target && work >= surface.faces.len() {
            work -= surface.faces.len();
            let candidates = Evaluator {
                points: &points,
                faces: &surface.faces,
                seam_colors: surface.colors.as_deref().filter(|_| keep_seams),
                adjacency: &adjacency,
                quadrics: &quadrics,
                max_error: MAX_RELATIVE_ERROR * MAX_RELATIVE_ERROR,
            }
            .candidates();
            if candidates.is_empty() {
                break;
            }
            let excess = surface.faces.len() - target;
            let remap = collapse(&candidates, &adjacency, &mut quadrics, excess);
            apply(surface, &remap);
            adjacency = Adjacency::build(points.len(), &surface.faces);
        }
    }
}

impl Evaluator<'_> {
    fn candidates(&self) -> Vec<Candidate> {
        let mut candidates: Vec<Candidate> = (0..self.points.len() as u32)
            .into_par_iter()
            .map_init(Scratch::default, |scratch, u| self.best(u, scratch))
            .flatten_iter()
            .collect();
        candidates.par_sort_unstable_by(|a, b| a.cost.total_cmp(&b.cost).then(a.from.cmp(&b.from)));
        candidates
    }
}

fn collapse(
    candidates: &[Candidate],
    adjacency: &Adjacency,
    quadrics: &mut [Quadric],
    excess: usize,
) -> Vec<u32> {
    let limit = candidates[(excess / 2).min(candidates.len() / PASS_FRACTION)].cost;
    let mut remap: Vec<u32> = (0..quadrics.len() as u32).collect();
    let mut touched = vec![false; quadrics.len()];
    let mut removed = 0;
    for candidate in candidates {
        if removed >= excess || candidate.cost > PASS_COST_SLACK * limit {
            break;
        }
        let (from, to) = (candidate.from as usize, candidate.to as usize);
        if touched[from] || touched[to] {
            continue;
        }
        touched[from] = true;
        for &neighbor in adjacency.neighbors(candidate.from) {
            touched[neighbor as usize] = true;
        }
        let merged = quadrics[from];
        quadrics[to] += merged;
        remap[from] = candidate.to;
        removed += candidate.removed_faces;
    }
    remap
}

fn apply(surface: &mut Surface, remap: &[u32]) {
    let keep: Vec<bool> = surface
        .faces
        .par_iter_mut()
        .map(|face| {
            *face = face.map(|v| remap[v as usize]);
            face[0] != face[1] && face[1] != face[2] && face[2] != face[0]
        })
        .collect();
    surface.retain(&keep);
}

fn unit_points(positions: &[[f32; 3]]) -> Vec<Vec3> {
    let (min, max) = bounds(positions.iter());
    let min = min.map(f64::from);
    let extent = [0, 1, 2].map(|axis| f64::from(max[axis]) - min[axis]);
    let diagonal = extent.iter().map(|x| x * x).sum::<f64>().sqrt();
    let scale = if diagonal > 0.0 { diagonal } else { 1.0 };
    positions
        .par_iter()
        .map(|p| [0, 1, 2].map(|axis| (f64::from(p[axis]) - min[axis]) / scale))
        .collect()
}
