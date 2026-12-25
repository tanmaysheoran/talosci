use std::collections::BTreeMap;

use serde::Serialize;

/// A bounded list together with the full number of items in the source.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Listed {
    pub total: u64,
    pub items: Vec<String>,
}

impl Listed {
    pub(super) fn push(&mut self, item: impl FnOnce() -> String, limit: usize) {
        self.total += 1;
        if self.items.len() < limit {
            self.items.push(item());
        }
    }
}

macro_rules! metadata {
    ($($variant:ident($name:ident)),* $(,)?) => {
        /// Typed facts for each supported format. Serializes as the inner object.
        #[derive(Debug, Clone, PartialEq, Serialize)]
        #[serde(untagged)]
        #[non_exhaustive]
        pub enum Metadata {
            $($variant(Box<$name>),)*
            None {},
        }

        impl Default for Metadata {
            fn default() -> Self {
                Self::None {}
            }
        }

        $(impl From<$name> for Metadata {
            fn from(value: $name) -> Self {
                Self::$variant(Box::new(value))
            }
        })*
    };
}

metadata! {
    Step(StepMetadata),
    Stl(StlMetadata),
    Gmsh(GmshMetadata),
    Blender(BlenderMetadata),
    Maya(MayaMetadata),
    Fusion(FusionMetadata),
    FusionArchive(FusionArchiveMetadata),
    FreeCad(FreeCadMetadata),
    SolidWorks(SolidWorksMetadata),
    Workbench(WorkbenchMetadata),
    WorkbenchArchive(WorkbenchArchiveMetadata),
    Fluent(FluentMetadata),
    FluentHdf5(FluentHdf5Metadata),
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct StepMetadata {
    pub schemas: Vec<String>,
    pub implementation_level: Option<String>,
    pub file_name: Option<String>,
    pub time_stamp: Option<String>,
    pub preprocessor: Option<String>,
    pub originating_system: Option<String>,
    pub entities: u64,
    pub products: Listed,
    pub assembly_occurrences: u64,
    pub solids: u64,
    pub dangling_references: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct StlMetadata {
    pub encoding: &'static str,
    pub triangles: u64,
    pub solids: Listed,
    /// Smallest and largest finite corner, or `None` for an empty surface.
    pub bounds: Option<[[f64; 3]; 2]>,
    pub degenerate_faces: u64,
    pub nonfinite_faces: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct GmshMetadata {
    pub encoding: &'static str,
    pub data_size: u32,
    pub nodes: Option<u64>,
    pub elements: Option<u64>,
    pub physical_names: Listed,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct BlenderMetadata {
    pub subversion: Option<i64>,
    pub minimum_version: Option<String>,
    pub compression: Option<&'static str>,
    pub backup: bool,
    pub pointer_bits: u32,
    pub big_endian: bool,
    pub blocks: u64,
    pub scenes: Listed,
    pub objects: Listed,
    pub meshes: Listed,
    pub collections: Listed,
    pub libraries: u64,
    pub linked_datablocks: u64,
    pub text_datablocks: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct MayaMetadata {
    pub encoding: &'static str,
    pub file_info: BTreeMap<String, String>,
    pub angle_unit: Option<String>,
    pub time_unit: Option<String>,
    pub required_plugins: BTreeMap<String, String>,
    pub node_count: u64,
    pub node_types: BTreeMap<String, u64>,
    pub transforms: Listed,
    pub meshes: Listed,
    pub connections: Option<u64>,
    pub script_nodes: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct FusionMetadata {
    pub archive_entries: u64,
    pub expanded_bytes: u64,
    pub design_streams: Vec<String>,
    pub brep_blobs: u64,
    /// Modeling kernel product and release recorded in a stored body.
    pub kernel: Option<String>,
    pub previews: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct FusionArchiveMetadata {
    pub archive_entries: u64,
    pub expanded_bytes: u64,
    pub designs: Listed,
    pub verified_designs: u64,
    /// The only packaged design. Several designs leave the root undecided.
    pub root_design: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct FreeCadObject {
    pub name: String,
    pub kind: String,
    pub label: Option<String>,
    pub shape_member: Option<String>,
    pub link: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct FreeCadMetadata {
    pub schema_version: Option<String>,
    pub label: Option<String>,
    pub unit_system: Option<String>,
    pub object_count: u64,
    pub objects: Vec<FreeCadObject>,
    pub links: u64,
    pub shape_members: u64,
    pub missing_shapes: u64,
    pub scripted_objects: u64,
    pub has_gui_document: bool,
    pub has_thumbnail: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct SolidWorksMetadata {
    pub container: &'static str,
    /// Role suggested by the file name. The document type itself needs a provider.
    pub role: &'static str,
    /// Save version codes recorded as `_MO_VERSION_<code>` storage names.
    pub save_versions: Vec<u32>,
    pub root_class: Option<String>,
    pub streams: Listed,
    pub configuration_streams: u64,
    pub custom_properties: BTreeMap<String, String>,
    pub has_preview: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct WorkbenchMetadata {
    pub container_encoding: &'static str,
    pub root_element: Option<String>,
    /// Elements and attributes whose names mention a version, exactly as written.
    pub declared_versions: BTreeMap<String, String>,
    pub companion_present: Option<bool>,
    pub design_points: Vec<String>,
    pub system_folders: Vec<String>,
    pub member_count: u64,
    /// Name-based candidates for companion files, not confirmed readers.
    pub member_candidates: BTreeMap<String, u64>,
    pub member_suffixes: BTreeMap<String, u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct WorkbenchArchiveMetadata {
    pub archive_entries: u64,
    pub expanded_bytes: u64,
    pub largest_ratio: Option<f64>,
    pub encrypted_entries: u64,
    pub project_name: String,
    pub includes_results: bool,
    pub includes_user_files: bool,
    pub project: WorkbenchMetadata,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct FluentZone {
    pub id: u64,
    pub kind: String,
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct FluentField {
    pub id: u64,
    pub name: Option<&'static str>,
    pub zones: Vec<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct FluentMetadata {
    pub compression: Option<&'static str>,
    pub producer: Option<String>,
    pub dimension: Option<u64>,
    pub precision: Option<&'static str>,
    pub node_count: Option<u64>,
    pub cell_count: Option<u64>,
    pub face_count: Option<u64>,
    pub zones: Vec<FluentZone>,
    pub zone_count: u64,
    pub fields: Vec<FluentField>,
    pub phase_count: Option<u64>,
    pub flow_time: Option<f64>,
    pub has_settings: bool,
    pub unknown_sections: BTreeMap<u64, u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct FluentHdf5Metadata {
    pub superblock_version: u8,
    pub groups: Vec<String>,
    pub dimension: Option<u64>,
    pub mesh_count: u64,
    pub node_count: Option<u64>,
    pub cell_count: Option<u64>,
    pub face_count: Option<u64>,
    pub cell_zones: Listed,
    pub face_zones: Listed,
    pub phases: Vec<String>,
    pub fields: Listed,
    pub settings: Vec<String>,
    /// HDF5 filter identifiers seen on inspected datasets.
    pub filters: Vec<u16>,
}
