use talos_core::formats::{Confidence, Metadata, Status, WarningCode};

use super::support::{assert_unknown, inspect, json, warns};

#[derive(Clone)]
enum Node {
    Group(Vec<(&'static str, Node)>, Vec<(&'static str, i32)>),
    Text(&'static str),
    External,
}

fn group(children: Vec<(&'static str, Node)>) -> Node {
    Node::Group(children, Vec::new())
}

fn le(value: usize) -> [u8; 8] {
    (value as u64).to_le_bytes()
}

fn text_type(size: usize) -> Vec<u8> {
    [&[0x13, 0, 0, 0][..], &(size as u32).to_le_bytes()].concat()
}

fn attribute(name: &str, value: i32) -> Vec<u8> {
    let integer = [0x10, 8, 0, 0, 4, 0, 0, 0, 0, 0, 32, 0];
    typed_attribute(name, &integer, &value.to_le_bytes())
}

fn typed_attribute(name: &str, datatype: &[u8], value: &[u8]) -> Vec<u8> {
    let mut body = vec![1, 0];
    let padded = (name.len() + 1).next_multiple_of(8);
    for size in [name.len() + 1, datatype.len(), 16] {
        body.extend((size as u16).to_le_bytes());
    }
    let mut label = name.as_bytes().to_vec();
    label.resize(padded, 0);
    body.extend(label);
    body.extend(datatype);
    body.resize(body.len().next_multiple_of(8), 0);
    body.extend([1, 1, 0, 0, 0, 0, 0, 0]);
    body.extend(le(1));
    body.extend(value);
    body
}

struct Builder {
    bytes: Vec<u8>,
    legacy: bool,
}

impl Builder {
    fn append(&mut self, block: &[u8]) -> usize {
        self.bytes.resize(self.bytes.len().next_multiple_of(8), 0);
        let address = self.bytes.len();
        self.bytes.extend(block);
        address
    }

    fn header(&mut self, messages: &[(u8, Vec<u8>)]) -> usize {
        let mut body = Vec::new();
        for (kind, data) in messages {
            if self.legacy {
                let size = data.len().next_multiple_of(8);
                body.extend([*kind, 0]);
                body.extend((size as u16).to_le_bytes());
                body.extend([0; 4]);
                body.extend(data);
                body.resize(body.len().next_multiple_of(8), 0);
            } else {
                body.push(*kind);
                body.extend((data.len() as u16).to_le_bytes());
                body.push(0);
                body.extend(data);
            }
        }
        let size = (body.len() as u32).to_le_bytes();
        let mut block = if self.legacy {
            let count = (messages.len() as u16).to_le_bytes();
            let mut block = vec![1, 0, count[0], count[1], 1, 0, 0, 0];
            block.extend(size);
            block.extend([0; 4]);
            block
        } else {
            [&b"OHDR\x02\x02"[..], &size].concat()
        };
        block.extend(body);
        block.extend([0; 4]);
        self.append(&block)
    }

    fn node(&mut self, node: &Node) -> usize {
        let mut messages = Vec::new();
        match node {
            Node::Text(text) => {
                let address = self.append(text.as_bytes());
                let mut layout = vec![3, 1];
                layout.extend(le(address));
                layout.extend(le(text.len()));
                let space = [&[1u8, 1, 0, 0, 0, 0, 0, 0][..], &le(1)].concat();
                messages.push((1, space));
                messages.push((3, text_type(text.len())));
                messages.push((8, layout));
            }
            Node::Group(children, attributes) => {
                let mut links = Vec::new();
                for (name, child) in children {
                    let external = matches!(child, Node::External);
                    links.push((*name, (!external).then(|| self.node(child))));
                }
                if self.legacy {
                    messages.push((0x11, self.symbol_table(&links)));
                } else {
                    messages.extend(links.iter().map(|(name, address)| {
                        let kind = if address.is_some() { 0 } else { 64 };
                        let mut link = vec![1, 8, kind, name.len() as u8];
                        link.extend(name.as_bytes());
                        match address {
                            Some(address) => link.extend(le(*address)),
                            None => link.extend(b"\x0a\0\0/etc/x\0a\0"),
                        }
                        (6, link)
                    }));
                }
                if attributes.iter().any(|(name, _)| *name == "dimension") {
                    let unit = typed_attribute("units", &text_type(3), b"in\0");
                    messages.push((0x0c, unit));
                }
                let attributes = attributes.iter();
                messages.extend(attributes.map(|(name, value)| (0x0c, attribute(name, *value))));
            }
            Node::External => unreachable!(),
        }
        self.header(&messages)
    }

    fn symbol_table(&mut self, links: &[(&str, Option<usize>)]) -> Vec<u8> {
        let mut names = vec![0; 8];
        let mut symbols = b"SNOD\x01\0".to_vec();
        symbols.extend((links.len() as u16).to_le_bytes());
        for (name, address) in links {
            symbols.extend(le(names.len()));
            symbols.extend(le(address.unwrap()));
            symbols.extend([0; 24]);
            names.extend(name.as_bytes());
            names.push(0);
        }
        let size = names.len();
        let names = self.append(&names);
        let mut heap = b"HEAP\0\0\0\0".to_vec();
        for value in [size, usize::MAX, names] {
            heap.extend(le(value));
        }
        let heap = self.append(&heap);
        let leaf = self.append(&symbols);
        let mut tree = b"TREE\0\0\x01\0".to_vec();
        for value in [usize::MAX, usize::MAX, 0, leaf, size] {
            tree.extend(le(value));
        }
        let tree = self.append(&tree);
        [le(tree), le(heap)].concat()
    }
}

fn file(root: &Node, legacy: bool) -> Vec<u8> {
    let mut builder = Builder {
        bytes: b"\x89HDF\r\n\x1a\n".to_vec(),
        legacy,
    };
    let undefined = usize::MAX;
    if legacy {
        builder
            .bytes
            .extend([0, 0, 0, 0, 0, 8, 8, 0, 4, 0, 16, 0, 0, 0, 0, 0]);
        for value in [0, undefined, 0, undefined, 0, 0, 0, 0, 0] {
            builder.bytes.extend(le(value));
        }
    } else {
        builder.bytes.extend([2, 8, 8, 0]);
        for value in [0, undefined, 0, 0] {
            builder.bytes.extend(le(value));
        }
        builder.bytes.extend([0; 4]);
    }
    let address = builder.node(root);
    let slot = if legacy { 64 } else { 36 };
    builder.bytes[slot..slot + 8].copy_from_slice(&le(address));
    builder.bytes
}

fn topology(names: &'static str) -> Node {
    group(vec![(
        "zoneTopology",
        group(vec![("name", Node::Text(names))]),
    )])
}

fn meshes() -> Node {
    let mesh = Node::Group(
        vec![
            ("cells", topology("air")),
            ("faces", topology("inlet;wall;")),
        ],
        vec![("dimension", 3), ("cellCount", 12), ("nodeCount", 20)],
    );
    group(vec![("1", mesh)])
}

fn settings() -> Node {
    group(vec![(
        "Rampant Variables",
        Node::Text("(model (energy? #t))"),
    )])
}

fn results() -> Node {
    let cells = group(vec![("SV_P", group(vec![])), ("SV_T", group(vec![]))]);
    let phase = group(vec![("cells", cells)]);
    group(vec![("1", group(vec![("phase-1", phase)]))])
}

#[test]
fn zone_counts_do_not_require_fabricated_zone_names() {
    let zones = |n| {
        group(vec![(
            "zoneTopology",
            Node::Group(vec![], vec![("nZones", n)]),
        )])
    };
    let mesh = group(vec![("cells", zones(6)), ("faces", zones(33))]);
    let root = group(vec![("meshes", group(vec![("1", mesh)]))]);
    let report = inspect("mesh.msh.h5", &file(&root, true));
    let Metadata::FluentHdf5(found) = report.metadata else {
        panic!("expected Fluent topology")
    };
    assert_eq!(found.cell_zones.total, 6);
    assert_eq!(found.face_zones.total, 33);
    assert!(found.cell_zones.items.is_empty());
    assert!(found.face_zones.items.is_empty());
}

#[test]
fn meshing_solver_is_evidence_for_mesh_even_with_settings() {
    let mesh = group(vec![
        ("meshes", meshes()),
        (
            "settings",
            group(vec![("Solver", Node::Text("ANSYS_FLUENT_MESHING"))]),
        ),
    ]);
    let report = inspect("elbow.msh.h5", &file(&mesh, true));
    assert_eq!(
        report.format_id,
        Some("ansys/fluent-mesh-hdf5"),
        "{report:?}"
    );
}

#[test]
fn case_mesh_and_data_are_told_apart_by_their_groups() {
    let case = group(vec![("meshes", meshes()), ("settings", settings())]);
    let mesh = group(vec![("meshes", meshes())]);
    let data = group(vec![("results", results()), ("settings", settings())]);
    for legacy in [true, false] {
        for (name, root, id) in [
            ("a.cas.h5", &case, "ansys/fluent-case-hdf5"),
            ("a.msh.h5", &mesh, "ansys/fluent-mesh-hdf5"),
            ("a.dat.h5", &data, "ansys/fluent-data-hdf5"),
            ("a.h5", &data, "ansys/fluent-data-hdf5"),
        ] {
            let report = inspect(name, &file(root, legacy));
            assert_eq!(report.format_id, Some(id), "{legacy} {report:?}");
            assert_eq!(report.confidence, Confidence::Confirmed);
            assert_eq!(report.status, Status::Partial);
            let Metadata::FluentHdf5(found) = &report.metadata else {
                panic!("{:?}", report.metadata);
            };
            assert_eq!(found.superblock_version, if legacy { 0 } else { 2 });
            if id.contains("data") {
                assert_eq!(report.units.length, None);
                assert_eq!(found.fields.items, ["SV_P", "SV_T"]);
                assert_eq!(found.phases, ["phase-1"]);
            } else {
                assert_eq!(report.units.length.as_deref(), Some("in"));
                assert_eq!(found.face_zones.items, ["inlet", "wall"]);
                assert_eq!(found.cell_zones.items, ["air"]);
                let counts = (found.dimension, found.cell_count, found.face_count);
                assert_eq!(counts, (Some(3), Some(12), None));
            }
        }
    }
}

#[test]
fn a_results_group_alone_is_only_a_candidate() {
    let report = inspect(
        "a.dat.h5",
        &file(&group(vec![("results", results())]), false),
    );
    assert_eq!(report.confidence, Confidence::Candidate);
    let other = group(vec![("results", group(vec![])), ("grid", group(vec![]))]);
    assert_unknown("a.dat.h5", &file(&other, true));
    assert_unknown("a.h5", &file(&other, false));
    assert_unknown("a.cas.h5", b"(0 \"case\")");

    let truncated = b"\x89HDF\r\n\x1a\n\0\0\0\0";
    assert_unknown("a.bin", truncated);
    let report = inspect("a.cas.h5", truncated);
    assert_eq!(report.format_id, None);
    assert_eq!(report.confidence, Confidence::Candidate);
    assert_eq!(report.status, Status::Unavailable);
    assert!(warns(&report, WarningCode::InvalidRecord));
}

#[test]
fn external_links_are_reported_and_never_followed() {
    let root = group(vec![("meshes", meshes()), ("outside", Node::External)]);
    let report = inspect("a.msh.h5", &file(&root, false));
    assert_eq!(report.format_id, Some("ansys/fluent-mesh-hdf5"));
    assert!(warns(&report, WarningCode::BlockedReference));
    assert!(!json(&report).to_string().contains("/etc/x"));
}

#[test]
fn user_blocks_and_damaged_addresses_are_bounded() {
    let root = group(vec![("meshes", meshes()), ("settings", settings())]);
    for legacy in [true, false] {
        let bytes = file(&root, legacy);
        for at in 0..bytes.len() {
            let mut damaged = bytes.clone();
            damaged[at] ^= 0xa5;
            inspect("a.cas.h5", &damaged);
            if at % 5 == 0 {
                inspect("a.cas.h5", &bytes[..at]);
            }
        }
    }
    let mut shifted = vec![0; 512];
    shifted.extend(file(&root, false));
    shifted[512 + 12..512 + 20].copy_from_slice(&le(512));
    let report = inspect("a.cas.h5", &shifted);
    assert_eq!(report.format_id, Some("ansys/fluent-case-hdf5"));
}
