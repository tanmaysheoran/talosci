"""Build the printable charts and the data behind the interactive paper."""

import argparse
import json
from html import escape
from pathlib import Path
from statistics import median

ROOT = Path(__file__).resolve().parent
METHODS = {
    "polymesh_points": "Geometry-aware delta",
    "fastcdc+zstd3": "FastCDC",
    "byte-shuffle+zstd3": "Shuffle + Zstd-3",
    "same-index-xor-shuffle+zstd3": "Index XOR",
    "gzip-6": "Gzip-6",
    "zstd-3": "Zstd-3",
    "zstd-9": "Zstd-9",
    "zstd-19": "Zstd-19",
    "xz-6": "XZ-6",
    "lz4": "LZ4-1",
    "bsdiff": "bsdiff",
    "xdelta3": "xdelta3",
}
CASES = {
    "local": "Local edit",
    "perm1": "1% reordered",
    "perm5": "5% reordered",
    "permuted10": "10% reordered",
    "perm25": "25% reordered",
    "perm50": "50% reordered",
    "perm75": "75% reordered",
    "permuted": "100% reordered",
    "unrelated": "Unrelated points",
}
DELTA = METHODS["polymesh_points"]
CDC = METHODS["fastcdc+zstd3"]
ZSTD = METHODS["zstd-3"]


def read(name):
    return json.loads((ROOT / (name + ".json")).read_text())


def controls():
    files = read("datasets/inputs")["files"]
    trials = {label: {} for label in CASES.values()}
    for source in ("results/geometry", "results/baselines"):
        for row in read(source)["rows"]:
            file = files[row["case"]]
            assert row["verified"] and len(row["trials"]) == 3
            assert file["sha256"] == row.get("target_sha256", row.get("input_sha256"))
            sample = file["bytes"] / 1e6
            trials[CASES[row["case"]]][METHODS[row["method"]]] = {
                "bytes": row["bytes"],
                "encode": round(sample / row["encode_s"], 5),
                "decode": round(sample / row["decode_s"], 5),
                "memory": row["rss_kib"] / 1024,
            }
    assert sum(map(len, trials.values())) == 68
    return trials, files["permuted"]["bytes"]


def overview(windsor, size):
    full, repo = read("results/full"), read("results/drivaer")
    assert full["verified"] and len(full["target"]) == repo["vcs"]["verified_files"]
    rows = []

    def add(image, name, scope, raw, methods):
        rows.append({"image": image, "name": name, "scope": scope, "raw": raw, "methods": methods})

    target = full["target"].values()
    add(
        "drivaer",
        "DrivAer",
        "Coarse · 7 files",
        sum(v["size"] for v in target),
        {
            ZSTD: sum(v["zstd3"] for v in target),
            CDC: repo["fastcdc"]["target_frames"],
            DELTA: repo["vcs"]["target_frames"],
        },
    )
    mesh = read("results/scale")["results"]
    for key, image, name, scope in [
        ("drivaer_medium_prefix", "medium", "DrivAer", "Medium · 3.08% of points"),
        ("tmr_bump_points", "nasa-points", "NASA channel", "Repacked coordinates"),
        ("tmr_bump_ugrid_raw", "nasa-grid", "NASA channel", "Complete UGRID"),
    ]:
        trial = mesh[key]
        expected = trial["inputs"]["target"]
        zstd, cdc = trial["zstd3"]["target"], trial["fastcdc"]["target"]
        assert zstd["restored"] == cdc["restored"] == expected
        methods = {ZSTD: zstd["frame"]["bytes"], CDC: cdc["new_framed_bytes"]}
        if "native_points" in trial:
            native = trial["native_points"]
            shuffle = trial["standalone_byte_shuffle_zstd3"]["target"]
            xor = trial["same_label_xor_byte_shuffle_zstd3"]
            assert native["restored"] == shuffle["restored"] == xor["restored"] == expected
            methods[DELTA] = native["patch"]["bytes"]
            methods[METHODS["byte-shuffle+zstd3"]] = shuffle["frame"]["bytes"]
            methods[METHODS["same-index-xor-shuffle+zstd3"]] = xor["patch"]["bytes"]
        add(image, name, scope, expected["bytes"], methods)
    add(
        "windsor",
        "Windsor",
        "100% reordered",
        size,
        {method: data["bytes"] for method, data in windsor.items()},
    )
    labels = {
        "formula-solidworks": ("formula-sw", "Formula 1000", "SolidWorks · 441 files"),
        "formula-step-release": ("formula-step", "Formula 1000", "STEP · 37 files"),
        "perrinn-unity-v2": ("perrinn-fbx", "PERRINN 424", "Blender + FBX · 4 files"),
        "perrinn-airshaper-2023": ("perrinn-stl", "PERRINN 424", "STL · snapshot only"),
    }
    for item in read("results/vehicles")["results"]:
        assert item["fresh_target_and_zstd_verified"]
        fresh = item["fresh_target"]["framed_chunk_bytes"]
        methods = {ZSTD: item["zstd3_independent_file_bytes"], CDC: fresh}
        if "base" in item:
            assert item["base_and_paired_target_verified"]
            methods[CDC] = item["target_added_to_base"]["framed_chunk_bytes"]
            methods[f"{CDC} (fresh)"] = fresh
        add(*labels[item["id"]], item["target_raw_bytes"], methods)
    return rows


def workflow_rates(models):
    observations = read("results/workflows")["results"]
    coarse = read("results/drivaer")["vcs"]
    windsor = next(
        row
        for row in read("results/geometry")["rows"]
        if row["method"] == "polymesh_points" and row["case"] == "permuted"
    )
    targets = {
        "medium": ("drivaer_medium_prefix", "DrivAer prefix"),
        "nasa-points": ("tmr_bump_points", "NASA coordinates"),
        "nasa-grid": ("tmr_bump_ugrid_raw", "NASA UGRID"),
        "formula-sw": ("formula-solidworks", "Formula 1000 · SolidWorks"),
        "formula-step": ("formula-step-release", "Formula 1000 · STEP"),
        "perrinn-fbx": ("perrinn-unity-v2", "PERRINN · Unity"),
        "perrinn-stl": ("perrinn-airshaper-2023", "PERRINN · STL"),
    }
    paths = {
        "points": f"{DELTA} · points",
        "repository": f"{CDC} · VCS",
        "chunks": f"{CDC} · chunk store",
    }
    rates = []
    for model in models:
        image = model["image"]
        if image == "drivaer":
            name, route = "DrivAer coarse", f"{DELTA} · VCS¹"
            write, restore = coarse["add_s"], coarse["checkout_s"]
        elif image == "windsor":
            name, route = "Windsor reordered", f"{paths['points']}²"
            write, restore = windsor["encode_s"], windsor["decode_s"]
        else:
            key, name = targets[image]
            record = observations[key]
            route = paths[record["path"]]
            method = DELTA if record["path"] == "points" else CDC
            assert record["stored_bytes"] == model["methods"][method]
            assert record["input_bytes"] == model["raw"]
            runs = record["trials"]
            assert len(runs) == 3 and all(t["verified"] for t in runs)
            write = median(t["write_s"] for t in runs)
            restore = median(t["restore_s"] for t in runs)
        rates.append((name, route, [model["raw"] / 1e6 / t for t in (write, restore)]))
        model["timing"] = {"name": name, "path": route, "write": write, "restore": restore}
    return rates


def chart(path, title, headings, rows, scales, formats, colors):
    """Draw one scale per column. Storage shares always use a 0–100% axis."""
    height = 104 + len(rows) * 67
    svg = [
        (
            f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1000 {height}" '
            'font-family="Arial, sans-serif" font-size="20" fill="#20232a">'
        ),
        f'<title>{escape(title)}</title><rect width="100%" height="100%" fill="#fafafa"/>',
    ]

    def text(x, y, string, style=""):
        svg.append(f'<text x="{x}" y="{y}" {style}>{escape(string)}</text>')

    text(20, 34, title, 'font-size="23" font-weight="bold"')
    width = 700 / len(headings)
    for j, label in enumerate(headings):
        text(290 + width * j, 78, label, f'fill="{colors[j]}" font-weight="bold"')
    for i, (name, scope, data) in enumerate(rows):
        y = 96 + i * 67
        svg.append(f'<path d="M20 {y}h960" stroke="#d9dbe0"/>')
        text(20, y + (26 if scope else 40), name, 'font-weight="bold"')
        if scope:
            text(20, y + 50, scope, 'font-size="18" fill="#515865"')
        for j, value in enumerate(data):
            x = 290 + j * width
            text(x, y + 29, formats[j].format(value))
            stop = width - 26
            for ratio, color in [(1, "#e5e7ec"), (value / scales[j], colors[j])]:
                svg.append(
                    f'<rect x="{x}" y="{y + 42}" width="{stop * ratio:.3f}" '
                    f'height="9" fill="{color}"/>'
                )
    path.write_text("\n".join([*svg, "</svg>\n"]))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    out = parser.parse_args().out
    out.mkdir(parents=True, exist_ok=True)
    timings, size = controls()
    reordered = timings[CASES["permuted"]]
    models = overview(reordered, size)
    colors = ["#535e71", "#0a786b", "#5544bb", "#a4412a"]
    groups = []
    for filename, title, columns in [
        ("comparison.svg", "Mesh and point comparisons", [ZSTD, CDC, DELTA]),
        ("file-storage.svg", "File storage comparisons", [ZSTD, CDC]),
    ]:
        members = [m for m in models if (DELTA in m["methods"]) == (DELTA in columns)]
        groups.append({"title": title, "columns": columns, "models": members})
        shares = [
            (m["name"], m["scope"], [100 * m["methods"][key] / m["raw"] for key in columns])
            for m in members
        ]
        chart(
            out / filename,
            f"{title} · % of input",
            columns,
            shares,
            [100] * len(columns),
            ["{:.2f}%"] * len(columns),
            colors,
        )
    rates = workflow_rates([m for group in groups for m in group["models"]])
    bundle = {"groups": groups, "windsor": timings}
    (out / "measurements.js").write_text(
        "// Generated by research/comparisons.py from the verified trials.\n"
        "const studyResults = " + json.dumps(bundle, ensure_ascii=False, indent=2) + ";\n"
    )
    chart(
        out / "workflows.svg",
        "One measured workflow per target · higher is faster",
        ["Write (MB/s)", "Restore (MB/s)"],
        rates,
        [max(max(r[2]) for r in rates)] * 2,
        ["{:.2f}"] * 2,
        colors[1:3],
    )
    rows = [
        (key, "", [d["bytes"] / 1000, d["encode"], d["decode"], d["memory"]])
        for key, d in sorted(reordered.items(), key=lambda item: item[1]["bytes"])
    ]
    chart(
        out / "throughput.svg",
        "Windsor · 100% reordered · 131,072 points",
        ["Size (kB)", "Write (MB/s)", "Read (MB/s)", "Peak (MiB)"],
        rows,
        [max(row[2][i] for row in rows) for i in range(4)],
        ["{:,.2f}"] * 4,
        colors,
    )


if __name__ == "__main__":
    main()
