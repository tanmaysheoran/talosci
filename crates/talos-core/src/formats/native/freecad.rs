use std::collections::HashMap;

use crate::formats::container::xml::{decode, Event, Reader};
use crate::formats::container::zip::{has_signature, Archive};
use crate::formats::input::{Budget, Parse};
use crate::formats::metadata::{FreeCadMetadata, FreeCadObject};
use crate::formats::probe::{ProbeInput, Signal};
use crate::formats::registry::{FormatDescriptor, FormatReader, Input};
use crate::formats::report::{sanitize, Finding, Status, Verdict, WarningCode};

const DOCUMENT: &str = "Document.xml";
const LINKED: &str = "LinkedObject";

pub static READER: FormatReader = FormatReader {
    version: 1,
    formats: &[FormatDescriptor {
        id: "native/freecad",
        label: "FreeCAD document",
        suffixes: &[".fcstd"],
    }],
    probe,
    inspect,
};

fn probe(input: &ProbeInput) -> Signal {
    Signal::when(
        has_signature(input.head),
        "the FreeCAD archive signature is missing",
    )
}

fn inspect(input: &Input, budget: &mut Budget) -> Parse<Verdict> {
    let archive = Archive::open(input.bytes, budget)?;
    let Some(member) = archive.file(DOCUMENT) else {
        return Ok(Verdict::Rejected(
            "the archive has no readable Document.xml",
        ));
    };
    let text = decode(&archive.read(member, budget)?)?;
    let mut document = Document::default();
    let result = document.read(&text, budget);
    if !document.root {
        result?;
        return Ok(Verdict::Rejected("Document.xml is not a FreeCAD document"));
    }
    let mut status = Status::Ok;
    if let Err(stop) = result {
        budget.note(stop);
        status = Status::Partial;
    }
    for shape in &document.shapes {
        if archive.file(shape).is_none() {
            document.metadata.missing_shapes += 1;
            budget.warn(
                WarningCode::MissingReference,
                format!("shape member '{shape}' is not in the archive"),
            );
            status = Status::Partial;
        }
    }
    let mut metadata = document.metadata;
    if metadata.scripted_objects > 0 {
        budget.warn(
            WarningCode::InertScript,
            "scripted objects are listed and were not run",
        );
    }
    metadata.shape_members = document.shapes.len() as u64;
    metadata.has_gui_document = archive.file("GuiDocument.xml").is_some();
    metadata.has_thumbnail = archive.file("thumbnails/Thumbnail.png").is_some();
    let references = input.resolve_all(document.recorded, budget);
    let finding = Finding::new("native/freecad", metadata)
        .version(document.version)
        .status(status)
        .length_unit(Some("mm".to_string()))
        .references(references);
    Ok(Verdict::Confirmed(finding))
}

#[derive(Default)]
struct Document {
    root: bool,
    version: Option<String>,
    metadata: FreeCadMetadata,
    index: HashMap<String, usize>,
    shapes: Vec<String>,
    recorded: Vec<(&'static str, String)>,
    path: Vec<String>,
    object: Option<String>,
    property: String,
}

impl Document {
    fn read(&mut self, text: &str, budget: &Budget) -> Parse<()> {
        let mut reader = Reader::new(text);
        while let Some(event) = reader.next(budget)? {
            match &event {
                Event::Start { name, .. } => {
                    if self.path.is_empty() {
                        let schema = event.attribute("SchemaVersion");
                        if name != "Document" || schema.is_none() {
                            return Ok(());
                        }
                        self.root = true;
                        self.metadata.schema_version = schema.map(sanitize);
                        self.version = event.attribute("ProgramVersion").map(sanitize);
                    }
                    self.start(name, &event, budget);
                    self.path.push(name.clone());
                }
                Event::End { name } => {
                    self.path.pop();
                    match name.as_str() {
                        "Object" => self.object = None,
                        "Property" => self.property.clear(),
                        _ => {}
                    }
                }
                Event::Text(_) => {}
            }
        }
        Ok(())
    }

    fn start(&mut self, name: &str, event: &Event, budget: &Budget) {
        let attribute = |name| event.attribute(name).unwrap_or_default();
        let parent = self.path.last().map(String::as_str);
        match (parent, name) {
            (Some("Objects"), "Object") => self.declare(event, budget),
            (Some("ObjectData"), "Object") => self.object = Some(attribute("name").to_string()),
            (Some("Properties"), "Property") => self.property = attribute("name").to_string(),
            (Some("Property"), "Part") => {
                let file = attribute("file");
                if self.object.is_some() && !file.is_empty() {
                    if self.shapes.len() < budget.limits.archive_entries {
                        self.shapes.push(sanitize(file));
                    }
                    let member = Some(sanitize(file));
                    self.edit(|object| object.shape_member = member);
                }
            }
            (Some("Property"), "String" | "Integer") => self.value(attribute("value")),
            (Some("Property"), "Python") => self.metadata.scripted_objects += 1,
            (Some("Property"), "Link" | "XLink") if self.property == LINKED => {
                self.metadata.links += 1;
                let file = attribute("file");
                let target = [attribute("value"), attribute("name")];
                let target = target.into_iter().find(|name| !name.is_empty());
                let link = target.map(sanitize);
                self.edit(|object| object.link = link);
                if !file.is_empty() && self.recorded.len() <= budget.limits.references {
                    self.recorded.push(("freecad_document", file.to_string()));
                }
            }
            _ => {}
        }
    }

    fn declare(&mut self, event: &Event, budget: &Budget) {
        self.metadata.object_count += 1;
        if self.metadata.objects.len() == budget.limits.listed_items {
            return;
        }
        let name = event.attribute("name").unwrap_or_default();
        self.index
            .insert(name.to_string(), self.metadata.objects.len());
        self.metadata.objects.push(FreeCadObject {
            name: sanitize(name),
            kind: sanitize(event.attribute("type").unwrap_or_default()),
            ..FreeCadObject::default()
        });
    }

    fn value(&mut self, value: &str) {
        let value = Some(sanitize(value)).filter(|value| !value.is_empty());
        match (self.object.is_some(), self.property.as_str()) {
            (true, "Label") => self.edit(|object| object.label = value),
            (false, "Label") => self.metadata.label = value,
            (false, "UnitSystem") => self.metadata.unit_system = value,
            _ => {}
        }
    }

    fn edit(&mut self, change: impl FnOnce(&mut FreeCadObject)) {
        let index = self.object.as_ref().and_then(|name| self.index.get(name));
        if let Some(object) = index.and_then(|index| self.metadata.objects.get_mut(*index)) {
            change(object);
        }
    }
}
