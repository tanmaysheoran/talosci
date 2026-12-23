use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use tempfile::TempDir;

use super::{
    check_size, copy_verified, write_stream, ChunkSource, Layout, LayoutBody, PolyMeshDecoder,
    PolyMeshRole, BASE_POINTS,
};
use crate::error::{Result, TalosError};
use crate::polymesh::{points, scratch_output_lengths};

const FILESYSTEM_SLACK: u64 = 64 * 1024;

#[cfg(target_os = "macos")]
const SPACE_ERRORS: &[i32] = &[28, 27, 69];
#[cfg(any(target_os = "linux", target_os = "android"))]
const SPACE_ERRORS: &[i32] = &[28, 27, 122];
#[cfg(all(
    unix,
    not(any(target_os = "macos", target_os = "linux", target_os = "android"))
))]
const SPACE_ERRORS: &[i32] = &[28, 27];
#[cfg(windows)]
const SPACE_ERRORS: &[i32] = &[112, 39];
#[cfg(not(any(unix, windows)))]
const SPACE_ERRORS: &[i32] = &[112];

#[derive(Debug, thiserror::Error)]
#[error("insufficient scratch space in '{}': {detail}", directory.display())]
struct InsufficientScratch {
    directory: PathBuf,
    detail: String,
}

fn insufficient(directory: &Path, kind: io::ErrorKind, detail: String) -> TalosError {
    let error = InsufficientScratch {
        directory: directory.into(),
        detail,
    };
    io::Error::new(kind, error).into()
}

pub(super) fn create<S: ChunkSource + ?Sized>(source: &S) -> io::Result<TempDir> {
    match source.scratch_directory() {
        Some(directory) => tempfile::tempdir_in(directory),
        None => tempfile::tempdir(),
    }
}

pub(crate) fn require(directory: &Path, phase: &str, sizes: &[u64]) -> Result<()> {
    let needed = sizes
        .iter()
        .fold(FILESYSTEM_SLACK, |total, size| total.saturating_add(*size));
    match fs2::available_space(directory) {
        Ok(available) if available < needed => Err(insufficient(
            directory,
            io::Error::from_raw_os_error(SPACE_ERRORS[0]).kind(),
            format!("{phase} needs {needed} bytes, {available} available"),
        )),
        _ => Ok(()),
    }
}

pub(crate) fn explain(error: TalosError, directory: &Path) -> TalosError {
    let TalosError::Io(cause) = &error else {
        return error;
    };
    if !is_space_error(cause) {
        return error;
    }
    insufficient(directory, cause.kind(), cause.to_string())
}

fn is_space_error(cause: &io::Error) -> bool {
    let mut error: &(dyn std::error::Error + 'static) = cause;
    let mut kind = cause.kind();
    loop {
        if error.is::<InsufficientScratch>() {
            return false;
        }
        if let Some(cause) = error.downcast_ref::<io::Error>() {
            if let Some(code) = cause.raw_os_error() {
                return SPACE_ERRORS.contains(&code);
            }
            kind = cause.kind();
            if let Some(inner) = cause.get_ref() {
                error = inner;
                continue;
            }
        }
        let Some(source) = error.source() else {
            break;
        };
        error = source;
    }
    kind != io::ErrorKind::Other
        && kind != io::Error::from_raw_os_error(i32::MAX).kind()
        && SPACE_ERRORS
            .iter()
            .any(|&code| io::Error::from_raw_os_error(code).kind() == kind)
}

pub(super) fn require_outputs(layout: &Layout, role: PolyMeshRole, patch: &Path) -> Result<()> {
    let Some(outputs) = scratch_output_lengths(File::open(patch)?)? else {
        return Ok(());
    };
    for &(name, length) in &outputs {
        if name == role.file_name() {
            check_size(layout, length)?;
        }
    }
    let directory = patch.parent().unwrap_or(Path::new("."));
    require(
        directory,
        "topology outputs",
        &outputs.map(|(_, length)| length),
    )
}

impl PolyMeshDecoder {
    pub(crate) fn verify<S: ChunkSource + ?Sized>(
        &mut self,
        layout: &Layout,
        source: &S,
    ) -> Result<()> {
        let result = if matches!(
            layout.body,
            LayoutBody::PolyMeshDeltaV1 {
                role: PolyMeshRole::Points,
                ..
            }
        ) {
            self.verify_points(layout, source)
        } else {
            self.with_decoded(layout, source, true, |path, movable| {
                copy_verified(layout, path, &mut io::sink())?;
                if movable {
                    fs::remove_file(path)?;
                }
                Ok(())
            })
        };
        result.map_err(|error| match source.scratch_directory() {
            Some(directory) => explain(error, directory),
            None => explain(error, &std::env::temp_dir()),
        })
    }

    fn verify_points<S: ChunkSource + ?Sized>(&self, layout: &Layout, source: &S) -> Result<()> {
        layout.validate_polymesh_delta()?;
        let LayoutBody::PolyMeshDeltaV1 {
            base,
            patch,
            chunks,
            ..
        } = &layout.body
        else {
            return Err(TalosError::MeshCodec(
                "expected a polyMesh delta layout".into(),
            ));
        };
        let (base_refs, patch_refs) = chunks.split_at(base[0].chunk_count as usize);
        let cached = self
            .topology
            .as_ref()
            .and_then(|topology| topology.base_points(&base[0], base_refs));
        let scratch = create(source)?;
        let base_size = if cached.is_some() { 0 } else { base[0].size };
        require(scratch.path(), "points inputs", &[base_size, patch.size])?;
        let base_points = match cached {
            Some(path) => path,
            None => {
                let path = scratch.path().join(BASE_POINTS);
                write_stream(source, base_refs, base[0].hash, &path)?;
                path
            }
        };
        let patch_path = scratch.path().join("patch");
        write_stream(source, patch_refs, patch.hash, &patch_path)?;
        let expected = blake3::Hash::from_bytes(layout.content_hash.0);
        points::verify(&base_points, &patch_path, (layout.size_bytes, expected))?;
        scratch.close()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preflight_and_write_failures_report_the_scratch_directory_once() {
        let root = tempfile::tempdir().unwrap();
        require(root.path(), "small", &[1]).unwrap();
        let refused = require(root.path(), "topology inputs", &[u64::MAX, 1]).unwrap_err();
        let text = refused.to_string();
        assert!(text.contains("insufficient scratch space"), "{text}");
        assert!(text.contains("topology inputs needs"), "{text}");
        assert_eq!(explain(refused, Path::new("other")).to_string(), text);

        for &code in SPACE_ERRORS {
            let error = explain(io::Error::from_raw_os_error(code).into(), root.path());
            assert!(error.to_string().contains("insufficient scratch space"));
        }
    }

    #[test]
    fn scratch_context_preserves_wrapped_space_errors_but_not_generic_io_errors() {
        let root = Path::new("scratch");
        #[derive(Debug, thiserror::Error)]
        #[error("write failed: {0}")]
        struct WriteError(#[source] io::Error);

        let disk_full = io::Error::from_raw_os_error(SPACE_ERRORS[0]);
        let wrapped = io::Error::other(WriteError(disk_full));
        assert_eq!(wrapped.raw_os_error(), None);
        let explained = explain(wrapped.into(), root);
        assert!(explained.to_string().contains("insufficient scratch space"));
        let TalosError::Io(explained) = explained else {
            panic!("expected an I/O error");
        };
        let wrapped: TalosError = io::Error::other(WriteError(explained)).into();
        let original = wrapped.to_string();
        assert_eq!(explain(wrapped, root).to_string(), original);

        let unknown = io::Error::from_raw_os_error(i32::MAX);
        for error in [
            io::Error::from(io::ErrorKind::PermissionDenied),
            io::Error::other("unrelated error"),
            io::Error::from(unknown.kind()),
            io::Error::other(WriteError(unknown)),
        ] {
            assert!(!explain(error.into(), root)
                .to_string()
                .contains("insufficient scratch space"));
        }
    }
}
