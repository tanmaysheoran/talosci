use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};

use super::*;

fn chunks() -> Vec<Vec<u8>> {
    let mut random = StdRng::seed_from_u64(5);
    (0..120usize)
        .map(|kind| {
            let len = random.gen_range(2_000..90_000);
            let mut value = random.gen_range(0.0..100.0f64);
            match kind % 4 {
                0 => (0..len / 8)
                    .flat_map(|_| {
                        value += random.gen_range(-0.01..0.01);
                        value.to_le_bytes()
                    })
                    .collect(),
                1 => (0..len / 16)
                    .flat_map(|at| {
                        format!("<v x=\"{:.4}\" n=\"{at}\"/>\n", value * at as f64).into_bytes()
                    })
                    .collect(),
                2 => (0..len / 4)
                    .flat_map(|at| (at as u32 ^ random.gen_range(0..64)).to_le_bytes())
                    .collect(),
                _ => (0..len).map(|_| random.gen_range(0..40)).collect(),
            }
        })
        .collect()
}

#[test]
fn a_chunk_is_shaped_alike_whatever_came_before_it() {
    let chunks = chunks();
    let mut used = Shaper::new();
    let mut changed = Vec::new();
    for round in 0..2 {
        for (at, raw) in chunks.iter().enumerate() {
            let fresh = Shaper::new().shape(raw);
            let reused = used.shape(raw);
            if (fresh.form, &fresh.bytes) != (reused.form, &reused.bytes) {
                changed.push((round, at, fresh.form, reused.form));
            }
        }
    }
    assert!(changed.is_empty(), "{changed:?}");
}
