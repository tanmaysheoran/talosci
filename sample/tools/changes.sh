#!/bin/sh
set -eu
tools=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$tools/.."
last_diff() {
  (
    cd "$1/repo"
    before=$(talos log --json | python3 -c "import json, sys; print(json.load(sys.stdin)[$2]['id'])")
    after=$(talos log --json | python3 -c "import json, sys; print(json.load(sys.stdin)[$2 - 1]['id'])")
    talos diff "$before" "$after" --heatmap --json
  ) > "$work/$1.json"
}
last_diff diving-helmet 2
last_diff compressor-wheel 1
helmet=diving-helmet/versions
wheel=compressor-wheel/versions
for part in 0 1 2; do
  "$CAD_PYTHON" "$tools/measure.py" "$wheel/4-drive-nose/wheel.stl" "$wheel/5-backsweep/wheel.stl" "$work/wheel" "$part" 3
done
"$CAD_PYTHON" "$tools/paint_changes.py" "$work/diving-helmet.json" helmet.stl \
  "$helmet/3-hardware/helmet.stl" "$helmet/4-dents/helmet.stl" diving-helmet/web/change.glb 1000
"$CAD_PYTHON" "$tools/paint_changes.py" "$work/compressor-wheel.json" wheel.stl \
  "$wheel/4-drive-nose/wheel.stl" "$wheel/5-backsweep/wheel.stl" compressor-wheel/web/change.glb 1 "$work/wheel"
