use super::super::{solidworks, structured_plan};
use super::containers::{noise, solidworks as document};
use super::{covers, store};

fn parts(edited: u64) -> Vec<(String, Vec<u8>)> {
    vec![
        ("_MO_VERSION_15000/History".into(), noise(1, 40)),
        ("Contents/Definition".into(), noise(2, 300_000)),
        ("Contents/Config-0-Partition".into(), noise(edited, 40_000)),
        ("Contents/DisplayLists".into(), noise(3, 200_000)),
        ("PreviewPNG".into(), noise(4, 9_000)),
    ]
}

#[test]
fn blocks_are_located_under_every_name_rotation() {
    for turn in 0..8 {
        let bytes = document(&parts(9), turn);
        assert!(solidworks::recognizes(&bytes));
        let regions = solidworks::scan(&bytes).unwrap();
        assert_eq!(regions.payloads.len(), 5, "{turn}");
        for (range, (_, data)) in regions.payloads.iter().zip(parts(9)) {
            assert!(bytes[range.clone()].ends_with(&data[data.len() - 32..]));
        }
        covers(&regions.slices(&bytes).unwrap(), bytes.len());
    }
}

#[test]
fn a_revised_part_reuses_its_unchanged_blocks() {
    let (_dir, store) = store();
    let first = document(&parts(9), 3);
    let plan = structured_plan(&first, &store).unwrap().unwrap();
    assert!(!plan.reuses);
    plan.persist(&store).unwrap();

    let second = document(&parts(10), 3);
    let plan = structured_plan(&second, &store).unwrap().unwrap();
    assert!(plan.reuses);
    assert!(
        plan.new_bytes * 5 < second.len() as u64,
        "{}",
        plan.new_bytes
    );
    let layout = plan.persist(&store).unwrap();
    assert!(crate::mesh::decode_layout(&layout, &store).unwrap() == second);
}

#[test]
fn files_without_a_document_stream_are_declined() {
    let other = document(&[("notes.txt".into(), noise(1, 90_000))], 0);
    assert!(solidworks::recognizes(&other));
    assert!(solidworks::scan(&other).is_none());
    assert!(!solidworks::recognizes(&noise(5, 200_000)));

    let good = document(&parts(9), 5);
    for len in (0..good.len()).step_by(4_999) {
        if let Some(regions) = solidworks::scan(&good[..len]) {
            assert!(regions.payloads.iter().all(|range| range.end <= len));
        }
    }
}
