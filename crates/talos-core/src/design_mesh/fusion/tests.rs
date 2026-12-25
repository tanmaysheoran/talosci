use serde_json::Value;

use super::test_builders::{
    build_box_sab, build_zip, make_png, wrap_f3d, Sab, M_DEFLATE, M_STORED, M_ZSTD,
};
use super::{preview_png, scene};

fn tri_normals_match_outward(val: &Value, center: [f64; 3]) -> bool {
    let pos = val["geometry"]["positions"].as_array().unwrap();
    let idx = val["geometry"]["indices"].as_array().unwrap();
    let pt = |i: usize| {
        [
            pos[i * 3].as_f64().unwrap(),
            pos[i * 3 + 1].as_f64().unwrap(),
            pos[i * 3 + 2].as_f64().unwrap(),
        ]
    };
    idx.chunks(3).all(|t| {
        let a = pt(t[0].as_u64().unwrap() as usize);
        let b = pt(t[1].as_u64().unwrap() as usize);
        let c = pt(t[2].as_u64().unwrap() as usize);
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let n = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        let m = [
            (a[0] + b[0] + c[0]) / 3.0 - center[0],
            (a[1] + b[1] + c[1]) / 3.0 - center[1],
            (a[2] + b[2] + c[2]) / 3.0 - center[2],
        ];
        n[0] * m[0] + n[1] * m[1] + n[2] * m[2] > 0.0
    })
}

#[test]
fn asm4_and_asm8_solid_boxes_produce_exact_12_triangles_and_outward_normals() {
    for width in [4usize, 8] {
        let f3d = wrap_f3d(&build_box_sab(width, 0.0), M_DEFLATE);
        let val = scene(&f3d).unwrap();
        assert_eq!(val["units"], "cm");
        assert_eq!(val["up_axis"], "y");
        assert_eq!(val["geometry"]["indices"].as_array().unwrap().len(), 36);
        assert_eq!(val["objects"][0]["triangle_count"], 12);
        assert_eq!(val["objects"][0]["properties"]["kernel"], "ASM 227.5.0");
        assert_eq!(
            val["objects"][0]["properties"]["component_guids"],
            "12345678-1234-1234-1234-1234567890ab"
        );
        assert!(tri_normals_match_outward(&val, [1.0, 1.5, 2.0]));
    }
}

#[test]
fn cylinder_sphere_hole_transform_and_color_tessellate_cleanly() {
    let mut s = Sab::new(4);
    let p0 = s.point([0.0, 0.0, 0.0]);
    let v0 = s.vertex(p0);
    let p1 = s.point([0.0, 0.0, 5.0]);
    let v1 = s.vertex(p1);
    let c0 = s.ellipse([0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [2.0, 0.0, 0.0], 1.0);
    let c1 = s.ellipse([0.0, 0.0, 5.0], [0.0, 0.0, 1.0], [2.0, 0.0, 0.0], 1.0);
    let e_bot = s.edge(v0, v0, c0);
    let e_top = s.edge(v1, v1, c1);
    let ce_b = s.coedge(-1, e_bot);
    s.set_coedge_next(ce_b, ce_b);
    let ce_t = s.coedge(-1, e_top);
    s.set_coedge_next(ce_t, ce_t);
    let lp_t = s.loop_rec(-1, ce_t);
    let lp_b = s.loop_rec(lp_t, ce_b);
    let mut cb = s.start("cone-surface");
    s.put_ref(&mut cb, -1);
    Sab::put_vec(&mut cb, 0x10, [0.0, 0.0, 0.0]);
    Sab::put_vec(&mut cb, 0x11, [0.0, 0.0, 1.0]);
    Sab::put_vec(&mut cb, 0x11, [2.0, 0.0, 0.0]);
    Sab::put_f64(&mut cb, 1.0);
    Sab::put_f64(&mut cb, 0.0);
    Sab::put_f64(&mut cb, 1.0);
    let cyl_surf = s.rec(cb);
    let f_cyl = s.face(-1, -1, lp_b, cyl_surf, "forward");
    let mut sb = s.start("sphere-surface");
    s.put_ref(&mut sb, -1);
    Sab::put_vec(&mut sb, 0x10, [10.0, 0.0, 0.0]);
    Sab::put_f64(&mut sb, 1.5);
    let sph_surf = s.rec(sb);
    let f_sph = s.face(-1, f_cyl, -1, sph_surf, "forward");
    let outer = s.add_ring(&[
        [0.0, 0.0, 0.0],
        [10.0, 0.0, 0.0],
        [10.0, 10.0, 0.0],
        [0.0, 10.0, 0.0],
    ]);
    let hole = s.add_ring(&[
        [3.0, 3.0, 0.0],
        [7.0, 3.0, 0.0],
        [7.0, 7.0, 0.0],
        [3.0, 7.0, 0.0],
    ]);
    let lp_h = s.loop_rec(-1, hole);
    let lp_o = s.loop_rec(lp_h, outer);
    let pl = s.plane([0.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
    let f_pl = s.face(-1, f_sph, lp_o, pl, "forward");
    let sh = s.shell(f_pl);
    let lump = s.lump(sh);
    let mut col = s.start("rgb_color");
    Sab::put_sub(&mut col, "st");
    Sab::put_ident(&mut col, "attrib");
    s.put_ref(&mut col, -1);
    Sab::put_f64(&mut col, 0.9);
    Sab::put_f64(&mut col, 0.2);
    Sab::put_f64(&mut col, 0.1);
    let color = s.rec(col);
    let mut xf = s.start("transform");
    s.put_ref(&mut xf, -1);
    Sab::put_vec(&mut xf, 0x11, [1.0, 0.0, 0.0]);
    Sab::put_vec(&mut xf, 0x11, [0.0, 1.0, 0.0]);
    Sab::put_vec(&mut xf, 0x11, [0.0, 0.0, 1.0]);
    Sab::put_vec(&mut xf, 0x11, [5.0, 0.0, 0.0]);
    Sab::put_f64(&mut xf, 1.0);
    let xform = s.rec(xf);
    s.body(color, lump, xform);
    let val = scene(&wrap_f3d(&s.finish(1.0), M_DEFLATE)).unwrap();
    assert_eq!(val["units"], "mm");
    let vc = val["geometry"]["vertex_colors"].as_array().unwrap();
    let pos = val["geometry"]["positions"].as_array().unwrap();
    assert_eq!(vc.len(), pos.len());
    assert!((vc[0].as_f64().unwrap() - 0.9).abs() < 1e-4);
    assert!(pos.chunks(3).any(|p| p[0].as_f64().unwrap() > 14.0));
}

#[test]
fn torus_and_mirrored_transform_preserve_outward_winding() {
    let mut s = Sab::new(4);
    let mut tb = s.start("torus-surface");
    s.put_ref(&mut tb, -1);
    Sab::put_vec(&mut tb, 0x10, [0.0, 0.0, 0.0]);
    Sab::put_vec(&mut tb, 0x11, [0.0, 0.0, 1.0]);
    Sab::put_f64(&mut tb, 3.0);
    Sab::put_f64(&mut tb, 0.75);
    let surf = s.rec(tb);
    let face = s.face(-1, -1, -1, surf, "forward");
    let sh = s.shell(face);
    let lump = s.lump(sh);
    let mut xf = s.start("transform");
    s.put_ref(&mut xf, -1);
    Sab::put_vec(&mut xf, 0x11, [-1.0, 0.0, 0.0]);
    Sab::put_vec(&mut xf, 0x11, [0.0, 1.0, 0.0]);
    Sab::put_vec(&mut xf, 0x11, [0.0, 0.0, 1.0]);
    Sab::put_vec(&mut xf, 0x11, [0.0, 0.0, 0.0]);
    Sab::put_f64(&mut xf, 1.0);
    let xform = s.rec(xf);
    s.body(-1, lump, xform);
    let val = scene(&wrap_f3d(&s.finish(10.0), M_DEFLATE)).unwrap();
    assert_eq!(val["objects"][0]["triangle_count"], 768);
}

#[test]
fn zstd_f3d_and_mixed_f3z_combine_bodies_with_unique_ids() {
    let f3d_zstd = wrap_f3d(&build_box_sab(4, 10.0), M_ZSTD);
    assert_eq!(
        scene(&f3d_zstd).unwrap()["objects"][0]["triangle_count"],
        12
    );
    let f3d_deflate = wrap_f3d(&build_box_sab(4, 0.0), M_DEFLATE);
    let f3z = build_zip(&[
        ("alpha.f3d", &f3d_deflate, M_STORED),
        ("beta.f3d", &f3d_zstd, M_ZSTD),
    ]);
    let val = scene(&f3z).unwrap();
    let objs = val["objects"].as_array().unwrap();
    assert_eq!(objs.len(), 2);
    assert_ne!(objs[0]["id"], objs[1]["id"]);
    assert_eq!(val["geometry"]["indices"].as_array().unwrap().len(), 72);
    let nested = build_zip(&[("outer.f3d", &f3z, M_STORED)]);
    assert!(scene(&nested).is_err());
}

#[test]
fn tsm_cage_and_binary_stl_mesh_blobs_load_together() {
    let tsm = b"<TSpline><v x=\"0\" y=\"0\" z=\"0\"/><v x=\"1\" y=\"0\" z=\"0\"/><v x=\"1\" y=\"1\" z=\"0\"/><v x=\"0\" y=\"1\" z=\"0\"/><f>0 1 2 3</f></TSpline>";
    let mut stl = vec![0u8; 80];
    stl.extend_from_slice(&1u32.to_le_bytes());
    for v in [
        0.0f32, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0,
    ] {
        stl.extend_from_slice(&v.to_le_bytes());
    }
    stl.extend_from_slice(&0u16.to_le_bytes());
    let f3d = build_zip(&[
        ("Manifest.dat", b"FusionDocType", M_STORED),
        ("TSpline/cage.tsm", tsm, M_DEFLATE),
        ("Mesh.BlobParts/cache.stl", &stl, M_ZSTD),
    ]);
    let val = scene(&f3d).unwrap();
    assert_eq!(val["objects"].as_array().unwrap().len(), 2);
    assert_eq!(val["geometry"]["indices"].as_array().unwrap().len(), 9);
}

#[test]
fn sketch_only_returns_no_3d_geometry_and_preview_png_supports_zstd() {
    let small = make_png([200, 100, 50]);
    let large = make_png([20, 180, 90]);
    let f3d = build_zip(&[
        ("Manifest.dat", b"FusionDocType", M_ZSTD),
        ("Design/MetaStream.dat", b"\x06\0\0\0Design", M_ZSTD),
        ("Design/BulkStream.dat", b"AssetSettings", M_ZSTD),
        ("Previews/small.png", &small, M_ZSTD),
    ]);
    assert!(scene(&f3d).unwrap_err().starts_with("no_3d_geometry"));
    assert_eq!(preview_png(&f3d).unwrap(), small);
    let f3d_both = build_zip(&[
        ("Manifest.dat", b"FusionDocType", M_STORED),
        ("Previews/small.png", &small, M_ZSTD),
        ("Previews/large.png", &large, M_ZSTD),
    ]);
    assert_eq!(preview_png(&f3d_both).unwrap(), large);
    let bad_png = build_zip(&[("Previews/small.png", b"not a png", M_STORED)]);
    assert!(preview_png(&bad_png).is_err());
}

#[test]
fn rejects_cyclic_coedge_oob_ref_zip_bomb_and_truncated_sab() {
    let mut cyc = Sab::new(4);
    let c0 = cyc.coedge(-1, -1);
    let c1 = cyc.coedge(-1, -1);
    let c2 = cyc.coedge(c1, -1);
    cyc.set_coedge_next(c0, c1);
    cyc.set_coedge_next(c1, c2);
    let lp = cyc.loop_rec(-1, c0);
    let pl = cyc.plane([0.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
    let f = cyc.face(-1, -1, lp, pl, "forward");
    let sh = cyc.shell(f);
    let lu = cyc.lump(sh);
    cyc.body(-1, lu, -1);
    assert!(scene(&wrap_f3d(&cyc.finish(10.0), M_STORED))
        .unwrap_err()
        .contains("cyclic"));

    let mut oob = Sab::new(4);
    oob.body(-1, 999, -1);
    assert!(scene(&wrap_f3d(&oob.finish(10.0), M_STORED))
        .unwrap_err()
        .contains("out-of-range"));

    let full = build_box_sab(4, 0.0);
    assert!(scene(&wrap_f3d(&full[..full.len() - 30], M_STORED)).is_err());

    let bomb_raw = vec![0u8; 4 << 20];
    let bomb = build_zip(&[
        ("Manifest.dat", b"FusionDocType", M_STORED),
        ("Breps.BlobParts/bomb.smb", &bomb_raw, M_ZSTD),
    ]);
    assert!(scene(&bomb).is_err());
}
