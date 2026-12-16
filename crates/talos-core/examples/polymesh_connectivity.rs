//! Compare OpenFOAM face cycles and cell incidence under a supplied injective vertex map.

use talos_core::polymesh::{cell_match, face_match, foam, precision};

use std::env;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use foam::{bad, Mesh, Result};

fn run() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let [base, target, vertex_map] = args.as_slice() else {
        return Err(bad(
            "usage: TMPDIR=<disk-backed-dir> polymesh_connectivity BASE_POLYMESH_DIR \
             TARGET_POLYMESH_DIR TARGET_TO_BASE_MAP",
        ));
    };
    let tmp = env::var_os("TMPDIR").map(PathBuf::from).ok_or_else(|| {
        bad("set TMPDIR to a disk-backed directory with space for face partitions")
    })?;
    let vertex_map = PathBuf::from(vertex_map);
    if !vertex_map.is_file() {
        return Err(bad(format!(
            "{}: published vertex map is missing",
            vertex_map.display()
        )));
    }
    let start = Instant::now();
    let base_dir = PathBuf::from(base);
    let target_dir = PathBuf::from(target);
    let base = Mesh::open(&base_dir)?;
    let target = Mesh::open(&target_dir)?;
    println!(
        "base_mesh: points={} faces={} internal_faces={} boundary_faces={} cells={}",
        base.n_points,
        base.faces.len(),
        base.incidence.internal,
        base.faces.len() - base.incidence.internal,
        base.incidence.degree.len()
    );
    println!(
        "target_mesh: points={} faces={} internal_faces={} boundary_faces={} cells={}",
        target.n_points,
        target.faces.len(),
        target.incidence.internal,
        target.faces.len() - target.incidence.internal,
        target.incidence.degree.len()
    );
    let (vertices, paired, same_index) =
        foam::vertex_map(&vertex_map, base.n_points, target.n_points)?;
    println!(
        "target_vertices: paired={paired} unpaired={} same_vertex_label={same_index}",
        target.n_points - paired
    );
    eprintln!(
        "input validation and cell degrees: {:.2}s",
        start.elapsed().as_secs_f64()
    );

    let stage = Instant::now();
    let (point_classes, histogram) = precision::point_classes(&base_dir, &target_dir, &vertices)?;
    println!("{}", precision::summary("paired_points", &histogram));
    eprintln!(
        "paired vertex separations: {:.2}s",
        stage.elapsed().as_secs_f64()
    );
    let (face_map, face_classes) =
        face_match::match_faces(&base, &target, &vertices, point_classes, &tmp, &|message| {
            println!("{message}")
        })?;
    drop(vertices);
    let stage = Instant::now();
    let (cell_map, stats) =
        cell_match::match_cells(&base.incidence, &target.incidence, &face_map, &face_classes);
    drop(face_classes);
    println!(
        "target_cells: total={} eligible={} missing_face={} eligible_no_match={} eligible_ambiguous={} \
         eligible_reused_candidate={} matched={} same_cell_label={}",
        cell_map.len(), stats.eligible, cell_map.len() - stats.eligible, stats.no_match,
        stats.ambiguous, stats.reused_candidates, stats.matched, stats.same_index
    );
    println!("{}", precision::summary("target_cells", &stats.separation));
    eprintln!("cell matching: {:.2}s", stage.elapsed().as_secs_f64());

    let stage = Instant::now();
    let stats = cell_match::adjacency(&base.incidence, &target.incidence, &face_map, &cell_map);
    println!(
        "adjacency: internal_both_endpoints_matched={} internal_same_unordered_pair={} \
         boundary_owner_matched={} boundary_same_owner={}",
        stats.internal_both_matched,
        stats.internal_same_unordered_pair,
        stats.boundary_owner_matched,
        stats.boundary_same_owner
    );
    eprintln!("adjacency check: {:.2}s", stage.elapsed().as_secs_f64());
    eprintln!("total elapsed: {:.2}s", start.elapsed().as_secs_f64());
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("polymesh_connectivity: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use super::*;
    use crate::foam::NONE;

    fn write_foam(dir: &Path, object: &str, class: &str, contents: &[u8]) {
        let mut file = format!(
            "/* heading */\nFoamFile {{ format binary; class {class}; \
            arch \"LSB;label=32;scalar=64\"; object {object}; }}\n/* separator */\n"
        )
        .into_bytes();
        file.extend_from_slice(contents);
        fs::write(dir.join(object), file).unwrap();
    }

    fn raw_words(labels: &[u32]) -> Vec<u8> {
        labels
            .iter()
            .flat_map(|label| label.to_le_bytes())
            .collect()
    }

    fn word_list(labels: &[u32]) -> Vec<u8> {
        let mut bytes = format!("{}\n(", labels.len()).into_bytes();
        bytes.extend(raw_words(labels));
        bytes.push(b')');
        bytes
    }

    fn write_mesh(dir: &Path, polygons: &[&[u32]], owners: &[u32], neighbours: &[u32]) {
        fs::create_dir(dir).unwrap();
        let mut points = b"8\n(".to_vec();
        points.extend_from_slice(&[0; 8 * 24]);
        points.extend_from_slice(b")\n");
        write_foam(dir, "points", "vectorField", &points);

        let mut offsets = vec![0];
        let mut labels = Vec::new();
        for polygon in polygons {
            labels.extend_from_slice(polygon);
            offsets.push(labels.len() as u32);
        }
        let mut faces = word_list(&offsets);
        faces.extend(word_list(&labels));
        write_foam(dir, "faces", "faceCompactList", &faces);

        let boundary = format!(
            "1\n(wall {{type wall; startFace 1; nFaces {};}})\n",
            polygons.len() - 1
        );
        write_foam(dir, "boundary", "polyBoundaryMesh", boundary.as_bytes());
        write_foam(dir, "owner", "labelList", &word_list(owners));
        write_foam(dir, "neighbour", "labelList", &word_list(neighbours));
    }

    const BASE_POLYGONS: &[&[u32]] = &[&[0, 1, 2], &[1, 2, 3], &[0, 1, 4], &[0, 2, 5]];
    // Each target vertex 0..5 maps to base vertices 2, 5, 1, 4, 0, 3 respectively.
    // Rotate most cycles, reverse the first, and put the boundary faces in another order.
    const TARGET_POLYGONS: &[&[u32]] = &[&[4, 0, 2], &[0, 1, 4], &[5, 2, 0], &[3, 4, 2]];
    const VERTICES: &[u32] = &[2, 5, 1, 4, 0, 3, NONE, NONE];

    #[test]
    fn permuted_labels_and_faces_preserve_exact_cell_incidence() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().join("base");
        let target = tmp.path().join("target");
        write_mesh(&base, BASE_POLYGONS, &[0, 0, 0, 1], &[1, NONE, NONE, NONE]);
        write_mesh(&target, TARGET_POLYGONS, &[0, 0, 1, 1], &[1]);
        let base = Mesh::open(&base).unwrap();
        let target = Mesh::open(&target).unwrap();
        let vertex_file = tmp.path().join("vertices");
        fs::write(&vertex_file, raw_words(VERTICES)).unwrap();
        let (vertices, paired, same_label) = foam::vertex_map(&vertex_file, 8, 8).unwrap();
        assert_eq!((paired, same_label), (6, 0));

        // One high-separation vertex on each of two faces determines the two cell maxima.
        let vertex_classes = vec![0, 2, 0, 0, 0, 5, precision::UNPAIRED, precision::UNPAIRED];
        let (face_map, face_classes) = face_match::match_faces(
            &base,
            &target,
            &vertices,
            vertex_classes,
            tmp.path(),
            &|_| {},
        )
        .unwrap();
        assert_eq!(face_map, [0, 3, 1, 2]);
        assert_eq!(face_classes, [0, 2, 5, 0]);
        let (cell_map, stats) =
            cell_match::match_cells(&base.incidence, &target.incidence, &face_map, &face_classes);
        assert_eq!(cell_map, [1, 0]);
        assert_eq!((stats.eligible, stats.matched, stats.same_index), (2, 2, 0));
        assert_eq!(stats.separation, [0, 0, 1, 0, 0, 1]);
        let adjacency =
            cell_match::adjacency(&base.incidence, &target.incidence, &face_map, &cell_map);
        assert_eq!(adjacency.internal_both_matched, 1);
        assert_eq!(adjacency.internal_same_unordered_pair, 1);
        assert_eq!(adjacency.boundary_owner_matched, 3);
        assert_eq!(adjacency.boundary_same_owner, 3);

        let (_, stats) = cell_match::match_cells(
            &base.incidence,
            &target.incidence,
            &[0, 3, 1, NONE],
            &face_classes,
        );
        assert_eq!((stats.eligible, stats.matched), (1, 1));
    }

    #[test]
    fn exact_face_matches_do_not_imply_matching_cells() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().join("base");
        let target = tmp.path().join("target");
        let smaller = tmp.path().join("smaller");
        write_mesh(&base, BASE_POLYGONS, &[0, 0, 0, 1], &[1]);
        write_mesh(&target, TARGET_POLYGONS, &[0, 1, 0, 1], &[1]);
        write_mesh(&smaller, &BASE_POLYGONS[..3], &[0, 1, 1], &[1]);
        let base = Mesh::open(&base).unwrap();
        let target = Mesh::open(&target).unwrap();
        let smaller = Mesh::open(&smaller).unwrap();
        let (_, stats) =
            cell_match::match_cells(&base.incidence, &target.incidence, &[0, 3, 1, 2], &[0; 4]);
        assert_eq!((stats.eligible, stats.matched, stats.no_match), (2, 0, 2));
        let (map, stats) =
            cell_match::match_cells(&base.incidence, &smaller.incidence, &[0, 1, 2], &[0; 3]);
        assert_eq!(map, [NONE, 0]);
        assert_eq!((stats.eligible, stats.matched, stats.no_match), (2, 1, 1));
    }

    #[test]
    fn duplicate_cycles_are_not_mapped_and_missing_vertices_are_excluded() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().join("base");
        let target = tmp.path().join("target");
        write_mesh(&base, BASE_POLYGONS, &[0, 0, 0, 1], &[1]);
        let polygons: &[&[u32]] = &[&[4, 0, 2], &[2, 0, 4], &[0, 1, 6], &[3, 4, 2]];
        write_mesh(&target, polygons, &[0, 0, 1, 1], &[1]);
        let base = Mesh::open(&base).unwrap();
        let target = Mesh::open(&target).unwrap();
        let classes = vec![0, 0, 0, 0, 0, 0, precision::UNPAIRED, precision::UNPAIRED];
        let (map, _) = face_match::match_faces(
            &base,
            &target,
            &raw_words(VERTICES),
            classes,
            tmp.path(),
            &|_| {},
        )
        .unwrap();
        assert_eq!(map, [NONE, NONE, NONE, 2]);
    }

    #[test]
    fn invalid_padding_and_vertex_maps_are_rejected() {
        let tmp = tempfile::tempdir().unwrap();
        let bad = tmp.path().join("bad");
        write_mesh(&bad, BASE_POLYGONS, &[0, 0, 0, 1], &[1, NONE, 0, NONE]);
        assert!(matches!(Mesh::open(&bad), Err(error) if error.to_string().contains("must be -1")));
        let vertex_file = tmp.path().join("vertices");
        for labels in [&[0, 0][..], &[0, 4], &[0]] {
            fs::write(&vertex_file, raw_words(labels)).unwrap();
            assert!(foam::vertex_map(&vertex_file, 4, 2).is_err());
        }
    }

    #[test]
    fn identical_incident_sets_on_two_baseline_cells_are_ambiguous() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().join("base");
        let target = tmp.path().join("target");
        write_mesh(&base, &BASE_POLYGONS[..1], &[0], &[1]);
        write_mesh(&target, &BASE_POLYGONS[..1], &[0], &[1]);
        let base = Mesh::open(&base).unwrap();
        let target = Mesh::open(&target).unwrap();
        let (map, stats) = cell_match::match_cells(&base.incidence, &target.incidence, &[0], &[0]);
        assert_eq!(map, [NONE, NONE]);
        assert_eq!((stats.eligible, stats.ambiguous, stats.matched), (2, 2, 0));
    }

    #[test]
    fn sole_baseline_cell_is_not_reused_by_two_target_cells() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().join("base");
        let target = tmp.path().join("target");
        write_mesh(&base, &BASE_POLYGONS[..1], &[0], &[NONE]);
        write_foam(
            &base,
            "boundary",
            "polyBoundaryMesh",
            b"1\n(wall {type wall; startFace 0; nFaces 1;})\n",
        );
        write_mesh(&target, &BASE_POLYGONS[..1], &[0], &[1]);
        let base = Mesh::open(&base).unwrap();
        let target = Mesh::open(&target).unwrap();
        let (map, stats) = cell_match::match_cells(&base.incidence, &target.incidence, &[0], &[0]);
        assert_eq!(map, [NONE, NONE]);
        assert_eq!(
            (stats.eligible, stats.reused_candidates, stats.matched),
            (2, 2, 0)
        );
    }
}
