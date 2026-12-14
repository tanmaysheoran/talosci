"""Safe AST-based declarative regression gate evaluator (PLAN.md §2.1 & §2.2).

Evaluates assertions like:
  - `metrics.watertight == true`
  - `43.0 <= metrics.front_balance_pct <= 47.0`
  - `delta.weighted_lap_time_s <= 0.0` (with `compare_to: main`)
  - `compute.atr_units <= budgets.run_max_atr_units`

Zero `eval()` — strictly whitelisted AST nodes only.
"""

from __future__ import annotations

import ast
import operator
from dataclasses import dataclass
from typing import Any

from talos_ci.pipeline.schema import BudgetsConfig, GateConfig
from talos_ci.vcs import TalosRepository


class _AttrDict(dict[str, Any]):
    """Read-only attribute access view over a flat metrics/compute/budgets dict."""

    def __getattr__(self, item: str) -> Any:
        if item.startswith("_"):
            raise AttributeError(f"Disallowed attribute '{item}'")
        if item not in self:
            raise KeyError(f"Missing field '{item}' in gate context")
        val = self[item]
        if isinstance(val, dict):
            return _AttrDict(val)
        return val


_CMP_OPS: dict[type[ast.cmpop], Any] = {
    ast.Eq: operator.eq,
    ast.NotEq: operator.ne,
    ast.Lt: operator.lt,
    ast.LtE: operator.le,
    ast.Gt: operator.gt,
    ast.GtE: operator.ge,
}

_BIN_OPS: dict[type[ast.operator], Any] = {
    ast.Add: operator.add,
    ast.Sub: operator.sub,
    ast.Mult: operator.mul,
    ast.Div: operator.truediv,
}

_UNARY_OPS: dict[type[ast.unaryop], Any] = {
    ast.UAdd: operator.pos,
    ast.USub: operator.neg,
    ast.Not: operator.not_,
}


def safe_eval_assertion(expr: str, env: dict[str, Any]) -> bool:
    """Safely evaluate a declarative gate boolean expression via a strict AST interpreter."""
    tree = ast.parse(expr, mode="eval")
    result = _eval_node(tree.body, env)
    return bool(result)


def _eval_node(node: ast.AST, env: dict[str, Any]) -> Any:
    if isinstance(node, ast.Constant):
        return node.value
    if isinstance(node, ast.Name):
        if node.id == "true":
            return True
        if node.id == "false":
            return False
        if node.id == "null":
            return None
        if node.id in env:
            val = env[node.id]
            return _AttrDict(val) if isinstance(val, dict) else val
        raise ValueError(f"Unknown identifier '{node.id}' in gate assertion")
    if isinstance(node, ast.Attribute):
        if node.attr.startswith("_"):
            raise ValueError(f"Disallowed attribute '{node.attr}' in gate assertion")
        base = _eval_node(node.value, env)
        if isinstance(base, _AttrDict):
            return getattr(base, node.attr)
        raise ValueError(f"Cannot access attribute '{node.attr}' on non-mapping object")
    if isinstance(node, ast.UnaryOp):
        op_fn = _UNARY_OPS.get(type(node.op))
        if op_fn is None:
            raise ValueError(f"Disallowed unary operator {type(node.op).__name__}")
        return op_fn(_eval_node(node.operand, env))
    if isinstance(node, ast.BinOp):
        op_fn = _BIN_OPS.get(type(node.op))
        if op_fn is None:
            raise ValueError(f"Disallowed binary operator {type(node.op).__name__}")
        return op_fn(_eval_node(node.left, env), _eval_node(node.right, env))
    if isinstance(node, ast.BoolOp):
        if isinstance(node.op, ast.And):
            for v in node.values:
                if not bool(_eval_node(v, env)):
                    return False
            return True
        if isinstance(node.op, ast.Or):
            for v in node.values:
                if bool(_eval_node(v, env)):
                    return True
            return False
        raise ValueError(f"Disallowed boolean operator {type(node.op).__name__}")
    if isinstance(node, ast.Compare):
        left = _eval_node(node.left, env)
        for op, comp in zip(node.ops, node.comparators, strict=True):
            op_fn = _CMP_OPS.get(type(op))
            if op_fn is None:
                raise ValueError(f"Disallowed comparison operator {type(op).__name__}")
            right = _eval_node(comp, env)
            if not op_fn(left, right):
                return False
            left = right
        return True
    raise ValueError(f"Disallowed AST construct '{type(node).__name__}' in gate assertion")


@dataclass
class GateEvalResult:
    name: str
    stage: str
    severity: str
    expression: str
    status: str  # "pass" | "warn" | "fail" | "skipped"
    compare_to: str | None = None
    detail: str = ""

    def to_dict(self) -> dict[str, Any]:
        return {
            "name": self.name,
            "stage": self.stage,
            "severity": self.severity,
            "expression": self.expression,
            "status": self.status,
            "compare_to": self.compare_to,
            "detail": self.detail,
        }


def _compute_numeric_deltas(
    current: dict[str, Any],
    baseline: dict[str, Any],
) -> dict[str, float]:
    deltas: dict[str, float] = {}
    for k, cur_v in current.items():
        base_v = baseline.get(k)
        if (
            isinstance(cur_v, (int, float))
            and not isinstance(cur_v, bool)
            and isinstance(base_v, (int, float))
            and not isinstance(base_v, bool)
        ):
            deltas[k] = round(float(cur_v) - float(base_v), 6)
    return deltas


def evaluate_gates(
    repo: TalosRepository,
    gates: list[GateConfig],
    stage_metrics: dict[str, dict[str, Any]],
    pipeline_compute: dict[str, Any],
    budgets: BudgetsConfig,
) -> tuple[list[GateEvalResult], dict[str, int]]:
    """Evaluate all declarative gates and return `(results, GateSummary)`."""
    results: list[GateEvalResult] = []
    passed = 0
    warned = 0
    failed = 0

    baseline_cache: dict[str, dict[str, dict[str, Any]]] = {}

    def get_baseline_stage_metrics(rev: str, stage: str) -> dict[str, Any] | None:
        if rev not in baseline_cache:
            try:
                derivs = repo.snapshot_derivations(rev)
            except RuntimeError:
                baseline_cache[rev] = {}
            else:
                by_stage: dict[str, dict[str, Any]] = {}
                for item in derivs:
                    d = item["derivation"]
                    by_stage[d["stage"]] = d.get("metrics", {})
                baseline_cache[rev] = by_stage
        return baseline_cache[rev].get(stage)

    budgets_dict = budgets.model_dump()

    for gate in gates:
        cur_metrics = stage_metrics.get(gate.stage, {}) if gate.stage != "pipeline" else {}
        delta_dict: dict[str, float] = {}

        if gate.compare_to is not None:
            base_metrics = get_baseline_stage_metrics(gate.compare_to, gate.stage)
            if base_metrics is None:
                results.append(
                    GateEvalResult(
                        name=gate.name,
                        stage=gate.stage,
                        severity=gate.severity,
                        expression=gate.assert_expr,
                        status="skipped",
                        compare_to=gate.compare_to,
                        detail=f"baseline '{gate.compare_to}' has no derivation for stage '{gate.stage}' yet",
                    )
                )
                continue
            delta_dict = _compute_numeric_deltas(cur_metrics, base_metrics)

        env = {
            "metrics": cur_metrics,
            "delta": delta_dict,
            "compute": pipeline_compute,
            "budgets": budgets_dict,
        }

        try:
            ok = safe_eval_assertion(gate.assert_expr, env)
        except (KeyError, ValueError, AttributeError) as exc:
            ok = False
            detail = f"evaluation error: {exc}"
        else:
            if gate.compare_to is not None and delta_dict:
                summary_bits = ", ".join(
                    f"delta.{k}={v:+.4f}" for k, v in sorted(delta_dict.items())[:3]
                )
                detail = f"vs {gate.compare_to}: {summary_bits}"
            else:
                detail = "assertion satisfied" if ok else f"failed: {gate.assert_expr}"

        if ok:
            status = "pass"
            passed += 1
        elif gate.severity == "warn":
            status = "warn"
            warned += 1
        else:
            status = "fail"
            failed += 1

        results.append(
            GateEvalResult(
                name=gate.name,
                stage=gate.stage,
                severity=gate.severity,
                expression=gate.assert_expr,
                status=status,
                compare_to=gate.compare_to,
                detail=detail,
            )
        )

    summary = {"passed": passed, "warned": warned, "failed": failed}
    return results, summary
