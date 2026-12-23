use std::collections::{HashMap, HashSet};

use crate::cas::durability::trace::failed_write;
use crate::cas::{
    serialize_canonical, ChunkRef, ChunkSink, FsChunkStore, Hash, Layout, PolyMeshRole,
    PolyMeshStream,
};
use crate::repo::polymesh_delta::cost::{
    evaluate_plan, select_winning_plan, CdcCost, PatchWrites, PlanChoice, PricedStream,
};
use crate::repo::polymesh_delta::selection::is_benign_codec_rejection;

const MIB: usize = 1024 * 1024;

fn noise(len: usize, mut state: u64) -> Vec<u8> {
    (0..len)
        .map(|_| {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 56) as u8
        })
        .collect()
}

fn exceeds(cost: &mut CdcCost, store: &FsChunkStore, bytes: &[u8], limit: u64) -> bool {
    cost.raw_exceeds(store, Hash::of_bytes(bytes), bytes, limit)
        .unwrap()
}

#[test]
fn raw_pricing_stops_early_only_when_strictly_above_the_limit() {
    let dir = tempfile::tempdir().unwrap();
    let store = FsChunkStore::new(dir.path().join("chunks")).unwrap();
    let mut bytes = noise(3 * MIB, 1);
    bytes.resize(12 * MIB, 0);

    let mut exact = CdcCost::default();
    assert!(!exceeds(&mut exact, &store, &bytes, u64::MAX));
    let refs = store.put_stream(&bytes).unwrap();
    let unique: HashSet<_> = refs.iter().map(|chunk| chunk.hash).collect();
    let chunk_bytes: u64 = unique.iter().map(|h| store.disk_size(h).unwrap()).sum();
    let layout = Layout::raw_cdc(Hash::of_bytes(&bytes), bytes.len() as u64, refs);
    let layout_bytes = serialize_canonical(&layout).unwrap().1.len() as u64;
    assert_eq!(exact.bytes, chunk_bytes + layout_bytes);

    let mut stored = CdcCost::default();
    assert!(!exceeds(&mut stored, &store, &bytes, layout_bytes));
    assert_eq!(stored.bytes, layout_bytes);

    let empty = FsChunkStore::new(dir.path().join("empty")).unwrap();
    for (limit, expected) in [
        (exact.bytes, false),
        (exact.bytes - 1, true),
        (chunk_bytes, true),
    ] {
        let mut cost = CdcCost::default();
        assert_eq!(exceeds(&mut cost, &empty, &bytes, limit), expected);
        assert_eq!(cost.bytes, exact.bytes);
    }
    let mut early = CdcCost::default();
    assert!(exceeds(&mut early, &empty, &bytes, 1024));
    assert_eq!(early.seen.len(), 1);
    assert!(empty.list_all().unwrap().is_empty());
}

#[test]
fn raw_pricing_deduplicates_across_outputs_until_late_new_data() {
    let dir = tempfile::tempdir().unwrap();
    let store = FsChunkStore::new(dir.path().join("chunks")).unwrap();
    let first = noise(2 * MIB, 2);
    let limit = first.len() as u64 + 64 * 1024;

    let mut cost = CdcCost::default();
    assert!(!exceeds(&mut cost, &store, &first, limit));
    let after_first = cost.bytes;
    assert!(!exceeds(&mut cost, &store, &first, limit));
    assert!(cost.bytes - after_first < 4096);
    assert!(exceeds(&mut cost, &store, &noise(MIB, 3), limit));
}

#[test]
fn grouped_pricing_oracle_matches_exact_deduplicated_unions_and_tie_breaks() {
    let dir = tempfile::tempdir().unwrap();
    let store = FsChunkStore::new(dir.path().join("chunks")).unwrap();

    let h_a = Hash::of_bytes(b"chunk-a");
    let h_b = Hash::of_bytes(b"chunk-b");
    let h_c = Hash::of_bytes(b"chunk-c");
    let h_d = Hash::of_bytes(b"chunk-d");
    let h_e = Hash::of_bytes(b"chunk-e");
    let h_base = store.put(b"base-stream").unwrap().hash;

    let priced = PricedStream {
        refs: vec![],
        missing_framed_bytes: HashMap::from([
            (h_a, (4000, true)),
            (h_b, (3000, true)),
            (h_c, (5000, true)),
            (h_d, (2000, true)),
            (h_e, (1000, true)),
        ]),
        existing_framed_bytes: HashMap::from([(h_base, store.disk_size(&h_base).unwrap())]),
    };

    let raw_pts = Layout::raw_cdc(
        Hash::of_bytes(b"pts"),
        20,
        vec![
            ChunkRef {
                hash: h_a,
                offset: 0,
                size: 10,
            },
            ChunkRef {
                hash: h_b,
                offset: 10,
                size: 10,
            },
        ],
    );
    let raw_topo = Layout::raw_cdc(
        Hash::of_bytes(b"topo"),
        20,
        vec![
            ChunkRef {
                hash: h_b,
                offset: 0,
                size: 10,
            },
            ChunkRef {
                hash: h_c,
                offset: 10,
                size: 10,
            },
        ],
    );
    let base_meta = PolyMeshStream {
        chunk_count: 1,
        size: 11,
        hash: Hash::of_bytes(b"base-stream"),
    };
    let base_ref = ChunkRef {
        hash: h_base,
        offset: 0,
        size: 11,
    };
    let pts_delta = Layout::polymesh_delta_v1(
        Hash::of_bytes(b"pts"),
        20,
        PolyMeshRole::Points,
        vec![base_meta.clone()],
        PolyMeshStream {
            chunk_count: 1,
            size: 10,
            hash: h_d,
        },
        vec![
            base_ref.clone(),
            ChunkRef {
                hash: h_d,
                offset: 0,
                size: 10,
            },
        ],
    );
    let topo_delta = Layout::polymesh_delta_v1(
        Hash::of_bytes(b"topo"),
        20,
        PolyMeshRole::Faces,
        vec![
            base_meta.clone(),
            base_meta.clone(),
            base_meta.clone(),
            base_meta.clone(),
            base_meta,
        ],
        PolyMeshStream {
            chunk_count: 2,
            size: 20,
            hash: Hash::of_bytes(b"de"),
        },
        vec![
            base_ref.clone(),
            base_ref.clone(),
            base_ref.clone(),
            base_ref.clone(),
            base_ref,
            ChunkRef {
                hash: h_d,
                offset: 0,
                size: 10,
            },
            ChunkRef {
                hash: h_e,
                offset: 10,
                size: 10,
            },
        ],
    );

    let l_raw = serialize_canonical(&raw_pts).unwrap().1.len() as u64
        + serialize_canonical(&raw_topo).unwrap().1.len() as u64;
    let l_both = serialize_canonical(&pts_delta).unwrap().1.len() as u64
        + serialize_canonical(&topo_delta).unwrap().1.len() as u64;

    let plan_rr = evaluate_plan(
        &store,
        PlanChoice::AllRaw,
        vec![
            ("p".into(), raw_pts.clone()),
            ("f".into(), raw_topo.clone()),
        ],
        &[&priced],
        0,
        2,
        PatchWrites::default(),
    )
    .unwrap();
    assert_eq!(plan_rr.new_cost_bytes, 4000 + 3000 + 5000 + l_raw);

    let plan_dd = evaluate_plan(
        &store,
        PlanChoice::BothDeltas,
        vec![
            ("p".into(), pts_delta.clone()),
            ("f".into(), topo_delta.clone()),
        ],
        &[&priced],
        0,
        0,
        PatchWrites {
            points: true,
            topology: true,
        },
    )
    .unwrap();
    assert_eq!(plan_dd.new_cost_bytes, 2000 + 1000 + l_both);

    let mut tied = plan_rr.clone();
    tied.choice = PlanChoice::BothDeltas;
    assert_eq!(
        select_winning_plan(plan_rr.clone(), vec![tied]).choice,
        PlanChoice::AllRaw
    );
    assert_eq!(
        select_winning_plan(plan_rr, vec![plan_dd]).choice,
        PlanChoice::BothDeltas
    );
}

#[test]
fn a_storage_failure_is_never_mistaken_for_an_unsupported_mesh() {
    let kind = std::io::ErrorKind::InvalidData;
    assert!(is_benign_codec_rejection(
        &std::io::Error::from(kind).into()
    ));
    assert!(!is_benign_codec_rejection(&failed_write(kind)));
}
