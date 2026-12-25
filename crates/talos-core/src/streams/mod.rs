//! The `adaptive-streams-v1` layout: files rebuilt from separated framing and content.

mod base64;
pub(crate) mod deflate;
pub(crate) mod planes;
mod rebuild;
pub(crate) mod recipe;
mod references;
pub(crate) mod separated;
#[cfg(test)]
mod tests;
pub(crate) mod unpack;
mod zlib;

pub(crate) use rebuild::{decode_bytes, decode_file, decode_to};

use crate::error::TalosError;

/// Largest compressed segment, measured after unpacking. It bounds the memory of one rebuild step.
pub(crate) const MAX_UNPACKED_BYTES: u64 = 256 * 1024 * 1024;
/// Largest recipe. Its segments take several times this much memory once parsed.
pub(crate) const MAX_RECIPE_BYTES: u64 = 16 * 1024 * 1024;
/// Largest framing stream, which is held in memory while a file is rebuilt.
pub(crate) const MAX_FRAMING_BYTES: u64 = 256 * 1024 * 1024;

pub(crate) fn bad(message: &str) -> TalosError {
    TalosError::MeshCodec(format!("invalid adaptive-streams-v1 layout: {message}"))
}
