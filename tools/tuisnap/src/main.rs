//! tuisnap — render engram-shell TUI frames (`.ansi`) to PNG.
//!
//! `cargo test` writes one `.ansi` per snapshot to `target/tui-snapshots/`
//! (see `src/tui_snap.rs`, ADR-0017). This tool turns them into images so a
//! human or an AI reviewer can *see* colors, avatars, and framing:
//!
//! ```text
//! cargo run --manifest-path tools/tuisnap/Cargo.toml -- target/tui-snapshots /tmp/tui-png
//! cargo run --manifest-path tools/tuisnap/Cargo.toml -- frame.ansi out.png --font /path/Mono.ttf
//! ```
//!
//! Block elements, box drawing, and braille are painted procedurally so they
//! are pixel-exact regardless of font coverage; everything else uses a
//! monospace TTF (`--font`, `$TUISNAP_FONT`, or a DejaVu/Liberation default).

use std::path::{Path, PathBuf};

use ab_glyph::{Font, FontVec, PxScale, ScaleFont};
use image::{Rgb, RgbImage};

const CW: u32 = 10;
const CH: u32 = 20;
const DEFAULT_BG: [u8; 3] = [14, 14, 18];
const DEFAULT_FG: [u8; 3] = [208, 208, 208];

const FONT_CANDIDATES: &[&str] = &[
    "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
    "/usr/share/fonts/truetype/DejaVuSansMono.ttf",
    "/usr/share/fonts/dejavu/DejaVuSansMono.ttf",
    "/usr/share/fonts/TTF/DejaVuSansMono.ttf",
    "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
    "/usr/share/fonts/truetype/LiberationMono-Regular.ttf",
    "/System/Library/Fonts/Menlo.ttc",
];

#[derive(Clone, Copy, PartialEq)]
enum Color {
    Default,
    Idx(u8),
    Rgb([u8; 3]),
}

#[derive(Clone, Copy)]
struct Attr {
    fg: Color,
    bg: Color,
    bold: bool,
    dim: bool,
    reverse: bool,
}

impl Default for Attr {
    fn default() -> Self {
        Self {
            fg: Color::Default,
            bg: Color::Default,
            bold: false,
            dim: false,
            reverse: false,
        }
    }
}

#[derive(Clone, Copy)]
struct Cell {
    ch: char,
    attr: Attr,
}

struct Screen {
    cells: Vec<Vec<Cell>>,
}

impl Screen {
    fn put(&mut self, x: usize, y: usize, cell: Cell) {
        while self.cells.len() <= y {
            self.cells.push(Vec::new());
        }
        let row = &mut self.cells[y];
        while row.len() <= x {
            row.push(Cell {
                ch: ' ',
                attr: Attr::default(),
            });
        }
        row[x] = cell;
    }

    fn cols(&self) -> usize {
        self.cells.iter().map(Vec::len).max().unwrap_or(0)
    }
}

/// Apply one SGR parameter list onto `attr` (accumulating, like a terminal).
fn apply_sgr(attr: &mut Attr, params: &str) {
    let parts: Vec<u16> = if params.is_empty() {
        vec![0]
    } else {
        params.split(';').map(|p| p.parse().unwrap_or(0)).collect()
    };
    let mut i = 0;
    while i < parts.len() {
        match parts[i] {
            0 => *attr = Attr::default(),
            1 => attr.bold = true,
            2 => attr.dim = true,
            7 => attr.reverse = true,
            22 => {
                attr.bold = false;
                attr.dim = false;
            }
            27 => attr.reverse = false,
            n @ 30..=37 => attr.fg = Color::Idx((n - 30) as u8),
            n @ 90..=97 => attr.fg = Color::Idx((n - 90 + 8) as u8),
            39 => attr.fg = Color::Default,
            n @ 40..=47 => attr.bg = Color::Idx((n - 40) as u8),
            n @ 100..=107 => attr.bg = Color::Idx((n - 100 + 8) as u8),
            49 => attr.bg = Color::Default,
            38 | 48 => {
                let target = parts[i];
                let color = match parts.get(i + 1) {
                    Some(5) => {
                        let c = parts.get(i + 2).copied().unwrap_or(0) as u8;
                        i += 2;
                        Some(Color::Idx(c))
                    }
                    Some(2) => {
                        let g = |k: usize| parts.get(i + k).copied().unwrap_or(0) as u8;
                        let c = Color::Rgb([g(2), g(3), g(4)]);
                        i += 4;
                        Some(c)
                    }
                    _ => None,
                };
                if let Some(c) = color {
                    if target == 38 {
                        attr.fg = c;
                    } else {
                        attr.bg = c;
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
}

/// Minimal VT interpreter: SGR, CUP (`ESC[y;xH`), clear, CR/LF. Private
/// modes (`ESC[?25l`) and other CSI finals are ignored.
fn parse(input: &str) -> Screen {
    let mut screen = Screen { cells: Vec::new() };
    let mut attr = Attr::default();
    let (mut x, mut y) = (0usize, 0usize);
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\x1b' => {
                if chars.peek() != Some(&'[') {
                    chars.next();
                    continue;
                }
                chars.next();
                let mut params = String::new();
                let mut fin = '\0';
                for c2 in chars.by_ref() {
                    if c2.is_ascii_alphabetic() || c2 == '~' {
                        fin = c2;
                        break;
                    }
                    params.push(c2);
                }
                if params.starts_with('?') {
                    continue;
                }
                match fin {
                    'm' => apply_sgr(&mut attr, &params),
                    'H' | 'f' => {
                        let mut it = params.split(';').map(|p| p.parse::<usize>().unwrap_or(1));
                        y = it.next().unwrap_or(1).max(1) - 1;
                        x = it.next().unwrap_or(1).max(1) - 1;
                    }
                    'J' if params == "2" => screen.cells.clear(),
                    _ => {}
                }
            }
            '\r' => x = 0,
            // Like a cooked-mode tty (onlcr): LF also returns the carriage, so
            // plain `cat`-able files (brand art) render the same as frames.
            '\n' => {
                y += 1;
                x = 0;
            }
            c if c.is_control() => {}
            c => {
                screen.put(x, y, Cell { ch: c, attr });
                x += 1;
            }
        }
    }
    screen
}

fn xterm(idx: u8) -> [u8; 3] {
    const BASE: [[u8; 3]; 16] = [
        [0, 0, 0],
        [205, 0, 0],
        [0, 205, 0],
        [205, 205, 0],
        [0, 0, 238],
        [205, 0, 205],
        [0, 205, 205],
        [229, 229, 229],
        [127, 127, 127],
        [255, 0, 0],
        [0, 255, 0],
        [255, 255, 0],
        [92, 92, 255],
        [255, 0, 255],
        [0, 255, 255],
        [255, 255, 255],
    ];
    const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
    match idx {
        0..=15 => BASE[idx as usize],
        16..=231 => {
            let i = idx - 16;
            [
                LEVELS[(i / 36) as usize],
                LEVELS[((i / 6) % 6) as usize],
                LEVELS[(i % 6) as usize],
            ]
        }
        _ => {
            let v = 8 + 10 * (idx - 232);
            [v, v, v]
        }
    }
}

fn resolve(c: Color, default: [u8; 3]) -> [u8; 3] {
    match c {
        Color::Default => default,
        Color::Idx(i) => xterm(i),
        Color::Rgb(rgb) => rgb,
    }
}

fn mix(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let m = |x: u8, y: u8| (x as f32 * (1.0 - t) + y as f32 * t).round() as u8;
    [m(a[0], b[0]), m(a[1], b[1]), m(a[2], b[2])]
}

fn cell_colors(attr: Attr) -> ([u8; 3], [u8; 3]) {
    let mut fg = resolve(attr.fg, DEFAULT_FG);
    let mut bg = resolve(attr.bg, DEFAULT_BG);
    if attr.reverse {
        std::mem::swap(&mut fg, &mut bg);
    }
    if attr.dim {
        fg = mix(fg, bg, 0.45);
    }
    (fg, bg)
}

struct Painter<'a> {
    img: &'a mut RgbImage,
    x0: u32,
    y0: u32,
}

impl Painter<'_> {
    fn rect(&mut self, x: u32, y: u32, w: u32, h: u32, color: [u8; 3]) {
        for yy in y..(y + h).min(CH) {
            for xx in x..(x + w).min(CW) {
                self.img.put_pixel(self.x0 + xx, self.y0 + yy, Rgb(color));
            }
        }
    }

    fn blend(&mut self, x: u32, y: u32, color: [u8; 3], alpha: f32) {
        if x >= CW || y >= CH || alpha <= 0.0 {
            return;
        }
        let p = self.img.get_pixel_mut(self.x0 + x, self.y0 + y);
        *p = Rgb(mix(p.0, color, alpha.min(1.0)));
    }
}

/// Paint block elements / box drawing / braille procedurally. Returns false
/// when the glyph should go to the font instead.
fn paint_procedural(p: &mut Painter, ch: char, fg: [u8; 3], bg: [u8; 3]) -> bool {
    let (hw, hh) = (CW / 2, CH / 2);
    match ch {
        '█' => p.rect(0, 0, CW, CH, fg),
        '▀' => p.rect(0, 0, CW, hh, fg),
        '▄' => p.rect(0, hh, CW, CH - hh, fg),
        '▌' => p.rect(0, 0, hw, CH, fg),
        '▐' => p.rect(hw, 0, CW - hw, CH, fg),
        '░' | '▒' | '▓' => {
            let t = match ch {
                '░' => 0.25,
                '▒' => 0.5,
                _ => 0.75,
            };
            p.rect(0, 0, CW, CH, mix(bg, fg, t));
        }
        '\u{2800}'..='\u{28ff}' => {
            // Braille: dots 1-8 on a 2×4 grid.
            let bits = ch as u32 - 0x2800;
            const POS: [(u32, u32); 8] = [(0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (1, 2), (0, 3), (1, 3)];
            let r = 2;
            for (bit, (cx, cy)) in POS.iter().enumerate() {
                if bits & (1 << bit) != 0 {
                    let px = CW / 4 + cx * CW / 2;
                    let py = CH / 8 + cy * CH / 4;
                    p.rect(px.saturating_sub(r / 2), py.saturating_sub(r / 2), r, r, fg);
                }
            }
        }
        _ => {
            // Light box drawing: N, E, S, W arms meeting at the cell center.
            let arms = match ch {
                '─' => (false, true, false, true),
                '│' => (true, false, true, false),
                '┌' | '╭' => (false, true, true, false),
                '┐' | '╮' => (false, false, true, true),
                '└' | '╰' => (true, true, false, false),
                '┘' | '╯' => (true, false, false, true),
                '├' => (true, true, true, false),
                '┤' => (true, false, true, true),
                '┬' => (false, true, true, true),
                '┴' => (true, true, false, true),
                '┼' => (true, true, true, true),
                _ => return false,
            };
            // 2px strokes so thin rules survive downscaled previews.
            let (cx, cy) = (hw - 1, hh - 1);
            if arms.0 {
                p.rect(cx, 0, 2, cy + 2, fg);
            }
            if arms.2 {
                p.rect(cx, cy, 2, CH - cy, fg);
            }
            if arms.1 {
                p.rect(cx, cy, CW - cx, 2, fg);
            }
            if arms.3 {
                p.rect(0, cy, cx + 2, 2, fg);
            }
        }
    }
    true
}

struct Fonts {
    regular: FontVec,
    bold: Option<FontVec>,
}

fn load_font(path: &Path) -> Option<FontVec> {
    let bytes = std::fs::read(path).ok()?;
    FontVec::try_from_vec(bytes).ok()
}

fn find_fonts(explicit: Option<PathBuf>) -> Result<Fonts, String> {
    let path = explicit
        .or_else(|| std::env::var_os("TUISNAP_FONT").map(PathBuf::from))
        .or_else(|| {
            FONT_CANDIDATES
                .iter()
                .map(PathBuf::from)
                .find(|p| p.exists())
        })
        .ok_or("no monospace font found — pass --font /path/to/Mono.ttf")?;
    let regular = load_font(&path).ok_or_else(|| format!("cannot load font {}", path.display()))?;
    // Best effort: sibling "-Bold" face.
    let bold = path
        .file_name()
        .and_then(|n| n.to_str())
        .map(|n| {
            let stem = n.trim_end_matches(".ttf").trim_end_matches("-Regular");
            path.with_file_name(format!("{stem}-Bold.ttf"))
        })
        .and_then(|p| load_font(&p));
    Ok(Fonts { regular, bold })
}

fn paint_glyph(p: &mut Painter, fonts: &Fonts, ch: char, bold: bool, fg: [u8; 3]) {
    let font = if bold {
        fonts.bold.as_ref().unwrap_or(&fonts.regular)
    } else {
        &fonts.regular
    };
    let scaled = font.as_scaled(PxScale::from(CH as f32 * 0.8));
    let id = font.glyph_id(ch);
    let adv = scaled.h_advance(id);
    let left = ((CW as f32 - adv) / 2.0).max(0.0);
    let base = (CH as f32 - (scaled.ascent() - scaled.descent())) / 2.0 + scaled.ascent();
    let glyph = id.with_scale_and_position(scaled.scale(), ab_glyph::point(left, base));
    if let Some(outline) = font.outline_glyph(glyph) {
        let b = outline.px_bounds();
        outline.draw(|gx, gy, cov| {
            let x = b.min.x as i32 + gx as i32;
            let y = b.min.y as i32 + gy as i32;
            if x >= 0 && y >= 0 {
                p.blend(x as u32, y as u32, fg, cov);
            }
        });
    }
}

fn render(screen: &Screen, fonts: &Fonts) -> RgbImage {
    let cols = screen.cols().max(1) as u32;
    let rows = screen.cells.len().max(1) as u32;
    let mut img = RgbImage::from_pixel(cols * CW, rows * CH, Rgb(DEFAULT_BG));
    for (y, row) in screen.cells.iter().enumerate() {
        for (x, cell) in row.iter().enumerate() {
            let (fg, bg) = cell_colors(cell.attr);
            let mut p = Painter {
                img: &mut img,
                x0: x as u32 * CW,
                y0: y as u32 * CH,
            };
            p.rect(0, 0, CW, CH, bg);
            if cell.ch == ' ' {
                continue;
            }
            if !paint_procedural(&mut p, cell.ch, fg, bg) {
                paint_glyph(&mut p, fonts, cell.ch, cell.attr.bold, fg);
            }
        }
    }
    img
}

fn convert(src: &Path, dst: &Path, fonts: &Fonts) -> Result<(), String> {
    let text = std::fs::read_to_string(src).map_err(|e| format!("{}: {e}", src.display()))?;
    let img = render(&parse(&text), fonts);
    img.save(dst).map_err(|e| format!("{}: {e}", dst.display()))
}

fn usage() -> ! {
    eprintln!(
        "usage: tuisnap <in.ansi|dir> <out.png|dir> [--font PATH]\n\
         default input dir: target/tui-snapshots"
    );
    std::process::exit(2);
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mut positional = Vec::new();
    let mut font = None;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--font" => font = Some(PathBuf::from(args.next().unwrap_or_else(|| usage()))),
            "-h" | "--help" => usage(),
            _ => positional.push(PathBuf::from(a)),
        }
    }
    let input = positional
        .first()
        .cloned()
        .unwrap_or_else(|| PathBuf::from("target/tui-snapshots"));
    let output = positional
        .get(1)
        .cloned()
        .unwrap_or_else(|| PathBuf::from("target/tui-png"));

    let fonts = match find_fonts(font) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("tuisnap: {e}");
            std::process::exit(2);
        }
    };

    let jobs: Vec<(PathBuf, PathBuf)> = if input.is_dir() {
        let _ = std::fs::create_dir_all(&output);
        let mut v: Vec<_> = std::fs::read_dir(&input)
            .unwrap_or_else(|e| {
                eprintln!("tuisnap: {}: {e}", input.display());
                std::process::exit(2);
            })
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "ansi"))
            .map(|p| {
                let name = p.file_stem().unwrap().to_string_lossy().into_owned();
                let out = output.join(format!("{name}.png"));
                (p, out)
            })
            .collect();
        v.sort();
        v
    } else {
        vec![(input, output)]
    };

    let mut failed = false;
    for (src, dst) in &jobs {
        match convert(src, dst, &fonts) {
            Ok(()) => println!("{}", dst.display()),
            Err(e) => {
                eprintln!("tuisnap: {e}");
                failed = true;
            }
        }
    }
    if failed {
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sgr_accumulates_fg_then_bg() {
        let s = parse("\x1b[38;5;196m\x1b[48;5;21m▀");
        let a = s.cells[0][0].attr;
        assert!(a.fg == Color::Idx(196) && a.bg == Color::Idx(21));
    }

    #[test]
    fn cup_and_crlf_place_cells() {
        let s = parse("\x1b[2J\x1b[Hab\r\ncd\x1b[3;5Hz");
        assert_eq!(s.cells[0][1].ch, 'b');
        assert_eq!(s.cells[1][0].ch, 'c');
        assert_eq!(s.cells[2][4].ch, 'z');
    }

    #[test]
    fn bare_lf_returns_to_column_zero() {
        let s = parse("ab\ncd");
        assert_eq!(s.cells[1][0].ch, 'c');
        assert_eq!(s.cols(), 2);
    }

    #[test]
    fn xterm_cube_and_gray() {
        assert_eq!(xterm(16), [0, 0, 0]);
        assert_eq!(xterm(231), [255, 255, 255]);
        assert_eq!(xterm(196), [255, 0, 0]);
        assert_eq!(xterm(232), [8, 8, 8]);
    }
}
