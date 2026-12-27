use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use libloading::Library;

use crate::repo::config::GpuBackend;

static VULKAN_UGRID: AtomicU64 = AtomicU64::new(0);
static STL: AtomicU64 = AtomicU64::new(0);
static FALLBACK: AtomicU64 = AtomicU64::new(0);

pub(crate) fn record_stl(success: bool) {
    let counter = if success { &STL } else { &FALLBACK };
    counter.fetch_add(1, Ordering::Relaxed);
}

pub(crate) fn record_ugrid(backend: GpuBackend, success: bool) {
    match backend {
        GpuBackend::Cuda => crate::cuda::record(true, success),
        GpuBackend::Vulkan => {
            let counter = if success { &VULKAN_UGRID } else { &FALLBACK };
            counter.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// Process totals for UGRID, OpenFOAM, STL and rejected plugin calls across both backends.
pub fn usage() -> (u64, u64, u64, u64) {
    let (ugrid, foam, fallback) = crate::cuda::usage();
    (
        ugrid + VULKAN_UGRID.load(Ordering::Relaxed),
        foam,
        STL.load(Ordering::Relaxed),
        fallback + FALLBACK.load(Ordering::Relaxed),
    )
}

pub(crate) fn configured(variable: &'static str) -> Option<PathBuf> {
    std::env::var_os(variable)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

pub(crate) fn load(path: &Path) -> Option<Library> {
    if !path.is_absolute() || !path.is_file() {
        return None;
    }
    #[cfg(unix)]
    let library = unsafe {
        use libloading::os::unix::{Library as UnixLibrary, RTLD_LOCAL, RTLD_NOW};
        UnixLibrary::open(Some(path), RTLD_NOW | RTLD_LOCAL).map(Library::from)
    };
    #[cfg(not(unix))]
    let library = unsafe { Library::new(path) };
    library.ok()
}
