#!/usr/bin/env bash
set -euo pipefail

usage() {
    cat <<'HELP'
Build the TalosCI plugin packages into wheels/.

  bash scripts/build-plugins.sh [--only PLUGIN]... [CHECKOUTS]

CHECKOUTS holds the talosci-motorsports, talosci-openfoam and talosci-lapsim
checkouts. It defaults to this repository's parent. An existing singular
talosci-motorsport checkout takes precedence over talosci-motorsports.

  --only PLUGIN  Build motorsport, openfoam or lapsim. Repeat it to build two.
  -h, --help     Show this help.

Each checkout is built from a temporary copy that includes uncommitted and
untracked files, so the checkout itself never changes. Needs git, uv, Node.js
22+ and npm. LapSim also needs Rust and Cargo to package the solver as source
and compile it on install.
HELP
}

die() {
    printf 'error: %s\n' "$*" >&2
    exit 1
}

unset CDPATH VIRTUAL_ENV UV_PROJECT_ENVIRONMENT
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
wheels="$root/wheels"
checkouts=""
plugins=()
while [[ $# -gt 0 ]]; do
    case "$1" in
        -h | --help) usage; exit 0 ;;
        --only)
            case "${2:-}" in
                motorsport | openfoam | lapsim)
                    [[ " ${plugins[*]-} " == *" $2 "* ]] || plugins+=("$2")
                    ;;
                *) die "--only needs motorsport, openfoam or lapsim." ;;
            esac
            shift
            ;;
        -*) die "Unknown option '$1'. Run with --help." ;;
        *)
            [[ -z $checkouts ]] || die "Name one directory of checkouts."
            checkouts=$1
            ;;
    esac
    shift
done
[[ ${#plugins[@]} -gt 0 ]] || plugins=(motorsport openfoam lapsim)
checkouts=$(cd "${checkouts:-$root/..}" 2>/dev/null && pwd) || die "The directory of checkouts does not exist."
tools=(git uv node npm tar)
sources=()
for plugin in "${plugins[@]}"; do
    checkout="$checkouts/talosci-$plugin"
    if [[ $plugin == motorsport && ! -e "$checkout/.git" ]]; then
        checkout="$checkouts/talosci-motorsports"
    fi
    [[ -e "$checkout/.git" ]] ||
        die "No ${checkout##*/} checkout in $checkouts."
    sources+=("$checkout")
    if [[ $plugin == lapsim ]]; then
        tools+=(cargo rustc)
    fi
done
for tool in "${tools[@]}"; do
    command -v "$tool" >/dev/null || die "$tool is required."
done

mkdir -p "$wheels"
tmp=$(mktemp -d)
tmp=$(cd "$tmp" && pwd -P)
staged=$(mktemp -d "$wheels/.build.XXXXXX")
trap 'rm -rf -- "$tmp" "$staged"' EXIT

copy_checkout() {
    mkdir "$2"
    git -C "$1" ls-files -z --cached --others --exclude-standard |
        while IFS= read -r -d '' path; do
            if [[ -e "$1/$path" || -L "$1/$path" ]]; then printf '%s\0' "$path"; fi
        done |
        tar -C "$1" --null -T - -cf - | tar -C "$2" -xf -
}

build() {
    source="$tmp/talosci-$1"
    copy_checkout "$2" "$source"
    npm --prefix "$source/web" ci --no-audit --no-fund
    npm --prefix "$source/web" run build
    if [[ $1 == lapsim ]]; then
        uv build --wheel --out-dir "$staged" "$source/plugin"
        uv build --sdist --out-dir "$staged" "$source/crates/talos-lapsim-py"
    else
        uv build --wheel --out-dir "$staged" "$source"
    fi
}

printf '==> Building %s\n' "${plugins[*]}"
jobs=()
for index in "${!plugins[@]}"; do
    plugin=${plugins[$index]}
    (set -e; build "$plugin" "${sources[$index]}") >"$tmp/$plugin.log" 2>&1 &
    jobs+=("$!")
done
failed=()
for index in "${!plugins[@]}"; do
    if ! wait "${jobs[$index]}"; then
        failed+=("${plugins[$index]}")
        printf '\n==> talosci-%s failed\n' "${plugins[$index]}" >&2
        cat "$tmp/${plugins[$index]}.log" >&2
    fi
done
[[ ${#failed[@]} -eq 0 ]] || die "Could not build ${failed[*]}. The packages in wheels/ are unchanged."

for plugin in "${plugins[@]}"; do
    case "$plugin" in
        lapsim) rm -f "$wheels"/talosci_lapsim_plugin-*.whl "$wheels"/talosci_lapsim-*.tar.gz ;;
        *) rm -f "$wheels/talosci_$plugin"-*.whl ;;
    esac
done
printf '\n==> Ready in %s\n' "$wheels"
for package in "$staged"/*.whl "$staged"/*.tar.gz; do
    [[ -f $package ]] || continue
    mv "$package" "$wheels/"
    printf '%s\n' "${package##*/}"
done
