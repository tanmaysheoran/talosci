//! Deterministic exact file writers for OpenFOAM binary `polyMesh` files preserving framing.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use crate::polymesh::foam::Result;
use crate::polymesh::view::NeighbourPadding;

/// Write a binary OpenFOAM `points` file using exact prefix/suffix framing and 24-byte triples.
pub fn write_points_with_framing(
    prefix: &[u8],
    suffix: &[u8],
    triples: impl IntoIterator<Item = [u8; 24]>,
    dest: &Path,
) -> Result<()> {
    let mut writer = BufWriter::new(File::create(dest)?);
    writer.write_all(prefix)?;
    for triple in triples {
        writer.write_all(&triple)?;
    }
    writer.write_all(suffix)?;
    writer.flush()?;
    Ok(())
}

/// Write a binary OpenFOAM `points` file with a newly constructed header for a changed point count.
pub fn write_points_fresh(location: &str, triples: &[[u8; 24]], dest: &Path) -> Result<()> {
    let mut writer = BufWriter::new(File::create(dest)?);
    write!(
        writer,
        "FoamFile\n{{\n    version     2.0;\n    format      binary;\n    class       vectorField;\n    arch        \"LSB;label=32;scalar=64\";\n    location    \"{location}\";\n    object      points;\n}}\n{}\n(",
        triples.len()
    )?;
    for triple in triples {
        writer.write_all(triple)?;
    }
    writer.write_all(b")\n")?;
    writer.flush()?;
    Ok(())
}

/// Write a binary OpenFOAM `faces` compact list using exact framing slices.
pub fn write_faces_with_framing(
    framing: [&[u8]; 3],
    offsets: &[u32],
    labels: &[u32],
    dest: &Path,
) -> Result<()> {
    let mut writer = BufWriter::new(File::create(dest)?);
    writer.write_all(framing[0])?;
    for &off in offsets {
        writer.write_all(&off.to_le_bytes())?;
    }
    writer.write_all(framing[1])?;
    for &lbl in labels {
        writer.write_all(&lbl.to_le_bytes())?;
    }
    writer.write_all(framing[2])?;
    writer.flush()?;
    Ok(())
}

/// Write a binary OpenFOAM `faces` compact list with freshly generated counts and headers.
pub fn write_faces_fresh(
    location: &str,
    offsets: &[u32],
    labels: &[u32],
    dest: &Path,
) -> Result<()> {
    let mut writer = BufWriter::new(File::create(dest)?);
    write!(
        writer,
        "FoamFile\n{{\n    version     2.0;\n    format      binary;\n    class       faceCompactList;\n    arch        \"LSB;label=32;scalar=64\";\n    location    \"{location}\";\n    object      faces;\n}}\n{}\n(",
        offsets.len()
    )?;
    for &off in offsets {
        writer.write_all(&off.to_le_bytes())?;
    }
    write!(writer, ")\n{}\n(", labels.len())?;
    for &lbl in labels {
        writer.write_all(&lbl.to_le_bytes())?;
    }
    writer.write_all(b")\n")?;
    writer.flush()?;
    Ok(())
}

/// Write a binary OpenFOAM `owner` or `neighbour` label list using exact framing.
pub fn write_labels_with_framing(
    prefix: &[u8],
    suffix: &[u8],
    labels: &[u32],
    dest: &Path,
) -> Result<()> {
    let mut writer = BufWriter::new(File::create(dest)?);
    writer.write_all(prefix)?;
    for &lbl in labels {
        writer.write_all(&lbl.to_le_bytes())?;
    }
    writer.write_all(suffix)?;
    writer.flush()?;
    Ok(())
}

/// Mesh element counts recorded in OpenFOAM binary labelList header notes.
#[derive(Debug, Clone, Copy)]
pub struct MeshHeaderCounts {
    pub n_points: usize,
    pub n_cells: usize,
    pub n_faces: usize,
    pub n_internal: usize,
}

/// Specification tuple for writing one OpenFOAM `boundary` patch entry.
pub type BoundaryPatchSpec = (String, String, usize, usize, Vec<(String, String)>);

/// Write a binary OpenFOAM `owner` or `neighbour` label list with fresh header notes and padding.
pub fn write_labels_fresh(
    location: &str,
    object: &str,
    counts: MeshHeaderCounts,
    labels: &[u32],
    dest: &Path,
) -> Result<()> {
    let mut writer = BufWriter::new(File::create(dest)?);
    write!(
        writer,
        "FoamFile\n{{\n    version     2.0;\n    format      binary;\n    class       labelList;\n    arch        \"LSB;label=32;scalar=64\";\n    note        \"nPoints:{} nCells:{} nFaces:{} nInternalFaces:{}\";\n    location    \"{location}\";\n    object      {object};\n}}\n{}\n(",
        counts.n_points,
        counts.n_cells,
        counts.n_faces,
        counts.n_internal,
        labels.len()
    )?;
    for &lbl in labels {
        writer.write_all(&lbl.to_le_bytes())?;
    }
    writer.write_all(b")\n")?;
    writer.flush()?;
    Ok(())
}

/// Materialize `neighbour` labels honoring the requested padding convention.
pub fn format_neighbour_labels(
    internal_neighbours: &[u32],
    total_faces: usize,
    padding: NeighbourPadding,
) -> Vec<u32> {
    let mut out = internal_neighbours.to_vec();
    if padding == NeighbourPadding::PaddedNegOne && out.len() < total_faces {
        out.resize(total_faces, u32::MAX);
    }
    out
}

/// Write an OpenFOAM `boundary` file from explicit patch specifications.
pub fn write_boundary_fresh(
    location: &str,
    patches: &[BoundaryPatchSpec],
    dest: &Path,
) -> Result<()> {
    let mut writer = BufWriter::new(File::create(dest)?);
    write!(
        writer,
        "FoamFile\n{{\n    version     2.0;\n    format      ascii;\n    class       polyBoundaryMesh;\n    location    \"{location}\";\n    object      boundary;\n}}\n{}\n(\n",
        patches.len()
    )?;
    for (name, patch_type, start_face, n_faces, extras) in patches {
        writeln!(writer, "    {name}")?;
        writeln!(writer, "    {{")?;
        writeln!(writer, "        type            {patch_type};")?;
        for (k, v) in extras {
            writeln!(writer, "        {k}            {v};")?;
        }
        writeln!(writer, "        nFaces          {n_faces};")?;
        writeln!(writer, "        startFace       {start_face};")?;
        writeln!(writer, "    }}")?;
    }
    writer.write_all(b")\n")?;
    writer.flush()?;
    Ok(())
}
