use std::collections::BTreeMap;

use super::fluent_sections::{Section, Sections};
use crate::formats::container::compression::Wrapper;
use crate::formats::input::{find, Budget, Parse};
use crate::formats::metadata::{FluentField, FluentMetadata, FluentZone};
use crate::formats::probe::{ProbeInput, Signal};
use crate::formats::registry::{FormatDescriptor, FormatReader, Input};
use crate::formats::report::{sanitize, Finding, Status, Verdict, WarningCode};

const CASE: &str = "ansys/fluent-case";
const DATA: &str = "ansys/fluent-data";
const MESH: &str = "ansys/fluent-mesh";
const MAX_UNKNOWN: usize = 64;
const FIELD_NAMES: &[(u64, &str)] = &[
    (1, "pressure"),
    (2, "momentum"),
    (3, "temperature"),
    (4, "enthalpy"),
    (5, "turbulent_kinetic_energy"),
    (6, "turbulent_dissipation_rate"),
    (7, "species"),
    (101, "density"),
    (111, "x_velocity"),
    (112, "y_velocity"),
    (113, "z_velocity"),
];

pub static READER: FormatReader = FormatReader {
    version: 1,
    formats: &[
        FormatDescriptor {
            id: CASE,
            label: "Ansys Fluent case",
            suffixes: &[".cas", ".cas.gz"],
        },
        FormatDescriptor {
            id: DATA,
            label: "Ansys Fluent data",
            suffixes: &[".dat", ".dat.gz"],
        },
        FormatDescriptor {
            id: MESH,
            label: "Ansys Fluent mesh",
            suffixes: &[".msh", ".msh.gz"],
        },
    ],
    probe,
    inspect,
};

fn starts_section(head: &[u8]) -> bool {
    let Some(rest) = head.trim_ascii_start().strip_prefix(b"(") else {
        return false;
    };
    let rest = rest.trim_ascii_start();
    let digits = rest.iter().take_while(|byte| byte.is_ascii_digit()).count();
    let (index, value) = rest.split_at(digits);
    let value = value.trim_ascii_start();
    match index {
        b"0" | b"1" => value.starts_with(b"\""),
        b"2" => matches!(value, [b'2' | b'3', b')', ..]),
        b"4" | b"10" | b"12" | b"13" | b"33" | b"37" | b"39" | b"45" => value.starts_with(b"("),
        _ => false,
    }
}

fn probe(input: &ProbeInput) -> Signal {
    if starts_section(input.head) {
        Signal::Plausible
    } else if Wrapper::detect(input.head) != Some(Wrapper::Gzip) {
        Signal::Mismatch("the file does not start with a Fluent section")
    } else if input.hinted {
        Signal::Plausible
    } else {
        Signal::Absent
    }
}

fn inspect(input: &Input, budget: &mut Budget) -> Parse<Verdict> {
    let wrapper = Wrapper::detect(input.bytes).filter(|wrapper| *wrapper == Wrapper::Gzip);
    let expanded = wrapper.map(|w| w.expand(input.bytes, budget)).transpose()?;
    let bytes = expanded.as_deref().unwrap_or(input.bytes);
    if !starts_section(bytes) {
        return Ok(Verdict::Rejected(
            "the file does not start with a Fluent section",
        ));
    }
    let mut scan = Scan::default();
    scan.metadata.compression = wrapper.map(Wrapper::name);
    let mut sections = Sections::new(bytes);
    let mut status = Status::Ok;
    loop {
        match sections.next(budget) {
            Ok(Some(section)) => scan.section(&section, budget),
            Ok(None) => break,
            Err(stop) => {
                budget.note(stop);
                status = Status::Partial;
                break;
            }
        }
    }
    let version = scan.metadata.producer.as_deref().and_then(release);
    let Some(format_id) = scan.role() else {
        return Ok(Verdict::Rejected(
            "the sections do not describe a Fluent file",
        ));
    };
    scan.metadata.fields = scan.fields.into_values().collect();
    if !scan.metadata.unknown_sections.is_empty() {
        budget.warn(
            WarningCode::UnsupportedVersion,
            "some section types are counted but not interpreted",
        );
    }
    if format_id == DATA {
        budget.warn(
            WarningCode::MissingReference,
            "the data file names no case, so no case is paired with it",
        );
    }
    let finding = Finding::new(format_id, scan.metadata)
        .version(version)
        .status(status);
    Ok(Verdict::Confirmed(finding))
}

fn release(producer: &str) -> Option<String> {
    let lower = producer.to_ascii_lowercase();
    let rest = lower.trim_start().strip_prefix("fluent")?;
    let rest = rest.trim_start_matches([' ', 'v']);
    let end = rest.find(|c: char| !c.is_ascii_digit() && c != '.');
    let version = rest[..end.unwrap_or(rest.len())].trim_end_matches('.');
    (version.contains('.') && version.starts_with(|c: char| c.is_ascii_digit()))
        .then(|| version.to_string())
}

#[derive(Default)]
struct Scan {
    metadata: FluentMetadata,
    fields: BTreeMap<u64, FluentField>,
    nodes: Totals,
    cells: Totals,
    faces: Totals,
}

#[derive(Default)]
struct Totals {
    declared: Option<u64>,
    counted: Option<u64>,
}

impl Totals {
    fn add(&mut self, fields: &[u64]) -> bool {
        let [zone, first, last, ..] = *fields else {
            return false;
        };
        let count = match (first, last) {
            (_, 0) => Some(0),
            _ => last.checked_sub(first).and_then(|span| span.checked_add(1)),
        };
        let Some(count) = count else {
            return false;
        };
        if zone == 0 {
            self.declared = Some(count);
        } else {
            self.counted = Some(self.counted.unwrap_or(0).saturating_add(count));
        }
        true
    }

    fn value(&self) -> Option<u64> {
        self.declared.or(self.counted)
    }
}

impl Scan {
    fn role(&mut self) -> Option<&'static str> {
        self.metadata.node_count = self.nodes.value();
        self.metadata.cell_count = self.metadata.cell_count.or(self.cells.value());
        self.metadata.face_count = self.metadata.face_count.or(self.faces.value());
        let mesh = self.nodes.value().is_some()
            && (self.cells.value().is_some() || self.faces.value().is_some());
        if !self.fields.is_empty() {
            (!mesh).then_some(DATA)
        } else if mesh && self.metadata.has_settings {
            Some(CASE)
        } else {
            mesh.then_some(MESH)
        }
    }

    fn section(&mut self, section: &Section, budget: &Budget) {
        let hex = || section.hex_fields().unwrap_or_default();
        let known = match section.index {
            0 | 1 => {
                let text = sanitize(&String::from_utf8_lossy(section.header));
                let named = release(&text).is_some();
                if self.metadata.producer.is_none() || (named && section.index == 0) {
                    self.metadata.producer = Some(text);
                }
                true
            }
            2 => {
                self.metadata.dimension = match section.header {
                    b"2" => Some(2),
                    b"3" => Some(3),
                    _ => None,
                };
                self.metadata.dimension.is_some()
            }
            10 | 2010 | 3010 => {
                if section.index != 10 {
                    let double = section.index == 3010;
                    self.metadata.precision = Some(if double { "double" } else { "single" });
                }
                self.nodes.add(&hex())
            }
            12 | 2012 | 3012 => self.cells.add(&hex()),
            13 | 2013 | 3013 => self.faces.add(&hex()),
            33 => {
                if let Some([cells, faces, _]) = section.decimal_fields().as_deref() {
                    self.metadata.cell_count = Some(*cells);
                    self.metadata.face_count = Some(*faces);
                }
                true
            }
            37 => {
                self.metadata.has_settings = true;
                self.metadata.flow_time = self.metadata.flow_time.or(flow_time(section.header));
                true
            }
            39 | 45 => self.zone(section, budget),
            300 | 2300 | 3300 => self.field(section),
            4 | 18 | 36 | 38 | 40 | 41 | 58 | 59 | 61 | 62 | 301 | 302 | 2301 | 2302 | 3301
            | 3302 => true,
            _ => false,
        };
        if !known {
            let unknown = &mut self.metadata.unknown_sections;
            if unknown.len() < MAX_UNKNOWN || unknown.contains_key(&section.index) {
                *unknown.entry(section.index).or_default() += 1;
            }
        }
    }

    fn zone(&mut self, section: &Section, budget: &Budget) -> bool {
        let text = String::from_utf8_lossy(section.header);
        let mut words = text.split_ascii_whitespace();
        let id = words.next().and_then(|word| word.parse().ok());
        let (Some(id), Some(kind), Some(name)) = (id, words.next(), words.next()) else {
            return false;
        };
        self.metadata.zone_count += 1;
        if self.metadata.zones.len() < budget.limits.listed_items {
            self.metadata.zones.push(FluentZone {
                id,
                kind: sanitize(kind),
                name: sanitize(name),
            });
        }
        true
    }

    fn field(&mut self, section: &Section) -> bool {
        let fields = section.decimal_fields().unwrap_or_default();
        let [id, zone, size, _, phases, first, last] = fields[..] else {
            return false;
        };
        if size == 0 || last < first {
            return false;
        }
        if section.is_binary() {
            let double = section.index == 3300;
            self.metadata.precision = Some(if double { "double" } else { "single" });
        }
        let most = self.metadata.phase_count.unwrap_or(0).max(phases);
        self.metadata.phase_count = Some(most);
        let field = self.fields.entry(id).or_insert_with(|| FluentField {
            id,
            name: FIELD_NAMES
                .iter()
                .find(|(key, _)| *key == id)
                .map(|(_, name)| *name),
            zones: Vec::new(),
        });
        if !field.zones.contains(&zone) {
            field.zones.push(zone);
        }
        true
    }
}

fn flow_time(settings: &[u8]) -> Option<f64> {
    const KEY: &[u8] = b"(flow-time ";
    let start = find(settings, KEY)? + KEY.len();
    let rest = &settings[start..];
    let end = rest.iter().position(|byte| *byte == b')')?;
    let value: f64 = std::str::from_utf8(&rest[..end])
        .ok()?
        .trim()
        .parse()
        .ok()?;
    value.is_finite().then_some(value)
}

#[cfg(test)]
mod tests {
    use super::{flow_time, release};

    #[test]
    fn releases_come_only_from_fluent_comments() {
        assert_eq!(
            release("fluent21.1.0  build-id: 10179").as_deref(),
            Some("21.1.0")
        );
        assert_eq!(release("Fluent v6.3.26").as_deref(), Some("6.3.26"));
        assert_eq!(release("GAMBIT to Fluent File"), None);
        assert_eq!(release("fluent"), None);
        assert_eq!(flow_time(b"(a 1)(flow-time 0.25)"), Some(0.25));
        assert_eq!(flow_time(b"(flow-time inf)"), None);
    }
}
