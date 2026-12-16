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
mod container;
#[doc(hidden)]
pub mod face_match;
pub mod foam;
mod payload;
pub mod points;
#[doc(hidden)]
pub mod precision;
mod topology;

pub use topology::{
    decode_topology, decode_topology_with_report, encode_topology, encode_topology_with_report,
};
