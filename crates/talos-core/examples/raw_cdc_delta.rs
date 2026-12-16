//! Measure raw-file FastCDC chunk storage for a base and target.

use memmap2::Mmap;
use std::{collections::HashSet, env, error::Error, fs::File, path::Path};
use talos_core::cas::{chunk_ranges, ChunkSink, FsChunkStore, Hash};

fn measure(
    label: &str,
    path: &Path,
    store: &FsChunkStore,
    seen: &mut HashSet<Hash>,
) -> Result<(), Box<dyn Error>> {
    let file = File::open(path)?;
    // SAFETY: Inputs must remain unchanged while the example runs.
    let mmap = if file.metadata()?.len() == 0 {
        None
    } else {
        Some(unsafe { Mmap::map(&file)? })
    };
    let data = mmap.as_deref().unwrap_or_default();

    let mut unique = HashSet::new();
    let mut standalone_bytes = 0;
    let mut incremental_bytes = 0;
    let mut reused = 0;
    for range in chunk_ranges(data) {
        let bytes = &data[range.offset..range.offset + range.length];
        let hash = Hash::of_bytes(bytes);
        if !unique.insert(hash) {
            continue;
        }
        // Frame reused chunks too, to measure this file's standalone size.
        let chunk = store.put(bytes)?;
        let size = store.disk_size(&chunk.hash)?;
        standalone_bytes += size;
        if seen.insert(hash) {
            incremental_bytes += size;
        } else {
            reused += 1;
        }
        store.delete(&chunk.hash)?;
    }
    println!(
        "{label}: input_bytes={} unique_chunks={} standalone_framed_bytes={standalone_bytes} \
         incremental_framed_bytes={incremental_bytes} unique_reused_from_baseline={reused}",
        data.len(),
        unique.len()
    );
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let [base, target] = args.as_slice() else {
        return Err("usage: raw_cdc_delta <base> <target>".into());
    };
    let temp = tempfile::tempdir()?;
    let store = FsChunkStore::new(temp.path())?;
    let mut seen = HashSet::new();
    measure("base", Path::new(base), &store, &mut seen)?;
    measure("target", Path::new(target), &store, &mut seen)?;
    Ok(())
}
