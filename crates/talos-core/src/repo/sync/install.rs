use super::acquire::invalid;
use super::*;
use crate::cas::durability::{checkpoint, Event, GroupInstall};
use crate::cas::store::verify_frame;

impl TalosRepo {
    pub const INSTALL_PAGE_KEYS: usize = 64;
    pub const INSTALL_PAGE_BYTES: usize = 16 << 20;

    pub fn install_chunk_page(&self, records: &[(Hash, &[u8])]) -> Result<GroupInstall> {
        if records.is_empty() || records.len() > Self::INSTALL_PAGE_KEYS {
            return Err(invalid(format!(
                "install between 1 and {} chunks at once",
                Self::INSTALL_PAGE_KEYS
            )));
        }
        let total = records.iter().fold(0_usize, |total, (_, framed)| {
            total.saturating_add(framed.len())
        });
        if total > Self::INSTALL_PAGE_BYTES {
            return Err(invalid(format!(
                "install at most {} chunk bytes at once",
                Self::INSTALL_PAGE_BYTES
            )));
        }
        let mut seen = BTreeSet::new();
        if let Some((hash, _)) = records.iter().find(|(hash, _)| !seen.insert(*hash)) {
            return Err(invalid(format!("duplicate chunk key {hash}")));
        }
        let members: Vec<(PathBuf, &[u8])> = records
            .iter()
            .map(|(hash, framed)| (self.chunks.chunk_path(hash), *framed))
            .collect();
        let _guard = self.write_lock()?;
        let page = self
            .chunks
            .immutable_root()
            .put_group(&members, |index, framed| {
                verify_frame(framed, &records[index].0)
            })?;
        if page.is_ok() {
            for (path, _) in &members {
                checkpoint(Event::ChunkStored, path)?;
            }
        }
        Ok(page)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use super::*;
    use crate::cas::durability::trace::{Action, Outcome, Trace};

    fn repository() -> (tempfile::TempDir, TalosRepo) {
        let dir = tempfile::tempdir().unwrap();
        let repo = TalosRepo::init(dir.path().join("work"), true).unwrap();
        (dir, repo)
    }

    fn chunk(bytes: &[u8]) -> (Hash, Vec<u8>) {
        (Hash::of_bytes(bytes), [&[0_u8][..], bytes].concat())
    }

    fn borrowed(records: &[(Hash, Vec<u8>)]) -> Vec<(Hash, &[u8])> {
        records
            .iter()
            .map(|(hash, framed)| (*hash, framed.as_slice()))
            .collect()
    }

    #[test]
    fn page_limits_are_checked_before_any_storage_step() {
        let (_dir, repo) = repository();
        let trace = Trace::install(&repo.root);
        let small: Vec<_> = (0_u32..65)
            .map(|value| chunk(&value.to_le_bytes()))
            .collect();
        let full = chunk(&vec![0; TalosRepo::INSTALL_PAGE_BYTES - 1]);
        let repeated = [small[0].clone(), small[1].clone(), small[0].clone()];
        let oversized = [full.clone(), small[0].clone()];
        for refused in [&small[..0], &small[..], &repeated[..], &oversized[..]] {
            let error = repo.install_chunk_page(&borrowed(refused)).unwrap_err();
            assert!(matches!(error, TalosError::InvalidOperation(_)));
        }
        assert!(trace.take().is_empty());
        for accepted in [&small[..64], std::slice::from_ref(&full)] {
            let stored = repo.install_chunk_page(&borrowed(accepted)).unwrap();
            assert_eq!(stored, Ok(vec![true; accepted.len()]));
        }
    }

    #[test]
    fn the_write_lock_is_held_until_the_page_is_confirmed() {
        let (_dir, repo) = repository();
        let trace = Trace::install(&repo.root);
        let held = Arc::new(AtomicUsize::new(0));
        let events = [
            Event::Install,
            Event::GroupInstalled,
            Event::GroupConfirmed,
            Event::ChunkStored,
        ];
        for event in events {
            let (lock, held) = (repo.common_dir.join("write.lock"), held.clone());
            let probe = move || {
                let file = File::open(&lock).unwrap();
                if fs2::FileExt::try_lock_exclusive(&file).is_err() {
                    held.fetch_add(1, Ordering::Relaxed);
                }
            };
            trace.once(event, Action::After(Arc::new(probe)), |_| true);
        }
        let mut records = vec![chunk(b"one"), chunk(b"two")];
        let stored = repo.install_chunk_page(&borrowed(&records)).unwrap();
        assert_eq!(stored, Ok(vec![true, true]));
        assert_eq!(held.load(Ordering::Relaxed), events.len());
        drop(repo.write_lock().unwrap());

        let acknowledged = |trace: &Trace| {
            trace
                .take()
                .iter()
                .filter(|record| record.outcome == Outcome::Succeeded)
                .skip_while(|record| record.event != Event::GroupConfirmed)
                .filter(|record| record.event == Event::ChunkStored)
                .count()
        };
        assert_eq!(acknowledged(&trace), 2);
        records.push((Hash::of_bytes(b"three"), b"\0damaged".to_vec()));
        let rejection = repo
            .install_chunk_page(&borrowed(&records))
            .unwrap()
            .unwrap_err();
        assert_eq!((rejection.index, rejection.conflict), (2, false));
        assert_eq!(acknowledged(&trace), 0);
    }
}
