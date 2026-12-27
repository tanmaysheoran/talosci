//! Optional GPU plugin for the `ugrid-v1` block transforms.
//!
//! CUDA accepts the legacy `TALOS_UGRID_CUDA` override. Vulkan requires explicit GPU opt-in
//! and an absolute `TALOS_UGRID_VULKAN` path.
//! The library must produce exactly the bytes of the CPU transforms in the parent
//! module. A block it cannot process, or whose output the caller rejects, is processed
//! on the CPU instead, so a missing library or symbol, or a device failure, costs only
//! speed.
//!
//! With `TALOS_UGRID_CUDA_TRACE=1` as well, every block offered to the plugin writes one
//! stderr line: `talos-ugrid-cuda: encode` or `talos-ugrid-cuda: decode` when its output
//! is used, and `talos-ugrid-cuda: fallback` when the block is processed on the CPU.

use std::ffi::c_int;
use std::io::Write;
use std::path::Path;
use std::sync::OnceLock;

use libloading::Library;

use super::{Block, Kind};
use crate::cas::{ChunkSource, UgridByteOrder, UgridHeader};
use crate::repo::config::GpuBackend;

/// `int talos_ugrid_v1(const uint8_t* input, uint8_t* output, uint32_t len,
/// uint32_t width, uint32_t kind, uint32_t big_endian, uint32_t points, uint32_t decode)`
///
/// Synchronous and safe to call from several threads at once. Reads `len` bytes from
/// `input` and writes `len` bytes to `output`, keeping neither pointer. Returns 0 on
/// success, 1 for a vertex label outside `1..=points` when encoding, and a negative
/// value on any other failure.
type Entry = unsafe extern "C" fn(*const u8, *mut u8, u32, u32, u32, u32, u32, u32) -> c_int;

#[derive(Clone, Copy)]
pub(super) enum Op {
    Encode,
    Decode,
}

struct Plugin {
    /// `None` if the library could not be used. The library is kept for the life of
    /// the process, which keeps `Entry` valid.
    loaded: Option<(Library, Entry)>,
    trace: bool,
}

fn plugin<S: ChunkSource + ?Sized>(source: &S) -> Option<&'static Plugin> {
    static CUDA: OnceLock<Plugin> = OnceLock::new();
    static VULKAN: OnceLock<Option<Plugin>> = OnceLock::new();
    match source.gpu_backend() {
        GpuBackend::Cuda => {
            let path = crate::cuda::library(source.gpu_preference(), "TALOS_UGRID_CUDA")?;
            Some(CUDA.get_or_init(|| Plugin {
                loaded: load(path, b"talos_ugrid_v1\0"),
                trace: std::env::var_os("TALOS_UGRID_CUDA_TRACE").is_some_and(|flag| flag == "1"),
            }))
        }
        GpuBackend::Vulkan if source.gpu_preference() == Some(true) => VULKAN
            .get_or_init(|| {
                let path = crate::gpu::configured("TALOS_UGRID_VULKAN")?;
                Some(Plugin {
                    loaded: load(&path, b"talos_ugrid_vulkan_v1\0"),
                    trace: false,
                })
            })
            .as_ref(),
        GpuBackend::Vulkan => None,
    }
}

fn load(path: &Path, symbol: &[u8]) -> Option<(Library, Entry)> {
    let library = crate::gpu::load(path)?;
    let entry = *unsafe { library.get::<Entry>(symbol) }.ok()?;
    Some((library, entry))
}

/// Run `op` on one block on the GPU, if requested, and keep the output only if
/// `accept` approves it. `None` means the caller must use the CPU.
pub(super) fn run<S: ChunkSource + ?Sized>(
    source: &S,
    op: Op,
    header: UgridHeader,
    block: Block,
    input: &[u8],
    accept: impl FnOnce(&[u8]) -> bool,
) -> Option<Vec<u8>> {
    let plugin = plugin(source)?;
    let output = plugin
        .call(op, header, block, input)
        .filter(|output| accept(output));
    crate::gpu::record_ugrid(source.gpu_backend(), output.is_some());
    if plugin.trace {
        let line: &[u8] = match (&output, op) {
            (Some(_), Op::Encode) => b"talos-ugrid-cuda: encode\n",
            (Some(_), Op::Decode) => b"talos-ugrid-cuda: decode\n",
            (None, _) => b"talos-ugrid-cuda: fallback\n",
        };
        let _ = std::io::stderr().write_all(line);
    }
    output
}

impl Plugin {
    fn call(&self, op: Op, header: UgridHeader, block: Block, input: &[u8]) -> Option<Vec<u8>> {
        let (_, entry) = self.loaded.as_ref()?;
        if input.len() != block.len || block.len % block.width != 0 {
            return None;
        }
        let len = u32::try_from(block.len).ok()?;
        let width = u32::try_from(block.width).ok()?;
        let kind = match block.kind {
            Kind::Points => 0,
            Kind::Triangles | Kind::Quads | Kind::Volume => 1,
            Kind::Tags => 2,
        };
        let big_endian = u32::from(header.byte_order == UgridByteOrder::Big);
        let decode = u32::from(matches!(op, Op::Decode));
        let mut output = vec![0; block.len];
        let status = unsafe {
            entry(
                input.as_ptr(),
                output.as_mut_ptr(),
                len,
                width,
                kind,
                big_endian,
                header.points,
                decode,
            )
        };
        (status == 0).then_some(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_existing_absolute_path_is_loaded() {
        assert!(load(Path::new("libtalos_ugrid_cuda.so"), b"talos_ugrid_v1\0").is_none());
        let dir = tempfile::tempdir().unwrap();
        assert!(load(&dir.path().join("missing.so"), b"talos_ugrid_v1\0").is_none());
    }
}
