"""Command-line interface for the standalone Talos lap-time simulator."""

import argparse
import json
import sys
from pathlib import Path
from typing import Any

from . import builtin_circuits, simulate_custom_track, simulate_lap, simulate_suite


def _simulate(spec: dict[str, Any]) -> dict[str, Any] | list[dict[str, Any]]:
    if not isinstance(spec, dict):
        raise TypeError("simulation input must be a JSON object")
    routes = [name for name in ("circuit", "circuits", "track_spec") if name in spec]
    if len(routes) != 1:
        raise ValueError("provide exactly one of circuit, circuits, or track_spec")

    vehicle = spec.get("vehicle")
    aero_map = spec.get("aero_map", {})
    if not isinstance(vehicle, dict) or not isinstance(aero_map, dict):
        raise TypeError("vehicle and aero_map must be JSON objects")

    route = routes[0]
    if route == "circuit":
        return simulate_lap(spec[route], vehicle, aero_map)
    if route == "circuits":
        return simulate_suite(spec[route], vehicle, aero_map)
    return simulate_custom_track(spec[route], vehicle, aero_map)


def main(argv: list[str] | None = None) -> None:
    """List circuits or simulate from a JSON request."""
    parser = argparse.ArgumentParser(prog="talos-lapsim", description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("circuits", help="list built-in circuits")
    simulate = commands.add_parser("simulate", help="run a simulation from JSON")
    simulate.add_argument(
        "request", nargs="?", default="-", help="JSON file (default: - for stdin)"
    )
    args = parser.parse_args(argv)

    if args.command == "circuits":
        print("\n".join(builtin_circuits()))
        return

    try:
        if args.request == "-":
            request = json.load(sys.stdin)
        else:
            with Path(args.request).open(encoding="utf-8") as source:
                request = json.load(source)
        result = _simulate(request)
    except (OSError, ValueError, TypeError, RuntimeError) as exc:
        simulate.error(str(exc))
    json.dump(result, sys.stdout, indent=2)
    print()


if __name__ == "__main__":
    main()
