//! Measure raw FastCDC chunk storage for a base and target file or directory.

use memmap2::Mmap;
use std::{
    collections::{hash_map::Entry, HashMap, HashSet},
    env,
    error::Error,
    fs::{self, File},
    path::{Path, PathBuf},
};
use talos_core::cas::{chunk_ranges, ChunkSink, FsChunkStore, Hash};
use walkdir::WalkDir;

#[derive(Default)]
struct Totals {
    input: usize,
    unique: usize,
    standalone: u64,
    new_chunks: usize,
    incremental: u64,
    reused: usize,
}

impl Totals {
    fn print(&self, label: &str) {
        println!(
            "{label}: input_bytes={} unique_chunks={} standalone_framed_bytes={} \
             incremental_framed_bytes={} unique_reused_from_baseline={} incremental_unique_chunks={}",
            self.input, self.unique, self.standalone, self.incremental, self.reused, self.new_chunks
        );
    }
}

fn measure(
    label: &str,
    path: &Path,
    store: &FsChunkStore,
    sizes: &mut HashMap<Hash, u64>,
    baseline: &HashSet<Hash>,
) -> Result<(), Box<dyn Error>> {
    let metadata = fs::symlink_metadata(path)?;
    if metadata.is_file() {
        let mut version = HashSet::new();
        let mut totals = Totals::default();
        measure_file(path, store, sizes, baseline, &mut version, &mut totals)?.print(label);
        return Ok(());
    }
    if !metadata.is_dir() {
        return Err(format!("expected regular file or directory: {path:?}").into());
    }
    let mut paths = Vec::<PathBuf>::new();
    for entry in WalkDir::new(path).min_depth(1) {
        let entry = entry?;
        if entry.file_type().is_file() {
            paths.push(entry.into_path());
        } else if !entry.file_type().is_dir() {
            return Err(format!("unsupported entry: {:?}", entry.path()).into());
        }
    }
    paths.sort();
    let mut version = HashSet::new();
    let mut totals = Totals::default();
    for file in paths {
        let item = measure_file(&file, store, sizes, baseline, &mut version, &mut totals)?;
        item.print(&format!("{label} {:?}", file.strip_prefix(path)?));
    }
    totals.print(label);
    Ok(())
}

fn measure_file(
    path: &Path,
    store: &FsChunkStore,
    sizes: &mut HashMap<Hash, u64>,
    baseline: &HashSet<Hash>,
    version: &mut HashSet<Hash>,
    totals: &mut Totals,
) -> Result<Totals, Box<dyn Error>> {
    let file = File::open(path)?;
    // SAFETY: Inputs must remain unchanged while the example runs.
    let mmap = if file.metadata()?.len() == 0 {
        None
    } else {
        Some(unsafe { Mmap::map(&file)? })
    };
    let data = mmap.as_deref().unwrap_or_default();
    let mut file_totals = Totals {
        input: data.len(),
        ..Totals::default()
    };
    totals.input += data.len();
    let mut unique = HashSet::new();
    for range in chunk_ranges(data) {
        let bytes = &data[range.offset..range.offset + range.length];
        let hash = Hash::of_bytes(bytes);
        if !unique.insert(hash) {
            continue;
        }
        let size = match sizes.entry(hash) {
            Entry::Occupied(entry) => *entry.get(),
            Entry::Vacant(entry) => {
                let chunk = store.put(bytes)?;
                let size = store.disk_size(&chunk.hash)?;
                store.delete(&chunk.hash)?;
                entry.insert(size);
                file_totals.incremental += size;
                file_totals.new_chunks += 1;
                size
            }
        };
        let reused = usize::from(baseline.contains(&hash));
        file_totals.standalone += size;
        file_totals.reused += reused;
        if version.insert(hash) {
            totals.standalone += size;
            totals.reused += reused;
        }
    }
    file_totals.unique = unique.len();
    totals.unique = version.len();
    totals.incremental += file_totals.incremental;
    totals.new_chunks += file_totals.new_chunks;
    Ok(file_totals)
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let [base, target] = args.as_slice() else {
        return Err("usage: raw_cdc_delta <base file/directory> <target file/directory>".into());
    };
    let temp = tempfile::tempdir()?;
    let store = FsChunkStore::new(temp.path())?;
    let mut sizes = HashMap::new();
    measure("base", Path::new(base), &store, &mut sizes, &HashSet::new())?;
    let baseline = sizes.keys().copied().collect();
    measure("target", Path::new(target), &store, &mut sizes, &baseline)?;
    Ok(())
}
