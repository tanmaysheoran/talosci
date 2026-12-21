use super::*;

pub fn push_to_backend(
    repo: &TalosRepo,
    backend: &dyn RemoteBackend,
    remote_name: &str,
    branch: &str,
) -> Result<SyncReport> {
    push_to_backend_with_lease(repo, backend, remote_name, branch, None)
}

pub fn push_to_backend_with_lease(
    repo: &TalosRepo,
    backend: &dyn RemoteBackend,
    remote_name: &str,
    branch: &str,
    lease: Option<&Hash>,
) -> Result<SyncReport> {
    push_branch(repo, backend, remote_name, branch, branch, lease)
}

pub(crate) fn push_branch(
    repo: &TalosRepo,
    backend: &dyn RemoteBackend,
    remote_name: &str,
    source: &str,
    branch: &str,
    lease: Option<&Hash>,
) -> Result<SyncReport> {
    let source = source.strip_prefix("refs/heads/").unwrap_or(source);
    let local = format!("refs/heads/{source}");
    validate_ref(&local)?;
    let branch = branch.strip_prefix("refs/heads/").unwrap_or(branch);
    let ref_name = format!("refs/heads/{branch}");
    validate_ref(&ref_name)?;
    if !backend.supports_conditional_refs() {
        return Err(TalosError::InvalidOperation(
            "remote does not support conditional ref updates".into(),
        ));
    }
    if lease.is_some() && matches!(branch, "main" | "master") {
        return Err(TalosError::InvalidOperation(format!(
            "force-with-lease is disabled on protected branch '{branch}'"
        )));
    }
    let _transfer_lock = repo.sync_write_lock()?;
    let tracking_before = repo.get_ref(&format!("refs/remotes/{remote_name}/{branch}"))?;
    let expected = backend.get_ref(&ref_name)?;
    if lease.is_some() && expected.as_ref() != lease {
        return Err(TalosError::InvalidOperation(format!(
            "stale lease for '{branch}'"
        )));
    }

    let inventory = repo.collect_sync_inventory(&local)?;
    repo.validate_snapshot(&inventory.snapshot_id.to_hex(), "push")?;
    if lease.is_none() && expected.is_some_and(|tip| !inventory.snapshots.contains(&tip)) {
        return Err(TalosError::InvalidOperation(format!(
            "remote branch '{branch}' has history absent from the push; fetch and integrate it first"
        )));
    }

    let report = upload_inventory(repo, backend, remote_name, branch, &inventory)?;

    let replacement_actor = lease.map(|_| repo.effective_author());
    backend.compare_and_swap_ref(
        &ref_name,
        expected.as_ref(),
        &inventory.snapshot_id,
        replacement_actor.as_deref(),
    )?;
    repo.record_remote_ref(
        remote_name,
        branch,
        tracking_before.as_ref(),
        &inventory.snapshot_id,
    )?;
    Ok(report)
}

pub(crate) fn upload_inventory(
    repo: &TalosRepo,
    backend: &dyn RemoteBackend,
    remote_name: &str,
    name: &str,
    inventory: &SyncInventory,
) -> Result<SyncReport> {
    let mut report = SyncReport {
        direction: "push".into(),
        remote: remote_name.into(),
        branch: name.into(),
        snapshot_id: inventory.snapshot_id,
        objects_transferred: 0,
        objects_skipped: 0,
        layouts_transferred: 0,
        layouts_skipped: 0,
        chunks_transferred: 0,
        chunks_skipped: 0,
        lazy_chunks_deferred: 0,
        bytes_transferred: 0,
        bytes_deduplicated: 0,
    };

    for (kind, hashes, key, transferred, skipped) in [
        (
            "chunk",
            &inventory.chunks,
            chunk_key as fn(&Hash) -> String,
            &mut report.chunks_transferred,
            &mut report.chunks_skipped,
        ),
        (
            "layout",
            &inventory.layouts,
            layout_key,
            &mut report.layouts_transferred,
            &mut report.layouts_skipped,
        ),
        (
            "object",
            &inventory.objects,
            object_key,
            &mut report.objects_transferred,
            &mut report.objects_skipped,
        ),
    ] {
        for hash in hashes {
            let remote_key = key(hash);
            if backend.exists(&remote_key)? {
                *skipped += 1;
                if repo.has_raw_blob(kind, hash)? {
                    report.bytes_deduplicated += repo.export_raw_blob(kind, hash)?.len() as u64;
                }
                continue;
            }
            if !repo.has_raw_blob(kind, hash)? {
                return Err(TalosError::InvalidOperation(format!(
                    "required {kind} {hash} is unavailable locally and on the remote"
                )));
            }
            let raw = repo.export_raw_blob(kind, hash)?;
            backend.put(&remote_key, &raw)?;
            *transferred += 1;
            report.bytes_transferred += raw.len() as u64;
        }
    }

    Ok(report)
}
