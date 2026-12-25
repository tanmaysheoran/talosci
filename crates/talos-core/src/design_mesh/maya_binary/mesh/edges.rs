use super::super::iff::read_i32_be;
use super::super::{Result, MAX_VERTICES};
use std::collections::BTreeMap;

pub(super) fn decode_into(bytes: &[u8], target: &mut BTreeMap<usize, [usize; 2]>) -> Result<()> {
    let pair_ok = |b: &[u8]| {
        b.chunks_exact(8).all(|c| {
            let (a, d) = (read_i32_be(&c[0..4]), read_i32_be(&c[4..8]));
            a >= 0 && d >= 0 && a != d && (a as usize) < MAX_VERTICES && (d as usize) < MAX_VERTICES
        })
    };
    let triple_ok = |c: &[u8]| {
        let (a, b, f) = (
            read_i32_be(&c[0..4]),
            read_i32_be(&c[4..8]),
            read_i32_be(&c[8..12]),
        );
        a >= 0 && b >= 0 && a != b && (f == 0 || f == 1)
    };
    let (start, body, stride) = match range_header(bytes) {
        Some((s, e, r)) if r.len() == (e - s + 1).saturating_mul(12) => (s, r, 12usize),
        _ if bytes.len() % 12 == 0
            && (bytes.len() % 8 != 0 || bytes.chunks_exact(12).all(triple_ok)) =>
        {
            (0, bytes, 12)
        }
        _ if bytes.len() % 8 == 0 && pair_ok(bytes) => (0, bytes, 8),
        Some((s, e, r)) if r.len() == (e - s + 1).saturating_mul(8) => (s, r, 8),
        _ => return Err("Maya edge buffer has invalid byte length".into()),
    };
    if start.saturating_add(body.len() / stride) > MAX_VERTICES {
        return Err("Maya edge buffer exceeds budget".into());
    }
    for (o, c) in body.chunks_exact(stride).enumerate() {
        let (a, b) = (read_i32_be(&c[0..4]), read_i32_be(&c[4..8]));
        if a < 0 || b < 0 || a == b {
            return Err("invalid vertex index in Maya edge buffer".into());
        }
        target.insert(start + o, [a as usize, b as usize]);
    }
    Ok(())
}

fn range_header(bytes: &[u8]) -> Option<(usize, usize, &[u8])> {
    if bytes.len() < 8 {
        return None;
    }
    let (s, e) = (
        u32::from_be_bytes(bytes[0..4].try_into().ok()?) as usize,
        u32::from_be_bytes(bytes[4..8].try_into().ok()?) as usize,
    );
    (e >= s && e < MAX_VERTICES).then_some((s, e, &bytes[8..]))
}
