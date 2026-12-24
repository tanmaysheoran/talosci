use std::collections::BTreeSet;
use std::fs;

use serde_json::{json, Value};
use talos_core::cas::{ChunkRef, Hash, Layout};
use talos_core::mesh::generate_parametric_wing_stl;
use talos_core::objects::ActorType;
use talos_core::repo::{AddOptions, TalosRepo};
use talos_core::TalosError;

fn repeated() -> (Hash, Layout, [Hash; 2]) {
    let (first, second) = (Hash::of_bytes(b"aa"), Hash::of_bytes(b"bb"));
    let content = Hash::of_bytes(b"bbaabb");
    let chunks = [second, first, second]
        .into_iter()
        .zip([0, 2, 4])
        .map(|(hash, offset)| ChunkRef {
            hash,
            offset,
            size: 2,
        })
        .collect();
    (
        content,
        Layout::raw_cdc(content, 6, chunks),
        [second, first],
    )
}

#[test]
fn selected_layouts_across_history_report_their_exact_dependencies() {
    let temp = tempfile::tempdir().unwrap();
    let repo = TalosRepo::init(temp.path(), false).unwrap();
    for (message, angle) in [("first", 12.0), ("second", 15.0)] {
        let wing = generate_parametric_wing_stl(1200.0, 350.0, angle, 200, 40, false);
        fs::write(temp.path().join("wing.stl"), wing).unwrap();
        fs::write(temp.path().join("note.txt"), message).unwrap();
        fs::write(temp.path().join("empty.txt"), b"").unwrap();
        repo.add(
            &["wing.stl".into(), "note.txt".into(), "empty.txt".into()],
            &AddOptions::default(),
        )
        .unwrap();
        repo.commit(
            message,
            Some("test"),
            ActorType::Human,
            vec![],
            None,
            vec![],
        )
        .unwrap();
    }

    let inventory = repo.collect_sync_inventory("HEAD").unwrap();
    let mut encodings = BTreeSet::new();
    let mut chunks = BTreeSet::new();
    for content in &inventory.layouts {
        let raw = repo.export_raw_blob("layout", content).unwrap();
        let selected = repo.load_layout(content).unwrap();
        let (size, found) = TalosRepo::inspect_outgoing_layout(content, &raw, None).unwrap();
        assert_eq!(size, selected.size_bytes);
        assert_eq!(
            TalosRepo::inspect_outgoing_layout(content, &raw, Some(size)).unwrap(),
            (size, found.clone())
        );
        let unique: BTreeSet<_> = found.iter().copied().collect();
        assert_eq!(unique.len(), found.len());
        assert_eq!(unique, selected.referenced_chunks().into_iter().collect());
        encodings.insert(selected.encoding_name());
        chunks.extend(unique);
    }
    assert_eq!(encodings, BTreeSet::from(["mesh-cells-v1", "raw-cdc"]));
    assert_eq!(chunks.into_iter().collect::<Vec<_>>(), inventory.chunks);
}

#[test]
fn repeated_chunks_are_reported_once_in_reference_order() {
    let (content, layout, expected) = repeated();
    let raw = serde_json::to_vec(&layout).unwrap();
    assert_eq!(
        TalosRepo::inspect_outgoing_layout(&content, &raw, Some(6)).unwrap(),
        (6, expected.to_vec())
    );
}

#[test]
fn a_layout_must_match_its_content_key_and_logical_size() {
    let (content, layout, _) = repeated();
    let raw = serde_json::to_vec(&layout).unwrap();
    let other = Hash::of_bytes(b"other");
    assert!(matches!(
        TalosRepo::inspect_outgoing_layout(&other, &raw, Some(6)),
        Err(TalosError::ContentHashMismatch { expected, actual })
            if expected == other.to_hex() && actual == content.to_hex()
    ));
    for size in [0, 5, 7, u64::MAX] {
        assert!(matches!(
            TalosRepo::inspect_outgoing_layout(&content, &raw, Some(size)),
            Err(TalosError::InvalidOperation(_))
        ));
    }
}

#[test]
fn malformed_layouts_are_rejected() {
    let (content, layout, _) = repeated();
    let valid = serde_json::to_value(&layout).unwrap();
    let edits: [(&str, Value); 8] = [
        ("/type", json!("tree")),
        ("/schema_version", json!(2)),
        ("/encoding", json!("future-v9")),
        ("/size_bytes", json!(7)),
        ("/chunks", json!([])),
        ("/chunks/1/offset", json!(3)),
        ("/chunks/1/size", json!(0)),
        ("/chunks/0/hash", json!("short")),
    ];
    for (pointer, value) in edits {
        let mut changed = valid.clone();
        *changed.pointer_mut(pointer).unwrap() = value;
        let raw = serde_json::to_vec(&changed).unwrap();
        assert!(
            TalosRepo::inspect_outgoing_layout(&content, &raw, None).is_err(),
            "accepted a changed {pointer}"
        );
    }
    let raw = serde_json::to_vec(&valid).unwrap();
    let trailing = [&raw[..], b"{}"].concat();
    for bytes in [
        &b""[..],
        &b"[]"[..],
        &raw[..raw.len() - 1],
        trailing.as_slice(),
    ] {
        assert!(TalosRepo::inspect_outgoing_layout(&content, bytes, None).is_err());
    }
}
