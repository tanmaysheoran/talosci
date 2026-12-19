//! A balanced spatial index over labels, borrowing the original coordinate bytes.

use rayon::prelude::*;
use std::io;

const LEAF: usize = 32;
const PARALLEL_BUILD: usize = 1 << 16;
pub(super) const NONE: u32 = u32::MAX;
pub(super) const WIDTH: usize = 24;

#[derive(Clone, Copy)]
pub(super) struct Points<'a>(pub(super) &'a [u8]);

impl Points<'_> {
    pub(super) fn len(self) -> usize {
        self.0.len() / WIDTH
    }

    #[inline]
    pub(super) fn bits(self, index: usize) -> [u64; 3] {
        let point = &self.0[index * WIDTH..][..WIDTH];
        [
            u64::from_le_bytes(point[..8].try_into().unwrap()),
            u64::from_le_bytes(point[8..16].try_into().unwrap()),
            u64::from_le_bytes(point[16..].try_into().unwrap()),
        ]
    }

    #[inline]
    pub(super) fn at(self, index: u32) -> [f64; 3] {
        self.bits(index as usize).map(f64::from_bits)
    }

    #[inline]
    fn coordinate(self, label: u32, axis: usize) -> f64 {
        let start = label as usize * WIDTH + axis * 8;
        f64::from_le_bytes(self.0[start..][..8].try_into().unwrap())
    }

    pub(super) fn bounds(self) -> io::Result<Bounds> {
        (0..self.len())
            .into_par_iter()
            .with_min_len(16_384)
            .try_fold(Bounds::empty, |mut bounds, index| {
                let p = self.at(index as u32);
                if !p.iter().all(|x| x.is_finite()) {
                    return Err(super::invalid("nonfinite point coordinates"));
                }
                bounds.include(p);
                Ok(bounds)
            })
            .try_reduce(Bounds::empty, |mut a, b| {
                if b.low[0] <= b.high[0] {
                    a.include(b.low);
                    a.include(b.high);
                }
                Ok(a)
            })
    }
}

#[derive(Clone, Copy)]
pub(super) struct Bounds {
    low: [f64; 3],
    high: [f64; 3],
}

impl Bounds {
    fn empty() -> Self {
        Self {
            low: [f64::INFINITY; 3],
            high: [f64::NEG_INFINITY; 3],
        }
    }

    fn include(&mut self, p: [f64; 3]) {
        for (i, x) in p.into_iter().enumerate() {
            self.low[i] = self.low[i].min(x);
            self.high[i] = self.high[i].max(x);
        }
    }

    fn widest(self) -> usize {
        let width = [
            self.high[0] - self.low[0],
            self.high[1] - self.low[1],
            self.high[2] - self.low[2],
        ];
        if width[1] > width[0] && width[1] >= width[2] {
            1
        } else if width[2] > width[0] {
            2
        } else {
            0
        }
    }
}

/// One interior node. `repr(C)` gives `{ double value; uint64_t axis; }` on the
/// little-endian 64-bit hosts that may pass it to the GPU plugin.
#[derive(Clone, Copy, Default)]
#[repr(C)]
pub(super) struct Split {
    value: f64,
    axis: usize,
}

/// The GPU plugin receives this tree as it is. A node owns a run of `labels` and a
/// slice of `splits` whose length is one less than a power of two; the root owns all
/// of both. A run of at most `LEAF` (32) labels is a leaf, scanned in order. Otherwise
/// the node's split is the first entry of its slice, the left child owns the first
/// `len / 2` labels and the next `(slice - 1) / 2` splits, and the right child the rest
/// of each. A search descends left when `query[axis] - value <= 0.0`, and visits the
/// other child only when the square of that gap is at most its bound.
pub(super) struct Tree<'a> {
    points: Points<'a>,
    labels: Vec<u32>,
    splits: Vec<Split>,
}

impl<'a> Tree<'a> {
    pub(super) fn new(points: Points<'a>, bounds: Bounds) -> Self {
        let mut labels: Vec<_> = (0..points.len() as u32).into_par_iter().collect();
        let mut splits =
            vec![Split::default(); points.len().div_ceil(LEAF).next_power_of_two() - 1];
        partition(points, &mut labels, &mut splits, bounds);
        Self {
            points,
            labels,
            splits,
        }
    }

    pub(super) fn points(&self) -> Points<'a> {
        self.points
    }

    pub(super) fn labels(&self) -> &[u32] {
        &self.labels
    }

    pub(super) fn splits(&self) -> &[Split] {
        &self.splits
    }

    pub(super) fn nearest(&self, query: [f64; 3]) -> Nearest {
        let mut best = Nearest {
            label: NONE,
            distance: f64::INFINITY,
            bound: f64::INFINITY,
            tied: false,
        };
        self.walk(&self.labels, &self.splits, query, &mut best);
        best
    }

    /// Test the reverse relation without finding the second nearest. Every target
    /// in the radius must be considered, including ones whose own nearest is elsewhere.
    pub(super) fn is_unique(&self, query: [f64; 3], label: u32, distance: f64) -> bool {
        !self.walk(
            &self.labels,
            &self.splits,
            query,
            &mut Competitor {
                except: label,
                distance,
                bound: widened(distance),
            },
        )
    }

    #[inline]
    fn walk<S: Search>(
        &self,
        labels: &[u32],
        splits: &[Split],
        query: [f64; 3],
        search: &mut S,
    ) -> bool {
        if labels.len() <= LEAF {
            return search.visit(self.points, query, labels);
        }
        let (split, children) = splits.split_first().unwrap();
        let (left_splits, right_splits) = children.split_at(children.len() / 2);
        let (left, right) = labels.split_at(labels.len() / 2);
        let gap = query[split.axis] - split.value;
        let ((near, near_splits), (far, far_splits)) = if gap <= 0.0 {
            ((left, left_splits), (right, right_splits))
        } else {
            ((right, right_splits), (left, left_splits))
        };
        self.walk(near, near_splits, query, search)
            || gap * gap <= search.bound() && self.walk(far, far_splits, query, search)
    }
}

fn partition(points: Points<'_>, labels: &mut [u32], splits: &mut [Split], bounds: Bounds) {
    if labels.len() <= LEAF {
        return;
    }
    let axis = bounds.widest();
    let middle = labels.len() / 2;
    let (_, pivot, _) = labels.select_nth_unstable_by(middle, |&a, &b| {
        points
            .coordinate(a, axis)
            .partial_cmp(&points.coordinate(b, axis))
            .unwrap()
    });
    let value = points.coordinate(*pivot, axis);
    let (split, children) = splits.split_first_mut().unwrap();
    *split = Split { value, axis };
    let (left_splits, right_splits) = children.split_at_mut(children.len() / 2);
    let (left, right) = labels.split_at_mut(middle);
    let mut left_bounds = bounds;
    left_bounds.high[axis] = value;
    let mut right_bounds = bounds;
    right_bounds.low[axis] = value;
    let parallel = middle >= PARALLEL_BUILD;
    let mut left = || partition(points, left, left_splits, left_bounds);
    let mut right = || partition(points, right, right_splits, right_bounds);
    if parallel {
        rayon::join(left, right);
    } else {
        left();
        right();
    }
}

#[inline]
pub(super) fn squared(a: [f64; 3], b: [f64; 3]) -> f64 {
    let x = a[0] - b[0];
    let y = a[1] - b[1];
    let z = a[2] - b[2];
    x * x + y * y + z * z
}

// Widen pruning just enough to see distinct squared distances whose rounded
// square roots are equal. Visits compare the distances, not this wider bound.
#[inline]
fn widened(distance: f64) -> f64 {
    if distance == 0.0 {
        0.0
    } else {
        distance + distance * (4.0 * f64::EPSILON)
    }
}

trait Search {
    fn bound(&self) -> f64;
    fn visit(&mut self, points: Points<'_>, query: [f64; 3], labels: &[u32]) -> bool;
}

pub(super) struct Nearest {
    pub(super) label: u32,
    distance: f64,
    bound: f64,
    pub(super) tied: bool,
}

impl Search for Nearest {
    #[inline]
    fn bound(&self) -> f64 {
        self.bound
    }

    #[inline]
    fn visit(&mut self, points: Points<'_>, query: [f64; 3], labels: &[u32]) -> bool {
        for &label in labels {
            let distance = squared(query, points.at(label));
            if distance < self.distance {
                self.tied = self.label != NONE
                    && self.distance <= widened(distance)
                    && self.distance.sqrt() == distance.sqrt();
                self.label = label;
                self.distance = distance;
                self.bound = widened(distance);
            } else if self.label != NONE
                && distance <= self.bound
                && (distance == self.distance || distance.sqrt() == self.distance.sqrt())
            {
                self.tied = true;
                // The actual minimum distance stays the bound. Pick a deterministic
                // predictor for exactly equal minima.
                if distance == self.distance {
                    self.label = self.label.min(label);
                }
            }
        }
        false
    }
}

struct Competitor {
    except: u32,
    distance: f64,
    bound: f64,
}

impl Search for Competitor {
    #[inline]
    fn bound(&self) -> f64 {
        self.bound
    }

    #[inline]
    fn visit(&mut self, points: Points<'_>, query: [f64; 3], labels: &[u32]) -> bool {
        labels.iter().any(|&label| {
            if label == self.except {
                return false;
            }
            let distance = squared(query, points.at(label));
            distance <= self.distance
                || distance <= self.bound && distance.sqrt() == self.distance.sqrt()
        })
    }
}
