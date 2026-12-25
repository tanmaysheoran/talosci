use super::*;

const ENCODING: &str = "adaptive-streams-v1";

/// A solver-like file: a short header, then smooth 3-component vectors in single precision.
fn field(edit: usize) -> Vec<u8> {
    let mut out = b"SOLVER RESULT v1\n".to_vec();
    for i in 0..60_000usize {
        let shift = if (edit * 1_000..edit * 1_000 + 40).contains(&i) {
            0.25
        } else {
            0.0
        };
        let at = i as f32 * 0.001;
        for value in [at.sin() + shift, at * 0.5, (at * 0.3).cos() * 20.0] {
            out.extend(value.to_le_bytes());
        }
    }
    out
}

/// A raw stream as stock zlib writes it, which is what CAD tools link against.
fn deflate(raw: &[u8], level: i32) -> Vec<u8> {
    use libz_sys as z;
    let mut out = vec![0; raw.len() + 1_024];
    let mut state = Box::new(std::mem::MaybeUninit::<z::z_stream>::zeroed());
    unsafe {
        let size = std::mem::size_of::<z::z_stream>() as i32;
        let stream = state.as_mut_ptr();
        let status = z::deflateInit2_(stream, level, 8, -15, 8, 0, z::zlibVersion(), size);
        assert_eq!(status, z::Z_OK);
        (*stream).next_in = raw.as_ptr().cast_mut();
        (*stream).avail_in = raw.len() as u32;
        (*stream).next_out = out.as_mut_ptr();
        (*stream).avail_out = out.len() as u32;
        assert_eq!(z::deflate(stream, z::Z_FINISH), z::Z_STREAM_END);
        let left = (*stream).avail_out as usize;
        z::deflateEnd(stream);
        out.truncate(out.len() - left);
    }
    out
}

fn model(edit: usize) -> Vec<u8> {
    let mut out = String::new();
    for i in 0..9_000usize {
        let z = if i == edit { 7 } else { i * i % 977 };
        out += &format!(
            "<vertex x=\"{}\" y=\"{}\" z=\"{z}\"/>\n",
            i * 37 % 1_013,
            i % 89
        );
    }
    out.into_bytes()
}

/// An archive of deflated members whose declared method is irrelevant to storage.
fn package(edit: usize, time: u16) -> Vec<u8> {
    let members = [
        ("3D/3dmodel.model".to_string(), deflate(&model(edit), 6)),
        ("Metadata/thumbnail.png".into(), noise(8, 30_000)),
        ("Metadata/settings.config".into(), deflate(&model(1), 1)),
    ];
    zip(&members, time)
}

/// A STEP file. `inserted` adds one entity near the start, which renumbers all later ones.
fn step(inserted: bool) -> Vec<u8> {
    let mut out = String::from(
        "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION((''),'2;1');\nFILE_NAME('','',(''),(''),'','','');\n\
         FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n",
    );
    let mut id = 1;
    for i in 0..12_000 {
        if inserted && i == 50 {
            out += &format!("#{id} = CARTESIAN_POINT('new',(1.5,2.5,3.5));\n");
            id += 1;
        }
        let (x, y) = (i * 37 % 1_013, i * i % 877);
        out += &format!("#{id} = CARTESIAN_POINT('',({x}.25,{y}.5,{}.));\n", i % 89);
        out += &format!("#{} = VERTEX_POINT('',#{id});\n", id + 1);
        id += 2;
    }
    out.push_str("ENDSEC;\nEND-ISO-10303-21;\n");
    out.into_bytes()
}

/// A glTF scene with its vertex buffer embedded as Base64.
fn scene(edit: usize) -> Vec<u8> {
    let buffer = field(edit);
    let mut out = String::from(r#"{"asset":{"version":"2.0"},"buffers":[{"uri":"data:;base64,"#);
    for group in buffer.chunks(3) {
        let bits = group
            .iter()
            .fold(0u32, |bits, &byte| bits << 8 | u32::from(byte));
        let bits = bits << (8 * (3 - group.len()));
        for (i, shift) in [18, 12, 6, 0].into_iter().enumerate() {
            out.push(match (bits >> shift & 63) as u8 {
                _ if i > group.len() => '=',
                value @ 0..=25 => (b'A' + value) as char,
                value @ 26..=51 => (b'a' + value - 26) as char,
                value @ 52..=61 => (b'0' + value - 52) as char,
                62 => '+',
                _ => '/',
            });
        }
    }
    out.push_str(r#""}]}"#);
    out.into_bytes()
}

const NAMES: [&str; 4] = ["case.sim", "part.3mf", "part.step", "scene.gltf"];

fn revisions(kind: &str) -> [Vec<u8>; 2] {
    match kind {
        "case.sim" => [field(0), field(20)],
        "part.step" => [step(false), step(true)],
        "scene.gltf" => [scene(0), scene(20)],
        _ => [package(100, 1), package(4_000, 2)],
    }
}

#[test]
fn separated_streams_store_less_and_restore_every_revision() {
    for name in NAMES {
        let temp = tempfile::tempdir().unwrap();
        let repo = adaptive(temp.path());
        let plain = self::repo(&temp.path().join("plain"), |config| {
            config.codec.adaptive = Some(false)
        });
        let revisions = revisions(name);
        let reports: Vec<_> = revisions
            .iter()
            .map(|bytes| {
                let report = save(&repo, name, bytes);
                assert_eq!(report.encoding, ENCODING, "{name}");
                assert_eq!(report.artifact_id, save(&plain, name, bytes).artifact_id);
                report
            })
            .collect();
        let cost = |repo: &TalosRepo| {
            let layouts = reports.iter().map(|report| {
                let layout = repo.load_layout(&report.content_hash).unwrap();
                serde_json::to_vec(&layout).unwrap().len() as u64
            });
            layouts.sum::<u64>() + frames(repo, &stored(repo))
        };
        let (new, whole) = (cost(&repo), cost(&plain));
        println!("{name}: separated {new}, ordinary {whole}");
        assert!(new * 10 < whole * 9, "{name}: {new} {whole}");
        for (report, bytes) in reports.iter().zip(&revisions) {
            let id = report.content_hash.to_hex();
            assert!(&repo.read_artifact_bytes(&report.artifact_id).unwrap() == bytes);
            assert!(repo.mesh_verify(&id).unwrap().ok);
            assert_eq!(repo.mesh_inspect(&id).unwrap().encoding, ENCODING);
        }
        fs::remove_file(repo.root().join(name)).unwrap();
        repo.checkout("main", false, true).unwrap();
        assert!(fs::read(repo.root().join(name)).unwrap() == revisions[1]);
        assert!(TalosRepo::fsck(repo.root()).unwrap().errors.is_empty());
    }
}

#[test]
fn only_qualified_families_adapt_by_default() {
    for (setting, expected) in [
        (None, [ENCODING, "raw-cdc"]),
        (Some(false), ["raw-cdc", "raw-cdc"]),
        (Some(true), [ENCODING, ENCODING]),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let repo = repo(temp.path(), |config| config.codec.adaptive = setting);
        let encodings = ["part.step", "part.3mf"].map(|name| {
            let bytes = &revisions(name)[0];
            let report = save(&repo, name, bytes);
            assert_eq!(
                &repo.read_artifact_bytes(&report.artifact_id).unwrap(),
                bytes
            );
            report.encoding
        });
        assert_eq!(encodings, expected, "{setting:?}");
    }
}

#[test]
fn separated_layouts_do_not_depend_on_the_thread_count() {
    for name in NAMES {
        let bytes = &revisions(name)[0];
        let layouts = [1, 2, 8].map(|threads| {
            let pool = rayon::ThreadPoolBuilder::new().num_threads(threads);
            pool.build().unwrap().install(|| {
                let temp = tempfile::tempdir().unwrap();
                let repo = adaptive(temp.path());
                let report = add(&repo, name, bytes, &AddOptions::default());
                repo.load_layout(&report.content_hash).unwrap()
            })
        });
        assert_eq!(layouts[0], layouts[1], "{name}");
        assert_eq!(layouts[0], layouts[2], "{name}");
    }
}

#[test]
fn damaged_streams_are_reported_and_never_published() {
    let bytes = &revisions("part.3mf")[0];
    let temp = tempfile::tempdir().unwrap();
    let repo = adaptive(temp.path());
    let report = save(&repo, "part.3mf", bytes);
    let layout = repo.load_layout(&report.content_hash).unwrap();
    for chunk in BTreeSet::from_iter(layout.referenced_chunks()) {
        let path = repo.chunks().chunk_path(&chunk);
        let good = fs::read(&path).unwrap();
        let mut bad = good.clone();
        *bad.last_mut().unwrap() ^= 1;
        for damage in [Some(&bad), None] {
            fs::remove_file(&path).unwrap();
            if let Some(bytes) = damage {
                fs::write(&path, bytes).unwrap();
            }
            assert!(repo.read_artifact_bytes(&report.artifact_id).is_err());
            let _ = fs::remove_file(repo.root().join("part.3mf"));
            let restored = repo.materialize_artifact_to_path(&report.artifact_id, "part.3mf");
            assert!(restored.is_err());
            assert!(!repo.root().join("part.3mf").exists());
            assert!(!TalosRepo::fsck(repo.root()).unwrap().errors.is_empty());
            if damage.is_none() {
                fs::write(&path, &good).unwrap();
            }
        }
    }
    assert!(TalosRepo::fsck(repo.root()).unwrap().errors.is_empty());
}

#[test]
fn separated_layouts_survive_gc_push_and_lazy_clones() {
    let temp = tempfile::tempdir().unwrap();
    let mut repo = adaptive(&temp.path().join("source"));
    let files = ["case.sim", "part.3mf"].map(|name| (name, revisions(name)[0].clone()));
    let deferred = AddOptions {
        lazy: true,
        ..AddOptions::default()
    };
    let hashes = files
        .each_ref()
        .map(|(name, bytes)| add(&repo, name, bytes, &deferred).content_hash);
    commit(&repo);
    repo.chunks().put(b"orphan").unwrap();
    assert_eq!(repo.gc(false).unwrap().chunks_removed, 1);
    let url = format!("file://{}", temp.path().join("remote").display());
    repo.remote_add("origin", &url, None, None).unwrap();
    repo.push_local_remote("origin", None).unwrap();
    for lazy in [false, true] {
        let root = temp.path().join(format!("clone-{lazy}"));
        let (clone, _) = TalosRepo::clone_local_remote(&url, root, "main", lazy).unwrap();
        if lazy {
            assert_eq!(clone.hydrate(&[]).unwrap().len(), files.len());
        }
        for ((name, bytes), hash) in files.iter().zip(&hashes) {
            assert!(&fs::read(clone.root().join(name)).unwrap() == bytes);
            let layout = clone.load_layout(hash).unwrap();
            assert_eq!(layout, repo.load_layout(hash).unwrap());
            assert_eq!(layout.encoding_name(), ENCODING);
        }
        assert!(TalosRepo::fsck(clone.root()).unwrap().errors.is_empty());
    }
}

#[test]
fn openfoam_bases_stay_readable_as_ordinary_streams() {
    let temp = tempfile::tempdir().unwrap();
    let repo = adaptive(temp.path());
    fs::create_dir_all(repo.root().join("constant/polyMesh")).unwrap();
    let bytes = field(0);
    let mesh = save(&repo, "constant/polyMesh/points", &bytes);
    assert_eq!(mesh.encoding, "raw-cdc");
    let other = save(&repo, "constant/points", &field(3));
    assert_eq!(other.encoding, ENCODING);
}
