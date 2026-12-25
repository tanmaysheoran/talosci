//! Stream boundaries of the block container that newer SOLIDWORKS releases write.

use super::regions::Regions;
use crate::formats::{block_payloads, has_block_marker};

const PROBE_BYTES: usize = 8 * 1024;
const MAX_BLOCKS: usize = 65_536;

pub(super) fn recognizes(bytes: &[u8]) -> bool {
    has_block_marker(&bytes[..bytes.len().min(PROBE_BYTES)])
}

/// Return the block boundaries, or `None` when no block names a SOLIDWORKS document stream.
pub(super) fn scan(bytes: &[u8]) -> Option<Regions> {
    Some(Regions {
        payloads: block_payloads(bytes, MAX_BLOCKS)?,
        ..Regions::default()
    })
}
