use super::*;

#[path = "../../../../tests/polymesh_merge/fixtures.rs"]
mod fixtures;

use fixtures::{
    build_strip, commit_all, mark_direct, write_points_only, write_tets_mesh, MESH_DIR,
};

fn ugrid(shift: f64) -> Vec<u8> {
    let points = 46_000u32;
    let mut out: Vec<u8> = [points, 0, 0, 0, 0, 0, 0]
        .into_iter()
        .flat_map(u32::to_be_bytes)
        .collect();
    for i in 0..points {
        let x = f64::from(i % 90) + if i > 45_000 { shift } else { 0.0 };
        for value in [x, f64::from(i / 90), 0.25] {
            out.extend(value.to_be_bytes());
        }
    }
    out
}

fn ugrid_site() -> Site {
    let site = Site::new();
    let path = site.work().join(".talos/config.toml");
    let mut config = RepoConfig::load(&path).unwrap();
    config.codec.ugrid = true;
    config.save(&path).unwrap();
    site.repo()
        .ingest_bytes("wing.b8.ugrid", &ugrid(0.0))
        .unwrap();
    site
}

#[test]
fn r07_ugrid_block_reuse_is_confirmed_before_adoption() {
    let bytes = ugrid(0.5);
    let site = ugrid_site();
    let repo = site.repo();
    let before = rows(&repo, "layouts");
    let (_, records) = failing(
        &site.base(),
        Event::ConfirmExisting,
        0,
        |path| within(path, "store/chunks"),
        || repo.ingest_bytes("wing.b8.ugrid", &bytes),
    );
    assert!(!attempted(&records, Event::LayoutSelected));
    assert_eq!(rows(&repo, "layouts"), before);

    sweep(
        ugrid_site,
        |site| site.repo().ingest_bytes("wing.b8.ugrid", &bytes).map(drop),
        |site, _, _| {
            let repo = site.recovered();
            let report = repo.ingest_bytes("wing.b8.ugrid", &bytes).unwrap();
            assert_eq!(report.encoding, "ugrid-v1");
            assert_eq!(
                repo.read_artifact_bytes(&report.artifact_id).unwrap(),
                bytes
            );
        },
    );
}

fn strip_site() -> Site {
    let site = Site::new();
    let (points, tets) = build_strip(12, 1, 1);
    write_tets_mesh(&site.work().join(MESH_DIR), &points, &tets);
    commit_all(&site.repo(), "base mesh");
    let mut moved = points;
    moved[3][1] += 1.0 / 128.0;
    write_points_only(&site.work().join(MESH_DIR), &moved);
    site
}

#[test]
fn r08_polymesh_group_is_staged_whole_or_not_at_all() {
    let expected = |site: &Site| fs::read(site.work().join(MESH_DIR).join("points")).unwrap();
    sweep(
        strip_site,
        |site| {
            site.repo()
                .add(&[MESH_DIR.into()], &AddOptions::default())
                .map(drop)
        },
        |site, error, _| {
            let repo = site.recovered();
            let staged = repo.index.list_staging().unwrap();
            assert_eq!(staged.is_empty(), !is_recorded(error));
            repo.add(&[MESH_DIR.into()], &AddOptions::default())
                .unwrap();
            commit(&repo, "moved").unwrap();
            repo.gc_with_options(false, true, true, &[]).unwrap();
            let stored = repo.read_snapshot_file("HEAD", &format!("{MESH_DIR}/points"));
            assert_eq!(stored.unwrap(), expected(site));
            site.recovered();
        },
    );
}

fn shared_cell_site() -> Site {
    let site = Site::new();
    let repo = mark_direct(&site.work(), false);
    let points = vec![
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
    ];
    let mesh = site.work().join(MESH_DIR);
    write_tets_mesh(&mesh, &points, &[[0, 1, 2, 3]]);
    commit_all(&repo, "base tet");
    repo.branch_create("theirs", None).unwrap();
    repo.checkout("theirs", false, true).unwrap();
    let mut theirs = points.clone();
    theirs[0][2] = 0.1;
    write_points_only(&mesh, &theirs);
    commit_all(&repo, "theirs");
    repo.checkout("main", false, true).unwrap();
    let mut ours = points;
    ours[3][2] = 0.9;
    write_points_only(&mesh, &ours);
    commit_all(&repo, "ours");
    site
}

#[test]
fn r16_failed_mesh_evidence_leaves_no_usable_approval() {
    let site = shared_cell_site();
    let before = site.state();
    let start = |repo: &TalosRepo| repo.merge_v2("theirs", Some("Eng"), "default");
    failing(
        &site.base(),
        Event::EvidenceStored,
        0,
        |_| true,
        || start(&site.repo()),
    );
    let repo = site.recovered();
    assert_eq!(site.state(), before);
    assert!(repo.pending_mesh_merge().unwrap().is_none());

    assert!(start(&repo).unwrap().pending);
    let pending = repo.pending_mesh_merge().unwrap().unwrap();
    let candidate = pending.groups[0].candidate_id.unwrap().to_hex();
    let accept = |repo: &TalosRepo| {
        repo.accept_mesh_candidate(&candidate, Some(pending.generation), Some("Eng"), None)
    };
    failing(
        &site.base(),
        Event::WorkspaceMarked,
        0,
        |_| true,
        || accept(&site.repo()),
    );
    let repo = site.recovered();
    let reopened = repo.pending_mesh_merge().unwrap().unwrap();
    assert_eq!(reopened.generation, pending.generation);
    accept(&repo).unwrap();
}

#[test]
fn mesh_review_rows_name_only_confirmed_files() {
    let template = shared_cell_site();
    let start = |site: &Site| site.repo().merge_v2("theirs", Some("Eng"), "default");
    let site = template.copy();
    let (_, records) = traced(&site.base(), || start(&site));
    let evidence: Vec<&Record> = records
        .iter()
        .filter(|record| record.event == Event::EvidenceStored)
        .collect();
    assert!(!evidence.is_empty());
    for stored in evidence {
        check_durable(&records, &site.repo().talos_dir, &stored.path, |record| {
            record.event == Event::EvidenceStored && record.path == stored.path
        })
        .unwrap();
    }

    let repo = site.repo();
    let roots = repo.index.all_mesh_roots().unwrap();
    let candidates: Vec<&Hash> = roots
        .iter()
        .filter(|(kind, _)| kind == "artifact")
        .map(|(_, id)| id)
        .collect();
    assert!(!candidates.is_empty());
    for id in candidates {
        let site = template.copy();
        let before = site.state();
        let object = site.repo().objects.object_path(id);
        refuses_unconfirmed(&site, object, || start(&site));
        site.recovered();
        assert_eq!(site.state(), before);
    }
}
