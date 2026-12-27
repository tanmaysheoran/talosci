#!/usr/bin/env bash
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
study=research/benchmarks/gpu_grouping
mode=${1:-single}
case "$mode" in
    single|stream|rank|history) ;;
    *) echo "Usage: bash $study/colab.sh [single|stream|rank|history]" >&2; exit 2 ;;
esac
scratch=$(mktemp -d)
session="talos-group-${scratch##*.}"
cli=(colab --auth="${COLAB_AUTH:-adc}" --config "$scratch/sessions.json")
active=false
cleanup() {
    if $active; then
        "${cli[@]}" stop -s "$session" >&2 || {
            echo "Retry: ${cli[*]} stop -s $session" >&2
            return 1
        }
    fi
    rm -rf -- "$scratch"
}
trap cleanup EXIT
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$scratch/target}"
cargo build --locked --release --manifest-path "$study/Cargo.toml" >&2
binary="$CARGO_TARGET_DIR/release/talos-gpu-grouping"
gzip -c "$binary" > "$scratch/study.gz"
digest=$(sha256sum "$binary" | cut -d ' ' -f 1)
"${cli[@]}" new -s "$session" --gpu T4 >&2
active=true
"${cli[@]}" upload -s "$session" "$scratch/study.gz" /content/study.gz >&2
if [[ $mode == history ]]; then
    "${cli[@]}" upload -s "$session" corpus/manifest.json /content/manifest.json >&2
    "${cli[@]}" upload -s "$session" research/results/full.json /content/full.json >&2
    "${cli[@]}" exec -s "$session" --timeout 1800 -f "$study/drivaer.py" >&2
elif [[ $mode != stream ]]; then
    "${cli[@]}" upload -s "$session" research/benchmarks/engineering/sources.json /content/sources.json >&2
fi
if [[ $mode == rank || $mode == history ]]; then
    "${cli[@]}" upload -s "$session" "$study/rank.cu" /content/rank.cu >&2
fi
cuda_digest=$(sha256sum "$study/rank.cu" | cut -d ' ' -f 1)
"${cli[@]}" exec -s "$session" --timeout 3300 --env "TALOS_GROUPING_MODE=$mode" \
    --env "TALOS_GROUPING_CUDA_SHA256=$cuda_digest" \
    --env "TALOS_GROUPING_SHA256=$digest" \
    -f "$study/remote.py" >&2
"${cli[@]}" download -s "$session" /content/trials.json "$scratch/trials.json" >&2
cat "$scratch/trials.json"
