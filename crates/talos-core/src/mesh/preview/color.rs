use crate::mesh::stl::STL_HEADER_LEN;

pub(super) type Rgb8 = [u8; 3];

const OBJECT_COLOR_MARKER: &[u8] = b"COLOR=";
const FLAG_BIT: u16 = 0x8000;
const UNCOLORED: Rgb8 = [204, 204, 204];

pub(super) fn face_colors(header: &[u8; STL_HEADER_LEN], attrs: &[u16]) -> Option<Vec<Rgb8>> {
    if attrs.is_empty() {
        return None;
    }
    let marker = header
        .windows(OBJECT_COLOR_MARKER.len())
        .position(|window| window == OBJECT_COLOR_MARKER);
    match marker {
        Some(at) => {
            let start = at + OBJECT_COLOR_MARKER.len();
            let rgba = header.get(start..start + 4)?;
            Some(marked_colors([rgba[0], rgba[1], rgba[2]], attrs))
        }
        None => unmarked_colors(attrs),
    }
}

fn marked_colors(object: Rgb8, attrs: &[u16]) -> Vec<Rgb8> {
    if attrs.iter().all(|&attr| attr == 0) {
        return vec![object; attrs.len()];
    }
    attrs
        .iter()
        .map(|&attr| {
            if attr & FLAG_BIT != 0 {
                object
            } else {
                [channel(attr), channel(attr >> 5), channel(attr >> 10)]
            }
        })
        .collect()
}

fn unmarked_colors(attrs: &[u16]) -> Option<Vec<Rgb8>> {
    let consistent = attrs.iter().all(|&attr| attr == 0 || attr & FLAG_BIT != 0);
    let meaningful = attrs
        .iter()
        .any(|&attr| !matches!(attr, 0 | FLAG_BIT | u16::MAX));
    if !consistent || !meaningful {
        return None;
    }
    let colors = attrs
        .iter()
        .map(|&attr| {
            if attr == 0 {
                UNCOLORED
            } else {
                [channel(attr >> 10), channel(attr >> 5), channel(attr)]
            }
        })
        .collect();
    Some(colors)
}

fn channel(bits: u16) -> u8 {
    ((u32::from(bits & 0x1F) * 255 + 15) / 31) as u8
}
