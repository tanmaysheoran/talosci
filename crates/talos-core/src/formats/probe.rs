/// Name, length and leading bytes available to a first-pass probe.
pub struct ProbeInput<'a> {
    pub name: &'a str,
    pub size: u64,
    pub head: &'a [u8],
    /// True when the file name suggests one of the reader's formats.
    pub hinted: bool,
}

/// First-pass result. A probe never confirms a format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    /// The prefix fits, so run the bounded inspection.
    Plausible,
    /// Nothing links these bytes to the reader.
    Absent,
    /// The prefix rules the format out, whatever the name says.
    Mismatch(&'static str),
}

impl Signal {
    pub fn when(plausible: bool, reason: &'static str) -> Self {
        if plausible {
            Self::Plausible
        } else {
            Self::Mismatch(reason)
        }
    }
}

/// Length of the matched suffix when `name` fits `pattern`.
///
/// Matching ignores case and needs a nonempty stem. A trailing `#` stands for digits.
pub fn suffix_length(name: &str, pattern: &str) -> Option<usize> {
    let name = name.to_ascii_lowercase();
    let pattern = pattern.to_ascii_lowercase();
    let stem = match pattern.strip_suffix('#') {
        Some(fixed) => {
            let trimmed = name.trim_end_matches(|c: char| c.is_ascii_digit());
            if trimmed.len() == name.len() {
                return None;
            }
            trimmed.strip_suffix(fixed)?
        }
        None => name.strip_suffix(&pattern)?,
    };
    (!stem.is_empty()).then(|| name.len() - stem.len())
}

#[cfg(test)]
mod tests {
    use super::suffix_length;

    #[test]
    fn suffixes_need_a_stem_and_the_whole_ending() {
        assert_eq!(suffix_length("Car.BLEND", ".blend"), Some(6));
        assert_eq!(suffix_length("car.blend12", ".blend#"), Some(8));
        assert_eq!(suffix_length("room.dat.h5", ".dat.h5"), Some(7));
        for (name, pattern) in [
            (".blend", ".blend"),
            ("car.blend", ".blend#"),
            ("car.blend1", ".blend"),
            ("car.blendx", ".blend#"),
            ("car.blend.bak", ".blend"),
            ("room_dat.h5", ".dat.h5"),
        ] {
            assert_eq!(suffix_length(name, pattern), None, "{name} {pattern}");
        }
    }
}
