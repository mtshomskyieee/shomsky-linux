# ADR-0017: TUI render seam and snapshot testing

- **Status:** Accepted
- **Date:** 2026-11-30

## Context

The `engram-shell` TUIs (`:menu`, `:sine`, `:edit` picker and editor) are
hand-written on `chrome::Canvas` ([ADR-0002](0002-rust-language-and-style.md):
no heavy UI crates). Each screen read the terminal size and wrote straight
to stdout, so nothing could render a screen without a real TTY. Avatar,
framing, and layout regressions were only visible by hand, and an AI
contributor could not see the effect of its changes at all.

## Decision

1. **Render seam.** Every `Canvas` screen exposes a pure
   `render(state, rows, cols) -> Canvas`. The `draw()` wrapper is the only
   code that calls `term::term_size()` and `Canvas::flush()`.
   `SplitFrame::render` also returns the hardware-cursor position instead of
   writing it.
2. **Key handling is a function.** Event loops call
   `handle_key(&mut state, Key) -> Action` with the shared
   `split_frame::Key` / `decode_key`. Tests drive screens with `Key` values,
   with no stdin. Do not add new private key decoders.
3. **Golden snapshots.** `src/tui_snap.rs` (test-only) compares
   `Canvas::to_styled()` against `tests/snapshots/tui/<name>.txt`. The file
   holds the glyph grid plus one style run per line.
   - `UPDATE_SNAPSHOTS=1 cargo test` accepts changes; review the git diff.
   - `tui_snap::pin(theme, avatar)` fixes the theme, the avatar, and forced
     color (`ui::force_color`), and serialises on `chrome::theme_env_lock()`.
   - Fixture state must not depend on the clock or the disk: inject entries
     and paths.
4. **Visual review.** Each snapshot also writes
   `target/tui-snapshots/<name>.ansi` (the exact bytes `flush` would send).
   `tools/tuisnap` is an offline crate outside the workspace, like
   `tools/img2ascii`. It renders `.ansi` to PNG using the exact xterm-256
   palette:
   - block elements, box drawing, and braille are painted procedurally;
   - other text uses a system monospace TTF; no font is committed.
5. **CI.** `.github/workflows/ci.yml` gains a `rust-tests` job running
   `cargo test --workspace --locked`, which includes the snapshots. It needs
   no Docker and no LLM, so it fits [ADR-0005](0005-ci-integration-steering.md)'s
   default path. The Compose `tests` suite remains the image gate.
6. **Dividers join frames.** Pane splits use `Canvas::divider_v` /
   `divider_h`. These merge into an adjacent border (`┬ ┴ ├ ┤`) and leave
   open ends as plain rules. Splits are never drawn as free-floating
   junctions inside a pane.

## Steering

- A new or changed `Canvas` screen lands with snapshots at 80×24 and at least
  one larger size.
- For visual changes, render PNGs with `tools/tuisnap` and look at them
  before and after. Text diffs alone miss color and avatar problems.
- `:chat`, `:quickyn`, and `:web` still build ANSI strings by hand. Move them
  onto `Canvas` + `render` before adding snapshot coverage for them.

## Consequences

- Snapshot churn is expected on intentional UI changes. The style-run format
  keeps diffs readable.
- The `tests/snapshots/` goldens ship in the image under `/opt/shomsky/tests`.
  They are small text files.
