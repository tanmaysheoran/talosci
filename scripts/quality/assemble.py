"""Build the static landing page from ordered source fragments."""

import argparse
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FRAGMENTS = ("header", "hero", "uses", "comparison", "workbench", "formats", "storage", "installation")


def assemble():
    return b"".join((ROOT / "site-src" / f"{name}.html").read_bytes() for name in FRAGMENTS)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--check", action="store_true")
    page = ROOT / "site/index.html"
    if parser.parse_args().check:
        if page.read_bytes() != assemble():
            raise SystemExit("Run python scripts/quality/assemble.py to refresh site/index.html")
    else:
        page.write_bytes(assemble())
