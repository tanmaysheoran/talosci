"""Build the v5 cover, cell-order figure and chart values from the pinned files."""

import argparse
import hashlib
import json
import random
import zipfile
from pathlib import Path
from statistics import median

import numpy as np
from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parent


def cover(points, dest):
    # This NASA file is ordered by wall normal, then streamwise, then spanwise.
    # Use a cropped, vertically exaggerated oblique projection, not a solver field.
    xyz = points.reshape(17, 177, 81, 3)[:, 51:126, :56, :]
    x, y, z = np.moveaxis(xyz, -1, 0)
    scale = 3
    uv = np.stack([1020 + (x - .75) * 985 - (y + .5) * 370,
                   690 + y * 260 + (x - .75) * 94 - z * 2590], axis=-1) * scale
    im = Image.new("RGB", (2040 * scale, 820 * scale), "#07090e")
    pen = ImageDraw.Draw(im)

    def line(coords, color, width=2):
        pen.line([tuple(p) for p in coords], fill=color, width=width, joint="curve")

    for j in range(16, -1, -1):
        color = "#294367" if j else "#7ea8db"
        for i in range(0, 75, 3 if j else 1):
            line(uv[j, i, 0:56], color if j in (0, 16) else "#142942")
        for k in (20, 30, 36, 40, 43, 46, 48, 50, 52, 54, 55):
            line(uv[j, :, k], "#a2cdf0" if not j else "#34567f")
        line(uv[j, :, 0], "#ffba71", 4)
    for i in range(75):
        line(uv[:, i, 0], "#e39551", 3)
        if not i % 3:
            line(uv[:, i, 55], "#537dac")
    for k in range(0, 56, 3):
        line(uv[0, :, k], "#ffc991" if k < 32 else "#a3cff7", 3)
    im.resize((2040, 820), Image.Resampling.LANCZOS).save(dest / "channel.webp", quality=95)


def order_figure(labels, dest):
    # Plot the first vertex index, rather than a spatial line connecting cell centres.
    idx = list(range(len(labels)))
    random.Random(20261217).shuffle(idx)
    first = labels[:, 0]
    curves = (first, first[idx])
    svg = [('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1000 380" '
           'width="1000" height="380" font-family="Arial, sans-serif">'),
           '<rect width="1000" height="380" fill="#07090e"/>']
    for i, (values, label, color) in enumerate(zip(
        curves, ("Published order", "Shuffled cells"), ("#94c5ff", "#ffb56e")
    )):
        x = 72 + 486 * i
        svg.append(f'<text x="{x}" y="44" font-size="23" fill="white">{label}</text>')
        for j in range(5):
            y = 76 + j * 56
            svg.append(f'<path d="M{x} {y}h418" stroke="#28364a"/>')
            if not j or j == 4:
                svg.append(f'<text x="{x-8}" y="{y+5}" text-anchor="end" font-size="15" '
                           f'fill="#bdc8d8">{"243729" if j == 0 else "1"}</text>')
        step = 7_040
        for n in range(0, len(values), step):
            group = values[n:n + step]
            cx = x + 418 * (n + len(group)/2) / len(values)
            for low, high, stroke, weight in (
                (group.min(), group.max(), "#486084", 2),
                (*np.quantile(group, [.25, .75]), color, 6),
            ):
                svg.append(f'<path d="M{cx:.2f} {300-low*224/243729:.2f} '
                           f'V{300-high*224/243729:.2f}" stroke="{stroke}" '
                           f'stroke-width="{weight}" stroke-linecap="round"/>')
        svg.append(f'<text x="{x}" y="340" font-size="18" fill="#bdc8d8">First cell</text>'
                   f'<text x="{x+418}" y="340" text-anchor="end" font-size="18" fill="#bdc8d8">Last cell</text>')
    svg.append('</svg>')
    (dest / "cell-order.svg").write_text("\n".join(svg))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("corpus", type=Path)
    parser.add_argument("dest", type=Path)
    args = parser.parse_args()
    args.dest.mkdir(exist_ok=True, parents=True)
    results = json.loads((ROOT / "results/ugrid.json").read_text())
    inputs = json.loads((ROOT / "datasets/scale.json").read_text())["datasets"]["tmr_bump_points"]
    parallel = json.loads((ROOT / "results/model-check.json").read_text())["nasa_fine_parallel_check"]
    data = {}
    for role, spec in inputs.items():
        row = results[spec["member"]]
        with zipfile.ZipFile(args.corpus / "scale" / spec["filename"]) as z:
            raw = z.read(spec["member"])
        if hashlib.sha256(raw).hexdigest() != spec["observed"]["ugrid_input"]["sha256"]:
            raise ValueError(spec["member"])
        if role == "target":
            xyz = np.frombuffer(raw, ">f8", count=243729 * 3, offset=28).reshape(-1, 3)
            cover(xyz, args.dest)
            cells = np.frombuffer(raw, ">u4", offset=28 + xyz.nbytes + 36352 * 20)
            order_figure(cells.reshape(-1, 8), args.dest)
        data[role] = {"bytes": len(raw)}
        for order, run in [("published", row), ("shuffled", row["shuffled"])]:
            normal, native = (run[k][0] if run is row else run[k] for k in ("raw-cdc", "ugrid-v1"))
            costs = native["first_reference_bytes"]
            if not normal["verified"] or not native["verified"] or sum(costs.values()) != native["framed_bytes"]:
                raise ValueError("Unverified result or inconsistent component sum")
            data[role][order] = {
                "raw": normal["framed_bytes"], "native": native["framed_bytes"],
                "rawLayout": normal["layout_bytes"], "nativeLayout": native["layout_bytes"],
                **costs,
            }
    data["workers"] = {
        codec: {n: [round(1000 * median(t[k] for t in rows if t["threads"] == n), 2)
                    for k in ("add", "restore")] for n in (1, 4)}
        for codec, rows in parallel.items() if isinstance(rows, list)
    }
    (args.dest / "measurements.js").write_text("const gridStudy = " + json.dumps(data, indent=2) + ";\n")


if __name__ == "__main__":
    main()
