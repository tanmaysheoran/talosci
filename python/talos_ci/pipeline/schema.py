"""Pydantic schema & `@profile.*` resolver for `talos.yaml` (PLAN.md §2.1)."""

from __future__ import annotations

from pathlib import Path
from typing import Any, Literal

import yaml
from pydantic import BaseModel, Field


class KeepoutBoxConfig(BaseModel):
    name: str = "keepout"
    x: tuple[float, float]
    y: tuple[float, float]
    z: tuple[float, float]


class RegulationRulesConfig(BaseModel):
    extends: str | None = None
    box_mm: dict[str, tuple[float, float]] | None = None
    keepout_boxes_mm: list[KeepoutBoxConfig] = Field(default_factory=list)
    max_frontal_area_m2: float | None = Field(default=None, gt=0)
    min_ground_clearance_mm: float | None = None


class ProjectConfig(BaseModel):
    name: str = "talos-project"
    regulation_profile: str = "fsae-2026"
    regulations: RegulationRulesConfig | None = None


class BudgetsConfig(BaseModel):
    run_max_atr_units: float = 5.0
    agent_max_atr_units: float = 1.0
    monthly_atr_cap: float = 50.0


class StageConfig(BaseModel):
    worker: str
    depends_on: list[str] = Field(default_factory=list)
    inputs: dict[str, str] = Field(default_factory=dict)
    params: dict[str, Any] = Field(default_factory=dict)
    outputs: dict[str, str] = Field(default_factory=dict)


class GateConfig(BaseModel):
    name: str
    stage: str
    assert_expr: str = Field(alias="assert")
    severity: Literal["fail", "warn"] = "fail"
    compare_to: str | None = None

    model_config = {"populate_by_name": True}


class PipelineConfig(BaseModel):
    version: int = 1
    project: ProjectConfig = Field(default_factory=ProjectConfig)
    budgets: BudgetsConfig = Field(default_factory=BudgetsConfig)
    profiles: dict[str, dict[str, Any]] = Field(default_factory=dict)
    stages: dict[str, StageConfig]
    gates: list[GateConfig] = Field(default_factory=list)

    def resolve_profile_value(self, value: Any, profile_name: str) -> Any:
        """Recursively resolve `@profile.<key>` references using the selected profile."""
        profile = self.profiles.get(profile_name, {})
        if isinstance(value, str) and value.startswith("@profile."):
            key = value[len("@profile.") :]
            if key not in profile:
                raise ValueError(
                    f"Profile '{profile_name}' does not define '{key}' (referenced by '{value}')"
                )
            return profile[key]
        if isinstance(value, dict):
            return {k: self.resolve_profile_value(v, profile_name) for k, v in value.items()}
        if isinstance(value, list):
            return [self.resolve_profile_value(v, profile_name) for v in value]
        return value

    def topological_order(self) -> list[str]:
        """Validate acyclicity and return deterministic topological execution order of stages."""
        in_deg: dict[str, int] = {name: 0 for name in self.stages}
        dependents: dict[str, list[str]] = {name: [] for name in self.stages}

        for name, stage in self.stages.items():
            deps: set[str] = set(stage.depends_on)
            for src in stage.inputs.values():
                if "." in src and "/" not in src and "#" not in src:
                    maybe_stage, maybe_out = src.split(".", 1)
                    if maybe_stage in self.stages and maybe_out in self.stages[maybe_stage].outputs:
                        deps.add(maybe_stage)
            for dep in deps:
                if dep not in self.stages:
                    raise ValueError(f"Stage '{name}' depends on unknown stage '{dep}'")
                in_deg[name] += 1
                dependents[dep].append(name)

        ready = sorted([k for k, d in in_deg.items() if d == 0])
        order: list[str] = []
        while ready:
            cur = ready.pop(0)
            order.append(cur)
            for nxt in sorted(dependents[cur]):
                in_deg[nxt] -= 1
                if in_deg[nxt] == 0:
                    ready.append(nxt)
                    ready.sort()

        if len(order) != len(self.stages):
            remaining = sorted(set(self.stages.keys()) - set(order))
            raise ValueError(f"Cycle detected in talos.yaml stage DAG involving: {remaining}")
        return order


def load_pipeline_config(path: Path) -> PipelineConfig:
    """Load and validate `talos.yaml`."""
    if not path.exists():
        raise FileNotFoundError(f"Pipeline config not found: {path}")
    raw = yaml.safe_load(path.read_text()) or {}
    return PipelineConfig.model_validate(raw)


def load_snapshot_pipeline_config(
    repo: Any,
    rev: str,
    *,
    fallback_disk: bool = False,
) -> PipelineConfig | None:
    """Load and validate `talos.yaml` from a committed snapshot, returning None if absent or invalid."""
    try:
        raw = repo.read_snapshot_file(rev, "talos.yaml")
        return PipelineConfig.model_validate(yaml.safe_load(raw.decode("utf-8")) or {})
    except (RuntimeError, ValueError, OSError, UnicodeDecodeError, yaml.YAMLError):
        if fallback_disk and (repo.root / "talos.yaml").is_file():
            try:
                return load_pipeline_config(repo.root / "talos.yaml")
            except (OSError, ValueError, yaml.YAMLError):
                return None
        return None
