use crate::formats::input::{Budget, Parse, Stop};
use crate::formats::metadata::GmshMetadata;
use crate::formats::probe::{ProbeInput, Signal};
use crate::formats::registry::{FormatDescriptor, FormatReader, Input};
use crate::formats::report::{sanitize, Finding, Status, Verdict, WarningCode};

const HEADER: &[u8] = b"$MeshFormat";
const VERSIONS: &[&str] = &["2", "2.1", "2.2", "4", "4.0", "4.1"];
const TIME_CHECK_LINES: usize = 1 << 16;

pub static READER: FormatReader = FormatReader {
    version: 1,
    formats: &[FormatDescriptor {
        id: "cfd/gmsh-mesh",
        label: "Gmsh mesh",
        suffixes: &[".msh"],
    }],
    probe,
    inspect,
};

fn probe(input: &ProbeInput) -> Signal {
    let rest = input.head.trim_ascii_start().strip_prefix(HEADER);
    let named = rest.is_some_and(|rest| rest.first().is_some_and(u8::is_ascii_whitespace));
    Signal::when(named, "the Gmsh mesh header is missing")
}

fn inspect(input: &Input, budget: &mut Budget) -> Parse<Verdict> {
    let mut lines = input
        .bytes
        .split(|byte| *byte == b'\n')
        .map(<[u8]>::trim_ascii);
    let mut header = lines.by_ref().skip_while(|line| line.is_empty()).skip(1);
    let format = header
        .next()
        .and_then(|line| std::str::from_utf8(line).ok());
    let fields: Vec<&str> = format
        .unwrap_or_default()
        .split_ascii_whitespace()
        .collect();
    let [version, mode @ ("0" | "1"), size] = fields[..] else {
        return Ok(Verdict::Rejected("the Gmsh format line is malformed"));
    };
    let data_size = size
        .parse()
        .map_err(|_| Stop::invalid("bad Gmsh data size"))?;
    let mut metadata = GmshMetadata {
        encoding: if mode == "0" { "ascii" } else { "binary" },
        data_size,
        ..GmshMetadata::default()
    };
    let mut status = Status::Ok;
    if !VERSIONS.contains(&version) {
        let text = format!("Gmsh format {version} is not supported");
        budget.warn(WarningCode::UnsupportedVersion, text);
        status = Status::Partial;
    } else if mode == "1" {
        budget.warn(
            WarningCode::ProviderMissing,
            "binary Gmsh records are identified but not counted",
        );
        status = Status::Partial;
    } else if let Err(stop) = sections(&mut lines, &mut metadata, budget) {
        budget.note(stop);
        status = Status::Partial;
    }
    let finding = Finding::new("cfd/gmsh-mesh", metadata)
        .version(Some(sanitize(version)))
        .status(status);
    Ok(Verdict::Confirmed(finding))
}

fn sections<'a>(
    lines: &mut impl Iterator<Item = &'a [u8]>,
    metadata: &mut GmshMetadata,
    budget: &Budget,
) -> Parse<()> {
    let mut open: Option<&[u8]> = Some(b"MeshFormat");
    let mut index = 0;
    let malformed = || Stop::invalid("a Gmsh section is malformed");
    for (count, line) in lines.filter(|line| !line.is_empty()).enumerate() {
        if count % TIME_CHECK_LINES == 0 {
            budget.check_time()?;
        }
        if let Some(name) = line.strip_prefix(b"$") {
            open = match open {
                Some(section) if name.strip_prefix(b"End") == Some(section) => None,
                None if !name.starts_with(b"End") => Some(name),
                _ => return Err(malformed()),
            };
            index = 0;
            continue;
        }
        index += 1;
        let text = || std::str::from_utf8(line).map_err(|_| malformed());
        match open {
            Some(b"Nodes") if index == 1 => metadata.nodes = Some(total(text()?)?),
            Some(b"Elements") if index == 1 => metadata.elements = Some(total(text()?)?),
            Some(b"PhysicalNames") if index > 1 => {
                let name = text()?.split('"').nth(1).ok_or_else(malformed)?;
                let limit = budget.limits.listed_items;
                metadata.physical_names.push(|| sanitize(name), limit);
            }
            _ => {}
        }
    }
    if open.is_some() {
        return Err(Stop::invalid("the Gmsh file ends inside a section"));
    }
    Ok(())
}

fn total(line: &str) -> Parse<u64> {
    let fields: Vec<&str> = line.split_ascii_whitespace().collect();
    let value = match fields[..] {
        [count] => count,
        [_, count, ..] => count,
        [] => "",
    };
    value
        .parse()
        .map_err(|_| Stop::invalid("a Gmsh count is malformed"))
}
