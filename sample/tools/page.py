import json
import subprocess
from pathlib import Path

TOOLS = Path(__file__).resolve().parent
PROJECTS = TOOLS.parent
SITE = PROJECTS.parent / "site-src"
WIDTHS = "600.webp 600w, {0}-1200.webp 1200w"
HERO_SIZES = "(max-width: 940px) 100vw, 590px"
ROTATE = '''          <button class="stage__rotate" type="button" data-rotate hidden>
              <svg width="18" height="18" viewBox="0 0 18 18" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3 7.5A6.5 6.5 0 0 1 15 7M15 3v4h-4M15 10.5A6.5 6.5 0 0 1 3 11M3 15v-4h4"/></svg>
              <span>Drag to rotate</span>
            </button>
'''

MODELS = json.loads((TOOLS / "page.json").read_text())


def talos(slug, *arguments):
    result = subprocess.run(["talos", *arguments], cwd=PROJECTS / slug / "repo", check=True, capture_output=True)
    return result.stdout


def size(count):
    return f"{count / 1e6:.2f}&nbsp;MB" if count >= 1e5 else f"{count / 1e3:.1f}&nbsp;KB"


def view(model, which):
    camera = {**model["views"][which], "aspect": 1.3333, "exposure": model["exposure"]}
    return json.dumps(camera, separators=(",", ":"))


def picture(name, alt, key, attributes):
    source = f"models/{name}"
    return (
        f'            <img data-image="{key}" data-model="{attributes["model"]}"{attributes.get("extra", "")} src="{source}-1200.webp" '
        f'srcset="{source}-{WIDTHS.format(source)}" sizes="{HERO_SIZES}" width="1200" height="900"{attributes["load"]} alt="{alt}">\n'
    )


def hero_card(model):
    slug, short = model["slug"], model["short"]
    commits = json.loads(talos(slug, "log", "--json"))
    pictures = buttons = files = ""
    for position, version in enumerate(reversed(model["versions"])):
        commit = next(entry for entry in commits if entry["message"].strip() == version["message"])
        number = commit["id"][:8]
        shown = position == 0
        load = ' fetchpriority="high"' if shown else " hidden"
        attributes = {"model": f'models/{short}-{version["key"]}.glb', "load": load}
        pictures += picture(f'{short}-{version["key"]}', version["alt"], version["key"], attributes)
        buttons += (
            f'            <button type="button" data-show="{version["key"]}" aria-pressed="{str(shown).lower()}">\n'
            f'              <strong>{version["message"]}</strong>\n              <span class="mono">{number}</span>\n            </button>\n'
        )
        listed = " ".join(f"<span>{name} <b>{size(len(talos(slug, "show", f"{number}:{name}")))}</b></span>" for name in model["files"])
        files += f'            <p data-panel="{version["key"]}"{"" if shown else " hidden"}>{listed}</p>\n'
    return f'''        <article class="model model--{model["look"]}" data-viewer>
          <div class="stage" data-scene="{model["name"]}" data-view='{view(model, "main")}'>
{pictures}  {ROTATE}{model["note"]}          </div>
          <h2 class="model__title">{model["name"]} <span>{model["kind"]}</span></h2>
          <div class="commits" role="group" aria-label="{model["name"]} commits, newest first">
{buttons}          </div>
          <div class="model__files" aria-live="polite">
{files}          </div>
        </article>
'''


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


def compare_card(model):
    slug, short, edit = model["slug"], model["short"], model["edit"]
    commits = {entry["message"].strip(): entry["id"][:8] for entry in json.loads(talos(slug, "log", "--json"))}
    messages = {version["key"]: version["message"] for version in model["versions"]}
    before, after = commits[messages[edit["before"]]], commits[messages[edit["after"]]]
    facts, mesh = edit_facts(json.loads(talos(slug, "diff", before, after, "--heatmap", "--json"))["files"])
    pictures = "".join(
        picture(f"{short}-compare-{key}", edit["alt"][key], key, {
            "model": f"models/{short}-{source}.glb", "extra": extra, "load": f' loading="lazy"{hidden}',
        })
        for key, source, extra, hidden in (
            ("change", "change", " data-heat", ""), ("before", edit["before"], "", " hidden"), ("after", edit["after"], "", " hidden"),
        )
    )
    listed = "".join(f"            <div><dt>{name}</dt><dd>{value}</dd></div>\n" for name, value in facts)
    return f'''        <article class="model model--{model["look"]}" data-viewer>
          <div class="stage" data-scene="{model["name"]}" data-view=\'{view(model, "compare")}\'>
{pictures}  {ROTATE}            <div class="stage__bar">
              <div class="segmented" role="group" aria-label="{model["name"]} version to show">
                <button type="button" data-show="before" aria-pressed="false">Before</button>
                <button type="button" data-show="after" aria-pressed="false">After</button>
                <button type="button" data-show="change" aria-pressed="true">Change</button>
              </div>
              <div class="scale" data-panel="change"><span>0</span><i></i><span>{mesh["max_dev_mm"]:.2f} mm</span></div>
            </div>
          </div>
          <h3 class="model__title">{edit["title"]}</h3>
          <dl class="facts">
{listed}          </dl>
          <div class="command">
            <pre data-copy-src>talos diff {before} {after} <span>--heatmap</span></pre>
            <button type="button" data-copy-btn aria-label="Copy the diff command for the {model["name"].lower()}"><span aria-live="polite">Copy</span></button>
          </div>
        </article>
'''


COMPARISON = '''  <section class="sec sec--dark" id="compare" aria-labelledby="compare-h">
    <div class="wrap">
      <div class="sec__head">
        <h2 id="compare-h">See what changed on the surface</h2>
        <p class="sec__lead">TalosCI compares two versions of a model and measures how far the surface moved. These are real commits from the two projects above.</p>
      </div>
      <div class="models">
{cards}      </div>
      <p class="note">Surface comparison works on binary STL, so both projects commit an STL next to the source file. On large edits it measures up to 4,096 points in each direction. YAML gets a value-by-value diff, and other text a line diff.</p>
    </div>
  </section>
'''


def main():
    header = SITE / "header.html"
    text = header.read_text()
    begin = text.index('      <div class="models">')
    end = text.index("    </div>\n  </section>", begin)
    cards = "".join(hero_card(model) for model in MODELS)
    header.write_text(f'{text[:begin]}      <div class="models">\n{cards}      </div>\n{text[end:]}')
    (SITE / "comparison.html").write_text(COMPARISON.format(cards="".join(compare_card(model) for model in MODELS)))


if __name__ == "__main__":
    main()
