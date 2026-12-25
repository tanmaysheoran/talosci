use super::*;
use crate::cas::ChunkSink;

fn blend_block(out: &mut Vec<u8>, code: &[u8; 4], bytes: &[u8], ptr: usize, big: bool) {
    out.extend_from_slice(code);
    let size = u32::try_from(bytes.len()).unwrap();
    out.extend(if big {
        size.to_be_bytes()
    } else {
        size.to_le_bytes()
    });
    out.resize(out.len() + ptr + 8, 0);
    out.extend(bytes);
}

fn blend_document(big: bool, ptr: usize) -> Vec<u8> {
    let int = |n: u32| {
        if big {
            n.to_be_bytes()
        } else {
            n.to_le_bytes()
        }
    };
    let mut out = b"BLENDER".to_vec();
    out.push(if ptr == 4 { b'_' } else { b'-' });
    out.push(if big { b'V' } else { b'v' });
    out.extend(b"279");
    let payload = noise(123, 90_000);
    for _ in 0..3 {
        blend_block(&mut out, b"DATA", &payload, ptr, big);
    }
    let mut dna = b"SDNANAME".to_vec();
    dna.extend(int(1));
    dna.extend(b"abc\0TYPE");
    dna.extend(int(1));
    dna.extend(b"raw\0TLEN\x00\x00\x00\x00STRC");
    dna.extend(int(1));
    dna.extend([0; 4]);
    blend_block(&mut out, b"DNA1", &dna, ptr, big);
    blend_block(&mut out, b"ENDB", b"", ptr, big);
    out
}

#[test]
fn native_blender_handles_pointer_width_endianness_and_repeated_mesh_blocks() {
    for (big, ptr) in [(false, 4), (true, 8)] {
        let bytes = blend_document(big, ptr);
        let regions = native::blender(&bytes).unwrap();
        assert_eq!(
            regions
                .payloads
                .iter()
                .filter(|range| range.len() == 90_000)
                .count(),
            3
        );
        let (_dir, store) = store();
        store.put(&bytes[regions.payloads[0].clone()]).unwrap();
        let chosen = structured_plan(&bytes, &store).unwrap().unwrap();
        let size = chosen.new_bytes;
        let original = chosen.persist(&store, &bytes).unwrap();
        assert!(crate::mesh::decode_layout(&original, &store).unwrap() == bytes);
        let mut revised = bytes.clone();
        revised[20] ^= 1;
        let next = structured_plan(&revised, &store).unwrap().unwrap();
        assert!(next.new_bytes < size);
        let layout = next.persist(&store, &revised).unwrap();
        assert!(crate::mesh::decode_layout(&layout, &store).unwrap() == revised);
        for at in [
            7,
            8,
            16,
            regions.payloads.last().unwrap().start,
            bytes.len() - 4,
        ] {
            let mut corrupt = bytes.clone();
            corrupt[at] = 255;
            assert!(native::blender(&corrupt).is_none(), "{at}");
        }
    }
}

fn iff(code: &[u8; 4], raw: &[u8], width: usize) -> Vec<u8> {
    let mut out = code.to_vec();
    if width == 8 {
        out.extend([0; 4]);
        out.extend((raw.len() as u64).to_be_bytes());
    } else {
        out.extend((raw.len() as u32).to_be_bytes());
    }
    out.extend(raw);
    out
}

#[test]
fn maya_iff_requires_an_enclosing_scene_and_a_complete_head() {
    for (width, tag) in [(2, b"FORM"), (4, b"FOR4"), (8, b"FOR8")] {
        let mut head = b"HEAD".to_vec();
        head.extend(iff(b"VERS", b"2020", width));
        let mut body = b"Maya".to_vec();
        body.extend(iff(tag, &head, width));
        let child = iff(b"DATA", &noise(23, 90_000), width);
        body.extend(&child);
        body.extend(&child);
        let bytes = iff(tag, &body, width);
        let regions = native::maya(&bytes).unwrap();
        assert_eq!(regions.payloads.len(), 3);
        assert_eq!(&bytes[regions.payloads[0].clone()], b"2020");
        let (_dir, store) = store();
        store.put(&bytes[regions.payloads[1].clone()]).unwrap();
        let layout = structured_plan(&bytes, &store)
            .unwrap()
            .unwrap()
            .persist(&store, &bytes)
            .unwrap();
        assert!(crate::mesh::decode_layout(&layout, &store).unwrap() == bytes);
        assert!(native::maya(&bytes[..bytes.len() - 1]).is_none());
        let mut corrupt = bytes;
        corrupt[regions.payloads[0].start] = b'X';
        assert!(native::maya(&corrupt).is_none());
    }
}

#[test]
fn text_candidates_require_balanced_complete_records() {
    let start = "ISO-10303-21;HEADER;FILE_DESCRIPTION((),'1');FILE_NAME('x');FILE_SCHEMA(('AP214'));ENDSEC;DATA;";
    let middle = "#1=LABEL('quoted ; (( and ''escaped''');\n#2=POINT((1.0,0.0,0.0));";
    let end = "ENDSEC;END-ISO-10303-21;";
    let step = format!("{start}{middle}{end}");
    let regions = records::step(step.as_bytes()).unwrap();
    assert_eq!(regions.records.len(), 2);
    assert!(records::step(format!("{start}#1=POINT((1,2);{end}").as_bytes()).is_none());
    assert!(records::step(format!("{start}{middle}ENDSEC;").as_bytes()).is_none());

    let maya = br#"//Maya ASCII scene
requires maya "2020";
createNode mesh -name "objects;mesh";
setAttr ".text" -type "string" "inert; \"description\""; /* quote: " */"#;
    let regions = records::maya(maya).unwrap();
    assert_eq!(regions.records.len(), 3);
    assert!(records::maya(&maya[..maya.len() - 1]).is_none());
    assert!(records::maya(b"//Maya ASCII scene\ncreateNode mesh;").is_none());

    let mut cdb = b"/COM,ANSYS RELEASE 2019\n/PREP7\nNBLOCK,6,SOLID,1,1\n(3i2,6e8.2)\n".to_vec();
    cdb.extend(b" 1 0 0    1.00\n-1\nEBLOCK,19,SOLID,1,1\n(19i2)\n");
    cdb.extend(b" 1 1 1 1 0 0 0 0 1 0 1 1\n-1\nFINISH\n");
    let regions = cdb::scan(&cdb).unwrap();
    assert_eq!(regions.records.len(), 2);
    assert_eq!(regions.breaks.len(), 4);
    assert!(cdb::scan(&cdb[..cdb.len() - 3]).is_none());
    let mut corrupt = cdb;
    corrupt[regions.records[1] + 17] = b'9';
    assert!(cdb::scan(&corrupt).is_none());
}

#[test]
fn maya_ascii_and_cdb_revisions_can_use_cheaper_record_chunks() {
    use std::fmt::Write;
    let mut maya = r#"//Maya ASCII 2024 scene
requires maya "2024";
createNode mesh -n "shape";
setAttr ".note" -type "string" ""#
        .to_owned();
    for byte in noise(13, 99_000) {
        maya.push(char::from(b'a' + byte % 26));
    }
    maya.push_str("\";\n");

    let mut cdb =
        "/COM,ANSYS RELEASE 2019\n/PREP7\nNBLOCK,6,SOLID,3000,3000\n(3i6,6e16.6e3)\n".to_owned();
    for (i, values) in noise(21, 12_000).chunks_exact(4).enumerate() {
        let bits = u32::from_le_bytes(values.try_into().unwrap());
        let coordinate = f64::from(bits) / 100_000.0;
        writeln!(
            &mut cdb,
            "{:6}{:6}{:6}{coordinate:16.6}{:16.6}",
            i + 1,
            0,
            0,
            coordinate * 0.25
        )
        .unwrap();
    }
    cdb.push_str("-1\nEBLOCK,19,SOLID,1,1\n(19i2)\n 1 1 1 1 0 0 0 0 1 0 1 1\n-1\nFINISH\n");

    let inputs = [
        (maya, records::maya as fn(&[u8]) -> Option<Regions>),
        (cdb, cdb::scan),
    ];
    for (input, scanner) in inputs {
        let bytes = input.as_bytes();
        let slices = scanner(bytes).unwrap().slices(bytes).unwrap();
        let (_dir, store) = store();
        for slice in slices.into_iter().skip(1) {
            store
                .put(&bytes[slice.offset..slice.offset + slice.length])
                .unwrap();
        }
        let structured = structured_plan(bytes, &store).unwrap().unwrap();
        let layout = structured.persist(&store, bytes).unwrap();
        assert!(crate::mesh::decode_layout(&layout, &store).unwrap() == bytes);
    }
}
