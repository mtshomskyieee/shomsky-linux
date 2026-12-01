#!/bin/sh
# shomsky-avatar coverage (no LLM). Invoked by tests/cases/avatar_smoke.sh.
# Exercises the import CLI end to end on a tiny embedded PNG (ADR-0018).
set -eu

PASS=0
FAIL=0
ok() { PASS=$((PASS + 1)); echo "  ok: $1"; }
bad() { FAIL=$((FAIL + 1)); echo "  FAIL: $1"; }
need() {
  case "$1" in
    *"$2"*) ok "$3" ;;
    *) bad "$3 (missing '$2' in: $1)" ;;
  esac
}

AV="${SHOMSKY_AVATAR:-shomsky-avatar}"
WORK="$(mktemp -d /tmp/avatar-work-XXXXXX)"
export SHOMSKY_AVATAR_DIR="$WORK/avatars"
cd "$WORK"

# 64×64 blue disc with two dark eyes on a soft grey gradient.
echo 'iVBORw0KGgoAAAANSUhEUgAAAEAAAABACAIAAAAlC+aJAAABmElEQVR42u2Yu07DQBBF7RUtj1T5BxzShJIvSplXlZIEGij5opS8hKJIKRLJQULKgwY+wBSRXIBijWdndr3ibmXJ65lzfT3r3YnT9CMKeZgo8AEBvsdRlmVwAAJQA3AAAlADcMCbAxpBO4/Hh27dX37L5oqXy3cH3HpK4sViZR+l+3TCe/Cu9eVZABtdSobxTm8Zx3int4xmMtaQpc81MEg4DvSeT5UWdUZkUx16XnxTKXpGloruhehUJRzov5w5E0DPJbYXmrSb+4urhzepmZIOFL+SnOnXtc1MognU/wCRqZiMPjOvBJX/QHgHmsFrzQscJa+AA39r8VB10mcK74VKaShmos8kloHYMkp/lyKrJ/pC6AtJbYrwCQUh4Lb56QWOkrfSNUBh+zc1cHOxc0xGzBi+A/QOzLixdYY1bmwV+0IB/wfcmFAqi1GNrk0f8Xqjo2SjRD9KNi56o/tMGvRO90KyGtjRjJesgnHi6XRuTzCc1XkPXp+vLVPLCGDIsEeXF0BRIsWtKwBnYhwpIQA1gE8IAlyNHy7CTGY4yWrFAAAAAElFTkSuQmCC' | base64 -d > blob.png

out="$("$AV" preview blob.png --out prev 2>&1)" || true
need "$out" '"confidence":"high"' "preview rates a clean subject high"
need "$out" '"recommended":"cutout"' "preview recommends cutout"
need "$out" '"suggested_name":"blob"' "preview suggests a name from the file"
[ -s prev/cutout.txt ] && ok "cutout.txt written" || bad "cutout.txt missing"
[ -s prev/card.txt ] && ok "card.txt written" || bad "card.txt missing"
need "$(cat prev/cutout.txt)" '▀' "art uses half-block cells"

out="$("$AV" import blob.png --name cat 2>&1)" || true
need "$out" "imported cat" "import writes an avatar"
[ -s "$SHOMSKY_AVATAR_DIR/cat/rest.txt" ] && ok "rest pose stored" || bad "rest pose missing"
[ -s "$SHOMSKY_AVATAR_DIR/cat/avatar.json" ] && ok "provenance stored" || bad "avatar.json missing"

out="$("$AV" busy cat blob.png 2>&1)" || true
need "$out" "added busy pose" "busy pose can be added later"
need "$("$AV" list 2>&1)" "rest+busy" "list shows both poses"

if "$AV" import blob.png --name cat >/dev/null 2>&1; then
  bad "re-import without --force should fail"
else
  ok "re-import without --force refused"
fi
"$AV" import blob.png --name cat --mode card --force >/dev/null 2>&1 \
  && ok "--force replaces" || bad "--force failed"
if "$AV" import blob.png --name navi >/dev/null 2>&1; then
  bad "preset name should be reserved"
else
  ok "preset names reserved"
fi
if "$AV" import missing.png --name x >/dev/null 2>&1; then
  bad "missing file should fail"
else
  ok "missing file fails"
fi

need "$("$AV" remove cat 2>&1)" "removed cat" "remove deletes the avatar"
[ ! -e "$SHOMSKY_AVATAR_DIR/cat" ] && ok "avatar dir gone" || bad "avatar dir left behind"

rm -rf "$WORK"
echo "==== avatar results: $PASS passed, $FAIL failed ===="
[ "$FAIL" -eq 0 ]
