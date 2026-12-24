use std::io::{Read, Seek, SeekFrom, Write};

use super::acquire::{invalid, AcquisitionSpec};
use super::*;
use crate::cas::{serialize_canonical, CONFIRM_BATCH};

struct HeldLayout {
    offset: u64,
    length: usize,
    layout_id: Hash,
}

#[derive(Default)]
struct Spill {
    file: Option<File>,
    end: u64,
    entries: BTreeMap<Hash, HeldLayout>,
}

impl Spill {
    fn push(
        &mut self,
        directory: &Path,
        ceiling: u64,
        content: Hash,
        layout_id: Hash,
        raw: &[u8],
    ) -> Result<()> {
        let end = self
            .end
            .checked_add(raw.len() as u64)
            .filter(|end| *end <= ceiling)
            .ok_or_else(|| invalid("pending layouts exceed the acquisition limit"))?;
        let mut file = match self.file.take() {
            Some(file) => file,
            None => tempfile::tempfile_in(directory)?,
        };
        file.seek(SeekFrom::Start(self.end))?;
        file.write_all(raw)?;
        self.file = Some(file);
        let held = HeldLayout {
            offset: self.end,
            length: raw.len(),
            layout_id,
        };
        self.entries.insert(content, held);
        self.end = end;
        Ok(())
    }

    fn read(&self, held: &HeldLayout) -> Result<Vec<u8>> {
        let mut file = self
            .file
            .as_ref()
            .ok_or_else(|| invalid("pending layouts are no longer available"))?;
        file.seek(SeekFrom::Start(held.offset))?;
        let mut raw = vec![0; held.length];
        file.read_exact(&mut raw)?;
        Ok(raw)
    }
}

pub(super) struct Receiver {
    pub(super) report: SyncReport,
    max_tracked_keys: usize,
    max_layout_bytes: u64,
    winners: BTreeMap<Hash, Option<Hash>>,
    contested: BTreeSet<Hash>,
    unavailable: BTreeSet<Hash>,
    replaced: BTreeSet<Hash>,
    chunks: BTreeMap<Hash, bool>,
    spill: Spill,
}

impl Receiver {
    pub(super) fn new(spec: &AcquisitionSpec) -> Self {
        Self {
            report: SyncReport {
                direction: "fetch".into(),
                remote: spec.remote.clone(),
                branch: spec.branch.clone(),
                snapshot_id: spec.target,
                objects_transferred: 0,
                objects_skipped: 0,
                layouts_transferred: 0,
                layouts_skipped: 0,
                chunks_transferred: 0,
                chunks_skipped: 0,
                lazy_chunks_deferred: 0,
                bytes_transferred: 0,
                bytes_deduplicated: 0,
            },
            max_tracked_keys: spec.limits.max_tracked_keys,
            max_layout_bytes: spec.limits.max_layout_bytes,
            winners: BTreeMap::new(),
            contested: BTreeSet::new(),
            unavailable: BTreeSet::new(),
            replaced: BTreeSet::new(),
            chunks: BTreeMap::new(),
            spill: Spill::default(),
        }
    }

    pub(super) fn release(&mut self) {
        self.spill = Spill::default();
    }

    pub(super) fn tracked(&self) -> usize {
        self.winners.len()
            + self.contested.len()
            + self.unavailable.len()
            + self.replaced.len()
            + self.chunks.len()
    }

    pub(super) fn mark_unavailable(&mut self, chunk: Hash) {
        self.unavailable.insert(chunk);
    }

    pub(super) fn count_object(
        &mut self,
        visits: usize,
        length: usize,
        arrived: bool,
    ) -> Result<()> {
        let skipped = visits - usize::from(arrived);
        if arrived {
            self.report.objects_transferred += 1;
            add_bytes(&mut self.report.bytes_transferred, length as u64)?;
        }
        self.report.objects_skipped += skipped;
        let reused = (length as u64)
            .checked_mul(skipped as u64)
            .ok_or_else(|| invalid("transfer byte count overflow"))?;
        add_bytes(&mut self.report.bytes_deduplicated, reused)
    }

    pub(super) fn count_chunk(&mut self, length: usize) -> Result<()> {
        self.report.chunks_transferred += 1;
        add_bytes(&mut self.report.bytes_transferred, length as u64)
    }

    pub(super) fn inspect_layouts(
        &mut self,
        repo: &TalosRepo,
        contents: &BTreeMap<Hash, (u64, bool)>,
    ) -> Result<BTreeSet<Hash>> {
        let mut probes = BTreeSet::new();
        for (content, (size, defer)) in contents {
            self.winners
                .insert(*content, selected_layout(repo, content)?);
            let Some((layout, length)) = repo.load_transfer_layout(content)? else {
                self.replaced.insert(*content);
                continue;
            };
            require_size(content, &layout, *size)?;
            let missing = if *defer {
                Vec::new()
            } else {
                absent_chunks(repo, &layout)?
            };
            if missing.is_empty() {
                self.reuse_layout(length)?;
            } else {
                self.contested.insert(*content);
                probes.extend(missing);
                self.require_room(probes.len())?;
            }
        }
        Ok(probes)
    }

    pub(super) fn choose_layouts(&mut self, repo: &TalosRepo) -> Result<Vec<Hash>> {
        for content in std::mem::take(&mut self.contested) {
            if selected_layout(repo, &content)? != self.winners[&content] {
                return Err(layout_changed(&content));
            }
            let (layout, length) = repo
                .load_transfer_layout(&content)?
                .ok_or_else(|| TalosError::LayoutNotFound(content.to_hex()))?;
            let missing = absent_chunks(repo, &layout)?;
            if missing.iter().any(|id| self.unavailable.contains(id)) {
                self.replaced.insert(content);
            } else {
                self.reuse_layout(length)?;
            }
        }
        Ok(self.replaced.iter().copied().collect())
    }

    pub(super) fn hold_layout(
        &mut self,
        repo: &TalosRepo,
        content: &Hash,
        size: u64,
        raw: &[u8],
    ) -> Result<()> {
        let layout: Layout = serde_json::from_slice(raw)?;
        if layout.content_hash != *content {
            return Err(TalosError::ContentHashMismatch {
                expected: content.to_hex(),
                actual: layout.content_hash.to_hex(),
            });
        }
        require_size(content, &layout, size)?;
        layout.validate()?;
        let (layout_id, _) = serialize_canonical(&layout)?;
        self.spill.push(
            &repo.common_dir,
            self.max_layout_bytes,
            *content,
            layout_id,
            raw,
        )
    }

    pub(super) fn choose_chunks(
        &mut self,
        repo: &TalosRepo,
        contents: &BTreeMap<Hash, (u64, bool)>,
    ) -> Result<Vec<Hash>> {
        for (content, (_, defer)) in contents {
            if selected_layout(repo, content)? != self.winners[content] {
                return Err(layout_changed(content));
            }
            let layout: Layout = match self.spill.entries.get(content) {
                Some(held) => serde_json::from_slice(&self.spill.read(held)?)?,
                None => repo.load_layout(content)?,
            };
            for chunk in layout.referenced_chunks() {
                *self.chunks.entry(chunk).or_insert(*defer) &= *defer;
            }
            self.require_room(0)?;
        }
        let mut requests = Vec::new();
        for (chunk, defer) in &self.chunks {
            if let Some(length) = repo.stored_chunk_length(chunk)? {
                self.report.chunks_skipped += 1;
                add_bytes(&mut self.report.bytes_deduplicated, length)?;
            } else if *defer {
                self.report.lazy_chunks_deferred += 1;
            } else {
                requests.push(*chunk);
            }
        }
        Ok(requests)
    }

    pub(super) fn install(
        &mut self,
        repo: &TalosRepo,
        objects: &BTreeSet<Hash>,
        promises: Option<&mut Promises>,
    ) -> Result<Proven> {
        for (content, before) in &self.winners {
            if selected_layout(repo, content)? != *before {
                return Err(layout_changed(content));
            }
        }
        let mut required = BTreeSet::new();
        let mut omitted = BTreeSet::new();
        for (chunk, defer) in std::mem::take(&mut self.chunks) {
            if repo.has_raw_blob("chunk", &chunk)? {
                required.insert(chunk);
            } else if defer {
                omitted.insert(chunk);
            } else {
                return Err(TalosError::ChunkNotFound(chunk.to_hex()));
            }
        }
        if let Some(promises) = promises {
            promises.chunks.extend(omitted);
            if !self.spill.entries.is_empty() {
                repo.save_promise_additions(promises)?;
            }
        }
        let mut proven = Proven::default();
        for (content, held) in &self.spill.entries {
            let raw = self.spill.read(held)?;
            repo.import_locked_blob("layout", content, &raw)?;
            if selected_layout(repo, content)? != Some(held.layout_id) {
                return Err(layout_changed(content));
            }
            let layout: Layout = serde_json::from_slice(&raw)?;
            let confirmed = layout.referenced_chunks().into_iter();
            proven
                .chunks
                .extend(confirmed.filter(|chunk| required.contains(chunk)));
            proven.layouts.insert(*content);
            self.report.layouts_transferred += 1;
            add_bytes(&mut self.report.bytes_transferred, raw.len() as u64)?;
        }
        let layouts: BTreeSet<Hash> = self.winners.keys().copied().collect();
        confirm(repo, "chunk", &required, &mut proven.chunks)?;
        confirm(repo, "object", objects, &mut proven.objects)?;
        confirm(repo, "layout", &layouts, &mut proven.layouts)?;
        Ok(proven)
    }

    fn reuse_layout(&mut self, length: u64) -> Result<()> {
        self.report.layouts_skipped += 1;
        add_bytes(&mut self.report.bytes_deduplicated, length)
    }

    fn require_room(&self, extra: usize) -> Result<()> {
        if self.tracked() + extra > self.max_tracked_keys {
            return Err(invalid("history exceeds the acquisition metadata limit"));
        }
        Ok(())
    }
}

fn confirm(
    repo: &TalosRepo,
    kind: &str,
    ids: &BTreeSet<Hash>,
    proven: &mut BTreeSet<Hash>,
) -> Result<()> {
    let unproven: Vec<Hash> = ids.difference(proven).copied().collect();
    for batch in unproven.chunks(CONFIRM_BATCH) {
        repo.confirm_raw_blobs(kind, batch)?;
    }
    proven.extend(unproven);
    Ok(())
}

fn selected_layout(repo: &TalosRepo, content: &Hash) -> Result<Option<Hash>> {
    Ok(repo.index.get_layout(content)?.map(|row| row.layout_id))
}

fn absent_chunks(repo: &TalosRepo, layout: &Layout) -> Result<Vec<Hash>> {
    let mut missing = Vec::new();
    for chunk in layout.referenced_chunks() {
        if !repo.has_raw_blob("chunk", &chunk)? {
            missing.push(chunk);
        }
    }
    Ok(missing)
}

fn require_size(content: &Hash, layout: &Layout, size: u64) -> Result<()> {
    if layout.size_bytes != size {
        return Err(invalid(format!(
            "layout size does not match artifact {content}"
        )));
    }
    Ok(())
}

fn layout_changed(content: &Hash) -> TalosError {
    invalid(format!(
        "layout for {content} changed during the transfer; retry the fetch"
    ))
}

fn add_bytes(total: &mut u64, bytes: u64) -> Result<()> {
    *total = total
        .checked_add(bytes)
        .ok_or_else(|| invalid("transfer byte count overflow"))?;
    Ok(())
}
