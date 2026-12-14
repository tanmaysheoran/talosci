//! Structured YAML/JSON numeric diff (% delta) and deterministic 3-way structured merge
//! (PLAN.md §1.5).

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::error::Result;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParamDiffEntry {
    pub key_path: String,
    /// `"added"`, `"removed"`, or `"modified"`.
    pub change: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_value: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub new_value: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub numeric_delta: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pct_delta: Option<f64>,
}

/// Parse YAML or JSON bytes into a `serde_json::Value` tree.
pub fn parse_structured_bytes(bytes: &[u8]) -> Result<Value> {
    if let Ok(v) = serde_json::from_slice::<Value>(bytes) {
        return Ok(v);
    }
    let yv: serde_yaml::Value = serde_yaml::from_slice(bytes)?;
    Ok(serde_json::to_value(yv)?)
}

/// Compute a structured key-path diff with exact numeric & percentage deltas.
pub fn diff_structured_values(old: &Value, new: &Value) -> Vec<ParamDiffEntry> {
    let mut out = Vec::new();
    diff_recursive("", old, new, &mut out);
    out.sort_by(|a, b| a.key_path.cmp(&b.key_path));
    out
}

fn diff_recursive(prefix: &str, old: &Value, new: &Value, out: &mut Vec<ParamDiffEntry>) {
    if old == new {
        return;
    }
    match (old, new) {
        (Value::Object(om), Value::Object(nm)) => {
            let mut keys: BTreeSet<&str> = BTreeSet::new();
            for k in om.keys() {
                keys.insert(k.as_str());
            }
            for k in nm.keys() {
                keys.insert(k.as_str());
            }
            for k in keys {
                let path = if prefix.is_empty() {
                    k.to_string()
                } else {
                    format!("{prefix}.{k}")
                };
                match (om.get(k), nm.get(k)) {
                    (Some(ov), Some(nv)) => diff_recursive(&path, ov, nv, out),
                    (Some(ov), None) => out.push(ParamDiffEntry {
                        key_path: path,
                        change: "removed".to_string(),
                        old_value: Some(ov.clone()),
                        new_value: None,
                        numeric_delta: None,
                        pct_delta: None,
                    }),
                    (None, Some(nv)) => out.push(ParamDiffEntry {
                        key_path: path,
                        change: "added".to_string(),
                        old_value: None,
                        new_value: Some(nv.clone()),
                        numeric_delta: None,
                        pct_delta: None,
                    }),
                    (None, None) => {}
                }
            }
        }
        _ => {
            let (numeric_delta, pct_delta) = match (old.as_f64(), new.as_f64()) {
                (Some(a), Some(b)) => {
                    let delta = round6(b - a);
                    let pct = if a.abs() > 1e-12 {
                        Some(round6(((b - a) / a) * 100.0))
                    } else {
                        None
                    };
                    (Some(delta), pct)
                }
                _ => (None, None),
            };
            out.push(ParamDiffEntry {
                key_path: if prefix.is_empty() {
                    "$".to_string()
                } else {
                    prefix.to_string()
                },
                change: "modified".to_string(),
                old_value: Some(old.clone()),
                new_value: Some(new.clone()),
                numeric_delta,
                pct_delta,
            });
        }
    }
}

/// Outcome of a deterministic 3-way structured YAML/JSON merge.
#[derive(Debug, Clone, PartialEq)]
pub enum StructuredMergeOutcome {
    Merged(Value),
    Conflict { conflicting_keys: Vec<String> },
}

/// Deterministic 3-way structured merge over YAML/JSON `Value` trees.
pub fn merge_structured_3way(base: &Value, ours: &Value, theirs: &Value) -> StructuredMergeOutcome {
    let mut conflicts = Vec::new();
    let merged = merge_rec("", Some(base), Some(ours), Some(theirs), &mut conflicts);
    if conflicts.is_empty() {
        StructuredMergeOutcome::Merged(merged.unwrap_or(Value::Null))
    } else {
        conflicts.sort();
        StructuredMergeOutcome::Conflict {
            conflicting_keys: conflicts,
        }
    }
}

fn merge_rec(
    prefix: &str,
    base: Option<&Value>,
    ours: Option<&Value>,
    theirs: Option<&Value>,
    conflicts: &mut Vec<String>,
) -> Option<Value> {
    if ours == theirs {
        return ours.cloned();
    }
    if ours == base {
        return theirs.cloned();
    }
    if theirs == base {
        return ours.cloned();
    }

    // Both sides changed differently; if both are objects, recurse key-by-key!
    if let (Some(Value::Object(om)), Some(Value::Object(tm))) = (ours, theirs) {
        let bm = match base {
            Some(Value::Object(m)) => Some(m),
            _ => None,
        };
        let mut keys: BTreeSet<&str> = BTreeSet::new();
        if let Some(m) = bm {
            for k in m.keys() {
                keys.insert(k.as_str());
            }
        }
        for k in om.keys() {
            keys.insert(k.as_str());
        }
        for k in tm.keys() {
            keys.insert(k.as_str());
        }

        let mut out = Map::new();
        for k in keys {
            let path = if prefix.is_empty() {
                k.to_string()
            } else {
                format!("{prefix}.{k}")
            };
            let bv = bm.and_then(|m| m.get(k));
            let ov = om.get(k);
            let tv = tm.get(k);
            if let Some(v) = merge_rec(&path, bv, ov, tv, conflicts) {
                out.insert(k.to_string(), v);
            }
        }
        return Some(Value::Object(out));
    }

    conflicts.push(if prefix.is_empty() {
        "$".to_string()
    } else {
        prefix.to_string()
    });
    ours.cloned()
}

/// Serialize a merged structured value back to YAML or JSON matching the target path extension.
pub fn serialize_structured_for_path(path: &str, val: &Value) -> Result<Vec<u8>> {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".json") {
        Ok(serde_json::to_vec_pretty(val)?)
    } else {
        let s = serde_yaml::to_string(val)?;
        Ok(s.into_bytes())
    }
}

fn round6(v: f64) -> f64 {
    if !v.is_finite() || v == 0.0 {
        0.0
    } else {
        (v * 1_000_000.0).round() / 1_000_000.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yaml_numeric_diff_and_3way_merge() {
        let base = parse_structured_bytes(
            b"rear_wing:\n  flap_aoa_deg: 18.0\n  slot_gap_mm: 14.0\nvehicle:\n  mass_kg: 210.0\n",
        )
        .unwrap();
        let ours = parse_structured_bytes(
            b"rear_wing:\n  flap_aoa_deg: 20.0\n  slot_gap_mm: 14.0\nvehicle:\n  mass_kg: 210.0\n",
        )
        .unwrap();
        let theirs = parse_structured_bytes(
            b"rear_wing:\n  flap_aoa_deg: 18.0\n  slot_gap_mm: 14.0\nvehicle:\n  mass_kg: 205.0\n",
        )
        .unwrap();

        let diffs = diff_structured_values(&base, &ours);
        assert_eq!(diffs.len(), 1);
        assert_eq!(diffs[0].key_path, "rear_wing.flap_aoa_deg");
        assert_eq!(diffs[0].numeric_delta, Some(2.0));
        assert!((diffs[0].pct_delta.unwrap() - 11.111111).abs() < 1e-4);

        // Non-overlapping keys merge cleanly!
        let merged = merge_structured_3way(&base, &ours, &theirs);
        match merged {
            StructuredMergeOutcome::Merged(v) => {
                assert_eq!(v["rear_wing"]["flap_aoa_deg"].as_f64(), Some(20.0));
                assert_eq!(v["vehicle"]["mass_kg"].as_f64(), Some(205.0));
            }
            StructuredMergeOutcome::Conflict { .. } => panic!("expected clean structured merge"),
        }

        // Overlapping edits to the same key report exact conflict key
        let theirs_conflict = parse_structured_bytes(
            b"rear_wing:\n  flap_aoa_deg: 22.0\n  slot_gap_mm: 14.0\nvehicle:\n  mass_kg: 210.0\n",
        )
        .unwrap();
        match merge_structured_3way(&base, &ours, &theirs_conflict) {
            StructuredMergeOutcome::Conflict { conflicting_keys } => {
                assert_eq!(conflicting_keys, vec!["rear_wing.flap_aoa_deg"]);
            }
            _ => panic!("expected conflict on rear_wing.flap_aoa_deg"),
        }
    }
}
