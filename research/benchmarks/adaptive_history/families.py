import argparse
import json
from pathlib import Path

from .benchmark import SOURCE_DIR, run_study, sha256_file
from .corpus import plain_name, regular_bytes, verify_sha
from .step_edits import history

MANIFEST = SOURCE_DIR / "families.json"


def revisions(model, inputs):
    """Yield each revision's label and bytes. Controlled STEP histories start from one file."""
    pins = model["revisions"]
    if model["history"] == "controlled":
        versions = history(regular_bytes(inputs / plain_name(model["file"])))
    else:
        assert model["history"] in ("recorded", "prepared", "single")
        versions = ((pin["label"], regular_bytes(inputs / plain_name(pin["file"]))) for pin in pins)
    for pin, (label, data) in zip(pins, versions, strict=True):
        assert pin["label"] == label
        verify_sha(data, {"file": model["model"], **pin})
        yield pin, data


def prepare(models, inputs, corpus):
    """Write every pinned revision into the corpus."""
    corpus.mkdir(mode=0o700)
    prepared = []
    for model in models:
        name, suffix = plain_name(model["model"]), Path(model["path"]).suffix
        rows = []
        for index, (pin, data) in enumerate(revisions(model, inputs), 1):
            filename = f"{name}-{index}{suffix}"
            with (corpus / filename).open("xb") as stream:
                stream.write(data)
            row = {key: pin[key] for key in ("label", "bytes", "sha256")}
            rows.append({**row, "file": filename})
        prepared.append({"model": name, "path": model["path"], "revisions": rows})
    return {"models": prepared}


def summarize(models, report):
    def ratio(revision):
        adaptive, raw = (
            revision[arm]["new_frame_bytes"] + revision[arm]["new_layout_bytes"]
            for arm in ("adaptive", "raw")
        )
        return adaptive / raw

    rows = []
    for model in models:
        result = report["comparison"][model["model"]]
        arms = {arm: result[arm] for arm in ("raw", "adaptive")}
        rows.append(
            {
                "family": model["family"],
                "model": model["model"],
                "history": model["history"],
                "revisions": len(model["revisions"]),
                "input_bytes": sum(revision["bytes"] for revision in model["revisions"]),
                "stored_bytes": {arm: arms[arm]["frame_plus_layout_bytes"] for arm in arms},
                "relative_bytes": result["relative_bytes"],
                "first_save_relative_bytes": ratio(result["revisions"][0]),
                "median_ms": {
                    phase: {arm: arms[arm]["phases"][phase]["median_ms"] for arm in arms}
                    for phase in ("add", "checkout")
                },
                "checkout_median_ratio": result["checkout_median_ratio"],
                "encodings": sorted({row["encoding"] for row in result["revisions"]}),
            }
        )
    return {
        "schema": 1,
        "label": report["label"],
        "pairs": report["requested_pairs"],
        "system": report["system"],
        "machine": report["machine"],
        "rayon_threads": report["rayon_threads"],
        "native": report["native"],
        "script_sha256": report["script_sha256"]
        | {name: sha256_file(SOURCE_DIR / name) for name in ("families.py", "step_edits.py")},
        "models": rows,
    }


def main():
    parser = argparse.ArgumentParser(
        description="Compare adaptive and ordinary storage on pinned histories of each file family."
    )
    parser.add_argument("--inputs", type=Path, required=True, help="Directory of acquired files.")
    parser.add_argument(
        "--scratch", type=Path, required=True, help="Existing work directory outside the checkout."
    )
    parser.add_argument("--label", required=True)
    parser.add_argument("--pairs", type=int, choices=range(1, 7), default=3)
    parser.add_argument("--family", action="append", help="Limit the run to this family.")
    args = parser.parse_args()
    models = json.loads(MANIFEST.read_text(encoding="utf-8"))
    models = [model for model in models if not args.family or model["family"] in args.family]
    destination, report = run_study(
        models, args.inputs, args.scratch, pairs=args.pairs, label=args.label, prepare=prepare
    )
    summary = summarize(models, report)
    destination.with_name("summary.json").write_text(
        json.dumps(summary, indent=2) + "\n", encoding="utf-8"
    )
    for row in summary["models"]:
        saved, first = 1 - row["relative_bytes"], row["first_save_relative_bytes"] - 1
        restore = row["checkout_median_ratio"]
        print(
            f"{row['model']}: saved {saved:.1%}; first save {first:+.1%}; checkout {restore:.2f}x"
        )


if __name__ == "__main__":
    main()
