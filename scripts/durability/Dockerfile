FROM debian:trixie-slim
RUN apt-get update \
 && apt-get install -y --no-install-recommends \
    binutils busybox-static e2fsprogs git kmod linux-image-amd64 python3 qemu-system-x86 \
    xfsprogs xz-utils zstd \
 && rm -rf /var/lib/apt/lists/*
