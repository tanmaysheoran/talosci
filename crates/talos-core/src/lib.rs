//! TalosCI Core Engine (`talos-core`).
//!
//! Provides the standalone Talos VCS content-addressed storage engine,
//! lossless spatial mesh codec (`mesh-cells-v1`), typed engineering object model,
//! SQLite WAL index, geometric diffing, structured YAML diff/merge, and repository operations.

#[cfg(test)]
extern crate self as talos_core;

pub mod audit;
pub mod cas;
pub mod cuda;
pub mod design_mesh;
pub mod diff;
pub mod error;
pub mod formats;
pub mod geom;
pub mod gpu;
pub mod index;
pub mod mesh;
pub mod objects;
pub mod polymesh;
pub mod remote;
pub mod repo;
mod streams;

pub use error::{Result, TalosError};

/// Return the version of `talos-core`.
pub fn core_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Compute the hex-encoded BLAKE3 digest of arbitrary bytes.
pub fn blake3_hex(data: &[u8]) -> String {
    blake3::hash(data).to_hex().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blake3_empty_matches_spec() {
        assert_eq!(
            blake3_hex(b""),
            "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262"
        );
    }
}
