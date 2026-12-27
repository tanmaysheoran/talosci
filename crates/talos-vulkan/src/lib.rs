use std::ffi::c_int;
use std::panic::catch_unwind;
use std::sync::{Mutex, OnceLock};

mod gpu;

const MAX_LEN: u32 = 1 << 20;
const THREADS: u32 = 256;

const OK: c_int = 0;
const INVALID_CONNECTIVITY: c_int = 1;
const BAD_ARGUMENT: c_int = -1;
const UNAVAILABLE: c_int = -2;
const DEVICE_FAILURE: c_int = -3;
const INTERNAL: c_int = -4;

struct Block {
    len: u32,
    width: u32,
    kind: u32,
    big_endian: u32,
    points: u32,
    decode: u32,
}

impl Block {
    fn valid(&self) -> bool {
        let width_ok = match self.kind {
            0 => matches!(self.width, 12 | 24),
            1 => matches!(self.width, 12 | 16 | 20 | 24 | 32),
            2 => self.width == 4,
            _ => false,
        };
        width_ok
            && (1..=MAX_LEN).contains(&self.len)
            && self.len.is_multiple_of(self.width)
            && self.big_endian <= 1
            && self.decode <= 1
    }
}

static GPU: OnceLock<Option<Mutex<gpu::Gpu>>> = OnceLock::new();

/// Transform one UGRID v1 block synchronously.
///
/// Kinds 0, 1 and 2 represent points, connectivity and tags respectively.
/// `big_endian` and `decode` must each be 0 or 1. Returns 0 on success, 1 for
/// out-of-range connectivity on encode, and a negative status otherwise. The
/// output is written only on success. Neither pointer is retained.
/// A dynamic loader must retain this library for the life of the process.
///
/// # Safety
///
/// For valid arguments, `input` must be readable, initialized and immutable
/// for `len` bytes, and `output` must be exclusively writable for `len` bytes.
/// Each range must fit within a single live allocation, and the ranges must
/// not overlap. These guarantees apply until the call returns.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn talos_ugrid_vulkan_v1(
    input: *const u8,
    output: *mut u8,
    len: u32,
    width: u32,
    kind: u32,
    big_endian: u32,
    points: u32,
    decode: u32,
) -> c_int {
    let block = Block {
        len,
        width,
        kind,
        big_endian,
        points,
        decode,
    };
    unsafe {
        run(input, output, block, || {
            GPU.get_or_init(|| gpu::Gpu::open(gpu::AdapterPolicy::Hardware).map(Mutex::new))
                .as_ref()
        })
    }
}

unsafe fn run<'a>(
    input: *const u8,
    output: *mut u8,
    block: Block,
    context: impl FnOnce() -> Option<&'a Mutex<gpu::Gpu>> + std::panic::UnwindSafe,
) -> c_int {
    if !block.valid()
        || input.is_null()
        || output.is_null()
        || input.addr().abs_diff(output.addr()) < block.len as usize
        || input.addr().checked_add(block.len as usize).is_none()
        || output.addr().checked_add(block.len as usize).is_none()
    {
        return BAD_ARGUMENT;
    }

    let result = catch_unwind(|| {
        let context = context().ok_or(UNAVAILABLE)?;
        let mut gpu = context.lock().map_err(|_| INTERNAL)?;
        let input = unsafe { std::slice::from_raw_parts(input, block.len as usize) };
        gpu.transform(&block, input)
    });
    match result {
        Ok(Ok(bytes)) if bytes.len() == block.len as usize => {
            unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), output, bytes.len()) };
            OK
        }
        Ok(Err(status)) => status,
        Ok(Ok(_)) => INTERNAL,
        Err(payload) => {
            std::mem::forget(payload);
            INTERNAL
        }
    }
}

#[cfg(test)]
mod tests;
