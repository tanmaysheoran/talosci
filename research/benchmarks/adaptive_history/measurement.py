import json
import re
import sqlite3
import statistics
from contextlib import closing
from hashlib import sha256
from time import perf_counter_ns, process_time_ns

from .corpus import NO_OP, input_bytes, plain_name, regular_bytes

LAZY_THRESHOLD = re.compile(r"^lazy_threshold_bytes = \d+$", re.MULTILINE)
ALWAYS_EAGER = f"lazy_threshold_bytes = {2**62}"
ENCODINGS = {"raw": ("raw-cdc",), "adaptive": ("raw-cdc", "adaptive-streams-v1")}


def timed(call, *args, **kwargs):
    start_cpu = process_time_ns()
    start = perf_counter_ns()
    value = call(*args, **kwargs)
    return value, {"wall_ns": perf_counter_ns() - start, "cpu_ns": process_time_ns() - start_cpu}


def stored_path(store, digest, suffix):
    assert re.fullmatch("[0-9a-f]{64}", digest)
    path = store / digest[:2] / digest[2:4] / (digest + suffix)
    assert not path.is_symlink() and path.is_file()
    return path


def streams(layout):
    """Split a layout's chunks into streams whose offsets each start at zero."""
    chunks = layout["chunks"]
    if layout["encoding"] == "raw-cdc":
        return [(layout["size_bytes"], chunks)]
    assert layout["encoding"] == "adaptive-streams-v1", layout["encoding"]
    parts = []
    for name in ("recipe", "framing", "content"):
        count = layout[name]["chunk_count"]
        parts.append((layout[name]["size"], chunks[:count]))
        chunks = chunks[count:]
    assert not chunks
    return parts


def layout_for(metadata, content_hash):
    with closing(
        sqlite3.connect((metadata / "index.sqlite").as_uri() + "?mode=ro", uri=True)
    ) as db:
        encoding, digest = db.execute(
            "SELECT encoding, layout_id FROM layouts WHERE content_hash = ?",
            (content_hash,),
        ).fetchone()
    path = stored_path(metadata / "store" / "objects", digest, ".json")
    data = path.read_bytes()
    layout = json.loads(data)
    assert encoding == layout["encoding"]
    assert layout["type"] == "layout" and layout["content_hash"] == content_hash
    chunks = {}
    for size, part in streams(layout):
        offset = 0
        for chunk in part:
            assert offset == chunk["offset"] and chunk["size"] > 0
            offset += chunk["size"]
            assert chunks.setdefault(chunk["hash"], chunk["size"]) == chunk["size"]
        assert offset == size
    return digest, len(data), chunks, len(layout["chunks"])


def run_history(native, repository, run_root, corpus, model, mode):
    def inspect_layout(row, seen_frames, seen_layouts):
        digest, length, chunks, occurrences = layout_for(metadata, row["content_hash"])
        new = chunks.keys() - seen_frames.keys()
        reused = chunks.keys() & seen_frames.keys()
        new_frames = {
            h: stored_path(metadata / "store" / "chunks", h, ".chk").stat().st_size for h in new
        }
        new_layout_bytes = 0 if digest in seen_layouts else length
        meta = {
            "layout_id": digest,
            "layout_bytes": length,
            "new_layout_bytes": new_layout_bytes,
            "chunks": occurrences,
            "unique_chunks": len(chunks),
            "new_chunks": len(new),
            "reused_chunks": len(reused),
            "reused_raw_bytes": sum(chunks[h] for h in reused),
            "reused_frame_bytes": sum(seen_frames[h] for h in reused),
            "new_frame_bytes": sum(new_frames.values()),
            "added_frame_plus_layout_bytes": sum(new_frames.values()) + new_layout_bytes,
        }
        seen_frames.update(new_frames)
        seen_layouts[digest] = length
        return meta

    root = run_root / plain_name(model["model"]) / mode
    root.mkdir(parents=True)
    metadata = root / ".talos"
    path = root / plain_name(model["path"])
    repo = repository.init(root, offline=True)
    assert repo.status()["offline"]
    config, replaced = LAZY_THRESHOLD.subn(
        ALWAYS_EAGER, (metadata / "config.toml").read_text(encoding="utf-8")
    )
    assert replaced == 1
    (metadata / "config.toml").write_text(config, encoding="utf-8")
    repo = repository.open(root)
    setting = {"raw": "false", "adaptive": "true"}[mode]
    repo.config_set("codec.adaptive", setting)
    repo = repository.open(root)
    assert repo._native.config_get("codec.adaptive", False) == setting

    seen_frames, seen_layouts, rows = {}, {}, []
    for rev in model["revisions"]:
        data = input_bytes(corpus, rev)
        path.write_bytes(data)
        added, add_time = timed(repo.add, [path.name])
        no_op = rev["label"] == NO_OP
        if no_op:
            status = repo.status()
            assert not added and not status["staged"]
            last = rows[-1]
            assert status["head_snapshot"] == last["snapshot"]
            assert rev["sha256"] == last["sha256"]
            row = dict(last, encoding=last["wire_encoding"])
            snapshot, commit_time = last["snapshot"], None
        else:
            (row,) = added
            assert row["path"] == path.name and row["size_bytes"] == len(data)
            assert row["encoding"] in ENCODINGS[mode] and row["hydration"] == "eager"
            snapshot, commit_time = timed(
                repo.commit, f"{len(rows) + 1}: {rev['label']}", author="CAD benchmark"
            )
            expected_parent = [rows[-1]["snapshot"]] if rows else []
            assert repo.get_snapshot(snapshot)["snapshot"]["parents"] == expected_parent
        rows.append(
            dict(
                label=rev["label"],
                sha256=rev["sha256"],
                snapshot=snapshot,
                artifact_id=row["artifact_id"],
                content_hash=row["content_hash"],
                wire_encoding=row["encoding"],
                fallback_reason=row["fallback_reason"],
                add=add_time,
                commit=commit_time,
                **inspect_layout(row, seen_frames, seen_layouts),
            )
        )

    disk_frames = {p.stem: p.stat().st_size for p in (metadata / "store" / "chunks").rglob("*.chk")}
    assert disk_frames == seen_frames
    retained_layouts = {}
    for p in (metadata / "store" / "objects").rglob("*.json"):
        if json.loads(p.read_bytes())["type"] == "layout":
            retained_layouts[p.stem] = p.stat().st_size
    assert retained_layouts == seen_layouts

    repo = repository.open(root)
    for row, rev in zip(rows, model["revisions"], strict=True):
        expected = input_bytes(corpus, rev)
        path.unlink()
        restored, row["checkout"] = timed(repo.checkout, row["snapshot"], force=True)
        assert restored == row["snapshot"], row["label"]
        workspace_bytes = regular_bytes(path)
        historical_bytes = repo.read_snapshot_file(row["snapshot"], path.name)
        assert workspace_bytes == historical_bytes == expected, row["label"]
        assert sha256(workspace_bytes).hexdigest() == row["sha256"], row["label"]
    fsck, fsck_time = timed(native.NativeRepo.fsck_json, str(root))
    fsck = json.loads(fsck)
    assert not fsck["errors"] and not fsck["deferred"], fsck
    total_frames = sum(disk_frames.values())
    total_layouts = sum(seen_layouts.values())
    assert sum(row["added_frame_plus_layout_bytes"] for row in rows) == total_frames + total_layouts
    for row in rows:
        if row["label"] == NO_OP:
            assert not row["added_frame_plus_layout_bytes"]
    return {
        "retained_frames": total_frames,
        "retained_layouts": total_layouts,
        "retained_frame_plus_layout_bytes": total_frames + total_layouts,
        "unique_chunks": len(seen_frames),
        "fsck": fsck,
        "fsck_time": fsck_time,
        "revisions": rows,
    }


def compare(model, runs):
    def per_arm(arm):
        trials = [trial[model][arm] for trial in runs]
        first = trials[0]
        phase_ms = {}
        for phase in ("add", "commit", "checkout"):
            samples = [
                row[phase]["wall_ns"] / 1e6
                for trial in trials
                for row in trial["revisions"]
                if row[phase] and (phase != "checkout" or row["label"] != NO_OP)
            ]
            phase_ms[phase] = {
                "median_ms": statistics.median(samples),
                "min_ms": min(samples),
                "max_ms": max(samples),
                "samples": len(samples),
            }
        total_key = "retained_frame_plus_layout_bytes"
        assert all(t[total_key] == first[total_key] for t in trials)
        assert all(
            [r["layout_id"] for r in t["revisions"]] == [r["layout_id"] for r in first["revisions"]]
            for t in trials
        )
        return {"frame_plus_layout_bytes": first[total_key], "phases": phase_ms}

    raw, adaptive = per_arm("raw"), per_arm("adaptive")
    for trial in runs:
        raw_rows = trial[model]["raw"]["revisions"]
        adaptive_rows = trial[model]["adaptive"]["revisions"]
        for ordinary, candidate in zip(raw_rows, adaptive_rows, strict=True):
            for identity in (
                "label",
                "sha256",
                "artifact_id",
                "content_hash",
                "fallback_reason",
            ):
                assert ordinary[identity] == candidate[identity], identity
    relative_bytes = adaptive["frame_plus_layout_bytes"] / raw["frame_plus_layout_bytes"]
    checkout_ratio = (
        adaptive["phases"]["checkout"]["median_ms"] / raw["phases"]["checkout"]["median_ms"]
    )
    variants = []
    for ordinary, candidate in zip(
        runs[0][model]["raw"]["revisions"], runs[0][model]["adaptive"]["revisions"], strict=True
    ):
        variants.append(
            {
                "label": ordinary["label"],
                "layout_changed": ordinary["layout_id"] != candidate["layout_id"],
                "encoding": candidate["wire_encoding"],
                **{
                    arm: {
                        key: row[key]
                        for key in (
                            "new_chunks",
                            "reused_chunks",
                            "reused_raw_bytes",
                            "new_frame_bytes",
                            "new_layout_bytes",
                        )
                    }
                    for arm, row in (("raw", ordinary), ("adaptive", candidate))
                },
            }
        )
    return {
        "raw": raw,
        "adaptive": adaptive,
        "relative_bytes": relative_bytes,
        "checkout_median_ratio": checkout_ratio,
        "revisions": variants,
        "retained_at_least_10_percent_less": relative_bytes <= 0.9,
        "checkout_median_within_2x": checkout_ratio <= 2,
    }
