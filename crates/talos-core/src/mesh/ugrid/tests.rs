use super::*;

/// GPU encodings are accepted only with this check, so it must agree with `encode`.
#[test]
fn label_check_matches_cpu_encoder() {
    let header = UgridHeader {
        byte_order: UgridByteOrder::Big,
        precision: UgridPrecision::F32,
        points: 3,
        triangles: 1,
        quads: 0,
        tetrahedra: 0,
        pyramids: 0,
        prisms: 0,
        hexahedra: 0,
    };
    for (kind, width) in [(Kind::Triangles, 12), (Kind::Tags, 4)] {
        let block = Block {
            kind,
            width,
            first_row: 0,
            offset: 0,
            len: 12,
        };
        for labels in [[1, 2, 3], [3, 3, 1], [0, 1, 2], [1, 2, 4], [1, u32::MAX, 2]] {
            let raw: Vec<u8> = labels
                .iter()
                .flat_map(|&label| header.byte_order.write(label))
                .collect();
            assert_eq!(
                block.labels_in_range(header, &raw),
                block.encode(header, &raw).is_some(),
                "width {width}, labels {labels:?}",
            );
        }
    }
}
