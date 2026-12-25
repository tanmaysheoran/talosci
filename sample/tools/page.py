import json
import subprocess
from pathlib import Path

TOOLS = Path(__file__).resolve().parent
PROJECTS = TOOLS.parent
SITE = PROJECTS.parent / "site-src"
MODELS = json.loads((TOOLS / "page.json").read_text())
GRIP = '''      <div class="seam">
        <div class="seam__grip" data-grip role="slider" tabindex="0" aria-label="{label}" aria-valuemin="{low}" aria-valuemax="{high}" aria-valuenow="{rest}">
          <svg width="22" height="22" viewBox="0 0 22 22" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M7.5 6.5 3 11l4.5 4.5M14.5 6.5 19 11l-4.5 4.5"/></svg>
        </div>
      </div>
'''
ROTATE = '''<button class="rotate" type="button" data-rotate hidden>
{indent}  <svg width="18" height="18" viewBox="0 0 18 18" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3 7.5A6.5 6.5 0 0 1 15 7M15 3v4h-4M15 10.5A6.5 6.5 0 0 1 3 11M3 15v-4h4"/></svg>
{indent}  <span>Rotate in 3D</span>
{indent}</button>'''


def talos(slug, *arguments):
    result = subprocess.run(["talos", *arguments], cwd=PROJECTS / slug / "repo", check=True, capture_output=True)
    return result.stdout


def commit_ids(model):
    entries = json.loads(talos(model["slug"], "log", "--json"))
    return {entry["message"].strip(): entry["id"][:8] for entry in entries}


def views(which):
    cameras = {
        model["short"]: {"name": model["name"], "exposure": model["exposure"], **model["views"][which]} for model in MODELS
    }
    return json.dumps(cameras, separators=(",", ":"))


def picture(name, side, alt, load, sizes):
    source = f"models/{name}"
    return (
        f'          <img class="{side}" src="{source}-1200.webp" srcset="{source}-600.webp 600w, {source}-1200.webp 1200w" '
        f'sizes="{sizes}" width="1200" height="900"{load} alt="{alt}">\n'
    )


def shot(key, attributes, pictures, hidden):
    return f'        <div class="shot" data-image="{key}" {attributes}{" hidden" if hidden else ""}>\n{pictures}        </div>\n'


def project_tabs(chosen):
    return "".join(
        f'            <button type="button" data-project="{model["short"]}" aria-pressed="{str(model is chosen).lower()}">{model["tab"]}</button>\n'
        for model in MODELS
    )


def hero():
    shots = logs = ""
    for place, model in enumerate(MODELS):
        commits, buttons = commit_ids(model), ""
        for position, version in enumerate(reversed(model["versions"])):
            key = f'{model["short"]}-{version["key"]}'
            first = place == position == 0
            load = ' fetchpriority="high"' if first else ' loading="lazy"'
            sizes = "(max-width: 940px) 130vw, 900px"
            pictures = picture(key, "near", version["alt"], load, sizes) + picture(f"{key}-drawn", "past", "", load, sizes)
            shots += shot(key, f'data-model="models/{key}.glb" data-view="{model["short"]}"', pictures, not first)
            buttons += (
                f'              <button type="button" data-show="{key}" aria-pressed="{str(position == 0).lower()}">'
                f'<strong>{version["message"]}</strong> <span class="mono">{commits[version["message"]]}</span></button>\n'
            )
        logs += (
            f'            <div class="commits" data-log="{model["short"]}" role="group" '
            f'aria-label="{model["name"]} commits, newest first"{" hidden" if place else ""}>\n{buttons}            </div>\n'
        )
    page = (TOOLS / "hero.html").read_text()
    return page.format(
        views=views("main"), shots=shots, tabs=project_tabs(MODELS[0]), logs=logs, rotate=ROTATE.format(indent=" " * 10),
        grip=GRIP.format(label="Drag between the finished model and its drawing", low=30, rest=50, high=70),
    )


def edit_facts(files):
    facts = []
    for entry in files:
        for change in entry.get("param_diffs", []):
            facts.append((f'<span class="mono">{change["key_path"]}</span>', f'{change["old_value"]} → {change["new_value"]} ({change["pct_delta"]:+.1f}%)'))
    mesh = next(entry["mesh_diff"] for entry in files if "mesh_diff" in entry)
    facts.append(("Largest movement measured", f'{mesh["max_dev_mm"]:.2f} mm'))
    facts.append(("Triangles changed", f'{mesh["added_triangles"]:,} of {mesh["triangle_count_b"]:,}'))
    facts.append(("Mesh blocks reused", f'{mesh["cells_reused"]} of {mesh["cells_total_b"]}'))
    return facts[:3], mesh


def comparison():
    order = list(reversed(MODELS))
    shots = facts = labels = ""
    for place, model in enumerate(order):
        short, edit, commits = model["short"], model["edit"], commit_ids(model)
        messages = {version["key"]: version["message"] for version in model["versions"]}
        before, after = commits[messages[edit["before"]]], commits[messages[edit["after"]]]
        listed, mesh = edit_facts(json.loads(talos(model["slug"], "diff", before, after, "--heatmap", "--json"))["files"])
        rows = "".join(f"              <div><dt>{name}</dt><dd>{value}</dd></div>\n" for name, value in listed)
        hidden = " hidden" if place else ""
        sizes = "(max-width: 940px) 130vw, 1100px"
        pictures = picture(f"{short}-compare-before", "near", edit["alt"]["before"], ' loading="lazy"', sizes)
        pictures += picture(f"{short}-compare-change", "past", edit["alt"]["change"], ' loading="lazy"', sizes)
        model_files = f'data-model="models/{short}-{edit["before"]}.glb" data-change="models/{short}-change.glb" data-view="{short}"'
        shots += shot(short, model_files, pictures, place)
        facts += f'''          <div data-panel="{short}"{hidden}>
            <h3>{edit["title"]}</h3>
            <dl class="facts">
{rows}            </dl>
            <div class="command">
              <pre data-copy-src>talos diff {before} {after} <span>--heatmap</span></pre>
              <button type="button" data-copy-btn aria-label="Copy the diff command for the {model["name"].lower()}"><span aria-live="polite">Copy</span></button>
            </div>
          </div>
'''
        labels += f'          <div class="scale" data-panel="{short}"{hidden}><span>0</span><i></i><span>{mesh["max_dev_mm"]:.2f} mm</span></div>\n'
    page = (TOOLS / "comparison.html").read_text()
    return page.format(
        views=views("compare"), shots=shots, tabs=project_tabs(order[0]), facts=facts, labels=labels, rotate=ROTATE.format(indent=" " * 10),
        grip=GRIP.format(label="Drag between the older version and the measured change", low=42, rest=66, high=94),
    )


def main():
    (SITE / "hero.html").write_text(hero())
    (SITE / "comparison.html").write_text(comparison())


if __name__ == "__main__":
    main()
