"""Regenerate paper figures and check the results supplied to both experiments."""

import argparse
import json
from itertools import accumulate
from pathlib import Path

import matplotlib as mpl
import matplotlib.pyplot as plt

ROOT = Path(__file__).resolve().parent
PURPLE, GREEN, RED, INK = "#5742be", "#087667", "#a4412a", "#282636"
mpl.rcParams.update(
    {
        "figure.facecolor": "#f6f5f9",
        "axes.facecolor": "none",
        "text.color": INK,
        "axes.labelcolor": INK,
        "axes.spines.top": False,
        "axes.spines.right": False,
        "axes.spines.left": False,
        "axes.spines.bottom": False,
        "axes.axisbelow": True,
        "xtick.color": INK,
        "ytick.color": INK,
        "grid.color": "#d6d1e3",
        "svg.fonttype": "none",
        "svg.hashsalt": "mesh",
        "font.size": 12,
    }
)


def results(name):
    return json.loads((ROOT / "results" / f"{name}.json").read_text())


def save(path):
    plt.savefig(path, bbox_inches="tight", pad_inches=0.2, metadata={"Date": None})
    plt.close()


def bars(path, data, unit, digits):
    _, ax = plt.subplots(figsize=(7.1, len(data) * 0.47))
    labels, values = zip(*data, strict=True)
    patches = ax.barh(labels, values, color=["#767189"] * (len(values) - 1) + [PURPLE], height=0.54)
    ax.invert_yaxis()
    ax.tick_params(length=0, pad=9)
    ax.set_xticks([])
    ax.bar_label(patches, labels=[f"{v:.{digits}f} {unit}" for v in values], padding=7)
    save(path)


def lines(path, xs, datasets, xlabel, ylabel, ticks):
    _, ax = plt.subplots(figsize=(8.3, 3.05))
    for (label, values), color, marker in zip(
        datasets, [PURPLE, GREEN, INK, RED], ["o", "s", "^", "D"], strict=False
    ):
        ax.plot(
            xs, [v / 1e6 for v in values], color=color, marker=marker, ms=5, lw=2.3, label=label
        )
    ax.set(xlabel=xlabel, ylabel=ylabel, xticks=ticks, ylim=(0, None))
    ax.tick_params(length=0, pad=7)
    ax.grid(axis="y")
    ax.legend(
        loc="lower center",
        bbox_to_anchor=(0.5, 1),
        ncol=len(datasets),
        frameon=False,
        fontsize=11,
        columnspacing=1.2,
        handlelength=1.8,
    )
    save(path)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    out = parser.parse_args().out
    out.mkdir(exist_ok=True, parents=True)
    inputs = json.loads((ROOT / "datasets/inputs.json").read_text())["files"]
    full, prior = results("full"), results("drivaer")
    assert full["verified"] and len(full["target"]) == prior["vcs"]["verified_files"]
    assert prior["fastcdc"]["base_frames"] == prior["vcs"]["base_frames"]
    bars(
        out / "storage.svg",
        [
            ("Raw target", sum(f["size"] for f in full["target"].values()) / 1e9),
            ("Zstd-3 snapshot", sum(f["zstd3"] for f in full["target"].values()) / 1e9),
            ("FastCDC + Zstd", prior["fastcdc"]["target_frames"] / 1e9),
            ("Geometry delta", prior["vcs"]["target_frames"] / 1e9),
        ],
        "GB",
        3,
    )
    topo = prior["prototype_topology_bytes"]
    assert sum(topo.values()) == full["components"]["topology.delta"]["size"]
    bars(
        out / "components.svg",
        [
            ("Points patch", full["components"]["points.delta"]["size"] / 1e6),
            ("Face map", topo["face_map"] / 1e6),
            ("Cell map", topo["cell_map"] / 1e6),
            ("Point map", topo["vertex_map"] / 1e6),
            ("Polygon data", topo["faces"] / 1e6),
            ("Cell incidence", (topo["owner"] + topo["neighbour"]) / 1e6),
        ],
        "MB",
        1,
    )
    rows = {}
    for name in ("baselines", "geometry"):
        data = results(name)
        assert data["inputs"].items() <= inputs.items()
        for row in data["rows"]:
            assert row["verified"] and len(row["trials"]) == 3
            rows[row["method"], row["case"]] = row
    assert len(rows) == 68
    cases = ["local", "perm1", "perm5", "permuted10", "perm25", "perm50", "perm75", "permuted"]
    methods = [
        ("Geometry", "polymesh_points"),
        ("FastCDC", "fastcdc+zstd3"),
        ("Shuffle", "byte-shuffle+zstd3"),
        ("Index XOR", "same-index-xor-shuffle+zstd3"),
    ]
    lines(
        out / "permutation.svg",
        [rows["polymesh_points", c]["permuted_percent"] or 0 for c in cases],
        [(label, [rows[m, c]["bytes"] for c in cases]) for label, m in methods],
        "Rows reordered (%)",
        "Stored MB",
        [0, 10, 25, 50, 75, 100],
    )
    _, ax = plt.subplots(figsize=(8.3, 3.1))
    for label, method, dx, dy in [
        ("Geometry", "polymesh_points", 7, 2),
        ("bsdiff", "bsdiff", 7, 8),
        ("xdelta3", "xdelta3", 7, 1),
        ("Zstd-3", "zstd-3", 7, 5),
        ("XZ-6", "xz-6", 7, 1),
        ("FastCDC", "fastcdc+zstd3", -9, 3),
        ("LZ4", "lz4", -9, -8),
    ]:
        row = rows[method, "permuted"]
        point = (
            inputs["permuted"]["bytes"] / 1e6 / row["encode_s"],
            inputs["permuted"]["bytes"] / row["bytes"],
        )
        color = PURPLE if label == "Geometry" else INK
        ax.scatter(*point, s=60, color=color)
        ax.annotate(
            label,
            point,
            textcoords="offset points",
            xytext=(dx, dy),
            ha="left" if dx > 0 else "right",
            color=color,
        )
    ax.set(
        xlabel="Encode throughput (MB/s, log scale)",
        ylabel="Raw bytes / stored bytes",
        xscale="log",
        xlim=(2, 300),
        ylim=(0, 10.5),
        xticks=[3, 10, 30, 100, 300],
    )
    ax.xaxis.set_major_formatter(mpl.ticker.ScalarFormatter())
    ax.tick_params(which="both", length=0, pad=6)
    ax.grid(axis="y")
    save(out / "speed.svg")
    series = results("series")
    assert all(r["verified"] for r in series["rows"])
    by_method = [
        (name, [r[k] for r in series["rows"]])
        for name, k in [("Geometry", "geometry"), ("Zstd-3", "zstd3")]
    ]
    lines(
        out / "movement.svg",
        [r["percent"] for r in series["rows"]],
        by_method,
        "Points perturbed (%)",
        "Stored MB",
        [0, 10, 25, 50, 75, 100],
    )
    lines(
        out / "history.svg",
        range(9),
        [(name, list(accumulate(vals, initial=series["base_zstd3"]))) for name, vals in by_method],
        "Targets retained in addition to the base",
        "Cumulative MB",
        range(9),
    )


if __name__ == "__main__":
    main()
