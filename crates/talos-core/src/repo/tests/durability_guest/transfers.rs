use super::*;

fn edits(guest: &Guest) -> (TalosRepo, Vec<Hash>) {
    let source = guest.site("ahead").repo();
    let mut chunks = BTreeSet::new();
    for (_, name) in baseline::EDITS {
        let content = Hash::of_bytes(&guest.fixture(name));
        chunks.extend(source.load_layout(&content).unwrap().referenced_chunks());
    }
    assert!((2..=64).contains(&chunks.len()));
    (source, chunks.into_iter().collect())
}

pub(super) fn members(guest: &Guest) -> usize {
    edits(guest).1.len()
}

pub(super) fn install(guest: &Guest, _: &Site, repo: &TalosRepo) -> Result<Value> {
    let (source, chunks) = edits(guest);
    let frames = chunks
        .iter()
        .map(|id| source.export_raw_blob("chunk", id))
        .collect::<Result<Vec<_>>>()?;
    let page: Vec<_> = chunks
        .iter()
        .copied()
        .zip(frames.iter().map(Vec::as_slice))
        .collect();
    let installed = repo.install_chunk_page(&page)?.unwrap();
    assert_eq!(installed.len(), page.len());
    Ok(json!({"chunks": chunks}))
}

pub(super) fn publish(guest: &Guest, site: &Site, repo: &TalosRepo) -> Result<Value> {
    install(guest, site, repo)?;
    let source = guest.site("ahead").repo();
    let incoming = source.collect_sync_inventory("HEAD")?;
    for (kind, ids) in [("layout", &incoming.layouts), ("object", &incoming.objects)] {
        for id in ids {
            if !repo.has_raw_blob(kind, id)? {
                repo.import_raw_blob(kind, id, &source.export_raw_blob(kind, id)?)?;
            }
        }
    }
    let target = incoming.snapshot_id;
    let plan = repo.preflight_publication(&target.to_hex())?;
    assert_eq!(plan.missing, None);
    let inventory = plan.inventory;
    assert_eq!(inventory.snapshot_id, target);
    for (kind, ids) in [
        ("chunk", &inventory.chunks),
        ("layout", &inventory.layouts),
        ("object", &inventory.objects),
    ] {
        repo.confirm_raw_blobs(kind, ids)?;
    }
    for id in inventory.snapshots {
        let snapshot: Snapshot = repo.objects.get(&id)?;
        for did in snapshot.derivations {
            repo.index_imported_derivation(&did)?;
        }
        repo.index_imported_snapshot(&id)?;
    }
    let old = repo.read_head()?.1.unwrap();
    assert!(matches!(
        repo.publish_hosted_branch(BRANCH, Some(&old), &target, "Tester", false)?,
        HostedPublication::Published
    ));
    repo.record_push("Tester", BRANCH, Some(&old.to_hex()), &target.to_hex())?;
    Ok(json!({"candidate": target}))
}

pub(super) fn check_chunks(
    guest: &Guest,
    repo: &TalosRepo,
    verified: &mut expectations::Verified,
    required: bool,
) {
    let (source, chunks) = edits(guest);
    for id in chunks {
        if !required && !repo.has_raw_blob("chunk", &id).unwrap() {
            continue;
        }
        let bytes = repo.chunks.get(&id).unwrap();
        assert_eq!(bytes, source.chunks.get(&id).unwrap());
        assert_eq!(
            repo.chunks.get_framed(&id).unwrap(),
            source.chunks.get_framed(&id).unwrap()
        );
        verified.files += 1;
        verified.bytes += bytes.len();
    }
}

pub(super) fn check_index(guest: &Guest, repo: &TalosRepo, base: &Value, state: &Value) {
    let source = guest.site("ahead").repo();
    let mut allowed = base.clone();
    let first = baseline::EDITS
        .iter()
        .map(|(_, name)| Hash::of_bytes(&guest.fixture(name)))
        .min()
        .unwrap();
    let layout = source.index.get_layout(&first).unwrap().unwrap().layout_id;
    allowed["layouts"][first.to_hex()] = json!(layout);
    assert_eq!(state, &allowed);
    assert_eq!(
        repo.load_layout(&first).unwrap(),
        source.load_layout(&first).unwrap()
    );
}

pub(super) fn acquire(_: &Guest, site: &Site, repo: &TalosRepo) -> Result<Value> {
    let source = site.repo();
    let target = source.read_head()?.1.unwrap();
    let mut handle = repo.start_acquisition(AcquisitionSpec {
        remote: "origin".into(),
        branch: BRANCH.into(),
        target,
        expected: None,
        selection: AcquisitionSelection::Full { lazy: false },
        limits: AcquisitionLimits::default(),
    })?;
    loop {
        match handle.next_requests(repo)? {
            AcquisitionRequest::Probe(keys) => {
                let presence = keys
                    .iter()
                    .map(|key| source.has_raw_blob(key.kind.as_str(), &key.hash))
                    .collect::<Result<Vec<_>>>()?;
                handle.accept_probe(repo, &presence)?;
            }
            AcquisitionRequest::Read(keys) => {
                let payloads = keys
                    .iter()
                    .map(|key| source.export_raw_blob(key.kind.as_str(), &key.hash))
                    .collect::<Result<Vec<_>>>()?;
                let page: Vec<_> = keys
                    .into_iter()
                    .zip(payloads.iter().map(Vec::as_slice))
                    .collect();
                handle.accept_page(repo, &page)?;
            }
            AcquisitionRequest::Ready => break,
        }
    }
    Ok(json!({"candidate": handle.finish(repo)?.snapshot_id}))
}
