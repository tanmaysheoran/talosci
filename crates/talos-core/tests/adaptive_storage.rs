use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use talos_core::cas::{ChunkSink, FsChunkStore, Hash, Layout};
use talos_core::mesh::{generate_parametric_wing_stl, MeshCodecConfig};
use talos_core::objects::ActorType;
use talos_core::repo::config::RepoConfig;
use talos_core::repo::{AddOptions, AddedFileReport, TalosRepo};

#[path = "support/containers.rs"]
mod containers;
use containers::{compound, noise, project, zip};
#[path = "adaptive_storage/polymesh.rs"]
mod polymesh;
#[path = "adaptive_storage/stl.rs"]
mod stl;
#[path = "adaptive_storage/streams.rs"]
mod streams;

const SEEDS: [u64; 12] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];

fn repo(root: &Path, configure: impl FnOnce(&mut RepoConfig)) -> TalosRepo {
    drop(TalosRepo::init(root, true).unwrap());
    let path = root.join(".talos/config.toml");
    let mut config = RepoConfig::load(&path).unwrap();
    assert_eq!(config.codec.adaptive, None);
    configure(&mut config);
    config.save(&path).unwrap();
    TalosRepo::open(root).unwrap()
}

fn adaptive(root: &Path) -> TalosRepo {
    repo(root, |config| config.codec.adaptive = Some(true))
}

fn add(repo: &TalosRepo, name: &str, bytes: &[u8], opts: &AddOptions) -> AddedFileReport {
    fs::write(repo.root().join(name), bytes).unwrap();
    repo.add(&[name.into()], opts).unwrap().remove(0)
}

fn save(repo: &TalosRepo, name: &str, bytes: &[u8]) -> AddedFileReport {
    let report = add(repo, name, bytes, &AddOptions::default());
    commit(repo);
    report
}

fn commit(repo: &TalosRepo) {
    repo.commit("Save", Some("Test"), ActorType::Human, vec![], None, vec![])
        .unwrap();
}

fn stored(repo: &TalosRepo) -> BTreeSet<Hash> {
    repo.chunks().list_all().unwrap().into_iter().collect()
}

fn frames(repo: &TalosRepo, chunks: &BTreeSet<Hash>) -> u64 {
    let size = |hash| repo.chunks().disk_size(hash).unwrap();
    chunks.iter().map(size).sum()
}

fn ordinary(bytes: &[u8]) -> Layout {
    let temp = tempfile::tempdir().unwrap();
    let store = FsChunkStore::new(temp.path().join("chunks")).unwrap();
    let chunks = store.put_stream(bytes).unwrap();
    Layout::raw_cdc(Hash::of_bytes(bytes), bytes.len() as u64, chunks)
}

fn edited_streams(seed: u64) -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("Preview", b"preview ".repeat(200)),
        ("Contents", noise(20, 300_000)),
        ("Features", noise(seed, 30_000 + seed as usize * 512)),
        ("Bodies", noise(21, 300_000)),
        ("Settings", noise(22, 900)),
    ]
}

#[test]
fn a_revised_archive_reuses_unchanged_members_and_restores_exactly() {
    let temp = tempfile::tempdir().unwrap();
    let repo = adaptive(temp.path());
    let plain = self::repo(&temp.path().join("plain"), |_| {});
    let mut seeds = SEEDS.to_vec();
    let first = zip(&project(&seeds), 1);
    let base = save(&repo, "car.FCStd", &first);
    let base_plain = save(&plain, "car.FCStd", &first);
    assert_eq!(base.encoding, "raw-cdc");
    assert_eq!(base.fallback_reason, base_plain.fallback_reason);
    assert_eq!(base.artifact_id, base_plain.artifact_id);
    assert_ne!(
        repo.load_layout(&base.content_hash).unwrap(),
        ordinary(&first)
    );

    let before = [stored(&repo), stored(&plain)];
    seeds[3] = 99;
    seeds.insert(6, 100);
    let second = zip(&project(&seeds), 2);
    let next = save(&repo, "car.FCStd", &second);
    assert_eq!(
        save(&plain, "car.FCStd", &second).artifact_id,
        next.artifact_id
    );
    let added = |repo: &TalosRepo, before: &BTreeSet<Hash>| {
        frames(repo, &stored(repo).difference(before).copied().collect())
    };
    let (new, whole) = (added(&repo, &before[0]), added(&plain, &before[1]));
    println!(
        "second revision: structured {new}, ordinary {whole}, file {}",
        second.len()
    );
    assert!(new * 4 < whole, "{new} {whole}");

    for (report, bytes) in [(&base, &first), (&next, &second)] {
        assert!(&repo.read_artifact_bytes(&report.artifact_id).unwrap() == bytes);
        assert!(repo.mesh_verify(&report.content_hash.to_hex()).unwrap().ok);
    }
    fs::remove_file(repo.root().join("car.FCStd")).unwrap();
    repo.checkout("main", false, true).unwrap();
    assert!(fs::read(repo.root().join("car.FCStd")).unwrap() == second);
}

#[test]
fn a_revised_compound_file_reuses_unchanged_streams() {
    for major in [3, 4] {
        let temp = tempfile::tempdir().unwrap();
        let repo = adaptive(temp.path());
        let bytes = compound(major, &edited_streams(1));
        save(&repo, "part.SLDPRT", &bytes);
        let before = stored(&repo);
        let revised = compound(major, &edited_streams(5));
        let report = save(&repo, "part.SLDPRT", &revised);
        assert_ne!(
            repo.load_layout(&report.content_hash).unwrap(),
            ordinary(&revised)
        );
        let new = frames(&repo, &stored(&repo).difference(&before).copied().collect());
        println!("v{major} second revision: {new} of {}", revised.len());
        assert!(new * 5 < revised.len() as u64, "{new}");
        assert!(repo.read_artifact_bytes(&report.artifact_id).unwrap() == revised);
    }
}

#[test]
fn files_without_a_gain_keep_the_ordinary_layout_and_store_nothing_extra() {
    let shared = noise(1, 2_000).repeat(10);
    let repeated: Vec<_> = (0..12)
        .map(|i| {
            let mut data = shared.clone();
            data[i * 100] ^= 1;
            (format!("{i}.brp"), data)
        })
        .collect();
    let good = zip(&project(&SEEDS), 0);
    let mut encrypted = good.clone();
    encrypted[6] = 1;
    let cases = [
        ("costly.3mf", zip(&repeated, 0)),
        ("truncated.f3z", good[..good.len() - 9].to_vec()),
        ("encrypted.zip", encrypted),
        (
            "damaged.sldprt",
            compound(3, &edited_streams(1))[..200_001].to_vec(),
        ),
        ("small.zip", zip(&[("a".into(), noise(3, 900))], 0)),
        ("empty.zip", Vec::new()),
        ("plain.bin", noise(4, 300_000)),
        ("lines.step", b"#1=POINT();\n".repeat(20_000)),
    ];
    let unreadable = ["truncated.f3z", "encrypted.zip", "damaged.sldprt"];
    for (name, bytes) in cases {
        let temp = tempfile::tempdir().unwrap();
        let repo = adaptive(temp.path());
        let report = add(&repo, name, &bytes, &AddOptions::default());
        let layout = repo.load_layout(&report.content_hash).unwrap();
        assert_eq!(report.fallback_reason.as_deref(), Some("not_binary_stl"));
        if unreadable.contains(&name) && layout != ordinary(&bytes) {
            let plain = self::repo(&temp.path().join("plain"), |_| {});
            add(&plain, name, &bytes, &AddOptions::default());
            let cost = |repo: &TalosRepo, layout: &Layout| {
                frames(repo, &stored(repo)) + serde_json::to_vec(layout).unwrap().len() as u64
            };
            assert!(
                cost(&repo, &layout) < cost(&plain, &ordinary(&bytes)),
                "{name}"
            );
        } else {
            assert_eq!(layout, ordinary(&bytes), "{name}");
        }
        let expected: BTreeSet<_> = layout.referenced_chunks().into_iter().collect();
        assert_eq!(stored(&repo), expected, "{name}");
        assert!(repo.read_artifact_bytes(&report.artifact_id).unwrap() == bytes);
    }
}

#[test]
fn explicit_choices_and_existing_layouts_take_precedence() {
    let bytes = zip(&project(&SEEDS), 0);
    let plain = ordinary(&bytes);
    let defaults = AddOptions::default();
    let raw = AddOptions {
        force_raw_cdc: true,
        ..AddOptions::default()
    };
    let chosen = AddOptions {
        codec_override: Some(MeshCodecConfig::default()),
        ..AddOptions::default()
    };
    let layout = |repo: &TalosRepo| repo.load_layout(&plain.content_hash).unwrap();
    for (enabled, opts) in [(false, &defaults), (true, &raw), (true, &chosen)] {
        let temp = tempfile::tempdir().unwrap();
        let repo = repo(temp.path(), |config| config.codec.adaptive = Some(enabled));
        add(&repo, "a.zip", &bytes, opts);
        assert_eq!(layout(&repo), plain);
        let chunks = stored(&repo);
        assert_eq!(
            add(&repo, "alias.bin", &bytes, &defaults).encoding,
            "raw-cdc"
        );
        assert_eq!(layout(&repo), plain);
        assert_eq!(stored(&repo), chunks);
    }

    let temp = tempfile::tempdir().unwrap();
    let repo = repo(temp.path(), |config| {
        config.codec.adaptive = Some(true);
        config.codec.mesh.enabled = false;
    });
    repo.ingest_bytes_with_config("a.zip", &bytes, &MeshCodecConfig::default())
        .unwrap();
    assert_eq!(layout(&repo), plain);

    let other = self::adaptive(&temp.path().join("other"));
    let report = add(&other, "a.zip", &bytes, &defaults);
    let structured = layout(&other);
    assert_ne!(structured, plain);
    let alias = add(&other, "renamed.dat", &bytes, &defaults);
    assert_eq!(alias.content_hash, report.content_hash);
    assert_eq!(layout(&other), structured);
    add(&other, "forced.zip", &bytes, &raw);
    assert_eq!(layout(&other), plain);
}

#[test]
fn ugrid_and_invalid_meshes_keep_their_layouts_with_adaptive_storage() {
    let archive = zip(&project(&SEEDS), 0);
    let mut grid = vec![0u8; 28];
    grid[..4].copy_from_slice(&20_000u32.to_be_bytes());
    for i in 0..20_000 {
        for value in [f64::from(i % 250), f64::from(i / 250), f64::from(i).sin()] {
            grid.extend(value.to_be_bytes());
        }
    }
    let layouts = [false, true].map(|enabled| {
        let temp = tempfile::tempdir().unwrap();
        let repo = repo(temp.path(), |config| {
            config.codec.adaptive = Some(enabled);
            config.codec.ugrid = true;
        });
        [
            ("grid.b8.ugrid", &grid),
            ("odd.stl", &archive),
            ("odd.ugrid", &archive),
        ]
        .map(|(name, bytes)| {
            let report = add(&repo, name, bytes, &AddOptions::default());
            let layout = repo.load_layout(&report.content_hash).unwrap();
            (report.encoding, report.fallback_reason, layout)
        })
    });
    assert_eq!(layouts[0], layouts[1]);
    assert_eq!(layouts[1][0].0, "ugrid-v1");
}

#[test]
fn storage_damage_is_an_error_instead_of_a_fallback() {
    let temp = tempfile::tempdir().unwrap();
    let bytes = zip(&project(&SEEDS), 0);
    let source = adaptive(&temp.path().join("source"));
    let report = add(&source, "a.zip", &bytes, &AddOptions::default());
    let layout = source.load_layout(&report.content_hash).unwrap();

    let dest = adaptive(&temp.path().join("dest"));
    let largest = layout.referenced_chunks()[1];
    let path = dest.chunks().chunk_path(&largest);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, b"\0damaged").unwrap();
    assert!(dest.ingest_bytes("a.zip", &bytes).is_err());
    assert!(dest.load_layout(&report.content_hash).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"\0damaged");
    fs::remove_file(&path).unwrap();
    dest.ingest_bytes("a.zip", &bytes).unwrap();
    assert_eq!(dest.load_layout(&report.content_hash).unwrap(), layout);
}

#[test]
fn structured_layouts_survive_gc_push_and_lazy_clones() {
    let temp = tempfile::tempdir().unwrap();
    let mut repo = adaptive(&temp.path().join("source"));
    let bytes = zip(&project(&SEEDS), 0);
    let deferred = AddOptions {
        lazy: true,
        ..AddOptions::default()
    };
    let report = add(&repo, "a.zip", &bytes, &deferred);
    commit(&repo);
    let layout = repo.load_layout(&report.content_hash).unwrap();
    assert_ne!(layout, ordinary(&bytes));
    repo.chunks().put(b"orphan").unwrap();
    assert_eq!(repo.gc(false).unwrap().chunks_removed, 1);

    let url = format!("file://{}", temp.path().join("remote").display());
    repo.remote_add("origin", &url, None, None).unwrap();
    repo.push_local_remote("origin", None).unwrap();
    for lazy in [false, true] {
        let root = temp.path().join(format!("clone-{lazy}"));
        let (clone, _) = TalosRepo::clone_local_remote(&url, root, "main", lazy).unwrap();
        assert_eq!(clone.config().codec.adaptive, None);
        if lazy {
            assert_eq!(clone.hydrate(&[]).unwrap(), ["a.zip"]);
        }
        assert!(fs::read(clone.root().join("a.zip")).unwrap() == bytes);
        assert_eq!(clone.load_layout(&report.content_hash).unwrap(), layout);
    }
}
