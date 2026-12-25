use talos_core::formats::{Confidence, Metadata, ReferenceState, Status, WarningCode};

use super::support::{assert_unknown, gzip, inspect, inspect_among, json, warns};

const TYPES: &[(&str, u16)] = &[
    ("char", 1),
    ("short", 2),
    ("ID", 80),
    ("Scene", 80),
    ("Object", 88),
    ("Mesh", 80),
    ("Library", 1_104),
    ("FileGlobal", 4),
    ("Text", 80),
];
const NAMES: &[&str] = &[
    "*next",
    "name[66]",
    "id",
    "subversion",
    "minversion",
    "name[1024]",
    "pad[6]",
];
const STRUCTS: &[(u16, &[(u16, u16)])] = &[
    (2, &[(2, 0), (0, 1), (0, 6)]),
    (3, &[(2, 2)]),
    (4, &[(2, 2), (4, 0)]),
    (5, &[(2, 2)]),
    (6, &[(2, 2), (0, 5)]),
    (7, &[(1, 3), (1, 4)]),
    (8, &[(2, 2)]),
];

fn catalog() -> Vec<u8> {
    let mut dna = b"SDNANAME".to_vec();
    let strings = |dna: &mut Vec<u8>, names: &mut dyn Iterator<Item = &str>| {
        let names: Vec<_> = names.collect();
        dna.extend((names.len() as u32).to_le_bytes());
        for name in names {
            dna.extend(name.as_bytes());
            dna.push(0);
        }
        dna.resize(dna.len().next_multiple_of(4), 0);
    };
    strings(&mut dna, &mut NAMES.iter().copied());
    dna.extend(b"TYPE");
    strings(&mut dna, &mut TYPES.iter().map(|(name, _)| *name));
    dna.extend(b"TLEN");
    dna.extend(TYPES.iter().flat_map(|(_, size)| size.to_le_bytes()));
    dna.resize(dna.len().next_multiple_of(4), 0);
    dna.extend(b"STRC");
    dna.extend((STRUCTS.len() as u32).to_le_bytes());
    for (kind, fields) in STRUCTS {
        dna.extend(kind.to_le_bytes());
        dna.extend((fields.len() as u16).to_le_bytes());
        for (kind, name) in *fields {
            dna.extend(kind.to_le_bytes());
            dna.extend(name.to_le_bytes());
        }
    }
    dna
}

fn datablock(name: &str, size: usize) -> Vec<u8> {
    let mut body = vec![0; 8];
    body.extend(name.as_bytes());
    body.resize(size, 0);
    body
}

fn blend(wide: bool) -> Vec<u8> {
    let mut bytes = if wide {
        b"BLENDER17-01v0500".to_vec()
    } else {
        b"BLENDER-v405".to_vec()
    };
    let mut library = datablock("LIparts", 80);
    library.extend(b"//lib/parts.blend");
    library.resize(1_104, 0);
    let global = [7u16.to_le_bytes(), 400u16.to_le_bytes()].concat();
    let blocks: Vec<(&[u8; 4], u32, Vec<u8>)> = vec![
        (b"GLOB", 5, global),
        (b"SC\0\0", 1, datablock("SCScene", 80)),
        (b"OB\0\0", 2, datablock("OBCube", 88)),
        (b"DATA", 0, b"private".to_vec()),
        (b"OB\0\0", 2, datablock("OBCube.001", 88)),
        (b"ME\0\0", 3, datablock("MECube", 80)),
        (b"TX\0\0", 6, datablock("TXstartup.py", 80)),
        (b"LI\0\0", 4, library),
        (b"DNA1", 0, catalog()),
        (b"ENDB", 0, Vec::new()),
    ];
    for (code, structure, body) in blocks {
        bytes.extend(code);
        if wide {
            bytes.extend(structure.to_le_bytes());
            bytes.extend([0; 8]);
            bytes.extend((body.len() as u64).to_le_bytes());
            bytes.extend(1u64.to_le_bytes());
        } else {
            bytes.extend((body.len() as u32).to_le_bytes());
            bytes.extend([0; 8]);
            bytes.extend(structure.to_le_bytes());
            bytes.extend(1u32.to_le_bytes());
        }
        bytes.extend(body);
    }
    bytes
}

#[test]
fn blender_reads_datablocks_through_the_stored_catalog() {
    for (wide, version) in [(false, "4.5"), (true, "5.0")] {
        let report = inspect_among("art/car.blend", &blend(wide), &["art/lib/parts.blend"]);
        assert_eq!(report.confidence, Confidence::Confirmed);
        assert_eq!(report.status, Status::Ok, "{:?}", report.warnings);
        assert_eq!(report.format_version.as_deref(), Some(version));
        assert!(warns(&report, WarningCode::InertScript));
        let Metadata::Blender(scene) = &report.metadata else {
            panic!("{:?}", report.metadata);
        };
        assert_eq!(scene.objects.items, ["Cube", "Cube.001"]);
        assert_eq!(scene.meshes.items, ["Cube"]);
        assert_eq!(scene.scenes.items, ["Scene"]);
        assert_eq!((scene.subversion, scene.libraries), (Some(7), 1));
        assert_eq!(scene.minimum_version.as_deref(), Some("4.0"));
        assert!(!scene.backup);
        assert_eq!(report.references.len(), 1);
        assert_eq!(
            report.references[0].path.as_deref(),
            Some("art/lib/parts.blend")
        );
    }
}

#[test]
fn blender_backups_and_wrappers_keep_their_origin() {
    let zstd = zstd::encode_all(&blend(true)[..], 3).unwrap();
    for (name, bytes, wrapper) in [
        ("car.blend1", gzip(&blend(false)), "gzip"),
        ("car.blend32", zstd, "zstd"),
    ] {
        let report = json(&inspect(name, &bytes));
        assert_eq!(report["format_id"], "native/blender", "{report}");
        assert_eq!(report["metadata"]["compression"], wrapper);
        assert_eq!(report["metadata"]["backup"], true);
    }
    assert_unknown("car.blend1", &gzip(b"plain text"));
    assert_unknown("car.blend", b"\0\x01\xff opaque payload");
}

#[test]
fn blender_damage_never_panics_or_changes_the_verdict() {
    let bytes = blend(false);
    let short = inspect("car.blend", &bytes[..bytes.len() - 40]);
    assert_eq!(short.confidence, Confidence::Confirmed);
    assert_eq!(short.status, Status::Partial);
    for at in (0..bytes.len()).step_by(3) {
        let mut damaged = bytes.clone();
        damaged[at] = damaged[at].wrapping_add(0x7f);
        inspect("car.blend", &damaged);
        inspect("car.blend", &bytes[..at]);
    }
}

const MAYA: &str = r#"//Maya ASCII 2024 scene
//Name: car.ma
requires maya "2024";
requires -nodeType "aiOptions" "mtoa" "5.3.1";
currentUnit -l centimeter -a degree -t film;
fileInfo "version" "2024.2; build \"x\"";
file -rdi 1 -ns "bolt" -rfn "boltRN" -typ "mayaAscii" "parts/bolt.ma";
file -r -ns "bolt" -dr 1 -rfn "boltRN" -typ "mayaAscii" "parts/bolt.ma";
file -rdi 1 -ns "nut" -rfn "nutRN" "C:/Users/sam/nut.mb";
createNode transform -n "body";
createNode transform -n "lid" -p "body";
createNode mesh -n "lidShape" -p "lid";
	setAttr ".vt[0:1]" -type "float3" 0 0 0 1 1 1;
createNode file -n "paint";
	setAttr ".ftn" -type "string" "paint.png";
createNode script -n "startup";
	setAttr ".b" -type "string" "system(\"rm -rf /\");";
connectAttr "a.b" "c.d";
"#;

#[test]
fn maya_ascii_lists_nodes_units_and_references_without_running_scripts() {
    for text in [MAYA.to_string(), MAYA.trim_end().replace('\n', "\r\n")] {
        let report = inspect_among("art/car.ma", text.as_bytes(), &["art/parts/bolt.ma"]);
        assert_eq!(report.status, Status::Ok, "{:?}", report.warnings);
        assert_eq!(report.format_id, Some("native/maya-ascii"));
        assert_eq!(report.format_version.as_deref(), Some("2024"));
        assert_eq!(report.units.length.as_deref(), Some("cm"));
        assert!(warns(&report, WarningCode::InertScript));
        let Metadata::Maya(scene) = &report.metadata else {
            panic!("{:?}", report.metadata);
        };
        assert_eq!(scene.transforms.items, ["body", "lid"]);
        assert_eq!(scene.meshes.items, ["lidShape"]);
        assert_eq!((scene.node_count, scene.connections), (5, Some(1)));
        assert_eq!(scene.file_info["version"], "2024.2; build \"x\"");
        assert_eq!(scene.required_plugins["mtoa"], "5.3.1");
        let found: Vec<_> = report
            .references
            .iter()
            .map(|r| (r.role, r.name.as_str(), r.state))
            .collect();
        let expected = [
            ("maya_scene", "parts/bolt.ma", ReferenceState::Resolved),
            ("maya_scene", "nut.mb", ReferenceState::Blocked),
            ("texture", "paint.png", ReferenceState::Missing),
        ];
        assert_eq!(found, expected);
        assert!(!json(&report).to_string().contains("Users"));
    }
}

#[test]
fn maya_ascii_needs_statements_and_reports_truncation() {
    assert_unknown("car.ma", b"//Maya ASCII 2024 scene\n// nothing else\n");
    assert_unknown("car.ma", b"createNode transform;\n");
    let cut = inspect("car.ma", &MAYA.as_bytes()[..MAYA.len() - 9]);
    assert_eq!(cut.status, Status::Partial);
}

fn chunk(tag: &[u8; 4], body: &[u8], wide: bool) -> Vec<u8> {
    let mut bytes = tag.to_vec();
    if wide {
        bytes.extend([0; 4]);
        bytes.extend((body.len() as u64).to_be_bytes());
    } else {
        bytes.extend((body.len() as u32).to_be_bytes());
    }
    bytes.extend(body);
    bytes.resize(bytes.len().next_multiple_of(if wide { 8 } else { 4 }), 0);
    bytes
}

fn maya_binary(wide: bool) -> Vec<u8> {
    let group = if wide { b"FOR8" } else { b"FOR4" };
    let fields = [
        chunk(b"VERS", b"2024\0", wide),
        chunk(b"LUNI", b"cm\0", wide),
        chunk(b"FINF", b"product\0Maya 2024\0", wide),
    ];
    let head = chunk(group, &[b"HEAD", &*fields.concat()].concat(), wide);
    let file = chunk(b"FREF", b"parts/bolt.mb\0boltRN\0", wide);
    let node = |kind: &[u8]| {
        chunk(
            group,
            &[kind, &chunk(b"CREA", b"\0a\0", wide)].concat(),
            wide,
        )
    };
    let inert = chunk(b"DATA", b"SCRP", wide);
    let nodes = [
        node(b"XFRM"),
        node(b"XFRM"),
        node(b"DMSH"),
        node(b"SCRP"),
        node(b"SCRP"),
        inert,
    ]
    .concat();
    chunk(group, &[b"Maya", &*head, &*file, &*nodes].concat(), wide)
}

#[test]
fn maya_binary_reads_the_header_group_in_both_widths() {
    for wide in [false, true] {
        let report = json(&inspect_among(
            "a/car.mb",
            &maya_binary(wide),
            &["a/parts/bolt.mb"],
        ));
        assert_eq!(report["confidence"], "confirmed", "{report}");
        assert_eq!(report["status"], "partial");
        assert_eq!(report["format_version"], "2024");
        assert_eq!(report["units"]["length"], "cm");
        assert_eq!(report["metadata"]["file_info"]["product"], "Maya 2024");
        assert_eq!(report["metadata"]["node_types"]["XFRM"], 2);
        assert_eq!(report["metadata"]["node_types"]["SCRP"], 2);
        assert_eq!(report["metadata"]["script_nodes"], 2);
        assert!(report["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|warning| { warning["code"] == "inert_script" }));
        assert_eq!(report["references"][0]["path"], "a/parts/bolt.mb");
        assert_eq!(report["metadata"]["connections"], serde_json::Value::Null);
    }
    let bytes = maya_binary(true);
    let cut = inspect("car.mb", &bytes[..bytes.len() - 8]);
    assert_eq!(cut.confidence, Confidence::Candidate);
    assert_eq!(cut.status, Status::Invalid);
    assert_unknown("car.mb", b"FOR4\0\0\0\x08AIFFCOMM");
}

#[test]
#[ignore = "requires the external TALOS_MAYA_BINARY_SAMPLE fixture"]
fn real_maya_binary_counts_script_groups() {
    let path = std::env::var_os("TALOS_MAYA_BINARY_SAMPLE").unwrap();
    let bytes = std::fs::read(path).unwrap();
    let report = inspect("rig.layout.mb", &bytes);
    assert_eq!(report.confidence, Confidence::Confirmed);
    assert!(warns(&report, WarningCode::InertScript));
    let Metadata::Maya(scene) = report.metadata else {
        panic!("Maya metadata is missing");
    };
    assert_eq!(scene.node_types["SCRP"], 2);
    assert_eq!(scene.script_nodes, 2);
}
