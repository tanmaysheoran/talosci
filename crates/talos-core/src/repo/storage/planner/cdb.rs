use super::regions::Regions;

const MAX_LINES: usize = 1_048_576;
const MAX_LINE: usize = 4096;

pub(super) fn recognizes(bytes: &[u8]) -> bool {
    bytes.starts_with(b"/COM,ANSYS RELEASE")
}

pub(super) fn scan(bytes: &[u8]) -> Option<Regions> {
    if !recognizes(bytes) {
        return None;
    }
    let mut lines = Lines {
        bytes,
        at: 0,
        left: MAX_LINES,
    };
    let mut regions = Regions::default();
    let mut prep = false;
    let mut completed = false;
    let mut nodes = false;
    let mut elements = false;
    while let Some((at, line)) = lines.next()? {
        let line = line.trim_ascii();
        let command = line.split(|&byte| byte == b',').next()?;
        if completed && !line.is_empty() {
            return None;
        }
        match command {
            b"/PREP7" if line == command => prep = true,
            b"NBLOCK" if prep && !nodes => {
                let count = block_count(line, b"6")?;
                let (_, format) = lines.next()??;
                let (width, real_width) = node_format(format.trim_ascii())?;
                regions.breaks.push(at);
                for _ in 0..count {
                    let (at, row) = lines.next()??;
                    let ids = row.get(..width * 3)?;
                    let coords = row.get(width * 3..)?;
                    integers(ids, width, 3)?;
                    number(&ids[..width], usize::MAX)?;
                    if coords.is_empty()
                        || coords.len() % real_width != 0
                        || coords.len() / real_width > 6
                        || !coords.chunks_exact(real_width).all(real)
                    {
                        return None;
                    }
                    regions.records.push(at);
                }
                let (at, end) = lines.next()??;
                if !node_end(end) {
                    return None;
                }
                regions.breaks.push(at);
                nodes = true;
            }
            b"EBLOCK" if prep && !elements => {
                let count = block_count(line, b"19")?;
                let (_, format) = lines.next()??;
                let width = number(
                    format
                        .trim_ascii()
                        .strip_prefix(b"(19i")?
                        .strip_suffix(b")")?,
                    16,
                )?;
                regions.breaks.push(at);
                for _ in 0..count {
                    let (at, row) = lines.next()??;
                    let node_count = number(row.get(8 * width..9 * width)?, 256)?;
                    let words = 11 + node_count;
                    integers(row, width, words.min(19))?;
                    let mut remaining = words.saturating_sub(19);
                    while remaining != 0 {
                        let (_, continuation) = lines.next()??;
                        integers(continuation, width, remaining.min(19))?;
                        remaining = remaining.saturating_sub(19);
                    }
                    regions.records.push(at);
                }
                let (at, end) = lines.next()??;
                if end.trim_ascii() != b"-1" {
                    return None;
                }
                regions.breaks.push(at);
                elements = true;
            }
            b"NBLOCK" | b"EBLOCK" => return None,
            b"FINISH" if line == command => completed = true,
            b"FINISH" => return None,
            _ => {}
        }
    }
    (completed && nodes && elements).then_some(regions)
}

struct Lines<'a> {
    bytes: &'a [u8],
    at: usize,
    left: usize,
}

impl<'a> Lines<'a> {
    fn next(&mut self) -> Option<Option<(usize, &'a [u8])>> {
        let raw = self.bytes.get(self.at..)?;
        if raw.is_empty() {
            return Some(None);
        }
        self.left = self.left.checked_sub(1)?;
        let bound = raw.len().min(MAX_LINE);
        let length = match raw[..bound].iter().position(|&byte| byte == b'\n') {
            Some(at) => at,
            None if bound == raw.len() => bound,
            _ => return None,
        };
        let line = &raw[..length];
        if !line
            .iter()
            .all(|byte| byte.is_ascii_graphic() || byte.is_ascii_whitespace())
        {
            return None;
        }
        let at = self.at;
        self.at += length + usize::from(length < raw.len());
        Some(Some((at, line.strip_suffix(b"\r").unwrap_or(line))))
    }
}

fn block_count(line: &[u8], record: &[u8]) -> Option<usize> {
    let mut fields = line.split(|&byte| byte == b',');
    fields.next()?;
    if fields.next()?.trim_ascii() != record || fields.next()?.trim_ascii() != b"SOLID" {
        return None;
    }
    let last_id = number(fields.next()?, usize::MAX)?;
    let records = number(fields.next()?, MAX_LINES)?;
    (records <= last_id && fields.next().is_none()).then_some(records)
}

fn node_format(raw: &[u8]) -> Option<(usize, usize)> {
    let raw = raw.strip_prefix(b"(3i")?.strip_suffix(b")")?;
    let divide = raw.iter().position(|&byte| byte == b',')?;
    let width = number(&raw[..divide], 16)?;
    let raw = raw.get(divide + 1..)?.strip_prefix(b"6e")?;
    let divide = raw.iter().position(|&byte| byte == b'.')?;
    let real_width = number(&raw[..divide], 32)?;
    let suffix = &raw[divide + 1..];
    if suffix.is_empty()
        || !suffix
            .iter()
            .all(|byte| byte.is_ascii_digit() || *byte == b'e')
    {
        return None;
    }
    Some((width, real_width))
}

fn node_end(raw: &[u8]) -> bool {
    let line = raw.trim_ascii();
    line == b"-1"
        || line
            .strip_prefix(b"N,R5.3,LOC,")
            .and_then(|rest| rest.strip_suffix(b","))
            .is_some_and(|rest| rest.trim_ascii() == b"-1")
}

fn number(raw: &[u8], max: usize) -> Option<usize> {
    let number = std::str::from_utf8(raw.trim_ascii()).ok()?.parse().ok()?;
    (1..=max).contains(&number).then_some(number)
}

fn integers(row: &[u8], width: usize, count: usize) -> Option<()> {
    if row.len() != width * count {
        return None;
    }
    for field in row.chunks_exact(width) {
        std::str::from_utf8(field.trim_ascii())
            .ok()?
            .parse::<i64>()
            .ok()?;
    }
    Some(())
}

fn real(field: &[u8]) -> bool {
    std::str::from_utf8(field.trim_ascii())
        .ok()
        .and_then(|field| field.parse::<f64>().ok())
        .is_some_and(f64::is_finite)
}
