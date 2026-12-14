use criterion::{black_box, criterion_group, criterion_main, Criterion, Throughput};
use talos_core::cas::InMemoryChunkStore;
use talos_core::geom::diff_stl_layouts;
use talos_core::mesh::{decode_layout, encode_file, generate_parametric_wing_stl, MeshCodecConfig};
use talos_core::objects::ArtifactKind;

fn bench_mesh_codec(c: &mut Criterion) {
    let wing_a = generate_parametric_wing_stl(1200.0, 350.0, 12.0, 120, 32, true);
    let wing_b = generate_parametric_wing_stl(1200.0, 350.0, 15.0, 120, 32, true);
    let cfg = MeshCodecConfig::default();

    let mut group = c.benchmark_group("mesh-cells-v1");
    group.throughput(Throughput::Bytes(wing_a.len() as u64));

    group.bench_function("encode_wing_23k_tris", |b| {
        b.iter(|| {
            let store = InMemoryChunkStore::new();
            let out = encode_file(
                "wing.stl",
                ArtifactKind::CadStl,
                black_box(&wing_a),
                &cfg,
                &store,
            )
            .unwrap();
            black_box(out.layout)
        })
    });

    let store = InMemoryChunkStore::new();
    let oa = encode_file("wing.stl", ArtifactKind::CadStl, &wing_a, &cfg, &store).unwrap();
    let ob = encode_file("wing.stl", ArtifactKind::CadStl, &wing_b, &cfg, &store).unwrap();

    group.bench_function("decode_wing_23k_tris", |b| {
        b.iter(|| {
            let dec = decode_layout(black_box(&oa.layout), &store).unwrap();
            black_box(dec)
        })
    });

    group.bench_function("cell_bvh_diff_wing_23k_tris", |b| {
        b.iter(|| {
            let d = diff_stl_layouts(
                black_box(&oa.layout),
                black_box(&ob.layout),
                oa.semantic_meta.as_ref(),
                ob.semantic_meta.as_ref(),
                &store,
                false,
            )
            .unwrap();
            black_box(d)
        })
    });

    group.finish();
}

criterion_group!(benches, bench_mesh_codec);
criterion_main!(benches);
