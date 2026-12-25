use super::*;
use crate::mesh::generate_parametric_wing_stl;
use crate::objects::{Actor, ComputeStats, SolverRef};

mod durability;
mod durability_guest;
mod history_time;

#[test]
fn full_vcs_workflow_branch_diff_lock_merge_lazy_lineage_gc() {
    let dir = tempfile::tempdir().unwrap();
    let repo = TalosRepo::init(dir.path(), true).unwrap();

    fs::create_dir_all(dir.path().join("params")).unwrap();
    fs::create_dir_all(dir.path().join("cad")).unwrap();
    fs::create_dir_all(dir.path().join("runs")).unwrap();

    fs::write(
        dir.path().join("params/vehicle.yaml"),
        "rear_wing:\n  flap_aoa_deg: 12.0\n  slot_gap_mm: 14.0\nvehicle:\n  mass_kg: 215.0\n",
    )
    .unwrap();
    let wing_v1 = generate_parametric_wing_stl(1200.0, 350.0, 12.0, 60, 24, true);
    fs::write(dir.path().join("cad/rear_wing.stl"), &wing_v1).unwrap();
    fs::write(dir.path().join("runs/field.vtk"), vec![7u8; 256 * 1024]).unwrap();

    let added = repo
        .add(
            &["params/vehicle.yaml".into(), "cad/rear_wing.stl".into()],
            &AddOptions::default(),
        )
        .unwrap();
    assert_eq!(added.len(), 2);
    let stl_rep = added
        .iter()
        .find(|a| a.path == "cad/rear_wing.stl")
        .unwrap();
    assert_eq!(stl_rep.encoding, "mesh-cells-v1");
    assert_eq!(stl_rep.fallback_reason, None);

    let lazy_added = repo
        .add(
            &["runs/field.vtk".into()],
            &AddOptions {
                lazy: true,
                ..AddOptions::default()
            },
        )
        .unwrap();
    assert_eq!(lazy_added[0].hydration, Hydration::Lazy);

    let snap1 = repo
        .commit(
            "Initial car baseline",
            None,
            ActorType::Human,
            vec![],
            None,
            vec!["v1".into()],
        )
        .unwrap();

    let inspect = repo.mesh_inspect("cad/rear_wing.stl").unwrap();
    assert_eq!(inspect.encoding, "mesh-cells-v1");
    assert_eq!(inspect.aux_mode.as_deref(), Some("trivial"));
    assert_eq!(inspect.ord_mode.as_deref(), Some("identity"));
    assert!(repo.mesh_verify("cad/rear_wing.stl").unwrap().ok);
    let preview = repo.mesh_preview("cad/rear_wing.stl", 500).unwrap();
    assert!(preview.preview_triangle_count <= 500);

    repo.branch_create("exp-wing", None).unwrap();
    repo.checkout("exp-wing", false, false).unwrap();

    repo.lock("cad/rear_wing.stl", None, "testing +6 deg flap")
        .unwrap();

    let wing_v2 = generate_parametric_wing_stl(1200.0, 350.0, 18.0, 60, 24, true);
    fs::write(dir.path().join("cad/rear_wing.stl"), &wing_v2).unwrap();
    fs::write(
        dir.path().join("params/vehicle.yaml"),
        "rear_wing:\n  flap_aoa_deg: 18.0\n  slot_gap_mm: 14.0\nvehicle:\n  mass_kg: 215.0\n",
    )
    .unwrap();

    repo.add(
        &["params/vehicle.yaml".into(), "cad/rear_wing.stl".into()],
        &AddOptions::default(),
    )
    .unwrap();

    let wing_v2_aid = repo
        .index()
        .get_working_stat("cad/rear_wing.stl")
        .unwrap()
        .unwrap()
        .artifact_id;
    let (polar_aid, _, _, _) = repo
        .ingest_bytes_with_config(
            "build/aero_polar.json",
            br#"{"cl": -2.95, "cd": 0.94}"#,
            &repo.config().mesh_codec_config(),
        )
        .unwrap();
    let mut inputs = BTreeMap::new();
    inputs.insert("geometry".to_string(), wing_v2_aid);
    let mut outputs = BTreeMap::new();
    outputs.insert("aero_polar".to_string(), polar_aid);
    let params = serde_json::json!({"velocity_ms": 30.0});
    let dkey = Derivation::compute_key("aero", &inputs, &params, "neuralfoil@1.0");
    let deriv = Derivation {
        obj_type: "derivation".to_string(),
        derivation_key: dkey,
        stage: "aero".to_string(),
        profile: "fast".to_string(),
        inputs,
        params,
        solver: SolverRef {
            name: "neuralfoil".into(),
            version: "1.0".into(),
            digest: "neuralfoil@1.0".into(),
        },
        outputs,
        metrics: serde_json::json!({"cl": -2.95, "cd": 0.94}),
        compute: ComputeStats::default(),
        actor: Actor {
            actor_type: ActorType::Human,
            id: "tanmay".into(),
        },
        created_at: Utc::now().to_rfc3339(),
    };
    let did = repo.record_derivation(&deriv).unwrap();
    assert!(repo.lookup_derivation(&dkey).unwrap().is_some());

    let snap2 = repo
        .commit(
            "Increase rear wing flap to 18 deg",
            None,
            ActorType::Human,
            vec![did],
            None,
            vec![],
        )
        .unwrap();
    assert_ne!(snap1, snap2);

    let lin_up = repo.lineage(&polar_aid.to_hex()).unwrap();
    assert_eq!(lin_up.upstream.len(), 1);
    assert_eq!(lin_up.upstream[0].stage, "aero");
    let lin_down = repo.lineage("cad/rear_wing.stl").unwrap();
    assert_eq!(lin_down.downstream.len(), 1);

    let diff = repo.diff("main", "exp-wing", false).unwrap();
    assert_eq!(diff.files.len(), 2);
    let yaml_diff = diff
        .files
        .iter()
        .find(|f| f.path == "params/vehicle.yaml")
        .unwrap();
    let pdiffs = yaml_diff.param_diffs.as_ref().unwrap();
    assert_eq!(pdiffs[0].key_path, "rear_wing.flap_aoa_deg");
    assert_eq!(pdiffs[0].numeric_delta, Some(6.0));
    assert_eq!(pdiffs[0].pct_delta, Some(50.0));

    let stl_diff = diff
        .files
        .iter()
        .find(|f| f.path == "cad/rear_wing.stl")
        .unwrap();
    let mdiff = stl_diff.mesh_diff.as_ref().unwrap();
    assert!(!mdiff.geometry_identical);
    assert!(mdiff.max_dev_mm > 5.0);

    repo.checkout("main", true, false).unwrap();
    assert!(!dir.path().join("runs/field.vtk").exists());
    assert_eq!(
        fs::read(dir.path().join("cad/rear_wing.stl")).unwrap(),
        wing_v1
    );
    let st_lazy = repo.status().unwrap();
    assert_eq!(st_lazy.lazy_unhydrated, vec!["runs/field.vtk"]);
    assert!(st_lazy.deleted.is_empty());

    repo.hydrate(&["runs/field.vtk".into()]).unwrap();
    assert!(dir.path().join("runs/field.vtk").exists());
    assert_eq!(
        fs::read(dir.path().join("runs/field.vtk")).unwrap().len(),
        256 * 1024
    );

    let lock_err = repo.add(&["cad/rear_wing.stl".into()], &AddOptions::default());
    assert!(matches!(lock_err, Err(TalosError::PathLocked { .. })));

    repo.unlock("cad/rear_wing.stl", true).unwrap();
    fs::write(
        dir.path().join("params/vehicle.yaml"),
        "rear_wing:\n  flap_aoa_deg: 12.0\n  slot_gap_mm: 14.0\nvehicle:\n  mass_kg: 208.0\n",
    )
    .unwrap();
    let wing_main_edit = generate_parametric_wing_stl(1200.0, 350.0, 10.0, 60, 24, true);
    fs::write(dir.path().join("cad/rear_wing.stl"), &wing_main_edit).unwrap();
    repo.add(
        &["params/vehicle.yaml".into(), "cad/rear_wing.stl".into()],
        &AddOptions::default(),
    )
    .unwrap();
    repo.commit(
        "Reduce mass to 208kg and try 10 deg flap",
        None,
        ActorType::Human,
        vec![],
        None,
        vec![],
    )
    .unwrap();

    let mrep = repo.merge("exp-wing", None).unwrap();
    assert_eq!(mrep.status, "conflict");
    assert!(mrep
        .merged_paths
        .contains(&"params/vehicle.yaml".to_string()));
    assert_eq!(mrep.conflicts.len(), 1);
    assert_eq!(mrep.conflicts[0].path, "cad/rear_wing.stl");

    let merged_yaml = fs::read_to_string(dir.path().join("params/vehicle.yaml")).unwrap();
    assert!(merged_yaml.contains("18.0") && merged_yaml.contains("208.0"));

    repo.resolve("cad/rear_wing.stl", "theirs").unwrap();
    assert_eq!(
        fs::read(dir.path().join("cad/rear_wing.stl")).unwrap(),
        wing_v2
    );
    repo.commit(
        "Resolve rear_wing STL keeping exp-wing 18 deg",
        None,
        ActorType::Human,
        vec![],
        None,
        vec![],
    )
    .unwrap();

    repo.branch_create("throwaway", None).unwrap();
    repo.checkout("throwaway", false, false).unwrap();
    fs::write(dir.path().join("temp_blob.bin"), vec![99u8; 100_000]).unwrap();
    repo.add(&["temp_blob.bin".into()], &AddOptions::default())
        .unwrap();
    repo.commit(
        "throwaway commit",
        None,
        ActorType::Human,
        vec![],
        None,
        vec![],
    )
    .unwrap();
    repo.checkout("main", false, false).unwrap();
    assert!(repo.branch_delete("throwaway").is_err());
    repo.branch_delete_with_force("throwaway", true).unwrap();

    assert_eq!(repo.gc(true).unwrap().snapshots_removed, 0);
    let gc_dry = repo.gc_with_options(true, true, false, &[]).unwrap();
    assert!(gc_dry.chunks_removed >= 1);
    assert!(gc_dry.snapshots_removed >= 1);
    let gc_real = repo.gc_with_options(false, true, true, &[]).unwrap();
    assert!(gc_real.chunks_removed >= 1);
    assert!(gc_real.bytes_reclaimed > 0);
    assert!(repo.mesh_verify("cad/rear_wing.stl").unwrap().ok);
}
