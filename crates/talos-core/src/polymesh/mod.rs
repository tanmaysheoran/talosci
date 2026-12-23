//! Lossless OpenFOAM polyMesh codecs.

macro_rules! progress {
    ($report:expr, $($arg:tt)*) => {
        if let Some(report) = $report {
            report(&format!($($arg)*));
        }
    };
}

#[doc(hidden)]
pub mod cell_match;
pub mod changes;
pub mod compose;
mod container;
pub mod correspondence;
mod cuda;
#[cfg(test)]
mod domain_tests;
#[doc(hidden)]
pub mod face_match;
pub mod foam;
mod payload;
pub mod permutation;
pub mod points;
#[doc(hidden)]
pub mod precision;
#[doc(hidden)]
pub mod profile;
pub mod regions;
pub mod revision;
mod topology;
pub mod validation;
pub mod view;

use std::io::{self, Read, Write};

pub(crate) use container::scratch_output_lengths;
pub(crate) use topology::{decode as decode_with_gpu, encode as encode_with_gpu, verify_topology};
pub use topology::{
    decode_topology, decode_topology_with_report, encode_topology, encode_topology_with_report,
};

/// Hash exactly the bytes that pass through a reader or writer.
struct HashIo<T> {
    inner: T,
    hash: blake3::Hasher,
}

impl<T> HashIo<T> {
    fn new(inner: T) -> Self {
        Self {
            inner,
            hash: blake3::Hasher::new(),
        }
    }
}

impl<T: Read> Read for HashIo<T> {
    fn read(&mut self, data: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(data)?;
        self.hash.update(&data[..n]);
        Ok(n)
    }
}

impl<T: Write> Write for HashIo<T> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let n = self.inner.write(data)?;
        self.hash.update(&data[..n]);
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}
