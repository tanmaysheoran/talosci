use serde::Serialize;
use serde_json::{Map, Value};
use std::io::{self, Write};

pub mod blend;
pub mod cdb;
pub mod freecad;
pub mod fusion;
pub(super) mod geom;
pub mod maya_binary;
pub mod solidworks;

type Result<T> = std::result::Result<T, String>;

const MAX_INPUT: usize = 32 * 1024 * 1024;
const MAX_TRIANGLES: usize = 200_000;
const MAX_VERTICES: usize = 600_000;
const MAX_OBJECTS: usize = 4_096;
const MAX_JSON: usize = 16 * 1024 * 1024 - 4096;

#[derive(Default, Serialize)]
struct Geometry {
    positions: Vec<f64>,
    indices: Vec<u32>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    vertex_colors: Vec<f64>,
}

#[derive(Serialize)]
struct Object {
    id: String,
    name: String,
    first_triangle: usize,
    triangle_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    material: Option<String>,
    properties: Map<String, Value>,
}

#[derive(Serialize)]
struct Field {
    name: &'static str,
    unit: Option<&'static str>,
    association: &'static str,
    values: Vec<u32>,
}

#[derive(Serialize)]
struct Scene {
    provenance: &'static str,
    units: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    up_axis: Option<&'static str>,
    objects: Vec<Object>,
    warnings: Vec<String>,
    geometry: Geometry,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    fields: Vec<Field>,
}

pub(super) struct Checkpoint {
    positions: usize,
    colors: usize,
    indices: usize,
    objects: usize,
    fields: usize,
    warnings: usize,
}

impl Scene {
    pub(super) fn new(provenance: &'static str, units: Option<&'static str>) -> Self {
        Self {
            provenance,
            units,
            up_axis: None,
            objects: Vec::new(),
            warnings: Vec::new(),
            geometry: Geometry::default(),
            fields: Vec::new(),
        }
    }

    pub(super) fn with_up_axis(mut self, axis: &'static str) -> Self {
        self.up_axis = Some(axis);
        self
    }

    pub(super) fn checkpoint(&self) -> Checkpoint {
        Checkpoint {
            positions: self.geometry.positions.len(),
            colors: self.geometry.vertex_colors.len(),
            indices: self.geometry.indices.len(),
            objects: self.objects.len(),
            fields: self.fields.len(),
            warnings: self.warnings.len(),
        }
    }

    pub(super) fn rollback(&mut self, checkpoint: &Checkpoint) {
        self.geometry.positions.truncate(checkpoint.positions);
        self.geometry.vertex_colors.truncate(checkpoint.colors);
        self.geometry.indices.truncate(checkpoint.indices);
        self.objects.truncate(checkpoint.objects);
        self.fields.truncate(checkpoint.fields);
        self.warnings.truncate(checkpoint.warnings);
    }

    pub(super) fn warn(&mut self, warning: impl Into<String>) {
        let message = warning.into();
        if !self.warnings.contains(&message) {
            self.warnings.push(message);
        }
    }

    pub(super) fn vertex(&mut self, position: [f64; 3], color: Option<[f32; 3]>) -> Result<u32> {
        let count = self.geometry.positions.len() / 3;
        if count >= MAX_VERTICES || position.iter().any(|value| !(*value as f32).is_finite()) {
            return Err("scene vertex limit exceeded or non-finite vertex".into());
        }
        if let Some(rgb) = color {
            if rgb
                .iter()
                .any(|c| !c.is_finite() || !(0.0..=1.0).contains(c))
            {
                return Err("non-finite or out-of-range vertex color".into());
            }
        }
        self.geometry.positions.extend(position);
        self.geometry
            .vertex_colors
            .extend(color.into_iter().flatten().map(f64::from));
        Ok(count as u32)
    }

    pub(super) fn triangle(&mut self, triangle: [u32; 3]) -> Result<()> {
        if self.geometry.indices.len() / 3 >= MAX_TRIANGLES {
            return Err("scene triangle limit exceeded".into());
        }
        self.geometry.indices.extend(triangle);
        Ok(())
    }

    pub(super) fn has_geometry(&self) -> bool {
        !self.geometry.indices.is_empty()
    }

    pub(super) fn vertex_count(&self) -> usize {
        self.geometry.positions.len() / 3
    }

    pub(super) fn triangle_count(&self) -> usize {
        self.geometry.indices.len() / 3
    }

    pub(super) fn object(
        &mut self,
        id: String,
        name: String,
        first_triangle: usize,
        material: Option<String>,
        properties: Map<String, Value>,
    ) -> Result<()> {
        if self.objects.len() >= MAX_OBJECTS {
            return Err("scene object limit exceeded".into());
        }
        self.objects.push(Object {
            id,
            name,
            first_triangle,
            triangle_count: self.triangle_count() - first_triangle,
            material,
            properties,
        });
        Ok(())
    }

    pub(super) fn finish(self) -> Result<Value> {
        if self.geometry.indices.is_empty() {
            return Err("no supported surface geometry was found".into());
        }
        if !self.geometry.vertex_colors.is_empty()
            && self.geometry.vertex_colors.len() != self.geometry.positions.len()
        {
            return Err("inconsistent scene vertex color count".into());
        }
        struct Size(usize);
        impl Write for Size {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                self.0 += bytes.len();
                if self.0 > MAX_JSON {
                    return Err(io::Error::other("scene exceeds the JSON limit"));
                }
                Ok(bytes.len())
            }

            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        serde_json::to_writer(Size(0), &self).map_err(|error| error.to_string())?;
        serde_json::to_value(self).map_err(|error| error.to_string())
    }
}
