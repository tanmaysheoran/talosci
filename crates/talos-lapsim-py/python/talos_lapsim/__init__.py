"""Standalone Python interface to the Talos lap-time simulator."""

import json
from typing import Any

from . import _lapsim_native as _native

__all__ = [
    "builtin_circuits",
    "simulate_custom_track",
    "simulate_lap",
    "simulate_suite",
]


def builtin_circuits() -> list[str]:
    """List the built-in circuit names."""
    return _native.builtin_circuits()


def simulate_lap(
    circuit: str,
    vehicle: dict[str, Any],
    aero_map: dict[str, Any],
) -> dict[str, Any]:
    """Simulate a lap on a built-in circuit."""
    return json.loads(
        _native.simulate_lap_json(circuit, json.dumps(vehicle), json.dumps(aero_map))
    )


def simulate_suite(
    circuits: list[str],
    vehicle: dict[str, Any],
    aero_map: dict[str, Any],
) -> list[dict[str, Any]]:
    """Simulate a lap for each named circuit, in order."""
    return json.loads(
        _native.simulate_suite_json(circuits, json.dumps(vehicle), json.dumps(aero_map))
    )


def simulate_custom_track(
    track_spec: dict[str, Any],
    vehicle: dict[str, Any],
    aero_map: dict[str, Any],
) -> dict[str, Any]:
    """Simulate a lap on a track described by an OpenAeroSim track specification."""
    return json.loads(
        _native.simulate_custom_track_json(
            json.dumps(track_spec), json.dumps(vehicle), json.dumps(aero_map)
        )
    )
