//! Pure deterministic decision policy mapping evidence and validation to merge outcomes.

use serde::{Deserialize, Serialize};

use crate::polymesh::correspondence::IdentityProofKind;
use crate::polymesh::regions::RegionAnalysis;
use crate::polymesh::revision::MeshOrigin;
use crate::polymesh::validation::{CheckStatus, ValidationReport};
use crate::repo::config::MergeMeshSection;

/// Four primary semantic outcomes plus operational blockers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MeshOutcome {
    AutoMerged,
    PossibleAutoMerge,
    Conflict,
    RegenerationRequired,
    Blocked,
}

impl MeshOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AutoMerged => "auto_merged",
            Self::PossibleAutoMerge => "possible_auto_merge",
            Self::Conflict => "conflict",
            Self::RegenerationRequired => "regeneration_required",
            Self::Blocked => "blocked",
        }
    }
}

/// Pure policy decision for one mesh group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupDecision {
    pub outcome: MeshOutcome,
    pub reason_codes: Vec<String>,
    pub approval_required: bool,
    pub next_actions: Vec<String>,
}

/// Decide the semantic outcome from verified evidence, mandatory validation, and effective policy.
pub fn decide_group(
    origin: MeshOrigin,
    identity: IdentityProofKind,
    regions: &RegionAnalysis,
    validation: Option<&ValidationReport>,
    policy: &MergeMeshSection,
    framing_conflict: bool,
    is_topology_composed: bool,
) -> GroupDecision {
    let mut reasons = Vec::new();
    if framing_conflict {
        reasons.push("framing_conflict".to_string());
    }

    if let Some(val) = validation {
        for w in &val.witnesses {
            if !reasons.contains(&w.reason_code) {
                reasons.push(w.reason_code.clone());
            }
        }
        match val.mandatory_status {
            CheckStatus::Fail => {
                if reasons.is_empty() {
                    reasons.push("inverted_cell".into());
                }
                return GroupDecision {
                    outcome: MeshOutcome::Conflict,
                    reason_codes: reasons,
                    approval_required: false,
                    next_actions: vec![
                        "preview".into(),
                        "resolve_region".into(),
                        "whole_mesh".into(),
                        "abort".into(),
                    ],
                };
            }
            CheckStatus::Inconclusive => {
                if !reasons.contains(&"validation_inconclusive".to_string()) {
                    reasons.push("validation_inconclusive".into());
                }
                return GroupDecision {
                    outcome: MeshOutcome::Conflict,
                    reason_codes: reasons,
                    approval_required: false,
                    next_actions: vec![
                        "preview".into(),
                        "whole_mesh".into(),
                        "manual".into(),
                        "abort".into(),
                    ],
                };
            }
            CheckStatus::Pass | CheckStatus::NotApplicable => {}
        }
    }

    if regions.has_conflicts || framing_conflict {
        for r in &regions.regions {
            for cause in &r.causes {
                if !reasons.contains(cause) {
                    reasons.push(cause.clone());
                }
            }
        }
        return GroupDecision {
            outcome: MeshOutcome::Conflict,
            reason_codes: reasons,
            approval_required: false,
            next_actions: vec![
                "preview".into(),
                "resolve_region".into(),
                "whole_mesh".into(),
                "abort".into(),
            ],
        };
    }

    if origin == MeshOrigin::Unknown && policy.unknown_origin == "block" {
        reasons.push("unknown_origin".into());
        return GroupDecision {
            outcome: MeshOutcome::Conflict,
            reason_codes: reasons,
            approval_required: false,
            next_actions: vec!["preview".into(), "whole_mesh".into(), "abort".into()],
        };
    }

    if policy.auto_merge == "off" {
        return GroupDecision {
            outcome: MeshOutcome::Conflict,
            reason_codes: vec!["policy_auto_merge_off".into()],
            approval_required: false,
            next_actions: vec!["whole_mesh".into(), "manual".into(), "abort".into()],
        };
    }

    if validation.is_none() {
        return GroupDecision {
            outcome: MeshOutcome::Conflict,
            reason_codes: vec!["validation_inconclusive".into()],
            approval_required: false,
            next_actions: vec!["preview".into(), "whole_mesh".into(), "abort".into()],
        };
    }

    if is_topology_composed {
        reasons.push("topology_changed".into());
        return GroupDecision {
            outcome: MeshOutcome::PossibleAutoMerge,
            reason_codes: reasons,
            approval_required: true,
            next_actions: vec![
                "preview".into(),
                "accept_auto".into(),
                "whole_mesh".into(),
                "abort".into(),
            ],
        };
    }

    if identity == IdentityProofKind::VerifiedPermutation {
        reasons.push("verified_permutation".into());
        return GroupDecision {
            outcome: MeshOutcome::PossibleAutoMerge,
            reason_codes: reasons,
            approval_required: true,
            next_actions: vec![
                "preview".into(),
                "accept_auto".into(),
                "whole_mesh".into(),
                "abort".into(),
            ],
        };
    }

    if regions.has_cross_side_interactions {
        reasons.push("shared_cell_influence".into());
        let allow_auto = policy.auto_merge == "independent"
            && policy.overlapping_regions == "validated"
            && origin == MeshOrigin::Direct;
        if allow_auto {
            return GroupDecision {
                outcome: MeshOutcome::AutoMerged,
                reason_codes: reasons,
                approval_required: false,
                next_actions: vec![],
            };
        }
        return GroupDecision {
            outcome: MeshOutcome::PossibleAutoMerge,
            reason_codes: reasons,
            approval_required: true,
            next_actions: vec![
                "preview".into(),
                "accept_auto".into(),
                "resolve_region".into(),
                "abort".into(),
            ],
        };
    }

    if origin == MeshOrigin::Unknown {
        reasons.push("unknown_origin".into());
        return GroupDecision {
            outcome: MeshOutcome::PossibleAutoMerge,
            reason_codes: reasons,
            approval_required: true,
            next_actions: vec![
                "preview".into(),
                "accept_auto".into(),
                "whole_mesh".into(),
                "abort".into(),
            ],
        };
    }

    if policy.auto_merge == "review" {
        return GroupDecision {
            outcome: MeshOutcome::PossibleAutoMerge,
            reason_codes: reasons,
            approval_required: true,
            next_actions: vec!["preview".into(), "accept_auto".into(), "abort".into()],
        };
    }

    GroupDecision {
        outcome: MeshOutcome::AutoMerged,
        reason_codes: reasons,
        approval_required: false,
        next_actions: vec![],
    }
}
