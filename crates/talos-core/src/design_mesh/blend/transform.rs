use super::super::geom::{apply, det3, from_trs, Mat4};
use super::super::Result;
use super::archive::Record;

pub(super) struct Matrix {
    pub matrix: Mat4,
    pub reflected: bool,
}

impl Matrix {
    pub fn read(object: Record<'_, '_>, version: u32) -> Result<Self> {
        let matrix = if object.has("object_to_world") {
            Self::read_saved_matrix(object, "object_to_world")?
        } else if object.has("obmat") {
            Self::read_saved_matrix(object, "obmat")?
        } else if version >= 500 {
            Self::from_saved_components(object)?
        } else {
            return Err("Blender object has no supported saved affine placement".into());
        };
        Ok(Self {
            reflected: det3(&matrix) < 0.0,
            matrix,
        })
    }

    fn read_saved_matrix(object: Record<'_, '_>, field: &str) -> Result<Mat4> {
        let raw = object.float_array::<16>(field)?;
        if [raw[3], raw[7], raw[11], raw[15]] != [0.0, 0.0, 0.0, 1.0] {
            return Err("Blender object has no supported saved affine placement".into());
        }
        Ok(std::array::from_fn(|row| {
            std::array::from_fn(|column| f64::from(raw[column * 4 + row]))
        }))
    }

    fn from_saved_components(object: Record<'_, '_>) -> Result<Mat4> {
        if object.has("parent") && object.pointer(&["parent"])? != 0 {
            return Err("Blender parented objects have no supported saved world transform".into());
        }
        if object.has("constraints") && object.substruct("constraints")?.pointer(&["first"])? != 0 {
            return Err(
                "Blender constrained objects have no supported saved world transform".into(),
            );
        }
        Self::reject_deltas(object)?;
        let mode = if object.has("rotmode") {
            object.i32("rotmode")?
        } else {
            1
        };
        if mode != 1 {
            return Err("unsupported Blender saved rotation mode for static placement".into());
        }
        let location = object.float_array::<3>("loc")?.map(f64::from);
        let angles = object.float_array::<3>("rot")?.map(f64::from);
        let scale = object.float_array::<3>("size")?.map(f64::from);
        Ok(from_trs(location, angles, 0, scale))
    }

    fn reject_deltas(object: Record<'_, '_>) -> Result<()> {
        for (field, identity) in [
            ("dloc", [0.0, 0.0, 0.0]),
            ("drot", [0.0, 0.0, 0.0]),
            ("dsize", [0.0, 0.0, 0.0]),
        ] {
            if object.has(field) && object.float_array::<3>(field)? != identity {
                return Err("Blender delta transforms are unsupported for static placement".into());
            }
        }
        if object.has("dscale") && object.float_array::<3>("dscale")? != [1.0; 3] {
            return Err("Blender delta transforms are unsupported for static placement".into());
        }
        if object.has("dquat") && object.float_array::<4>("dquat")? != [1.0, 0.0, 0.0, 0.0] {
            return Err("Blender delta transforms are unsupported for static placement".into());
        }
        if object.has("drotAngle") && object.f32("drotAngle")? != 0.0 {
            return Err("Blender delta transforms are unsupported for static placement".into());
        }
        Ok(())
    }

    pub fn apply(&self, point: [f64; 3]) -> [f64; 3] {
        apply(self.matrix, point)
    }
}
