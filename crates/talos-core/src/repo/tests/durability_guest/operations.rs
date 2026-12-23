use super::scenarios::installed_leaf;
use super::*;
use crate::cas::ChunkSink;
use crate::remote::{chunk_key, layout_key, object_key, serve_ssh};

fn add(guest: &Guest, site: &Site, repo: &TalosRepo, bytes: &[u8]) -> Result<Value> {
    site.write("fresh.bin", bytes);
    let content = Hash::of_bytes(bytes);
    let shard = repo.chunks.chunk_path(&content);
    guest.emit(
        "payload",
        json!({
            "path": "fresh.bin", "content": content,
            "fresh_shard": !shard.parent().unwrap().exists()
        }),
    );
    let report = repo
        .add(&["fresh.bin".into()], &AddOptions::default())?
        .remove(0);
    Ok(json!({"artifact": report.artifact_id, "content": report.content_hash}))
}

pub(super) fn add_fresh(guest: &Guest, site: &Site, repo: &TalosRepo) -> Result<Value> {
    add(guest, site, repo, &guest.fixture("fresh.bin"))
}

fn sibling(repo: &TalosRepo) -> Vec<u8> {
    let shards: BTreeSet<[u8; 2]> = repo
        .chunks
        .list_all()
        .unwrap()
        .iter()
        .map(|id| [id.0[0], id.0[1]])
        .collect();
    (0..4_000_000u32)
        .map(|n| format!("sibling {n}\n").into_bytes())
        .find(|bytes| {
            let id = Hash::of_bytes(bytes);
            shards.contains(&[id.0[0], id.0[1]]) && !repo.chunks.exists(&id)
        })
        .expect("no payload shares an existing shard")
}

pub(super) fn add_sibling(guest: &Guest, site: &Site, repo: &TalosRepo) -> Result<Value> {
    let bytes = sibling(repo);
    guest.emit(
        "generated",
        json!({"text": String::from_utf8_lossy(&bytes)}),
    );
    add(guest, site, repo, &bytes)
}

pub(super) fn put_chunk(guest: &Guest, _: &Site, repo: &TalosRepo) -> Result<Value> {
    let stored = repo.chunks.put(&guest.fixture("fresh-small.bin"))?;
    Ok(json!({"chunk": stored.hash}))
}

pub(super) fn adopt_after_failure(guest: &Guest, site: &Site, repo: &TalosRepo) -> Result<Value> {
    let bytes = guest.fixture("fresh-small.bin");
    let trace = Trace::install(&site.base());
    trace.once(Event::SyncDirectory, Action::Fail(5), installed_leaf);
    let error = repo.chunks.put(&bytes).unwrap_err();
    assert!(error
        .storage_failure()
        .is_some_and(|failure| failure.installed()));
    drop(trace);
    put_chunk(guest, site, &site.repo())
}

pub(super) fn replace_layout(guest: &Guest, _: &Site, repo: &TalosRepo) -> Result<Value> {
    let wing = guest.fixture("wing.stl");
    let codecs = repo.config.mesh_codec_config();
    let (_, artifact, encoding, _) =
        repo.ingest_bytes_with_policy("cad/one.stl", &wing, &codecs, true)?;
    assert_ne!(encoding, crate::cas::ENCODING_RAW_CDC);
    let row = repo.index.get_layout(&artifact.content_hash)?.unwrap();
    Ok(json!({"content": artifact.content_hash, "layout": row.layout_id}))
}

pub(super) fn commit_staged(_: &Guest, _: &Site, repo: &TalosRepo) -> Result<Value> {
    Ok(json!({"candidate": commit(repo, "candidate")?}))
}

pub(super) fn commit_with_workspace_change(
    guest: &Guest,
    _: &Site,
    repo: &TalosRepo,
) -> Result<Value> {
    let candidate = repo.transition(|work| {
        work.prepare_bytes("a.txt", &guest.fixture("a.txt"), true, true)?;
        work.apply()?;
        repo.commit_staged(
            "candidate",
            Some("Tester"),
            ActorType::Human,
            vec![],
            None,
            vec![],
        )
    })?;
    Ok(json!({"candidate": candidate}))
}

pub(super) fn push(_: &Guest, _: &Site, repo: &TalosRepo) -> Result<Value> {
    let report = repo.push_local_remote("origin", Some(BRANCH))?;
    Ok(json!({"candidate": report.snapshot_id}))
}

pub(super) fn push_leased(_: &Guest, _: &Site, repo: &TalosRepo) -> Result<Value> {
    let lease = repo.get_ref(&format!("refs/remotes/origin/{BRANCH}"))?;
    let report = repo.push_local_remote_with_lease("origin", Some(BRANCH), lease.as_ref())?;
    Ok(json!({"candidate": report.snapshot_id, "displaced": lease}))
}

pub(super) fn push_tag(_: &Guest, _: &Site, repo: &TalosRepo) -> Result<Value> {
    let report = repo.push_local_remote_tag("origin", TAG)?;
    Ok(json!({"candidate": report.snapshot_id}))
}

pub(super) fn publish_over_ssh(_: &Guest, site: &Site, repo: &TalosRepo) -> Result<Value> {
    let root = site.base().join("ssh");
    let inventory = repo.collect_sync_inventory("HEAD")?;
    let call = |header: Value, payload: &[u8]| {
        let mut request = serde_json::to_vec(&header).unwrap();
        request.push(b'\n');
        request.extend_from_slice(payload);
        serve_ssh(&root, &request)
    };
    let blobs = [
        ("chunk", &inventory.chunks, chunk_key as fn(&Hash) -> String),
        ("layout", &inventory.layouts, layout_key),
        ("object", &inventory.objects, object_key),
    ];
    for (kind, ids, key) in blobs {
        for id in ids {
            let header = json!({"op": "put", "key": key(id)});
            call(header, &repo.export_raw_blob(kind, id)?)?;
        }
    }
    let target = inventory.snapshot_id;
    let header = json!({
        "op": "publish", "name": REMOTE_REF, "expected": null, "target": target, "actor": null
    });
    call(header, &[])?;
    Ok(json!({"candidate": target}))
}

pub(super) fn fetch(_: &Guest, _: &Site, repo: &TalosRepo) -> Result<Value> {
    let report = repo.fetch_local_remote("origin", Some(BRANCH), false)?;
    Ok(json!({"candidate": report.snapshot_id}))
}

pub(super) fn hydrate(_: &Guest, _: &Site, repo: &TalosRepo) -> Result<Value> {
    Ok(json!({"hydrated": repo.hydrate(&["data.bin".into()])?}))
}

pub(super) fn publish_from_scratch(
    guest: &Guest,
    site: &Site,
    source: &TalosRepo,
) -> Result<Value> {
    let scratch = site.base().join("scratch");
    let metadata = scratch.join(".talos");
    fs::create_dir_all(&metadata)?;
    let original = site.work().join(".talos");
    for shared in ["store", "audit"] {
        link_directory(&original.join(shared), &metadata.join(shared))?;
    }
    fs::copy(original.join("config.toml"), metadata.join("config.toml"))?;
    source
        .index
        .connection()
        .execute("VACUUM INTO ?1", [metadata.join("index.sqlite").to_str()])?;
    fs::write(metadata.join("HEAD"), format!("ref: refs/heads/{BRANCH}\n"))?;
    let private = TalosRepo::open(&scratch)?;
    let previous = private.read_head()?.1;
    private.checkout(BRANCH, false, true)?;
    let paths: Vec<String> = baseline::EDITS
        .iter()
        .map(|(path, fixture)| {
            let file = scratch.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, guest.fixture(fixture)).unwrap();
            path.to_string()
        })
        .collect();
    private.add(&paths, &AddOptions::default())?;
    let id = commit(&private, "candidate")?;
    for entry in private.snapshot_tree(&id.to_hex())?.entries {
        let content = private.get_artifact(&entry.artifact_id)?.content_hash;
        source.import_raw_blob(
            "layout",
            &content,
            &private.export_raw_blob("layout", &content)?,
        )?;
    }
    source.index_imported_snapshot(&id)?;
    assert!(source.compare_and_swap_branch_as(
        BRANCH,
        previous.as_ref(),
        &id,
        Some("Tester"),
        "workbench_publish"
    )?);
    Ok(json!({"candidate": id}))
}

#[cfg(unix)]
fn link_directory(from: &Path, to: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(from, to)
}

#[cfg(not(unix))]
fn link_directory(_from: &Path, _to: &Path) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}
