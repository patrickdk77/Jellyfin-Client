//! The color of what is selected with a remote. It has to be seen from the couch in every theme.

use super::{
    color::{READABLE, contrast, luminance, mix, over, strength},
    palette::{Computed, Own},
    parts::{Part, Place, Touch},
};
use jfc_css::Rgba;

/// How far the ground of what is selected stands out from what is next to it.
pub const SEEN: f32 = 3.;
/// How much of the color of the text is in the ground of a button or a line next to it at least.
pub const THIN: f32 = 0.08;
/// The page and the lists over it without a theme.
const PAGE: Rgba = Rgba::new(16. / 255., 16. / 255., 16. / 255., 1.);
const PANEL: Rgba = Rgba::new(32. / 255., 33. / 255., 36. / 255., 1.);
const WHITE: Rgba = Rgba::new(1., 1., 1., 1.);

/// The color, or the next lighter or darker one that stands out from all of these grounds.
pub fn seen(color: Rgba, grounds: &[Rgba]) -> Rgba {
    let least = |color: Rgba| {
        grounds
            .iter()
            .map(|ground| contrast(color, *ground))
            .fold(f32::MAX, f32::min)
    };
    let is_dark = grounds.iter().map(|ground| luminance(*ground)).sum::<f32>() < 0.4 * grounds.len() as f32;
    let end = if is_dark { WHITE } else { Rgba::BLACK };
    let steps = (0..=20).map(|step| mix(color, end, step as f32 / 20.));
    steps.into_iter().find(|color| least(*color) >= SEEN).unwrap_or(end)
}

/// The words on a color, as the theme has them if they can be read there.
fn words(color: Rgba, told: Option<Rgba>) -> Rgba {
    let told = told
        .map(|ink| over(ink, color))
        .filter(|ink| contrast(*ink, color) >= READABLE);
    let is_light = contrast(Rgba::BLACK, color) > contrast(WHITE, color).max(READABLE);
    told.unwrap_or(if is_light { Rgba::BLACK } else { WHITE })
}

impl Computed {
    /// The ground of what is selected and the words on it: what the theme has for the lines of its menus and its buttons,
    /// else its accent, else the color of its text. A color that the user chose as the accent comes first.
    pub(super) fn selection(&self, own: Own) -> (Rgba, Rgba) {
        let palette = self.palette;
        let ink = palette.ink.unwrap_or(WHITE);
        let below = [palette.page.unwrap_or(PAGE), palette.panel.unwrap_or(PANEL)];
        // The buttons and lines next to it are a little nearer to the text.
        let grounds = [below[0], below[1], mix(below[0], ink, THIN), mix(below[1], ink, THIN)];
        let parts = [
            Part::MenuLine,
            Part::Button,
            Part::Raised,
            Part::DrawerLine,
            Part::Submit,
        ];
        let told = parts.into_iter().filter(|_| own.accent.is_none()).find_map(|part| {
            let [rest, selected] = [Touch::None, Touch::Selected].map(|touch| self.paint(Place::Home, part, touch));
            let ground = selected
                .ground
                .as_ref()
                .filter(|ground| Some(*ground) != rest.ground.as_ref())?;
            let color = ground.middle(100., 40., Rgba::TRANSPARENT);
            let is_seen = color.a > 0.9 && below.iter().all(|below| contrast(color, *below) >= SEEN);
            is_seen.then_some((color, selected.ink))
        });
        let accent = palette.accent.filter(|accent| {
            strength(*accent) > 0.15 || grounds.iter().all(|ground| contrast(*accent, *ground) >= SEEN)
        });
        let (color, told) = told
            .or(accent.map(|accent| (accent, palette.on_accent)))
            .unwrap_or((ink, None));
        let color = seen(over(color, below[0]), &grounds);
        (color, words(color, told))
    }
}

#[cfg(test)]
mod tests {
    use super::{super::color::hex, *};
    use crate::look::{Form, paint};
    use jfc_css::{Engine, Env, Sheet};

    fn selection(css: &str, own: Own) -> (Rgba, Rgba) {
        let sheet = Sheet {
            css,
            ..Default::default()
        };
        let engine = Engine::compile(&[paint::web_sheet(), sheet]);
        Computed::new(&engine, &Env::default(), Form::Tv, own).selection(own)
    }

    /// The color as a style sheet writes it.
    fn text(color: Rgba) -> String {
        let [r, g, b] = [color.r, color.g, color.b].map(|channel| (channel * 255.).round() as u8);
        format!("#{r:02x}{g:02x}{b:02x}")
    }

    #[test]
    fn the_theme_says_how_the_selection_looks() {
        let shown = |css: &str, own: Own| {
            let (ground, words) = selection(css, own);
            [text(ground), text(words)]
        };
        let menu = ".actionSheetMenuItem:focus { background: #cba6f7 !important; color: #1e1e2e !important }";
        assert_eq!(shown(menu, Own::default()), ["#cba6f7", "#1e1e2e"]);
        // The buttons of the web page have this class on a TV only.
        let button = ".btnPlaystate.show-focus:focus { background: #f59e0b; color: #000 }";
        assert_eq!(shown(button, Own::default()), ["#f59e0b", "#000000"]);
        let accent = Own {
            accent: Some(hex(0x33cc66ff)),
            ..Own::default()
        };
        assert_eq!(shown(menu, accent)[0], "#33cc66");
        // Without a word about it there is the accent, and without that the color of the text.
        let play = ".btnPlay { background: #cba6f7 !important; color: #111111 !important }";
        assert_eq!(shown(play, Own::default()), ["#cba6f7", "#111111"]);
        assert_eq!(shown("body { color: #eeeeee }", Own::default()), ["#eeeeee", "#000000"]);
    }

    #[test]
    fn the_selection_is_seen_on_every_ground() {
        let theme = |page: u32, play: u32| {
            format!(
                "html, body, .backgroundContainer {{ background: #{page:06x} }} \
                 .btnPlay {{ background: #{play:06x} !important }}"
            )
        };
        for (page, play) in [
            (0x000000, 0x004aac),
            (0x113111, 0x228b22),
            (0xeff1f5, 0xffd0ff),
            (0x222222, 0x262626),
        ] {
            let (color, words) = selection(&theme(page, play), Own::default());
            let page = hex(page << 8 | 0xff);
            assert!(contrast(color, page) >= SEEN, "{} on {}", text(color), text(page));
            assert!(contrast(words, color) >= READABLE, "{} on {}", text(words), text(color));
        }
        // It stays the color of the theme, only a little lighter.
        let (blue, _) = selection(&theme(0x000000, 0x004aac), Own::default());
        assert!(blue.b > blue.r + 0.3, "{}", text(blue));
    }
}
