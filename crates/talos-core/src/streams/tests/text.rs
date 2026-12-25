use proptest::prelude::*;

use super::super::recipe::Segment;
use super::super::separated::Separated;
use super::super::unpack::find;
use super::super::{base64, decode_bytes, references};
use super::{decimals, store_parts};

proptest! {
    #[test]
    fn references_restore_arbitrary_text(text in "[#0-9= \\n,;A(')]{0,400}") {
        let bytes = text.as_bytes();
        if let Some(parts) = Separated::references(bytes) {
            let (layout, store) = store_parts(bytes, &parts);
            prop_assert_eq!(decode_bytes(&layout, &store).unwrap(), bytes);
        }
    }

    #[test]
    fn base64_restores_every_length(raw in proptest::collection::vec(any::<u8>(), 1..300)) {
        let text = base64::encode(&raw);
        prop_assert_eq!(text.len() as u64, base64::encoded_len(raw.len() as u64));
        prop_assert_eq!(base64::decode(&text), Some(raw));
    }
}

fn entities(first: u64, count: u64) -> Vec<u8> {
    let mut out = b"ISO-10303-21;\nHEADER;\n/* '#7' #0 #007 #1234567890123456789 # */\n".to_vec();
    for id in first..first + count {
        let x = id - first;
        out.extend(format!("#{id} = EDGE('#', #{}, #{});\n", id - 1, id + 40).bytes());
        out.extend(format!("#{}=POINT({}.5,{});\n", id + 5_000_000, x * 7 % 911, x % 13).bytes());
    }
    out
}

#[test]
fn renumbered_references_leave_both_streams_unchanged() {
    let [first, second] = [100, 90_100].map(|first| entities(first, 90_000));
    let parts = [&first, &second].map(|bytes| Separated::references(bytes).unwrap());
    assert!(parts[0].segments.len() > 1);
    assert!(parts[0].content == parts[1].content);
    let same = parts[0]
        .framing
        .iter()
        .rev()
        .zip(parts[1].framing.iter().rev());
    let same = same.take_while(|(a, b)| a == b).count();
    assert!(same + 16 > parts[0].framing.len(), "{same}");
    for (bytes, parts) in [&first, &second].into_iter().zip(&parts) {
        let (layout, store) = store_parts(bytes, parts);
        assert!(&decode_bytes(&layout, &store).unwrap() == bytes);
    }
    assert!(Separated::references(b"no numbered lines").is_none());
    assert!(Separated::references(b"#1=A(#2);\x01").is_none());
}

#[test]
fn malformed_reference_blocks_are_rejected() {
    let bytes = b"#12=A(#11,#999999999999999999);";
    let parts = Separated::references(bytes).unwrap();
    let [Segment::References { base, len, .. }] = parts.segments[..] else {
        panic!("expected one block");
    };
    let (text, numbers, len) = (&parts.content[0], &parts.framing, len as usize);
    let join = references::join;
    assert_eq!(join(text, numbers, base, len).unwrap(), bytes);
    assert!(join(text, numbers, base, len - 1).is_none());
    assert!(join(text, numbers, base, len + 1).is_none());
    assert!(join(text, &numbers[..numbers.len() - 1], base, len).is_none());
    assert!(join(text, &[numbers.as_slice(), &[0]].concat(), base, len).is_none());
    assert!(join(text, numbers, u64::MAX, len).is_none());
    assert!(join(b"\x01=", &[0], 0, 3).is_none());
    assert!(join(b"\x01", &[4], 1, 2).is_none());
}

#[test]
fn only_canonical_base64_is_decoded() {
    assert_eq!(base64::encode(b"Talos"), b"VGFsb3M=");
    assert_eq!(base64::decode(b"VGFsb3M=").unwrap(), b"Talos");
    for text in [
        &b""[..],
        b"VGFsb3M",
        b"VGFsb3N=",
        b"VG=sb3M=",
        b"V===",
        b"====",
        b"VGF-b3M=",
    ] {
        assert!(base64::decode(text).is_none(), "{text:?}");
    }
}

#[test]
fn base64_text_is_found_between_other_bytes() {
    let raw = decimals(5_000_000);
    let mut bytes = b"<DataArray format='binary'>\n".to_vec();
    for part in [&raw[..], &raw[..1_000], &raw[..1_001], &raw[..90]] {
        bytes.extend(base64::encode(part));
        bytes.extend(b"\n</DataArray>\n");
    }
    bytes.extend("0123456789abcdef".repeat(200).bytes());
    let parts = Separated::new(&bytes, find(&bytes, &[], |_, _| true), &[]);
    let found = parts.segments.iter().filter_map(|segment| match segment {
        Segment::Base64 { raw } => Some(*raw),
        _ => None,
    });
    assert_eq!(found.collect::<Vec<_>>(), [5_000_000, 1_000, 1_001]);
    let (layout, store) = store_parts(&bytes, &parts);
    assert!(decode_bytes(&layout, &store).unwrap() == bytes);
}
