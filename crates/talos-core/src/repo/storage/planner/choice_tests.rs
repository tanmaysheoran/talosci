use super::*;
use crate::streams::deflate::{self, Profile};
use crate::streams::recipe::Segment;

/// Length-prefixed zlib streams, as FBX stores its arrays.
fn arrays(contents: &[Vec<u8>]) -> Vec<u8> {
    let mut bytes = b"arrays".to_vec();
    for raw in contents {
        let mut packed = b"\x78\x01".to_vec();
        let level = Profile::from_byte(1).unwrap();
        assert!(deflate::stream(raw, level, |part| packed.extend(part)));
        packed.extend([0; 4]);
        bytes.extend((packed.len() as u32).to_le_bytes());
        bytes.extend(packed);
    }
    bytes
}

/// Copies of one block, further apart than zlib can see and each changed in a few places.
fn copies(seed: u64, count: usize) -> Vec<u8> {
    let block: Vec<u8> = noise(7, 40_000).iter().map(|byte| byte & 63).collect();
    let mut raw = block.repeat(count);
    for (at, byte) in noise(seed, raw.len() / 3_000).into_iter().enumerate() {
        raw[at * 3_000 + usize::from(byte)] ^= 64;
    }
    raw
}

#[test]
fn every_save_uses_the_cheapest_chunk_size() {
    let (_dir, store) = store();
    let mut contents = vec![copies(1, 10), copies(2, 10)];
    let mut spent = Vec::new();
    for save in 0..3 {
        contents[1][save * 9_000] ^= 1;
        let bytes = arrays(&contents);
        let hash = Hash::of_bytes(&bytes);
        let parts = Separated::new(&bytes, find(&bytes, &[], |_, _| true), &[]);
        let costs = streams::averages(bytes.len()).map(|average| {
            let plan = streams::price(&store, hash, bytes.len(), &parts, average, u64::MAX);
            plan.unwrap().unwrap().new_bytes
        });
        let limit = cost::refusal_limit(costs[0], save == 0);
        let ordinary = cost::price(&store, hash, &bytes, chunk_iter(&bytes), limit);
        assert!(costs[1] < costs[0] && ordinary.unwrap().is_none());

        let plan = structured_plan(&bytes, &store).unwrap().unwrap();
        assert_eq!(plan.new_bytes, costs[1]);
        spent.push(plan.new_bytes);
        let layout = plan.persist(&store).unwrap();
        assert!(crate::mesh::decode_layout(&layout, &store).unwrap() == bytes);
    }
    assert!(
        spent[1] < spent[0] * 7 / 10 && spent[2] < spent[0] * 7 / 10,
        "{spent:?}"
    );
}

#[test]
fn every_save_of_an_archive_compares_cuts_and_streams() {
    let (_dir, store) = store();
    let mut members = project(&(1..=12).collect::<Vec<_>>());
    for save in 0..3u8 {
        members[usize::from(save)].1[10] ^= 1;
        let bytes = archive(&members, u16::from(save));
        let hash = Hash::of_bytes(&bytes);
        let regions = zip::scan(&bytes).unwrap();
        let found = find(&bytes, &regions.payloads, forms::worth_unpacking);
        let parts = Separated::new(&bytes, found, &regions.edges());
        let mut costs = streams::averages(bytes.len())
            .map(|average| {
                streams::price(&store, hash, bytes.len(), &parts, average, u64::MAX)
                    .unwrap()
                    .unwrap()
                    .new_bytes
            })
            .to_vec();
        let slices = regions.slices(&bytes).unwrap();
        let cuts = cost::price(&store, hash, &bytes, slices.into_iter(), u64::MAX);
        costs.push(cuts.unwrap().unwrap().new_bytes);
        let plan = structured_plan(&bytes, &store).unwrap().unwrap();
        assert_eq!(Some(&plan.new_bytes), costs.iter().min(), "{costs:?}");
        plan.persist(&store).unwrap();
    }
}

#[test]
fn arrays_that_gain_little_from_unpacking_stay_packed_and_are_reused() {
    let smooth: Vec<u8> = (0..30_000u64)
        .flat_map(|at| (at * at * 977).to_le_bytes())
        .collect();
    let dense: Vec<u8> = noise(9, 200_000).iter().map(|byte| byte & 127).collect();
    let short = dense[..9_000].to_vec();
    let mut contents = vec![smooth, dense, short];
    let bytes = arrays(&contents);
    let found = find(&bytes, &[], forms::worth_unpacking);
    let parts = Separated::new(&bytes, found, &[]);
    let unpacked: Vec<_> = parts
        .segments
        .iter()
        .filter_map(|segment| match segment {
            Segment::Deflate { raw, .. } => Some(*raw),
            _ => None,
        })
        .collect();
    assert_eq!(unpacked, [240_000, 9_000]);

    let (_dir, store) = store();
    let layout = structured_plan(&bytes, &store).unwrap().unwrap();
    let first = layout.new_bytes;
    let layout = layout.persist(&store).unwrap();
    assert!(crate::mesh::decode_layout(&layout, &store).unwrap() == bytes);
    contents[0].drain(..8_000);
    let next = arrays(&contents);
    let plan = structured_plan(&next, &store).unwrap().unwrap();
    assert!(plan.new_bytes < first / 2, "{} of {first}", plan.new_bytes);
    let layout = plan.persist(&store).unwrap();
    assert!(crate::mesh::decode_layout(&layout, &store).unwrap() == next);
}
