use std::collections::BTreeMap;
use std::io::Write;

use flate2::write::{DeflateEncoder, ZlibEncoder};
use flate2::Compression;

use crate::formats::container::compression::crc32;

use super::{assembly_references, preview_png, scene};

const END: u32 = 0xffff_fffe;
const NONE: u32 = u32::MAX;
fn le32(b: &mut Vec<u8>, v: &[u32]) {
    b.extend(v.iter().flat_map(|x| x.to_le_bytes()));
}
fn lef32(b: &mut Vec<u8>, v: &[f32]) {
    b.extend(v.iter().flat_map(|x| x.to_le_bytes()));
}
fn wr32(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_le_bytes());
}
fn wr16(b: &mut [u8], o: usize, v: u16) {
    b[o..o + 2].copy_from_slice(&v.to_le_bytes());
}
fn dl_cfb(dl: &[u8]) -> Vec<u8> {
    build_cfb(&[("Header2", b"h"), ("Contents/DisplayLists", dl)])
}
fn mat_x(sx: f64, tx: f64) -> [f64; 16] {
    [
        sx, 0.0, 0.0, tx, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ]
}
fn zlib_pack(raw: &[u8]) -> Vec<u8> {
    let mut e = ZlibEncoder::new(Vec::new(), Compression::fast());
    e.write_all(raw).unwrap();
    e.finish().unwrap()
}
fn idx(s: &serde_json::Value) -> Vec<u64> {
    s["geometry"]["indices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap())
        .collect()
}
pub(super) fn build_cfb(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut nodes: Vec<(String, u8, [u32; 5])> =
        vec![("Root Entry".into(), 5, [NONE, NONE, NONE, END, 0])];
    let mut dirs = BTreeMap::<(usize, String), usize>::new();
    let mut kids = BTreeMap::<usize, Vec<usize>>::new();
    let (mut sectors, mut fat) = (Vec::new(), Vec::new());
    let mut alloc = |data: &[u8]| -> u32 {
        if data.is_empty() {
            return END;
        }
        let (first, n) = (fat.len() as u32, data.len().div_ceil(512));
        for i in 0..n {
            let mut blk = [0u8; 512];
            let s = &data[i * 512..data.len().min((i + 1) * 512)];
            blk[..s.len()].copy_from_slice(s);
            sectors.extend_from_slice(&blk);
            fat.push(if i + 1 == n {
                END
            } else {
                first + i as u32 + 1
            });
        }
        first
    };
    for &(path, data) in files {
        let parts: Vec<&str> = path.split('/').collect();
        let mut p = 0;
        for d in &parts[..parts.len() - 1] {
            p = *dirs.entry((p, (*d).into())).or_insert_with(|| {
                let id = nodes.len();
                nodes.push(((*d).into(), 1, [NONE, NONE, NONE, 0, 0]));
                kids.entry(p).or_default().push(id);
                id
            });
        }
        let (st, id) = (alloc(data), nodes.len());
        nodes.push((
            parts[parts.len() - 1].into(),
            2,
            [NONE, NONE, NONE, st, data.len() as u32],
        ));
        kids.entry(p).or_default().push(id);
    }
    for (p, list) in kids {
        nodes[p].2[2] = list[0] as u32;
        for w in list.windows(2) {
            nodes[w[0]].2[1] = w[1] as u32;
        }
    }
    let (mut dir, mut hdr) = (Vec::new(), [0u8; 512]);
    for (name, kind, [l, r, c, st, sz]) in nodes {
        let mut e = [0u8; 128];
        let u: Vec<u16> = name.encode_utf16().chain([0]).collect();
        for (k, ch) in u.iter().enumerate() {
            wr16(&mut e, k * 2, *ch);
        }
        wr16(&mut e, 64, (u.len() * 2) as u16);
        e[66..68].copy_from_slice(&[kind, 1]);
        for (o, v) in [(68, l), (72, r), (76, c), (116, st), (120, sz)] {
            wr32(&mut e, o, v);
        }
        dir.extend_from_slice(&e);
    }
    let dir_start = alloc(&dir);
    assert!(fat.len() < 128);
    let fat_sec = fat.len() as u32;
    fat.push(0xffff_fffd);
    let mut raw_fat: Vec<u8> = fat.iter().flat_map(|v| v.to_le_bytes()).collect();
    raw_fat.resize(512, 0xff);
    sectors.extend_from_slice(&raw_fat);
    hdr[..8].copy_from_slice(b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1");
    for (o, v) in [(24, 0x3e), (26, 3), (28, 0xfffe), (30, 9), (32, 6)] {
        wr16(&mut hdr, o, v);
    }
    hdr[76..512].fill(0xff);
    for (o, v) in [
        (44, 1),
        (48, dir_start),
        (60, END),
        (68, END),
        (76, fat_sec),
    ] {
        wr32(&mut hdr, o, v);
    }
    [hdr.as_slice(), sectors.as_slice()].concat()
}
pub(super) fn build_blocks(streams: &[(&str, &[u8])], rot: u32) -> Vec<u8> {
    let mut out = Vec::new();
    for &(name, raw) in streams {
        let mut e = DeflateEncoder::new(Vec::new(), Compression::fast());
        e.write_all(raw).unwrap();
        let pk = e.finish().unwrap();
        out.extend_from_slice(&[0, 0, 0, 0, 0x14, 0, 6, 0, 8, 0, 0, 0, 0, 0]);
        le32(
            &mut out,
            &[
                crc32(raw),
                pk.len() as u32,
                raw.len() as u32,
                name.len() as u32,
            ],
        );
        out.extend(name.bytes().map(|b| b.rotate_right(rot)));
        out.extend_from_slice(&pk);
    }
    out
}
fn swdl(
    name: &str,
    mat: Option<[f64; 16]>,
    col: Option<[f32; 3]>,
    v: &[[f32; 3]],
    hn: bool,
    i: &[u32],
    strip: bool,
) -> Vec<u8> {
    let fl = u16::from(hn)
        | (u16::from(col.is_some()) << 1)
        | (u16::from(mat.is_some()) << 2)
        | (u16::from(strip) << 4);
    let mut b = b"SWDL".to_vec();
    for x in [1u16, fl, name.len() as u16] {
        b.extend_from_slice(&x.to_le_bytes());
    }
    b.extend_from_slice(name.as_bytes());
    if let Some(m) = mat {
        b.extend(m.iter().flat_map(|c| c.to_le_bytes()));
    }
    if let Some(c) = col {
        lef32(&mut b, &c);
    }
    le32(&mut b, &[v.len() as u32]);
    for p in v {
        lef32(&mut b, p);
        if hn {
            lef32(&mut b, &[0.0, 0.0, 1.0]);
        }
    }
    le32(&mut b, &[i.len() as u32]);
    le32(&mut b, i);
    b
}
#[test]
fn ole_sldprt_zlib_display_list_and_custom_props() {
    let v = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
    let dl = swdl(
        "Bracket",
        None,
        Some([0.2, 0.5, 0.8]),
        &v,
        true,
        &[0, 1, 2],
        false,
    );
    let xml = br#"<Properties><property name="Material"><vt:lpwstr>6061 Aluminum</vt:lpwstr></property><property name="PartNo"><vt:lpwstr>BRK-42</vt:lpwstr></property></Properties>"#;
    let cfb = build_cfb(&[
        ("ISolidWorksInformation.xml", b"<sw/>"),
        ("Contents/DisplayLists__Zip", &zlib_pack(&dl)),
        ("docProps/custom.xml", xml),
    ]);
    let s = scene(&cfb).unwrap();
    assert_eq!(s["provenance"], "SOLIDWORKS cached display tessellation");
    assert_eq!(
        (s["units"].as_str(), s["up_axis"].as_str()),
        (Some("m"), Some("y"))
    );
    assert_eq!(s["objects"][0]["name"], "Bracket");
    assert_eq!(s["objects"][0]["material"], "6061 Aluminum");
    assert_eq!(s["objects"][0]["properties"]["PartNo"], "BRK-42");
    assert_eq!(idx(&s), vec![0, 1, 2]);
    assert_eq!(s["geometry"]["vertex_colors"].as_array().unwrap().len(), 9);
}
#[test]
fn block_container_triangle_strip_alternates_winding() {
    let v = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [1.0, 1.0, 0.0],
    ];
    let dl = swdl("StripPlate", None, None, &v, false, &[0, 1, 2, 3], true);
    let s = scene(&build_blocks(
        &[("_MO_VERSION_2024", b"v"), ("Contents/DisplayLists", &dl)],
        3,
    ))
    .unwrap();
    assert_eq!(idx(&s), vec![0, 1, 2, 2, 1, 3]);
    assert_eq!(
        s["objects"][0]["properties"]["container"],
        "block_container"
    );
}
#[test]
fn sldasm_transformed_occurrences_flip_mirrored_winding() {
    let v = [[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
    let tri = |n, m| swdl(n, Some(m), None, &v, false, &[0, 1, 2], false);
    let mut dl = tri("L", mat_x(1.0, 0.0));
    dl.extend(tri("R", mat_x(-1.0, 2.0)));
    let s = scene(&dl_cfb(&dl)).unwrap();
    assert_eq!(idx(&s), vec![0, 1, 2, 3, 5, 4]);
    assert_eq!(s["objects"][1]["properties"]["mirrored_transform"], true);
}
#[test]
fn parasolid_xt_cube_faces_fallback() {
    let xt = concat!(
        "**PARASOLID !\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~\n**END_OF_HEADER**\n1 9\n2 10\n3 11\n",
        "10 29 0 0 0\n11 29 1 0 0\n12 29 1 1 0\n13 29 0 1 0\n14 29 0 0 1\n15 29 1 0 1\n16 29 1 1 1\n17 29 0 1 1\n",
        "20 16 10\n21 16 11\n22 16 12\n23 16 13\n24 16 14\n25 16 15\n26 16 16\n27 16 17\n",
        "30 14 20 21\n31 14 21 22\n32 14 22 23\n33 14 23 20\n34 14 24 25\n35 14 25 26\n36 14 26 27\n37 14 27 24\n38 14 20 24\n39 14 21 25\n",
        "40 15 30 41 1\n41 15 31 42 1\n42 15 32 43 1\n43 15 33 40 1\n44 15 34 45 1\n45 15 35 46 1\n46 15 36 47 1\n47 15 37 44 1\n48 15 30 49 1\n49 15 39 50 1\n50 15 34 51 0\n51 15 38 48 0\n",
        "60 13 40\n61 13 44\n62 13 48\n70 50\n80 12 60 70 1\n81 12 61 70 1\n82 12 62 70 1\n**END_OF_TRANSMIT**\n",
    );
    let s = scene(&build_cfb(&[
        ("SwDocContentMgr", b"ok"),
        ("Contents/Partition", xt.as_bytes()),
    ]))
    .unwrap();
    assert_eq!(s["provenance"], "SOLIDWORKS Parasolid XT geometry");
    assert_eq!(s["objects"][0]["triangle_count"], 6);
    assert_eq!(s["objects"][0]["properties"]["body_count"], 1);
}
#[test]
fn slddrw_no_3d_and_preview_png_and_dib_conversion() {
    let idat = zlib_pack(&[0, 255, 0, 0, 0, 255, 0, 0, 0, 0, 255, 255, 0, 0]);
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    for (k, d) in [
        (b"IHDR", &[0, 0, 0, 2, 0, 0, 0, 2, 8, 2, 0, 0, 0][..]),
        (b"IDAT", &idat),
        (b"IEND", &[]),
    ] {
        png.extend_from_slice(&(d.len() as u32).to_be_bytes());
        let st = png.len();
        png.extend_from_slice(k);
        png.extend_from_slice(d);
        png.extend_from_slice(&crc32(&png[st..]).to_be_bytes());
    }
    let drw = build_cfb(&[("swXmlContents", b"<drw/>"), ("PreviewPNG", &png)]);
    assert!(
        scene(&drw).unwrap_err().starts_with("no_3d_geometry") && preview_png(&drw).unwrap() == png
    );
    let mut dib = vec![0u8; 56];
    for (o, v) in [(0, 40u32), (4, 2), (8, 2)] {
        wr32(&mut dib, o, v);
    }
    dib[12..16].copy_from_slice(&[1, 0, 24, 0]);
    dib[40..46].copy_from_slice(&[0, 0, 255, 0, 255, 0]);
    let out = preview_png(&build_cfb(&[
        ("swXmlContents", b"<drw/>"),
        ("Preview", &dib),
    ]))
    .unwrap();
    assert!(
        out.starts_with(b"\x89PNG\r\n\x1a\n") && out.ends_with(b"\0\0\0\0IEND\xae\x42\x60\x82")
    );
}
#[test]
fn assembly_references_filter_unsafe_paths() {
    let mut hdr = b"sub/bolt.sldprt\0../escape.sldprt\0C:\\Parts\\bracket.SLDPRT\0/root/a.sldprt\0SUB/BOLT.SLDPRT\0\0".to_vec();
    for s in ["gear_box.sldasm\0", "D:\\bad.sldprt\0"] {
        hdr.extend(s.encode_utf16().flat_map(u16::to_le_bytes));
    }
    assert_eq!(
        assembly_references(&build_cfb(&[("Header2", &hdr)])).unwrap(),
        vec![
            "sub/bolt.sldprt",
            "escape.sldprt",
            "bracket.SLDPRT",
            "a.sldprt",
            "gear_box.sldasm",
            "bad.sldprt"
        ]
    );
}
#[test]
fn geometric_scanner_accepts_valid_and_rejects_noise_ascii_and_non_sw() {
    let mut good = Vec::new();
    le32(&mut good, &[3]);
    lef32(&mut good, &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
    le32(&mut good, &[3, 0, 1, 2]);
    assert_eq!(idx(&scene(&dl_cfb(&good)).unwrap()), vec![0, 1, 2]);
    let noise: Vec<u8> = (0u32..256)
        .flat_map(|i| i.wrapping_mul(2_654_435_761).to_le_bytes())
        .collect();
    assert!(scene(&dl_cfb(&noise))
        .unwrap_err()
        .starts_with("no_3d_geometry"));
    let mut fake = [4u32.to_le_bytes().as_slice(), &[b'A'; 48]].concat();
    le32(&mut fake, &[3, 0, 1, 2]);
    assert!(scene(&dl_cfb(&fake))
        .unwrap_err()
        .starts_with("no_3d_geometry"));
    let non_sw = build_cfb(&[("WordDocument", b"not solidworks")]);
    assert!(scene(&non_sw).is_err() && assembly_references(&non_sw).is_err());
}
