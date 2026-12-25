use super::super::Result;
use super::archive::{id, real};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

const MAX_MATERIALS: usize = 1024;
const KEYS: &[&str] = &[
    "EX", "EY", "EZ", "NUXY", "NUYZ", "NUXZ", "PRXY", "PRYZ", "PRXZ", "DENS", "GXY", "GYZ", "GXZ",
];

#[derive(Default)]
pub(super) struct Materials {
    values: BTreeMap<u32, BTreeMap<&'static str, Option<f64>>>,
    pub unevaluated: bool,
}

fn blocked(format: &str) -> bool {
    matches!(format.as_bytes(), [b'R' | b'r', digit, ..] if digit.is_ascii_digit())
}

impl Materials {
    pub(super) fn define(&mut self, command: &str, record: &[&str]) -> Result<()> {
        let table = command == "MPDATA";
        let record = match record {
            [format, _, rest @ ..] if table && blocked(format) => rest,
            _ => record,
        };
        let field = |index: usize| record.get(index).copied().unwrap_or("");
        let Some(&label) = KEYS.iter().find(|key| key.eq_ignore_ascii_case(field(0))) else {
            return Ok(());
        };
        let material = id(field(1)).ok();
        let (slot, first) = if table { (field(2), 3) } else { ("1", 2) };
        let defined = material
            .and_then(|material| self.values.get(&material))
            .is_some_and(|properties| properties.contains_key(label));
        if (slot.is_empty() && defined) || id(slot).is_ok_and(|slot| slot > 1) {
            self.unevaluated = true;
            if let Some(material) = material {
                self.property(material, label)?;
            }
            return Ok(());
        }
        let Some(material) = material else {
            self.unevaluated = true;
            for properties in self.values.values_mut() {
                if let Some(value) = properties.get_mut(label) {
                    *value = None;
                }
            }
            return Ok(());
        };
        let varies = record.iter().skip(first + 1).any(|entry| {
            let unused = entry.is_empty() || (!table && real(entry) == Ok(0.0));
            !unused
        });
        let known_slot = slot.is_empty() || id(slot).is_ok();
        let sample = real(field(first))
            .ok()
            .filter(|_| known_slot && (table || !varies));
        self.unevaluated |= varies || sample.is_none();
        *self.property(material, label)? = sample;
        Ok(())
    }

    fn property(&mut self, material: u32, label: &'static str) -> Result<&mut Option<f64>> {
        if self.values.len() >= MAX_MATERIALS && !self.values.contains_key(&material) {
            return Err("CDB material table exceeds the limit".into());
        }
        Ok(self
            .values
            .entry(material)
            .or_default()
            .entry(label)
            .or_insert(None))
    }

    pub(super) fn properties(&self, material: u32) -> Map<String, Value> {
        self.values
            .get(&material)
            .into_iter()
            .flatten()
            .filter_map(|(label, value)| Some((label.to_string(), Value::from((*value)?))))
            .collect()
    }
}
