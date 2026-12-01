#!/bin/sh
# Ownership rules for host bind mounts (containers/owner.sh). No LLM.
# Usage: workdir_owner_full.sh <path-to-owner.sh>
set -eu
# shellcheck disable=SC1090
. "$1"

PASS=0
FAIL=0
ok() { PASS=$((PASS + 1)); echo "  ok: $1"; }
bad() { FAIL=$((FAIL + 1)); echo "  FAIL: $1"; }
eq() { if [ "$1" = "$2" ]; then ok "$3"; else bad "$3 (got '$1', want '$2')"; fi; }

T="$(mktemp -d /tmp/owner-test-XXXXXX)"
printf '         0          0 4294967295\n' > "$T/rootful"
printf '         0       1000          1\n         1     100000      65536\n' > "$T/rootless"
printf '         0     100000      65536\n' > "$T/podman"
mkdir -p "$T/mount"

shomsky_in_userns "$T/rootful" && bad "rootful map is not a userns" || ok "rootful map is not a userns"
shomsky_in_userns "$T/rootless" && ok "rootless Docker map is a userns" || bad "rootless Docker map is a userns"
shomsky_in_userns "$T/podman" && ok "single-range Podman map is a userns" || bad "Podman map is a userns"

# Rootless/Podman: host user == container root, whatever the launcher says.
eq "$(SHOMSKY_HOST_UID=1000 SHOMSKY_HOST_GID=1000 shomsky_mount_owner "$T/mount" "$T/rootless")" \
  "0:0" "rootless: files belong to container root (= host user)"
# Rootful with launcher info: the host user's ids.
eq "$(SHOMSKY_HOST_UID=1234 SHOMSKY_HOST_GID=999 shomsky_mount_owner "$T/mount" "$T/rootful")" \
  "1234:999" "rootful: launcher UID/GID win"
eq "$(SHOMSKY_HOST_UID=1234 SHOMSKY_HOST_GID= shomsky_mount_owner "$T/mount" "$T/rootful")" \
  "1234:1234" "rootful: GID defaults to UID"
# Rootful without launcher info: keep whoever owns the mount.
want="$(stat -c '%u:%g' "$T/mount")"
eq "$(SHOMSKY_HOST_UID= shomsky_mount_owner "$T/mount" "$T/rootful")" \
  "$want" "rootful bare docker run: mount owner kept"

if [ "$(id -u)" = "0" ]; then
  mkdir -p "$T/mount/sub"
  touch "$T/mount/a" "$T/mount/sub/b"
  ln -s a "$T/mount/link"
  chown -h 1000:1000 "$T/mount" "$T/mount/a" "$T/mount/sub" "$T/mount/sub/b" "$T/mount/link"
  shomsky_adopt "0:0" "$T/mount"
  eq "$(find "$T/mount" ! -user 0 | wc -l | tr -d ' ')" "0" "adopt repairs a tree chowned to the image UID"
  chown 0:0 "$T/mount/a"
  shomsky_adopt "4321:4321" "$T/mount"
  eq "$(stat -c '%u:%g' "$T/mount/sub/b")" "4321:4321" "adopt hands files to the rootful host user"
  eq "$(stat -c '%u:%g' "$T/mount/link")" "4321:4321" "adopt changes the symlink, not its target"
  shomsky_adopt "4321:4321" "$T/missing-dir"
  ok "adopt ignores missing dirs"
else
  echo "  skip: adopt checks need root (they run in-container)"
fi

rm -rf "$T"
echo "==== owner results: $PASS passed, $FAIL failed ===="
[ "$FAIL" -eq 0 ]
