import argparse
import json
from hashlib import sha256
from pathlib import Path
from tempfile import TemporaryDirectory

from .archives import assemble, read_archive, wire_records
from .benchmark import CHECKOUT, SOURCE_DIR, isolated_environment, paired_runs, sha256_file
from .corpus import input_bytes, prepare, verify_inputs


def sequences(corpus, model):
    original, _, edit, reordered, _ = model["revisions"]
    base = input_bytes(corpus, original)
    records, directory, comment = wire_records(base)
    order = list(reversed(records))
    reverse = assemble(records, directory, comment, order)
    after = wire_records(reverse)[0]
    assert list(after) == order and after == records
    assert read_archive(reverse) == read_archive(base)
    filename = model["model"] + "-reverse.3mf"
    with (corpus / filename).open("xb") as stream:
        stream.write(reverse)
    direct = {
        "file": filename,
        "bytes": len(reverse),
        "sha256": sha256(reverse).hexdigest(),
        "label": "original-reversed",
    }
    for variant, revisions in (
        ("reverse-only", [original, direct]),
        ("combined", [original, reordered]),
        ("separate", [original, edit, reordered]),
    ):
        yield {
            "model": model["model"] + "-" + variant,
            "path": model["path"],
            "revisions": revisions,
        }


def storage_rows(arm):
    fields = (
        "label",
        "sha256",
        "artifact_id",
        "layout_id",
        "new_frame_bytes",
        "new_layout_bytes",
        "added_frame_plus_layout_bytes",
        "reused_chunks",
        "reused_raw_bytes",
    )
    return [{key: row[key] for key in fields} for row in arm["revisions"]]


def replay(sources, originals, scratch, pairs=3):
    if not __debug__:
        raise RuntimeError("Run with Python assertions enabled.")
    originals = originals.resolve(strict=True)
    scratch = scratch.resolve(strict=True)
    assert sources and all(s["history_mode"] == "controlled" for s in sources)
    assert 1 <= pairs <= 6
    assert not scratch.is_relative_to(CHECKOUT) and not scratch.is_relative_to(originals)
    with TemporaryDirectory(dir=scratch) as tmp:
        work = Path(tmp)
        corpus = work / "corpus"
        manifest = prepare(sources, originals, corpus)
        trials = [seq for m in manifest["models"] for seq in sequences(corpus, m)]
        plan = {"models": trials}
        results = {"runs": []}
        with isolated_environment(work):
            from talos_ci import _native
            from talos_ci.vcs import TalosRepository

            native = Path(_native.__file__).resolve()
            digest = sha256_file(native)
            paired_runs(_native, TalosRepository, work, corpus, plan, pairs, results)
            assert sha256_file(native) == digest
        verify_inputs(corpus, plan)

    histories = {}
    for trial in results["runs"]:
        for name, arms in trial.items():
            rows = {mode: storage_rows(arm) for mode, arm in arms.items()}
            for a, b in zip(rows["raw"], rows["adaptive"], strict=True):
                assert a["artifact_id"] == b["artifact_id"] and a["sha256"] == b["sha256"]
            assert histories.setdefault(name, rows) == rows
    for source in sources:
        name = source["model"]
        together = histories[name + "-combined"]
        apart = histories[name + "-separate"]
        for mode in together:
            assert together[mode][-1]["artifact_id"] == apart[mode][-1]["artifact_id"]
            assert together[mode][-1]["sha256"] == apart[mode][-1]["sha256"]
    return {
        "schema": 1,
        "pairs": pairs,
        "native_sha256": digest,
        "zlib": manifest["zlib"],
        "script_sha256": {
            path: sha256_file(SOURCE_DIR / path)
            for path in ("reorder.py", "archives.py", "corpus.py", "benchmark.py", "measurement.py")
        },
        "histories": histories,
    }


def main():
    parser = argparse.ArgumentParser(
        description="Measure the effect of a separate XML edit on 3MF reuse."
    )
    parser.add_argument("--originals", type=Path, required=True)
    parser.add_argument("--scratch", type=Path, required=True)
    args = parser.parse_args()
    sources = json.loads((SOURCE_DIR / "sources.json").read_text(encoding="utf-8"))
    controlled = [s for s in sources if s["history_mode"] == "controlled"]
    print(json.dumps(replay(controlled, args.originals, args.scratch), indent=2))


if __name__ == "__main__":
    main()
