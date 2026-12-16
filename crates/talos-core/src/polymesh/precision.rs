use std::path::Path;

use super::foam::{bad, mmap, points_payload, word_at, Result, NONE};

const LIMITS: [f64; 5] = [0.0, 1e-6, 1e-5, 1e-4, 1e-3];
pub const UNPAIRED: u8 = u8::MAX;
pub type Histogram = [usize; LIMITS.len() + 1];

pub fn summary(label: &str, histogram: &Histogram) -> String {
    let mut cumulative = [0; LIMITS.len() + 1];
    let mut total = 0;
    for (count, slot) in histogram.iter().zip(&mut cumulative) {
        total += count;
        *slot = total;
    }
    format!(
        "vertex_separation_subsets_{label}: max_le_0={} max_le_1e-6={} max_le_1e-5={} \
         max_le_1e-4={} max_le_1e-3={} unrestricted={}",
        cumulative[0], cumulative[1], cumulative[2], cumulative[3], cumulative[4], cumulative[5]
    )
}

fn point(data: &[u8], label: usize) -> [f64; 3] {
    let offset = label * 24;
    std::array::from_fn(|axis| {
        let start = offset + axis * 8;
        f64::from_le_bytes(data[start..start + 8].try_into().unwrap())
    })
}

fn separation_class(base: [f64; 3], target: [f64; 3]) -> Option<u8> {
    if !base.into_iter().chain(target).all(f64::is_finite) {
        return None;
    }
    let [x, y, z] = std::array::from_fn(|axis| target[axis] - base[axis]);
    if x == 0.0 && y == 0.0 && z == 0.0 {
        return Some(0);
    }
    let distance = (x * x + y * y + z * z).sqrt();
    // Numeric equality is checked above; rounding of tiny squared terms cannot give class zero.
    Some(1 + LIMITS[1..].partition_point(|&limit| limit < distance) as u8)
}

pub fn point_classes(
    base: &Path,
    target: &Path,
    vertex_map: &[u8],
) -> Result<(Vec<u8>, Histogram)> {
    let base = base.join("points");
    let target = target.join("points");
    let base_mmap = mmap(&base)?;
    let target_mmap = mmap(&target)?;
    let base_data = points_payload(&base_mmap, &base)?;
    let target_data = points_payload(&target_mmap, &target)?;
    let mut classes = Vec::with_capacity(target_data.len() / 24);
    let mut histogram = Histogram::default();
    for id in 0..target_data.len() / 24 {
        let old = word_at(vertex_map, id);
        if old == NONE {
            classes.push(UNPAIRED);
            continue;
        }
        let class = separation_class(point(base_data, old as usize), point(target_data, id))
            .ok_or_else(|| {
                bad(format!(
                    "nonfinite coordinate in vertex pair target={id}, base={old}"
                ))
            })?;
        classes.push(class);
        histogram[class as usize] += 1;
    }
    Ok((classes, histogram))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uses_numeric_equality_and_euclidean_distance_at_inclusive_limits() {
        let origin = [0.0; 3];
        assert_eq!(separation_class(origin, [-0.0; 3]), Some(0));
        assert_eq!(
            separation_class(origin, [f64::MIN_POSITIVE, 0.0, 0.0]),
            Some(1)
        );
        assert_eq!(separation_class(origin, [1e-6, 0.0, 0.0]), Some(1));
        assert_eq!(separation_class(origin, [1e-6, 1e-6, 0.0]), Some(2));
        assert_eq!(separation_class(origin, [1e-3, 1e-3, 0.0]), Some(5));
    }
}
