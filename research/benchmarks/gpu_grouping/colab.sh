#!/usr/bin/env bash
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
study=research/benchmarks/gpu_grouping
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
"${cli[@]}" upload -s "$session" research/benchmarks/engineering/sources.json /content/sources.json >&2
"${cli[@]}" exec -s "$session" --timeout 1200 --env "TALOS_GROUPING_SHA256=$digest" \
    -f "$study/remote.py" >&2
"${cli[@]}" download -s "$session" /content/trials.json "$scratch/trials.json" >&2
cat "$scratch/trials.json"
