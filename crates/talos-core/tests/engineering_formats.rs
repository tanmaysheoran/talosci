//! Classification, serialization, merge policy and VCS roundtrips for engineering file types.

use std::collections::BTreeMap;
use std::fs;

use talos_core::cas::{ChunkSink, ChunkSource, FsChunkStore, Hash, Layout};
use talos_core::mesh::decode_layout_to_file;
use talos_core::objects::{ActorType, Artifact, ArtifactKind};
use talos_core::repo::{AddOptions, AddedFileReport, TalosRepo};

const HDF5: &[u8] = b"\x89HDF\r\n\x1a\n\0\0\0\0";
const OPAQUE: &[u8] = b"\0\x01\xff opaque payload";

#[test]
fn concurrent_chunks_match_serial_layout_and_keep_existing_output_on_corruption() {
    use rand::{RngCore, SeedableRng};
    let root = tempfile::tempdir().unwrap();
    let mut bytes = vec![0; 10 << 20];
    rand_chacha::ChaCha8Rng::seed_from_u64(42).fill_bytes(&mut bytes);
    // Exercise both raw and compressed frames, including repeated chunks.
    bytes.extend_from_within(..);
    bytes.resize(bytes.len() + (12 << 20), 0);
    let mut serial = None;
    for threads in [1, 4] {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap();
        let store = FsChunkStore::new(root.path().join(threads.to_string())).unwrap();
        let refs = pool.install(|| store.put_stream(&bytes)).unwrap();
        assert!(refs.len() > 4);
        assert!(store.list_all().unwrap().len() < refs.len());
        if let Some(expected) = &serial {
            assert_eq!(&refs, expected);
        } else {
            serial = Some(refs.clone());
        }
        assert!(pool.install(|| store.get_stream(&refs)).unwrap() == bytes);
        let last = refs.last().unwrap().hash;
        let layout = Layout::raw_cdc(Hash::of_bytes(&bytes), bytes.len() as u64, refs);
        let dest = root.path().join("restored");
        let restore = || pool.install(|| decode_layout_to_file(&layout, &store, &dest));
        restore().unwrap();
        assert!(fs::read(&dest).unwrap() == bytes);
        fs::write(store.chunk_path(&last), b"\0corrupt").unwrap();
        fs::write(&dest, b"preserve").unwrap();
        assert!(restore().is_err());
        assert_eq!(fs::read(&dest).unwrap(), b"preserve");
    }
}

/// Kind, serialized label, media type.
const KINDS: &[(ArtifactKind, &str, &str)] = &[
    (ArtifactKind::CadIges, "cad.iges", "model/iges"),
    (
        ArtifactKind::CadSolidWorks,
        "cad.solidworks",
        "application/x-solidworks",
    ),
    (
        ArtifactKind::CadBlender,
        "cad.blender",
        "application/x-blender",
    ),
    (ArtifactKind::CadFbx, "cad.fbx", "application/x-fbx"),
    (ArtifactKind::CadPly, "cad.ply", "application/x-ply"),
    (ArtifactKind::CadGlb, "cad.glb", "model/gltf-binary"),
    (ArtifactKind::CadGltf, "cad.gltf", "model/gltf+json"),
    (ArtifactKind::MeshVtk, "mesh.vtk", "application/x-vtk"),
    (ArtifactKind::MeshUgrid, "mesh.ugrid", "application/x-ugrid"),
    (ArtifactKind::MeshCgns, "mesh.cgns", "application/x-cgns"),
    (
        ArtifactKind::MeshStarCcm,
        "mesh.starccm",
        "application/x-starccm",
    ),
    (
        ArtifactKind::MeshFluent,
        "mesh.fluent",
        "application/x-fluent",
    ),
    (ArtifactKind::MeshGmsh, "mesh.gmsh", "application/x-gmsh"),
];

/// File name, contents, expected kind. Payloads are stand-ins, not valid models.
const FILES: &[(&str, &[u8], ArtifactKind)] = &[
    ("wing.iges", b"IGES text record\n", ArtifactKind::CadIges),
    ("wing.IGS", b"IGES text record\n", ArtifactKind::CadIges),
    ("Frame.sldprt", OPAQUE, ArtifactKind::CadSolidWorks),
    ("Car.SLDASM", OPAQUE, ArtifactKind::CadSolidWorks),
    ("Logo.SldBlk", OPAQUE, ArtifactKind::CadSolidWorks),
    ("Sheet.slddrw", OPAQUE, ArtifactKind::CadSolidWorks),
    ("car.blend", OPAQUE, ArtifactKind::CadBlender),
    ("car.FBX", OPAQUE, ArtifactKind::CadFbx),
    ("scan.ply", b"ply\nformat ascii 1.0\n", ArtifactKind::CadPly),
    ("car.glb", OPAQUE, ArtifactKind::CadGlb),
    ("car.glTF", b"{\"asset\":{}}", ArtifactKind::CadGltf),
    ("a.vtk", OPAQUE, ArtifactKind::MeshVtk),
    ("a.vtu", OPAQUE, ArtifactKind::MeshVtk),
    ("a.vtp", OPAQUE, ArtifactKind::MeshVtk),
    ("a.VTI", OPAQUE, ArtifactKind::MeshVtk),
    ("a.vtr", OPAQUE, ArtifactKind::MeshVtk),
    ("a.vts", OPAQUE, ArtifactKind::MeshVtk),
    ("a.vtm", b"<VTKFile/>", ArtifactKind::MeshVtk),
    ("a.pvtu", b"<VTKFile/>", ArtifactKind::MeshVtk),
    ("a.pvtp", b"<VTKFile/>", ArtifactKind::MeshVtk),
    ("a.pvti", b"<VTKFile/>", ArtifactKind::MeshVtk),
    ("a.pvtr", b"<VTKFile/>", ArtifactKind::MeshVtk),
    ("a.pvts", b"<VTKFile/>", ArtifactKind::MeshVtk),
    ("a.pvd", b"<VTKFile/>", ArtifactKind::MeshVtk),
    ("grid.ugrid", b"8 0 0 0 0 0 1\n", ArtifactKind::MeshUgrid),
    ("grid.b8.ugrid", OPAQUE, ArtifactKind::MeshUgrid),
    ("grid.LB8.UGRID", OPAQUE, ArtifactKind::MeshUgrid),
    ("grid.cgns", HDF5, ArtifactKind::MeshCgns),
    ("grid.ccm", OPAQUE, ArtifactKind::MeshStarCcm),
    ("COARSE SP.Sim", OPAQUE, ArtifactKind::MeshStarCcm),
    ("room.cas", b"(0 \"case\")\n", ArtifactKind::MeshFluent),
    ("room.CAS.h5", HDF5, ArtifactKind::MeshFluent),
    ("elbow.msh.H5", HDF5, ArtifactKind::MeshFluent),
    (
        "elbow.msh",
        b"(0 \"GAMBIT to Fluent File\")\n(2 2)\n",
        ArtifactKind::MeshFluent,
    ),
    (
        "plate.MSH",
        b"$MeshFormat\n4.1 1 8\n\x01\0\0\0",
        ArtifactKind::MeshGmsh,
    ),
];

fn add_and_commit(repo: &TalosRepo, message: &str) -> Vec<AddedFileReport> {
    let reports = repo
        .add(&["models".into()], &AddOptions::default())
        .unwrap();
    repo.commit(
        message,
        Some("Fixture"),
        ActorType::Human,
        vec![],
        None,
        vec![],
    )
    .unwrap();
    reports
}

#[test]
fn known_extensions_classify_case_insensitively() {
    for &(name, bytes, kind) in FILES {
        assert_eq!(
            ArtifactKind::classify(&format!("models/{name}"), bytes),
            kind,
            "{name}"
        );
    }
}

#[test]
fn lookalike_names_stay_generic() {
    for name in [
        "results.h5",
        "solution.dat.h5",
        "room_cas.h5",
        "mycas.h5",
        ".cas.h5",
        "room.cas.h5.bak",
        "Frame.sldprtx",
        "car.blend1",
        "grid.ugrid.gz",
        "grid.b8",
        "wing.iges.zip",
        "ugrid",
        "room.cas/blob",
    ] {
        assert_eq!(
            ArtifactKind::classify(name, HDF5),
            ArtifactKind::GenericBinary,
            "{name}"
        );
        assert_eq!(
            ArtifactKind::classify(name, b"plain text"),
            ArtifactKind::GenericText,
            "{name}"
        );
    }
}

#[test]
fn msh_content_distinguishes_gmsh_fluent_and_unknown() {
    let cases: &[(&[u8], ArtifactKind)] = &[
        (b"\r\n$MeshFormat\r\n2.2 0 8\r\n", ArtifactKind::MeshGmsh),
        (b"\n(1 \"TGrid 3D\")\n\0\x01", ArtifactKind::MeshFluent),
        (b"(0\"comment\")", ArtifactKind::MeshFluent),
        (b"(2 3)\n", ArtifactKind::MeshFluent),
        (b"(10 (0 1 2a 0 3))\n", ArtifactKind::MeshFluent),
        (b"", ArtifactKind::GenericText),
        (b"$MeshFormatter\n", ArtifactKind::GenericText),
        (b"see $MeshFormat\n", ArtifactKind::GenericText),
        (b"MESH dimension 3\n", ArtifactKind::GenericText),
        (b"(define mesh 1)\n", ArtifactKind::GenericText),
        (b"(0 1 2)\n", ArtifactKind::GenericText),
        (b"(2 30)\n", ArtifactKind::GenericText),
        (b"(100 (0 1))\n", ArtifactKind::GenericText),
        (OPAQUE, ArtifactKind::GenericBinary),
        (HDF5, ArtifactKind::GenericBinary),
    ];
    for (bytes, kind) in cases {
        assert_eq!(
            ArtifactKind::classify("grid.msh", bytes),
            *kind,
            "{}",
            String::from_utf8_lossy(bytes)
        );
    }
}

#[test]
fn kinds_roundtrip_with_stable_labels_and_are_never_merged() {
    for &(kind, label, media_type) in KINDS {
        assert_eq!(kind.as_str(), label);
        assert_eq!(kind.media_type(), media_type);
        assert!(kind.is_binary_non_mergeable(), "{label}");
        assert!(!kind.is_structured_config(), "{label}");

        let artifact = Artifact::new(kind, 4, Hash::of_bytes(b"mesh"), None);
        let json = serde_json::to_value(&artifact).unwrap();
        assert_eq!(json["kind"], label);
        assert_eq!(json["media_type"], media_type);
        assert_eq!(serde_json::from_value::<Artifact>(json).unwrap(), artifact);
    }
}

#[test]
fn artifacts_stored_before_the_new_kinds_remain_readable() {
    for (label, media_type) in [
        ("generic.binary", "application/octet-stream"),
        ("generic.text", "text/plain"),
        ("mesh.vtk", "application/x-vtk"),
    ] {
        let stored = serde_json::json!({
            "type": "artifact",
            "schema_version": 1,
            "kind": label,
            "media_type": media_type,
            "size_bytes": 4,
            "content_hash": Hash::of_bytes(b"mesh"),
        });
        let artifact: Artifact = serde_json::from_value(stored.clone()).unwrap();
        assert_eq!(artifact.kind.as_str(), label);
        assert_eq!(serde_json::to_value(&artifact).unwrap(), stored);
    }
}

#[test]
fn typed_files_survive_add_commit_and_checkout() {
    let temp = tempfile::tempdir().unwrap();
    let repo = TalosRepo::init(temp.path(), true).unwrap();
    let models = temp.path().join("models");
    fs::create_dir(&models).unwrap();
    for (name, bytes, _) in FILES {
        fs::write(models.join(name), bytes).unwrap();
    }

    let reports: BTreeMap<_, _> = add_and_commit(&repo, "Typed files")
        .into_iter()
        .map(|report| (report.path.clone(), report))
        .collect();
    assert_eq!(reports.len(), FILES.len());
    for &(name, bytes, kind) in FILES {
        let report = &reports[&format!("models/{name}")];
        assert_eq!(report.kind, kind, "{name}");
        assert_eq!(report.content_hash, Hash::of_bytes(bytes), "{name}");
        // UGRID has its own opt-in codec, tested separately.
        if kind != ArtifactKind::MeshUgrid {
            assert_eq!(report.encoding, "raw-cdc", "{name}");
        }
    }

    fs::remove_dir_all(&models).unwrap();
    repo.checkout("main", false, true).unwrap();
    for (name, bytes, _) in FILES {
        assert_eq!(&fs::read(models.join(name)).unwrap(), bytes, "{name}");
    }
}

#[test]
fn divergent_gltf_edits_conflict_instead_of_merging_json() {
    let temp = tempfile::tempdir().unwrap();
    let repo = TalosRepo::init(temp.path(), true).unwrap();
    let path = temp.path().join("models/car.gltf");
    fs::create_dir(path.parent().unwrap()).unwrap();

    // The two sides add different keys, which a structured JSON merge would accept.
    let main_edit = br#"{"asset":{"version":"2.0"},"scene":0}"#;
    let other_edit = br#"{"asset":{"version":"2.0"},"nodes":[{}]}"#;
    fs::write(&path, br#"{"asset":{"version":"2.0"}}"#).unwrap();
    add_and_commit(&repo, "Base");
    repo.branch_create("other", None).unwrap();
    fs::write(&path, main_edit).unwrap();
    add_and_commit(&repo, "Main edit");
    repo.checkout("other", false, false).unwrap();
    fs::write(&path, other_edit).unwrap();
    add_and_commit(&repo, "Other edit");

    let merge = repo.merge("main", Some("Fixture")).unwrap();
    assert_eq!(merge.status, "conflict");
    assert_eq!(merge.conflicts.len(), 1);
    assert_eq!(merge.conflicts[0].path, "models/car.gltf");
    assert_eq!(merge.conflicts[0].kind, "binary:cad.gltf");
    assert_eq!(fs::read(&path).unwrap(), other_edit);

    repo.resolve("models/car.gltf", "theirs").unwrap();
    assert_eq!(fs::read(&path).unwrap(), main_edit);
}
