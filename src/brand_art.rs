//! Runtime fitting for half-block brand art (ADR-0015 / ADR-0018).
//!
//! Thin re-export of the image-free half of `shomsky-avatar`: decode shipped
//! or imported art, scale it into a pane, or build a mono silhouette. The
//! shell never links an image decoder.

pub use shomsky_avatar::art::{decode, fit_lines, mono};

#[cfg(test)]
mod tests {
    use super::*;
    use shomsky_avatar::art::{encode, fit};

    fn lines(s: &str) -> Vec<String> {
        s.lines().map(str::to_string).collect()
    }

    #[test]
    fn shipped_avatars_are_lossless_half_block_art() {
        for src in [
            include_str!("../assets/brand/navi.txt"),
            include_str!("../assets/brand/mana-rest.txt"),
            include_str!("../assets/brand/coffee-busy.txt"),
        ] {
            let art = decode(&lines(src)).expect("pixel art");
            assert_eq!(decode(&encode(&art)).unwrap(), art);
        }
    }

    #[test]
    fn rest_and_busy_poses_share_dimensions() {
        let pairs = [
            (include_str!("../assets/brand/coffee-rest.txt"), include_str!("../assets/brand/coffee-busy.txt")),
            (include_str!("../assets/brand/laptop-rest.txt"), include_str!("../assets/brand/laptop-busy.txt")),
            (include_str!("../assets/brand/mana-rest.txt"), include_str!("../assets/brand/mana-busy.txt")),
            (include_str!("../assets/brand/leaf-rest.txt"), include_str!("../assets/brand/leaf-busy.txt")),
        ];
        for (rest, busy) in pairs {
            let a = decode(&lines(rest)).unwrap();
            let b = decode(&lines(busy)).unwrap();
            assert_eq!(a.cells(), b.cells());
        }
    }

    #[test]
    fn fit_shrinks_shipped_art_within_bounds() {
        let art = decode(&lines(include_str!("../assets/brand/navi.txt"))).unwrap();
        let (c, r) = fit(&art, 24, 30).cells();
        assert!(c <= 24 && r <= 30, "{c}×{r}");
    }

    #[test]
    fn braille_is_not_pixel_art() {
        assert!(decode(&lines(include_str!("../assets/sine_image.txt"))).is_none());
    }
}
