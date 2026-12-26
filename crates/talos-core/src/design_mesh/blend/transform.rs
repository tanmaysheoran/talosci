use super::super::geom::{apply, det3, from_trs, mul, Mat4};
use super::super::Result;
use super::archive::{Archive, Record};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

const PARENT_KIND_MASK: u32 = 0xf;
const PARENT_OBJECT: u32 = 0;
const PARENT_SKELETON: u32 = 4;
const OBJECT_CURVE: u32 = 2;

pub(super) struct Matrix {
    pub matrix: Mat4,
    pub reflected: bool,
}

struct Unplaced {
    cause: Option<(u64, String)>,
    reason: String,
}

impl Unplaced {
    fn describe(&self, address: u64) -> String {
        match &self.cause {
            Some((cause, name)) if *cause != address => {
                format!(
                    "it follows \"{name}\", which cannot be placed ({})",
                    self.reason
                )
            }
            _ => self.reason.clone(),
        }
    }
}

type Solved = std::result::Result<Mat4, Rc<Unplaced>>;

pub(super) struct Placements<'s, 'a> {
    archive: &'s Archive<'a>,
    solved: HashMap<u64, Solved>,
}

impl<'s, 'a> Placements<'s, 'a> {
    pub fn new(archive: &'s Archive<'a>) -> Self {
        Self {
            archive,
            solved: HashMap::new(),
        }
    }

    pub fn read(&mut self, address: u64, object: Record<'s, 'a>) -> Result<Matrix> {
        let matrix = if object.has("object_to_world") {
            Matrix::read_saved_matrix(object, "object_to_world")?
        } else if object.has("obmat") {
            Matrix::read_saved_matrix(object, "obmat")?
        } else {
            self.solve_parent_chain(address, object)
                .map_err(|unplaced| unplaced.describe(address))?
        };
        Ok(Matrix {
            reflected: det3(&matrix) < 0.0,
            matrix,
        })
    }

    fn solve_parent_chain(&mut self, address: u64, object: Record<'s, 'a>) -> Solved {
        let mut path = Vec::new();
        let mut visited = HashSet::new();
        let mut next = Some((address, object));
        let mut parent = Ok(None);
        while let Some((address, object)) = next {
            if let Some(solved) = self.solved.get(&address) {
                parent = solved.clone().map(Some);
                break;
            }
            if !visited.insert(address) {
                parent = Err(Rc::new(Unplaced {
                    cause: None,
                    reason: "its parent chain is circular".into(),
                }));
                break;
            }
            path.push((address, object));
            next = self.parent(object).unwrap_or_else(|reason| {
                parent = Err(Self::unplaced(address, object, reason));
                None
            });
        }
        let mut placed = parent;
        for (address, object) in path.into_iter().rev() {
            let world = placed.and_then(|parent| {
                Matrix::from_saved_components(object, parent)
                    .map_err(|reason| Self::unplaced(address, object, reason))
            });
            self.solved.insert(address, world.clone());
            placed = world.map(Some);
        }
        placed?.ok_or_else(|| Self::unplaced(address, object, "its placement is missing".into()))
    }

    fn unplaced(address: u64, object: Record<'_, '_>, reason: String) -> Rc<Unplaced> {
        let name = object
            .id(b"OB")
            .unwrap_or_else(|_| "an unreadable parent".into());
        Rc::new(Unplaced {
            cause: Some((address, name)),
            reason,
        })
    }

    fn parent(&self, object: Record<'s, 'a>) -> Result<Option<(u64, Record<'s, 'a>)>> {
        if !object.has("parent") {
            return Ok(None);
        }
        let address = object.pointer(&["parent"])?;
        if address == 0 {
            return Ok(None);
        }
        let unsupported = |reason: &str| {
            format!("{reason}, and such parented objects have no saved world transform")
        };
        let parent = self
            .archive
            .resolve(address, b"OB\0\0")
            .and_then(|block| self.archive.record(block, "Object"))
            .map_err(|reason| unsupported(&format!("its parent cannot be read ({reason})")))?;
        if !matches!(
            object.uint("partype")? & PARENT_KIND_MASK,
            PARENT_OBJECT | PARENT_SKELETON
        ) {
            return Err(unsupported("its placement is driven by a bone or vertex"));
        }
        if parent.uint("type")? == OBJECT_CURVE {
            return Err(unsupported("its placement can be driven by a curve"));
        }
        Ok(Some((address, parent)))
    }
}

impl Matrix {
    fn read_saved_matrix(object: Record<'_, '_>, field: &str) -> Result<Mat4> {
        let raw = object.float_array::<16>(field)?;
        if [raw[3], raw[7], raw[11], raw[15]] != [0.0, 0.0, 0.0, 1.0] {
            return Err("its saved world transform is not affine".into());
        }
        Ok(Self::from_columns(raw))
    }

    fn from_columns(raw: [f32; 16]) -> Mat4 {
        std::array::from_fn(|row| std::array::from_fn(|column| f64::from(raw[column * 4 + row])))
    }

    fn from_saved_components(object: Record<'_, '_>, parent: Option<Mat4>) -> Result<Mat4> {
        if object.has("constraints") && object.substruct("constraints")?.pointer(&["first"])? != 0 {
            return Err("its placement is driven by a constraint, and constrained objects have no saved world transform".into());
        }
        Self::reject_deltas(object)?;
        let mode = if object.has("rotmode") {
            object.i32("rotmode")?
        } else {
            1
        };
        if mode != 1 {
            return Err("its placement uses a rotation mode other than XYZ Euler".into());
        }
        let location = object.float_array::<3>("loc")?.map(f64::from);
        let angles = object.float_array::<3>("rot")?.map(f64::from);
        let scale = object.float_array::<3>("size")?.map(f64::from);
        let local = from_trs(location, angles, 0, scale);
        Ok(match parent {
            Some(parent) => {
                let offset = Self::from_columns(object.float_array::<16>("parentinv")?);
                mul(parent, mul(offset, local))
            }
            None => local,
        })
    }

    fn reject_deltas(object: Record<'_, '_>) -> Result<()> {
        for (field, identity) in [
            ("dloc", [0.0, 0.0, 0.0]),
            ("drot", [0.0, 0.0, 0.0]),
            ("dsize", [0.0, 0.0, 0.0]),
        ] {
            if object.has(field) && object.float_array::<3>(field)? != identity {
                return Err("its placement uses unsupported delta transforms".into());
            }
        }
        if object.has("dscale") && object.float_array::<3>("dscale")? != [1.0; 3] {
            return Err("its placement uses unsupported delta transforms".into());
        }
        if object.has("dquat") && object.float_array::<4>("dquat")? != [1.0, 0.0, 0.0, 0.0] {
            return Err("its placement uses unsupported delta transforms".into());
        }
        if object.has("drotAngle") && object.f32("drotAngle")? != 0.0 {
            return Err("its placement uses unsupported delta transforms".into());
        }
        Ok(())
    }

    pub fn apply(&self, point: [f64; 3]) -> [f64; 3] {
        apply(self.matrix, point)
    }
}
