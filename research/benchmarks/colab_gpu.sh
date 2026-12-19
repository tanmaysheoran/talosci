#!/usr/bin/env bash
# Build the working tree on a disposable GPU, including uncommitted codec edits.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
if [[ $# -gt 1 || ( $# -eq 1 && $1 != --large && $1 != --polymesh ) ]]; then
    echo "Usage: bash research/benchmarks/colab_gpu.sh [--large|--polymesh]" >&2
    exit 2
fi
gpu=${COLAB_GPU:-T4}
case "$gpu" in
    T4|A100) ;;
    *) echo "COLAB_GPU must be T4 or A100" >&2; exit 2 ;;
esac
tmp=$(mktemp -d)
session="talos-$(basename "$tmp" | cut -c5-)"
colab=(colab --auth="${COLAB_AUTH:-adc}" --config "$tmp/sessions.json")
active=false
cleanup() {
    if $active; then
        "${colab[@]}" stop -s "$session" >&2 || {
            echo "Retry cleanup: colab --auth=${COLAB_AUTH:-adc} --config $tmp/sessions.json stop -s $session" >&2
            return 1
        }
    fi
    rm -rf -- "$tmp"
}
trap cleanup EXIT

# No workspace models, build products, user configuration or Git history.
git ls-files -- 'crates/*.rs' 'crates/*/Cargo.toml' 'crates/talos-lapsim/tracks/*.json' \
    'python/talos_ci/*.py' | zip -q "$tmp/source.zip" -@
zip -q "$tmp/source.zip" Cargo.toml Cargo.lock README.md LICENSE pyproject.toml \
    crates/talos-core/cuda/{ugrid,polymesh}.cu crates/talos-core/src/mesh/ugrid/cuda.rs \
    crates/talos-core/src/cuda.rs crates/talos-core/src/polymesh/points/cuda.rs \
    scripts/fetch-corpus.py corpus/manifest.json research/datasets/scale.json research/results/full.json \
    research/benchmarks/{check_ugrid_cuda,ugrid_gpu,ugrid_large,ugrid,formats,workflows,geometry,scale,vehicles}.py
if [[ ${1:-} == --polymesh ]]; then
    zip -q "$tmp/source.zip" research/benchmarks/polymesh_gpu.py
fi

"${colab[@]}" new -s "$session" --gpu "$gpu" >&2
active=true
"${colab[@]}" upload -s "$session" "$tmp/source.zip" /content/source.zip >&2
"${colab[@]}" exec -s "$session" --timeout 7200 --env TALOS_GPU_SOURCE=/content/source.zip \
    --env "TALOS_GPU_INPUTS=${1:-default}" \
    -f research/benchmarks/colab_ugrid.py
