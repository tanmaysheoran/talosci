//! Measure the real repository path without copying or modifying corpus files.
//! Both input polyMesh directories and SCRATCH must be on the same filesystem.

use std::collections::BTreeSet;
use std::env;
use std::error::Error;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;
use std::process::Command;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use talos_core::cas::Hash;
use talos_core::objects::ActorType;
use talos_core::repo::{AddOptions, TalosRepo};

const MESH: &str = "case/constant/polyMesh";
type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn file_names(dir: &Path) -> Result<BTreeSet<String>> {
    let mut files = BTreeSet::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            return Err(format!("not a regular file: {}", entry.path().display()).into());
        }
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| io::Error::other("non-UTF-8 polyMesh filename"))?;
        files.insert(name);
    }
    Ok(files)
}

fn verify_file(expected: &Path, restored: &Path) -> Result<()> {
    let mut expected = File::open(expected)?;
    let mut actual = File::open(restored)?;
    let mut reference = [0; 64 * 1024];
    let mut output = [0; 64 * 1024];
    let mut offset = 0;
    loop {
        let count = expected.read(&mut reference)?;
        if count == 0 {
            break;
        }
        actual.read_exact(&mut output[..count])?;
        if reference[..count] != output[..count] {
            return Err(format!(
                "{} differs in the block at byte {offset}",
                restored.display()
            )
            .into());
        }
        offset += count as u64;
    }
    if actual.read(&mut output[..1])? != 0 {
        return Err(format!("{} has trailing bytes", restored.display()).into());
    }
    Ok(())
}

fn timed<T, E>(
    label: &str,
    operation: impl FnOnce() -> std::result::Result<T, E>,
) -> std::result::Result<T, E> {
    let start = Instant::now();
    let result = operation();
    println!("{label}: {:.3} s", start.elapsed().as_secs_f64());
    #[cfg(feature = "profile-polymesh")]
    {
        let stages = talos_core::polymesh::profile::take();
        if !stages.is_empty() {
            println!(
                "profile {}",
                serde_json::json!({"operation": label, "stages": stages})
            );
        }
    }
    result
}

#[derive(Default)]
struct Storage {
    chunks: BTreeSet<Hash>,
    layouts: BTreeSet<Hash>,
}

impl Storage {
    fn report(&mut self, repo: &TalosRepo, phase: &str) -> Result<()> {
        let mut framed_bytes = 0;
        for hash in repo.chunks().list_all()? {
            if self.chunks.insert(hash) {
                framed_bytes += repo.chunks().disk_size(&hash)?;
            }
        }

        let mut layout_bytes = 0;
        for entry in repo.snapshot_tree("main")?.entries {
            let art = repo.get_artifact(&entry.artifact_id)?;
            let inspect = repo.mesh_inspect(&art.content_hash.to_hex())?;
            let layout = repo.export_raw_blob("layout", &art.content_hash)?;
            let layout_id = Hash::of_bytes(&layout);
            if self.layouts.insert(layout_id) {
                layout_bytes += layout.len();
            }
            println!(
                "{phase} {} encoding={} raw_bytes={} layout={}",
                entry.path,
                inspect.encoding,
                art.size_bytes,
                layout_id.to_hex()
            );
        }
        println!(
            "{phase} new_framed_chunk_bytes={framed_bytes} new_layout_json_bytes={layout_bytes}"
        );
        Ok(())
    }
}

fn benchmark(repo: &TalosRepo, base: &Path, target: &Path, names: &BTreeSet<String>) -> Result<()> {
    let workspace = repo.root().join(MESH);
    fs::create_dir_all(&workspace)?;
    let mut storage = Storage::default();
    for (label, source, force_raw_cdc) in [("base", base, true), ("target", target, false)] {
        // Hardlinks are only read by add and commit. Never chmod, truncate, or
        // checkout while the workspace entries still alias the input inodes.
        for name in names {
            fs::hard_link(source.join(name), workspace.join(name)).map_err(|err| {
                io::Error::new(
                    err.kind(),
                    format!("hardlink {}: {err}", source.join(name).display()),
                )
            })?;
        }
        timed(&format!("{label} ingest"), || {
            repo.add(
                &[MESH.into()],
                &AddOptions {
                    force_raw_cdc,
                    ..Default::default()
                },
            )
        })?;
        timed(&format!("{label} commit"), || {
            repo.commit(
                label,
                Some("polyMesh benchmark"),
                ActorType::Human,
                vec![],
                None,
                vec![],
            )
        })?;
        storage.report(repo, label)?;
        for name in names {
            fs::remove_file(workspace.join(name))?;
        }
    }

    let gc = timed("gc", || repo.gc(false))?;
    println!(
        "gc reclaimed_bytes={} chunks={} layouts={} objects={}",
        gc.bytes_reclaimed, gc.chunks_removed, gc.layouts_removed, gc.objects_removed
    );
    let live: BTreeSet<_> = repo
        .collect_sync_inventory("main")?
        .chunks
        .into_iter()
        .collect();
    let retained: BTreeSet<_> = repo.chunks().list_all()?.into_iter().collect();
    if gc.chunks_removed != 0
        || gc.layouts_removed != 0
        || gc.objects_removed != 0
        || live != retained
    {
        return Err("unexpected storage outside the committed layouts".into());
    }

    timed("clean target checkout", || {
        repo.checkout("main", false, true)
    })?;
    timed("independent byte verification", || {
        if file_names(&workspace)? != *names {
            return Err("restored polyMesh filenames differ".into());
        }
        for name in names {
            verify_file(&target.join(name), &workspace.join(name))?;
        }
        println!("verified all {} files", names.len());
        Ok(())
    })
}

fn free_bytes(path: &Path) -> Option<u64> {
    let output = Command::new("df")
        .args(["-k", "-P"])
        .arg(path)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = std::str::from_utf8(&output.stdout).ok()?;
    let kib: u64 = text
        .lines()
        .last()?
        .split_whitespace()
        .nth(3)?
        .parse()
        .ok()?;
    kib.checked_mul(1024)
}

fn run(args: &[OsString]) -> Result<()> {
    let [base, target, scratch] = args else {
        return Err("usage: polymesh_vcs_bench BASE_POLYMESH TARGET_POLYMESH SCRATCH_DIR".into());
    };
    let base = fs::canonicalize(base)?;
    let target = fs::canonicalize(target)?;
    let scratch = fs::canonicalize(scratch)?;
    if scratch.starts_with(&base) || scratch.starts_with(&target) {
        return Err("scratch must be outside both input directories".into());
    }
    let names = file_names(&base)?;
    if names.len() != 7
        || !["points", "faces", "owner", "neighbour", "boundary"]
            .iter()
            .all(|name| names.contains(*name))
        || file_names(&target)? != names
    {
        return Err("expected the same seven polyMesh files in both inputs".into());
    }

    let free_at_start = free_bytes(&scratch);
    let temp = tempfile::Builder::new()
        .prefix("polymesh-vcs-")
        .tempdir_in(&scratch)?;
    println!("scratch repo: {}", temp.path().display());
    let repo = TalosRepo::init(temp.path(), true)?;
    let mut config = repo.config().clone();
    config.codec.polymesh_delta = true;
    config.save(&repo.talos_dir().join("config.toml"))?;
    drop(repo);
    let repo = TalosRepo::open(temp.path())?;

    let result = thread::scope(|scope| {
        let (done, wait) = mpsc::channel::<()>();
        let scratch = scratch.as_path();
        let disk = scope.spawn(move || {
            let start = free_at_start?;
            let mut minimum = start;
            while wait.recv_timeout(Duration::from_secs(1)) == Err(mpsc::RecvTimeoutError::Timeout)
            {
                minimum = minimum.min(free_bytes(scratch).unwrap_or(minimum));
            }
            minimum = minimum.min(free_bytes(scratch).unwrap_or(minimum));
            Some(start - minimum)
        });

        let result = benchmark(&repo, &base, &target, &names);
        drop(done);
        if let Ok(Some(peak)) = disk.join() {
            println!("sampled_peak_additional_filesystem_bytes={peak} (1 s sampling)");
        }
        result
    });
    if let Ok(status) = fs::read_to_string("/proc/self/status") {
        if let Some(peak) = status.lines().find(|line| line.starts_with("VmHWM:")) {
            println!(
                "peak resident memory: {}",
                peak.trim_start_matches("VmHWM:").trim()
            );
        }
    }
    drop(repo);
    result?;
    Ok(temp.close()?)
}

fn main() -> Result<()> {
    run(&env::args_os().skip(1).collect::<Vec<_>>())
}
