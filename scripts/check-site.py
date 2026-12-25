#!/usr/bin/env python3
"""Verify showcase website assets, JS syntax, the installer, and README local links."""

from __future__ import annotations

import re
import subprocess
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SITE = ROOT / "site"


def fail(msg: str) -> None:
    print(f"ERROR: {msg}", file=sys.stderr)
    sys.exit(1)


def check_site_assets() -> None:
    index = SITE / "index.html"
    if not index.is_file():
        fail("site/index.html is missing")

    html = index.read_text(encoding="utf-8")
    attrs = re.findall(r'(?:href|src|data-model|data-change)="([^"]+)"', html)
    for srcset in re.findall(r'srcset="([^"]+)"', html):
        attrs += [candidate.split()[0] for candidate in srcset.split(",")]
    referenced: set[Path] = set()

    for ref in attrs:
        if ref.startswith(("http://", "https://", "#", "mailto:", "data:")):
            continue
        clean = ref.split("#", 1)[0].split("?", 1)[0]
        target = (SITE / clean).resolve()
        if target.is_dir():
            target = target / "index.html"
        if not target.is_file():
            fail(f"Broken local reference in site/index.html: {ref}")
        referenced.add(target)

    for script in sorted(target for target in referenced if target.suffix == ".js"):
        pending = [script]
        while pending:
            module = pending.pop()
            if module.name.endswith(".min.js"):
                continue
            source = module.read_text(encoding="utf-8")
            for ref in re.findall(r"""(?:from|import)\s*\(?\s*["'](\.[^"']+)["']""", source):
                target = (module.parent / ref).resolve()
                if not target.is_file():
                    fail(f"Broken import in {module.relative_to(ROOT)}: {ref}")
                if target not in referenced:
                    referenced.add(target)
                    pending.append(target)

    for folder in ("styles", "scripts", "models", "vendor"):
        dir_path = SITE / folder
        if not dir_path.is_dir():
            fail(f"Expected site/{folder}/ directory is missing")
        for asset in sorted(dir_path.rglob("*")):
            if asset.suffix == ".txt" or asset.stat().st_size == 0:
                continue
            if asset.is_file() and asset.resolve() not in referenced:
                fail(f"Unused file in site/: {asset.relative_to(ROOT)}")

    scripts = sorted((SITE / "scripts").glob("*.js"))
    if not scripts:
        fail("No scripts found in site/scripts/")
    for script in scripts:
        source = script.read_text(encoding="utf-8")
        kind = "module" if re.search(r"^(?:import|export) ", source, re.MULTILINE) else "commonjs"
        res = subprocess.run(
            ["node", f"--input-type={kind}", "--check"],
            input=source, check=False, capture_output=True, text=True,
        )
        if res.returncode != 0:
            fail(f"JS syntax error in {script.relative_to(ROOT)}:\n{res.stderr}")


def check_installer() -> None:
    script = SITE / "install.sh"
    res = subprocess.run(["sh", "-n", str(script)], check=False, capture_output=True, text=True)
    if res.returncode != 0:
        fail(f"Syntax error in site/install.sh:\n{res.stderr}")

    project = tomllib.loads((ROOT / "pyproject.toml").read_text(encoding="utf-8"))["project"]
    extras = set(project["optional-dependencies"])
    listed = re.search(r'^EXTRAS="([^"]+)"', script.read_text(encoding="utf-8"), re.MULTILINE)
    if not listed or set(listed[1].split()) != extras:
        fail("EXTRAS in site/install.sh does not match the extras in pyproject.toml")
    html = (SITE / "index.html").read_text(encoding="utf-8")
    if set(re.findall(r'<input type="checkbox" value="([^"]+)"', html)) | {"all"} != extras:
        fail("Components in site/index.html do not match the extras in pyproject.toml")


def check_readme_links() -> None:
    readme = ROOT / "README.md"
    text = readme.read_text(encoding="utf-8")
    refs = re.findall(r'(?:href|src)="([^"]+)"|\]\(([^)]+)\)', text)
    for html_ref, md_ref in refs:
        ref = html_ref or md_ref
        if not ref or ref.startswith(("http://", "https://", "#", "mailto:")):
            continue
        clean = ref.split("#", 1)[0].split("?", 1)[0]
        if not clean:
            continue
        target = (ROOT / clean).resolve()
        if not target.exists():
            fail(f"Broken local link in README.md: {ref}")


def main() -> None:
    check_site_assets()
    check_installer()
    check_readme_links()
    print("OK: site/ assets, JS syntax, installer, and README.md links verified.")


if __name__ == "__main__":
    main()
