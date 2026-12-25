#!/bin/sh
# TalosCI installer for Linux and macOS.
#
#   curl -fsSL https://talosci.com/install.sh | sh
#   curl -fsSL https://talosci.com/install.sh | sh -s -- server cad
#
# Builds TalosCI from source in ~/.local/share/talosci and links the commands
# into ~/.local/bin. It never uses sudo or edits your shell profile.
set -eu

REPO="https://github.com/tanmaysheoran/talosci"
EXTRAS="ci aero lapsim openfoam motorsport server mcp cad fluent sso all"
MIN_RUST=88
MIN_NODE=22

usage() {
  cat <<'EOF'
Install TalosCI from source.

  curl -fsSL https://talosci.com/install.sh | sh -s -- [component ...]

With no components you get the VCS, the talos command and remote sync.

  cad          STEP, IGES and FreeCAD tessellation tools
  fluent       Fluent HDF5 mesh and result previews (use with server)
  ci           Simulation pipelines and reports
  server       Workbench server and browser UI (needs Node.js 22+ and npm)
  sso          OIDC single sign-on, includes server
  aero         Wing geometry, NeuralFoil aero and design reports, includes ci
  lapsim       Lap-time worker and track tools, includes ci
  openfoam     OpenFOAM CFD workers and studies, includes ci
  motorsport   aero, lapsim and openfoam
  mcp          Agent tools, includes ci
  all          Every component
  lapsim-only  The standalone lap simulator, without the VCS

Afterwards, 'talos install' lists and adds components and 'talos update' gets
new versions. To remove components, run this again and name the ones to keep:
the new install replaces the old one. lapsim-only is kept separately from the
VCS, and updates when you run this again.

aero, lapsim, openfoam, motorsport, all and lapsim-only need plugin packages,
which are not published yet. Build them with scripts/build-plugins.sh in a
TalosCI checkout and pass its wheels directory in TALOS_PLUGIN_DIR. Later runs
reuse the packages from the install they replace.

Environment:
  TALOS_REF      Branch, tag or commit to install (default: main)
  TALOS_HOME     Install directory (default: ~/.local/share/talosci)
  TALOS_BIN_DIR  Where to link the commands (default: ~/.local/bin)
  TALOS_PLUGIN_DIR      Directory of plugin packages you built and trust
  TALOS_SOURCE_ARCHIVE  TalosCI .tar.gz to install instead of downloading one,
                        made with: git archive --prefix=talosci/
EOF
}

say() { printf '\n==> %s\n' "$*"; }
die() { printf '\nerror: %s\n' "$*" >&2; exit 1; }
have() { command -v "$1" >/dev/null 2>&1; }
fetch() { curl --proto '=https' --tlsv1.2 -fsSL --retry 3 "$1"; }

rust_ok() {
  have cargo && have rustc || return 1
  rust_version=$(rustc --version 2>/dev/null | sed -n 's/^rustc \([0-9]*\)\.\([0-9]*\).*/\1 \2/p')
  [ -n "$rust_version" ] || return 1
  [ "${rust_version% *}" -gt 1 ] || [ "${rust_version#* }" -ge "$MIN_RUST" ]
}

node_ok() {
  have node && have npm || return 1
  node_major=$(node --version 2>/dev/null | sed -n 's/^v\([0-9]*\).*/\1/p')
  [ -n "$node_major" ] && [ "$node_major" -ge "$MIN_NODE" ]
}

check_link() {
  link="$BIN_DIR/$1"
  if [ -L "$link" ]; then
    case "$(readlink "$link")" in "$HOME_DIR"/*) return 0 ;; esac
  elif [ ! -e "$link" ]; then
    return 0
  fi
  die "$link already exists and was not created by this installer. Move it, or set TALOS_BIN_DIR."
}

plugin_packages() {
  case "$1" in
    aero) echo talosci_motorsport ;;
    openfoam) echo talosci_openfoam ;;
    lapsim) echo talosci_lapsim_plugin talosci_lapsim ;;
    motorsport | all) echo talosci_motorsport talosci_openfoam talosci_lapsim_plugin talosci_lapsim ;;
    lapsim-only) echo talosci_lapsim ;;
  esac
}

stage_plugins() {
  plugin_dir="${TALOS_PLUGIN_DIR:-}"
  if [ -z "$plugin_dir" ]; then
    for old in "$HOME_DIR/$kind".*/wheels; do
      [ "$old" = "$app/wheels" ] || [ ! -d "$old" ] || plugin_dir=$old
    done
  fi
  mkdir -p "$app/wheels"
  for package in $packages; do
    staged=""
    for file in "$plugin_dir/$package"-*.whl "$plugin_dir/$package"-*.tar.gz; do
      [ -n "$plugin_dir" ] && [ -f "$file" ] || continue
      [ -z "$staged" ] || die "$plugin_dir has more than one $package package. Keep the one you want."
      staged=$file
    done
    if [ -z "$staged" ] && [ -z "${TALOS_PLUGIN_DIR:-}" ]; then
      die "This needs plugin packages, which are not published yet. In a TalosCI checkout, run 'bash scripts/build-plugins.sh', then set TALOS_PLUGIN_DIR to the absolute path of its wheels directory."
    fi
    [ -n "$staged" ] ||
      die "TALOS_PLUGIN_DIR has no $package package: $plugin_dir. Run 'bash scripts/build-plugins.sh' and set TALOS_PLUGIN_DIR to the absolute path of its wheels directory."
    if [ -z "$standalone" ] && ! grep -qF "path = \"${staged##*/}\"" "$app/uv.lock"; then
      die "This version of TalosCI does not accept ${staged##*/}. Run 'bash scripts/build-plugins.sh' from the matching checkout and set TALOS_PLUGIN_DIR to the absolute path of its wheels directory."
    fi
    cp "$staged" "$app/wheels/"
  done
}

cleanup() {
  status=$?
  trap - EXIT
  if [ -n "${app:-}" ] && [ -z "${installed:-}" ]; then
    rm -rf "$app"
    [ "$status" -eq 0 ] || printf '\nTalosCI was not installed. Any earlier install is unchanged.\n' >&2
  fi
  exit "$status"
}

main() {
  standalone="" web="" flags="" names="" packages="" kind=app
  for arg in "$@"; do
    case "$arg" in
      -h | --help) usage; exit 0 ;;
      lapsim-only) standalone=1 kind=lapsim packages=$(plugin_packages lapsim-only); continue ;;
    esac
    case " $EXTRAS " in
      *" $arg "*) ;;
      *) die "Unknown component '$arg'. Choose from: $EXTRAS lapsim-only" ;;
    esac
    case "$arg" in server | sso | all) web=1 ;; esac
    flags="$flags --extra $arg"
    names="$names $arg"
    packages="$packages $(plugin_packages "$arg")"
  done
  [ -z "$standalone" ] || [ -z "$names" ] ||
    die "lapsim-only installs LapSim without the VCS. To get both, use 'lapsim' instead."

  [ -n "${HOME:-}" ] || die "HOME is not set."
  ref="${TALOS_REF:-main}"
  HOME_DIR="${TALOS_HOME:-$HOME/.local/share/talosci}"
  BIN_DIR="${TALOS_BIN_DIR:-$HOME/.local/bin}"
  case "$HOME_DIR" in /*) ;; *) die "TALOS_HOME must be an absolute path." ;; esac
  case "$BIN_DIR" in /*) ;; *) die "TALOS_BIN_DIR must be an absolute path." ;; esac
  case "${TALOS_PLUGIN_DIR:-/}" in /*) ;; *) die "TALOS_PLUGIN_DIR must be an absolute path." ;; esac
  [ -d "${TALOS_PLUGIN_DIR:-/}" ] || die "TALOS_PLUGIN_DIR is not a directory: $TALOS_PLUGIN_DIR"
  archive="${TALOS_SOURCE_ARCHIVE:-}"
  case "${archive:-/}" in /*) ;; *) die "TALOS_SOURCE_ARCHIVE must be an absolute path." ;; esac
  [ -z "$archive" ] || [ -f "$archive" ] || die "TALOS_SOURCE_ARCHIVE does not exist: $archive"

  case "$(uname -s)" in
    Linux) cc_hint="On Debian or Ubuntu: sudo apt install build-essential. On Fedora: sudo dnf install gcc." ;;
    Darwin) cc_hint="Run: xcode-select --install" ;;
    *) die "This installer supports Linux and macOS. On Windows, run it inside WSL." ;;
  esac
  for tool in curl tar gzip; do
    have "$tool" || die "$tool is required."
  done
  cc --version >/dev/null 2>&1 || die "A C compiler is required to build TalosCI. $cc_hint"
  [ -z "$web" ] || node_ok ||
    die "The Workbench needs Node.js $MIN_NODE or later and npm to build its browser UI. Get it from https://nodejs.org, then run this again."
  if [ -n "$standalone" ]; then
    check_link talos-lapsim
  else
    check_link talos
    case " $names " in *" lapsim "* | *" motorsport "* | *" all "*) check_link talos-lapsim ;; esac
  fi

  mkdir -p "$HOME_DIR" "$BIN_DIR"
  trap cleanup EXIT
  trap 'exit 130' INT
  trap 'exit 143' TERM
  app=$(mktemp -d "$HOME_DIR/$kind.XXXXXX")
  if [ -n "$standalone" ]; then
    stage_plugins
    ref=${staged##*/} commit=""
  else
    if [ -n "$archive" ]; then
      say "Reading TalosCI from $archive"
      cp "$archive" "$app/source.tar.gz"
    else
      say "Downloading TalosCI ($ref)"
      fetch "$REPO/archive/$ref.tar.gz" >"$app/source.tar.gz" ||
        die "Could not download '$ref' from $REPO."
    fi
    tar -xzf "$app/source.tar.gz" -C "$app" --strip-components=1
    [ -f "$app/uv.lock" ] ||
      die "The source archive must hold TalosCI in one top-level directory."
    commit=$(gzip -dc "$app/source.tar.gz" 2>/dev/null | dd bs=1024 count=1 2>/dev/null |
      LC_ALL=C tr -d '\0' | LC_ALL=C sed -n 's/.*comment=\([0-9a-f]\{40,64\}\).*/\1/p')
    rm -f "$app/source.tar.gz"
    if grep -q 'registry = "wheels"' "$app/uv.lock"; then stage_plugins; fi
  fi

  tools="$HOME_DIR/tools"
  PATH="$PATH:$HOME/.local/bin:$HOME/.cargo/bin:$tools/uv"
  export PATH
  unset VIRTUAL_ENV UV_PROJECT_ENVIRONMENT

  if ! have uv; then
    say "Downloading uv to $tools"
    fetch https://astral.sh/uv/install.sh >"$HOME_DIR/uv-install.sh"
    UV_UNMANAGED_INSTALL="$tools/uv" sh "$HOME_DIR/uv-install.sh"
    rm -f "$HOME_DIR/uv-install.sh"
  fi

  if ! rust_ok; then
    CARGO_HOME="$tools/cargo" RUSTUP_HOME="$tools/rustup"
    PATH="$CARGO_HOME/bin:$PATH"
    export CARGO_HOME RUSTUP_HOME PATH
    if ! rust_ok; then
      say "Downloading Rust to $tools"
      fetch https://sh.rustup.rs >"$HOME_DIR/rustup-init.sh"
      RUSTUP_INIT_SKIP_PATH_CHECK=yes sh "$HOME_DIR/rustup-init.sh" \
        -y --quiet --profile minimal --default-toolchain stable --no-modify-path
      rm -f "$HOME_DIR/rustup-init.sh"
      rust_ok || die "Rust 1.$MIN_RUST or later is required."
    fi
  fi

  cd "$app"

  if [ -n "$standalone" ]; then
    say "Building LapSim"
    uv venv --quiet --python 3.13 .venv
    uv pip install --python .venv/bin/python --reinstall-package talosci-lapsim "./wheels/$ref"
    .venv/bin/talos-lapsim --help >/dev/null
  else
    say "Building TalosCI${names:+ with$names}. The first build takes a few minutes."
    # shellcheck disable=SC2086 # flags is a list of validated extras
    uv sync --locked --no-dev --python 3.13 \
      --reinstall-package talosci --reinstall-package talosci-motorsport \
      --reinstall-package talosci-openfoam --reinstall-package talosci-lapsim-plugin \
      --reinstall-package talosci-lapsim $flags
    .venv/bin/talos --help >/dev/null
    if [ -n "$web" ]; then
      say "Building the Workbench UI"
      npm --prefix web ci --no-audit --no-fund || npm --prefix web ci --no-audit --no-fund
      npm --prefix web run build
    fi
  fi
  rm -rf target web/node_modules
  printf 'ref=%s\ncommit=%s\ncomponents=%s\nbin_dir=%s\n' \
    "$ref" "$commit" "${names# }" "$BIN_DIR" >.talos-install

  for name in talos talos-lapsim; do
    if [ -x "$app/.venv/bin/$name" ]; then
      ln -sfn "$app/.venv/bin/$name" "$BIN_DIR/$name"
    elif [ -L "$BIN_DIR/$name" ]; then
      case "$(readlink "$BIN_DIR/$name")" in "$HOME_DIR/$kind".*) rm -f "$BIN_DIR/$name" ;; esac
    fi
  done
  installed=1
  for old in "$HOME_DIR/$kind".*; do
    [ "$old" = "$app" ] || rm -rf "$old"
  done

  if [ -n "$standalone" ]; then
    say "LapSim is installed. List the built-in circuits with:"
    next="talos-lapsim circuits"
  elif [ -n "$web" ]; then
    say "TalosCI is installed. Open the Workbench with:"
    next="talos ui --open"
  else
    say "TalosCI is installed. Start a project with:"
    next="talos init ./my-model"
  fi
  printf '\n    %s\n' "$next"
  case ":$ORIGINAL_PATH:" in
    *":$BIN_DIR:"*) ;;
    *)
      printf '\n%s is not on your PATH. Add this line to your shell profile, then open a new terminal:\n' "$BIN_DIR"
      # shellcheck disable=SC2016 # print $PATH literally
      printf '\n    export PATH="%s:$PATH"\n' "$BIN_DIR"
      ;;
  esac
  [ -n "$standalone" ] || printf '\nAdd components with: talos install\nGet new versions with: talos update\n'
  printf '\nTo uninstall, delete %s and the talos links in %s.\n' "$HOME_DIR" "$BIN_DIR"
}

ORIGINAL_PATH="$PATH"
main "$@" </dev/null
