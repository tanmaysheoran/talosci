use serde::Serialize;
use serde_json::{Map, Value};
use std::io::{self, Write};

pub mod blend;
pub mod cdb;

type Result<T> = std::result::Result<T, String>;

const MAX_INPUT: usize = 32 * 1024 * 1024;
const MAX_TRIANGLES: usize = 200_000;
const MAX_VERTICES: usize = 600_000;
const MAX_OBJECTS: usize = 40_000;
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
    objects: Vec<Object>,
    warnings: Vec<&'static str>,
    geometry: Geometry,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    fields: Vec<Field>,
}

impl Scene {
    fn new(provenance: &'static str, units: Option<&'static str>) -> Self {
        Self {
            provenance,
            units,
            objects: Vec::new(),
            warnings: Vec::new(),
            geometry: Geometry::default(),
            fields: Vec::new(),
        }
    }

    fn warn(&mut self, warning: &'static str) {
        if !self.warnings.contains(&warning) {
            self.warnings.push(warning);
        }
    }

    fn vertex(&mut self, position: [f64; 3], color: Option<[f32; 3]>) -> Result<u32> {
        let count = self.geometry.positions.len() / 3;
        if count >= MAX_VERTICES || position.iter().any(|value| !(*value as f32).is_finite()) {
            return Err("scene vertex limit exceeded or non-finite vertex".into());
        }
        self.geometry.positions.extend(position);
        self.geometry
            .vertex_colors
            .extend(color.into_iter().flatten().map(f64::from));
        Ok(count as u32)
    }

    fn triangle(&mut self, triangle: [u32; 3]) -> Result<()> {
        if self.geometry.indices.len() / 3 >= MAX_TRIANGLES {
            return Err("scene triangle limit exceeded".into());
        }
        self.geometry.indices.extend(triangle);
        Ok(())
    }

    fn triangle_count(&self) -> usize {
        self.geometry.indices.len() / 3
    }

    fn object(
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

    fn finish(self) -> Result<Value> {
        if self.geometry.indices.is_empty() {
            return Err("no supported surface geometry was found".into());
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
