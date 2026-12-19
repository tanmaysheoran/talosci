//! Optional GPU plugin for OpenFOAM point matching and decoding.
//!
//! Enabled by the compute preference or an explicit `TALOS_POLYMESH_CUDA` path.
//! The environment is read once per process, and only little-endian
//! 64-bit hosts load the library. A missing library or symbol, a context that does not
//! open, a nonzero status, or an answer the CPU rejects costs only speed: the CPU then
//! does that block's work. Patch bytes, the pairing and every check are the same either
//! way.
//!
//! With `TALOS_POLYMESH_CUDA_TRACE=1` as well, every operation offered to the plugin
//! writes one stderr line: `talos-polymesh-cuda: forward`, `talos-polymesh-cuda: reverse`
//! or `talos-polymesh-cuda: decode` when its result is used, and
//! `talos-polymesh-cuda: fallback` when the CPU does that work instead.
//!
//! The forward search returns only labels and tie flags, 5 bytes per point, and the host
//! writes both residual planes. To compare transfer costs, `TALOS_POLYMESH_GPU_RESIDUALS=1`
//! also downloads the plugin's planes, 53 bytes per point, which the host then requires to
//! equal its own byte for byte.
//!
//! # ABI
//!
//! Every pointer but `ctx` is to host memory. Points are records of three little-endian
//! `f64` (x, y, z), 24 bytes each, and `n` counts points. Calls are synchronous, may be
//! made on one context from several threads at once, and keep no pointer after they
//! return. Any status other than 0 sends the work to the CPU.
//!
//! - `void* talos_points_open_v1(const uint8_t* xyz, uint32_t n, const uint32_t* labels,
//!   const void* splits, uint32_t split_count)` copies the `n` points. With non-null
//!   `labels` it also copies a search tree: `n` labels and `split_count` records
//!   `{ double value; uint64_t axis; }`, laid out as described on `search::Tree`.
//!   Null `labels` and `splits` with a zero count make a decode-only context. Returns
//!   null on failure.
//! - `void talos_points_close_v1(void* ctx)` releases a context, once, after every call
//!   on it has returned.
//! - `int talos_points_find_v1(void* ctx, const uint8_t* queries, uint32_t n,
//!   uint32_t* ids, uint8_t* ties, uint8_t* xor_lanes, uint8_t* zig_lanes)` answers at
//!   most 262144 queries exactly as `Tree::nearest`: `ids[i]` is the nearest label, the
//!   least of exactly equal minimum squared distances, or `UINT32_MAX` when no squared
//!   distance is below infinity; `ties[i]` is 1 for `Nearest::tied` and 0 otherwise.
//!   Non-null lane pointers each receive `24 * n` bytes, the XOR and ordered-zigzag
//!   residual planes of `block::encode` for prediction from `ids[i]` (zero for
//!   `UINT32_MAX`): byte `j` of axis `a` of query `i` at `(8 * a + j) * n + i`. Both are
//!   null for the reverse search, and for the forward search unless
//!   `TALOS_POLYMESH_GPU_RESIDUALS=1`.
//! - `int talos_points_decode_v1(void* ctx, const uint32_t* ids, const uint8_t* residual,
//!   uint32_t n, uint32_t mode, uint8_t* xyz)` inverts those planes, `mode` 0 for XOR and
//!   1 for ordered zigzag, given absolute predictor labels, each `UINT32_MAX` (predict
//!   zero) or below the context's point count. Writes `24 * n` bytes, point by point.

use std::ffi::{c_int, c_void};
use std::io::Write;
use std::path::Path;
use std::ptr::{self, NonNull};
use std::sync::OnceLock;

use libloading::Library;

use super::search::{Points, Tree, NONE, WIDTH};
use super::BLOCK;

type Open = unsafe extern "C" fn(*const u8, u32, *const u32, *const c_void, u32) -> *mut c_void;
type Close = unsafe extern "C" fn(*mut c_void);
type Find =
    unsafe extern "C" fn(*mut c_void, *const u8, u32, *mut u32, *mut u8, *mut u8, *mut u8) -> c_int;
type Decode = unsafe extern "C" fn(*mut c_void, *const u32, *const u8, u32, u32, *mut u8) -> c_int;

/// Most points in one find or decode call: one block.
const MAX_CALL: usize = BLOCK;

/// The ABI passes `Split` and the coordinates as they are in memory.
const SUPPORTED: bool = cfg!(all(target_endian = "little", target_pointer_width = "64"));

#[cfg(all(target_endian = "little", target_pointer_width = "64"))]
const _: () = {
    use super::search::Split;
    assert!(std::mem::size_of::<Split>() == 16 && std::mem::align_of::<Split>() == 8);
};

struct Api {
    open: Open,
    close: Close,
    find: Find,
    decode: Decode,
    /// Kept for the life of the process, which keeps the function pointers valid.
    _library: Library,
}

struct Plugin {
    /// `None` if the library could not be used.
    api: Option<Api>,
    trace: bool,
    /// Whether forward searches also download both residual planes.
    residuals: bool,
}

static PLUGIN: OnceLock<Plugin> = OnceLock::new();

fn flag(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|flag| flag == "1")
}

/// The plugin, if the environment requests one. The environment is read once.
fn plugin(preference: Option<bool>) -> Option<&'static Plugin> {
    let path = crate::cuda::library(preference, "TALOS_POLYMESH_CUDA")?;
    Some(PLUGIN.get_or_init(|| Plugin {
        api: load(path),
        trace: flag("TALOS_POLYMESH_CUDA_TRACE"),
        residuals: flag("TALOS_POLYMESH_GPU_RESIDUALS"),
    }))
}

/// Load the library at an absolute `path`. A relative path is never searched for.
fn load(path: &Path) -> Option<Api> {
    if !SUPPORTED || !path.is_absolute() {
        return None;
    }
    // SAFETY: Loading runs the library's initializers. The user opted in by naming this
    // exact file in the process environment. On Unix, RTLD_NOW binds every symbol now,
    // so an incomplete build fails here instead of aborting at its first call.
    #[cfg(unix)]
    let library = unsafe {
        use libloading::os::unix::{Library as UnixLibrary, RTLD_LOCAL, RTLD_NOW};
        UnixLibrary::open(Some(path), RTLD_NOW | RTLD_LOCAL).map(Library::from)
    };
    #[cfg(not(unix))]
    let library = unsafe { Library::new(path) };
    let library = library.ok()?;
    // SAFETY: Each type is the documented signature of its symbol. The copied pointers
    // are stored with `library`, in a static that is never dropped.
    let open = *unsafe { library.get::<Open>(b"talos_points_open_v1\0") }.ok()?;
    let close = *unsafe { library.get::<Close>(b"talos_points_close_v1\0") }.ok()?;
    let find = *unsafe { library.get::<Find>(b"talos_points_find_v1\0") }.ok()?;
    let decode = *unsafe { library.get::<Decode>(b"talos_points_decode_v1\0") }.ok()?;
    Some(Api {
        open,
        close,
        find,
        decode,
        _library: library,
    })
}

/// An open plugin context, closed when dropped, on success or error.
struct Context {
    raw: NonNull<c_void>,
    api: &'static Api,
}

// SAFETY: The ABI lets any thread close a context, and several threads make
// synchronous calls on one context at once.
unsafe impl Send for Context {}
unsafe impl Sync for Context {}

impl Context {
    fn open(api: &'static Api, points: Points<'_>, tree: Option<&Tree<'_>>) -> Option<Self> {
        let n = u32::try_from(points.len()).ok().filter(|&n| n != 0)?;
        if points.0.len() != points.len() * WIDTH {
            return None;
        }
        let (labels, splits, count) = match tree {
            Some(tree) if tree.labels().len() == points.len() => (
                tree.labels().as_ptr(),
                tree.splits().as_ptr().cast::<c_void>(),
                u32::try_from(tree.splits().len()).ok()?,
            ),
            Some(_) => return None,
            None => (ptr::null(), ptr::null(), 0),
        };
        // SAFETY: `open` has the documented signature and its library is never unloaded.
        // `points` holds `n` records, and with a tree, `labels` holds `n` labels and
        // `splits` `count` `repr(C)` records. The plugin copies them before returning.
        let raw = unsafe { (api.open)(points.0.as_ptr(), n, labels, splits, count) };
        NonNull::new(raw).map(|raw| Self { raw, api })
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        // SAFETY: `raw` came from this library's `open` and is closed exactly once. Every
        // call borrows the context, so exclusive access here means none is running.
        unsafe { (self.api.close)(self.raw.as_ptr()) }
    }
}

/// One plugin answer to `n` queries; each lane buffer is empty unless requested.
pub(super) struct Found {
    pub(super) ids: Vec<u32>,
    pub(super) ties: Vec<u8>,
    pub(super) xor: Vec<u8>,
    pub(super) zigzag: Vec<u8>,
}

impl Found {
    /// Whether there is one tie flag per label, every label is `NONE` or below `count`,
    /// and every tie flag is 0 or 1 and clear without a label, as the CPU search gives.
    /// Callers check this before they use any label.
    pub(super) fn in_range(&self, count: usize) -> bool {
        self.ids.len() == self.ties.len()
            && self.ids.iter().zip(&self.ties).all(|(&id, &tie)| match id {
                NONE => tie == 0,
                _ => (id as usize) < count && tie <= 1,
            })
    }
}

#[derive(Clone, Copy)]
enum Op {
    Forward,
    Reverse,
    Decode,
}

/// A plugin context over one set of points, opened only when the environment requests
/// the plugin. Without a usable library or context every operation falls back.
pub(super) struct Gpu {
    context: Option<Context>,
    trace: bool,
    residuals: bool,
}

impl Gpu {
    /// A context for nearest searches in `tree`, and decoding against its points.
    pub(super) fn with_tree(tree: &Tree<'_>, preference: Option<bool>) -> Option<Self> {
        Self::open(tree.points(), Some(tree), preference)
    }

    /// A decode-only context over `points`.
    pub(super) fn decoder(points: Points<'_>, preference: Option<bool>) -> Option<Self> {
        Self::open(points, None, preference)
    }

    fn open(points: Points<'_>, tree: Option<&Tree<'_>>, preference: Option<bool>) -> Option<Self> {
        let plugin = plugin(preference)?;
        let context = plugin
            .api
            .as_ref()
            .and_then(|api| Context::open(api, points, tree));
        Some(Self {
            context,
            trace: plugin.trace,
            residuals: plugin.residuals,
        })
    }

    /// Nearest labels and tie flags for one block of targets, with both residual planes
    /// only under `TALOS_POLYMESH_GPU_RESIDUALS=1`, kept only if `accept` approves them.
    /// `accept` is told whether the planes were requested, so empty planes are never
    /// taken for checked ones. `None` means the caller must use the CPU.
    pub(super) fn forward<T>(
        &self,
        queries: Points<'_>,
        accept: impl FnOnce(Found, bool) -> Option<T>,
    ) -> Option<T> {
        let result = self
            .find(queries, self.residuals)
            .and_then(|found| accept(found, self.residuals));
        self.report(Op::Forward, result.is_some());
        result
    }

    /// Nearest labels and tie flags only, as [`Gpu::forward`].
    pub(super) fn reverse<T>(
        &self,
        queries: Points<'_>,
        accept: impl FnOnce(Found) -> Option<T>,
    ) -> Option<T> {
        let result = self.find(queries, false).and_then(accept);
        self.report(Op::Reverse, result.is_some());
        result
    }

    /// The points of one block, from absolute predictor labels the caller has checked
    /// against the base and its residual planes. `None` means the caller must use the CPU.
    pub(super) fn decode(&self, ids: &[u32], residual: &[u8], mode: u8) -> Option<Vec<u8>> {
        let result = self.restore(ids, residual, mode);
        self.report(Op::Decode, result.is_some());
        result
    }

    fn find(&self, queries: Points<'_>, residuals: bool) -> Option<Found> {
        let context = self.context.as_ref()?;
        let len = queries.len();
        if len == 0 || len > MAX_CALL || queries.0.len() != len * WIDTH {
            return None;
        }
        let n = u32::try_from(len).ok()?;
        let planes = if residuals { len * WIDTH } else { 0 };
        let mut found = Found {
            ids: vec![0; len],
            ties: vec![0; len],
            xor: vec![0; planes],
            zigzag: vec![0; planes],
        };
        let (xor, zigzag) = if residuals {
            (found.xor.as_mut_ptr(), found.zigzag.as_mut_ptr())
        } else {
            (ptr::null_mut(), ptr::null_mut())
        };
        // SAFETY: `find` has the documented signature and its library is never unloaded.
        // `queries` holds `n` records; `ids` and `ties` are writable for `n` entries and,
        // when requested, each plane for `24 * n` bytes. No buffer overlaps another, and
        // the call is synchronous, so no pointer is used after it returns.
        let status = unsafe {
            (context.api.find)(
                context.raw.as_ptr(),
                queries.0.as_ptr(),
                n,
                found.ids.as_mut_ptr(),
                found.ties.as_mut_ptr(),
                xor,
                zigzag,
            )
        };
        (status == 0).then_some(found)
    }

    fn restore(&self, ids: &[u32], residual: &[u8], mode: u8) -> Option<Vec<u8>> {
        let context = self.context.as_ref()?;
        let len = ids.len();
        if len == 0 || len > MAX_CALL || residual.len() != len * WIDTH {
            return None;
        }
        let n = u32::try_from(len).ok()?;
        let mut xyz = vec![0; len * WIDTH];
        // SAFETY: `decode` has the documented signature and its library is never
        // unloaded. `ids` holds `n` labels and `residual` `24 * n` bytes, and `xyz` is
        // writable for `24 * n` bytes and overlaps neither. The call is synchronous, so
        // no pointer is used after it returns.
        let status = unsafe {
            (context.api.decode)(
                context.raw.as_ptr(),
                ids.as_ptr(),
                residual.as_ptr(),
                n,
                u32::from(mode),
                xyz.as_mut_ptr(),
            )
        };
        (status == 0).then_some(xyz)
    }

    fn report(&self, op: Op, used: bool) {
        crate::cuda::record(false, used);
        if !self.trace {
            return;
        }
        let line: &[u8] = match (used, op) {
            (true, Op::Forward) => b"talos-polymesh-cuda: forward\n",
            (true, Op::Reverse) => b"talos-polymesh-cuda: reverse\n",
            (true, Op::Decode) => b"talos-polymesh-cuda: decode\n",
            (false, _) => b"talos-polymesh-cuda: fallback\n",
        };
        // A single write keeps lines from concurrent blocks whole.
        let _ = std::io::stderr().write_all(line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_existing_absolute_path_is_loaded() {
        assert!(load(Path::new("libtalos_polymesh_cuda.so")).is_none());
        let dir = tempfile::tempdir().unwrap();
        assert!(load(&dir.path().join("missing.so")).is_none());
    }

    #[test]
    fn answers_are_range_checked() {
        let found = |ids: Vec<u32>, ties: Vec<u8>| Found {
            ids,
            ties,
            xor: Vec::new(),
            zigzag: Vec::new(),
        };
        assert!(found(vec![0, 2, NONE], vec![1, 0, 0]).in_range(3));
        assert!(!found(vec![3], vec![0]).in_range(3));
        assert!(!found(vec![0], vec![2]).in_range(3));
        assert!(!found(vec![NONE], vec![1]).in_range(3));
        assert!(!found(vec![0, 1], vec![0]).in_range(3));
    }
}
