use super::scene;

#[path = "tests/extended.rs"]
mod extended;

fn chunk(tag: &[u8; 4], payload: &[u8], wide: bool) -> Vec<u8> {
    let mut out = Vec::from(&tag[..]);
    if wide {
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&(payload.len() as u64).to_be_bytes());
    } else {
        out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    }
    out.extend_from_slice(payload);
    let unit = if wide { 8 } else { 4 };
    out.resize(out.len().next_multiple_of(unit), 0);
    out
}

fn group(kind: &[u8; 4], kids: &[Vec<u8>], wide: bool) -> Vec<u8> {
    let mut body = Vec::from(&kind[..]);
    kids.iter().for_each(|c| body.extend_from_slice(c));
    chunk(if wide { b"FOR8" } else { b"FOR4" }, &body, wide)
}

fn attr(tag: &[u8; 4], name: &str, data: &[u8], wide: bool) -> Vec<u8> {
    let mut p = Vec::from(name.as_bytes());
    p.extend_from_slice(&[0, 0]);
    p.extend_from_slice(data);
    chunk(tag, &p, wide)
}

fn d3(name: &str, v: [f64; 3], w: bool) -> Vec<u8> {
    let data: Vec<u8> = v.iter().flat_map(|c| c.to_be_bytes()).collect();
    attr(b"DBL3", name, &data, w)
}

fn pair_chunk(tag: &[u8; 4], a: &str, b: Option<&str>, w: bool) -> Vec<u8> {
    let mut p = vec![0u8];
    p.extend_from_slice(a.as_bytes());
    p.push(0);
    if let Some(s) = b {
        p.extend_from_slice(s.as_bytes());
        p.push(0);
    }
    chunk(tag, &p, w)
}

fn crea(n: &str, p: Option<&str>, w: bool) -> Vec<u8> {
    pair_chunk(b"CREA", n, p, w)
}
fn cons(s: &str, d: &str, w: bool) -> Vec<u8> {
    pair_chunk(b"CONS", s, Some(d), w)
}

fn head(ver: &str, unit: &str, ang: &str, w: bool) -> Vec<u8> {
    let kids = [
        chunk(b"VERS", ver.as_bytes(), w),
        chunk(b"LUNI", unit.as_bytes(), w),
        chunk(b"AUNI", ang.as_bytes(), w),
        chunk(b"FINF", b"author\0talos\0", w),
    ];
    group(b"HEAD", &kids, w)
}

fn f32s(pts: &[[f32; 3]]) -> Vec<u8> {
    pts.iter().flatten().flat_map(|c| c.to_be_bytes()).collect()
}

fn f64_r(s: u32, e: u32, pts: &[[f64; 3]]) -> Vec<u8> {
    let mut out = Vec::from(s.to_be_bytes());
    out.extend_from_slice(&e.to_be_bytes());
    out.extend(pts.iter().flatten().flat_map(|c| c.to_be_bytes()));
    out
}

fn edges3(es: &[[i32; 2]]) -> Vec<u8> {
    es.iter()
        .flat_map(|&[a, b]| [a, b, 0])
        .flat_map(i32::to_be_bytes)
        .collect()
}

fn tface(loops: &[&[i32]]) -> Vec<u8> {
    let mut out = Vec::new();
    for l in loops {
        out.push(b'f');
        out.extend_from_slice(&(l.len() as u32).to_be_bytes());
        out.extend(l.iter().flat_map(|e| e.to_be_bytes()));
    }
    out.extend_from_slice(b"mu\0\0\0\0\0\0\0\x01\0\0\0\0");
    out
}

fn pface(loops: &[&[u32]]) -> Vec<u8> {
    let mut out = Vec::new();
    for l in loops {
        out.extend_from_slice(&(l.len() as u32).to_be_bytes());
        out.extend(l.iter().flat_map(|v| v.to_be_bytes()));
    }
    out
}

fn hierarchy_scene(w: bool) -> Vec<u8> {
    let vs = [
        [0.0f32, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [2.0, 2.0, 0.0],
        [0.0, 2.0, 0.0],
        [1.0, 1.0, 0.0],
        [3.0, 1.0, 0.0],
    ];
    let es = [
        [0, 1],
        [1, 2],
        [2, 3],
        [3, 0],
        [0, 2],
        [2, 4],
        [4, 3],
        [1, 5],
        [5, 2],
    ];
    let fs = tface(&[&[0, 1, 2, 3], &[0, 7, 8, !4i32], &[0, 1, 5, 6, 3]]);
    let p = group(
        b"XFRM",
        &[crea("root", None, w), d3("t", [10.0, 0.0, 0.0], w)],
        w,
    );
    let c_kids = [
        crea("child", Some("root"), w),
        d3("r", [0.0, 90.0, 0.0], w),
        d3("s", [-1.0, 1.0, 1.0], w),
    ];
    let m_kids = [
        crea("shape", Some("|root|child"), w),
        chunk(b"VTBF", &f32s(&vs), w),
        chunk(b"EDGE", &edges3(&es), w),
        chunk(b"FACE", &fs, w),
    ];
    let kids = [
        head("2024", "m", "deg", w),
        p,
        group(b"XFRM", &c_kids, w),
        group(b"DMSH", &m_kids, w),
    ];
    group(b"Maya", &kids, w)
}

#[test]
fn for4_and_for8_transform_hierarchy_and_reflection_flip() {
    let s4 = scene(&hierarchy_scene(false)).unwrap();
    let s8 = scene(&hierarchy_scene(true)).unwrap();
    assert_eq!(s4, s8);
    assert_eq!((&s4["units"], &s4["up_axis"]), (&"m".into(), &"y".into()));
    let obj = &s4["objects"][0];
    assert_eq!(obj["triangle_count"], 7);
    assert_eq!(obj["properties"]["dag_path"], "|root|child|shape");
    assert_eq!(obj["properties"]["maya_version"], "2024");
    assert_eq!(obj["properties"]["source_vertices"], 6);
    assert_eq!(obj["properties"]["source_faces"], 3);
    let pos = s4["geometry"]["positions"].as_array().unwrap();
    let idx = s4["geometry"]["indices"].as_array().unwrap();
    let pt = |i: usize| {
        let v = idx[i].as_u64().unwrap() as usize * 3;
        let get = |o: usize| pos[v + o].as_f64().unwrap();
        [get(0), get(1), get(2)]
    };
    let (a, b, c) = (pt(0), pt(1), pt(2));
    let (u, v) = (
        [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
        [c[0] - a[0], c[1] - a[1], c[2] - a[2]],
    );
    assert!(u[1] * v[2] - u[2] * v[1] > 0.0);
    assert!((a[0] - 10.0).abs() < 1e-5);
}

#[test]
fn poly_direct_vertex_indexed_and_tweaks() {
    for w in [false, true] {
        let pts = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ];
        let kids = [
            crea("polyMesh", None, w),
            chunk(b"VTBF", &f64_r(0, 3, &pts), w),
            chunk(b"PNTS", &f64_r(0, 0, &[[0.0, 0.0, 0.5]]), w),
            chunk(b"POLY", &pface(&[&[0, 1, 2, 3]]), w),
        ];
        let val = scene(&group(
            b"Maya",
            &[head("2025", "cm", "deg", w), group(b"DMSH", &kids, w)],
            w,
        ))
        .unwrap();
        assert_eq!(val["objects"][0]["triangle_count"], 2);
        let pos = val["geometry"]["positions"].as_array().unwrap();
        let ok = pos.chunks_exact(3).any(|p| {
            let v: Vec<_> = p.iter().map(|c| c.as_f64().unwrap()).collect();
            v[0].abs() < 1e-6 && v[1].abs() < 1e-6 && (v[2] - 0.5).abs() < 1e-6
        });
        assert!(ok);
    }
}

#[test]
fn cmp_chunks_edge_pairs_and_radian_pivot_transform() {
    let vs = [[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0]];
    let pairs: Vec<u8> = [0i32, 1, 1, 2, 2, 0]
        .iter()
        .flat_map(|v| v.to_be_bytes())
        .collect();
    let mut vt = b"FLT3".to_vec();
    vt.extend(f32s(&vs));
    let xf = [
        crea("piv", None, false),
        d3("rp", [1.0, 0.0, 0.0], false),
        d3("r", [0.0, 0.0, std::f64::consts::FRAC_PI_2], false),
    ];
    let ms = [
        crea("cmpMesh", Some("piv"), false),
        attr(b"CMP#", "vt", &vt, false),
        attr(b"CMP#", "ed", &pairs, false),
        attr(b"CMP#", "fc", &pface(&[&[0, 1, 2]]), false),
    ];
    let root = [
        head("2024", "cm", "rad", false),
        group(b"XFRM", &xf, false),
        group(b"DMSH", &ms, false),
    ];
    let val = scene(&group(b"Maya", &root, false)).unwrap();
    let pos = val["geometry"]["positions"].as_array().unwrap();
    assert!((pos[0].as_f64().unwrap() - 1.0).abs() < 1e-5);
    assert!((pos[1].as_f64().unwrap() + 1.0).abs() < 1e-5);
}

#[test]
fn rejects_malformed_truncated_oob_and_cyclic_inputs() {
    let f = false;
    let tri = f32s(&[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]);
    assert!(scene(b"NOTMAYA").is_err());
    assert!(scene(&group(b"NOPE", &[], f)).is_err());
    assert!(scene(&group(b"Maya", &[], f)).is_err());
    let empty = group(b"Maya", &[head("2024", "cm", "deg", f)], f);
    assert!(scene(&empty).is_err());
    assert!(scene(&empty[..empty.len() - 4]).is_err());
    let mut bad8 = group(b"Maya", &[head("2024", "cm", "deg", true)], true);
    bad8[8..16].copy_from_slice(&u64::MAX.to_be_bytes());
    assert!(scene(&bad8).is_err());
    let ov = [
        crea("ov", None, f),
        chunk(b"VTBF", &tri, f),
        chunk(b"POLY", &pface(&[&[0, 1, 9]]), f),
    ];
    assert!(scene(&group(
        b"Maya",
        &[head("2024", "cm", "deg", f), group(b"DMSH", &ov, f)],
        f
    ))
    .is_err());
    let oe = [
        crea("oe", None, f),
        chunk(b"VTBF", &tri, f),
        chunk(b"EDGE", &edges3(&[[0, 1], [1, 2]]), f),
        chunk(b"FACE", &tface(&[&[0, 1, 5]]), f),
    ];
    assert!(scene(&group(
        b"Maya",
        &[head("2024", "cm", "deg", f), group(b"DMSH", &oe, f)],
        f
    ))
    .is_err());
    let (a, b) = (
        group(b"XFRM", &[crea("a", Some("b"), f)], f),
        group(b"XFRM", &[crea("b", Some("a"), f)], f),
    );
    let error = scene(&group(b"Maya", &[head("2024", "cm", "deg", f), a, b], f))
        .unwrap_err()
        .to_string();
    assert!(error.contains("cyclic parent hierarchy"), "{error}");
}

#[test]
fn dag_parent_depth_is_bounded() {
    let mut children = vec![head("2024", "cm", "deg", false)];
    for index in 0..=super::MAX_DAG_DEPTH {
        let name = format!("dag{index}");
        let parent = index.checked_sub(1).map(|parent| format!("dag{parent}"));
        children.push(group(
            b"XFRM",
            &[crea(&name, parent.as_deref(), false)],
            false,
        ));
    }
    let error = scene(&group(b"Maya", &children, false))
        .unwrap_err()
        .to_string();
    assert!(error.contains("Maya DAG parent depth exceeded"), "{error}");
}
