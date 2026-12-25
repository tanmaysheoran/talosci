use super::*;
use crate::cas::ChunkSink;

#[test]
#[ignore = "requires the hash-pinned engineering fixture directory"]
fn real_structural_boundaries_and_selection() {
    let dir = std::env::var_os("TALOS_ADAPTIVE_FIXTURES").expect("fixture directory");
    let cases = [
        ("room.cas.h5", "hdf5"),
        ("room.dat.h5", "hdf5"),
        ("mesh_3ddp.cas.h5", "hdf5"),
        ("mesh_3ddp.dat.h5", "hdf5"),
        ("mixing_elbow.msh.h5", "hdf5"),
        ("mixing_elbow.cas.h5", "hdf5"),
        ("test_279.blend", "blender"),
        ("4Cubes4Mats_248.blend", "blender"),
        ("rig.layout.mb", "maya-binary"),
        ("ColorTestStandardSurface.ma", "maya-ascii"),
        ("linkrods.step", "step"),
        ("HexBeam.cdb", "ansys-cdb"),
        ("FootOutline-base.SLDPRT", "compound"),
        ("PartDesignExample.FCStd", "zip"),
    ];
    for (name, adapter_name) in cases {
        let bytes = std::fs::read(Path::new(&dir).join(name)).unwrap();
        let adapter = ADAPTERS
            .iter()
            .find(|adapter| (adapter.recognizes)(&bytes))
            .unwrap();
        assert_eq!(adapter.name, adapter_name, "{name}");
        let regions = (adapter.scan)(&bytes);
        assert!(regions.is_some(), "{name}: {adapter_name} scanner declined");
        let regions = regions.unwrap();
        let oracle = match name {
            "room.cas.h5" => Some(147_756..176_422),
            "room.dat.h5" => Some(392_807..395_529),
            "mesh_3ddp.cas.h5" => Some(37_344..88_151),
            "mixing_elbow.msh.h5" => Some(26_528..28_796),
            _ => None,
        };
        if let Some(range) = oracle {
            assert!(regions.payloads.contains(&range), "{name}: {range:?}");
        }
        let slices = regions.slices(&bytes).unwrap();
        covers(&slices, bytes.len());
        let hash = Hash::of_bytes(&bytes);
        let (_dir, store) = store();
        let plan = cost::price(&store, hash, &bytes, slices.iter().copied(), u64::MAX)
            .unwrap()
            .unwrap();
        let raw = cost::price(&store, hash, &bytes, chunk_iter(&bytes), u64::MAX)
            .unwrap()
            .unwrap();
        let choice = structured_plan(&bytes, &store).unwrap();
        assert_eq!(
            choice.is_some(),
            bytes.len() > SINGLE_CHUNK_THRESHOLD && plan.new_bytes < raw.new_bytes
        );
        let fresh = choice.is_some();
        if let Some(plan) = choice {
            let layout = plan.persist(&store, &bytes).unwrap();
            assert!(crate::mesh::decode_layout(&layout, &store).unwrap() == bytes);
        }

        let reused = if bytes.len() > SINGLE_CHUNK_THRESHOLD {
            let (_dir, seeded) = self::store();
            for slice in slices.iter().skip(1) {
                seeded
                    .put(&bytes[slice.offset..slice.offset + slice.length])
                    .unwrap();
            }
            structured_plan(&bytes, &seeded).unwrap().map(|plan| {
                let new = plan.new_bytes;
                let layout = plan.persist(&seeded, &bytes).unwrap();
                assert!(crate::mesh::decode_layout(&layout, &seeded).unwrap() == bytes);
                new
            })
        } else {
            None
        };
        if bytes.len() > SINGLE_CHUNK_THRESHOLD {
            assert!(
                reused.is_some(),
                "{name}: no cheaper structured plan with reused chunks"
            );
        }
        println!("{name}: {} extents, {} structural chunks, fresh {} vs {}; selected={fresh}, seed/reuse cost={reused:?}",
                 regions.payloads.len(), slices.len(), plan.new_bytes, raw.new_bytes);
    }
}

#[test]
#[ignore = "requires the hash-pinned engineering fixture directory"]
fn real_step_revision_reuses_the_data_section_after_a_header_edit() {
    let dir = std::env::var_os("TALOS_ADAPTIVE_FIXTURES").expect("fixture directory");
    let bytes = std::fs::read(Path::new(&dir).join("linkrods.step")).unwrap();
    let (_structured_dir, structured) = store();
    let (_raw_dir, raw) = store();
    let first = structured_plan(&bytes, &structured).unwrap().unwrap();
    first.persist(&structured, &bytes).unwrap();
    raw.put_stream(&bytes).unwrap();

    let mut revised = bytes;
    let at = revised.iter().position(|&b| b == b'\n').unwrap();
    revised.splice(at..at, b"\n/* Talos fixture revision */".iter().copied());
    let next = structured_plan(&revised, &structured).unwrap().unwrap();
    let ordinary = cost::price(
        &raw,
        Hash::of_bytes(&revised),
        &revised,
        chunk_iter(&revised),
        u64::MAX,
    )
    .unwrap()
    .unwrap();
    println!(
        "real STEP edit: {} planned vs {} ordinary",
        next.new_bytes, ordinary.new_bytes
    );
    assert!(next.new_bytes < ordinary.new_bytes);
    let layout = next.persist(&structured, &revised).unwrap();
    assert!(crate::mesh::decode_layout(&layout, &structured).unwrap() == revised);
}

fn put_u16(out: &mut [u8], at: usize, value: u16) {
    put(out, at, &value.to_le_bytes());
}

fn put_u32(out: &mut [u8], at: usize, value: u32) {
    put(out, at, &value.to_le_bytes());
}

fn put_u64(out: &mut [u8], at: usize, value: u64) {
    put(out, at, &value.to_le_bytes());
}

fn object(bytes: &mut [u8], at: usize, messages: &[(u16, &[u8])]) {
    bytes[at] = 1;
    put_u16(bytes, at + 2, messages.len() as u16);
    put_u32(bytes, at + 4, 1);
    let mut cursor = at + 16;
    for &(kind, body) in messages {
        let size = body.len().next_multiple_of(8);
        put_u16(bytes, cursor, kind);
        put_u16(bytes, cursor + 2, size as u16);
        put(bytes, cursor + 8, body);
        cursor += 8 + size;
    }
    put_u32(bytes, at + 8, (cursor - (at + 16)) as u32);
}

fn hdf_fixture() -> Vec<u8> {
    let mut bytes = vec![0; 400_000];
    put(&mut bytes, 0, b"\x89HDF\r\n\x1a\n");
    put(&mut bytes, 13, &[8, 8]);
    put_u16(&mut bytes, 16, 4);
    put_u16(&mut bytes, 18, 16);
    put_u64(&mut bytes, 32, u64::MAX);
    put_u64(&mut bytes, 40, 400_000);
    put_u64(&mut bytes, 48, u64::MAX);
    put_u64(&mut bytes, 64, 96);

    let mut symbols = [0; 16];
    put_u64(&mut symbols, 0, 224);
    put_u64(&mut symbols, 8, 768);
    object(&mut bytes, 96, &[(17, &symbols)]);
    put(&mut bytes, 224, b"TREE\0\0");
    put_u16(&mut bytes, 230, 1);
    put(&mut bytes, 232, &[255; 16]);
    put_u64(&mut bytes, 256, 832);
    put_u64(&mut bytes, 264, 10);
    put(&mut bytes, 768, b"HEAP");
    put_u64(&mut bytes, 776, 16);
    put_u64(&mut bytes, 784, 1);
    put_u64(&mut bytes, 792, 800);
    put(&mut bytes, 800, b"\0mesh\0var\0xy\0");
    put(&mut bytes, 832, b"SNOD\x01\0");
    put_u16(&mut bytes, 838, 2);
    put_u64(&mut bytes, 840, 1);
    put_u64(&mut bytes, 848, 1200);
    put_u64(&mut bytes, 880, 6);
    put_u64(&mut bytes, 888, 1400);

    let mut shape = [0; 16];
    put(&mut shape, 0, &[1, 1]);
    put_u64(&mut shape, 8, 160_000);
    let dtype = [16, 0, 0, 0, 1, 0, 0, 0, 0, 0, 8, 0];
    let mut layout = [0; 19];
    put(&mut layout, 0, &[3, 2, 2]);
    put_u64(&mut layout, 3, 4096);
    put_u32(&mut layout, 11, 80_000);
    put_u32(&mut layout, 15, 1);
    object(&mut bytes, 1200, &[(1, &shape), (3, &dtype), (8, &layout)]);
    put(&mut layout, 0, &[3, 1]);
    put_u64(&mut layout, 2, 200_000);
    put_u64(&mut layout, 10, 80_000);
    put_u64(&mut shape, 8, 80_000);
    object(
        &mut bytes,
        1400,
        &[(1, &shape), (3, &dtype), (8, &layout[..18])],
    );

    put(&mut bytes, 4096, b"TREE\x01\0");
    put_u16(&mut bytes, 4102, 2);
    put(&mut bytes, 4104, &[255; 16]);
    put_u32(&mut bytes, 4120, 80_000);
    put_u64(&mut bytes, 4144, 20_000);
    put_u32(&mut bytes, 4152, 80_000);
    put_u64(&mut bytes, 4160, 80_000);
    put_u64(&mut bytes, 4176, 100_000);
    put_u64(&mut bytes, 4192, 160_000);
    put_u64(&mut bytes, 4200, 1);
    let data = noise(413, 80_000);
    for at in [20_000, 100_000, 200_000] {
        put(&mut bytes, at, &data);
    }
    bytes
}

#[test]
fn hdf5_reachable_legacy_chunks_and_contiguous_data_restore_with_reuse() {
    let first = hdf_fixture();
    let regions = hdf5::scan(&first).unwrap();
    assert_eq!(
        regions.payloads,
        [20_000..100_000, 100_000..180_000, 200_000..280_000]
    );
    let (_dir, store) = store();
    let reused = store.put(&first[regions.payloads[0].clone()]).unwrap().hash;
    let plan = structured_plan(&first, &store).unwrap().unwrap();
    let cost = plan.new_bytes;
    assert!(cost < 6000);
    assert!(plan
        .persist(&store, &first)
        .unwrap()
        .referenced_chunks()
        .contains(&reused));
    let mut second = first.clone();
    second[10_000] ^= 1;
    let plan = structured_plan(&second, &store).unwrap().unwrap();
    assert!(plan.new_bytes < cost);
    let layout = plan.persist(&store, &second).unwrap();
    assert!(crate::mesh::decode_layout(&layout, &store).unwrap() == second);
}

#[test]
fn hdf5_damage_is_declined_instead_of_using_unverified_extents() {
    let bytes = hdf_fixture();
    for (at, value) in [
        (5, 0),
        (40, 0),
        (96, 0),
        (232, 0),
        (882, 9),
        (4101, 1),
        (4104, 9),
        (4120, 0),
        (4124, 1),
        (4128, 1),
        (4160, 1),
        (4192, 1),
        (4200, 0),
    ] {
        let mut damaged = bytes.clone();
        damaged[at] = value;
        assert!(hdf5::scan(&damaged).is_none(), "{at}");
    }
    let mut overlaps_index = bytes;
    put_u64(&mut overlaps_index, 4144, 4096);
    assert!(hdf5::scan(&overlaps_index).is_none());
}
