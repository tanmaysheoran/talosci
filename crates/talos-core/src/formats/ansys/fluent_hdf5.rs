use crate::formats::container::hdf5::{signature_offset, File, Object, Target};
use crate::formats::input::{Budget, Parse};
use crate::formats::metadata::{FluentHdf5Metadata, Listed};
use crate::formats::probe::{ProbeInput, Signal};
use crate::formats::registry::{FormatDescriptor, FormatReader, Input};
use crate::formats::report::{sanitize, Finding, Status, Verdict, WarningCode};

const CASE: &str = "ansys/fluent-case-hdf5";
const DATA: &str = "ansys/fluent-data-hdf5";
const MESH: &str = "ansys/fluent-mesh-hdf5";
const VERSION_ATTRIBUTES: &[&str] = &["Version", "version", "FluentVersion"];
const MAX_PHASES: usize = 64;

pub static READER: FormatReader = FormatReader {
    version: 1,
    formats: &[
        FormatDescriptor {
            id: CASE,
            label: "Ansys Fluent HDF5 case",
            suffixes: &[".cas.h5"],
        },
        FormatDescriptor {
            id: DATA,
            label: "Ansys Fluent HDF5 data",
            suffixes: &[".dat.h5"],
        },
        FormatDescriptor {
            id: MESH,
            label: "Ansys Fluent HDF5 mesh",
            suffixes: &[".msh.h5"],
        },
    ],
    probe,
    inspect,
};

fn probe(input: &ProbeInput) -> Signal {
    if signature_offset(input.head).is_some()
        || (input.hinted && input.size > input.head.len() as u64)
    {
        Signal::Plausible
    } else {
        Signal::Mismatch("the HDF5 signature is missing")
    }
}

fn inspect(input: &Input, budget: &mut Budget) -> Parse<Verdict> {
    if signature_offset(input.bytes).is_none() {
        return Ok(Verdict::Rejected("the HDF5 signature is missing"));
    }
    let mut file = File::open(input.bytes)?;
    let root = file.root(budget)?;
    let external = root
        .links
        .iter()
        .any(|link| link.target == Target::External);
    if external {
        budget.warn(
            WarningCode::BlockedReference,
            "external HDF5 links were not followed",
        );
    }
    let mut scan = Scan {
        metadata: FluentHdf5Metadata {
            superblock_version: file.superblock,
            groups: names(&root, budget.limits.listed_items),
            ..FluentHdf5Metadata::default()
        },
        file,
        version: None,
        length_unit: None,
        meshing: false,
        incomplete: root.incomplete,
    };
    let mesh = scan.mesh(&root, budget);
    let mesh = budget.keep(mesh).unwrap_or(false);
    let results = scan.results(&root, budget);
    let results = budget.keep(results).unwrap_or(false);
    let settings = scan.settings(&root, budget);
    let settings = budget.keep(settings).unwrap_or(false);
    if scan.incomplete {
        budget.warn(
            WarningCode::UnsupportedVersion,
            "some HDF5 groups use an index this reader does not open",
        );
    }
    let (format_id, proven) = match (mesh, results, settings) {
        (true, false, true) if scan.meshing => (MESH, true),
        (true, false, true) => (CASE, true),
        (true, false, false) => (MESH, !root.has_link("settings")),
        (false, true, true) => (DATA, true),
        (false, true, false) => (DATA, false),
        _ => {
            return Ok(Verdict::Rejected(
                "the HDF5 groups do not match a Fluent file",
            ))
        }
    };
    if format_id == DATA {
        budget.warn(
            WarningCode::MissingReference,
            "no case is paired with this data file",
        );
    }
    budget.warn(
        WarningCode::ProviderMissing,
        "solver settings and field values are listed but not interpreted",
    );
    let finding = Finding::new(format_id, scan.metadata)
        .version(scan.version)
        .length_unit(scan.length_unit)
        .status(Status::Partial);
    Ok(if proven {
        Verdict::Confirmed(finding)
    } else {
        Verdict::Candidate(finding)
    })
}

fn names(object: &Object, limit: usize) -> Vec<String> {
    let links = object.links.iter().take(limit);
    links.map(|link| sanitize(&link.name)).collect()
}

struct Scan<'a> {
    file: File<'a>,
    metadata: FluentHdf5Metadata,
    version: Option<String>,
    length_unit: Option<String>,
    meshing: bool,
    incomplete: bool,
}

impl<'a> Scan<'a> {
    fn open(
        &mut self,
        parent: &Object<'a>,
        path: &[&str],
        budget: &mut Budget,
    ) -> Parse<Option<Object<'a>>> {
        let found = self.file.lookup(parent, path, budget)?;
        if let Some(object) = &found {
            self.incomplete |= object.incomplete;
            for filter in &object.filters {
                if !self.metadata.filters.contains(filter) {
                    self.metadata.filters.push(*filter);
                }
            }
        }
        Ok(found)
    }

    fn mesh(&mut self, root: &Object<'a>, budget: &mut Budget) -> Parse<bool> {
        let Some(meshes) = self.open(root, &["meshes"], budget)? else {
            return Ok(false);
        };
        self.metadata.mesh_count = meshes.links.len() as u64;
        let Some(mesh) = self.open(&meshes, &["1"], budget)? else {
            return Ok(false);
        };
        let count = |name| {
            let value = mesh.attribute(name)?.integers()?.first()?;
            u64::try_from(*value).ok()
        };
        self.metadata.dimension = count("dimension");
        self.length_unit = mesh
            .attribute("units")
            .and_then(|value| value.first_text())
            .map(str::trim)
            .filter(|unit| !unit.is_empty() && unit.len() <= 32 && unit.is_ascii())
            .map(sanitize);
        self.metadata.node_count = count("nodeCount");
        self.metadata.cell_count = count("cellCount");
        self.metadata.face_count = count("faceCount");
        let mut topology = 0;
        for group in ["nodes", "cells", "faces"] {
            let Some(zones) = self.open(&mesh, &[group, "zoneTopology"], budget)? else {
                continue;
            };
            topology += 1;
            let names = self.text(&zones, "name", budget)?;
            let listed = match group {
                "cells" => &mut self.metadata.cell_zones,
                "faces" => &mut self.metadata.face_zones,
                _ => continue,
            };
            list(listed, &names, budget.limits.listed_items);
            if let Some([declared]) = zones.attribute("nZones").and_then(|v| v.integers()) {
                if let Ok(count) = u64::try_from(*declared) {
                    if count != listed.total && listed.total != 0 {
                        budget.warn(WarningCode::InvalidRecord, "zone count and names disagree");
                    }
                    listed.total = listed.total.max(count);
                } else {
                    budget.warn(WarningCode::InvalidRecord, "negative zone count");
                }
            }
        }
        Ok(topology >= 2)
    }

    fn text(&mut self, parent: &Object<'a>, name: &str, budget: &mut Budget) -> Parse<Vec<String>> {
        let Some(dataset) = self.open(parent, &[name], budget)? else {
            return Ok(Vec::new());
        };
        let Some(value) = self.file.read(&dataset, budget)? else {
            self.incomplete = true;
            return Ok(Vec::new());
        };
        let text = value.first_text().unwrap_or_default();
        let parts = text.split(';').filter(|part| !part.is_empty());
        Ok(parts.map(str::to_string).collect())
    }

    fn results(&mut self, root: &Object<'a>, budget: &mut Budget) -> Parse<bool> {
        let Some(results) = self.open(root, &["results", "1"], budget)? else {
            return Ok(false);
        };
        for link in &results.links {
            if self.metadata.phases.len() == MAX_PHASES {
                break;
            }
            if !link.name.starts_with("phase-") {
                continue;
            }
            self.metadata.phases.push(sanitize(&link.name));
            for group in ["cells", "faces"] {
                let Some(fields) = self.open(&results, &[&link.name, group], budget)? else {
                    continue;
                };
                for field in &fields.links {
                    if !field.name.starts_with("SV_") {
                        continue;
                    }
                    let name = sanitize(&field.name);
                    if !self.metadata.fields.items.contains(&name) {
                        let limit = budget.limits.listed_items;
                        self.metadata.fields.push(|| name, limit);
                    }
                }
            }
        }
        Ok(self.metadata.fields.total > 0)
    }

    fn settings(&mut self, root: &Object<'a>, budget: &mut Budget) -> Parse<bool> {
        let Some(settings) = self.open(root, &["settings"], budget)? else {
            return Ok(false);
        };
        self.metadata.settings = names(&settings, budget.limits.listed_items);
        self.version = [&settings, root].into_iter().find_map(|object| {
            let mut found = VERSION_ATTRIBUTES.iter();
            let value = found.find_map(|name| object.attribute(name)?.first_text());
            value.map(sanitize).filter(|value| !value.is_empty())
        });
        let solver = self.text(&settings, "Solver", budget)?;
        self.meshing = solver
            .iter()
            .any(|value| value.trim() == "ANSYS_FLUENT_MESHING");
        if self.version.is_none() {
            self.version = self
                .text(&settings, "Version", budget)?
                .first()
                .map(|s| sanitize(s));
        }
        Ok(self.meshing
            || solver.iter().any(|s| s.trim() == "ANSYS_FLUENT")
            || self
                .metadata
                .settings
                .iter()
                .any(|s| s.ends_with("Variables")))
    }
}

fn list(target: &mut Listed, names: &[String], limit: usize) {
    for name in names {
        target.push(|| sanitize(name), limit);
    }
}
