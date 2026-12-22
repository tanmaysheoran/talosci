"""Printable design evidence pack supplied by an installed report plugin."""

from __future__ import annotations

from talos_ci.report.builder import report_generator
from talos_ci.vcs import TalosRepository


def generate_fsae_design_html(
    repo: TalosRepository,
    base_ref: str,
    head_ref: str,
) -> str:
    """Render a standalone printable HTML/PDF Formula Student Design Event evidence pack."""
    return report_generator("fsae_design_html")(repo, base_ref, head_ref)
