#!/bin/sh
set -eu
cd "$(dirname "$0")"
"$CAD_PYTHON" params.py
"$CAD_PYTHON" export.py 1 2 3 4 5
"$CAD_PYTHON" glb.py 1 2 3 4 5
"$CAD_PYTHON" camera.py
for step in ../versions/*/; do
  name=$(basename "$step")
  "$BLENDER_PYTHON" render.py "$step/wheel.stl" "../renders/wheel-${name%%-*}.png" --width 1200 --samples 48
done
"$CAD_PYTHON" shadow.py ../renders/wheel-*.png
