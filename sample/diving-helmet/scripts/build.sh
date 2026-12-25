#!/bin/sh
set -eu
cd "$(dirname "$0")"
"$BLENDER_PYTHON" build.py
"$BLENDER_PYTHON" export.py full 1 2 3 4 5
"$BLENDER_PYTHON" export.py web 1 2 3 4 5
for version in 1 2 3 4 5; do
  "$BLENDER_PYTHON" render.py "$version" --samples 48
done
