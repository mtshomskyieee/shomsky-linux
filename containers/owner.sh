# shellcheck shell=sh
# Ownership of host bind mounts (/engram/user, hallucination history).
# Sourced by entrypoint.sh; unit-tested by tests/cases/workdir_owner.sh.
#
# Files the shell writes into a bind mount must belong to the *host* user who
# owns that folder, whatever Docker flavour is running the container. The
# image's own `shomsky` user (UID 1000) is meaningless on the host:
#
#   rootless Docker / Podman  container root == host user; UID 1000 maps to a
#                             subordinate UID (e.g. 100999) and locks the host
#                             user out. Correct owner: 0:0.
#   rootful Docker            container root == host root. Correct owner: the
#                             host user's UID:GID (SHOMSKY_HOST_UID/GID from the
#                             launchers), else the mount's current owner.
#   Docker Desktop (mac/win)  ownership is virtualised; chown is harmless.

# True when this container runs in a user namespace (rootless Docker, Podman):
# /proc/self/uid_map is not the identity map "0 0 4294967295".
shomsky_in_userns() {
  _map="${1:-/proc/self/uid_map}"
  [ -r "$_map" ] || return 1
  awk 'NR == 1 && !($1 == 0 && $2 == 0 && $3 == 4294967295) { found = 1 }
       NR > 1 { found = 1 }
       END { exit found ? 0 : 1 }' "$_map"
}

# Print the UID:GID that bind-mounted files should belong to.
#   $1  the mounted directory   $2  uid_map path (tests)
shomsky_mount_owner() {
  _dir="$1"
  if shomsky_in_userns "${2:-}"; then
    echo "0:0"
  elif [ -n "${SHOMSKY_HOST_UID:-}" ] && [ "${SHOMSKY_HOST_UID}" != "0" ]; then
    echo "${SHOMSKY_HOST_UID}:${SHOMSKY_HOST_GID:-$SHOMSKY_HOST_UID}"
  else
    stat -c '%u:%g' "$_dir" 2>/dev/null || echo "0:0"
  fi
}

# Give every file under the given dirs to OWNER, touching only mismatches so
# restarts stay fast. Best effort: Docker Desktop and read-only mounts may
# refuse, which is fine.
#   $1  UID:GID   $2…  directories
shomsky_adopt() {
  _owner="$1"
  shift
  _uid="${_owner%%:*}"
  _gid="${_owner#*:}"
  for _d in "$@"; do
    [ -d "$_d" ] || continue
    find "$_d" \( ! -user "$_uid" -o ! -group "$_gid" \) \
      -exec chown -h "$_uid:$_gid" {} + 2>/dev/null || true
  done
}
