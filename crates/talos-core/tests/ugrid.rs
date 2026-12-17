use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use rand::{RngCore, SeedableRng};
use rand_chacha::ChaCha8Rng;
use serde_json::json;
use talos_core::cas::{ChunkSink, Hash, Layout, ENCODING_UGRID_V1};
use talos_core::mesh::{decode_layout, decode_layout_to_file, MeshCodecConfig};
use talos_core::objects::ActorType;
use talos_core::repo::config::RepoConfig;
use talos_core::repo::{AddOptions, AddedFileReport, TalosRepo};

const COUNTS: [u32; 7] = [50_000, 3_000, 2_000, 4_000, 500, 700, 40_000];

/// A file with every section, two point blocks, and noisy low-order coordinate bits.
fn mesh(big: bool, double: bool) -> Vec<u8> {
    let word = |v: u32| {
        if big {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        }
    };
    let mut out: Vec<u8> = COUNTS.into_iter().flat_map(word).collect();
    for i in 0..COUNTS[0] {
        let z = if i == 7 {
            f64::NAN
        } else {
            f64::from(i).sin() * 5.0
        };
        let x = if i == 0 { -0.0 } else { f64::from(i % 250) };
        for value in [x, f64::from(i / 250), z] {
            match (double, big) {
                (true, true) => out.extend(value.to_be_bytes()),
                (true, false) => out.extend(value.to_le_bytes()),
                (false, _) => out.extend(word((value as f32).to_bits())),
            }
        }
    }
    // Corners are far enough apart to survive preview clustering.
    let refs = |rows: u32, columns: u32| {
        (0..rows).flat_map(move |r| (0..columns).map(move |c| (r + c * c * 2_503) % COUNTS[0] + 1))
    };
    out.extend(refs(COUNTS[1], 3).chain(refs(COUNTS[2], 4)).flat_map(word));
    // Tags are not references, so zero and the maximum are both legal.
    let tags = (0..COUNTS[1] + COUNTS[2]).map(|i| [0, 3, u32::MAX][i as usize / 2_000]);
    out.extend(tags.flat_map(word));
    for (rows, columns) in COUNTS[3..].iter().zip([4, 5, 6, 8]) {
        out.extend(refs(*rows, columns).flat_map(word));
    }
    out
}

fn points_only(points: u32, noise: bool) -> Vec<u8> {
    let mut out = vec![0; 28 + points as usize * if noise { 24 } else { 12 }];
    out[..4].copy_from_slice(&points.to_be_bytes());
    if noise {
        ChaCha8Rng::seed_from_u64(1).fill_bytes(&mut out[28..]);
    }
    out
}

fn repo(root: &Path, configure: impl FnOnce(&mut RepoConfig)) -> TalosRepo {
    drop(TalosRepo::init(root, true).unwrap());
    let path = root.join(".talos/config.toml");
    let mut config = RepoConfig::load(&path).unwrap();
    assert!(!config.codec.ugrid);
    config.codec.ugrid = true;
    configure(&mut config);
    config.save(&path).unwrap();
    TalosRepo::open(root).unwrap()
}

fn add(repo: &TalosRepo, name: &str, bytes: &[u8], opts: &AddOptions) -> AddedFileReport {
    fs::write(repo.root().join(name), bytes).unwrap();
    repo.add(&[name.into()], opts).unwrap().remove(0)
}

fn commit(repo: &TalosRepo) {
    repo.commit("Mesh", Some("Test"), ActorType::Human, vec![], None, vec![])
        .unwrap();
}

#[test]
fn every_variant_roundtrips_and_reports_its_counts() {
    let temp = tempfile::tempdir().unwrap();
    let repo = repo(temp.path(), |_| {});
    for (name, big, double) in [
        ("a.b8.ugrid", true, true),
        ("a.LB8.ugrid", false, true),
        ("a.b4.ugrid", true, false),
        ("a.lb4.ugrid", false, false),
        ("a.ugrid", true, true),
    ] {
        let mut bytes = mesh(big, double);
        // Make each file distinct, so the unsuffixed copy is encoded on its own.
        let last = bytes.len() - if big { 1 } else { 4 };
        bytes[last] ^= name.len() as u8 & 1;
        let added = add(&repo, name, &bytes, &AddOptions::default());
        assert_eq!(added.encoding, ENCODING_UGRID_V1, "{name}: {added:?}");
        let report = serde_json::to_value(repo.mesh_inspect(name).unwrap()).unwrap();
        let grid = &report["ugrid"];
        assert_eq!(grid["byte_order"], if big { "big" } else { "little" });
        assert_eq!(grid["precision"], if double { "f64" } else { "f32" });
        assert_eq!(grid["points"], COUNTS[0]);
        assert_eq!(grid["hexahedra"], COUNTS[6]);
        assert!(repo.mesh_verify(name).unwrap().ok);
        assert!(repo.read_artifact_bytes(&added.artifact_id).unwrap() == bytes);
        let preview = repo.mesh_preview(name, 2_000).unwrap();
        assert_eq!(preview.original_triangle_count, COUNTS[1] + 2 * COUNTS[2]);
        assert!(preview.preview_triangle_count > 0);
        commit(&repo);
        fs::remove_file(repo.root().join(name)).unwrap();
        repo.checkout("main", false, true).unwrap();
        assert!(fs::read(repo.root().join(name)).unwrap() == bytes, "{name}");
    }
}

#[test]
fn unsupported_disabled_and_gainless_files_stay_raw_without_extra_chunks() {
    let good = mesh(true, true);
    let edited = |at: usize, word: u32| {
        let mut bytes = good.clone();
        bytes[at..at + 4].copy_from_slice(&word.to_be_bytes());
        bytes
    };
    let label = 28 + COUNTS[0] as usize * 24;
    let short = good[..good.len() - 1].to_vec();
    let long = [&good[..], b"\0"].concat();
    // This count reads the same in both byte orders.
    let ambiguous = points_only(0x0001_0100, false);
    let cases = [
        ("off", ".b8", good.clone(), "not_binary_stl"),
        ("forced", ".b8", good.clone(), "codec_disabled"),
        ("mesh off", ".b8", good.clone(), "codec_disabled"),
        ("limit", ".b8", good.clone(), "too_large"),
        ("mismatch", ".b8", good.clone(), "roundtrip_mismatch"),
        ("small", ".b8", points_only(100, true), "too_small"),
        ("no gain", ".b8", points_only(5_000, true), "no_size_gain"),
        ("truncated", ".b8", short, "not_ugrid"),
        ("extra", ".b8", long, "not_ugrid"),
        ("zero", ".b8", edited(label, 0), "not_ugrid"),
        ("range", ".b8", edited(label, COUNTS[0] + 1), "not_ugrid"),
        ("counts", ".b8", edited(24, u32::MAX), "not_ugrid"),
        ("wrong tag", ".lb8", good.clone(), "not_ugrid"),
        ("record tag", ".r8", good.clone(), "not_ugrid"),
        ("ambiguous", "", ambiguous, "not_ugrid"),
    ];
    for (case, tag, bytes, reason) in cases {
        let name = &format!("m{tag}.ugrid");
        let temp = tempfile::tempdir().unwrap();
        let repo = repo(temp.path(), |config| match case {
            "off" => config.codec.ugrid = false,
            "mesh off" => config.codec.mesh.enabled = false,
            "limit" => config.codec.mesh.max_bytes = 1 << 20,
            _ => {}
        });
        let opts = AddOptions {
            force_raw_cdc: case == "forced",
            codec_override: (case == "mismatch").then(|| MeshCodecConfig {
                ugrid: true,
                force_roundtrip_mismatch: true,
                ..MeshCodecConfig::default()
            }),
            ..AddOptions::default()
        };
        let added = add(&repo, name, &bytes, &opts);
        assert_eq!(added.encoding, "raw-cdc", "{case}");
        assert_eq!(added.fallback_reason.as_deref(), Some(reason), "{case}");
        assert!(repo.mesh_preview(name, 100).is_err(), "{case}");
        let layout = repo.load_layout(&added.content_hash).unwrap();
        let expected: BTreeSet<_> = layout.referenced_chunks().into_iter().collect();
        let stored: BTreeSet<_> = repo.chunks().list_all().unwrap().into_iter().collect();
        assert_eq!(stored, expected, "{case}");
        assert!(repo.read_artifact_bytes(&added.artifact_id).unwrap() == bytes);
    }
}

#[test]
fn gc_clone_hydration_and_corruption() {
    let temp = tempfile::tempdir().unwrap();
    let mut repo = repo(&temp.path().join("source"), |_| {});
    let bytes = mesh(true, true);
    let lazy = AddOptions {
        lazy: true,
        ..AddOptions::default()
    };
    let added = add(&repo, "m.b8.ugrid", &bytes, &lazy);
    commit(&repo);
    let orphan = repo.chunks().put(b"orphan").unwrap().hash;
    assert_eq!(repo.gc(false).unwrap().chunks_removed, 1);
    assert!(!repo.chunks().list_all().unwrap().contains(&orphan));
    assert!(repo.mesh_verify("m.b8.ugrid").unwrap().ok);

    let url = format!("file://{}", temp.path().join("remote").display());
    repo.remote_add("origin", &url, None, None).unwrap();
    repo.push_local_remote("origin", None).unwrap();
    let clone = |name: &str, lazy| {
        TalosRepo::clone_local_remote(&url, temp.path().join(name), "main", lazy)
            .unwrap()
            .0
    };
    let deferred = clone("lazy", true);
    assert!(deferred.chunks().list_all().unwrap().is_empty());
    assert_eq!(deferred.hydrate(&[]).unwrap(), ["m.b8.ugrid"]);
    let eager = clone("eager", false);
    for copy in [&deferred, &eager] {
        assert!(fs::read(copy.root().join("m.b8.ugrid")).unwrap() == bytes);
    }

    // Neither a wrong final hash nor a damaged last chunk may replace the destination.
    let dest = eager.root().join("m.b8.ugrid");
    fs::write(&dest, b"keep me").unwrap();
    let mut wrong = eager.load_layout(&added.content_hash).unwrap();
    wrong.content_hash = Hash::ZERO;
    assert!(decode_layout_to_file(&wrong, eager.chunks(), &dest).is_err());
    let last = *wrong.referenced_chunks().last().unwrap();
    fs::write(eager.chunks().chunk_path(&last), b"corrupt").unwrap();
    assert!(eager.mesh_verify("m.b8.ugrid").is_err());
    assert!(eager.checkout("main", false, true).is_err());
    assert_eq!(fs::read(&dest).unwrap(), b"keep me");
}

#[test]
fn malformed_layouts_are_rejected_before_import() {
    let temp = tempfile::tempdir().unwrap();
    let source = repo(&temp.path().join("source"), |_| {});
    let added = add(
        &source,
        "m.b8.ugrid",
        &mesh(true, true),
        &AddOptions::default(),
    );
    let hash = added.content_hash;
    let valid: serde_json::Value =
        serde_json::from_slice(&source.export_raw_blob("layout", &hash).unwrap()).unwrap();
    let dest = TalosRepo::init(temp.path().join("dest"), true).unwrap();
    let import = |layout: &serde_json::Value| {
        dest.import_raw_blob("layout", &hash, &serde_json::to_vec(layout).unwrap())
    };
    for (pointer, wrong) in [
        ("/schema_version", json!(2)),
        ("/size_bytes", json!(1)),
        ("/grid/points", json!(0)),
        ("/grid/hexahedra", json!(u32::MAX)),
        ("/grid/precision", json!("f32")),
        ("/grid/byte_order", json!("middle")),
        ("/chunks/0/offset", json!(28)),
        ("/chunks/1/size", json!(u64::MAX)),
        ("/chunks", json!([])),
    ] {
        let mut damaged = valid.clone();
        *damaged.pointer_mut(pointer).unwrap() = wrong;
        assert!(import(&damaged).is_err(), "{pointer}");
        assert!(!dest.has_raw_blob("layout", &hash).unwrap(), "{pointer}");
    }
    let mut extra = valid.clone();
    let chunks = extra["chunks"].as_array_mut().unwrap();
    chunks.push(chunks[0].clone());
    assert!(import(&extra).is_err());
    import(&valid).unwrap();

    // Consistent metadata for different bytes is caught by the content hash.
    let mut swapped = valid;
    swapped["grid"]["byte_order"] = json!("little");
    let swapped: Layout = serde_json::from_value(swapped).unwrap();
    assert!(decode_layout(&swapped, source.chunks()).is_err());
}
