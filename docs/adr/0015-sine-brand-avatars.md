# ADR-0015: SINE brand avatars (img2ascii)

- **Status:** Accepted
- **Date:** 2026-11-26

## Context

`:sine` needs a left-top brand mark that reads as a character, not a
decoration. Operators also want chrome **color** and brand **avatar** to
change independently (`:menu` → Theme). Shipping raw bitmaps at runtime would
pull image crates into the shell TUI; hand-drawn braille (classic bunny) does
not cover photo or neon-logo subjects.

Related: [ADR-0014](0014-sine-assistant.md) (SINE screen),
[ADR-0002](0002-rust-language-and-style.md) (Rust / no heavy UI crates).
How-to: [import-sine-image.md](../import-sine-image.md).

## Decision

1. **Color ≠ avatar.** `Theme` (harbor / coffee / laptop / classic /
   frutiger-aero-green / frutiger-aero-orange / rainbow / cotton-candy /
   purple / hacker-green / hacker-amber) and `Avatar` (navi / coffee / laptop /
   mana / leaf / classic) are separate enums in `src/chrome.rs`, persisted under
   `/engram/user/.theme` and `/engram/user/.avatar`. Menu Theme lists both;
   preview shows the highlighted avatar’s **rest** art.

2. **Build-time img2ascii.** Source images live under `assets/brand/`
   (`*.png` / `*.jpg`). A standalone tool (`tools/img2ascii`, outside the
   workspace crate graph) converts each job to a colored ANSI `.txt` of fixed
   cols×rows. `engram-shell` embeds those `.txt` files with `include_str!`
   (`src/sine_tui.rs`). Dockerfiles copy **only** `assets/brand/*.txt` into the
   image; sources stay host-side for regeneration.

3. **Pose model.** Image avatars use packaged rest / busy pictures (and a
   danger retint on error). Classic keeps `docs/sine_image.txt` with bouncing /
   error eyes. Navi may start as a single pose; rest+busy pairs are the
   preferred shape (coffee / laptop / mana / leaf).

4. **Half-block pixel art.** *(Amended 2026-11-30.)* Each cell carries two
   square pixels: `▀` with the top pixel as fg and the bottom as bg (`▄` or
   space when one half is transparent). A 48×22-cell avatar is therefore a
   48×44 image.
   - img2ascii segments the subject with an edge-barrier flood from the
     border. Per-job "core" ellipses/rings pin subjects that share the
     backdrop's colour, and an ROI box handles busy poses shot in a scene.
   - Rest and busy share one crop box, so pose swaps never jump.
   - Pixels are area-averaged in linear light, then quantized to xterm
     16–255 in OKLab.
   - The earlier note that "cell aspect is corrected by stretching width"
     was wrong: the stretch was discarded by the fixed-size resize. Half-block
     pixels are square, so no stretch is needed.

5. **Measured fidelity.** `img2ascii --compare [--old DIR]` decodes the
   shipped `.txt` and scores it against the source mask. It reports
   silhouette IoU, mean ΔE (OKLab×100), and luminance SSIM, and writes
   side-by-side PNGs (source | render | ΔE heat | old). Art changes land with
   the before/after table in [import-sine-image.md](../import-sine-image.md).

6. **Runtime fit.** The shell never wraps, scrolls, or left-crops brand art.
   `src/brand_art.rs` decodes the half-block art and does three things:
   - area-scales it down to fit the pane, with no upscaling;
   - centres it with `Canvas::put_art`;
   - derives a mono silhouette for NO_COLOR or dumb terminals and for the
     error retint. Dark features become holes, so faces survive.
   The busy spinner sits on the pane's footer row instead of being appended
   to the art. One asset per pose; no size variants are shipped.

7. **Extension path.** New avatar or new pose = new source file(s) + `Job` in
   img2ascii + regenerate `.txt` + `Avatar` / `render_brand_lines` wiring.
   Steps: [import-sine-image.md](../import-sine-image.md).

## Consequences

- Regenerating art does not require changing shell logic unless a new
  `Avatar` variant is added. Art larger than a pane is scaled at runtime, but
  ≤48×22 cells keeps the Theme preview at native resolution.
- TUI snapshots ([ADR-0017](0017-tui-render-seam-and-snapshots.md)) cover
  every avatar × pose at 80×24 and 120×40.
- Source images should be committed with the `.txt` outputs so CI and
  contributors can re-run img2ascii without hunting assets.
- A PR that adds an avatar updates this ADR’s avatar list (or points at the
  how-to) in the same change set; [ADR-0014](0014-sine-assistant.md) layout row
  stays the product surface, not the conversion recipe.
- img2ascii stays out of the release workspace / image build graph; forgetting
  to regenerate `.txt` ships stale art.
