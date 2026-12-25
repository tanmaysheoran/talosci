use crate::formats::input::{Budget, Parse, Stop};
use crate::formats::metadata::StlMetadata;
use crate::formats::probe::{ProbeInput, Signal};
use crate::formats::registry::{FormatDescriptor, FormatReader, Input};
use crate::formats::report::{sanitize, Finding, Status, Verdict, WarningCode};

const HEADER_BYTES: u64 = 84;
const FACET_BYTES: usize = 50;
const TIME_CHECK_FACES: u64 = 1 << 16;

type Point = [f64; 3];

pub static READER: FormatReader = FormatReader {
    version: 1,
    formats: &[FormatDescriptor {
        id: "cad/stl",
        label: "STL surface",
        suffixes: &[".stl"],
    }],
    probe,
    inspect,
};

fn binary_faces(bytes: &[u8], size: u64) -> Option<u64> {
    let count = u32::from_le_bytes(bytes.get(80..84)?.try_into().ok()?);
    let count = u64::from(count);
    (HEADER_BYTES + count * FACET_BYTES as u64 == size).then_some(count)
}

fn probe(input: &ProbeInput) -> Signal {
    if !input.hinted
        && !binary_faces(input.head, input.size).is_some_and(|count| count > 0)
        && !input.head.trim_ascii_start().starts_with(b"solid ")
    {
        return Signal::Absent;
    }
    let text = input.head.trim_ascii_start().get(..5);
    let text = text.is_some_and(|word| word.eq_ignore_ascii_case(b"solid"));
    let binary = binary_faces(input.head, input.size).is_some();
    Signal::when(
        binary || text,
        "the size does not match a binary STL and no ASCII solid starts the file",
    )
}

fn inspect(input: &Input, budget: &mut Budget) -> Parse<Verdict> {
    let mut surface = Surface::default();
    let result = if binary_faces(input.bytes, input.bytes.len() as u64).is_some() {
        surface.metadata.encoding = "binary";
        surface.binary(&input.bytes[HEADER_BYTES as usize..], budget)
    } else {
        surface.metadata.encoding = "ascii";
        surface.ascii(input.bytes, budget)
    };
    let mut status = Status::Ok;
    if let Err(stop) = result {
        if surface.metadata.encoding == "ascii" && surface.metadata.triangles == 0 {
            return Ok(Verdict::Rejected("the file has no complete STL facet"));
        }
        budget.note(stop);
        status = Status::Partial;
    }
    if surface.metadata.nonfinite_faces > 0 {
        budget.warn(
            WarningCode::InvalidRecord,
            "some facets have coordinates that are not finite and are left out of the bounds",
        );
        status = Status::Partial;
    }
    let finding = Finding::new("cad/stl", surface.metadata).status(status);
    Ok(Verdict::Confirmed(finding))
}

#[derive(Default)]
struct Surface {
    metadata: StlMetadata,
}

impl Surface {
    fn add(&mut self, corners: [Point; 3], budget: &Budget) -> Parse<()> {
        self.metadata.triangles += 1;
        if self.metadata.triangles % TIME_CHECK_FACES == 0 {
            budget.check_time()?;
        }
        if !corners.iter().flatten().all(|value| value.is_finite()) {
            self.metadata.nonfinite_faces += 1;
            return Ok(());
        }
        let start = [corners[0], corners[0]];
        let bounds = self.metadata.bounds.get_or_insert(start);
        for corner in &corners {
            for (axis, value) in corner.iter().enumerate() {
                bounds[0][axis] = bounds[0][axis].min(*value);
                bounds[1][axis] = bounds[1][axis].max(*value);
            }
        }
        let [a, b, c] = corners;
        let edge = |end: Point| [end[0] - a[0], end[1] - a[1], end[2] - a[2]];
        let (u, v) = (edge(b), edge(c));
        let normal = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        if normal == [0.0; 3] {
            self.metadata.degenerate_faces += 1;
        }
        Ok(())
    }

    fn binary(&mut self, facets: &[u8], budget: &Budget) -> Parse<()> {
        for facet in facets.chunks_exact(FACET_BYTES) {
            let value = |at: usize| {
                let raw = [facet[at], facet[at + 1], facet[at + 2], facet[at + 3]];
                f64::from(f32::from_le_bytes(raw))
            };
            let point = |at: usize| [value(at), value(at + 4), value(at + 8)];
            self.add([point(12), point(24), point(36)], budget)?;
        }
        Ok(())
    }

    fn ascii(&mut self, bytes: &[u8], budget: &Budget) -> Parse<()> {
        let mut lines = bytes
            .split(|byte| *byte == b'\n')
            .map(<[u8]>::trim_ascii)
            .filter(|line| !line.is_empty());
        while let Some(line) = lines.next() {
            let line = text(line, budget)?;
            if line.is_empty() {
                continue;
            }
            let name = keyword(line, &["solid"])?.trim();
            let limit = budget.limits.listed_items;
            self.metadata.solids.push(|| sanitize(name), limit);
            loop {
                let line = text(lines.next().ok_or_else(unfinished)?, budget)?;
                if keyword(line, &["endsolid"]).is_ok() {
                    break;
                }
                keyword(line, &["facet", "normal"])?;
                keyword(
                    text(lines.next().ok_or_else(unfinished)?, budget)?,
                    &["outer", "loop"],
                )?;
                let mut corners = [[0.0; 3]; 3];
                for corner in &mut corners {
                    let line = text(lines.next().ok_or_else(unfinished)?, budget)?;
                    let values = keyword(line, &["vertex"])?;
                    let mut values = values.split_ascii_whitespace().map(str::parse::<f64>);
                    for slot in corner.iter_mut() {
                        *slot = values.next().and_then(Result::ok).ok_or_else(malformed)?;
                    }
                    if values.next().is_some() {
                        return Err(malformed());
                    }
                }
                for end in ["endloop", "endfacet"] {
                    keyword(text(lines.next().ok_or_else(unfinished)?, budget)?, &[end])?;
                }
                self.add(corners, budget)?;
            }
        }
        Ok(())
    }
}

fn unfinished() -> Stop {
    Stop::invalid("the ASCII STL ends inside a solid")
}

fn malformed() -> Stop {
    Stop::invalid("an ASCII STL record is malformed")
}

fn text<'a>(line: &'a [u8], budget: &Budget) -> Parse<&'a str> {
    if line.len() > budget.limits.record_bytes {
        return Err(Stop::limit("an ASCII STL line is too long"));
    }
    std::str::from_utf8(line).map_err(|_| malformed())
}

fn keyword<'a>(line: &'a str, words: &[&str]) -> Parse<&'a str> {
    let mut rest = line;
    for word in words {
        rest = rest.trim_start();
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        if !rest[..end].eq_ignore_ascii_case(word) {
            return Err(malformed());
        }
        rest = &rest[end..];
    }
    Ok(rest)
}
