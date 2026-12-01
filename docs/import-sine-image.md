# Import a SINE brand image

How-to for adding or refreshing `:sine` left-top avatars. Normative rules:
[ADR-0015](adr/0015-sine-brand-avatars.md). Screen contract: [ADR-0014](adr/0014-sine-assistant.md).

## Pipeline

```text
assets/brand/<name>-rest|busy.(png|jpg)
        │
        ▼  cargo run --release --manifest-path tools/img2ascii/Cargo.toml -- assets/brand
assets/brand/<name>-rest|busy.txt     ← half-block ANSI (▀ fg/bg), 48×22 cells = 48×44 px
        │
        ▼  include_str! in src/sine_tui.rs  (+ Avatar in src/chrome.rs)
        ▼  src/brand_art.rs: scale-to-fit / mono at runtime
:sine left pane / :menu → Theme preview
```

| Path | Role |
|------|------|
| `assets/brand/*.{png,jpg}` | Source art (host; not copied into the image) |
| `assets/brand/*.txt` | Generated ANSI; Docker `COPY assets/brand/*.txt` |
| `tools/img2ascii` | Standalone converter (`JOBS` table = one entry per file) |
| `src/chrome.rs` | `Avatar` enum, Theme menu labels, `.avatar` persist |
| `src/sine_tui.rs` | `include_str!`, rest/busy swap in `render_brand_lines` |

Theme preview always shows **rest**. Busy is visible in `:sine` while work runs.

## Regenerate existing art

After editing a source image or img2ascii knobs:

```bash
cp -r assets/brand /tmp/brand_before          # keep the old art for --old
cargo run --release --manifest-path tools/img2ascii/Cargo.toml -- assets/brand
cargo run --release --manifest-path tools/img2ascii/Cargo.toml -- --compare assets/brand --old /tmp/brand_before
UPDATE_SNAPSHOTS=1 cargo test -p engram-shell snapshot
cargo run --manifest-path tools/tuisnap/Cargo.toml -- target/tui-snapshots /tmp/tui-png
```

`--compare` prints the scores and writes
`tools/img2ascii/target/avatar-compare/<name>.png`, laid out as source (masked)
| render | ΔE heat | old. In the heat panel, magenta is ink where the
source has none and blue is missing ink. Use `IMG2ASCII_DEBUG=/tmp/masks` to
dump each working-resolution mask, with the edge barrier shown in magenta.
Look at the PNGs, not only the numbers. Then commit the source, the `.txt`,
and the refreshed snapshots together.

### Fidelity record

Scored against the source subject mask (higher IoU/SSIM and lower ΔE are
better). "Before" is the pre-2026-11-30 solid-`█` converter.

| avatar | IoU before → after | ΔE before → after | SSIM before → after |
|--------|-------------------|-------------------|---------------------|
| navi | 0.832 → 0.978 | 14.6 → 4.5 | 0.702 → 0.960 |
| coffee-rest | 0.684 → 0.951 | 15.4 → 5.0 | 0.178 → 0.858 |
| coffee-busy | 0.809 → 0.982 | 11.2 → 3.8 | 0.375 → 0.957 |
| laptop-rest | 0.614 → 0.977 | 12.5 → 4.4 | 0.215 → 0.921 |
| laptop-busy | 0.733 → 0.942 | 17.6 → 6.1 | 0.145 → 0.815 |
| mana-rest | 0.859 → 0.965 | 18.9 → 3.7 | 0.503 → 0.887 |
| mana-busy | 0.774 → 0.939 | 18.5 → 4.6 | 0.402 → 0.906 |
| leaf-rest | 0.811 → 0.969 | 15.0 → 4.4 | 0.538 → 0.890 |
| leaf-busy | 0.829 → 0.938 | 13.4 → 5.7 | 0.529 → 0.777 |

## Add rest + busy for navi (or another single-pose avatar)

Navi today is one file (`navi.png` → `navi.txt`). `navi-clean.png` is a spare
source, not wired. To match coffee/laptop:

1. **Sources** under `assets/brand/`:
   - `navi-rest.png` — idle (from `navi-clean.png` / `navi.png` is fine)
   - `navi-busy.png` — working pose (pupil shift, glow, etc.)
2. **Jobs** in `tools/img2ascii/src/main.rs`: two entries in the same
   `group` (the group shares one crop box). Point `src` / `out` at the new
   names; remove or keep the single `navi.png` job.
3. **Regenerate** (command above).
4. **Runtime** in `src/sine_tui.rs`:
   - `include_str!` for `navi-rest.txt` and `navi-busy.txt`
   - In `render_brand_lines` for `Avatar::Navi`, pick busy vs rest like coffee:
     `BrandEyes::Busy(_) → busy`, else → rest
5. Rebuild. Update [ADR-0015](adr/0015-sine-brand-avatars.md) if the shipped
   pose set changes in a way reviewers need to see.

## Add a new avatar (new Theme entry)

1. Drop `myavatar-rest.*` and `myavatar-busy.*` in `assets/brand/`.
2. Add two `Job`s in img2ascii with a shared `group`. Start from
   `job(src, out, group, 0.9, 25.0, 0.0)` and check the mask with
   `IMG2ASCII_DEBUG`:
   - Subject the same colour as the backdrop (cream mug on cream) → pin it
     with `with_core(…, &[ell(…)])`; use `ring(…)` for handles.
   - Enclosed backdrop that should show through (a mug handle's hole) →
     `punch(…)`.
   - Busy pose shot in a scene (desk, room) → `with_roi(…, (x0, y0, x1, y1))`
     plus a higher edge threshold (≈1.8), since scene blur is soft.
   - Neon strokes on dark → higher edge threshold (≈2.5) and `keep_frac` > 0
     so separate strokes survive.
3. Regenerate and run `--compare`. Keep ≤ **48×22** cells (larger art is
   scaled down at runtime, but the Theme preview looks best at native size).
4. Extend `Avatar` in `src/chrome.rs`: `ALL`, `name`, `label`, `detail`, `parse`.
5. `include_str!` + match arm in `render_brand_lines` (preview stays on rest).
6. Rebuild. Menu Theme lists the new avatar from `Avatar::ALL`.

## Source image tips

- Roughly square; half-block pixels are square, so no aspect stretch is needed.
- Plain studio backdrops segment best. Scenes need an ROI and a core.
- Keep rest and busy at the **same pixel size**; the shared group crop then
  keeps the character still across the pose swap.
- Classic bunny (`docs/sine_image.txt`) is hand ASCII with live eye bounce; it
  does not go through img2ascii.

## Related

- [ADR-0015](adr/0015-sine-brand-avatars.md) — why build-time ANSI
- [ADR-0014](adr/0014-sine-assistant.md) — SINE layout
- [sine.md](sine.md) — operator how-to for the screen
