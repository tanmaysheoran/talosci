# Talos LapSim

`talosci-lapsim` provides a native Rust lap-time and track simulator for Python
3.11+. It does not require the Talos VCS package. Build and install directly from
a checkout with `python -m pip install ./crates/talos-lapsim-py` (Rust and Cargo
are needed for a source build).

```bash
talos-lapsim circuits
talos-lapsim simulate - <<'JSON'
{
  "circuit": "fsae_accel_75m",
  "vehicle": {
    "mass_kg": 300,
    "tire_mu0": 1.6,
    "power_kw": 60,
    "max_wheel_force_n": 4000,
    "v_max_gear_ms": 55
  },
  "aero_map": {}
}
JSON
```

Use `circuits` (a list of names) instead of `circuit` to run a suite, or
`track_spec` to supply a custom track. `simulate` accepts a JSON file path or
standard input and prints the JSON result. The Python API exports
`builtin_circuits`, `simulate_lap`, `simulate_suite`, and `simulate_custom_track`.

Built-in tracks are compiled into the extension from the repository's
`crates/talos-lapsim/tracks` directory. See `crates/talos-lapsim/tracks/ATTRIBUTION.md` in the checkout
for track data sources and licenses.

After installing the package, run its standalone tests from the repository
root with `python -m unittest discover -s crates/talos-lapsim-py/tests`.
