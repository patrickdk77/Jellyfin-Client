//! What the look of a theme needs to know about colors.

use jfc_css::Rgba;

/// How far text has to stand out from what is behind it.
pub const READABLE: f32 = 4.5;

pub fn hex(rgba: u32) -> Rgba {
    let [r, g, b, a] = rgba.to_be_bytes().map(|channel| f32::from(channel) / 255.);
    Rgba::new(r, g, b, a)
}

/// `top` painted on `below`.
pub fn over(top: Rgba, below: Rgba) -> Rgba {
    let a = top.a + below.a * (1. - top.a);
    if a <= 0. {
        return Rgba::TRANSPARENT;
    }
    let mix = |top_: f32, below_: f32| (top_ * top.a + below_ * below.a * (1. - top.a)) / a;
    Rgba::new(mix(top.r, below.r), mix(top.g, below.g), mix(top.b, below.b), a)
}

/// The color between two others, `share` of the way to the second.
pub fn mix(from: Rgba, to: Rgba, share: f32) -> Rgba {
    let between = |from: f32, to: f32| from + (to - from) * share;
    Rgba::new(
        between(from.r, to.r),
        between(from.g, to.g),
        between(from.b, to.b),
        between(from.a, to.a),
    )
}

pub fn with_alpha(color: Rgba, a: f32) -> Rgba {
    Rgba { a, ..color }
}

/// How bright a color is for the eye, from 0 to 1.
pub fn luminance(color: Rgba) -> f32 {
    let linear = |channel: f32| {
        if channel <= 0.04045 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
}

/// The contrast of the web guidelines, from 1 to 21. `ink` may let the ground through.
pub fn contrast(ink: Rgba, ground: Rgba) -> f32 {
    let (a, b) = (luminance(over(ink, ground)), luminance(ground));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The ink, or the next lighter or darker one that can be read on that ground.
pub fn readable(ink: Rgba, ground: Rgba) -> Rgba {
    if contrast(ink, ground) >= READABLE {
        return ink;
    }
    let solid = over(ink, ground);
    let ends = [Rgba::new(1., 1., 1., 1.), Rgba::BLACK];
    let same_way = luminance(solid) >= luminance(ground);
    let ends = if same_way { ends } else { [ends[1], ends[0]] };
    ends.into_iter()
        .flat_map(|end| (1..=20).map(move |step| mix(solid, end, step as f32 / 20.)))
        .find(|ink| contrast(*ink, ground) >= READABLE)
        .unwrap_or(ink)
}

/// How strong a color is, 0 for every gray.
pub fn strength(color: Rgba) -> f32 {
    color.r.max(color.g).max(color.b) - color.r.min(color.g).min(color.b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ink_is_made_readable_the_short_way() {
        let page = hex(0x101010ff);
        assert_eq!(readable(hex(0xddddddff), page), hex(0xddddddff));
        let lighter = readable(hex(0x4c4f69ff), page);
        assert!(contrast(lighter, page) >= READABLE && luminance(lighter) > luminance(hex(0x4c4f69ff)));
        assert!(luminance(lighter) < 0.5, "not simply white");
        let darker = readable(hex(0xffff00ff), hex(0xffffffff));
        assert!(contrast(darker, hex(0xffffffff)) >= READABLE);
        for gray in 0..=255_u32 {
            let ground = hex(gray << 24 | gray << 16 | gray << 8 | 0xff);
            assert!(contrast(readable(ground, ground), ground) >= READABLE, "{gray}");
        }
    }

    #[test]
    fn a_clear_color_lets_the_ground_through() {
        assert_eq!(over(hex(0xffffff00), hex(0x101010ff)), hex(0x101010ff));
        let half = over(Rgba::new(1., 1., 1., 0.5), Rgba::BLACK);
        assert!((half.r - 0.5).abs() < 0.01 && half.a == 1.);
    }
}
