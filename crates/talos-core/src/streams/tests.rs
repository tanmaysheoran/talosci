use std::io::Write;

use proptest::prelude::*;

use super::deflate::{compress, identify, Profile};
use super::planes::Planes;
use super::recipe::{Recipe, Segment, Totals};
use super::separated::Separated;
use super::unpack::find;
use super::*;
use crate::cas::{ChunkRef, ChunkSink, Hash, InMemoryChunkStore, Layout, LayoutBody};

mod text;
mod zlib;

fn decimals(len: usize) -> Vec<u8> {
    let mut state = 7u32;
    let mut out = Vec::with_capacity(len + 16);
    while out.len() < len {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        out.extend(format!("{:.3} ", f64::from(state >> 12) / 1e3).bytes());
    }
    out.truncate(len);
    out
}

fn profile(byte: u8) -> Profile {
    Profile::from_byte(byte).unwrap()
}

fn pack(raw: &[u8], byte: u8) -> Vec<u8> {
    let mut packed = Vec::new();
    assert!(deflate::stream(raw, profile(byte), |part| packed.extend_from_slice(part)));
    packed
}

proptest! {
    #[test]
    fn planes_restore_every_length(raw in proptest::collection::vec(any::<u8>(), 0..300)) {
        for form in Planes::all() {
            let stored = form.apply(&raw);
            prop_assert_eq!(stored.len(), raw.len());
            prop_assert_eq!(&form.undo(&stored), &raw);
        }
    }

    #[test]
    fn arbitrary_recipes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..200), chunks in 0usize..8) {
        if let Ok(recipe) = Recipe::decode(&bytes, chunks) {
            let _ = recipe.totals();
            prop_assert_eq!(Recipe::decode(&recipe.encode(), chunks).unwrap(), recipe);
        }
    }

    #[test]
    fn arbitrary_bytes_are_never_misread(bytes in proptest::collection::vec(any::<u8>(), 0..2_000)) {
        let whole = 0..bytes.len();
        let found = find(&bytes, std::slice::from_ref(&whole), |_, _| true);
        let parts = Separated::new(&bytes, found, &[]);
        let (layout, store) = store_parts(&bytes, &parts);
        if !bytes.is_empty() {
            prop_assert_eq!(decode_bytes(&layout, &store).unwrap(), bytes);
        }
    }
}

#[test]
fn plane_bytes_are_stable() {
    let forms: Vec<u8> = Planes::all().map(Planes::to_byte).collect();
    assert_eq!(forms, [4, 5, 8, 9, 12, 13, 16, 17, 24, 25]);
    let known = (0..=255u8).filter(|&byte| Planes::from_byte(byte).is_some());
    assert_eq!(known.collect::<Vec<_>>(), forms);
    let raw = [1, 2, 3, 4, 11, 22, 33, 44, 9];
    assert_eq!(
        Planes::from_byte(4).unwrap().apply(&raw),
        [1, 11, 2, 22, 3, 33, 4, 44, 9]
    );
    assert_eq!(
        Planes::from_byte(5).unwrap().apply(&raw),
        [1, 10, 2, 20, 3, 30, 4, 40, 9]
    );
}

#[test]
fn deflate_profiles_are_distinguished_and_reject_other_input() {
    let raw = decimals(40_000);
    for byte in [1, 6, 9, 17, 22] {
        let packed = pack(&raw, byte);
        let found = identify(&raw, &packed, None).unwrap();
        assert_eq!(compress(&raw, found, packed.len()).unwrap(), packed);
        assert_eq!(
            identify(&raw, &packed, Some(profile(byte))),
            Some(profile(byte))
        );
        assert!(compress(&raw, found, packed.len() - 1).is_none());
        assert!(compress(&raw, found, packed.len() + 1).is_none());
        for short in [&raw[..1], &raw[..200]] {
            let packed = pack(short, byte);
            assert!(identify(short, &packed, None).is_some());
        }
        assert!(identify(&raw[1..], &packed, None).is_none());
        assert!(identify(&raw, &packed[..packed.len() - 1], None).is_none());
    }
    assert!([0, 10, 16, 32, 255].map(Profile::from_byte) == [None; 5]);
    let mut other = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::new(6));
    other.write_all(&raw).unwrap();
    let other = other.finish().unwrap();
    if let Some(found) = identify(&raw, &other, None) {
        assert_eq!(compress(&raw, found, other.len()).unwrap(), other);
    }
}

fn put_all(store: &InMemoryChunkStore, bytes: &[u8], size: usize) -> Vec<ChunkRef> {
    let mut offset = 0;
    bytes
        .chunks(size)
        .map(|part| {
            let chunk = ChunkRef {
                offset,
                ..store.put(part).unwrap()
            };
            offset += chunk.size;
            chunk
        })
        .collect()
}

fn store_parts(bytes: &[u8], parts: &Separated<'_>) -> (Layout, InMemoryChunkStore) {
    let store = InMemoryChunkStore::new();
    let mut content = Vec::new();
    let mut forms = Vec::new();
    let mut offset = 0;
    let all = Planes::all().map(Some).chain([None]);
    let mut cycle = all.collect::<Vec<_>>().into_iter().cycle();
    for part in parts.content.iter().flat_map(|run| run.chunks(700)) {
        let form = cycle.next().unwrap();
        let stored = form.map_or(part.to_vec(), |form| form.apply(part));
        let chunk = ChunkRef {
            offset,
            ..store.put(&stored).unwrap()
        };
        offset += chunk.size;
        content.push(chunk);
        forms.push(form);
    }
    let recipe = Recipe {
        segments: parts.segments.clone(),
        forms,
    };
    let streams = [
        put_all(&store, &recipe.encode(), 50),
        put_all(&store, &parts.framing, 60),
        content,
    ];
    if bytes.is_empty() {
        return (Layout::raw_cdc(Hash::of_bytes(b""), 0, vec![]), store);
    }
    let layout =
        Layout::adaptive_streams_v1(Hash::of_bytes(bytes), bytes.len() as u64, streams).unwrap();
    (layout, store)
}

/// Every wrapper around DEFLATE that the search knows, plus plain bytes.
fn mixed() -> (Vec<u8>, usize) {
    let (a, b, c) = (decimals(30_000), decimals(9_000), decimals(20_000));
    let mut bytes = b"BEGIN".to_vec();
    let start = bytes.len();
    bytes.extend(pack(&a, 6));
    let end = bytes.len();
    bytes.extend(b"\x78\x9c\x78\x01 not streams \x1f\x8b\x08\x00 ");
    let mut zlib = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::none());
    zlib.write_all(&b).unwrap();
    bytes.extend(zlib.finish().unwrap());
    let mut adler = (1u32, 0u32);
    for byte in &b {
        adler.0 = (adler.0 + u32::from(*byte)) % 65_521;
        adler.1 = (adler.1 + adler.0) % 65_521;
    }
    bytes.extend(b"\x78\x01");
    bytes.extend(pack(&b, 1));
    bytes.extend((adler.1 << 16 | adler.0).to_be_bytes());
    bytes.extend(b"\x1f\x8b\x08\x08\0\0\0\0\0\x03name\0");
    bytes.extend(pack(&c, 9));
    bytes.extend([0; 8]);
    bytes.extend(decimals(5_000));
    (bytes, end - start)
}

#[test]
fn wrapped_streams_are_found_separated_and_rebuilt() {
    let (bytes, first) = mixed();
    let found = find(&bytes, std::slice::from_ref(&(5..5 + first)), |_, _| true);
    let parts = Separated::new(&bytes, found, &[bytes.len() - 100]);
    let unpacked: Vec<u64> = parts
        .segments
        .iter()
        .filter_map(|segment| match segment {
            Segment::Deflate { raw, .. } => Some(*raw),
            _ => None,
        })
        .collect();
    assert!(unpacked.starts_with(&[30_000]) && unpacked.ends_with(&[9_000, 20_000]));
    assert!(parts.framing.starts_with(b"BEGIN"));
    let (layout, store) = store_parts(&bytes, &parts);
    for threads in [1, 2, 8] {
        let pool = rayon::ThreadPoolBuilder::new().num_threads(threads);
        let decoded = pool
            .build()
            .unwrap()
            .install(|| decode_bytes(&layout, &store));
        assert!(decoded.unwrap() == bytes);
    }
    let json = serde_json::to_string(&layout).unwrap();
    assert!(json.contains("\"encoding\":\"adaptive-streams-v1\""));
    assert_eq!(serde_json::from_str::<Layout>(&json).unwrap(), layout);
    assert!(layout.referenced_chunks().len() > parts.content.len());

    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("file");
    std::fs::write(&dest, b"keep").unwrap();
    let mut damaged = layout.clone();
    damaged.content_hash = Hash::ZERO;
    assert!(decode_file(&damaged, &store, &dest).is_err());
    assert_eq!(std::fs::read(&dest).unwrap(), b"keep");
    decode_file(&layout, &store, &dest).unwrap();
    assert!(std::fs::read(&dest).unwrap() == bytes);
}

#[test]
fn malformed_layouts_are_rejected() {
    let (bytes, first) = mixed();
    let parts = Separated::new(
        &bytes,
        find(&bytes, std::slice::from_ref(&(5..5 + first)), |_, _| true),
        &[],
    );
    let (layout, store) = store_parts(&bytes, &parts);
    let rejects = |edit: &dyn Fn(&mut Layout)| {
        let mut layout = layout.clone();
        edit(&mut layout);
        assert!(layout.validate().is_err());
        assert!(decode_bytes(&layout, &store).is_err());
    };
    macro_rules! body {
        ($layout:ident, $field:ident) => {
            match &mut $layout.body {
                LayoutBody::AdaptiveStreamsV1 { $field, .. } => $field,
                _ => unreachable!(),
            }
        };
    }
    rejects(&|layout| layout.schema_version = 2);
    rejects(&|layout| layout.size_bytes = 0);
    rejects(&|layout| body!(layout, recipe).chunk_count += 1);
    rejects(&|layout| body!(layout, content).chunk_count = u32::MAX);
    rejects(&|layout| body!(layout, content).size += 1);
    rejects(&|layout| body!(layout, framing).size = u64::MAX);
    rejects(&|layout| *body!(layout, recipe) = Default::default());
    rejects(&|layout| body!(layout, recipe).size = MAX_RECIPE_BYTES + 1);
    rejects(&|layout| body!(layout, chunks)[0].size = 0);
    rejects(&|layout| body!(layout, chunks)[1].offset += 1);
    rejects(&|layout| body!(layout, chunks).last_mut().unwrap().size = u64::MAX);
    rejects(&|layout| {
        body!(layout, chunks).pop();
    });

    let mut wrong = layout.clone();
    wrong.size_bytes += 1;
    assert!(decode_bytes(&wrong, &store).is_err());
    let mut swapped = layout.clone();
    let chunks = body!(swapped, chunks);
    let last = chunks.len() - 1;
    chunks[last].hash = chunks[0].hash;
    assert!(decode_bytes(&swapped, &store).is_err());
    let missing = InMemoryChunkStore::new();
    assert!(decode_bytes(&layout, &missing).is_err());
}

#[test]
fn malformed_recipes_are_rejected() {
    let recipe = Recipe {
        segments: vec![
            Segment::Framing { len: 300 },
            Segment::Deflate {
                profile: profile(6),
                raw: 70_000,
                packed: 20_000,
            },
            Segment::References {
                base: 0,
                text: 10,
                numbers: 2,
                len: 14,
            },
            Segment::Base64 { raw: 10 },
            Segment::Content { len: 1 << 40 },
        ],
        forms: vec![Planes::from_byte(25), None],
    };
    let bytes = recipe.encode();
    assert_eq!(Recipe::decode(&bytes, 2).unwrap(), recipe);
    let totals = Totals {
        framing: 302,
        content: 70_020 + (1 << 40),
        output: 20_330 + (1 << 40),
    };
    assert_eq!(recipe.totals().unwrap(), totals);
    assert_eq!(
        bytes,
        [
            5, 0, 172, 2, 2, 6, 240, 162, 4, 160, 156, 1, 3, 0, 10, 2, 14, 4, 10, 1, 128, 128, 128,
            128, 128, 32, 25, 0
        ]
    );
    for len in 0..bytes.len() {
        assert!(Recipe::decode(&bytes[..len], 2).is_err());
    }
    let too_large = MAX_UNPACKED_BYTES + 1;
    let mut large = vec![1, 2, 6];
    crate::mesh::bits::encode_varint(too_large, &mut large);
    large.push(9);
    for bad in [
        &[1, 5, 1][..],
        &[1, 4, 0],
        &[1, 4, 255, 255, 255, 255, 255, 255, 255, 255, 255, 1],
        &[1, 3, 0, 10, 2, 9],
        &[1, 3, 0, 10, 2, 0xff, 1],
        &[1, 1, 0],
        &[1, 2, 0, 5, 5],
        &[1, 2, 6, 5, 70],
        &[1, 1, 5, 1],
        &[1, 1, 0x85, 0],
        &large,
    ] {
        assert!(Recipe::decode(bad, 0).is_err(), "{bad:?}");
    }
    assert!(Recipe::decode(&[1, 1, 5, 3], 1).is_err());
    let overflow = Recipe {
        segments: vec![Segment::Content { len: u64::MAX }; 2],
        forms: vec![],
    };
    assert!(overflow.totals().is_err());
}

#[test]
fn bundled_zlib_output_is_unchanged() {
    let raw: Vec<u8> = decimals(200_000)
        .into_iter()
        .chain((0..60_000u32).flat_map(|i| (i * i).to_le_bytes()))
        .collect();
    let mut hasher = blake3::Hasher::new();
    for profile in Profile::all() {
        let mut packed = Vec::new();
        assert!(deflate::stream(&raw, profile, |part| packed.extend(part)));
        hasher.update(&[profile.to_byte()]);
        hasher.update(&packed);
    }
    assert_eq!(
        hasher.finalize().to_hex().as_str(),
        "ecf70d3b30596275b07147be19a488c7b78e19f9684d98910101f7e6d7f9e2c3"
    );
}
