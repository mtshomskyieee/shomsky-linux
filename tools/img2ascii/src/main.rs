//! Build-time converter for the built-in `:sine` brand avatars (ADR-0015).
//!
//! ```text
//! cargo run --release --manifest-path tools/img2ascii/Cargo.toml -- assets/brand
//! cargo run --release --manifest-path tools/img2ascii/Cargo.toml -- --compare assets/brand [--old DIR]
//! ```
//!
//! The pipeline itself (subject mask, crop, half-block encoding, OKLab
//! quantization, scoring) lives in `crates/shomsky-avatar`, shared with the
//! runtime `shomsky-avatar` importer (ADR-0018). This tool only holds the
//! hand-tuned per-preset hints (`JOBS`) and the side-by-side review panels.
//!
//! `IMG2ASCII_DEBUG=DIR` dumps each working-resolution mask (edge barrier in
//! magenta).

use std::fs;
use std::path::{Path, PathBuf};

use image::{Rgb, RgbImage};
use shomsky_avatar::art::{self, Art};
use shomsky_avatar::color::{de, oklab};
use shomsky_avatar::convert::{self, Core, Grid, MaskOpts, Work, TERM_BG};

struct Job {
    src: &'static str,
    out: &'static str,
    /// Jobs sharing a group share one crop box (rest/busy pairs).
    group: &'static str,
    grow_tol: f32,
    bg_tol: f32,
    keep_frac: f32,
    roi: Option<(f32, f32, f32, f32)>,
    core: &'static [Core],
    punch: bool,
}

impl Job {
    fn opts(&self) -> MaskOpts {
        MaskOpts {
            grow_tol: self.grow_tol,
            bg_tol: self.bg_tol,
            keep_frac: self.keep_frac,
            seal: 3,
            open: 1,
            roi: self.roi,
            core: self.core.to_vec(),
            punch: self.punch,
            // Presets are hand-tuned; keep their output reproducible.
            auto_repair: false,
        }
    }
}

const fn job(
    src: &'static str,
    out: &'static str,
    group: &'static str,
    grow_tol: f32,
    bg_tol: f32,
    keep_frac: f32,
) -> Job {
    Job {
        src,
        out,
        group,
        grow_tol,
        bg_tol,
        keep_frac,
        roi: None,
        core: &[],
        punch: false,
    }
}

const fn ell(cx: f32, cy: f32, rx: f32, ry: f32) -> Core {
    Core { cx, cy, rx, ry, inner: 0.0 }
}

const fn ring(cx: f32, cy: f32, rx: f32, ry: f32, inner: f32) -> Core {
    Core { cx, cy, rx, ry, inner }
}

const fn with_roi(mut j: Job, roi: (f32, f32, f32, f32)) -> Job {
    j.roi = Some(roi);
    j
}

const fn with_core(mut j: Job, core: &'static [Core]) -> Job {
    j.core = core;
    j
}

/// Make enclosed backdrop-coloured regions transparent (mug handles).
const fn punch(mut j: Job) -> Job {
    j.punch = true;
    j
}

const JOBS: &[Job] = &[
    // Neon strokes on navy with a radial glow: the glow is a smooth gradient,
    // so the flood eats it while the strokes stay (several components).
    job("navi.png", "navi.txt", "navi", 2.5, 30.0, 0.02),
    // Cream mug on a cream floor — colours match (ΔE≈2); only the outline
    // separates them, and the arms meet the body with no edge. Core ellipses
    // pin the body and the handle's outer arc.
    punch(with_core(
        job("coffee-rest.jpg", "coffee-rest.txt", "coffee", 0.9, 25.0, 0.0),
        &[ell(0.46, 0.50, 0.28, 0.30), ring(0.825, 0.445, 0.108, 0.165, 0.62)],
    )),
    punch(with_core(
        job("coffee-busy.jpg", "coffee-busy.txt", "coffee", 0.9, 25.0, 0.0),
        &[ell(0.46, 0.52, 0.24, 0.26)],
    )),
    job("laptop-rest.jpg", "laptop-rest.txt", "laptop", 0.9, 25.0, 0.0),
    // Busy laptop sits in a desk scene (plant, lamp, mug, notebook); its
    // outline is crisp, so a higher edge threshold lets the flood clear the
    // blurred desk.
    with_core(
        with_roi(
            job("laptop-busy.jpg", "laptop-busy.txt", "laptop", 1.8, 40.0, 0.0),
            (0.08, 0.17, 0.95, 0.88),
        ),
        &[ell(0.50, 0.45, 0.28, 0.20), ell(0.56, 0.73, 0.30, 0.06)],
    ),
    // Translucent blue flame on grey with a blue floor glow.
    job("mana-rest.jpg", "mana-rest.txt", "mana", 0.9, 25.0, 0.0),
    // Busy flame floats in a blurred room; keep the ball, drop the sparks.
    with_core(
        with_roi(
            job("mana-busy.jpg", "mana-busy.txt", "mana", 1.8, 40.0, 0.0),
            (0.17, 0.08, 0.92, 0.86),
        ),
        &[ell(0.47, 0.58, 0.22, 0.22)],
    ),
    job("leaf-rest.jpg", "leaf-rest.txt", "leaf", 0.9, 25.0, 0.0),
    job("leaf-busy.jpg", "leaf-busy.txt", "leaf", 0.9, 25.0, 0.0),
];

fn load(dir: &Path, job: &Job) -> Result<Work, String> {
    let work = convert::load(&dir.join(job.src), &job.opts())?;
    if let Some(dbg) = std::env::var_os("IMG2ASCII_DEBUG") {
        dump_mask(&work, &PathBuf::from(dbg), job.out);
    }
    Ok(work)
}

fn dump_mask(work: &Work, dir: &Path, out: &str) {
    let mut img = RgbImage::new(work.w, work.h);
    for (i, &base) in work.rgb.iter().enumerate() {
        let c = if work.mask[i] {
            base
        } else if work.barrier[i] {
            [255, 0, 255]
        } else {
            [base[0] / 4, base[1] / 4, base[2] / 4]
        };
        img.put_pixel(i as u32 % work.w, i as u32 / work.w, Rgb(c));
    }
    let _ = fs::create_dir_all(dir);
    let _ = img.save(dir.join(out.replace(".txt", "-mask.png")));
}

fn convert_all(dir: &Path) -> Result<(), String> {
    let works: Vec<Work> = JOBS.iter().map(|j| load(dir, j)).collect::<Result<_, _>>()?;
    for (job, work) in JOBS.iter().zip(&works) {
        // Union bbox across the group (all sources share working dimensions).
        let union = JOBS
            .iter()
            .zip(&works)
            .filter(|(j, w)| j.group == job.group && w.w == work.w && w.h == work.h)
            .filter_map(|(_, w)| convert::bbox(&w.mask, w.w))
            .reduce(convert::union)
            .ok_or_else(|| format!("{}: empty subject mask", job.src))?;
        let art = convert::render_cutout(work, union, shomsky_avatar::COLS, shomsky_avatar::ROWS);
        let out = dir.join(job.out);
        fs::write(&out, art::to_text(&art)).map_err(|e| e.to_string())?;
        println!("wrote {} ({}×{} cells)", out.display(), shomsky_avatar::COLS, shomsky_avatar::ROWS);
    }
    Ok(())
}

// ── Compare panels ──────────────────────────────────────────────────────────

const ZOOM: u32 = 8;

fn panel(img: &mut RgbImage, ox: u32, g: &Grid, w: u32, h: u32) {
    for y in 0..h {
        for x in 0..w {
            let c = g[(y * w + x) as usize].unwrap_or(TERM_BG);
            for dy in 0..ZOOM {
                for dx in 0..ZOOM {
                    img.put_pixel(ox + x * ZOOM + dx, y * ZOOM + dy, Rgb(c));
                }
            }
        }
    }
}

/// High-res masked source inside the render's ink bbox (shows mask quality).
fn source_panel(img: &mut RgbImage, ox: u32, work: &Work, render: &Grid, w: u32) {
    let rmask: Vec<bool> = render.iter().map(Option::is_some).collect();
    let (Some(rb), Some(sb)) = (convert::bbox(&rmask, w), convert::bbox(&work.mask, work.w)) else {
        return;
    };
    let (pw, ph) = ((rb.2 - rb.0 + 1) * ZOOM, (rb.3 - rb.1 + 1) * ZOOM);
    let (sw, sh) = ((sb.2 - sb.0 + 1) as f32, (sb.3 - sb.1 + 1) as f32);
    for py in 0..ph {
        for px in 0..pw {
            let sx = sb.0 + ((px as f32 + 0.5) / pw as f32 * sw) as u32;
            let sy = sb.1 + ((py as f32 + 0.5) / ph as f32 * sh) as u32;
            let i = (sy.min(work.h - 1) * work.w + sx.min(work.w - 1)) as usize;
            let c = if work.mask[i] { work.rgb[i] } else { TERM_BG };
            img.put_pixel(ox + rb.0 * ZOOM + px, rb.1 * ZOOM + py, Rgb(c));
        }
    }
}

fn heat(render: &Grid, reference: &Grid) -> Grid {
    render
        .iter()
        .zip(reference)
        .map(|(a, b)| match (a, b) {
            (Some(x), Some(y)) => {
                let t = (de(oklab(*x), oklab(*y)) / 25.0).min(1.0);
                Some([(255.0 * t) as u8, (255.0 * (1.0 - t)) as u8, 40])
            }
            (Some(_), None) => Some([255, 0, 255]), // ink where there should be none
            (None, Some(_)) => Some([90, 90, 255]),  // missing ink
            _ => None,
        })
        .collect()
}

fn read_art(path: &Path) -> Option<Art> {
    let text = fs::read_to_string(path).ok()?;
    let lines: Vec<&str> = text.lines().collect();
    art::decode(&lines)
}

fn compare(dir: &Path, old: Option<&Path>) -> Result<(), String> {
    let out_dir = PathBuf::from("target/avatar-compare");
    fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;
    println!(
        "{:<18} {:>6} {:>6} {:>6}   {:>6} {:>6} {:>6}",
        "avatar", "IoU", "ΔE", "SSIM", "oIoU", "oΔE", "oSSIM"
    );
    for job in JOBS {
        let work = load(dir, job)?;
        let Some(new) = read_art(&dir.join(job.out)) else {
            println!("{:<18} missing {}", job.out, dir.join(job.out).display());
            continue;
        };
        let s = convert::score(&new, &work);
        let old_art = old.and_then(|d| read_art(&d.join(job.out)));
        let old_cols = old_art
            .as_ref()
            .map(|o| {
                let os = convert::score(o, &work);
                format!("{:>6.3} {:>6.1} {:>6.3}", os.iou, os.de, os.ssim)
            })
            .unwrap_or_default();
        println!("{:<18} {:>6.3} {:>6.1} {:>6.3}   {old_cols}", job.out, s.iou, s.de, s.ssim);

        // Panels: source (masked) | render | ΔE heat | [old render]
        let (w, h) = (new.w as u32, new.h as u32);
        let grid = new.rgb();
        let reference = convert::reference_for(&work, &grid, w, h);
        let pw = w.max(old_art.as_ref().map_or(0, |o| o.w as u32)) * ZOOM;
        let ph = h.max(old_art.as_ref().map_or(0, |o| o.h as u32)) * ZOOM;
        let n = if old_art.is_some() { 4 } else { 3 };
        let gap = ZOOM * 2;
        let mut img = RgbImage::from_pixel(n * pw + (n - 1) * gap, ph, Rgb([40, 40, 48]));
        for k in 0..n {
            for y in 0..ph {
                for x in 0..pw {
                    img.put_pixel(k * (pw + gap) + x, y, Rgb(TERM_BG));
                }
            }
        }
        source_panel(&mut img, 0, &work, &grid, w);
        panel(&mut img, pw + gap, &grid, w, h);
        panel(&mut img, 2 * (pw + gap), &heat(&grid, &reference), w, h);
        if let Some(o) = &old_art {
            panel(&mut img, 3 * (pw + gap), &o.rgb(), o.w as u32, o.h as u32);
        }
        let png = out_dir.join(job.out.replace(".txt", ".png"));
        img.save(&png).map_err(|e| e.to_string())?;
    }
    println!("\npanels: target/avatar-compare/*.png  (source | render | ΔE heat [| old])");
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |name: &str| args.iter().position(|a| a == name);
    let old = flag("--old").and_then(|i| args.get(i + 1)).map(PathBuf::from);
    let dir = args
        .iter()
        .enumerate()
        .find(|(i, a)| !a.starts_with("--") && flag("--old").map_or(true, |o| *i != o + 1))
        .map(|(_, a)| PathBuf::from(a))
        .unwrap_or_else(|| PathBuf::from("assets/brand"));
    if !dir.is_dir() {
        eprintln!("img2ascii: not a directory: {}", dir.display());
        std::process::exit(1);
    }
    let res = if flag("--compare").is_some() {
        compare(&dir, old.as_deref())
    } else {
        convert_all(&dir)
    };
    if let Err(e) = res {
        eprintln!("img2ascii: {e}");
        std::process::exit(1);
    }
}
