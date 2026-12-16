"""Tests for the installed standalone wheel; no VCS package needed."""

import json
import subprocess
import sys
import unittest

try:
    from talos_lapsim import builtin_circuits, simulate_custom_track, simulate_lap, simulate_suite
except ModuleNotFoundError as exc:
    if exc.name != "talos_lapsim":
        raise
    raise unittest.SkipTest("install talosci-lapsim before testing the standalone package") from exc


VEHICLE = {
    "mass_kg": 300.0,
    "tire_mu0": 1.6,
    "power_kw": 60.0,
    "max_wheel_force_n": 4000.0,
    "v_max_gear_ms": 55.0,
}
CIRCUIT = "fsae_accel_75m"


class StandaloneLapSimTests(unittest.TestCase):
    def test_builtin_lap_and_suite(self):
        self.assertIn(CIRCUIT, builtin_circuits())
        result = simulate_lap(CIRCUIT, VEHICLE, {})
        self.assertGreater(result["lap_time_s"], 0)
        self.assertEqual(simulate_suite([CIRCUIT], VEHICLE, {}), [result])

    def test_custom_track(self):
        track = {
            "name": "Custom straight",
            "category": "test",
            "closed_loop": False,
            "standing_start": True,
            "segments": [{"type": "straight", "length_m": 75.0}],
        }
        result = simulate_custom_track(track, VEHICLE, {})
        self.assertGreater(result["lap_time_s"], 0)

    def test_cli_without_vcs_import(self):
        cli = [
            sys.executable,
            "-c",
            (
                "import runpy, sys; "
                "sys.modules['talos_ci'] = None; "
                "runpy.run_module('talos_lapsim', run_name='__main__')"
            ),
        ]
        help_result = subprocess.run([*cli, "--help"], capture_output=True, text=True, check=True)
        self.assertIn("simulate", help_result.stdout)
        listing = subprocess.run([*cli, "circuits"], capture_output=True, text=True, check=True)
        self.assertEqual(listing.stdout.splitlines(), builtin_circuits())
        result = subprocess.run(
            [*cli, "simulate", "-"],
            input=json.dumps({"circuit": CIRCUIT, "vehicle": VEHICLE}),
            capture_output=True,
            text=True,
            check=True,
        )
        self.assertEqual(json.loads(result.stdout), simulate_lap(CIRCUIT, VEHICLE, {}))
