#!/bin/sh
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
models="$here/../site/models"
pack() {
  from=$1 to=$2
  shift 2
  "${GLTFPACK:-gltfpack}" -i "$from" -o "$models/$to.glb" -cc -kn -km -vp 14 -vn 10 -vc 10 "$@"
}
n=1
for key in blockout windows hardware dents weathered; do
  pack "$here/diving-helmet/web/helmet-$n.glb" "helmet-$key"
  n=$((n + 1))
done
n=1
for key in hub blades splitters nose backsweep; do
  pack "$here/compressor-wheel/web/wheel-$n.glb" "wheel-$key"
  n=$((n + 1))
done
pack "$here/diving-helmet/web/change.glb" helmet-change -vn 8 -vc 8
pack "$here/compressor-wheel/web/change.glb" wheel-change -vn 8 -vc 8 -si 0.5
