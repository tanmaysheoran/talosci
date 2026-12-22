import tomllib
from pathlib import Path

import talos_ci

PROJECT = Path(__file__).resolve().parents[1] / "pyproject.toml"


def test_rust_pyo3_roundtrip() -> None:
    version = tomllib.loads(PROJECT.read_text())["project"]["version"]
    assert talos_ci.__version__ == talos_ci.core_version() == version
    assert (
        talos_ci.blake3_hex(b"")
        == "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262"
    )
    assert len(talos_ci.blake3_hex(b"talosci-rear-wing")) == 64


def test_derivation_key_matches_recorded_history() -> None:
    inputs = {"a": "00" * 32}
    k1 = talos_ci.derivation_key("lap_sim", inputs, {"z": 1, "a": [2, 3]}, "lapsim:v0.1")
    k2 = talos_ci.derivation_key("lap_sim", inputs, {"a": [2, 3], "z": 1}, "lapsim:v0.1")
    assert k1 == k2 == "8a6675ec54a2824deaaa2d5d189b0482c44e04fedca89dd2cd7ff94c5c962d77"
    assert talos_ci.derivation_key("lap_sim", inputs, {"z": 1, "a": [2, 3]}, "lapsim:v0.2") != k1
