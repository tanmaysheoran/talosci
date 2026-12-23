use super::*;

fn layouts(repo: &TalosRepo) -> Vec<String> {
    rows(repo, "layouts")
}

fn ingest_every_step(path: &'static str, bytes: &[u8], fallback: Option<&str>) {
    sweep(
        Site::new,
        |site| {
            site.repo()
                .ingest_bytes(path, bytes)
                .map(|report| assert_eq!(report.fallback_reason.as_deref(), fallback))
        },
        |site, _, records| {
            let repo = site.recovered();
            let selected = attempted(records, Event::LayoutSelected);
            let row = repo.index.get_layout(&Hash::of_bytes(bytes)).unwrap();
            assert_eq!(row.is_some(), selected);
            for _ in 0..2 {
                let report = repo.ingest_bytes(path, bytes).unwrap();
                assert_eq!(
                    repo.read_artifact_bytes(&report.artifact_id).unwrap(),
                    bytes
                );
            }
        },
    );
}

#[test]
fn r01_r02_new_layout_waits_for_chunks_layout_and_artifact() {
    let bytes = noise(1, 300_000);
    ingest_every_step("field.bin", &bytes, Some("not_binary_stl"));

    let site = Site::new();
    let repo = site.repo();
    let before = layouts(&repo);
    let mut seed = 10;
    for (area, skip) in [
        ("store/chunks", 0),
        ("store/objects", 0),
        ("store/objects", 1),
    ] {
        for event in [Event::WriteTemp, Event::SyncFile, Event::Install] {
            seed += 1;
            let (error, records) = failing(
                &site.base(),
                event,
                skip,
                move |path| within(path, area),
                || repo.ingest_bytes("other.bin", &noise(seed, 40_000)),
            );
            assert!(!error.storage_failure().unwrap().installed());
            assert!(!attempted(&records, Event::LayoutSelected));
            assert_eq!(layouts(&repo), before);
        }
    }
}

#[test]
fn r01_clean_ingest_satisfies_the_ordering_oracle() {
    let site = Site::new();
    let repo = site.repo();
    let (_, records) = traced(&site.base(), || {
        repo.ingest_bytes("field.bin", &noise(2, 400_000))
    });
    assert_ordered(&records, &repo, Event::LayoutSelected);
}

#[test]
fn r03_failed_replacement_keeps_the_shared_layout() {
    let wing = generate_parametric_wing_stl(1200.0, 350.0, 12.0, 60, 24, true);
    let site = Site::new();
    let raw = AddOptions {
        force_raw_cdc: true,
        ..AddOptions::default()
    };
    let mut snapshots = Vec::new();
    for path in ["cad/a.stl", "cad/b.stl"] {
        site.write(path, &wing);
        site.repo().add(&[path.into()], &raw).unwrap();
        snapshots.push(commit(&site.repo(), path).unwrap().to_hex());
    }
    let repo = site.repo();
    let original = layouts(&repo);
    let replace = || {
        repo.ingest_bytes_with_policy("cad/a.stl", &wing, &repo.config.mesh_codec_config(), true)
    };
    let (_, records) = failing(
        &site.base(),
        Event::ObjectStored,
        1,
        |path| within(path, "store/objects"),
        replace,
    );
    assert!(!attempted(&records, Event::LayoutSelected));
    assert_eq!(layouts(&repo), original);
    let restores = || {
        assert_eq!(
            repo.read_snapshot_file(&snapshots[0], "cad/a.stl").unwrap(),
            wing
        );
        assert_eq!(
            repo.read_snapshot_file(&snapshots[1], "cad/b.stl").unwrap(),
            wing
        );
    };
    restores();
    let (_, _, encoding, _) = replace().unwrap();
    assert_eq!(encoding, "mesh-cells-v1");
    assert_ne!(layouts(&repo), original);
    restores();
}

#[test]
fn r04_reused_layout_is_confirmed_or_encoded_again() {
    let bytes = noise(3, 200_000);
    let site = Site::with_history(&[("a.bin", &bytes)]);
    let repo = site.repo();
    let (_, records) = failing(
        &site.base(),
        Event::ConfirmExisting,
        0,
        |path| within(path, "store/chunks"),
        || repo.ingest_bytes("b.bin", &bytes),
    );
    assert!(!attempted(&records, Event::ObjectStored));

    let layout = repo.load_layout(&Hash::of_bytes(&bytes)).unwrap();
    let missing = repo.chunks.chunk_path(&layout.referenced_chunks()[0]);
    fs::remove_file(&missing).unwrap();
    let report = repo.ingest_bytes("b.bin", &bytes).unwrap();
    assert!(missing.is_file());
    assert_eq!(
        repo.read_artifact_bytes(&report.artifact_id).unwrap(),
        bytes
    );
}

#[test]
fn r05_parallel_chunk_failure_publishes_no_layout() {
    let bytes = noise(4, 8_000_000);
    for threads in [1, 4] {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        for event in [Event::Install, Event::SyncDirectory] {
            let site = Site::new();
            let repo = site.repo();
            let before = layouts(&repo);
            let (_, records) = failing(
                &site.base(),
                event,
                2,
                |path| within(path, "store/chunks"),
                || pool.install(|| site.repo().ingest_bytes("field.bin", &bytes)),
            );
            assert!(!attempted(&records, Event::LayoutSelected));
            assert_eq!(layouts(&repo), before);
            let report = pool
                .install(|| site.repo().ingest_bytes("field.bin", &bytes))
                .unwrap();
            assert_eq!(
                repo.read_artifact_bytes(&report.artifact_id).unwrap(),
                bytes
            );
        }
    }
}

#[test]
fn r06_stl_storage_failure_is_not_a_codec_fallback() {
    let wing = generate_parametric_wing_stl(1200.0, 350.0, 12.0, 24, 10, true);
    ingest_every_step("cad/wing.stl", &wing, None);
}
