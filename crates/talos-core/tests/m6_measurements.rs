//! M6 measurement harness (MESH_CODEC_PLAN.md §12) — run in `--release` mode via:
//! `cargo test --release -p talos-core --test m6_measurements -- --ignored --nocapture`

use std::time::Instant;

use rand::seq::SliceRandom;
use rand::SeedableRng;
use rand_chacha::ChaCha8Rng;

use talos_core::cas::{ChunkSink, FsChunkStore, InMemoryChunkStore, LayoutBody};
use talos_core::geom::diff_stl_layouts;
use talos_core::mesh::bits::{byte_shuffle_u32, zigzag_encode_i32};
use talos_core::mesh::canon::canonicalize_and_sort;
use talos_core::mesh::key::ord_bits;
use talos_core::mesh::stl::parse_binary_stl;
use talos_core::mesh::{decode_layout, encode_file, generate_parametric_wing_stl, MeshCodecConfig};
use talos_core::objects::ArtifactKind;

#[test]
#[ignore]
fn m6_measure_corpus_and_design_choices() {
    let cases = [
        ("wing_10k", 90usize, 20usize),
        ("wing_100k", 300usize, 56usize),
        ("wing_300k", 520usize, 96usize),
    ];
    let cfg = MeshCodecConfig::default();

    println!("\n=== TalosCI mesh-cells-v1 M6 Release Measurements ===\n");
    println!(
        "{:<12} {:>8} {:>8} {:>9} {:>9} {:>8} {:>9} {:>9} {:>9} {:>9}",
        "Model",
        "Tris",
        "RawMiB",
        "MeshB/t",
        "RawCB/t",
        "Cells",
        "EncMB/s",
        "DecMB/s",
        "FlapReuse",
        "LocReuse"
    );

    for (name, span_segs, chord_segs) in cases {
        let raw_canon =
            generate_parametric_wing_stl(1200.0, 350.0, 12.0, span_segs, chord_segs, true);
        let raw_flap =
            generate_parametric_wing_stl(1200.0, 350.0, 15.0, span_segs, chord_segs, true);

        // Shuffled version (realistic arbitrary CAD export order)
        let mut stl_shuf = parse_binary_stl(&raw_canon).unwrap();
        let mut rng = ChaCha8Rng::seed_from_u64(0x2026);
        let mut perm: Vec<usize> = (0..stl_shuf.vertices.len()).collect();
        perm.shuffle(&mut rng);
        stl_shuf.vertices = perm.iter().map(|&p| stl_shuf.vertices[p]).collect();
        stl_shuf.normals = perm.iter().map(|&p| stl_shuf.normals[p]).collect();
        let raw_shuf = stl_shuf.to_bytes();

        for (label, bytes, is_canon) in [
            (format!("{name}_c"), &raw_canon, true),
            (format!("{name}_s"), &raw_shuf, false),
        ] {
            let dir_m = tempfile::tempdir().unwrap();
            let store_m = FsChunkStore::new(dir_m.path().join("chunks")).unwrap();
            let t0 = Instant::now();
            let out_m =
                encode_file("wing.stl", ArtifactKind::CadStl, bytes, &cfg, &store_m).unwrap();
            let enc_s = t0.elapsed().as_secs_f64();

            let t1 = Instant::now();
            let dec = decode_layout(&out_m.layout, &store_m).unwrap();
            let dec_s = t1.elapsed().as_secs_f64();
            assert_eq!(dec.len(), bytes.len());

            let mesh_disk: u64 = out_m
                .layout
                .referenced_chunks()
                .iter()
                .map(|h| store_m.disk_size(h).unwrap_or(0))
                .sum();

            let dir_r = tempfile::tempdir().unwrap();
            let store_r = FsChunkStore::new(dir_r.path().join("chunks")).unwrap();
            let raw_chunks = store_r.put_stream(bytes).unwrap();
            let raw_disk: u64 = raw_chunks
                .iter()
                .map(|c| store_r.disk_size(&c.hash).unwrap_or(0))
                .sum();

            let (tris, cells) = match &out_m.layout.body {
                LayoutBody::MeshCellsV1 {
                    triangle_count,
                    cells,
                    ..
                } => (*triangle_count as f64, cells.len()),
                _ => (1.0, 0),
            };

            let (flap_reuse, loc_reuse) = if is_canon {
                let mem = InMemoryChunkStore::new();
                let oa =
                    encode_file("w.stl", ArtifactKind::CadStl, &raw_canon, &cfg, &mem).unwrap();
                let ob = encode_file("w.stl", ArtifactKind::CadStl, &raw_flap, &cfg, &mem).unwrap();
                let df = diff_stl_layouts(&oa.layout, &ob.layout, None, None, &mem, false).unwrap();

                let mut stl_loc = parse_binary_stl(&raw_canon).unwrap();
                let mut edited = 0usize;
                for tri in &mut stl_loc.vertices {
                    if f32::from_bits(tri[0][1]) > 570.0 && edited < 50 {
                        tri[0][2] = (f32::from_bits(tri[0][2]) + 2.0).to_bits();
                        edited += 1;
                    }
                }
                let raw_loc = stl_loc.to_bytes();
                let ol = encode_file("w.stl", ArtifactKind::CadStl, &raw_loc, &cfg, &mem).unwrap();
                let dl = diff_stl_layouts(&oa.layout, &ol.layout, None, None, &mem, false).unwrap();
                (
                    format!("{:.1}%", df.cell_reuse_ratio * 100.0),
                    format!("{:.1}%", dl.cell_reuse_ratio * 100.0),
                )
            } else {
                ("100%(shuf)".to_string(), "-".to_string())
            };

            let raw_mib = bytes.len() as f64 / 1_048_576.0;
            println!(
                "{:<12} {:>8.0} {:>8.2} {:>9.2} {:>9.2} {:>8} {:>9.1} {:>9.1} {:>9} {:>9}",
                label,
                tris,
                raw_mib,
                mesh_disk as f64 / tris,
                raw_disk as f64 / tris,
                cells,
                raw_mib / enc_s,
                raw_mib / dec_s,
                flap_reuse,
                loc_reuse,
            );
        }
    }

    // M6 Choice #1: Delta+ZigZag vs XOR on sorted vertex planes (compressed with Zstd-3)
    let raw_100k = generate_parametric_wing_stl(1200.0, 350.0, 12.0, 300, 56, true);
    let stl = parse_binary_stl(&raw_100k).unwrap();
    let sorted = canonicalize_and_sort(&stl);
    let mut verts: Vec<(u128, [u32; 3])> = Vec::with_capacity(sorted.len() * 3);
    for t in &sorted {
        verts.push((t.keys[0], t.verts[0]));
        verts.push((t.keys[1], t.verts[1]));
        verts.push((t.keys[2], t.verts[2]));
    }
    verts.sort_unstable_by_key(|&(k, _)| k);
    verts.dedup_by_key(|v| v.0);

    let (mut dx_d, mut dy_d, mut dz_d) = (Vec::new(), Vec::new(), Vec::new());
    let (mut dx_x, mut dy_x, mut dz_x) = (Vec::new(), Vec::new(), Vec::new());
    let (mut px, mut py, mut pz) = (0u32, 0u32, 0u32);
    for &(_, v) in &verts {
        let (ox, oy, oz) = (ord_bits(v[0]), ord_bits(v[1]), ord_bits(v[2]));
        dx_d.push(zigzag_encode_i32(ox.wrapping_sub(px) as i32));
        dy_d.push(zigzag_encode_i32(oy.wrapping_sub(py) as i32));
        dz_d.push(zigzag_encode_i32(oz.wrapping_sub(pz) as i32));
        dx_x.push(ox ^ px);
        dy_x.push(oy ^ py);
        dz_x.push(oz ^ pz);
        (px, py, pz) = (ox, oy, oz);
    }
    let mut buf_delta = Vec::new();
    byte_shuffle_u32(&dx_d, &mut buf_delta);
    byte_shuffle_u32(&dy_d, &mut buf_delta);
    byte_shuffle_u32(&dz_d, &mut buf_delta);
    let mut buf_xor = Vec::new();
    byte_shuffle_u32(&dx_x, &mut buf_xor);
    byte_shuffle_u32(&dy_x, &mut buf_xor);
    byte_shuffle_u32(&dz_x, &mut buf_xor);

    let z_delta = zstd::bulk::compress(&buf_delta, 3).unwrap().len();
    let z_xor = zstd::bulk::compress(&buf_xor, 3).unwrap().len();
    println!(
        "\nM6 Choice #1 (100k wing {} unique verts, Zstd-3): delta+zigzag = {} B ({:.2} B/vert) vs XOR = {} B ({:.2} B/vert)",
        verts.len(),
        z_delta,
        z_delta as f64 / verts.len() as f64,
        z_xor,
        z_xor as f64 / verts.len() as f64,
    );
}
