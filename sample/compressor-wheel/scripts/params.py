import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
NAMES = {1: "1-hub", 2: "2-blades", 3: "3-splitters", 4: "4-drive-nose", 5: "5-backsweep"}

BASE = {
    "part_name": "compressor wheel",
    "units": "mm",
    "outlet_diameter_mm": 76,
    "inlet_diameter_mm": 52,
    "bore_diameter_mm": 8,
    "back_boss_diameter_mm": 17,
    "back_disc_rim_mm": 2.2,
    "full_blades": 0,
    "splitter_blades": 0,
    "splitter_start_fraction": 0.36,
    "backsweep_deg": 30,
    "blade_root_thickness_mm": 1.5,
    "blade_tip_thickness_mm": 0.85,
    "drive_nose": "none",
    "drive_across_flats_mm": 12.4,
    "balance_cuts": "no",
}

STEPS = {
    1: {},
    2: {"full_blades": 6},
    3: {"splitter_blades": 6},
    4: {"drive_nose": "12-point", "balance_cuts": "yes"},
    5: {"backsweep_deg": 38},
}


def parse(text):
    out = {}
    for line in text.splitlines():
        if not line.strip():
            continue
        key, value = (part.strip() for part in line.split(":", 1))
        try:
            out[key] = int(value)
        except ValueError:
            try:
                out[key] = float(value)
            except ValueError:
                out[key] = value
    return out


def folder(version):
    return ROOT / "versions" / NAMES[version]


def load(version):
    return parse((folder(version) / "wheel.yaml").read_text())


def write_all():
    values = dict(BASE)
    for version in sorted(STEPS):
        values.update(STEPS[version])
        folder(version).mkdir(parents=True, exist_ok=True)
        text = "".join(f"{key}: {value}\n" for key, value in values.items())
        (folder(version) / "wheel.yaml").write_text(text)


if __name__ == "__main__":
    write_all()
    sys.exit(0)
