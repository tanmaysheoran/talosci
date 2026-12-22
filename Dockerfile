FROM node:22-bookworm-slim AS web
WORKDIR /src/web
COPY web/package.json web/package-lock.json ./
RUN npm ci
COPY web/ ./
RUN npm run build

FROM rust:1-bookworm AS wheel
COPY --from=ghcr.io/astral-sh/uv:latest /uv /usr/local/bin/uv
WORKDIR /src
COPY Cargo.toml Cargo.lock pyproject.toml uv.lock README.md LICENSE ./
COPY crates/ crates/
COPY python/ python/
RUN --mount=type=cache,target=/root/.cache/uv \
    --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/cargo-target \
    mkdir wheels \
    && uv python install 3.13 \
    && CARGO_TARGET_DIR=/cargo-target \
       uv build --python 3.13 --wheel --out-dir /wheels .
ARG TALOS_PLUGINS=""
COPY wheels/ wheels/
RUN --mount=type=cache,target=/root/.cache/uv \
    --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/cargo-target \
    set -eu; \
    for plugin in $(echo "$TALOS_PLUGINS" | tr ',' ' '); do \
      case "$plugin" in \
        aero) packages="talosci_motorsport" ;; \
        lapsim) packages="talosci_lapsim_plugin talosci_lapsim" ;; \
        openfoam) packages="talosci_openfoam" ;; \
        motorsport) packages="talosci_motorsport talosci_openfoam talosci_lapsim_plugin talosci_lapsim" ;; \
        *) echo "Unknown plugin '$plugin' in TALOS_PLUGINS. Choose from: aero lapsim openfoam motorsport" >&2; exit 1 ;; \
      esac; \
      for package in $packages; do \
        file=$(grep -o "path = \"$package-[^\"]*\"" uv.lock | cut -d '"' -f 2); \
        if [ -z "$file" ] || [ ! -f "wheels/$file" ]; then \
          echo "TALOS_PLUGINS needs the locked $package package in wheels/. Run: bash scripts/build-plugins.sh" >&2; \
          exit 1; \
        fi; \
        case "$file" in \
          *.whl) cp "wheels/$file" /wheels/ ;; \
          *) CARGO_TARGET_DIR=/cargo-target uv build --python 3.13 --wheel --out-dir /wheels "wheels/$file" ;; \
        esac; \
      done; \
    done

FROM python:3.13-slim-bookworm
COPY --from=ghcr.io/astral-sh/uv:latest /uv /usr/local/bin/uv
RUN --mount=type=bind,from=wheel,source=/wheels,target=/wheels \
    set -- /wheels/talosci-*.whl \
    && test "$#" -eq 1 && test -f "$1" \
    && uv pip install --system --no-cache "talosci[cad,mcp,sso] @ file://$1" /wheels/*.whl \
    && useradd --system --create-home --uid 10001 talos \
    && install -d -o talos -g talos /data
COPY --from=web /src/web/dist /opt/talos/web
ENV TALOS_WEB_DIST=/opt/talos/web TALOS_DATA_DIR=/data
USER talos
EXPOSE 8080
ENTRYPOINT ["talos"]
CMD ["serve", "--host", "0.0.0.0"]
