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
    repo.record_tracking_ref(
        remote_name,
        branch,
        tracking_before.as_ref(),
        &inventory.snapshot_id,
        &crate::repo::Proven::default(),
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
    use crate::cas::Layout;
    use std::collections::{btree_map::Entry, BTreeSet};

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

    let mut chunks_needed = BTreeSet::new();
    let mut skipped_chunks = BTreeMap::<Hash, u8>::new();
    let mut reused = BTreeSet::new();
    let mut layouts_to_upload = Vec::new();

    for content_hash in &inventory.layouts {
        let (local_layout, local_length) = repo
            .load_transfer_layout(content_hash)?
            .ok_or_else(|| TalosError::LayoutNotFound(content_hash.to_hex()))?;
        let remote_key = layout_key(content_hash);
        if backend.exists(&remote_key)? {
            let raw = backend.get(&remote_key)?;
            let remote_layout: Layout = serde_json::from_slice(&raw)?;
            if remote_layout.content_hash != *content_hash
                || remote_layout.size_bytes != local_layout.size_bytes
            {
                return Err(TalosError::InvalidOperation(format!(
                    "remote layout metadata mismatch for {content_hash}"
                )));
            }
            remote_layout.validate()?;
            for chunk in remote_layout.referenced_chunks() {
                if backend.exists(&chunk_key(&chunk))? {
                    if let Entry::Vacant(count) = skipped_chunks.entry(chunk) {
                        count.insert(1);
                        reused.insert(chunk_key(&chunk));
                        report.chunks_skipped += 1;
                    }
                } else if repo.has_raw_blob("chunk", &chunk)? {
                    chunks_needed.insert(chunk);
                } else {
                    return Err(TalosError::InvalidOperation(format!(
                        "required chunk {chunk} for remote layout {content_hash} is unavailable locally and on the remote"
                    )));
                }
            }
            reused.insert(remote_key);
            report.layouts_skipped += 1;
            add_bytes(&mut report.bytes_deduplicated, local_length)?;
        } else {
            for chunk in local_layout.referenced_chunks() {
                if !skipped_chunks.contains_key(&chunk) {
                    chunks_needed.insert(chunk);
                }
            }
            layouts_to_upload.push(*content_hash);
        }
    }

    for hash in &chunks_needed {
        let remote_key = chunk_key(hash);
        if backend.exists(&remote_key)? {
            reused.insert(remote_key);
            report.chunks_skipped += 1;
            *skipped_chunks.entry(*hash).or_default() += 1;
            continue;
        }
        if !repo.has_raw_blob("chunk", hash)? {
            return Err(TalosError::InvalidOperation(format!(
                "required chunk {hash} is unavailable locally and on the remote"
            )));
        }
        let raw = repo.export_raw_blob("chunk", hash)?;
        backend.put(&remote_key, &raw)?;
        report.chunks_transferred += 1;
        add_bytes(&mut report.bytes_transferred, raw.len() as u64)?;
    }

    for (hash, count) in skipped_chunks {
        if let Some(length) = repo.stored_chunk_length(&hash)? {
            for _ in 0..count {
                add_bytes(&mut report.bytes_deduplicated, length)?;
            }
        }
    }

    for content_hash in layouts_to_upload {
        let remote_key = layout_key(&content_hash);
        let raw = repo.export_raw_blob("layout", &content_hash)?;
        backend.put(&remote_key, &raw)?;
        report.layouts_transferred += 1;
        add_bytes(&mut report.bytes_transferred, raw.len() as u64)?;
    }

    for hash in &inventory.objects {
        let remote_key = object_key(hash);
        if backend.exists(&remote_key)? {
            reused.insert(remote_key);
            report.objects_skipped += 1;
            if let Some(length) = repo.stored_object_length(hash)? {
                add_bytes(&mut report.bytes_deduplicated, length)?;
            }
            continue;
        }
        if !repo.has_raw_blob("object", hash)? {
            return Err(TalosError::InvalidOperation(format!(
                "required object {hash} is unavailable locally and on the remote"
            )));
        }
        let raw = repo.export_raw_blob("object", hash)?;
        backend.put(&remote_key, &raw)?;
        report.objects_transferred += 1;
        add_bytes(&mut report.bytes_transferred, raw.len() as u64)?;
    }

    backend.confirm_all_for_publication(&reused.into_iter().collect::<Vec<_>>())?;
    Ok(report)
}

pub(super) fn add_bytes(total: &mut u64, length: u64) -> Result<()> {
    *total = total
        .checked_add(length)
        .ok_or_else(|| TalosError::InvalidOperation("transfer byte count overflows".into()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_byte_count_overflow_is_an_error_that_keeps_the_total() {
        let mut total = u64::MAX - 1;
        add_bytes(&mut total, 1).unwrap();
        assert!(add_bytes(&mut total, 1).is_err());
        assert_eq!(total, u64::MAX);
    }
}
