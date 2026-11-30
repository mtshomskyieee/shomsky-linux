#!/usr/bin/env bash
# Host bind-mount ownership (containers/owner.sh): rootless Docker / Podman /
# rootful Docker must all leave ./engram/user owned by the host user. No LLM.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
# shellcheck source=../lib.sh
source "$ROOT/tests/lib.sh"

HELPER="$ROOT/tests/helpers/workdir_owner_full.sh"

if [ "$TEST_DRIVER" = "local" ]; then
  if [ ! -r /usr/local/lib/shomsky/owner.sh ]; then
    echo "SKIP owner suite (owner.sh not installed)"
    exit 0
  fi
  exec /bin/sh "$HELPER" /usr/local/lib/shomsky/owner.sh
fi

if ! docker image inspect "${IMAGE}" >/dev/null 2>&1; then
  echo "SKIP owner suite (image ${IMAGE} not present)"
  exit 0
fi
docker run --rm --entrypoint /bin/sh \
  -v "$HELPER:/tmp/owner_full.sh:ro" \
  "$IMAGE" /tmp/owner_full.sh /usr/local/lib/shomsky/owner.sh
