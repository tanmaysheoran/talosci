use std::collections::HashSet;

use super::streams::{self, Mode};

const MAX_REFS: usize = 256;

pub(super) fn extract(bytes: &[u8]) -> Result<Vec<String>, String> {
    let ext = streams::extract(bytes, Mode::Refs)?;
    let (mut out, mut seen) = (Vec::new(), HashSet::new());
    for (_, data) in &ext.ref_streams {
        let mut i = 0usize;
        while i < data.len() && out.len() < MAX_REFS {
            if is_delim(data[i]) {
                i += 1;
                continue;
            }
            let start = i;
            while i < data.len() && !is_delim(data[i]) {
                i += 1;
            }
            if i - start <= 512 {
                if let Ok(t) = std::str::from_utf8(&data[start..i]) {
                    push_ref(t, &mut out, &mut seen);
                }
            }
        }
        for off in [0usize, 1] {
            let mut units = Vec::new();
            let it = data
                .get(off..)
                .unwrap_or_default()
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]));
            for u in it.chain([0]) {
                if out.len() >= MAX_REFS {
                    break;
                }
                if u > 0x7e || is_delim(u as u8) {
                    if (8..=512).contains(&units.len()) {
                        push_ref(&String::from_utf16_lossy(&units), &mut out, &mut seen);
                    }
                    units.clear();
                } else if units.len() <= 512 {
                    units.push(u);
                }
            }
        }
    }
    Ok(out)
}

fn is_delim(b: u8) -> bool {
    b == 0 || b >= 0x7f || b"\"'<>;|,*\n\r\t?".contains(&b)
}

fn push_ref(raw: &str, out: &mut Vec<String>, seen: &mut HashSet<String>) {
    let s = raw.trim();
    if out.len() >= MAX_REFS || s.len() > 512 || s.chars().any(char::is_control) {
        return;
    }
    let bad = s.starts_with(['/', '\\'])
        || s.contains(':')
        || s.split(['/', '\\']).any(|p| p.is_empty() || p == "..");
    let chosen = if bad {
        s.rsplit(['/', '\\']).next().unwrap_or("")
    } else {
        s
    };
    let low = chosen.to_ascii_lowercase();
    let ok = low
        .strip_suffix(".sldprt")
        .or_else(|| low.strip_suffix(".sldasm"))
        .is_some_and(|st| !st.is_empty());
    if ok && !chosen.contains(':') && !matches!(chosen, "." | "..") && seen.insert(low) {
        out.push(chosen.to_string());
    }
}
