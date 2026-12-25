import argparse
import json
import zlib
from collections import Counter
from hashlib import sha256
from pathlib import Path
from tempfile import TemporaryDirectory

from .benchmark import CHECKOUT, SOURCE_DIR, isolated_environment, sha256_file
from .corpus import input_bytes, plain_name
from .families import MANIFEST, prepare
from .measurement import ALWAYS_EAGER, LAZY_THRESHOLD, layout_for, stored_path
from .reader import restore


def describe(form):
    if form == 0:
        return "unchanged"
    return f"{form & ~1}-byte planes" + (" with differences" if form & 1 else "")


def replay(repository, root, corpus, model):
    """Save every revision, then rebuild each one from the stored objects alone."""
    root.mkdir()
    metadata, path = root / ".talos", root / plain_name(model["path"])
    repository.init(root, offline=True)
    config = metadata / "config.toml"
    text, replaced = LAZY_THRESHOLD.subn(ALWAYS_EAGER, config.read_text(encoding="utf-8"))
    assert replaced == 1
    config.write_text(text, encoding="utf-8")
    repo = repository.open(root)
    repo.config_set("codec.adaptive", "true")
    repo = repository.open(root)
    hashes = []
    for revision in model["revisions"]:
        path.write_bytes(input_bytes(corpus, revision))
        added = repo.add([path.name])
        if added:
            hashes.append(added[0]["content_hash"])
            repo.commit(revision["label"], author="CAD benchmark")
        else:
            hashes.append(hashes[-1])
    del repo
    rows = []
    for revision, content_hash in zip(model["revisions"], hashes, strict=True):
        digest = layout_for(metadata, content_hash)[0]
        layout = json.loads(
            stored_path(metadata / "store" / "objects", digest, ".json").read_bytes()
        )
        data, produced, arranged = restore(metadata / "store", layout)
        assert sha256(data).hexdigest() == revision["sha256"], revision["label"]
        forms = Counter()
        for form, size in arranged.items():
            forms[describe(form)] += size
        rows.append(
            {
                "label": revision["label"],
                "bytes": len(data),
                "encoding": layout["encoding"],
                "recipe_bytes": layout.get("recipe", {}).get("size", 0),
                "framing_bytes": layout.get("framing", {}).get("size", 0),
                "produced_by": dict(produced),
                "content_bytes_by_form": dict(sorted(forms.items())),
            }
        )
    return rows


def study(models, inputs, scratch):
    if not __debug__:
        raise RuntimeError("Run this verification with Python assertions enabled.")
    inputs, scratch = inputs.resolve(strict=True), scratch.resolve(strict=True)
    scripts = {name: sha256_file(SOURCE_DIR / name) for name in ("contents.py", "reader.py")}
    assert not scratch.is_relative_to(CHECKOUT) and not scratch.is_relative_to(inputs)
    with TemporaryDirectory(dir=scratch) as temp:
        work = Path(temp)
        corpus = work / "corpus"
        manifest = prepare(models, inputs, corpus)
        with isolated_environment(work):
            from talos_ci import _native
            from talos_ci.vcs import TalosRepository

            results = {
                model["model"]: replay(TalosRepository, work / model["model"], corpus, model)
                for model in manifest["models"]
            }
            native = sha256_file(Path(_native.__file__))
    return {
        "schema": 1,
        "native_sha256": native,
        "zlib": zlib.ZLIB_RUNTIME_VERSION,
        "script_sha256": scripts,
        "restored": sum(len(rows) for rows in results.values()),
        "models": results,
    }


def main():
    parser = argparse.ArgumentParser(
        description="Rebuild stored histories with an independent reader and count what each step produced."
    )
    parser.add_argument("--inputs", type=Path, required=True, help="Directory of acquired files.")
    parser.add_argument("--scratch", type=Path, required=True)
    parser.add_argument("--family", action="append", help="Limit the run to this family.")
    args = parser.parse_args()
    models = json.loads(MANIFEST.read_text(encoding="utf-8"))
    models = [model for model in models if not args.family or model["family"] in args.family]
    print(json.dumps(study(models, args.inputs, args.scratch), indent=2))


if __name__ == "__main__":
    main()
