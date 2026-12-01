#!/usr/bin/env bash
# shomsky-avatar import CLI (ADR-0018): preview, import, busy, list, remove. No LLM.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
# shellcheck source=../lib.sh
source "$ROOT/tests/lib.sh"

HELPER="$ROOT/tests/helpers/avatar_full.sh"
chmod +x "$HELPER" 2>/dev/null || true

if [ "$TEST_DRIVER" = "local" ]; then
  if [ ! -x /usr/local/bin/shomsky-avatar ]; then
    echo "SKIP avatar suite (binary not in /usr/local/bin)"
    exit 0
  fi
  export SHOMSKY_AVATAR=/usr/local/bin/shomsky-avatar
  exec /bin/sh "$HELPER"
fi

if ! docker image inspect "${IMAGE}" >/dev/null 2>&1; then
  echo "SKIP avatar suite (image ${IMAGE} not present)"
  exit 0
fi

docker run --rm \
  --entrypoint /bin/sh \
  -e SHOMSKY_AVATAR=/usr/local/bin/shomsky-avatar \
  -v "$HELPER:/tmp/avatar_full.sh:ro" \
  "$IMAGE" \
  /tmp/avatar_full.sh
