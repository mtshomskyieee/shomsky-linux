# ADR-0018: User avatar import (`shomsky-avatar`)

- **Status:** Accepted
- **Date:** 2026-11-30

## Context

[ADR-0015](0015-sine-brand-avatars.md) ships the built-in SINE avatars
(navi / coffee / laptop / mana / leaf / classic) as text art converted at
build time. Each preset is hand-tuned in `tools/img2ascii`. ADR-0015 keeps
image decoding out of the shell.

Users also want their own avatar: a pet, a logo, a mascot. That means
decoding PNG/JPEG inside the running container, from an arbitrary photo,
with no per-image tuning. The presets stay as they are; this ADR adds a
second path beside them.

## Decision

1. **Shared crate.** The conversion pipeline lives in `crates/shomsky-avatar`
   (library + binary). It covers subject mask, crop, half-block encoding,
   OKLab quantization, and fidelity scoring.
   - `tools/img2ascii` depends on it for the presets. Preset output must stay
     byte-identical (the hand-tuned hints stay in img2ascii's `JOBS`).
   - The image decoder sits behind the crate's `convert` feature.
     `engram-shell` depends on it with `default-features = false`, so it only
     links the image-free half: `art` (decode / fit / mono), `color`, `store`.
     The shell still never decodes images.

2. **Separate executable.** `shomsky-avatar` is a workspace binary shipped
   at `/usr/local/bin/shomsky-avatar`. Dockerfiles build it in its own
   `cargo build` invocation, so feature unification cannot pull the decoder
   into `engram-shell`. Commands:
   - `preview` — writes a cutout and a card and prints JSON guidance;
   - `import` — saves an avatar (rest pose, optional busy pose);
   - `busy` — adds the busy pose later;
   - `list` and `remove`.

3. **Two renderings, user chooses.**
   - **Cutout** removes the backdrop with the ADR-0015 edge-barrier flood
     using generic defaults. If the mask comes out hollow (the backdrop
     leaked into a subject the same colour as it), the converter retries
     once with a centred core ellipse.
   - **Card** keeps the whole picture, centre-cropped.
   - `preview` rates the cutout's *shape*: coverage, piece count, frame
     contact, solidity. It does not use a self-score, which is always high.
     It recommends card when confidence is low. The shell shows both side
     by side; the user picks one and a name.

4. **Storage.** Imports live in `$ENGRAM_USER_DIR/.avatars/<name>/`
   (`SHOMSKY_AVATAR_DIR` overrides). Each holds `rest.txt`, an optional
   `busy.txt`, and an `avatar.json` provenance record. Names are
   `[a-z0-9_-]{1,24}` and may not shadow presets. Art uses the ADR-0015
   format (48×22 half-block cells), so runtime fitting, mono fallback, and
   error retint apply unchanged.

5. **Shell surface.**
   - `:menu` → Theme lists imports after the presets (`◆`) and adds
     "+ import avatar…". That entry runs `:avatar import`: the picker opens
     in image mode (directories, png/jpg/jpeg only), then the preview screen
     (`src/avatar_import.rs`, snapshot-tested per
     [ADR-0017](0017-tui-render-seam-and-snapshots.md)).
   - `:avatar list | import [image] | use NAME | busy NAME [image] | rm NAME`.
   - Imported avatars are `chrome::Avatar::Custom(i)`, backed by a registry
     reloaded from disk. `.avatar` persists them by name.

## Consequences

- The image gains one binary (~1–2 MB stripped). `engram-shell` is
  unchanged in size class.
- Preset quality stays hand-tuned (ADR-0015). Imports use generic defaults
  with a preview and a card fallback, so a hard photo still ends up usable.
- The no-LLM suite covers the CLI end to end (`tests/cases/avatar_smoke.sh`)
  with an embedded PNG. The import screen is covered by TUI snapshots.

## Steering

- Keep image decoding out of `engram-shell`. New avatar features go into
  the crate's `convert` half and are reached through the executable.
- Changes to shared conversion code must keep preset output byte-identical,
  or regenerate the presets with a `--compare` table in the same change.
