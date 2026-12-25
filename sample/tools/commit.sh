#!/bin/sh
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
step() {
  cp "$here/$1/versions/$2"/* "$here/$1/repo/"
  (cd "$here/$1/repo" && talos add . && talos commit --author TalosCI -m "$3")
}
start() {
  mkdir "$here/$1/repo"
  (cd "$here/$1/repo" && talos init)
}
case "$1" in
  diving-helmet)
    start "$1"
    step "$1" 1-blockout "Block out the main shapes"
    step "$1" 2-windows "Add windows and grilles"
    step "$1" 3-hardware "Add bolts, valves and crest"
    step "$1" 4-dents "Dent the copper"
    step "$1" 5-weathered "Weather the copper and brass"
    ;;
  compressor-wheel)
    start "$1"
    step "$1" 1-hub "Turn the hub"
    step "$1" 2-blades "Add six blades"
    step "$1" 3-splitters "Add splitter blades"
    step "$1" 4-drive-nose "Cut the drive nose"
    step "$1" 5-backsweep "Bend the blades back 8°"
    ;;
  *) echo "usage: $0 diving-helmet|compressor-wheel" >&2; exit 2 ;;
esac
cd "$here/$1/repo"
talos fsck
talos bundle create main "$here/$1/history.talosbundle"
