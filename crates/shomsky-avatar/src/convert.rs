//! Image → avatar conversion (feature `convert`).
//!
//! Pipeline (ADR-0015 presets, ADR-0018 imports):
//! 1. **Subject mask.** Use alpha when the source has it. Otherwise flood the
//!    background from the border through flat pixels of a blurred OKLab image.
//!    The subject outline is an edge barrier, so a subject the same colour as
//!    the backdrop still separates. Optional hints (presets only): core
//!    ellipses/rings pinned as subject, an ROI box for scene shots, and
//!    hole punching for handles.
//! 2. **Crop** to the subject bbox (a cutout) or to the whole frame (a card),
//!    at the grid aspect.
//! 3. **Area-average** onto `cols × 2·rows` pixels in linear light, weighted
//!    by the mask. A pixel is ink when at least half its footprint is subject.
//! 4. **Quantize** to xterm 16–255 in OKLab ([`crate::color::nearest`]).

use std::collections::VecDeque;
use std::path::Path;

use image::imageops::FilterType;
use image::RgbaImage;

use crate::art::{self, Art};
use crate::color::{de, linear_to_srgb, luma, oklab, srgb_to_linear};

/// Working resolution (long side) for masking and averaging.
pub const WORK: u32 = 384;
/// Terminal background used for previews and SSIM compositing.
pub const TERM_BG: [u8; 3] = [14, 14, 18];

/// Ellipse (or ring, when `inner > 0`) in image fractions that is always
/// subject.
#[derive(Debug, Clone, Copy)]
pub struct Core {
    pub cx: f32,
    pub cy: f32,
    pub rx: f32,
    pub ry: f32,
    pub inner: f32,
}

/// Background-removal knobs. [`MaskOpts::default`] is tuned for imports:
/// one subject on a plain or softly lit backdrop.
#[derive(Debug, Clone)]
pub struct MaskOpts {
    /// Max gradient (OKLab×100/px after blur) the background flood may cross.
    pub grow_tol: f32,
    /// Max distance from the border median for background (loose).
    pub bg_tol: f32,
    /// Keep components ≥ this fraction of the largest (0 = largest only).
    pub keep_frac: f32,
    /// Barrier dilation radius (seals gaps in soft outlines).
    pub seal: u32,
    /// Opening radius (detaches thin bridges to props).
    pub open: u32,
    /// Box (x0, y0, x1, y1 fractions) outside of which nothing is subject.
    pub roi: Option<(f32, f32, f32, f32)>,
    pub core: Vec<Core>,
    /// Make enclosed backdrop-coloured regions transparent (mug handles).
    pub punch: bool,
    /// When the mask comes out hollow (backdrop leaked into a subject the
    /// same colour as it), retry once with a core ellipse pinned at the
    /// subject's centre — the trick the hand-tuned presets use. Imports only.
    pub auto_repair: bool,
}

impl Default for MaskOpts {
    fn default() -> Self {
        Self {
            grow_tol: 0.9,
            bg_tol: 25.0,
            keep_frac: 0.05,
            seal: 3,
            open: 1,
            roi: None,
            core: Vec::new(),
            punch: false,
            auto_repair: true,
        }
    }
}

/// A source image at working resolution with its subject mask.
pub struct Work {
    pub w: u32,
    pub h: u32,
    pub rgb: Vec<[u8; 3]>,
    pub mask: Vec<bool>,
    /// Edge barrier used by the flood (debug views).
    pub barrier: Vec<bool>,
    pub has_alpha: bool,
}

/// Largest accepted source side in pixels. Avatars are 48×44 px, so this is
/// generous; it exists so a hostile file cannot claim enormous dimensions.
pub const MAX_SIDE: u32 = 8192;
/// Cap on decoder allocations (the library default is 512 MiB).
pub const MAX_ALLOC: u64 = 256 * 1024 * 1024;

fn limits() -> image::Limits {
    let mut l = image::Limits::default();
    l.max_image_width = Some(MAX_SIDE);
    l.max_image_height = Some(MAX_SIDE);
    l.max_alloc = Some(MAX_ALLOC);
    l
}

/// Decode an untrusted PNG/JPEG under explicit size limits.
pub fn load(path: &Path, opts: &MaskOpts) -> Result<Work, String> {
    let err = |e: image::ImageError| match e {
        image::ImageError::Limits(_) => format!(
            "{}: image too large (max {MAX_SIDE}×{MAX_SIDE} px, {} MiB decoded)",
            path.display(),
            MAX_ALLOC / (1024 * 1024)
        ),
        e => format!("{}: {e}", path.display()),
    };
    let mut reader = image::ImageReader::open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .with_guessed_format()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    reader.limits(limits());
    // into_rgba8 reuses the buffer when the source already is RGBA.
    let img = reader.decode().map_err(err)?.into_rgba8();
    Ok(from_image(&img, opts))
}

pub fn from_image(img: &RgbaImage, opts: &MaskOpts) -> Work {
    let (ow, oh) = img.dimensions();
    let scale = WORK as f32 / ow.max(oh).max(1) as f32;
    let (w, h) = (
        ((ow as f32 * scale).round() as u32).max(1),
        ((oh as f32 * scale).round() as u32).max(1),
    );
    let small: RgbaImage = image::imageops::resize(img, w, h, FilterType::Triangle);
    let rgb: Vec<[u8; 3]> = small.pixels().map(|p| [p[0], p[1], p[2]]).collect();
    let has_alpha = small.pixels().any(|p| p[3] < 250);
    let (mask, barrier) = if has_alpha {
        (small.pixels().map(|p| p[3] >= 128).collect(), vec![false; rgb.len()])
    } else {
        let first = subject_mask(&rgb, w, h, opts);
        match repair_core(&first.0, w, h).filter(|_| opts.auto_repair && opts.core.is_empty()) {
            Some(core) => {
                let mut retry = opts.clone();
                retry.core = vec![core];
                let second = subject_mask(&rgb, w, h, &retry);
                if solidity(&second.0, w, h) > solidity(&first.0, w, h) {
                    second
                } else {
                    first
                }
            }
            None => first,
        }
    };
    Work {
        w,
        h,
        rgb,
        mask,
        barrier,
        has_alpha,
    }
}

fn subject_mask(rgb: &[[u8; 3]], w: u32, h: u32, job: &MaskOpts) -> (Vec<bool>, Vec<bool>) {
    let n = (w * h) as usize;
    let lab: Vec<[f32; 3]> = rgb.iter().map(|&p| oklab(p)).collect();
    let soft = box_blur(&box_blur(&lab, w, h), w, h);
    let grad = gradient(&soft, w, h);
    let border: Vec<usize> = (0..w)
        .flat_map(|x| [x as usize, ((h - 1) * w + x) as usize])
        .chain((0..h).flat_map(|y| [(y * w) as usize, (y * w + w - 1) as usize]))
        .collect();
    let bg = median_lab(border.iter().map(|&i| soft[i]));

    // Thicken the edge barrier so soft or broken outlines have no 1–2px gaps.
    let mut barrier: Vec<bool> = grad.iter().map(|&g| g >= job.grow_tol).collect();
    for _ in 0..job.seal {
        barrier = dilate(&barrier, w, h);
    }
    let frac = |i: usize| ((i as u32 % w) as f32 / w as f32, (i as u32 / w) as f32 / h as f32);
    let in_core = |i: usize| {
        let (x, y) = frac(i);
        job.core.iter().any(|c| {
            let r = (((x - c.cx) / c.rx).powi(2) + ((y - c.cy) / c.ry).powi(2)).sqrt();
            r <= 1.0 && r >= c.inner
        })
    };
    let outside_roi = |i: usize| {
        job.roi.is_some_and(|(x0, y0, x1, y1)| {
            let (x, y) = frac(i);
            x < x0 || x > x1 || y < y0 || y > y1
        })
    };
    let passable = |i: usize| !in_core(i) && !barrier[i] && de(soft[i], bg) < job.bg_tol;
    let mut is_bg = vec![false; n];
    let mut q = VecDeque::new();
    // Everything outside the ROI is background and seeds the flood.
    for i in 0..n {
        if outside_roi(i) {
            is_bg[i] = true;
            q.push_back(i);
        }
    }
    for &i in &border {
        if !is_bg[i] && passable(i) {
            is_bg[i] = true;
            q.push_back(i);
        }
    }
    while let Some(i) = q.pop_front() {
        for j in neighbours(i, w, h) {
            if !is_bg[j] && passable(j) {
                is_bg[j] = true;
                q.push_back(j);
            }
        }
    }
    // The flood stops *on* the edge band; grow background into edge pixels
    // that still look like background so outlines hug the subject.
    for _ in 0..job.seal + 2 {
        let grown: Vec<bool> = (0..n)
            .map(|i| {
                is_bg[i]
                    || (!in_core(i)
                        && de(soft[i], bg) < job.bg_tol * 0.5
                        && neighbours(i, w, h).any(|j| is_bg[j]))
            })
            .collect();
        is_bg = grown;
    }
    let mut subject: Vec<bool> = is_bg.iter().map(|b| !b).collect();
    if job.roi.is_some() {
        for (i, s) in subject.iter_mut().enumerate() {
            if outside_roi(i) {
                *s = false;
            }
        }
    }
    for _ in 0..job.open {
        subject = erode(&subject, w, h);
    }
    for _ in 0..job.open {
        subject = dilate(&subject, w, h);
    }
    drop_border_components(&mut subject, w, h);
    keep_components(&mut subject, w, h, job.keep_frac);
    // Holes are judged against the backdrop near the subject (vignettes).
    let local_bg = bbox(&subject, w)
        .map(|(x0, y0, x1, y1)| {
            median_lab(
                (0..n)
                    .filter(|&i| {
                        let (x, y) = (i as u32 % w, i as u32 / w);
                        is_bg[i] && !subject[i] && x >= x0 && x <= x1 && y >= y0 && y <= y1
                    })
                    .map(|i| soft[i]),
            )
        })
        .unwrap_or(bg);
    fill_holes(&mut subject, w, h, &soft, local_bg);
    // Enclosed backdrop the flood could not reach (a mug handle's hole).
    let enclosed: Vec<bool> = (0..n).map(|i| job.punch && subject[i] && passable(i)).collect();
    for c in components(&enclosed, w, h, true) {
        if c.len() < (n / 500).max(1) {
            continue;
        }
        let mean = mean_lab(&c, &soft);
        if de(mean, local_bg) < 5.0 {
            for i in c {
                subject[i] = false;
            }
        }
    }
    (subject, barrier)
}

fn mean_lab(c: &[usize], lab: &[[f32; 3]]) -> [f32; 3] {
    let mut mean = [0.0f32; 3];
    for &i in c {
        for k in 0..3 {
            mean[k] += lab[i][k] / c.len() as f32;
        }
    }
    mean
}

fn box_blur(src: &[[f32; 3]], w: u32, h: u32) -> Vec<[f32; 3]> {
    (0..src.len())
        .map(|i| {
            let mut acc = src[i];
            let mut k = 1.0;
            for j in neighbours(i, w, h) {
                for c in 0..3 {
                    acc[c] += src[j][c];
                }
                k += 1.0;
            }
            [acc[0] / k, acc[1] / k, acc[2] / k]
        })
        .collect()
}

/// Sobel magnitude in OKLab×100 units per pixel.
fn gradient(lab: &[[f32; 3]], w: u32, h: u32) -> Vec<f32> {
    let at = |x: i32, y: i32| {
        let x = x.clamp(0, w as i32 - 1) as u32;
        let y = y.clamp(0, h as i32 - 1) as u32;
        lab[(y * w + x) as usize]
    };
    (0..lab.len())
        .map(|i| {
            let (x, y) = ((i as u32 % w) as i32, (i as u32 / w) as i32);
            let mut g2 = 0.0;
            for c in 0..3 {
                let gx = (at(x + 1, y - 1)[c] + 2.0 * at(x + 1, y)[c] + at(x + 1, y + 1)[c])
                    - (at(x - 1, y - 1)[c] + 2.0 * at(x - 1, y)[c] + at(x - 1, y + 1)[c]);
                let gy = (at(x - 1, y + 1)[c] + 2.0 * at(x, y + 1)[c] + at(x + 1, y + 1)[c])
                    - (at(x - 1, y - 1)[c] + 2.0 * at(x, y - 1)[c] + at(x + 1, y - 1)[c]);
                g2 += (gx * gx + gy * gy) / 64.0;
            }
            g2.sqrt()
        })
        .collect()
}

fn median_lab(it: impl Iterator<Item = [f32; 3]>) -> [f32; 3] {
    let v: Vec<[f32; 3]> = it.collect();
    let mut out = [0.0; 3];
    if v.is_empty() {
        return out;
    }
    for (c, o) in out.iter_mut().enumerate() {
        let mut ch: Vec<f32> = v.iter().map(|p| p[c]).collect();
        ch.sort_by(f32::total_cmp);
        *o = ch[ch.len() / 2];
    }
    out
}

fn neighbours(i: usize, w: u32, h: u32) -> impl Iterator<Item = usize> {
    let (x, y) = ((i as u32 % w) as i32, (i as u32 / w) as i32);
    [(1, 0), (-1, 0), (0, 1), (0, -1)]
        .into_iter()
        .filter_map(move |(dx, dy)| {
            let (nx, ny) = (x + dx, y + dy);
            (nx >= 0 && ny >= 0 && nx < w as i32 && ny < h as i32)
                .then(|| (ny as u32 * w + nx as u32) as usize)
        })
}

fn erode(m: &[bool], w: u32, h: u32) -> Vec<bool> {
    (0..m.len())
        .map(|i| m[i] && neighbours(i, w, h).all(|j| m[j]))
        .collect()
}

fn dilate(m: &[bool], w: u32, h: u32) -> Vec<bool> {
    (0..m.len())
        .map(|i| m[i] || neighbours(i, w, h).any(|j| m[j]))
        .collect()
}

fn components(m: &[bool], w: u32, h: u32, want: bool) -> Vec<Vec<usize>> {
    let mut seen = vec![false; m.len()];
    let mut out = Vec::new();
    for s in 0..m.len() {
        if m[s] != want || seen[s] {
            continue;
        }
        seen[s] = true;
        let mut stack = vec![s];
        let mut comp = Vec::new();
        while let Some(i) = stack.pop() {
            comp.push(i);
            for j in neighbours(i, w, h) {
                if m[j] == want && !seen[j] {
                    seen[j] = true;
                    stack.push(j);
                }
            }
        }
        out.push(comp);
    }
    out
}

fn touches_border(c: &[usize], w: u32, h: u32) -> bool {
    c.iter().any(|&i| {
        let (x, y) = (i as u32 % w, i as u32 / w);
        x == 0 || y == 0 || x == w - 1 || y == h - 1
    })
}

fn keep_components(m: &mut [bool], w: u32, h: u32, keep_frac: f32) {
    let comps = components(m, w, h, true);
    let largest = comps.iter().map(Vec::len).max().unwrap_or(0);
    let min = if keep_frac <= 0.0 {
        largest
    } else {
        ((largest as f32 * keep_frac) as usize).max(1)
    };
    for c in comps {
        if c.len() < min {
            for i in c {
                m[i] = false;
            }
        }
    }
}

/// Enclosed non-subject regions are features (eyes, mouth) and get filled —
/// unless they look like the backdrop showing through.
fn fill_holes(m: &mut [bool], w: u32, h: u32, lab: &[[f32; 3]], bg: [f32; 3]) {
    for c in components(m, w, h, false) {
        if touches_border(&c, w, h) {
            continue;
        }
        let tiny = c.len() < (w * h / 2000) as usize;
        if tiny || de(mean_lab(&c, lab), bg) > 6.0 {
            for i in c {
                m[i] = true;
            }
        }
    }
}

/// Props cut off by the frame touch the border; the character usually does
/// not. Drop such components unless nothing else is left.
fn drop_border_components(m: &mut [bool], w: u32, h: u32) {
    let comps = components(m, w, h, true);
    if comps.iter().all(|c| touches_border(c, w, h)) {
        return;
    }
    for c in comps.iter().filter(|c| touches_border(c, w, h)) {
        for &i in c {
            m[i] = false;
        }
    }
}

/// Pixels inside both their row span and column span — the mask's filled
/// outline (holes and leaks filled in).
fn solid_fill(m: &[bool], w: u32, h: u32) -> Vec<bool> {
    let span = |v: &mut dyn Iterator<Item = (usize, bool)>| {
        let on: Vec<usize> = v.filter(|p| p.1).map(|p| p.0).collect();
        on.first().copied().zip(on.last().copied())
    };
    let rows: Vec<_> = (0..h)
        .map(|y| span(&mut (0..w).map(|x| (x as usize, m[(y * w + x) as usize]))))
        .collect();
    let cols: Vec<_> = (0..w)
        .map(|x| span(&mut (0..h).map(|y| (y as usize, m[(y * w + x) as usize]))))
        .collect();
    let inside = |s: Option<(usize, usize)>, v: usize| s.is_some_and(|(a, b)| a <= v && v <= b);
    (0..m.len())
        .map(|i| {
            let (x, y) = ((i as u32 % w) as usize, (i as u32 / w) as usize);
            inside(rows[y], x) && inside(cols[x], y)
        })
        .collect()
}

/// Mask area ÷ filled-outline area: ~0.8–1 for a clean cutout, low when the
/// backdrop leaked into the subject and left only its rim.
pub fn solidity(m: &[bool], w: u32, h: u32) -> f32 {
    let solid = solid_fill(m, w, h).iter().filter(|&&b| b).count();
    if solid == 0 {
        return 0.0;
    }
    m.iter().filter(|&&b| b).count() as f32 / solid as f32
}

const HOLLOW: f32 = 0.6;

/// A core ellipse for a hollow mask: centred on the filled outline, covering
/// its middle so the flood cannot eat the body.
fn repair_core(m: &[bool], w: u32, h: u32) -> Option<Core> {
    if solidity(m, w, h) >= HOLLOW {
        return None;
    }
    let (x0, y0, x1, y1) = bbox(&solid_fill(m, w, h), w)?;
    let (bw, bh) = ((x1 - x0 + 1) as f32 / w as f32, (y1 - y0 + 1) as f32 / h as f32);
    Some(Core {
        cx: (x0 + x1) as f32 / 2.0 / w as f32,
        cy: (y0 + y1) as f32 / 2.0 / h as f32,
        rx: bw * 0.36,
        ry: bh * 0.36,
        inner: 0.0,
    })
}

pub fn bbox(m: &[bool], w: u32) -> Option<(u32, u32, u32, u32)> {
    let mut b: Option<(u32, u32, u32, u32)> = None;
    for (i, &on) in m.iter().enumerate() {
        if on {
            let (x, y) = (i as u32 % w, i as u32 / w);
            b = Some(match b {
                None => (x, y, x, y),
                Some((x0, y0, x1, y1)) => (x0.min(x), y0.min(y), x1.max(x), y1.max(y)),
            });
        }
    }
    b
}

pub fn union(a: (u32, u32, u32, u32), b: (u32, u32, u32, u32)) -> (u32, u32, u32, u32) {
    (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3))
}

// ── Resampling ──────────────────────────────────────────────────────────────

/// sRGB pixel grid, `None` = transparent.
pub type Grid = Vec<Option<[u8; 3]>>;

/// Area-average a work region (x, y, w, h in work px; may exceed the image)
/// onto a `gw × gh` grid, weighting by `mask`.
pub fn resample(work: &Work, mask: &[bool], region: (f32, f32, f32, f32), gw: u32, gh: u32) -> Grid {
    let (rx, ry, rw, rh) = region;
    let mut grid = Vec::with_capacity((gw * gh) as usize);
    for gy in 0..gh {
        for gx in 0..gw {
            let sx0 = rx + rw * gx as f32 / gw as f32;
            let sx1 = rx + rw * (gx + 1) as f32 / gw as f32;
            let sy0 = ry + rh * gy as f32 / gh as f32;
            let sy1 = ry + rh * (gy + 1) as f32 / gh as f32;
            let (mut total, mut ink) = (0.0f32, 0.0f32);
            let mut acc = [0.0f32; 3];
            let mut y = sy0.floor() as i32;
            while (y as f32) < sy1 {
                let fy = (sy1.min(y as f32 + 1.0) - sy0.max(y as f32)).max(0.0);
                let mut x = sx0.floor() as i32;
                while (x as f32) < sx1 {
                    let fx = (sx1.min(x as f32 + 1.0) - sx0.max(x as f32)).max(0.0);
                    let a = fx * fy;
                    total += a;
                    if x >= 0 && y >= 0 && (x as u32) < work.w && (y as u32) < work.h {
                        let i = (y as u32 * work.w + x as u32) as usize;
                        if mask[i] {
                            ink += a;
                            for c in 0..3 {
                                acc[c] += a * srgb_to_linear(work.rgb[i][c]);
                            }
                        }
                    }
                    x += 1;
                }
                y += 1;
            }
            grid.push(if total > 0.0 && ink / total >= 0.5 {
                Some([
                    linear_to_srgb(acc[0] / ink),
                    linear_to_srgb(acc[1] / ink),
                    linear_to_srgb(acc[2] / ink),
                ])
            } else {
                None
            });
        }
    }
    grid
}

/// Expand a bbox (with 4% padding) to the grid aspect, centred.
pub fn crop_region(b: (u32, u32, u32, u32), gw: u32, gh: u32) -> (f32, f32, f32, f32) {
    let (x0, y0, x1, y1) = b;
    let (bw, bh) = ((x1 - x0 + 1) as f32, (y1 - y0 + 1) as f32);
    let pad = 0.04 * bw.max(bh);
    let (mut w, mut h) = (bw + 2.0 * pad, bh + 2.0 * pad);
    let target = gw as f32 / gh as f32;
    if w / h < target {
        w = h * target;
    } else {
        h = w / target;
    }
    let cx = x0 as f32 + bw / 2.0;
    let cy = y0 as f32 + bh / 2.0;
    (cx - w / 2.0, cy - h / 2.0, w, h)
}

/// Cut the subject out, cropped to `crop` (usually the subject bbox, or the
/// union across poses so they share an anchor).
pub fn render_cutout(work: &Work, crop: (u32, u32, u32, u32), cols: u32, rows: u32) -> Art {
    let (gw, gh) = (cols, rows * 2);
    let grid = resample(work, &work.mask, crop_region(crop, gw, gh), gw, gh);
    art::from_rgb(gw as usize, gh as usize, &grid)
}

/// The whole picture, backdrop kept, centre-cropped to the grid aspect.
pub fn render_card(work: &Work, cols: u32, rows: u32) -> Art {
    let (gw, gh) = (cols, rows * 2);
    let target = gw as f32 / gh as f32;
    let (iw, ih) = (work.w as f32, work.h as f32);
    let (w, h) = if iw / ih > target { (ih * target, ih) } else { (iw, iw / target) };
    let region = ((iw - w) / 2.0, (ih - h) / 2.0, w, h);
    let full = vec![true; work.mask.len()];
    let grid = resample(work, &full, region, gw, gh);
    art::from_rgb(gw as usize, gh as usize, &grid)
}

// ── Scoring ─────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Score {
    /// Silhouette intersection-over-union vs the source subject.
    pub iou: f32,
    /// Mean colour error (OKLab×100) over shared ink.
    pub de: f32,
    /// Luminance SSIM composited on the terminal background.
    pub ssim: f32,
}

/// Source subject resampled onto the render's ink bbox — what the render
/// would be if it were perfect at this resolution.
pub fn reference_for(work: &Work, render: &Grid, w: u32, h: u32) -> Grid {
    let mut out = vec![None; (w * h) as usize];
    let rmask: Vec<bool> = render.iter().map(Option::is_some).collect();
    let (Some(rb), Some(sb)) = (bbox(&rmask, w), bbox(&work.mask, work.w)) else {
        return out;
    };
    let (rw, rh) = (rb.2 - rb.0 + 1, rb.3 - rb.1 + 1);
    let region = (
        sb.0 as f32,
        sb.1 as f32,
        (sb.2 - sb.0 + 1) as f32,
        (sb.3 - sb.1 + 1) as f32,
    );
    let sub = resample(work, &work.mask, region, rw, rh);
    for y in 0..rh {
        for x in 0..rw {
            out[((rb.1 + y) * w + rb.0 + x) as usize] = sub[(y * rw + x) as usize];
        }
    }
    out
}

pub fn score_grids(render: &Grid, reference: &Grid, w: u32, h: u32) -> Score {
    let (mut inter, mut uni, mut de_sum) = (0usize, 0usize, 0.0f32);
    for (a, b) in render.iter().zip(reference) {
        match (a, b) {
            (Some(x), Some(y)) => {
                inter += 1;
                uni += 1;
                de_sum += de(oklab(*x), oklab(*y));
            }
            (Some(_), None) | (None, Some(_)) => uni += 1,
            _ => {}
        }
    }
    let lum = |p: Option<[u8; 3]>| luma(p.unwrap_or(TERM_BG));
    let (c1, c2) = ((0.01f32 * 255.0).powi(2), (0.03f32 * 255.0).powi(2));
    let (mut ssim_sum, mut wins) = (0.0f32, 0usize);
    let mut y = 0;
    while y + 8 <= h {
        let mut x = 0;
        while x + 8 <= w {
            let px: Vec<(f32, f32)> = (0..64)
                .map(|k| {
                    let i = ((y + k / 8) * w + x + k % 8) as usize;
                    (lum(render[i]), lum(reference[i]))
                })
                .collect();
            let ma = px.iter().map(|p| p.0).sum::<f32>() / 64.0;
            let mb = px.iter().map(|p| p.1).sum::<f32>() / 64.0;
            let (mut va, mut vb, mut cov) = (0.0f32, 0.0f32, 0.0f32);
            for (a, b) in &px {
                va += (a - ma).powi(2);
                vb += (b - mb).powi(2);
                cov += (a - ma) * (b - mb);
            }
            va /= 63.0;
            vb /= 63.0;
            cov /= 63.0;
            ssim_sum += ((2.0 * ma * mb + c1) * (2.0 * cov + c2))
                / ((ma * ma + mb * mb + c1) * (va + vb + c2));
            wins += 1;
            x += 4;
        }
        y += 4;
    }
    Score {
        iou: if uni == 0 { 0.0 } else { inter as f32 / uni as f32 },
        de: if inter == 0 { f32::NAN } else { de_sum / inter as f32 },
        ssim: if wins == 0 { 0.0 } else { ssim_sum / wins as f32 },
    }
}

/// Score shipped/imported art against its source.
pub fn score(art: &Art, work: &Work) -> Score {
    let grid = art.rgb();
    let reference = reference_for(work, &grid, art.w as u32, art.h as u32);
    score_grids(&grid, &reference, art.w as u32, art.h as u32)
}

// ── Import guidance ─────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Confidence {
    High,
    Medium,
    Low,
}

impl Confidence {
    pub fn as_str(self) -> &'static str {
        match self {
            Confidence::High => "high",
            Confidence::Medium => "medium",
            Confidence::Low => "low",
        }
    }
}

/// How trustworthy an automatic cutout looks. A self-score against the same
/// mask is always high, so this checks the mask's *shape* for failure signs.
#[derive(Debug, Clone)]
pub struct Assessment {
    pub confidence: Confidence,
    pub reasons: Vec<String>,
    /// Subject share of the frame (0–1).
    pub coverage: f32,
}

pub fn assess(work: &Work) -> Assessment {
    let n = work.mask.len().max(1);
    let on = work.mask.iter().filter(|&&m| m).count();
    let coverage = on as f32 / n as f32;
    let mut reasons = Vec::new();
    let mut penalty = 0;
    if work.has_alpha {
        return Assessment {
            confidence: Confidence::High,
            reasons: vec!["transparent PNG — alpha used directly".into()],
            coverage,
        };
    }
    if coverage < 0.03 {
        reasons.push(format!("subject is tiny ({:.0}% of frame)", coverage * 100.0));
        penalty += 2;
    } else if coverage > 0.80 {
        reasons.push(format!(
            "subject fills {:.0}% of the frame — backdrop not found",
            coverage * 100.0
        ));
        penalty += 2;
    }
    let comps = components(&work.mask, work.w, work.h, true);
    if comps.len() > 3 {
        reasons.push(format!("{} separate pieces", comps.len()));
        penalty += 1;
    }
    if comps.iter().any(|c| touches_border(c, work.w, work.h)) {
        reasons.push("subject touches the frame edge".into());
        penalty += 1;
    }
    if on > 0 && solidity(&work.mask, work.w, work.h) < HOLLOW {
        reasons.push("cutout looks hollow — backdrop leaked into the subject".into());
        penalty += 2;
    }
    let confidence = match penalty {
        0 => Confidence::High,
        1 => Confidence::Medium,
        _ => Confidence::Low,
    };
    if reasons.is_empty() {
        reasons.push("clean backdrop, single subject".into());
    }
    Assessment {
        confidence,
        reasons,
        coverage,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    /// A light disc with two dark "eyes" on a soft vertical gradient.
    fn synthetic() -> RgbaImage {
        RgbaImage::from_fn(200, 200, |x, y| {
            let (dx, dy) = (x as f32 - 100.0, y as f32 - 105.0);
            let bg = 200 - (y / 10) as u8;
            if (dx - 25.0).powi(2) + (dy + 10.0).powi(2) < 60.0
                || (dx + 25.0).powi(2) + (dy + 10.0).powi(2) < 60.0
            {
                Rgba([20, 20, 30, 255])
            } else if dx * dx + dy * dy < 60.0 * 60.0 {
                Rgba([80, 170, 240, 255])
            } else {
                Rgba([bg, bg, bg + 5, 255])
            }
        })
    }

    #[test]
    fn cutout_finds_the_disc_and_keeps_its_eyes() {
        let work = from_image(&synthetic(), &MaskOpts::default());
        let a = assess(&work);
        assert_eq!(a.confidence, Confidence::High, "{:?}", a.reasons);
        let art = render_cutout(&work, bbox(&work.mask, work.w).unwrap(), 24, 11);
        let s = score(&art, &work);
        assert!(s.iou > 0.9 && s.ssim > 0.7, "{s:?}");
        // Dark eye pixels survive inside the body.
        assert!(art.px.iter().flatten().any(|&c| luma(crate::color::xterm(c)) < 60.0));
    }

    #[test]
    fn hollow_masks_are_flagged() {
        let (w, h) = (20u32, 20u32);
        // A ring: rim only, centre missing.
        let ring: Vec<bool> = (0..w * h)
            .map(|i| {
                let (x, y) = ((i % w) as f32 - 9.5, (i / w) as f32 - 9.5);
                let r = (x * x + y * y).sqrt();
                (7.0..9.0).contains(&r)
            })
            .collect();
        assert!(solidity(&ring, w, h) < HOLLOW);
        assert!(repair_core(&ring, w, h).is_some());
        let disc: Vec<bool> = (0..w * h)
            .map(|i| {
                let (x, y) = ((i % w) as f32 - 9.5, (i / w) as f32 - 9.5);
                x * x + y * y < 81.0
            })
            .collect();
        assert!(solidity(&disc, w, h) > 0.9);
        assert!(repair_core(&disc, w, h).is_none());
    }

    #[test]
    fn card_keeps_the_backdrop() {
        let work = from_image(&synthetic(), &MaskOpts::default());
        let art = render_card(&work, 24, 11);
        assert!(art.px.iter().all(Option::is_some));
        assert_eq!(art.cells(), (24, 11));
    }

    #[test]
    fn oversized_images_are_refused_with_a_clear_error() {
        let dir = std::env::temp_dir().join(format!("avatar-limits-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // 1 px tall but wider than MAX_SIDE: tiny file, huge claimed width.
        let wide = dir.join("wide.png");
        RgbaImage::new(MAX_SIDE + 1, 1).save(&wide).unwrap();
        let e = load(&wide, &MaskOpts::default()).err().expect("refused");
        assert!(e.contains("image too large"), "{e}");
        // Within limits still loads.
        let ok = dir.join("ok.png");
        synthetic().save(&ok).unwrap();
        assert!(load(&ok, &MaskOpts::default()).is_ok());
        // Not an image at all.
        let junk = dir.join("junk.png");
        std::fs::write(&junk, b"not a png").unwrap();
        assert!(load(&junk, &MaskOpts::default()).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn crop_region_matches_grid_aspect() {
        let (_, _, w, h) = crop_region((10, 10, 109, 59), 48, 44);
        assert!((w / h - 48.0 / 44.0).abs() < 1e-3);
    }
}
