use super::super::MAX_OBJECTS;
use super::scene;
use serde_json::Value;
use std::fmt::Write;

fn nodes_block(header: &str, iw: usize, real_fmt: &str, rw: usize, coords: &[[f64; 3]]) -> String {
    let mut out = format!("{header}\n(3i{iw},{real_fmt})\n");
    for (i, [x, y, z]) in coords.iter().enumerate() {
        writeln!(
            out,
            "{:>iw$}{:>iw$}{:>iw$}{x:>rw$.9E}{y:>rw$.9E}{z:>rw$.9E}",
            i + 1,
            0,
            0
        )
        .unwrap();
    }
    out.push_str("      -1\n");
    out
}

fn nblock6(coords: &[[f64; 3]]) -> String {
    let n = coords.len();
    let header = format!("NBLOCK,6,SOLID,{n},{n}");
    nodes_block(&header, 8, "6e16.9", 16, coords)
}

fn cdb_single(et_name: &str, coords: &[[f64; 3]], nodes: &[u32]) -> String {
    let mut out = format!("/UNITS,SI\nET,1,{et_name}\n");
    out.push_str(&nblock6(coords));
    out.push_str(&eblock_header("EBLOCK,19,SOLID,1,1"));
    out.push_str(&element_row(1, 1, 1, nodes));
    out.push_str("      -1\n");
    out
}
fn eblock_header(header: &str) -> String {
    format!("{header}\n(19i8)\n")
}

fn element_row(mat: u32, et: u32, eid: u32, node_ids: &[u32]) -> String {
    let mut out = String::new();
    for value in [mat, et, 1, 1, 0, 0, 0, 0, node_ids.len() as u32, 0, eid] {
        write!(out, "{value:8}").unwrap();
    }
    let first = node_ids.len().min(8);
    for &node in &node_ids[..first] {
        write!(out, "{node:8}").unwrap();
    }
    out.push('\n');
    for chunk in node_ids[first..].chunks(19) {
        for &node in chunk {
            write!(out, "{node:8}").unwrap();
        }
        out.push('\n');
    }
    out
}

fn positions(doc: &Value) -> Vec<[f64; 3]> {
    doc["geometry"]["positions"]
        .as_array()
        .unwrap()
        .chunks_exact(3)
        .map(|xyz| std::array::from_fn(|i| xyz[i].as_f64().unwrap()))
        .collect()
}

fn indices(doc: &Value) -> Vec<usize> {
    doc["geometry"]["indices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap() as usize)
        .collect()
}

fn has_warning(doc: &Value, needle: &str) -> bool {
    doc["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|w| w.as_str().unwrap().contains(needle))
}

fn triangle_normal(pts: &[[f64; 3]], tri: &[usize]) -> [f64; 3] {
    let [a, b, c] = [pts[tri[0]], pts[tri[1]], pts[tri[2]]];
    let (u, v) = (
        [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
        [c[0] - a[0], c[1] - a[1], c[2] - a[2]],
    );
    [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ]
}

fn assert_outward_closed(doc: &Value, expected_tris: usize) {
    let (pts, ix) = (positions(doc), indices(doc));
    assert_eq!(ix.len(), expected_tris * 3);
    let center: [f64; 3] =
        std::array::from_fn(|axis| pts.iter().map(|p| p[axis]).sum::<f64>() / pts.len() as f64);
    for tri in ix.chunks_exact(3) {
        let (normal, p0) = (triangle_normal(&pts, tri), pts[tri[0]]);
        let dot: f64 = (0..3).map(|i| normal[i] * (p0[i] - center[i])).sum();
        assert!(dot > 0.0, "expected outward normal, got dot={dot}");
    }
}

fn hex_coords() -> [[f64; 3]; 8] {
    [
        [0., 0., 0.],
        [1., 0., 0.],
        [1., 1., 0.],
        [0., 1., 0.],
        [0., 0., 1.],
        [1., 0., 1.],
        [1., 1., 1.],
        [0., 1., 1.],
    ]
}

#[test]
fn degenerate_solid185_prism_pyramid_and_tet() {
    let prism_pts = [
        [0., 0., 0.],
        [1., 0., 0.],
        [0., 1., 0.],
        [0., 0., 1.],
        [1., 0., 1.],
        [0., 1., 1.],
    ];
    let prism = cdb_single("SOLID185", &prism_pts, &[1, 2, 3, 3, 4, 5, 6, 6]);
    assert_outward_closed(&scene(prism.as_bytes()).unwrap(), 8);

    let pyramid_pts = [
        [0., 0., 0.],
        [1., 0., 0.],
        [1., 1., 0.],
        [0., 1., 0.],
        [0.5, 0.5, 1.],
    ];
    let pyramid = cdb_single("SOLID185", &pyramid_pts, &[1, 2, 3, 4, 5, 5, 5, 5]);
    assert_outward_closed(&scene(pyramid.as_bytes()).unwrap(), 6);

    let tet_pts = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
    let tet = cdb_single("SOLID185", &tet_pts, &[1, 2, 3, 3, 4, 4, 4, 4]);
    assert_outward_closed(&scene(tet.as_bytes()).unwrap(), 4);

    let invalid = cdb_single("SOLID185", &hex_coords(), &[1, 1, 3, 4, 5, 6, 7, 8]);
    assert!(scene(invalid.as_bytes())
        .unwrap_err()
        .contains("degenerate"));

    let bad_prism = cdb_single("SOLID185", &hex_coords(), &[1, 2, 3, 3, 5, 6, 7, 8]);
    assert!(scene(bad_prism.as_bytes())
        .unwrap_err()
        .contains("degenerate"));

    let mut prism20_pts = prism_pts.to_vec();
    prism20_pts.resize(20, [0.5, 0.5, 0.5]);
    let prism20 = cdb_single(
        "SOLID186",
        &prism20_pts,
        &[
            1, 2, 3, 3, 4, 5, 6, 6, 7, 8, 3, 9, 10, 11, 6, 12, 13, 14, 15, 15,
        ],
    );
    let doc = scene(prism20.as_bytes()).unwrap();
    assert_outward_closed(&doc, 8);
    assert!(has_warning(&doc, "linearized"));
}

#[test]
fn solid285_and_solid92_tetrahedra() {
    let tet_pts = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
    let linear = cdb_single("SOLID285", &tet_pts, &[1, 2, 3, 4]);
    let doc = scene(linear.as_bytes()).unwrap();
    assert_outward_closed(&doc, 4);
    assert!(!has_warning(&doc, "linearized"));

    let mut quad_pts = tet_pts.to_vec();
    quad_pts.extend([
        [0.5, 0., 0.],
        [0.5, 0.5, 0.],
        [0., 0.5, 0.],
        [0., 0., 0.5],
        [0.5, 0., 0.5],
        [0., 0.5, 0.5],
    ]);
    let quad = cdb_single("SOLID92", &quad_pts, &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
    let doc = scene(quad.as_bytes()).unwrap();
    assert_outward_closed(&doc, 4);
    assert!(has_warning(&doc, "linearized"));
}

#[test]
fn shell_and_plane_elements_preserve_direct_winding() {
    let quad_pts = [[0., 0., 0.], [0., 1., 0.], [1., 1., 0.], [1., 0., 0.]];
    let mut shell181 = String::from("/UNITS,SI\nET,1,SHELL181\n");
    shell181.push_str(&nblock6(&quad_pts));
    shell181.push_str(&eblock_header("EBLOCK,19,SOLID,2,2"));
    shell181.push_str(&element_row(1, 1, 1, &[1, 2, 3, 4]));
    shell181.push_str(&element_row(1, 1, 2, &[1, 2, 3, 3]));
    shell181.push_str("      -1\n");
    let doc = scene(shell181.as_bytes()).unwrap();
    let pts = positions(&doc);
    let ix = indices(&doc);
    assert_eq!(ix.len(), 9);
    assert!(!has_warning(&doc, "linearized"));
    assert!(triangle_normal(&pts, &ix[0..3])[2] < 0.0);
    assert!(triangle_normal(&pts, &ix[3..6])[2] < 0.0);

    let mut q_pts = quad_pts.to_vec();
    q_pts.extend([[0., 0.5, 0.], [0.5, 1., 0.], [1., 0.5, 0.], [0.5, 0., 0.]]);
    let shell281 = cdb_single("SHELL281", &q_pts, &[1, 2, 3, 4, 5, 6, 7, 8]);
    let doc = scene(shell281.as_bytes()).unwrap();
    assert_eq!(indices(&doc).len(), 6);
    assert!(has_warning(&doc, "linearized"));

    let plane182 = cdb_single("PLANE182", &quad_pts, &[1, 2, 3, 4]);
    let doc = scene(plane182.as_bytes()).unwrap();
    assert_eq!(indices(&doc).len(), 6);
    assert!(!has_warning(&doc, "linearized"));
}

#[test]
fn remaining_element_families_parse_expected_triangle_counts() {
    let mut hex20 = hex_coords().to_vec();
    hex20.resize(20, [0.5, 0.5, 0.5]);
    let hex20_ids: [u32; 20] = std::array::from_fn(|i| i as u32 + 1);
    let mut quad8 = vec![[0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.]];
    quad8.resize(8, [0.5, 0.5, 0.]);
    for name in ["SOLID45", "SOLID65", "SOLID70"] {
        assert_outward_closed(
            &scene(cdb_single(name, &hex_coords(), &[1, 2, 3, 4, 5, 6, 7, 8]).as_bytes()).unwrap(),
            12,
        );
    }
    for name in ["SOLID90", "SOLID95"] {
        let doc = scene(cdb_single(name, &hex20, &hex20_ids).as_bytes()).unwrap();
        assert_outward_closed(&doc, 12);
        assert!(has_warning(&doc, "linearized"));
    }
    for name in ["SHELL41", "SHELL63", "PLANE42"] {
        let doc = scene(cdb_single(name, &quad8[..4], &[1, 2, 3, 4]).as_bytes()).unwrap();
        assert_eq!(indices(&doc).len(), 6);
        assert!(!has_warning(&doc, "linearized"));
    }
    for name in ["SHELL93", "PLANE82", "PLANE183"] {
        let doc = scene(cdb_single(name, &quad8, &[1, 2, 3, 4, 5, 6, 7, 8]).as_bytes()).unwrap();
        assert_eq!(indices(&doc).len(), 6);
        assert!(has_warning(&doc, "linearized"));
    }
}

#[test]
fn nblock3_and_eblock19_without_solid_token() {
    let mut input = String::from("/UNITS,MPA\nET,1,SOLID185\n");
    let block = nodes_block("NBLOCK,3", 9, "3e20.13e3", 20, &hex_coords());
    let mut rows: Vec<_> = block.lines().collect();
    rows[2] = "        1        0        0";
    input.push_str(&rows.join("\n"));
    input.push('\n');
    input.push_str(&eblock_header("EBLOCK,19"));
    input.push_str(&element_row(1, 1, 1, &[1, 2, 3, 4, 5, 6, 7, 8]));
    input.push_str("      -1\n");
    let doc = scene(input.as_bytes()).unwrap();
    assert_eq!(doc["units"], "mm");
    assert_outward_closed(&doc, 12);

    let short_line = input.replace("        1        0        0\n", "        1\n");
    assert_outward_closed(&scene(short_line.as_bytes()).unwrap(), 12);

    let bad_nblock = input.replace("(3i9,3e20.13e3)", "(3i9,6e20.13e3)");
    assert!(scene(bad_nblock.as_bytes()).is_err());

    let bad_et = input.replace("ET,1,SOLID185", "ET,1,SHELL185");
    assert!(scene(bad_et.as_bytes()).is_err());
}

#[test]
fn mixed_solid_and_shell_archive_keeps_both() {
    let mut input = String::from("/UNITS,SI\nET,1,SOLID185\nET,2,SHELL181\n");
    input.push_str(&nblock6(&hex_coords()));
    input.push_str(&eblock_header("EBLOCK,19,SOLID,2,2"));
    input.push_str(&element_row(1, 1, 1, &[1, 2, 3, 4, 5, 6, 7, 8]));
    input.push_str(&element_row(2, 2, 2, &[5, 6, 7, 8]));
    input.push_str("      -1\n");
    let doc = scene(input.as_bytes()).unwrap();
    assert_eq!(indices(&doc).len(), 14 * 3);
    assert_eq!(doc["objects"].as_array().unwrap().len(), 2);
}

#[test]
fn large_archive_groups_by_material_and_type() {
    let elem_count = 4_100usize;
    let mut coords = Vec::with_capacity((elem_count + 1) * 2);
    for col in 0..=elem_count {
        coords.push([col as f64, 0.0, 0.0]);
        coords.push([col as f64, 1.0, 0.0]);
    }
    let mut input = String::from("/UNITS,SI\nET,1,SHELL181\nET,2,SHELL181\n");
    input.push_str(&nodes_block("NBLOCK,3", 9, "3e16.9", 16, &coords));
    input.push_str(&eblock_header("EBLOCK,19"));
    for idx in 0..elem_count {
        let (mat, et) = if idx < 2_050 { (1, 1) } else { (2, 2) };
        let a = (idx * 2 + 1) as u32;
        input.push_str(&element_row(mat, et, idx as u32 + 1, &[a, a + 2, a + 1]));
    }
    input.push_str("      -1\nMP,EX,1,2.1E11\nMP,EX,2,7.0E10\n");
    let doc = scene(input.as_bytes()).unwrap();
    let objects = doc["objects"].as_array().unwrap();
    assert_eq!(objects.len(), 2);
    assert!(objects.len() <= MAX_OBJECTS);
    assert_eq!(objects[0]["id"], "material:1:type:1");
    assert_eq!(objects[0]["name"], "SHELL181 mat 1 (type 1)");
    assert_eq!(objects[0]["first_triangle"], 0);
    assert_eq!(objects[0]["triangle_count"], 2_050);
    assert_eq!(objects[0]["properties"]["element_count"], 2_050);
    assert_eq!(objects[0]["properties"]["material_id"], 1);
    assert_eq!(objects[0]["properties"]["type_id"], 1);
    assert_eq!(objects[0]["properties"]["element_kind"], "SHELL181");
    assert_eq!(objects[0]["properties"]["EX"], 2.1e11);
    assert_eq!(objects[1]["id"], "material:2:type:2");
    assert_eq!(objects[1]["first_triangle"], 2_050);
    assert_eq!(objects[1]["triangle_count"], 2_050);
    assert_eq!(objects[1]["properties"]["EX"], 7.0e10);
    assert_eq!(indices(&doc).len(), elem_count * 3);
}
