use std::collections::BTreeSet;

use super::*;
use crate::mesh::meta::compute_semantic_meta_from_stl;
use crate::mesh::stl::{build_binary_stl_from_tris, parse_binary_stl};
use crate::repo::{ChunkOrigin, TalosRepo};
use stl::{CaptureLimits, CAPTURE_LIMITS};

fn rotated_repeats() -> Vec<u8> {
    let v = [[0., 0., 0.], [1., 0., 0.], [0., 1., 1.]];
    let triangles: Vec<_> = (0..3200)
        .map(|i| {
            let corners = [v[i % 3], v[(i + 1) % 3], v[(i + 2) % 3]];
            ([4., 3., 2.], corners, 7)
        })
        .collect();
    build_binary_stl_from_tris("capture budget", &triangles, b"")
}

fn encode(bytes: &[u8], store: &FsChunkStore, limits: CaptureLimits) -> EncodeOutcome {
    let config = MeshCodecConfig::default();
    let kind = ArtifactKind::CadStl;
    stl::encode("part.stl", kind, bytes, &config, store, limits).unwrap()
}

#[test]
fn a_capture_limited_stl_keeps_its_identity_when_the_policy_changes() {
    let bytes = rotated_repeats();
    let priced = encode(&bytes, &store().1, CAPTURE_LIMITS);
    assert_ne!(priced.fallback_reason, Some(FallbackReason::CandidateLimit));
    let file_order = compute_semantic_meta_from_stl(&parse_binary_stl(&bytes).unwrap());
    assert_ne!(priced.semantic_meta.as_ref(), Some(&file_order));

    for limits in [
        CaptureLimits {
            bytes: 1,
            ..CAPTURE_LIMITS
        },
        CaptureLimits {
            chunks: 1,
            ..CAPTURE_LIMITS
        },
    ] {
        let temp = tempfile::tempdir().unwrap();
        let mut repo = TalosRepo::init(temp.path(), true).unwrap();
        let limited = encode(&bytes, &repo.chunks, limits);
        assert_eq!(
            limited.fallback_reason,
            Some(FallbackReason::CandidateLimit)
        );
        assert_eq!(limited.semantic_meta, priced.semantic_meta);
        assert!(matches!(limited.layout.body, LayoutBody::RawCdc { .. }));
        let stored: BTreeSet<_> = repo.chunks.list_all().unwrap().into_iter().collect();
        let required: BTreeSet<_> = limited.layout.referenced_chunks().into_iter().collect();
        assert_eq!(stored, required);

        let layout = limited.layout.clone();
        let (artifact_id, _, _, reason) = repo
            .store_ingested_layout(
                ArtifactKind::CadStl,
                limited.layout,
                limited.semantic_meta,
                limited.fallback_reason.map(|r| r.as_str().to_string()),
                ChunkOrigin::Encoder,
            )
            .unwrap();
        assert_eq!(reason.as_deref(), Some("candidate_limit"));

        for adaptive in [true, false] {
            repo.config.codec.adaptive = Some(adaptive);
            for name in ["part.stl", "renamed.stl"] {
                let report = repo.ingest_bytes(name, &bytes).unwrap();
                assert_eq!(report.artifact_id, artifact_id, "{name} {adaptive}");
                assert_eq!(report.fallback_reason, reason);
            }
        }
        for config in [
            MeshCodecConfig::default(),
            MeshCodecConfig {
                max_bytes: 1,
                ..MeshCodecConfig::default()
            },
            MeshCodecConfig {
                enabled: false,
                ..MeshCodecConfig::default()
            },
        ] {
            let (id, _, _, fallback) = repo
                .ingest_bytes_with_config("explicit.stl", &bytes, &config)
                .unwrap();
            assert_eq!(id, artifact_id, "{config:?}");
            assert_eq!(fallback, reason);
        }
        assert_eq!(repo.load_layout(&layout.content_hash).unwrap(), layout);
        assert_eq!(repo.read_artifact_bytes(&artifact_id).unwrap(), bytes);
    }
}

#[test]
fn an_stl_over_the_byte_limit_keeps_file_order_semantics_on_reuse() {
    let bytes = rotated_repeats();
    let file_order = compute_semantic_meta_from_stl(&parse_binary_stl(&bytes).unwrap());
    let temp = tempfile::tempdir().unwrap();
    let mut repo = TalosRepo::init(temp.path(), true).unwrap();
    let over = MeshCodecConfig {
        max_bytes: bytes.len() - 1,
        ..MeshCodecConfig::default()
    };
    repo.config.codec.adaptive = Some(true);
    let (_, artifact, encoding, reason) = repo
        .ingest_bytes_with_policy("part.stl", &bytes, &over, false)
        .unwrap();
    assert_eq!(encoding, "raw-cdc");
    assert_eq!(reason.as_deref(), Some("too_large"));
    assert!(artifact.semantic_meta.is_none());

    let expected = serde_json::to_value(file_order).unwrap();
    for adaptive in [true, false] {
        repo.config.codec.adaptive = Some(adaptive);
        for config in [&over, &MeshCodecConfig::default()] {
            let (_, artifact, _, reason) = repo
                .ingest_bytes_with_policy("part.stl", &bytes, config, false)
                .unwrap();
            assert_eq!(artifact.semantic_meta.as_ref(), Some(&expected));
            assert_eq!(reason.as_deref(), Some("too_large"));
        }
    }
}
