//! Content-Defined Chunking (FastCDC) per PLAN.md §1.2.
//!
//! - Files <= 64 KiB are stored as a single chunk.
//! - Files > 64 KiB are split with FastCDC (min = 256 KiB, avg = 1 MiB, max = 4 MiB).

use fastcdc::v2020::FastCDC;

pub const SINGLE_CHUNK_THRESHOLD: usize = 64 * 1024;
pub const CDC_MIN_SIZE: u32 = 256 * 1024;
pub const CDC_AVG_SIZE: u32 = 1024 * 1024;
pub const CDC_MAX_SIZE: u32 = 4 * 1024 * 1024;

/// A slice range `(offset, length)` yielded by the chunker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChunkSlice {
    pub offset: usize,
    pub length: usize,
}

/// Split `data` into content-defined chunk ranges.
///
/// Always returns at least one chunk for non-empty input; returns empty `Vec` for empty input.
pub fn chunk_ranges(data: &[u8]) -> Vec<ChunkSlice> {
    if data.is_empty() {
        return Vec::new();
    }
    if data.len() <= SINGLE_CHUNK_THRESHOLD {
        return vec![ChunkSlice {
            offset: 0,
            length: data.len(),
        }];
    }
    let chunker = FastCDC::new(data, CDC_MIN_SIZE, CDC_AVG_SIZE, CDC_MAX_SIZE);
    chunker
        .map(|c| ChunkSlice {
            offset: c.offset,
            length: c.length,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_input_is_single_chunk() {
        let data = vec![42u8; 32 * 1024];
        let chunks = chunk_ranges(&data);
        assert_eq!(chunks.len(), 1);
        assert_eq!(
            chunks[0],
            ChunkSlice {
                offset: 0,
                length: data.len()
            }
        );
    }

    #[test]
    fn large_input_reassembles_and_deduplicates_after_insertion() {
        // Deterministic pseudo-random 3 MiB payload
        let mut data = vec![0u8; 3 * 1024 * 1024];
        let mut state: u64 = 0x1234_5678_9abc_def0;
        for b in &mut data {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            *b = (state >> 56) as u8;
        }
        let chunks_a = chunk_ranges(&data);
        assert!(chunks_a.len() >= 2);
        let total: usize = chunks_a.iter().map(|c| c.length).sum();
        assert_eq!(total, data.len());

        // Insert 128 bytes near the start — tail chunks should resynchronize!
        let mut modified = Vec::with_capacity(data.len() + 128);
        modified.extend_from_slice(&data[..1024]);
        modified.extend_from_slice(&[0xAAu8; 128]);
        modified.extend_from_slice(&data[1024..]);

        let chunks_b = chunk_ranges(&modified);
        let hashes_a: std::collections::HashSet<_> = chunks_a
            .iter()
            .map(|c| blake3::hash(&data[c.offset..c.offset + c.length]))
            .collect();
        let reused = chunks_b
            .iter()
            .filter(|c| hashes_a.contains(&blake3::hash(&modified[c.offset..c.offset + c.length])))
            .count();
        assert!(reused >= 1, "expected FastCDC resync reuse, got {reused}");
    }
}
