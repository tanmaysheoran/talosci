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
COPY assets/tracks/ assets/tracks/
RUN --mount=type=cache,target=/root/.cache/uv \
    --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/cargo-target \
    uv python install 3.13 \
    && CARGO_TARGET_DIR=/cargo-target uv build --python 3.13 --wheel --out-dir /wheels

FROM python:3.13-slim-bookworm
COPY --from=ghcr.io/astral-sh/uv:latest /uv /usr/local/bin/uv
COPY --from=wheel /wheels /wheels
RUN uv pip install --system --no-cache /wheels/*.whl "cascadio>=0.0.16" "trimesh>=4.4.0" "PyJWT[crypto]>=2.9.0" \
    && rm /wheels/*.whl \
    && useradd --system --create-home --uid 10001 talos \
    && install -d -o talos -g talos /data
COPY --from=web /src/web/dist /opt/talos/web
COPY assets/examples/ /opt/talos/examples/
ENV TALOS_WEB_DIST=/opt/talos/web TALOS_DATA_DIR=/data TALOS_EXAMPLES_DIR=/opt/talos/examples
USER talos
EXPOSE 8080
ENTRYPOINT ["talos"]
CMD ["serve", "--host", "0.0.0.0"]
