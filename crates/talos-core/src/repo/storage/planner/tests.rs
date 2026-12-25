use super::regions::MIN_ISOLATED_BYTES;
use super::*;
use crate::cas::{ChunkSlice, Layout, LayoutBody, CDC_MAX_SIZE};
use crate::error::TalosError;

#[path = "../../../../tests/support/containers.rs"]
mod containers;
use containers::{compound, noise, project, zip as archive};

/// One member written to an unseekable stream: zeroed local sizes and a trailing descriptor.
fn streamed_zip(name: &str, data: &[u8], signed: bool) -> Vec<u8> {
    let seekable = archive(&[(name.to_string(), data.to_vec())], 0);
    let data_end = 30 + name.len() + data.len();
    let mut out = seekable[..data_end].to_vec();
    out[6] = 8;
    let sizes = out[14..26].to_vec();
    out[14..26].fill(0);
    if signed {
        out.extend(b"PK\x07\x08");
    }
    out.extend(sizes);
    let start = out.len();
    out.extend(&seekable[data_end..]);
    out[start + 8] = 8;
    let end = out.len() - 22;
    put(&mut out, end + 16, &(start as u32).to_le_bytes());
    out
}

fn covers(slices: &[ChunkSlice], len: usize) {
    let mut at = 0;
    for slice in slices {
        assert_eq!(slice.offset, at);
        assert!((1..=CDC_MAX_SIZE as usize).contains(&slice.length));
        at += slice.length;
    }
    assert_eq!(at, len);
}

fn put(bytes: &mut [u8], at: usize, value: &[u8]) {
    bytes[at..at + value.len()].copy_from_slice(value);
}

fn store() -> (tempfile::TempDir, FsChunkStore) {
    let dir = tempfile::tempdir().unwrap();
    let store = FsChunkStore::new(dir.path().join("chunks")).unwrap();
    (dir, store)
}

#[test]
fn zip_members_are_located_with_and_without_descriptors() {
    for signed in [false, true] {
        let bytes = streamed_zip("notes.txt", b"stored member\n", signed);
        let regions = zip::scan(&bytes).unwrap();
        assert_eq!(regions.payloads.len(), 1);
        assert_eq!(&bytes[regions.payloads[0].clone()], b"stored member\n");
        for at in regions.payloads[0].end + if signed { 4 } else { 0 }..regions.breaks[0] {
            let mut damaged = bytes.clone();
            damaged[at] ^= 1;
            assert!(zip::scan(&damaged).is_none(), "{at}");
        }
    }

    let members = project(&[1, 2]);
    let bytes = archive(&members, 7);
    let regions = zip::scan(&bytes).unwrap();
    for (range, (_, data)) in regions.payloads.iter().zip(&members) {
        assert_eq!(&bytes[range.clone()], data);
    }
    covers(&regions.slices(&bytes).unwrap(), bytes.len());
}

#[test]
fn damaged_or_unsupported_archives_are_declined() {
    let members = [
        ("a.brp".to_string(), noise(1, 90)),
        ("b.brp".into(), noise(2, 80)),
    ];
    let good = archive(&members, 0);
    assert!(zip::scan(&good).is_some());
    let end = good.len() - 22;
    let central = good[end + 16..end + 20].try_into().unwrap();
    let central = u32::from_le_bytes(central) as usize;
    let second = 30 + 5 + 90;
    let cases: [(&str, usize, &[u8]); 15] = [
        ("central signature", central, b"XX"),
        ("encrypted", central + 8, &[1]),
        ("masked headers", central + 9, &[0x20]),
        ("method differs", central + 10, &[8]),
        ("stored sizes differ", central + 24, &[1]),
        ("zip64 size", central + 20, &[0xff; 8]),
        ("offset past the members", central + 42, &[0xf0, 0xff]),
        ("other disk", central + 34, &[1]),
        ("overlap", central + 46 + 5 + 42, &[0; 4]),
        ("name differs", 30, b"z"),
        ("local signature", second, b"XX"),
        ("local flags", second + 6, &[8]),
        ("count", end + 8, &[3, 0, 3, 0]),
        ("directory offset", end + 16, &[0]),
        ("comment length", end + 20, &[1]),
    ];
    for (case, at, value) in cases {
        let mut bytes = good.clone();
        put(&mut bytes, at, value);
        assert!(zip::scan(&bytes).is_none(), "{case}");
    }
    assert!(zip::scan(&[b"MZ", &good[..]].concat()).is_none());
    assert!(zip::scan(&[&good[..], b"\0"].concat()).is_none());

    let mut ambiguous = good.clone();
    put(&mut ambiguous, end + 20, &[22]);
    ambiguous.extend(&good[end..]);
    assert!(zip::scan(&ambiguous).is_none());
}

#[test]
fn compound_streams_are_located_in_both_versions() {
    for major in [3, 4] {
        let streams = [
            ("Contents", noise(3, 70_001)),
            ("Small", noise(4, 100)),
            ("Preview", noise(5, 20_000)),
        ];
        let bytes = compound(major, &streams);
        let regions = compound::scan(&bytes).unwrap();
        assert_eq!(regions.payloads.len(), 3);
        for data in [&streams[0].1, &streams[2].1] {
            assert!(regions
                .payloads
                .iter()
                .any(|range| bytes[range.clone()].starts_with(data)));
        }
        covers(&regions.slices(&bytes).unwrap(), bytes.len());
    }
    let long = compound(3, &[("Contents", noise(6, 8 << 20))]);
    assert_ne!(long[72], 0);
    assert_eq!(compound::scan(&long).unwrap().payloads[0].len(), 8 << 20);
}

#[test]
fn damaged_compound_files_are_declined() {
    let good = compound(3, &[("One", noise(7, 6_000)), ("Two", noise(8, 6_000))]);
    assert!(compound::scan(&good).is_some());
    let word = |at: usize| u32::from_le_bytes(good[at..at + 4].try_into().unwrap()) as usize;
    let fat = (word(76) + 1) * 512;
    let directory = (word(48) + 1) * 512;
    let cases: [(&str, usize, &[u8]); 13] = [
        ("version", 26, &[5]),
        ("byte order", 28, &[0xff]),
        ("mini sector size", 32, &[7]),
        ("mini cutoff", 56, &[1]),
        ("no FAT", 44, &[0]),
        ("huge FAT", 44, &[0xff; 4]),
        ("huge DIFAT", 72, &[0xff; 4]),
        ("directory start", 48, &[0xf0, 0xff, 0, 0]),
        ("cycle", fat + 4, &[0; 4]),
        ("cross-linked", directory + 256 + 116, &[0; 4]),
        ("early end", fat, &[0xfe, 0xff, 0xff, 0xff]),
        ("stream length", directory + 128 + 120, &[0xff; 4]),
        ("entry type", directory + 128 + 66, &[9]),
    ];
    for (case, at, value) in cases {
        let mut bytes = good.clone();
        put(&mut bytes, at, value);
        assert!(compound::scan(&bytes).is_none(), "{case}");
    }
    let mut unmarked = good.clone();
    put(&mut unmarked, fat + word(76) * 4, &[0xfe]);
    assert!(compound::scan(&unmarked).is_none());
}

#[test]
fn arbitrary_damage_never_escapes_the_file() {
    let small = [
        ("a.brp".to_string(), noise(1, 90)),
        ("b.brp".into(), noise(2, 80)),
    ];
    let samples = [
        (
            archive(&small, 0),
            zip::scan as fn(&[u8]) -> Option<Regions>,
        ),
        (streamed_zip("a.xml", &noise(3, 90), true), zip::scan),
        (
            compound(3, &[("One", noise(9, 4_100)), ("Two", noise(1, 70))]),
            compound::scan,
        ),
    ];
    for (good, scan) in samples {
        for len in 0..good.len() {
            assert!(scan(&good[..len]).is_none(), "{len}");
        }
        for at in 0..good.len() {
            for value in [0, 1, 0x7f, 0xff] {
                let mut bytes = good.clone();
                bytes[at] = value;
                let Some(regions) = scan(&bytes) else {
                    continue;
                };
                assert!(regions.payloads.iter().all(|r| r.end <= bytes.len()));
                if let Some(slices) = regions.slices(&bytes) {
                    covers(&slices, bytes.len());
                }
            }
        }
    }
}

#[test]
fn boundaries_group_records_and_reject_impossible_ranges() {
    let bytes = vec![0; 200_000];
    let regions = |payloads, records, breaks| Regions {
        payloads,
        records,
        breaks,
    };
    let lengths = |regions: Regions| -> Vec<usize> {
        let slices = regions.slices(&bytes).unwrap();
        covers(&slices, bytes.len());
        slices.iter().map(|slice| slice.length).collect()
    };
    let payload = 50..50 + MIN_ISOLATED_BYTES;
    assert_eq!(
        lengths(regions(vec![payload], vec![], vec![])),
        [50, MIN_ISOLATED_BYTES, 200_000 - 50 - MIN_ISOLATED_BYTES]
    );
    let records: Vec<_> = (0..200_000).step_by(1_000).collect();
    assert_eq!(
        lengths(regions(vec![], records, vec![])),
        [33_000; 6].into_iter().chain([2_000]).collect::<Vec<_>>()
    );
    assert!(regions(vec![], vec![], vec![]).slices(&bytes).is_none());
    assert!(regions(vec![], vec![200_001], vec![])
        .slices(&bytes)
        .is_none());
    assert!(
        regions(std::iter::once(0..usize::MAX).collect(), vec![], vec![])
            .slices(&bytes)
            .is_none()
    );
}

#[test]
fn a_plan_is_exact_and_loses_ties_without_writing() {
    let (_dir, store) = store();
    let bytes = archive(&project(&(1..=12).collect::<Vec<_>>()), 0);
    let plan = structured_plan(&bytes, &store).unwrap().unwrap();
    assert!(store.list_all().unwrap().is_empty());
    let priced = plan.new_bytes;
    let layout = plan.persist(&store).unwrap();
    let frames: u64 = store
        .list_all()
        .unwrap()
        .iter()
        .map(|hash| store.disk_size(hash).unwrap())
        .sum();
    assert_eq!(
        priced,
        frames + serde_json::to_vec(&layout).unwrap().len() as u64
    );

    let content = Hash::of_bytes(&bytes);
    let ordinary = |limit| cost::price(&store, content, &bytes, chunk_iter(&bytes), limit).unwrap();
    let exact = ordinary(u64::MAX).unwrap().new_bytes;
    assert!(ordinary(exact).is_some());
    assert!(ordinary(exact - 1).is_none());

    let before = store.list_all().unwrap().len();
    assert!(structured_plan(&crumbs(), &store).unwrap().is_none());
    assert_eq!(store.list_all().unwrap().len(), before);
}

/// Near-copies that only compress together, so cutting between them costs far more than one percent.
fn crumbs() -> Vec<u8> {
    let shared = noise(77, 2_000).repeat(10);
    let members: Vec<_> = (0..12)
        .map(|i| {
            let mut data = shared.clone();
            data[i * 100] ^= 1;
            (format!("{i}.brp"), data)
        })
        .collect();
    archive(&members, 0)
}

#[test]
fn a_first_save_may_cost_one_percent_more_and_later_ones_nothing() {
    for ordinary in [1u64, 99, 100, 101, 10_000, 10_100, 1 << 40, (1 << 40) + 7] {
        let accepts = |plan: u64, starts| ordinary > cost::refusal_limit(plan, starts);
        let most = ordinary + ordinary / 100;
        assert!(accepts(most, true), "{ordinary}");
        assert!(!accepts(most + 1, true), "{ordinary}");
        assert!(accepts(ordinary - 1, false) && !accepts(ordinary, false));
    }
}

#[test]
fn storing_a_plan_proves_the_input_and_reports_damage() {
    let bytes = archive(&project(&(1..=12).collect::<Vec<_>>()), 0);
    let (_dir, store) = store();
    let mut changed = bytes.clone();
    changed[100] ^= 1;
    let mut plan = structured_plan(&bytes, &store).unwrap().unwrap();
    if let PlanKind::Streams(streams, _) = &mut plan.kind {
        streams.forget_frames();
    }
    plan.bytes = &changed;
    plan.parts = Separated::new(&changed, Vec::new(), &[]);
    assert!(plan.persist(&store).is_err());

    let slices = zip::scan(&bytes).unwrap().slices(&bytes).unwrap();
    let wrong = cost::price(&store, Hash::ZERO, &bytes, slices.into_iter(), u64::MAX);
    let error = wrong.unwrap().unwrap().persist(&store, &bytes).unwrap_err();
    assert!(matches!(error, TalosError::ContentHashMismatch { .. }));

    let layout = structured_plan(&bytes, &self::store().1).unwrap().unwrap();
    let layout: Layout = layout.persist(&store).unwrap();
    assert!(matches!(layout.body, LayoutBody::RawCdc { .. }));
    assert!(crate::mesh::decode_layout(&layout, &store).unwrap() == bytes);
}

#[path = "structured_tests.rs"]
mod structured;

#[path = "choice_tests.rs"]
mod choice;

#[path = "solidworks_tests.rs"]
mod solidworks_fixtures;

#[path = "native_tests.rs"]
mod native_fixtures;

#[path = "capture_tests.rs"]
mod capture;
