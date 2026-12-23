#!/bin/sh
set -eu
root=$(cd "$(dirname "$0")/../.." && pwd)
image=${TALOS_DURABILITY_IMAGE:-talos-durability:local}
docker build --quiet --tag "$image" "$root/scripts/durability" >/dev/null
set -- "$image" "$@"
if [ -r /dev/kvm ] && [ -w /dev/kvm ]; then
    set -- --device /dev/kvm --group-add "$(stat -c %g /dev/kvm)" "$@"
fi
exec docker run --rm --init --network none --user "$(id -u):$(id -g)" \
    --env HOME=/tmp --env PYTHONDONTWRITEBYTECODE=1 \
    --env GITHUB_RUN_ID --env GITHUB_RUN_ATTEMPT \
    --volume "$root:$root" --workdir "$root" "$@"
