//! Optional CUDA backends. Only process configuration can name a library;
//! repositories select a preference, never a path or build command.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

const SOURCES: [(&str, &str); 4] = [
    ("ugrid.cu", include_str!("../cuda/ugrid.cu")),
    ("polymesh.cu", include_str!("../cuda/polymesh.cu")),
    ("quads.cu", include_str!("../cuda/quads.cu")),
    ("replay.cu", include_str!("../cuda/replay.cu")),
];

pub fn cache_path() -> PathBuf {
    let mut hash = blake3::Hasher::new();
    for (name, source) in SOURCES {
        hash.update(name.as_bytes());
        hash.update(source.as_bytes());
    }
    crate::repo::config::global_config_dir()
        .join("cuda")
        .join(format!("talos-{}.so", hash.finalize().to_hex()))
}

/// Compile the sources embedded in this Talos build, outside the repository.
/// Atomic rename keeps concurrent first-use builds from exposing partial files.
pub fn build() -> io::Result<PathBuf> {
    let path = cache_path();
    if !cfg!(all(
        target_os = "linux",
        target_pointer_width = "64",
        target_endian = "little"
    )) || !path.is_absolute()
    {
        return Err(io::Error::other(
            "CUDA requires Linux and an absolute Talos config directory",
        ));
    }
    let dir = path.parent().unwrap();
    fs::create_dir_all(dir)?;
    let work = tempfile::tempdir_in(dir)?;
    for (name, source) in SOURCES {
        fs::write(work.path().join(name), source)?;
    }
    let output = Command::new("nvcc")
        .current_dir(work.path())
        .args([
            "-O3",
            "-std=c++17",
            "-arch=native",
            "--fmad=false",
            "--shared",
            "-Xcompiler",
            "-fPIC",
        ])
        .args(SOURCES.map(|(name, _)| name))
        .args(["-o", "talos.so"])
        .output()
        .map_err(|e| io::Error::other(format!("CUDA compiler (nvcc): {e}")))?;
    if !output.status.success() {
        return Err(io::Error::other(
            String::from_utf8_lossy(&output.stderr).into_owned(),
        ));
    }
    fs::rename(work.path().join("talos.so"), &path)?;
    Ok(path)
}

pub(crate) fn library(preference: Option<bool>, variable: &'static str) -> Option<&'static Path> {
    static UGRID_PATH: OnceLock<Option<PathBuf>> = OnceLock::new();
    static POLYMESH_PATH: OnceLock<Option<PathBuf>> = OnceLock::new();
    static BUILTIN: OnceLock<Option<PathBuf>> = OnceLock::new();
    if preference == Some(false) {
        return None;
    }
    let configured = match variable {
        "TALOS_UGRID_CUDA" => &UGRID_PATH,
        "TALOS_POLYMESH_CUDA" => &POLYMESH_PATH,
        _ => unreachable!(),
    };
    let external = configured.get_or_init(|| {
        std::env::var_os(variable)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    });
    if external.is_some() || preference.is_none() {
        return external.as_deref();
    }
    BUILTIN
        .get_or_init(|| {
            let path = cache_path();
            if path.is_absolute() && path.is_file() {
                Some(path)
            } else {
                build()
                    .map_err(|error| {
                        tracing::debug!("CUDA unavailable, using CPU: {error}");
                    })
                    .ok()
            }
        })
        .as_deref()
}

static UGRID: AtomicU64 = AtomicU64::new(0);
static POLYMESH: AtomicU64 = AtomicU64::new(0);
static FALLBACK: AtomicU64 = AtomicU64::new(0);

pub(crate) fn record(ugrid: bool, success: bool) {
    let counter = match (ugrid, success) {
        (_, false) => &FALLBACK,
        (true, true) => &UGRID,
        (false, true) => &POLYMESH,
    };
    counter.fetch_add(1, Ordering::Relaxed);
}

/// Successful UGRID and polyMesh calls, and failed attempts retried on CPU.
pub fn usage() -> (u64, u64, u64) {
    (
        UGRID.load(Ordering::Relaxed),
        POLYMESH.load(Ordering::Relaxed),
        FALLBACK.load(Ordering::Relaxed),
    )
}
