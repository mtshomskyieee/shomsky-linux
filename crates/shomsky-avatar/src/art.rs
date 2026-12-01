//! Half-block text art: the shipped/imported avatar format.
//!
//! Each terminal cell holds two square pixels: `▀` with the top pixel as
//! foreground and the bottom pixel as background (`▄` / `█` / space when one
//! or both halves are transparent or equal). The encoding is lossless, so the
//! shell can decode art back to pixels to scale it into small panes or build a
//! monochrome silhouette — without any image decoder.

use crate::color::{linear_to_srgb, luma, nearest, srgb_to_linear, xterm};

/// Decoded pixel art: `w × h` square pixels of xterm-256 indices,
/// `None` = transparent.
#[derive(Debug, Clone, PartialEq)]
pub struct Art {
    pub w: usize,
    pub h: usize,
    pub px: Vec<Option<u8>>,
}

impl Art {
    /// Width / height in terminal cells.
    pub fn cells(&self) -> (usize, usize) {
        (self.w, self.h.div_ceil(2))
    }

    pub fn at(&self, x: usize, y: usize) -> Option<u8> {
        if x < self.w && y < self.h {
            self.px[y * self.w + x]
        } else {
            None
        }
    }

    /// Pixels as sRGB (for scoring / previews).
    pub fn rgb(&self) -> Vec<Option<[u8; 3]>> {
        self.px.iter().map(|p| p.map(xterm)).collect()
    }
}

/// Decode half-block ANSI lines. `None` for non-pixel art (braille, text).
pub fn decode<S: AsRef<str>>(lines: &[S]) -> Option<Art> {
    let mut rows: Vec<Vec<(Option<u8>, Option<u8>)>> = Vec::new();
    for line in lines {
        let (mut fg, mut bg): (Option<u8>, Option<u8>) = (None, None);
        let mut cells = Vec::new();
        let mut chars = line.as_ref().chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\x1b' {
                if chars.peek() == Some(&'[') {
                    chars.next();
                    let mut p = String::new();
                    for c2 in chars.by_ref() {
                        if c2.is_ascii_alphabetic() {
                            break;
                        }
                        p.push(c2);
                    }
                    apply_sgr(&p, &mut fg, &mut bg);
                }
                continue;
            }
            cells.push(match c {
                ' ' => (bg, bg),
                '▀' => (fg, bg),
                '▄' => (bg, fg),
                '█' => (fg, fg),
                _ => return None,
            });
        }
        rows.push(cells);
    }
    let w = rows.iter().map(Vec::len).max().unwrap_or(0);
    if w == 0 {
        return None;
    }
    let mut px = Vec::with_capacity(w * rows.len() * 2);
    for r in &rows {
        for half in 0..2 {
            for x in 0..w {
                let cell = r.get(x).copied().unwrap_or((None, None));
                px.push(if half == 0 { cell.0 } else { cell.1 });
            }
        }
    }
    Some(Art {
        w,
        h: rows.len() * 2,
        px,
    })
}

fn apply_sgr(params: &str, fg: &mut Option<u8>, bg: &mut Option<u8>) {
    let parts: Vec<u16> = if params.is_empty() {
        vec![0]
    } else {
        params.split(';').map(|s| s.parse().unwrap_or(0)).collect()
    };
    let mut i = 0;
    while i < parts.len() {
        match parts[i] {
            0 => (*fg, *bg) = (None, None),
            39 => *fg = None,
            49 => *bg = None,
            38 if parts.get(i + 1) == Some(&5) => {
                *fg = parts.get(i + 2).map(|&n| n as u8);
                i += 2;
            }
            48 if parts.get(i + 1) == Some(&5) => {
                *bg = parts.get(i + 2).map(|&n| n as u8);
                i += 2;
            }
            _ => {}
        }
        i += 1;
    }
}

/// Encode as half-block ANSI lines (one combined SGR per colour change,
/// each line ends with a reset).
pub fn encode(art: &Art) -> Vec<String> {
    let (cols, rows) = art.cells();
    let mut out = Vec::with_capacity(rows);
    for row in 0..rows {
        let mut line = String::new();
        let mut cur = String::new();
        for x in 0..cols {
            let (top, bot) = (art.at(x, 2 * row), art.at(x, 2 * row + 1));
            let (sgr, ch) = match (top, bot) {
                (None, None) => (String::new(), ' '),
                (Some(t), None) => (format!("\x1b[0;38;5;{t}m"), '▀'),
                (None, Some(b)) => (format!("\x1b[0;38;5;{b}m"), '▄'),
                (Some(t), Some(b)) if t == b => (format!("\x1b[0;38;5;{t}m"), '█'),
                (Some(t), Some(b)) => (format!("\x1b[0;38;5;{t};48;5;{b}m"), '▀'),
            };
            if sgr != cur {
                line.push_str(if sgr.is_empty() { "\x1b[0m" } else { &sgr });
                cur = sgr;
            }
            line.push(ch);
        }
        line.push_str("\x1b[0m");
        out.push(line);
    }
    out
}

/// The file form: encoded lines joined with `\n` (cat-able).
pub fn to_text(art: &Art) -> String {
    let mut s = encode(art).join("\n");
    s.push('\n');
    s
}

/// Quantize an sRGB pixel grid to art.
pub fn from_rgb(w: usize, h: usize, px: &[Option<[u8; 3]>]) -> Art {
    Art {
        w,
        h,
        px: px.iter().map(|p| p.map(nearest)).collect(),
    }
}

/// Scale down (never up) so the art fits `max_cols × max_rows` cells,
/// preserving aspect. Area-average in linear light; a pixel is ink when at
/// least half its footprint is.
pub fn fit(art: &Art, max_cols: usize, max_rows: usize) -> Art {
    let (cols, rows) = art.cells();
    if cols <= max_cols && rows <= max_rows {
        return art.clone();
    }
    let s = (max_cols as f32 / art.w as f32).min((2 * max_rows) as f32 / art.h as f32);
    let nw = ((art.w as f32 * s).floor() as usize).max(1);
    let nh = ((art.h as f32 * s).floor() as usize).max(1);
    let (sx, sy) = (art.w as f32 / nw as f32, art.h as f32 / nh as f32);
    let mut px = Vec::with_capacity(nw * nh);
    for y in 0..nh {
        for x in 0..nw {
            let (x0, x1) = (x as f32 * sx, (x + 1) as f32 * sx);
            let (y0, y1) = (y as f32 * sy, (y + 1) as f32 * sy);
            let (mut total, mut ink, mut acc) = (0.0f32, 0.0f32, [0.0f32; 3]);
            let mut yy = y0.floor() as usize;
            while (yy as f32) < y1 && yy < art.h {
                let fy = y1.min(yy as f32 + 1.0) - y0.max(yy as f32);
                let mut xx = x0.floor() as usize;
                while (xx as f32) < x1 && xx < art.w {
                    let a = (x1.min(xx as f32 + 1.0) - x0.max(xx as f32)) * fy;
                    total += a;
                    if let Some(c) = art.at(xx, yy) {
                        ink += a;
                        let rgb = xterm(c);
                        for k in 0..3 {
                            acc[k] += a * srgb_to_linear(rgb[k]);
                        }
                    }
                    xx += 1;
                }
                yy += 1;
            }
            px.push((total > 0.0 && ink / total >= 0.5).then(|| {
                nearest([
                    linear_to_srgb(acc[0] / ink),
                    linear_to_srgb(acc[1] / ink),
                    linear_to_srgb(acc[2] / ink),
                ])
            }));
        }
    }
    Art { w: nw, h: nh, px }
}

/// Plain-glyph silhouette (no SGR). A pixel is lit when it is ink and not a
/// dark feature, so eyes and mouths read as holes on any background.
pub fn mono(art: &Art) -> Vec<String> {
    let lit = |c: Option<u8>| c.is_some_and(|i| luma(xterm(i)) >= 60.0);
    let (cols, rows) = art.cells();
    (0..rows)
        .map(|row| {
            (0..cols)
                .map(|x| match (lit(art.at(x, 2 * row)), lit(art.at(x, 2 * row + 1))) {
                    (true, true) => '█',
                    (true, false) => '▀',
                    (false, true) => '▄',
                    (false, false) => ' ',
                })
                .collect()
        })
        .collect()
}

/// Lines ready to paint into a `max_cols × max_rows` pane. Pixel art is
/// scaled to fit; other art (braille) is returned as-is for the caller to
/// centre or crop.
pub fn fit_lines<S: AsRef<str>>(lines: &[S], max_cols: usize, max_rows: usize) -> Vec<String> {
    let owned = || lines.iter().map(|l| l.as_ref().to_string()).collect();
    match decode(lines) {
        Some(art) => {
            let (c, r) = art.cells();
            if c <= max_cols && r <= max_rows {
                owned()
            } else {
                encode(&fit(&art, max_cols, max_rows))
            }
        }
        None => owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_decode_round_trip() {
        let art = Art {
            w: 2,
            h: 4,
            px: vec![Some(196), None, Some(21), None, Some(21), Some(46), None, None],
        };
        assert_eq!(decode(&encode(&art)).unwrap(), art);
    }

    #[test]
    fn fit_shrinks_and_keeps_aspect() {
        let art = Art {
            w: 40,
            h: 40,
            px: vec![Some(196); 1600],
        };
        let s = fit(&art, 10, 10);
        assert_eq!(s.cells(), (10, 5));
        assert_eq!(fit(&art, 40, 20), art);
    }

    #[test]
    fn mono_punches_dark_features() {
        let art = Art {
            w: 3,
            h: 2,
            px: vec![Some(231), Some(16), Some(231), None, Some(231), None],
        };
        assert_eq!(mono(&art), vec!["▀▄▀".to_string()]);
    }

    #[test]
    fn braille_is_not_pixel_art() {
        assert!(decode(&["⠀⣿⠀"]).is_none());
    }
}
