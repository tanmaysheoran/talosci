"""Engineering diff analysis, gate diagnosis, and Markdown/FSAE review report builder."""

from talos_ci.report.analysis import (
    build_audit_summary,
    build_dag_view,
    build_enriched_diff,
    explain_gate_failures,
)
from talos_ci.report.builder import generate_review_report
from talos_ci.report.html_pack import generate_fsae_design_html

__all__ = [
    "build_audit_summary",
    "build_dag_view",
    "build_enriched_diff",
    "explain_gate_failures",
    "generate_fsae_design_html",
    "generate_review_report",
]
