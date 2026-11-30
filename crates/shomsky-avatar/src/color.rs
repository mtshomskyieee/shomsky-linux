//! xterm-256 palette and OKLab colour science shared by every avatar path.

use std::sync::OnceLock;

pub fn srgb_to_linear(c: u8) -> f32 {
    let c = c as f32 / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

pub fn linear_to_srgb(c: f32) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let v = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (v * 255.0).round() as u8
}

/// sRGB → OKLab, scaled ×100 so ΔE reads like CIE units.
pub fn oklab(rgb: [u8; 3]) -> [f32; 3] {
    let r = srgb_to_linear(rgb[0]);
    let g = srgb_to_linear(rgb[1]);
    let b = srgb_to_linear(rgb[2]);
    let l = (0.412_221_47 * r + 0.536_332_55 * g + 0.051_445_99 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        100.0 * (0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s),
        100.0 * (1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s),
        100.0 * (0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s),
    ]
}

/// OKLab×100 → sRGB (inverse of [`oklab`]).
pub fn from_oklab(lab: [f32; 3]) -> [u8; 3] {
    let (l, a, b) = (lab[0] / 100.0, lab[1] / 100.0, lab[2] / 100.0);
    let l_ = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m_ = (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s_ = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    [
        linear_to_srgb(4.076_741_7 * l_ - 3.307_711_6 * m_ + 0.230_969_94 * s_),
        linear_to_srgb(-1.268_438 * l_ + 2.609_757_4 * m_ - 0.341_319_38 * s_),
        linear_to_srgb(-0.004_196_086_3 * l_ - 0.703_418_6 * m_ + 1.707_614_7 * s_),
    ]
}

/// ΔE in OKLab×100 units.
pub fn de(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// xterm-256 index → sRGB (exact cube levels and grey ramp).
pub fn xterm(idx: u8) -> [u8; 3] {
    const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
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

fn palette_lab() -> &'static [(u8, [f32; 3])] {
    static LAB: OnceLock<Vec<(u8, [f32; 3])>> = OnceLock::new();
    LAB.get_or_init(|| (16..=255u8).map(|i| (i, oklab(xterm(i)))).collect())
}

/// Nearest xterm-256 entry in OKLab. Only 16–255 are used: 0–15 are
/// themeable by the terminal, so they would not render predictably.
pub fn nearest(rgb: [u8; 3]) -> u8 {
    let p = oklab(rgb);
    palette_lab()
        .iter()
        .min_by(|a, b| de(a.1, p).total_cmp(&de(b.1, p)))
        .map(|e| e.0)
        .unwrap_or(16)
}

/// Rec. 709 luma, 0–255.
pub fn luma(rgb: [u8; 3]) -> f32 {
    0.2126 * rgb[0] as f32 + 0.7152 * rgb[1] as f32 + 0.0722 * rgb[2] as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantizer_hits_exact_palette_entries() {
        for i in [16u8, 21, 46, 196, 231, 232, 244, 255] {
            assert_eq!(nearest(xterm(i)), i);
        }
    }

    #[test]
    fn oklab_round_trips() {
        for c in [[0u8, 0, 0], [255, 255, 255], [200, 120, 40], [20, 90, 220]] {
            let back = from_oklab(oklab(c));
            for k in 0..3 {
                assert!((back[k] as i16 - c[k] as i16).abs() <= 1, "{c:?} -> {back:?}");
            }
        }
    }

    #[test]
    fn xterm_cube_and_grey() {
        assert_eq!(xterm(196), [255, 0, 0]);
        assert_eq!(xterm(232), [8, 8, 8]);
    }
}
