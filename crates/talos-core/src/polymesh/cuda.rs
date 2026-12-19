//! Optional topology entry points. All byte arrays are little-endian OpenFOAM
//! payloads without framing. Device buffers are private to a single operation.

use std::ffi::{c_int, c_void};
use std::io::Write;
use std::ptr::NonNull;
use std::sync::OnceLock;

use libloading::Library;

use super::container::{Layout, FACE_BLOCK, WORD_LIMIT};
use super::foam::{Bits, Mesh, NONE};

type Match = unsafe extern "C" fn(
    *const u8,
    *const u8,
    u32,
    u32,
    u32,
    *const u8,
    *const u8,
    u32,
    u32,
    u32,
    *const u8,
    *mut u32,
    *mut u8,
) -> c_int;
type Open = unsafe extern "C" fn(
    *const u8,
    *const u8,
    *const u8,
    *const u8,
    u32,
    u32,
    u32,
    *const u32,
    u32,
    *const u32,
    u32,
) -> *mut c_void;
type Close = unsafe extern "C" fn(*mut c_void);
type Block = unsafe extern "C" fn(
    *mut c_void,
    *const u32,
    *const u32,
    *const u32,
    *const u32,
    *const u32,
    u32,
    u32,
    u32,
    u32,
    u32,
    *mut u32,
    *mut u32,
    *mut u32,
    *mut u32,
) -> c_int;

struct Api {
    quads: Match,
    open: Open,
    close: Close,
    block: Block,
    _library: Library,
}

fn report(operation: &str, success: bool) {
    static TRACE: OnceLock<bool> = OnceLock::new();
    crate::cuda::record(false, success);
    if *TRACE
        .get_or_init(|| std::env::var_os("TALOS_POLYMESH_CUDA_TRACE").is_some_and(|v| v == "1"))
    {
        let label = if success { operation } else { "fallback" };
        let _ = writeln!(std::io::stderr().lock(), "talos-polymesh-cuda: {label}");
    }
}

fn api(preference: Option<bool>) -> Option<&'static Api> {
    static API: OnceLock<Option<Api>> = OnceLock::new();
    let path = crate::cuda::library(preference, "TALOS_POLYMESH_CUDA")?;
    let loaded = API.get_or_init(|| {
        if !path.is_absolute() || !cfg!(all(target_pointer_width = "64", target_endian = "little"))
        {
            return None;
        }
        // SAFETY: Talos's own build or an explicitly supplied process-level
        // plugin implements these versioned ABIs. The static retains its handle.
        unsafe {
            #[cfg(unix)]
            let lib = {
                use libloading::os::unix::{Library as UnixLibrary, RTLD_LOCAL, RTLD_NOW};
                Library::from(UnixLibrary::open(Some(path), RTLD_NOW | RTLD_LOCAL).ok()?)
            };
            #[cfg(not(unix))]
            let lib = Library::new(path).ok()?;
            Some(Api {
                quads: *lib.get::<Match>(b"talos_quads_v1\0").ok()?,
                open: *lib.get::<Open>(b"talos_replay_open_v1\0").ok()?,
                close: *lib.get::<Close>(b"talos_replay_close_v1\0").ok()?,
                block: *lib.get::<Block>(b"talos_replay_block_v1\0").ok()?,
                _library: lib,
            })
        }
    });
    if loaded.is_none() {
        report("load", false);
    }
    loaded.as_ref()
}

/// The caller has already checked that the vertex map is injective. The CPU
/// matcher fills the remaining polygon arities; a failed attempt is discarded.
pub(super) fn match_quads(
    base: &Mesh,
    target: &Mesh,
    vertex_map: &[u8],
    preference: Option<bool>,
) -> Option<(Vec<u32>, Vec<u8>)> {
    if base.faces.is_empty() || target.faces.is_empty() || vertex_map.len() != target.n_points * 4 {
        return None;
    }
    let api = api(preference)?;
    let (bo, bl) = base.faces.compact();
    let (to, tl) = target.faces.compact();
    let mut map = vec![NONE; target.faces.len()];
    let mut codes = vec![u8::MAX; target.faces.len()];
    // SAFETY: Faces::open fixes the lengths of both arrays (faces + 1
    // offsets and label_count labels). Counts fit signed 32-bit OpenFOAM
    // labels. The synchronous call fills two disjoint target-sized buffers.
    let status = unsafe {
        (api.quads)(
            bo.as_ptr(),
            bl.as_ptr(),
            base.faces.len() as u32,
            base.faces.label_count() as u32,
            base.n_points as u32,
            to.as_ptr(),
            tl.as_ptr(),
            target.faces.len() as u32,
            target.faces.label_count() as u32,
            target.n_points as u32,
            vertex_map.as_ptr(),
            map.as_mut_ptr(),
            codes.as_mut_ptr(),
        )
    };
    let valid = status == 0 && {
        let mut seen = Bits::new(base.faces.len());
        map.iter().zip(&codes).all(|(&id, &code)| {
            if id == NONE {
                code == u8::MAX
            } else {
                code < 8 && (id as usize) < base.faces.len() && !seen.insert(id as usize)
            }
        })
    };
    report("quads", valid);
    valid.then_some((map, codes))
}

pub(super) struct Replay {
    api: &'static Api,
    ctx: NonNull<c_void>,
}

// SAFETY: block dispatch leases private scratch and a stream from the
// thread-safe context. Each dispatch finishes before its borrow ends.
unsafe impl Sync for Replay {}

impl Drop for Replay {
    fn drop(&mut self) {
        // SAFETY: a successful open transfers sole ownership to this Replay.
        unsafe { (self.api.close)(self.ctx.as_ptr()) }
    }
}

pub(super) struct Input<'a> {
    pub map: &'a [u32],
    pub codes: &'a [u32],
    pub literals: &'a [u32],
    pub owner: &'a [u32],
    pub neighbour: &'a [u32],
}

/// Separate from the compressed block's inputs: a failed kernel may leave
/// partial output, but the exact CPU replay can still use the original words.
#[derive(Default)]
pub(super) struct ReplayScratch {
    pub ends: Vec<u32>,
    pub owner: Vec<u32>,
    pub neighbour: Vec<u32>,
}

impl Replay {
    pub(super) fn open(
        base: &Mesh,
        vertices: &[u32],
        cells: &[u32],
        preference: Option<bool>,
    ) -> Option<Self> {
        if base.faces.is_empty() {
            return None;
        }
        let api = api(preference)?;
        let (offsets, labels) = base.faces.compact();
        let (owner, neighbour) = base.incidence.endpoints();
        if owner.len() != 4 * base.faces.len()
            || vertices.len() != base.n_points
            || cells.len() != base.incidence.cell_count()
        {
            return None;
        }
        // SAFETY: Mesh::open_for_decode validated the count of every stream,
        // including the unpadded internal neighbour count. Open copies these
        // read-only slices to the device and retains no host pointers.
        let ctx = unsafe {
            (api.open)(
                offsets.as_ptr(),
                labels.as_ptr(),
                owner.as_ptr(),
                neighbour.as_ptr(),
                base.faces.len() as u32,
                base.faces.label_count() as u32,
                base.incidence.internal as u32,
                vertices.as_ptr(),
                vertices.len() as u32,
                cells.as_ptr(),
                cells.len() as u32,
            )
        };
        if ctx.is_null() {
            report("open", false);
        }
        NonNull::new(ctx).map(|ctx| Self { api, ctx })
    }

    pub(super) fn block(
        &self,
        input: Input<'_>,
        layout: &Layout,
        out: &mut ReplayScratch,
        labels: &mut Vec<u32>,
    ) -> bool {
        let n = input.map.len();
        let ni = input.neighbour.len();
        if !(1..=FACE_BLOCK).contains(&n)
            || input.codes.len() != n
            || input.owner.len() != n
            || ni > n
            || input.literals.len() > WORD_LIMIT
        {
            return false;
        }
        out.ends.resize(n, 0);
        out.owner.resize(n, 0);
        out.neighbour.resize(ni, 0);
        labels.resize(WORD_LIMIT, 0);
        // SAFETY: input lengths and output capacities are checked above. The
        // kernel writes at most WORD_LIMIT labels and synchronizes before return.
        let status = unsafe {
            (self.api.block)(
                self.ctx.as_ptr(),
                input.map.as_ptr(),
                input.codes.as_ptr(),
                input.literals.as_ptr(),
                input.owner.as_ptr(),
                input.neighbour.as_ptr(),
                n as u32,
                input.literals.len() as u32,
                ni as u32,
                layout.points as u32,
                layout.cells as u32,
                out.ends.as_mut_ptr(),
                labels.as_mut_ptr(),
                out.owner.as_mut_ptr(),
                out.neighbour.as_mut_ptr(),
            )
        };
        // The caller checks the complete file identities before publication.
        let valid = status == 0
            && out.ends[n - 1] as usize <= WORD_LIMIT
            && out.ends[0] >= 3
            && out
                .ends
                .windows(2)
                .all(|pair| pair[1].saturating_sub(pair[0]) >= 3);
        report("replay", valid);
        valid
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::polymesh::face_match::tests::mesh;

    #[test]
    #[ignore = "requires a CUDA device and the topology plugin"]
    fn device_rejects_invalid_polygons_and_replay_commands() {
        let tmp = tempfile::tempdir().unwrap();
        let make = |name: &str, quad| {
            mesh(
                &tmp.path().join(name),
                &[quad, vec![0, 1, 3], vec![0, 2, 3], vec![1, 2, 3]],
                6,
                &[0, 0, 1, 0],
                &[1, 1],
            )
        };
        let base = make("base", vec![0, 1, 2, 3]);
        let vertices = [0u32, 1, 2, 3, 4, 5];
        let map: Vec<_> = vertices.into_iter().flat_map(u32::to_le_bytes).collect();
        let rotated = make("rotated", vec![1, 0, 3, 2]);
        let (ids, codes) = match_quads(&base, &rotated, &map, Some(true)).unwrap();
        assert_eq!(ids, [0, NONE, NONE, NONE]);
        assert_eq!(codes, [3, 255, 255, 255]);
        for (name, quad) in [("repeated", vec![0, 1, 1, 3]), ("range", vec![0, 6, 3, 2])] {
            let invalid = make(name, quad);
            assert!(match_quads(&base, &invalid, &map, Some(true)).is_none());
            assert!(match_quads(&invalid, &base, &map, Some(true)).is_none());
        }

        let replay = Replay::open(&base, &vertices, &[0, 1], Some(true)).unwrap();
        let mut scratch = ReplayScratch::default();
        let mut labels = Vec::new();
        let layout = Layout::of(&base);
        let mut check = |old_face, rotation, literal, delta| {
            let input = Input {
                map: &[old_face, NONE, 2],
                codes: &[rotation, 3, 0],
                literals: &[2, 4, literal],
                owner: &[0, 1, 0],
                neighbour: &[0, delta],
            };
            replay.block(input, &layout, &mut scratch, &mut labels)
        };
        assert!(!check(4, 3, 5, NONE)); // missing baseline face
        assert!(!check(0, 8, 5, NONE)); // impossible rotation
        assert!(!check(0, 3, 6, NONE)); // missing target vertex
        assert!(!check(0, 3, 5, 0)); // owner == neighbour
        assert!(check(0, 3, 5, NONE)); // recovery and wrapping subtraction
        assert_eq!(scratch.ends, [4, 7, 10]);
        assert_eq!(&labels[..10], &[1, 0, 3, 2, 2, 4, 5, 0, 2, 3]);
        assert_eq!(scratch.owner, [0, 1, 1]);
        assert_eq!(scratch.neighbour, [1, 0]);
    }
}
