use crate::Block as Request;

#[derive(Clone, Copy)]
enum UgridByteOrder {
    Big,
    Little,
}

#[derive(PartialEq)]
enum Kind {
    Points,
    Connectivity,
    Tags,
}

#[derive(Clone, Copy)]
struct UgridHeader {
    byte_order: UgridByteOrder,
    points: u32,
}

struct Block {
    kind: Kind,
    width: usize,
}

impl UgridByteOrder {
    fn read(self, word: &[u8]) -> u32 {
        let word = word.try_into().expect("four-byte word");
        match self {
            Self::Big => u32::from_be_bytes(word),
            Self::Little => u32::from_le_bytes(word),
        }
    }

    fn write(self, value: u32) -> [u8; 4] {
        match self {
            Self::Big => value.to_be_bytes(),
            Self::Little => value.to_le_bytes(),
        }
    }
}

#[allow(
    clippy::chunks_exact_to_as_chunks,
    reason = "Keep the original Talos CPU transform verbatim"
)]
impl Block {
    fn encode(self, header: UgridHeader, raw: &[u8]) -> Option<Vec<u8>> {
        if self.kind == Kind::Points {
            return Some(shuffle(raw, self.width));
        }
        let mut deltas = raw.to_vec();
        let mut previous = [0u32; 8];
        for row in deltas.chunks_exact_mut(self.width) {
            for (word, previous) in row.chunks_exact_mut(4).zip(&mut previous) {
                let value = header.byte_order.read(word);
                if self.kind != Kind::Tags && !(1..=header.points).contains(&value) {
                    return None;
                }
                word.copy_from_slice(&value.wrapping_sub(*previous).to_le_bytes());
                *previous = value;
            }
        }
        Some(shuffle(&deltas, self.width))
    }

    fn decode(self, header: UgridHeader, encoded: &[u8]) -> Vec<u8> {
        let mut raw = unshuffle(encoded, self.width);
        if self.kind != Kind::Points {
            let mut previous = [0u32; 8];
            for row in raw.chunks_exact_mut(self.width) {
                for (word, previous) in row.chunks_exact_mut(4).zip(&mut previous) {
                    *previous = UgridByteOrder::Little.read(word).wrapping_add(*previous);
                    word.copy_from_slice(&header.byte_order.write(*previous));
                }
            }
        }
        raw
    }
}

fn shuffle(rows: &[u8], width: usize) -> Vec<u8> {
    let mut planes = vec![0; rows.len()];
    for (lane, plane) in planes.chunks_exact_mut(rows.len() / width).enumerate() {
        for (byte, row) in plane.iter_mut().zip(rows.chunks_exact(width)) {
            *byte = row[lane];
        }
    }
    planes
}

fn unshuffle(planes: &[u8], width: usize) -> Vec<u8> {
    let mut rows = vec![0; planes.len()];
    for (lane, plane) in planes.chunks_exact(planes.len() / width).enumerate() {
        for (byte, row) in plane.iter().zip(rows.chunks_exact_mut(width)) {
            row[lane] = *byte;
        }
    }
    rows
}

pub(super) fn transform(request: &Request, input: &[u8]) -> Option<Vec<u8>> {
    let block = Block {
        kind: match request.kind {
            0 => Kind::Points,
            1 => Kind::Connectivity,
            2 => Kind::Tags,
            _ => unreachable!(),
        },
        width: request.width as usize,
    };
    let header = UgridHeader {
        byte_order: if request.big_endian == 1 {
            UgridByteOrder::Big
        } else {
            UgridByteOrder::Little
        },
        points: request.points,
    };
    if request.decode == 0 {
        block.encode(header, input)
    } else {
        Some(block.decode(header, input))
    }
}
