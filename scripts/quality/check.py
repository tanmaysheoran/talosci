"""Check the architecture registry and the maintained source tree from the repository root."""

import argparse
import json
from collections import Counter
from pathlib import Path

import yaml
from assemble import assemble
from inventory import inventory

ROOT = Path("docs/ARCHITECTURE.yaml")


def require(condition, message):
    if not condition:
        raise SystemExit(message)


def describe(text, key):
    require(
        isinstance(text, str)
        and len(text.split()) >= 5
        and not text.lower().startswith(("todo", "tbd", "placeholder")),
        f"Describe {key}",
    )


def load(path):
    doc = yaml.safe_load(path.read_text())
    require(doc["schema_version"] == 1, f"Unknown schema in {path}")
    return doc


def validate_sites(path, actual, sites):
    expected = Counter(actual)
    require(set(sites) == set(expected), f"Review unsafe symbols in {path}: {expected}")
    for symbol, notes in sites.items():
        require(
            len(notes) == expected[symbol], f"Document each unsafe operation in {path} {symbol}"
        )
        for note in notes:
            describe(note, f"{path} {symbol}")


def validate_detail(module, info):
    path = module["path"]
    describe(module["responsibility"], path)
    for symbol in module.get("functions", []) + module.get("types", []):
        name = symbol["name"]
        require(name in info["symbols"], f"Unknown {path} {name}")
        describe(symbol["purpose"], name)
        for method in symbol.get("methods", []):
            sep = "::" if path.endswith(".rs") else "."
            key = name + sep + method["name"]
            require(key in info["symbols"], f"Unknown {path} {key}")
            describe(method["purpose"], key)


def validate(refresh):
    root = load(ROOT)
    require(root["migration_baseline"] == [], "Migration exceptions must stay empty")
    require(
        Path("site/index.html").read_bytes() == assemble(),
        "Refresh site/index.html via assemble.py",
    )
    registry = root["subsystems"]
    for flow in root["flows"].values():
        require(set(flow) <= registry.keys(), f"Unknown subsystem in {flow}")
    data = {}
    exceptions = set()
    for path, info, comments in inventory():
        require(not comments, f"{path} has explanatory comments at byte ranges {comments[:4]}")
        lines = len(Path(path).read_bytes().splitlines())
        require(lines <= 600, f"{path} has {lines} lines, limit is 600")
        if lines > 350:
            exceptions.add(path)
        data[path] = info
    covered = set()
    for name, entry in registry.items():
        doc = load(ROOT.parent / entry["document"])
        require(doc["subsystem"] == name, f"Wrong subsystem at {entry}")
        require(set(entry["dependencies"]) <= registry.keys(), f"Unknown dependency for {name}")
        describe(doc["purpose"], name)
        for test in doc["tests"]:
            require(test["path"] in data, f"Missing test {test}")
        modules = doc["sources"]
        for module in doc.get("modules", []):
            require(module["path"] in modules, f"Undeclared module in {name}")
            validate_detail(module, data[module["path"]])
        require(set(doc.get("safety", {})) <= modules.keys(), f"Stale safety entry in {name}")
        require(
            set(doc.get("length_exceptions", {})) <= modules.keys(), f"Stale exception in {name}"
        )
        require(set(doc.get("design_notes", {})) <= modules.keys(), f"Stale design notes in {name}")
        for path, purpose in modules.items():
            require(path in data and path not in covered, f"Missing or duplicate source {path}")
            describe(purpose, path)
            covered.add(path)
            info = data[path]
            validate_sites(path, info.pop("boundaries", []), doc.get("safety", {}).get(path, {}))
            reason = doc.get("length_exceptions", {}).get(path)
            if path in exceptions:
                describe(reason, f"length exception for {path}")
            else:
                require(not reason, f"Remove obsolete length exception for {path}")
        target = ROOT.parent / entry["inventory"]
        contents = "schema_version: 1\nsubsystem: " + name + "\nmodules:\n"
        for path in sorted(modules):
            contents += f"  {path}: {json.dumps(data[path], ensure_ascii=False)}\n"
        if refresh:
            target.write_text(contents)
        require(
            target.read_text() == contents, f"Stale {target}. Review changes and use --refresh."
        )
    require(
        covered == data.keys(), f"Missing architecture entries for {sorted(data.keys() - covered)}"
    )
    print(
        f"{len(covered)} files, {len(registry)} subsystems, {len(exceptions)} documented length exceptions"
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--refresh", action="store_true", help="Rewrite derived symbol and route lists only"
    )
    validate(parser.parse_args().refresh)
