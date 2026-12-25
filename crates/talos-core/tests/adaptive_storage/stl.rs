use super::*;
use talos_core::cas::{serialize_canonical, ChunkSource};
use talos_core::mesh::stl::build_binary_stl_from_tris;

#[test]
fn a_cheaper_raw_stl_preserves_semantics_without_storing_mesh_chunks() {
    let mut triangles = Vec::new();
    let v = [[0., 0., 0.], [1., 0., 0.], [0., 1., 1.]];
    for i in 0..3200 {
        let offset = i % 3;
        triangles.push((
            [4., 3., 2.],
            [v[offset], v[(offset + 1) % 3], v[(offset + 2) % 3]],
            7,
        ));
    }
    let bytes = build_binary_stl_from_tris(
        "preserve header and trailer",
        &triangles,
        b"outside records",
    );
    let plain = tempfile::tempdir().unwrap();
    let legacy = repo(plain.path(), |_| {});
    let old = legacy.ingest_bytes("repeat.stl", &bytes).unwrap();
    assert_eq!(old.encoding, "mesh-cells-v1");
    let temp = tempfile::tempdir().unwrap();
    let adaptive = adaptive(temp.path());
    let report = adaptive.ingest_bytes("repeat.stl", &bytes).unwrap();
    assert_eq!(report.encoding, "raw-cdc");
    assert_eq!(report.fallback_reason.as_deref(), Some("no_size_gain"));
    assert_eq!(report.artifact_id, old.artifact_id);
    let layout = ordinary(&bytes);
    let expected = layout
        .referenced_chunks()
        .into_iter()
        .collect::<BTreeSet<_>>();
    assert_eq!(stored(&adaptive), expected);
    assert_eq!(adaptive.load_layout(&report.content_hash).unwrap(), layout);
    assert_eq!(
        adaptive.read_artifact_bytes(&report.artifact_id).unwrap(),
        bytes
    );
    let again = adaptive.ingest_bytes("repeat.stl", &bytes).unwrap();
    assert_eq!(again.artifact_id, report.artifact_id);
    assert_eq!(again.fallback_reason, report.fallback_reason);
    assert_eq!(stored(&adaptive), expected);

    let explicit = AddOptions {
        codec_override: Some(MeshCodecConfig::default()),
        ..AddOptions::default()
    };
    let forced = add(&adaptive, "explicit.stl", &bytes, &explicit);
    assert_eq!(forced.encoding, old.encoding);
    assert_eq!(forced.artifact_id, old.artifact_id);
}

#[test]
fn preexisting_frames_change_the_stl_choice_without_writing_losing_chunks() {
    let bytes = generate_parametric_wing_stl(1200.0, 350.0, 12.0, 60, 24, true);
    let source = tempfile::tempdir().unwrap();
    let source = repo(source.path(), |_| {});
    let mesh = source.ingest_bytes("wing.stl", &bytes).unwrap();
    assert_eq!(mesh.encoding, "mesh-cells-v1");
    let mesh_layout = source.load_layout(&mesh.content_hash).unwrap();
    let raw_layout = ordinary(&bytes);
    for include_raw in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let dest = adaptive(temp.path());
        for hash in mesh_layout.referenced_chunks() {
            dest.chunks()
                .put(&source.chunks().get(&hash).unwrap())
                .unwrap();
        }
        if include_raw {
            dest.chunks().put_stream(&bytes).unwrap();
        }
        let before = stored(&dest);
        assert!(dest.load_layout(&mesh.content_hash).is_err());
        let report = dest.ingest_bytes("wing.stl", &bytes).unwrap();
        let expected = if include_raw {
            &raw_layout
        } else {
            &mesh_layout
        };
        assert_eq!(dest.load_layout(&report.content_hash).unwrap(), *expected);
        assert_eq!(report.artifact_id, mesh.artifact_id);
        assert_eq!(stored(&dest), before);
        assert_eq!(
            dest.read_artifact_bytes(&report.artifact_id).unwrap(),
            bytes
        );
        let again = dest.ingest_bytes("wing.stl", &bytes).unwrap();
        assert_eq!(again.artifact_id, report.artifact_id);
        assert_eq!(again.fallback_reason, report.fallback_reason);
    }
}

#[test]
#[ignore = "requires the hash-pinned engineering fixture directory"]
fn real_stl_samples_choose_by_framed_cost_and_restore_exactly() {
    let dir = std::env::var_os("TALOS_ADAPTIVE_FIXTURES").expect("fixture directory");
    for name in ["Spider_binary.stl", "counter.unitsmm.STL"] {
        let bytes = fs::read(Path::new(&dir).join(name)).unwrap();
        let temp = tempfile::tempdir().unwrap();
        let active = adaptive(&temp.path().join("adaptive"));
        let raw = repo(&temp.path().join("raw"), |config| {
            config.codec.mesh.enabled = false
        });
        let legacy = repo(&temp.path().join("legacy"), |_| {});
        let report = active.ingest_bytes(name, &bytes).unwrap();
        assert_eq!(
            legacy.ingest_bytes(name, &bytes).unwrap().artifact_id,
            report.artifact_id
        );
        raw.ingest_bytes(name, &bytes).unwrap();
        let cost = |site: &TalosRepo| {
            let layout = site.load_layout(&report.content_hash).unwrap();
            assert_eq!(
                layout
                    .referenced_chunks()
                    .into_iter()
                    .collect::<BTreeSet<_>>(),
                stored(site)
            );
            frames(site, &stored(site)) + serialize_canonical(&layout).unwrap().1.len() as u64
        };
        println!(
            "{name}: {} costs {} vs {} ordinary",
            report.encoding,
            cost(&active),
            cost(&raw)
        );
        assert!(cost(&active) <= cost(&raw));
        assert_eq!(
            active.read_artifact_bytes(&report.artifact_id).unwrap(),
            bytes
        );
        assert_eq!(
            active.ingest_bytes(name, &bytes).unwrap().artifact_id,
            report.artifact_id
        );
    }
}
