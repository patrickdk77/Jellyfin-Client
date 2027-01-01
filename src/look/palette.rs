//! All parts of a theme and the colors of the whole app, computed once for each theme. Most of what the app draws has no
//! element in the web page of Jellyfin. It takes these colors, so that it goes with the parts that have one.

use super::{
    color::{READABLE, contrast, hex, luminance, mix, over, readable, strength, with_alpha},
    ground::{self, Ground, Plate},
    paint::{self, Paint, Painter},
    parts::{Fill, Form, Part, Place, Touch, Words},
};
use jfc_css::{Engine, Env, Rgba};
use std::collections::HashMap;

/// The page of the app without a theme.
const PAGE: Rgba = Rgba::new(16. / 255., 16. / 255., 16. / 255., 1.);
const INK: Rgba = Rgba::new(246. / 255., 246. / 255., 246. / 255., 1.);
const WHITE: Rgba = Rgba::new(1., 1., 1., 1.);
/// How far a sign has to stand out from what is behind it.
const SEEN: f32 = 3.;

/// The colors that the user chose by hand. They come before the ones of a theme.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Own {
    pub accent: Option<Rgba>,
    pub text: Option<Rgba>,
    pub background: Option<Rgba>,
    pub header: Option<Rgba>,
}

/// The colors of the app. What is not there keeps the color that the app has without a theme.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Palette {
    /// The color of the page at a distance.
    pub page: Option<Rgba>,
    pub ink: Option<Rgba>,
    /// The less important text.
    pub dim: Option<Rgba>,
    pub heading: Option<Rgba>,
    /// Dialogs, menus and lists at the side.
    pub panel: Option<Rgba>,
    /// Buttons and fields.
    pub raise: Option<Rgba>,
    pub line: Option<Rgba>,
    pub accent: Option<Rgba>,
    /// Words on the accent.
    pub on_accent: Option<Rgba>,
    /// The accent as the color of words and signs on the page and on a panel.
    pub accent_ink: Option<Rgba>,
}

/// Everything that a theme does to the app.
#[derive(Clone, Debug, Default)]
pub struct Computed {
    pub paints: HashMap<(Place, Part, Touch), Paint>,
    /// What is behind the parts of a page, from the back to the front. Without any it is the page of the app.
    pub pages: HashMap<Place, Vec<Plate>>,
    /// The space at the side of a card and below it.
    pub spaces: HashMap<Place, (f32, f32)>,
    /// How far the header is from the sides and the top of the window.
    pub header_gap: (f32, f32),
    pub palette: Palette,
    /// What is selected with a remote, and the words on it.
    pub selection: Option<(Rgba, Rgba)>,
    /// The same for what lies on a menu that does not go with the page, like paper on a dark one.
    pub paper: Option<Box<Computed>>,
    /// There is no style sheet, only an accent that the user chose. Everything that has no accent stays as it is.
    pub is_plain: bool,
}

/// Whether the theme says something about the ground of a part that can be seen.
fn fill(paint: &Paint, below: Rgba) -> Option<Rgba> {
    let ground = paint.ground.as_ref().filter(|ground| !ground.is_clear())?;
    let color = ground.middle(100., 100., Rgba::TRANSPARENT);
    (color.a > 0.03).then(|| over(color, below))
}

/// Whether the color stands out from the page, so that it can be the accent.
fn stands_out(color: Rgba, page: Rgba) -> bool {
    contrast(color, page) >= 1.6 || strength(color) > 0.35
}

impl Computed {
    pub fn new(engine: &Engine, env: &Env, form: Form, own: Own) -> Self {
        let mut painter = Painter::new(engine, env, form);
        let mut web = Painter::new(paint::web(), env, form);
        let mut all = Self::default();
        for &part in Part::ALL {
            for place in Place::ALL {
                if place != Place::Home && !part.has_places() {
                    continue;
                }
                for touch in Touch::ALL {
                    let paint = painter.paint(&mut web, part, place, touch);
                    all.paints.insert((place, part, touch), paint);
                }
            }
        }
        let empty = web_pages(&mut web);
        for place in Place::PAGES {
            let plates = paint::page(&mut painter, place);
            if plates != empty[&place] {
                all.pages.insert(place, plates);
            }
        }
        for place in Place::ALL {
            if let Some(space) = paint::space(&mut painter, &mut web, place) {
                all.spaces.insert(place, space);
            }
        }
        all.header_gap = paint::header_gap(&mut painter);
        all.finish(env, own);
        all
    }

    pub fn paint(&self, place: Place, part: Part, touch: Touch) -> &Paint {
        let place = if part.has_places() { place } else { Place::Home };
        static NOTHING: std::sync::LazyLock<Paint> = std::sync::LazyLock::new(Paint::default);
        self.paints.get(&(place, part, touch)).unwrap_or(&NOTHING)
    }

    fn plain(&self, part: Part) -> &Paint {
        self.paint(Place::Home, part, Touch::None)
    }

    /// The color of a page at a distance.
    pub fn page_color(&self, place: Place, env: &Env) -> Option<Rgba> {
        let plates = self.pages.get(&place)?;
        let mut sum = Rgba::TRANSPARENT;
        for (x, y) in ground::spots() {
            let color = ground::at(plates, x * env.width, y * env.height, env.width, env.height, PAGE);
            sum = Rgba::new(sum.r + color.r, sum.g + color.g, sum.b + color.b, sum.a + color.a);
        }
        let count = ground::spots().count() as f32;
        Some(Rgba::new(sum.r / count, sum.g / count, sum.b / count, 1.))
    }

    fn finish(&mut self, env: &Env, own: Own) {
        let only_accent = Own {
            accent: own.accent,
            ..Default::default()
        };
        let has_paint = self.paints.values().any(|paint| *paint != Paint::default());
        self.is_plain = own == only_accent && !has_paint && self.pages.is_empty() && self.spaces.is_empty();
        if let Some(color) = own.background {
            self.pages = Place::PAGES.map(|place| (place, vec![Plate::solid(color)])).into();
        } else {
            self.follow_light(env);
        }
        if let Some(color) = own.header.or(own.background) {
            for touch in Touch::ALL {
                self.set(Part::Header, touch, |paint| paint.ground = Some(Ground::solid(color)));
            }
        }
        self.palette = self.colors(env, own);
        self.paper = self.paper(env, own).map(Box::new);
        self.follow_panel(env);
        self.frame_sign_in();
        self.follow_palette(own);
        if self.is_plain {
            // The side menu marks its open line with a gray one.
            self.paints
                .retain(|(_, part, _), _| part.has_accent() && *part != Part::DrawerLineOn);
        } else {
            self.make_readable(env, own);
            self.selection = Some(self.selection(own));
        }
    }

    fn set(&mut self, part: Part, touch: Touch, change: impl Fn(&mut Paint)) {
        for place in Place::ALL {
            if let Some(paint) = self.paints.get_mut(&(place, part, touch)) {
                change(paint);
            }
        }
    }

    /// A theme for a light page often counts on the light theme of Jellyfin below it. Its dark words are on a dark page
    /// then. Here it gets a page of its own color, if it has one for its other parts.
    fn follow_light(&mut self, env: &Env) {
        let Some(ink) = self.plain(Part::Page).ink else { return };
        let page = self.page_color(Place::Home, env).unwrap_or(PAGE);
        if contrast(ink, page) >= READABLE || luminance(ink) > 0.4 {
            return;
        }
        let parts = [
            Part::CardBox,
            Part::LibraryBox,
            Part::Dialog,
            Part::Header,
            Part::Drawer,
            Part::Menu,
        ];
        let light = parts.into_iter().filter_map(|part| fill(self.plain(part), page));
        if let Some(light) = light.into_iter().find(|light| contrast(ink, *light) >= READABLE) {
            self.pages = Place::PAGES.map(|place| (place, vec![Plate::solid(light)])).into();
        }
    }

    fn colors(&self, env: &Env, own: Own) -> Palette {
        let own_page = self.page_color(Place::Home, env);
        let page = own_page.unwrap_or(PAGE);
        let ground = |part| fill(self.plain(part), page);
        let first = |parts: &[Part]| parts.iter().find_map(|part| ground(*part));

        let ink = own.text.or(self.plain(Part::Page).ink);
        let ink = ink.map(|ink| over(ink, page)).or(own_page.map(|_| INK));
        let ink = ink.map(|ink| if own.text.is_some() { ink } else { readable(ink, page) });
        let words = ink.unwrap_or(INK);

        let panel = first(&[Part::Dialog, Part::Menu, Part::CardBox, Part::Header, Part::Drawer]);
        // Words have to be readable on it, too.
        let panel = panel.filter(|panel| contrast(words, *panel) >= READABLE);
        let panel = panel.or(own_page.map(|page| mix(page, words, 0.07)));
        // A theme can give every button its accent. The app has many more buttons on a page than the web page has.
        let raise = [Part::Raised, Part::Field, Part::Choice, Part::Button]
            .into_iter()
            .filter_map(ground);
        let is_seen = |raise: &Rgba| contrast(*raise, page) >= 1.08;
        let mut raise = raise
            .into_iter()
            .filter(|raise| strength(*raise) < 0.3 && is_seen(raise));
        let raise = raise.find(|raise| contrast(words, *raise) >= READABLE);
        let raise = raise.or(own_page.or(panel).map(|below| mix(below, words, 0.11)));

        let dim = [Part::CardMore, Part::SettingMore, Part::ItemMore];
        let dim = dim.iter().find_map(|part| self.plain(*part).ink);
        let dim = dim.map(|dim| over(dim, page)).or(ink.map(|ink| mix(ink, page, 0.35)));
        let dim = dim.map(|dim| {
            let dim = readable(dim, page);
            panel.map_or(dim, |panel| {
                if contrast(dim, panel) < READABLE {
                    readable(dim, panel)
                } else {
                    dim
                }
            })
        });

        let border = [Part::Dialog, Part::Menu, Part::Field, Part::CardBox]
            .into_iter()
            .find_map(|part| {
                let color = self.plain(part).border.as_ref()?.color.bottom;
                (color.a > 0.).then(|| over(color, panel.unwrap_or(page)))
            });
        let line = border.or(own_page.or(panel).map(|below| mix(below, words, 0.2)));

        let mut accent = own.accent.map(|accent| {
            // The same words as before on a color that the user chose.
            let light = 0.299 * accent.r + 0.587 * accent.g + 0.114 * accent.b > 0.58;
            (accent, if light { Rgba::BLACK } else { WHITE })
        });
        for part in [
            Part::Play,
            Part::Submit,
            Part::ProgressFill,
            Part::TabOn,
            Part::CheckOn,
            Part::SliderFill,
        ] {
            let paint = self.plain(part);
            let color = paint
                .ground
                .as_ref()
                .map(|ground| ground.middle(100., 100., Rgba::TRANSPARENT));
            let color = color.filter(|color| color.a >= 0.25).map(|color| over(color, page));
            // Some themes only color the words of the tab.
            let color = color.or(paint.ink.filter(|ink| part == Part::TabOn && strength(*ink) > 0.15));
            if let Some(color) = color.filter(|color| accent.is_none() && stands_out(*color, page)) {
                let words = paint
                    .ink
                    .map(|ink| over(ink, color))
                    .filter(|ink| contrast(*ink, color) >= READABLE);
                accent = Some((color, words.unwrap_or_else(|| words_on(color))));
            }
        }
        let heading = self.plain(Part::Heading).ink;
        if let Some(color) = heading.filter(|ink| accent.is_none() && strength(*ink) > 0.15) {
            accent = Some((color, words_on(color)));
        }
        let accent_ink = accent.map(|(accent, _)| {
            let accent = readable(accent, page);
            panel.map_or(accent, |panel| {
                if contrast(accent, panel) < 3. {
                    readable(accent, panel)
                } else {
                    accent
                }
            })
        });
        Palette {
            page: own_page,
            ink,
            dim,
            heading: own.text.or(heading.map(|heading| readable(over(heading, page), page))),
            panel,
            raise,
            line,
            accent: accent.map(|(accent, _)| accent),
            on_accent: accent.map(|(_, words)| words),
            accent_ink,
        }
    }

    /// The words of the page to sign in cannot be read on every picture, so they get a panel behind them.
    fn frame_sign_in(&mut self) {
        let plates = self.pages.get(&Place::SignIn).into_iter().flatten();
        let has_picture = plates.flat_map(|plate| plate.ground.links()).next().is_some();
        let is_clear = self.plain(Part::SignIn).ground.as_ref().is_none_or(Ground::is_clear);
        if let Some(panel) = self.palette.panel.filter(|_| has_picture && is_clear) {
            let ground = Ground::solid(with_alpha(panel, 0.86));
            self.set(Part::SignIn, Touch::None, |paint| paint.ground = Some(ground.clone()));
        }
    }

    /// A theme can have menus like paper on a dark page. What only has the lines of a menu keeps that, with the words that
    /// the theme has there.
    fn paper(&self, env: &Env, own: Own) -> Option<Self> {
        let ground = fill(self.plain(Part::Menu), self.palette.page.unwrap_or(PAGE))?;
        let ink = over(self.plain(Part::MenuLine).ink?, ground);
        let is_other = contrast(self.palette.ink.unwrap_or(INK), ground) < READABLE;
        if !is_other || contrast(ink, ground) < READABLE {
            return None;
        }
        let mut paper = self.clone();
        paper.palette = Palette {
            page: Some(ground),
            ink: Some(ink),
            dim: Some(readable(mix(ink, ground, 0.35), ground)),
            heading: Some(ink),
            panel: Some(ground),
            raise: Some(mix(ground, ink, 0.11)),
            line: Some(mix(ground, ink, 0.2)),
            accent_ink: self.palette.accent.map(|accent| readable(accent, ground)),
            ..self.palette
        };
        paper.follow_palette(own);
        paper.make_readable(env, own);
        paper.selection = Some(paper.selection(own));
        Some(paper)
    }

    /// What has more in it than a menu, like a dialog, has the colors of the page everywhere. If these could not be read on
    /// the ground that the theme has there, it gets the one of a panel.
    fn follow_panel(&mut self, env: &Env) {
        let Some((ink, panel)) = self.palette.ink.zip(self.palette.panel) else {
            return;
        };
        for part in [Part::Dialog, Part::Menu, Part::Drawer, Part::Bar] {
            let ground = fill(self.plain(part), self.palette.page.unwrap_or(PAGE));
            if ground.is_none_or(|ground| contrast(ink, ground) >= READABLE) {
                continue;
            }
            for touch in Touch::ALL {
                self.set(part, touch, |paint| paint.ground = Some(Ground::solid(panel)));
            }
            // The words of the theme count on its own ground.
            let is_on_it = |inner: &Part| {
                let around = std::iter::successors(Some(*inner), |part| part.row().over);
                around.into_iter().any(|around| around == part) && self.below(Place::Home, *inner, env) == Some(panel)
            };
            let inner: Vec<_> = Part::ALL.iter().copied().filter(is_on_it).collect();
            for part in inner {
                self.set(part, Touch::None, |paint| paint.ink = None);
            }
        }
    }

    /// Gives the parts of which the theme says nothing the colors of the palette.
    fn follow_palette(&mut self, own: Own) {
        let palette = self.palette;
        for ((_, part, touch), paint) in &mut self.paints {
            let row = part.row();
            let is_accent = part.has_accent() && (*part != Part::TabOn || own.accent.is_some());
            if part.is_flat() && paint.ground.is_none() && paint.ink.is_some() {
                paint.ground = Some(Ground::default());
            }
            if (paint.ground.is_none() || (is_accent && own.accent.is_some())) && *touch == Touch::None {
                let color = match row.ground {
                    _ if is_accent => palette.accent,
                    Fill::Clear | Fill::Fixed(_) | Fill::Accent(_) => None,
                    Fill::Panel(_) => palette.panel,
                    Fill::Raise(_) => palette.raise,
                };
                if let Some(color) = color {
                    paint.ground = Some(Ground::solid(color));
                    if is_accent {
                        paint.ink = palette.on_accent;
                    }
                }
            }
            if own.text.is_some() && matches!(row.ink, Words::Ink(_)) {
                paint.ink = own.text;
            }
            if paint.ink.is_none() && *touch == Touch::None {
                paint.ink = match row.ink {
                    Words::Ink(_) => palette.ink,
                    Words::Dim(_) => palette.dim,
                    Words::White => Some(WHITE),
                };
            }
        }
    }

    /// The color behind the words of a part. `None` if there may be a picture behind them.
    pub fn below(&self, place: Place, part: Part, env: &Env) -> Option<Rgba> {
        let row = part.row();
        let below = match row.over {
            Some(Part::CardImage | Part::Progress | Part::Slider) => return None,
            Some(part) => self.below(place, part, env)?,
            None if matches!(part, Part::VideoBar | Part::VideoButton | Part::VideoFill | Part::Shade) => return None,
            None => {
                let page = if is_on_title(part) { Place::Title } else { place };
                self.page_color(page, env).unwrap_or(PAGE)
            }
        };
        if part == Part::CardImage || part == Part::LibraryImage || part == Part::PersonImage {
            return None;
        }
        let color = match &self.paint(place, part, Touch::None).ground {
            Some(ground) => ground.middle(100., 40., below),
            None => over(
                match row.ground {
                    Fill::Clear => Rgba::TRANSPARENT,
                    Fill::Accent(color) | Fill::Panel(color) | Fill::Raise(color) => hex(color << 8 | 0xff),
                    Fill::Fixed(color) => hex(color),
                },
                below,
            ),
        };
        Some(color)
    }

    /// The color of the words of a part.
    pub fn ink(&self, place: Place, part: Part) -> Rgba {
        self.paint(place, part, Touch::None)
            .ink
            .unwrap_or(match part.row().ink {
                Words::Ink(color) | Words::Dim(color) => hex(color << 8 | 0xff),
                Words::White => WHITE,
            })
    }

    /// No words that nobody can read, whatever a theme does.
    fn make_readable(&mut self, env: &Env, own: Own) {
        for place in Place::ALL {
            for &part in Part::ALL {
                if !self.paints.contains_key(&(place, part, Touch::None)) {
                    continue;
                }
                let is_own = own.text.is_some() && matches!(part.row().ink, Words::Ink(_));
                // Some themes only say the color of a sign on a picture or only the one of its ground, and count on
                // another one for the rest. Nobody knows the picture, and a sign needs less than words.
                let on_picture = || {
                    let ground = self.paint(place, part, Touch::None).ground.as_ref();
                    let ground = ground.map(|ground| ground.middle(100., 40., Rgba::BLACK));
                    (part.row().over == Some(Part::CardImage)).then_some((ground.unwrap_or(Rgba::BLACK), SEEN))
                };
                let below = self.below(place, part, env).map(|below| (below, READABLE));
                let Some((below, least)) = below.or_else(on_picture).filter(|_| !is_own) else {
                    continue;
                };
                let ink = self.ink(place, part);
                if contrast(ink, below) < least {
                    let ink = readable(ink, below);
                    if let Some(paint) = self.paints.get_mut(&(place, part, Touch::None)) {
                        paint.ink = Some(ink);
                    }
                }
            }
        }
    }
}

fn is_on_title(part: Part) -> bool {
    part.row().path.starts_with("{title}")
}

fn words_on(color: Rgba) -> Rgba {
    if contrast(WHITE, color) >= READABLE || contrast(WHITE, color) > contrast(Rgba::BLACK, color) {
        WHITE
    } else {
        Rgba::BLACK
    }
}

/// The pages without a theme.
fn web_pages(web: &mut Painter<'_>) -> HashMap<Place, Vec<Plate>> {
    Place::PAGES.map(|place| (place, paint::page(web, place))).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use jfc_css::Sheet;

    fn computed(css: &str, form: Form, own: Own) -> Computed {
        let theme = Sheet {
            css,
            ..Default::default()
        };
        let engine = Engine::compile(&[paint::web_sheet(), theme]);
        Computed::new(&engine, &Env::default(), form, own)
    }

    fn themed(css: &str) -> Computed {
        computed(css, Form::Desktop, Own::default())
    }

    /// A color the way that a style sheet names it.
    fn told(color: Option<Rgba>) -> u32 {
        let color = color.unwrap();
        let channels = [color.r, color.g, color.b].map(|channel| (channel * 255.).round() as u32);
        channels[0] << 16 | channels[1] << 8 | channels[2]
    }

    /// Every text that is on a color and not on a picture.
    fn hard_to_read(all: &Computed) -> Vec<(Place, Part)> {
        let env = Env::default();
        let spots = Place::ALL
            .into_iter()
            .flat_map(|place| Part::ALL.iter().map(move |part| (place, *part)));
        let is_hard = |(place, part): &(Place, Part)| {
            let below = all.below(*place, *part, &env);
            below.is_some_and(|below| contrast(all.ink(*place, *part), below) < READABLE)
        };
        spots.filter(is_hard).collect()
    }

    #[test]
    fn the_web_page_alone_changes_nothing() {
        let all = themed("");
        assert_eq!(all.palette, Palette::default());
        assert!(all.pages.is_empty() && all.spaces.is_empty());
        for (key, paint) in &all.paints {
            let nothing = Paint {
                ink: paint.ink,
                ..Default::default()
            };
            assert_eq!(*paint, nothing, "{key:?}");
        }
    }

    #[test]
    fn a_rule_finds_its_part_by_the_page_around_it() {
        let all = themed(
            "#indexPage .itemsContainer > .card .cardText-first { color: #ff0000 }
             #itemDetailPage .btnPlay { background: #ffcc00; color: #101010 }
             .layout-tv .skinHeader { background: #00ff00 }",
        );
        let ink = |place| all.paint(place, Part::CardText, Touch::None).ink;
        assert_eq!(ink(Place::Home), Some(hex(0xff0000ff)));
        assert_ne!(ink(Place::Library), Some(hex(0xff0000ff)));
        let play = all.paint(Place::Home, Part::Play, Touch::None);
        assert_eq!(play.ground, Some(Ground::solid(hex(0xffcc00ff))));
        assert_eq!(play.ink, Some(hex(0x101010ff)));
        assert_eq!(all.paint(Place::Home, Part::Header, Touch::None).ground, None);
        let tv = computed(
            ".layout-tv .skinHeader { background: #00ff00 }",
            Form::Tv,
            Own::default(),
        );
        assert_eq!(
            tv.paint(Place::Home, Part::Header, Touch::None).ground,
            Some(Ground::solid(hex(0x00ff00ff)))
        );
    }

    #[test]
    fn everything_else_takes_the_colors_of_the_theme() {
        let all = themed(
            "html, body, .backgroundContainer { background: #1a0a2a; color: #eeddff }
             #itemDetailPage .btnPlay { background: #ffcc00 }
             .dialog { background: #331144 }",
        );
        let palette = all.palette;
        assert_eq!(told(palette.page), 0x1a0a2a);
        assert_eq!(told(palette.ink), 0xeeddff);
        assert_eq!(told(palette.accent), 0xffcc00);
        assert_eq!(told(palette.on_accent), 0x000000);
        assert_eq!(told(palette.panel), 0x331144);
        // What the theme does not name follows.
        let submit = all.paint(Place::Home, Part::Submit, Touch::None);
        assert_eq!(submit.ground, Some(Ground::solid(hex(0xffcc00ff))));
        assert_eq!(hard_to_read(&all), []);
    }

    #[test]
    fn the_colors_of_the_user_come_first() {
        let own = Own {
            accent: Some(hex(0x00ff00ff)),
            background: Some(hex(0x202020ff)),
            ..Default::default()
        };
        let css = "body { background: #1a0a2a } .btnPlay { background: #ffcc00 !important }";
        let all = computed(css, Form::Desktop, own);
        assert_eq!(all.palette.accent, own.accent);
        assert_eq!(all.palette.page, own.background);
        let play = all.paint(Place::Home, Part::Play, Touch::None);
        assert_eq!(play.ground, Some(Ground::solid(hex(0x00ff00ff))));
    }

    #[test]
    fn an_accent_alone_changes_nothing_else() {
        let own = Own {
            accent: Some(hex(0x30c060ff)),
            ..Default::default()
        };
        let all = Computed::new(paint::web(), &Env::default(), Form::Phone, own);
        assert!(all.is_plain && all.palette.accent == own.accent && all.paper.is_none());
        let palette = Palette {
            accent: None,
            on_accent: None,
            accent_ink: None,
            ..all.palette
        };
        assert_eq!(palette, Palette::default());
        assert!(all.paints.keys().all(|(_, part, _)| part.has_accent()));
        // White words on it as before, although dark ones would stand out more.
        assert_eq!(all.plain(Part::Submit).ink, Some(WHITE));
        assert!(all.plain(Part::Submit).ground.is_some());
        let own = Own {
            text: Some(hex(0xff0000ff)),
            ..own
        };
        assert!(!Computed::new(paint::web(), &Env::default(), Form::Phone, own).is_plain);
        assert!(!computed(".sectionTitle { color: #ff0000 }", Form::Phone, Own::default()).is_plain);
    }

    #[test]
    fn dark_words_get_a_light_page() {
        let all = themed("html, body, .cardText { color: #4c4f69 } .visualCardBox, .dialog { background: #eff1f5 }");
        assert_eq!(told(all.palette.page), 0xeff1f5);
        assert_eq!(told(all.palette.ink), 0x4c4f69);
        assert_eq!(hard_to_read(&all), []);
    }

    #[test]
    fn words_can_be_read_whatever_a_theme_does() {
        let css = "* { color: #777777 !important; background: #808080 !important }";
        assert_eq!(hard_to_read(&themed(css)), []);
        let css = "body { background: #ffffff } .btnPlay { background: #ffffff; color: #fefefe }";
        assert_eq!(hard_to_read(&themed(css)), []);
    }

    #[test]
    fn a_sign_on_a_picture_can_be_seen() {
        let play = |css: &str| {
            let all = themed(&format!(".cardOverlayContainer > .cardOverlayFab-primary {{ {css} }}"));
            all.ink(Place::Library, Part::CardPlay)
        };
        // White on white, and black without a ground.
        assert!(play("background: #ffffff !important; color: #ffffff").r < 0.6);
        assert!(play("color: #000000").r > 0.4);
        assert_eq!(play("background: #ffffff !important; color: #000000"), Rgba::BLACK);
    }

    #[test]
    fn a_sign_that_a_theme_hides_has_the_color_of_the_page() {
        let page = "html, body, .backgroundContainer { background: #101820; color: #ddeeff }";
        let all = themed(&format!(
            "{page} .headerButton, .headerButton * {{ color: transparent }}"
        ));
        assert_eq!(told(Some(all.ink(Place::Home, Part::HeaderButton))), 0xddeeff);
    }

    #[test]
    fn the_page_to_sign_in_has_its_own_ground() {
        let page = ".backgroundContainer { background: #101820 }";
        let wall = "#loginPage { background: url(https://example.com/wall.jpg) }";
        let all = themed(&format!("{page} {wall}"));
        let links = |place| all.pages[&place].iter().flat_map(|plate| plate.ground.links()).count();
        assert_eq!((links(Place::SignIn), links(Place::Home)), (1, 0));
        let form = |all: &Computed| all.paint(Place::Home, Part::SignIn, Touch::None).ground.clone();
        assert!(form(&all).is_some_and(|ground| ground.color.a > 0.8));
        // A frame of the theme stays, and a plain page needs none.
        let frame = "#loginPage .padded-bottom-page { background: #400000 }";
        let framed = themed(&format!("{wall} {frame}"));
        assert_eq!(form(&framed), Some(Ground::solid(hex(0x400000ff))));
        assert!(form(&themed(page)).is_none_or(|ground| ground.is_clear()));
    }

    #[test]
    fn a_menu_goes_with_the_words_of_the_page() {
        let page = "html, body, .backgroundContainer { background: #1c1c1b; color: #e5e2db }";
        let ground = |css: &str| {
            let all = themed(&format!("{page} {css}"));
            let menu = all.paint(Place::Home, Part::Menu, Touch::None).ground.clone().unwrap();
            (menu.color, all.palette)
        };
        // Like paper on a dark page: what the app has in its dialogs could not be read.
        let css = ".dialog { background: #f4ecdc } .dialog * { color: #2b2620 }";
        let (panel, palette) = ground(css);
        assert_eq!(Some(panel), palette.panel);
        assert!(contrast(palette.ink.unwrap(), panel) >= READABLE);
        // They have the words of the page then, and not the ones for the paper in a lighter color.
        let all = themed(&format!("{page} {css}"));
        for part in [
            Part::Dialog,
            Part::DialogHeading,
            Part::Menu,
            Part::MenuLine,
            Part::MenuSign,
        ] {
            assert_eq!(all.ink(Place::Home, part), palette.ink.unwrap(), "{part:?}");
        }
        // A menu with nothing but its lines stays paper.
        let paper = all.paper.as_ref().unwrap();
        assert_eq!(told(paper.palette.page), 0xf4ecdc);
        assert_eq!(told(paper.palette.ink), 0x2b2620);
        let menu = paper.plain(Part::Menu).ground.clone();
        assert_eq!(menu, Some(Ground::solid(hex(0xf4ecdcff))));
        assert_eq!(told(Some(paper.ink(Place::Home, Part::MenuLine))), 0x2b2620);
        assert_eq!(hard_to_read(paper), []);
        // Any other one stays as it is.
        let (dark, _) = ground(".dialog { background: #301840 }");
        assert_eq!(told(Some(dark)), 0x301840);
        assert!(
            themed(&format!("{page} .dialog {{ background: #301840 }}"))
                .paper
                .is_none()
        );
    }

    #[test]
    fn the_margin_of_a_card_is_its_space() {
        let space = |margin: &str| {
            let css = format!("#indexPage .itemsContainer > .card {{ margin: 0 {margin} 20px {margin} }}");
            let all = themed(&css);
            assert!(!all.spaces.contains_key(&Place::Library));
            all.spaces[&Place::Home]
        };
        let (narrow, wide) = (space("7px"), space("10px"));
        assert!(
            (wide.0 - narrow.0 - 6.).abs() < 0.01 && wide.1 == narrow.1,
            "{narrow:?} {wide:?}"
        );
    }
}
