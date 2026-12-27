pub mod device;
pub mod rank_vulkan;
pub mod ranked;

use std::sync::{Mutex, OnceLock};

use rank_vulkan::Vulkan;
use ranked::Vertex;

/// Rank a binary STL vertex stream with the same layout as CUDA rank_mesh_v1.
///
/// # Safety
/// All buffers must be aligned, disjoint and live until return. For n faces, input
/// and dictionary each hold 3n vertices; keys and ids each hold n elements.
/// Count and timings point to one u32 and four f32s respectively. Only input
/// may be read-only. On nonzero return discard all output.
#[no_mangle]
pub unsafe extern "C" fn talos_stl_vulkan_v1(
    input: *const Vertex,
    faces: i32,
    dictionary: *mut Vertex,
    keys: *mut u64,
    ids: *mut u32,
    count: *mut u32,
    timings: *mut f32,
) -> i32 {
    if !(1..=4_000_000).contains(&faces)
        || cfg!(target_endian = "big")
        || input.is_null()
        || dictionary.is_null()
        || keys.is_null()
        || ids.is_null()
        || count.is_null()
        || timings.is_null()
    {
        return -1;
    }
    std::panic::catch_unwind(|| {
        static DEVICE: OnceLock<Option<Mutex<Vulkan>>> = OnceLock::new();
        let device = DEVICE.get_or_init(|| Vulkan::try_open(false).map(Mutex::new));
        let guard = device.as_ref()?.lock().ok()?;
        let n = faces as usize;
        let triangles = unsafe { std::slice::from_raw_parts(input.cast::<[Vertex; 3]>(), n) };
        let (ranks, times) = guard.rank(triangles)?;
        let unique = ranks.vertices.len();
        if unique > 3 * n || ranks.keys.len() != n || ranks.ids.len() != n {
            return None;
        }
        unsafe {
            dictionary.copy_from_nonoverlapping(ranks.vertices.as_ptr(), unique);
            keys.copy_from_nonoverlapping(ranks.keys.as_ptr(), n);
            ids.copy_from_nonoverlapping(ranks.ids.as_ptr(), n);
            *count = unique as u32;
            timings.copy_from_nonoverlapping(times.as_ptr(), 4);
        }
        Some(0)
    })
    .ok()
    .flatten()
    .unwrap_or(-2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a Vulkan CPU adapter with subgroups and timestamps"]
    fn software_ranking_matches_cpu_across_workgroups() {
        let vk = Vulkan::open(true);
        let mut faces = vec![[[0; 3]; 3]];
        for i in 0..1025u32 {
            let v = [i, i.rotate_left(20), 0x7fc0_0000 + i];
            faces.push([v, [0x8000_0000, 0, 0], v]);
        }
        faces.extend_from_within(..);
        let mesh = talos_core::mesh::stl::BinaryStl {
            header: [0; 80],
            declared_count: faces.len() as u32,
            normals: vec![[0; 3]; faces.len()],
            attrs: vec![0; faces.len()],
            trailer: vec![],
            vertices: faces,
        };
        let sorted = talos_core::mesh::canon::canonicalize_and_sort(&mesh);
        vk.rank(&mesh.vertices).unwrap().0.verify(&sorted);
        assert!(vk.rank(&[]).is_none());
    }
}
