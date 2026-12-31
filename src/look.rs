//! The look of the app: what the theme that is on says about its parts, and the colors that everything else takes.
//!
//! A part that the web page of Jellyfin has too is a [`Part`]. It paints an element with what the theme sets for it, and
//! leaves everything else as it is. What only the app has takes one of the colors [`ink`], [`dim`], [`accent`],
//! [`panel`] and so on, which all want to be told the color without a theme. Without a theme nothing here changes
//! anything.

mod color;
#[cfg(test)]
mod fixed;
mod ground;
mod paint;
mod palette;
mod parts;
mod selection;

pub use ground::Picture;
pub use paint::{web, web_sheet};
pub use palette::{Computed, Own};
pub use parts::{Form, Part, Place, Touch};
pub use selection::THIN;

use color::hex;
use gpui_kit::{component::theme::ThemeColor, prelude::*, *};
use ground::{Ground, Plate};
use jfc_css::{self as css, TextAlign, TextTransform};
use paint::Paint;
use palette::Palette;
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::Arc,
};

/// What the theme says about one part.
#[derive(Clone, Default)]
struct Painted {
    style: StyleRefinement,
    /// A ground that takes a picture.
    ground: Option<Ground>,
    case: Option<TextTransform>,
    is_hidden: bool,
    is_circle: bool,
    /// Whether it has a ground or a border.
    is_boxed: bool,
    /// The one color that is nearest to its ground.
    middle: Option<Hsla>,
    /// The words and the ground with the pointer on it.
    hover: (Option<Hsla>, Option<Hsla>),
}

/// What is behind a page.
struct Behind {
    /// The first page with the same ground, so that it is drawn only once.
    first: Place,
    color: Option<Hsla>,
    detail: f32,
    /// Nothing but the color.
    is_plain: bool,
}

/// Which ground is drawn into a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Backing {
    Page(Place),
    Part(Part, Place, Touch),
}

/// A ground that has to be drawn, with its size in pixels of the page and in pixels of the screen.
pub struct Wanted {
    pub backing: Backing,
    pub svg: String,
    pub size: Size<DevicePixels>,
    /// Nothing stands there yet.
    pub is_new: bool,
}

/// The pictures of the grounds, and what is still to be drawn.
#[derive(Default)]
struct Backings {
    done: HashMap<Backing, (Size<DevicePixels>, Arc<RenderImage>)>,
    asked: HashMap<Backing, Size<DevicePixels>>,
    /// The ones that cannot be drawn.
    failed: HashSet<Backing>,
    /// How many were drawn.
    count: usize,
    /// A page is on the screen whose pictures are not loaded yet.
    has_new_links: bool,
}

impl Backings {
    fn has(&self, backing: Backing, size: Size<DevicePixels>) -> bool {
        self.done.get(&backing).is_some_and(|(own, _)| *own == size)
    }
}

/// Everything about the theme that is on.
#[derive(Default)]
pub struct Look {
    /// `None` without a theme.
    computed: Option<Computed>,
    painted: HashMap<(Place, Part, Touch), Painted>,
    behind: HashMap<Place, Behind>,
    env: css::Env,
    /// How many pixels a pixel of the web page has.
    scale: f32,
    pictures: HashMap<Arc<str>, Picture>,
    backings: RefCell<Backings>,
    /// Whether somebody has seen the page to sign in. Its picture is only loaded then.
    shows_sign_in: Cell<bool>,
    /// The look of what lies on a menu, if it does not go with the page.
    paper: Option<Rc<Look>>,
}

thread_local! {
    static NOW: RefCell<Rc<Look>> = RefCell::default();
}

/// The look that everything is drawn with.
pub fn now() -> Rc<Look> {
    NOW.with_borrow(Rc::clone)
}

pub fn set(look: Rc<Look>) -> Rc<Look> {
    NOW.replace(look)
}

/// Draws something with another look, like the small pages on the page of a theme.
pub fn with<T>(look: Rc<Look>, draw: impl FnOnce() -> T) -> T {
    let before = set(look);
    let drawn = draw();
    set(before);
    drawn
}

/// While it lives, a menu is drawn that only has lines, see [`in_menu`].
#[must_use]
pub struct InMenu(Option<Rc<Look>>);

/// Draws a menu or a sheet until the answer is dropped. One with nothing but lines keeps the ground and the words of the
/// theme, also where they do not go with the page. One with more in it, like fields and sliders, has the colors of the page.
pub fn in_menu(has_only_lines: bool) -> InMenu {
    InMenu(now().paper.clone().filter(|_| has_only_lines).map(set))
}

impl Drop for InMenu {
    fn drop(&mut self) {
        if let Some(before) = self.0.take() {
            set(before);
        }
    }
}

fn hsla(color: css::Rgba) -> Hsla {
    Rgba {
        r: color.r,
        g: color.g,
        b: color.b,
        a: color.a,
    }
    .into()
}

/// The size that an SVG says it has, or the one that a browser takes without any.
pub fn svg_size(svg: &[u8]) -> (f32, f32) {
    let text = String::from_utf8_lossy(svg);
    let head = text
        .split_once("<svg")
        .and_then(|(_, rest)| rest.split_once('>'))
        .map_or("", |(head, _)| head);
    let value = |name: &str| {
        let (_, rest) = head.split_once(&format!(" {name}="))?;
        rest.strip_prefix(['"', '\''])?.split(['"', '\'']).next()
    };
    let side = |name| value(name)?.trim_end_matches("px").parse::<f32>().ok();
    let view = value("viewBox").map(|view| view.split([' ', ',']).filter_map(|side| side.parse().ok()).collect());
    let view: Vec<f32> = view.unwrap_or_default();
    let view = (
        view.get(2).copied().unwrap_or(300.),
        view.get(3).copied().unwrap_or(150.),
    );
    let ratio = view.0 / view.1.max(0.01);
    match (side("width"), side("height")) {
        (Some(width), Some(height)) => (width, height),
        (Some(width), None) => (width, width / ratio),
        (None, Some(height)) => (height * ratio, height),
        (None, None) => view,
    }
}

pub fn from_gpui(color: Rgba) -> css::Rgba {
    css::Rgba::new(color.r, color.g, color.b, color.a)
}

/// A color of the palette, or the one of the app without a theme.
fn pick(own: u32, choose: impl FnOnce(&Palette) -> Option<css::Rgba>) -> Hsla {
    let look = now();
    let themed = look.computed.as_ref().and_then(|computed| choose(&computed.palette));
    themed.map_or_else(|| rgb(own).into(), hsla)
}

/// The color of text and signs.
pub fn ink(own: u32) -> Hsla {
    pick(own, |palette| palette.ink)
}

/// The color of the less important text.
pub fn dim(own: u32) -> Hsla {
    pick(own, |palette| palette.dim)
}

/// The ground of the main buttons and of what is chosen.
pub fn accent(own: u32) -> Hsla {
    pick(own, |palette| palette.accent)
}

/// Words and signs on the accent.
pub fn on_accent(own: u32) -> Hsla {
    pick(own, |palette| palette.on_accent)
}

/// The accent as the color of words and signs.
pub fn accent_ink(own: u32) -> Hsla {
    pick(own, |palette| palette.accent_ink)
}

/// The heading of a page, of a piece of it or of a dialog.
pub fn headed(part: Part, el: Div, text: impl Into<SharedString>) -> Div {
    part.on(el).child(part.words(text))
}

/// How much less important words show of their color. Without a theme it is `own`, with one enough to be read on its page.
pub fn faint(own: f32) -> f32 {
    let palette = now().palette();
    let Some((ink, page)) = palette.ink.zip(palette.page) else {
        return own;
    };
    let steps = (0..=20).map(|step| own + (1. - own) * step as f32 / 20.);
    let mut steps = steps.filter(|share| color::contrast(color::mix(page, ink, *share), page) >= color::READABLE);
    steps.next().unwrap_or(1.)
}

/// Something that is on, like a button that says "On". Without a theme only its words say so.
pub fn chosen<T: Styled>(el: T) -> T {
    let palette = now().palette();
    match palette.accent.zip(palette.on_accent) {
        Some((accent, words)) => el.bg(hsla(accent)).text_color(hsla(words)),
        None => el,
    }
}

/// The accent as the ground of something, with words that go with it.
pub fn accented<T: Styled>(el: T, own: u32) -> T {
    let el = el.bg(accent(own));
    match now().palette().on_accent {
        Some(words) => el.text_color(hsla(words)),
        None => el,
    }
}

/// The letter of a user without a picture. It takes the accent of a theme, but not the one that a user chooses without any.
pub fn faced<T: Styled>(el: T, own: u32) -> T {
    if now().is_plain() {
        return el.bg(rgb(own));
    }
    accented(el, own)
}

/// A color with a meaning, like the one of a warning. It only gets lighter or darker if nobody could see it on the page.
pub fn signal(own: u32) -> Hsla {
    let color = hex(own << 8 | 0xff);
    pick(own, |palette| palette.page.map(|page| color::readable(color, page)))
}

/// The accent that lets something through, as RGBA.
pub fn accent_veil(own: u32) -> Hsla {
    let accent = now().palette().accent;
    accent.map_or_else(|| rgba(own).into(), |accent| hsla(accent).opacity(hex(own).a))
}

/// The page itself.
pub fn page(own: u32) -> Hsla {
    pick(own, |palette| palette.page)
}

/// The ground of a dialog, a menu or a list at the side.
pub fn panel(own: u32) -> Hsla {
    pick(own, |palette| palette.panel)
}

/// The same, if it lets something through, as RGBA.
pub fn panel_veil(own: u32) -> Hsla {
    let clear = pick(own >> 8, |palette| palette.panel);
    if now().is_plain() {
        rgba(own).into()
    } else {
        clear.opacity(hex(own).a)
    }
}

/// The ground of a button or a field that is not the main one.
pub fn raise(own: u32) -> Hsla {
    pick(own, |palette| palette.raise)
}

/// The same, if it lets something through, as RGBA.
pub fn raise_veil(own: u32) -> Hsla {
    let clear = pick(own >> 8, |palette| palette.raise);
    if now().is_plain() {
        rgba(own).into()
    } else {
        clear.opacity(hex(own).a)
    }
}

/// The same with the pointer on it.
pub fn raise_more(own: u32) -> Hsla {
    pick(own, |palette| {
        let ink = palette.ink.unwrap_or(css::Rgba::new(1., 1., 1., 1.));
        palette.raise.map(|raise| color::mix(raise, ink, 0.12))
    })
}

/// The color of a border.
pub fn line(own: u32) -> Hsla {
    pick(own, |palette| palette.line)
}

/// A thin layer of the color of the text over something, as RGBA. It is white on a dark page and dark on a light one.
pub fn veil(own: u32) -> Hsla {
    let look = now();
    let ink = look.computed.as_ref().and_then(|computed| computed.palette.ink);
    ink.map_or_else(|| rgba(own).into(), |ink| hsla(ink).opacity(hex(own).a))
}

/// The color for words or signs on that ground: the same one, or a lighter or darker one if nobody could read it. Without a
/// theme it stays as it is.
pub fn legible(ink: Hsla, ground: Hsla) -> Hsla {
    if now().is_plain() {
        return ink;
    }
    hsla(color::readable(from_gpui(ink.into()), from_gpui(ground.into())))
}

/// How far a color stands out from the one beside it, from 1 to 21.
pub fn contrast(color: Hsla, beside: Hsla) -> f32 {
    color::contrast(from_gpui(color.into()), from_gpui(beside.into()))
}

/// The ground of what is selected with a remote, and the words on it. Everything around it is at least three times
/// lighter or darker.
pub fn selection(own: u32, words: u32) -> (Hsla, Hsla) {
    match now().computed.as_ref().and_then(|computed| computed.selection) {
        Some((ground, words)) => (hsla(ground), hsla(words)),
        None => (rgb(own).into(), rgb(words).into()),
    }
}

/// The ink, or the next lighter or darker one that can be read on that ground.
pub fn readable(ink: Hsla, ground: Hsla) -> Hsla {
    hsla(color::readable(from_gpui(ink.into()), from_gpui(ground.into())))
}

/// The color, or the next lighter or darker one that stands out from the ground like something selected.
pub fn seen(color: Hsla, ground: Hsla) -> Hsla {
    hsla(selection::seen(from_gpui(color.into()), &[from_gpui(ground.into())]))
}

/// The shade on a picture with words, as RGBA. On a light page the words are dark, so it is light there and covers more.
pub fn shade(own: u32) -> Hsla {
    let palette = now().palette();
    let light = palette.page.filter(|page| color::luminance(*page) > 0.4);
    light.map_or_else(|| rgba(own).into(), |page| hsla(page).opacity(hex(own).a.max(0.6)))
}

/// A part on a page, with or without the pointer on it.
#[derive(Clone, Copy, Debug)]
pub struct Spot {
    part: Part,
    place: Place,
    touch: Touch,
}

impl Part {
    /// The part on another page than Home. It only matters for cards and headings.
    pub fn at(self, place: Place) -> Spot {
        Spot {
            part: self,
            place,
            touch: Touch::None,
        }
    }

    /// Paints an element.
    pub fn on<T: Styled>(self, el: T) -> T {
        self.at(Place::Home).on(el)
    }

    /// Gives an element only the font and the color of the text.
    pub fn font<T: Styled>(self, el: T) -> T {
        self.at(Place::Home).font(el)
    }

    /// Paints an element that can have a picture as its ground, before it gets its children.
    pub fn dress<T: Styled + ParentElement>(self, el: T) -> T {
        self.at(Place::Home).dress(el)
    }

    pub fn hover(self, style: StyleRefinement) -> StyleRefinement {
        self.at(Place::Home).hover(style)
    }

    pub fn words(self, text: impl Into<SharedString>) -> SharedString {
        self.at(Place::Home).words(text)
    }

    pub fn is_hidden(self) -> bool {
        self.at(Place::Home).is_hidden()
    }
}

impl Spot {
    pub fn touched(self, touch: Touch) -> Self {
        Self { touch, ..self }
    }

    /// Gives an element only the font and the color of the text.
    pub fn font<T: Styled>(self, mut el: T) -> T {
        self.painted(&now(), |painted| {
            let text = &painted.style.text;
            let font = StyleRefinement {
                text: TextStyleRefinement {
                    color: text.color,
                    font_family: text.font_family.clone(),
                    ..Default::default()
                },
                ..Default::default()
            };
            el.style().refine(&font);
        });
        el
    }

    /// Another part on the same page.
    pub fn of(self, part: Part) -> Self {
        Self { part, ..self }
    }

    fn painted<T>(self, look: &Look, read: impl FnOnce(&Painted) -> T) -> Option<T> {
        let place = if self.part.has_places() {
            self.place
        } else {
            Place::Home
        };
        look.painted.get(&(place, self.part, self.touch)).map(read)
    }

    /// Paints an element with everything the theme sets for this part.
    pub fn on<T: Styled>(self, mut el: T) -> T {
        self.painted(&now(), |painted| {
            el.style().refine(&painted.style);
        });
        el
    }

    /// Paints an element whose ground may need a picture. The picture is behind the children that the element gets later.
    pub fn dress<T: Styled + ParentElement>(self, el: T) -> T {
        self.dress_as(el, |el| el)
    }

    /// The same with other corners or borders than the theme has there. `shape` changes them before the picture takes them.
    pub fn dress_as<T: Styled + ParentElement>(self, el: T, shape: impl FnOnce(T) -> T) -> T {
        let look = now();
        let mut el = shape(self.on(el));
        let ground = self
            .painted(&look, |painted| painted.ground.is_some())
            .unwrap_or_default();
        if ground {
            let place = if self.part.has_places() {
                self.place
            } else {
                Place::Home
            };
            let backing = Backing::Part(self.part, place, self.touch);
            let corners = el.style().corner_radii.clone();
            if el.style().position.is_none() {
                el = el.relative();
            }
            if let Some(image) = look.image(backing) {
                let mut image = img(ImageSource::Render(image))
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(ObjectFit::Fill);
                image.style().corner_radii = corners;
                el = el.bg(transparent_black()).child(image);
            }
            let (size, sharpness) = (look.nominal(self.part), look.sharpness());
            look.ask(backing, (size.0 * sharpness, size.1 * sharpness));
        }
        el
    }

    /// Paints what the pointer is on. A theme that says nothing about it gets the ground a little nearer to the text.
    pub fn hover(self, mut style: StyleRefinement) -> StyleRefinement {
        let (words, ground) = self.painted(&now(), |painted| painted.hover).unwrap_or_default();
        if let Some(words) = words {
            style = style.text_color(words);
        }
        if let Some(ground) = ground {
            style = style.bg(ground);
        }
        style
    }

    /// Gives an element only the corners of this part, like a picture that fills it.
    pub fn round<T: Styled>(self, mut el: T) -> T {
        self.painted(&now(), |painted| {
            el.style().corner_radii.refine(&painted.style.corner_radii);
        });
        el
    }

    /// The text in upper or lower case, if the theme wants it.
    pub fn words(self, text: impl Into<SharedString>) -> SharedString {
        let text = text.into();
        match self.painted(&now(), |painted| painted.case).flatten() {
            Some(TextTransform::Uppercase) => text.to_uppercase().into(),
            Some(TextTransform::Lowercase) => text.to_lowercase().into(),
            Some(TextTransform::Capitalize) => capitalized(&text).into(),
            _ => text,
        }
    }

    /// Whether the theme does not show this part at all.
    pub fn is_hidden(self) -> bool {
        self.painted(&now(), |painted| painted.is_hidden).unwrap_or_default()
    }

    /// Whether the theme puts its text in the middle.
    pub fn is_centered(self) -> bool {
        let align = self.painted(&now(), |painted| painted.style.text.text_align).flatten();
        align == Some(gpui_kit::TextAlign::Center)
    }

    /// Whether the theme gives it a ground or a border.
    pub fn is_boxed(self) -> bool {
        self.painted(&now(), |painted| painted.is_boxed).unwrap_or_default()
    }

    /// Whether somebody sees the box that a theme gives it on this ground. Some have the color of the page.
    pub fn is_seen(self, below: Hsla) -> bool {
        let border = self.painted(&now(), |painted| painted.style.border_widths.bottom.is_some());
        self.is_boxed() && (border.unwrap_or_default() || contrast(self.over(below), below) > 1.03)
    }

    /// The color of its text, or the one of the app without a theme.
    pub fn ink(self, own: u32) -> Hsla {
        let ink = self.painted(&now(), |painted| painted.style.text.color).flatten();
        ink.unwrap_or_else(|| rgb(own).into())
    }

    /// What this part makes of the color below it. A part without a ground lets it through.
    pub fn over(self, below: Hsla) -> Hsla {
        let ground = self.painted(&now(), |painted| painted.middle).flatten();
        ground.map_or(below, |ground| below.blend(ground))
    }

    /// The color of its ground, or the one of the app without a theme.
    pub fn ground(self, own: u32) -> Hsla {
        let ground = self.painted(&now(), |painted| painted.middle).flatten();
        ground.unwrap_or_else(|| rgb(own).into())
    }

    /// What the theme makes of its ground, if it has one that can be seen.
    pub fn told(self) -> Option<Hsla> {
        let middle = self.painted(&now(), |painted| painted.middle).flatten();
        middle.filter(|color| color.a > 0.)
    }

    /// The picture of its ground, for a part that is painted without an element, once it is drawn.
    pub fn picture(self) -> Option<Arc<RenderImage>> {
        let look = now();
        let has_picture = self
            .painted(&look, |painted| painted.ground.is_some())
            .unwrap_or_default();
        let place = if self.part.has_places() {
            self.place
        } else {
            Place::Home
        };
        let backing = Backing::Part(self.part, place, self.touch);
        if !has_picture {
            return None;
        }
        look.ask(backing, look.nominal(self.part));
        look.image(backing)
    }

    /// Whether the theme rounds the corners so far that a square becomes a circle.
    pub fn is_circle(self) -> bool {
        self.painted(&now(), |painted| painted.is_circle).unwrap_or_default()
    }

    /// The color that the theme gives to the edge of this part when it is selected: of its border, or of a shadow that
    /// is as sharp as one.
    pub fn edge(self) -> Option<Hsla> {
        let look = now();
        let computed = look.computed.as_ref()?;
        let [rest, selected] = [Touch::None, Touch::Selected].map(|touch| computed.paint(self.place, self.part, touch));
        let border = selected
            .border
            .as_ref()
            .filter(|border| Some(*border) != rest.border.as_ref());
        let border = border
            .filter(|border| border.width.bottom > 0.)
            .map(|border| border.color.bottom);
        let shadows = selected
            .shadow
            .iter()
            .filter(|shadow| Some(*shadow) != rest.shadow.as_ref())
            .flatten();
        let sharp = shadows
            .filter(|shadow| shadow.blur == 0. && shadow.spread > 0.)
            .map(|shadow| shadow.color);
        border
            .or(sharp.into_iter().next())
            .filter(|color| color.a > 0.5)
            .map(hsla)
    }
}

fn capitalized(text: &str) -> String {
    let mut is_start = true;
    let letters = text.chars().flat_map(|letter| {
        let is_first = std::mem::replace(&mut is_start, letter.is_whitespace());
        let upper = (is_first && letter.is_lowercase()).then(|| letter.to_uppercase());
        let own = upper.is_none().then_some(letter);
        upper.into_iter().flatten().chain(own)
    });
    letters.collect()
}

impl Look {
    /// The look of a theme. `fonts` has the name that gpui knows a font by.
    pub fn of(
        computed: Computed,
        env: css::Env,
        scale: f32,
        fonts: &dyn Fn(&str) -> Option<SharedString>,
        pictures: HashMap<Arc<str>, Picture>,
    ) -> Self {
        let paints = computed.paints.iter().map(|(&key, paint)| {
            let (place, part, touch) = key;
            let hover = if touch == Touch::None {
                hover(&computed, place, part, &env)
            } else {
                (None, None)
            };
            let painted = Painted {
                hover,
                ..painted(paint, scale, fonts)
            };
            (key, painted)
        });
        let painted = paints.collect();
        let behind = computed.pages.iter().map(|(&place, plates)| {
            let same = |other: &Place| computed.pages.get(other) == Some(plates);
            let only = match plates.as_slice() {
                [plate] if *plate == Plate::solid(plate.ground.color) => Some(plate.ground.color),
                _ => None,
            };
            let only = only.map(|color| color::over(color, hex(0x101010ff)));
            let behind = Behind {
                first: Place::PAGES.into_iter().find(same).unwrap_or(place),
                color: only.or_else(|| computed.page_color(place, &env)).map(hsla),
                detail: ground::detail(plates),
                is_plain: only.is_some(),
            };
            (place, behind)
        });
        let behind = behind.collect();
        let paper = computed.paper.as_deref().cloned();
        let paper = paper.map(|paper| Rc::new(Self::of(paper, env, scale, fonts, HashMap::new())));
        Self {
            computed: Some(computed),
            painted,
            behind,
            env,
            scale,
            pictures,
            backings: Default::default(),
            shows_sign_in: Cell::new(now().shows_sign_in.get()),
            paper,
        }
    }

    /// What the theme says, for the same window.
    pub fn computed(&self) -> Option<&Computed> {
        self.computed.as_ref()
    }

    /// How many pixels a pixel of the web page has.
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// The same for a page of another size. What the theme says has to be made for it already.
    pub fn at_scale(self, scale: f32) -> Self {
        Self { scale, ..self }
    }

    /// Whether this is the app without a theme. The user can have an accent then.
    pub fn is_plain(&self) -> bool {
        self.computed.as_ref().is_none_or(|computed| computed.is_plain)
    }

    /// Whether its menus do not go with the page.
    pub fn has_paper(&self) -> bool {
        self.paper.is_some()
    }

    pub fn palette(&self) -> Palette {
        self.computed
            .as_ref()
            .map(|computed| computed.palette)
            .unwrap_or_default()
    }

    /// The pictures that the theme wants from the Internet.
    pub fn links(&self) -> Vec<Arc<str>> {
        let Some(computed) = &self.computed else {
            return Vec::new();
        };
        let pages = computed
            .pages
            .iter()
            .filter(|(place, _)| **place != Place::SignIn || self.shows_sign_in.get());
        let plates = pages.flat_map(|(_, plates)| plates).map(|plate| &plate.ground);
        let parts = self.painted.values().filter_map(|painted| painted.ground.as_ref());
        let mut links: Vec<_> = plates.chain(parts).flat_map(Ground::links).cloned().collect();
        links.sort();
        links.dedup();
        links
    }

    /// The space at the side of a card and below it, if the theme sets it for this page.
    pub fn space(&self, place: Place) -> Option<(f32, f32)> {
        self.computed.as_ref()?.spaces.get(&place).copied()
    }

    /// Paints everything behind a page: the element that fills it gets the color, or a picture of the window's size.
    pub fn page<T: Styled + ParentElement>(&self, place: Place, el: T) -> T {
        let Some(behind) = self.behind.get(&place) else {
            return el;
        };
        if place == Place::SignIn && !self.shows_sign_in.replace(true) {
            self.backings.borrow_mut().has_new_links = true;
        }
        let el = match behind.color {
            Some(color) => el.bg(color),
            None => el,
        };
        if behind.is_plain {
            return el;
        }
        let backing = Backing::Page(behind.first);
        // The graphics chip of a TV with 4K has little memory, and nobody sees the difference from the couch.
        let most = 1920. / (self.env.width * self.scale * self.density());
        let detail = if super::is_tv() {
            behind.detail.min(most)
        } else {
            behind.detail.min(self.sharpness())
        };
        self.ask(backing, (self.env.width * detail, self.env.height * detail));
        let Some(image) = self.image(backing) else { return el };
        // A small picture that is stretched mixes its outer half pixel with its neighbors in the graphics memory.
        let pixels = image.size(0).width.0 as f32 / self.density();
        let stretch = self.env.width * self.scale / pixels.max(1.);
        let beyond = if stretch > 1.01 { px(-0.5 * stretch) } else { px(0.) };
        let image = img(ImageSource::Render(image)).size_full().object_fit(ObjectFit::Fill);
        el.child(div().absolute().inset(beyond).child(image))
    }

    /// The color of a page at a height of the window, from 0 to 1, or the one of the app without a theme. A picture that
    /// ends there goes over into it.
    pub fn page_at(&self, place: Place, height: f32, own: u32) -> Hsla {
        let plates = self.computed.as_ref().and_then(|computed| computed.pages.get(&place));
        let Some(plates) = plates else { return page(own) };
        let (width, whole) = (self.env.width, self.env.height);
        let below = hex(0x101010ff);
        hsla(ground::at(plates, width * 0.5, whole * height, width, whole, below))
    }

    /// Whether a page has the same color everywhere.
    pub fn is_even(&self, place: Place) -> bool {
        let plates = self.computed.as_ref().and_then(|computed| computed.pages.get(&place));
        plates.is_none_or(|plates| plates.iter().all(|plate| *plate == Plate::solid(plate.ground.color)))
    }

    /// How far a theme keeps the header away from the sides and the top of the window.
    pub fn header_gap(&self) -> (f32, f32) {
        self.computed
            .as_ref()
            .map(|computed| computed.header_gap)
            .unwrap_or_default()
    }

    /// The size for which the ground of a part is drawn, in pixels of the web page. It is stretched to the size it has.
    fn nominal(&self, part: Part) -> (f32, f32) {
        match part {
            Part::Header => (self.env.width, 64.),
            Part::Bar => (self.env.width, 80.),
            Part::Drawer => (260., self.env.height),
            Part::Dialog => (640., 640.),
            Part::Menu => (240., 360.),
            Part::CardImage | Part::CardSign | Part::PersonImage => (180., 270.),
            Part::LibraryImage => (320., 180.),
            Part::Ribbon => (self.env.width, 130.),
            Part::Groups | Part::Group | Part::TracksBox | Part::CardBox => (400., 80.),
            _ => (120., 40.),
        }
    }

    fn image(&self, backing: Backing) -> Option<Arc<RenderImage>> {
        self.backings
            .borrow()
            .done
            .get(&backing)
            .map(|(_, image)| image.clone())
    }

    fn ask(&self, backing: Backing, size: (f32, f32)) {
        let pixels = |side: f32| DevicePixels((side * self.scale * self.density()).round().max(1.) as i32);
        let wanted = Size {
            width: pixels(size.0),
            height: pixels(size.1),
        };
        let mut backings = self.backings.borrow_mut();
        if !backings.has(backing, wanted) && !backings.failed.contains(&backing) {
            backings.asked.insert(backing, wanted);
        }
    }

    /// The share of the pixels of the screen that a ground gets. A phone has three or four for each pixel of the web page
    /// and little memory. Half of them are still more than a usual desktop has.
    fn sharpness(&self) -> f32 {
        let fine = self.scale * self.density();
        if crate::phone::is_phone() {
            (1.5 / fine).min(1.)
        } else {
            1.
        }
    }

    fn density(&self) -> f32 {
        DENSITY.with(|density| density.get())
    }

    /// What was asked for since the last time and is not drawn yet, without what is being drawn at the moment.
    pub fn wanted(&self, is_drawing: impl Fn(Backing) -> bool) -> Vec<Wanted> {
        let asked = std::mem::take(&mut self.backings.borrow_mut().asked);
        let asked = asked.into_iter().filter(|(backing, _)| !is_drawing(*backing));
        let wanted = asked.filter_map(|(backing, size)| {
            let computed = self.computed.as_ref()?;
            let link = |link: &str| self.pictures.get(link).cloned();
            let svg = match backing {
                Backing::Page(place) => {
                    ground::svg(computed.pages.get(&place)?, self.env.width, self.env.height, &link)
                }
                Backing::Part(part, place, touch) => {
                    let ground = self.painted.get(&(place, part, touch))?.ground.clone()?;
                    let (width, height) = self.nominal(part);
                    let plate = Plate {
                        ground,
                        ..Plate::solid(css::Rgba::TRANSPARENT)
                    };
                    ground::svg(&[plate], width, height, &link)
                }
            };
            let is_new = !self.backings.borrow().done.contains_key(&backing);
            Some(Wanted {
                backing,
                svg,
                size,
                is_new,
            })
        });
        wanted.collect()
    }

    /// How often one of its grounds was drawn. A part of a page that is not drawn in every frame has to be drawn again
    /// then.
    pub fn drawn(&self) -> usize {
        self.backings.borrow().count
    }

    /// Whether something was asked for that nobody draws yet.
    pub fn has_asked(&self) -> bool {
        !self.backings.borrow().asked.is_empty()
    }

    /// Takes a ground that is drawn, and gives back the one before it.
    pub fn done(
        &self,
        backing: Backing,
        size: Size<DevicePixels>,
        image: Arc<RenderImage>,
    ) -> Option<Arc<RenderImage>> {
        let mut backings = self.backings.borrow_mut();
        backings.count += 1;
        let before = backings.done.insert(backing, (size, image));
        before.map(|(_, image)| image)
    }

    /// The pictures to load, if a page has come that needs more of them.
    pub fn new_links(&self) -> Option<Vec<Arc<str>>> {
        std::mem::take(&mut self.backings.borrow_mut().has_new_links).then(|| self.links())
    }

    /// Whether this ground is drawn in this size.
    pub fn has(&self, backing: Backing, size: Size<DevicePixels>) -> bool {
        self.backings.borrow().has(backing, size)
    }

    /// Does not ask for this ground again.
    pub fn give_up(&self, backing: Backing) {
        self.backings.borrow_mut().failed.insert(backing);
    }

    /// Shows the pictures of the look before until the own ones are drawn, if it is the same theme.
    pub fn keep_images(&self, old: &Self) {
        let is_same = |place: &Place| {
            let pages = |look: &Self| {
                look.computed
                    .as_ref()
                    .and_then(|computed| computed.pages.get(place).cloned())
            };
            pages(self) == pages(old)
        };
        if self.is_plain() || !Place::PAGES.iter().all(is_same) {
            return;
        }
        // A part of the page can have another ground now.
        let ground = |look: &Self, backing: &Backing| match *backing {
            Backing::Page(_) => None,
            Backing::Part(part, place, touch) => look.painted.get(&(place, part, touch))?.ground.clone(),
        };
        let done = std::mem::take(&mut old.backings.borrow_mut().done);
        let is_kept = |(backing, _): &(Backing, _)| ground(self, backing) == ground(old, backing);
        let (mut done, gone): (HashMap<_, _>, HashMap<_, _>) = done.into_iter().partition(is_kept);
        old.backings.borrow_mut().done = gone;
        // With a picture that has come in the meantime they have to be drawn again.
        if self.pictures != old.pictures {
            done.values_mut().for_each(|(size, _)| *size = Size::default());
        }
        self.backings.borrow_mut().done = done;
    }

    /// All pictures of a look that is not used any more.
    pub fn images(&self) -> Vec<Arc<RenderImage>> {
        let done = std::mem::take(&mut self.backings.borrow_mut().done);
        done.into_values().map(|(_, image)| image).collect()
    }
}

thread_local! {
    /// How many pixels of the screen a pixel of gpui has.
    static DENSITY: Cell<f32> = const { Cell::new(1.) };
}

pub fn set_density(density: f32) {
    DENSITY.set(density);
}

/// The closest place where a pixel of the screen starts. Two parts of a page that end there have no seam between them.
pub fn on_pixel(at: Pixels) -> Pixels {
    let density = DENSITY.get();
    px((f32::from(at) * density).round() / density)
}

/// The colors of the fields, switches, menus and lists that come from the library, on top of its own ones.
pub fn component_colors(mut colors: ThemeColor) -> ThemeColor {
    let look = now();
    let Some(computed) = look.computed.as_ref().filter(|_| !look.is_plain()) else {
        return colors;
    };
    let palette = &computed.palette;
    let white = css::Rgba::new(1., 1., 1., 1.);
    let words = palette.ink.unwrap_or(white);
    let shade = |color: css::Rgba, share: f32| hsla(color::mix(color, words, share));
    if let Some(ink) = palette.ink.map(hsla) {
        colors.foreground = ink;
        colors.caret = ink;
        colors.group_box_foreground = ink;
        colors.tab_active_foreground = ink;
        colors.accent_foreground = ink;
        colors.sidebar_foreground = ink;
        colors.scrollbar_thumb = ink.opacity(0.35);
        colors.scrollbar_thumb_hover = ink.opacity(0.6);
    }
    if let Some(dim) = palette.dim.map(hsla) {
        colors.muted_foreground = dim;
        colors.tab_foreground = dim;
    }
    if let Some(panel) = palette.panel {
        let menu = |part: Part| part.at(Place::Home).ground(0);
        colors.popover = if Part::Menu.at(Place::Home).is_boxed() {
            menu(Part::Menu).opacity(1.)
        } else {
            hsla(panel)
        };
        colors.popover_foreground = hsla(words);
        colors.accent = shade(panel, 0.12);
        colors.muted = shade(panel, 0.08);
        colors.list_hover = shade(panel, 0.08);
        colors.list_active = shade(panel, 0.14);
        colors.skeleton = shade(panel, 0.12);
        colors.sidebar = hsla(panel);
    }
    if let Some(raise) = palette.raise {
        let ink = hsla(color::readable(words, raise));
        for (ground, hover, active, text) in [
            (
                &mut colors.secondary,
                &mut colors.secondary_hover,
                &mut colors.secondary_active,
                &mut colors.secondary_foreground,
            ),
            (
                &mut colors.button,
                &mut colors.button_hover,
                &mut colors.button_active,
                &mut colors.button_foreground,
            ),
            (
                &mut colors.button_secondary,
                &mut colors.button_secondary_hover,
                &mut colors.button_secondary_active,
                &mut colors.button_secondary_foreground,
            ),
        ] {
            (*ground, *hover, *active, *text) = (hsla(raise), shade(raise, 0.1), shade(raise, 0.16), ink);
        }
        colors.switch = shade(raise, 0.25);
    }
    if let Some(line) = palette.line.map(hsla) {
        colors.border = line;
        colors.input = line;
        colors.table_row_border = line;
    }
    if let Some((accent, on_accent)) = palette.accent.zip(palette.on_accent) {
        let more = |share: f32| hsla(color::mix(accent, on_accent, share));
        let (ground, ink) = (hsla(accent), hsla(on_accent));
        for (color, hover, active, text) in [
            (
                &mut colors.primary,
                &mut colors.primary_hover,
                &mut colors.primary_active,
                &mut colors.primary_foreground,
            ),
            (
                &mut colors.button_primary,
                &mut colors.button_primary_hover,
                &mut colors.button_primary_active,
                &mut colors.button_primary_foreground,
            ),
        ] {
            (*color, *hover, *active, *text) = (ground, more(0.1), more(0.2), ink);
        }
        colors.ring = ground;
        colors.slider_bar = ground;
        colors.slider_thumb = ground;
        colors.progress_bar = ground;
        colors.selection = ground.opacity(0.4);
        colors.list_active_border = ground;
        colors.drag_border = ground;
    }
    if let Some(link) = palette.accent_ink.map(hsla) {
        (colors.link, colors.link_hover, colors.link_active) = (link, link.opacity(0.85), link);
    }
    // The menus of the library take the first color for their lines, and so do the words next to its boxes: `check_box`.
    if let Some(Palette {
        page: Some(page),
        ink: Some(ink),
        ..
    }) = look.paper.as_ref().map(|paper| paper.palette())
    {
        colors.foreground = hsla(ink);
        colors.popover = hsla(page);
        colors.popover_foreground = hsla(ink);
        colors.accent = hsla(color::mix(page, ink, 0.12));
        colors.accent_foreground = hsla(ink);
    }
    colors
}

/// The words and the ground of a part with the pointer on it. A theme that says nothing about it gets the ground a little
/// nearer to the text.
fn hover(computed: &Computed, place: Place, part: Part, env: &css::Env) -> (Option<Hsla>, Option<Hsla>) {
    let (rest, hover) = (
        computed.paint(place, part, Touch::None),
        computed.paint(place, part, Touch::Hover),
    );
    let told = hover
        .ground
        .as_ref()
        .filter(|ground| Some(*ground) != rest.ground.as_ref());
    let below = computed.below(place, part, env);
    let mut words = None;
    if told.is_some() || (hover.ink.is_some() && hover.ink != rest.ink) {
        let page = computed.palette.page.unwrap_or(hex(0x101010ff));
        let below = told.map(|ground| ground.middle(100., 40., page)).or(below);
        let ink = hover.ink.unwrap_or(computed.ink(place, part));
        words = Some(hsla(below.map_or(ink, |below| color::readable(ink, below))));
    }
    let ground = match told {
        Some(ground) => Some(ground.middle(100., 40., css::Rgba::TRANSPARENT)),
        None => below.map(|below| color::mix(below, computed.ink(place, part), 0.1)),
    };
    (words, ground.map(hsla))
}

/// Turns what a theme says into a style of gpui.
fn painted(paint: &Paint, scale: f32, fonts: &dyn Fn(&str) -> Option<SharedString>) -> Painted {
    let scaled = |n: f32| px(n * scale);
    let mut el = StyleRefinement::default();
    let mut picture = None;
    if let Some(ink) = paint.ink {
        el = el.text_color(hsla(ink));
    }
    if let Some(ground) = &paint.ground {
        if let Some((angle, [from, to])) = ground.plain_gradient() {
            el = el.bg(linear_gradient(
                angle,
                linear_color_stop(hsla(from.1), from.0.clamp(0., 1.)),
                linear_color_stop(hsla(to.1), to.0.clamp(0., 1.)),
            ));
        } else {
            el = el.bg(hsla(ground.middle(100., 40., css::Rgba::TRANSPARENT)));
            picture = (!ground.layers.is_empty()).then(|| ground.clone());
        }
    }
    if let Some(border) = &paint.border {
        let (width, color) = (border.width, border.color);
        // On a small page a line would be thinner than a pixel.
        let thin = |width: f32| if width > 0. { scaled(width).max(px(0.6)) } else { px(0.) };
        el = el
            .border_t(thin(width.top))
            .border_r(thin(width.right))
            .border_b(thin(width.bottom))
            .border_l(thin(width.left));
        let sides = [
            (width.bottom, color.bottom),
            (width.top, color.top),
            (width.left, color.left),
            (width.right, color.right),
        ];
        // gpui has one color for all of them.
        if let Some((_, color)) = sides.into_iter().find(|(width, _)| *width > 0.) {
            el = el.border_color(hsla(color));
        }
    }
    if let Some(corners) = paint.corners {
        let corner = |length: css::Length| match length {
            css::Length::Percent(share) if share >= 50. => px(9999.),
            length => scaled(length.resolve(60.).unwrap_or_default()),
        };
        el = el
            .rounded_tl(corner(corners.top_left))
            .rounded_tr(corner(corners.top_right))
            .rounded_bl(corner(corners.bottom_left))
            .rounded_br(corner(corners.bottom_right));
    }
    if let Some(shadows) = &paint.shadow {
        // gpui draws every one of them in every frame.
        let shadows = shadows.iter().take(16).map(|shadow| BoxShadow {
            offset: point(scaled(shadow.x), scaled(shadow.y)),
            blur_radius: scaled(shadow.blur),
            spread_radius: scaled(shadow.spread),
            color: hsla(shadow.color),
            inset: shadow.inset,
        });
        el.box_shadow = Some(shadows.collect());
    }
    if let Some(blur) = paint.blur.as_ref().filter(|blur| !blur.is_empty()) {
        el = el.backdrop_filter(super::styles::backdrop(blur, scale));
    }
    if let Some(font) = paint
        .font
        .as_ref()
        .and_then(|list| list.iter().find_map(|name| fonts(name)))
    {
        el = el.font_family(font);
    }
    if let Some(weight) = paint.weight {
        el = el.font_weight(FontWeight(weight));
    }
    if let Some(is_italic) = paint.is_italic {
        el.text.font_style = Some(if is_italic {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        });
    }
    el = match paint.align {
        Some(TextAlign::Center) => el.text_center(),
        Some(TextAlign::Right) => el.text_right(),
        Some(_) => el.text_left(),
        None => el,
    };
    if let Some(opacity) = paint.opacity.filter(|opacity| *opacity > 0.) {
        el = el.opacity(opacity);
    }
    Painted {
        style: el,
        ground: picture,
        case: paint.case,
        is_hidden: paint.is_hidden,
        is_circle: paint
            .corners
            .is_some_and(|corners| matches!(corners.top_left, css::Length::Percent(share) if share >= 50.)),
        is_boxed: paint.ground.as_ref().is_some_and(|ground| !ground.is_clear())
            || paint
                .border
                .as_ref()
                .is_some_and(|border| border.width.top + border.width.bottom > 0.),
        middle: paint
            .ground
            .as_ref()
            .map(|ground| hsla(ground.middle(100., 40., css::Rgba::TRANSPARENT))),
        hover: (None, None),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Arc, Backing, Computed, DevicePixels, Form, HashMap, Look, Own, Part, Place, RenderImage, Size, Touch, css,
        svg_size, web_sheet,
    };

    fn look(css: &str) -> Look {
        let theme = css::Sheet {
            css,
            ..Default::default()
        };
        let engine = css::Engine::compile(&[web_sheet(), theme]);
        let env = css::Env::default();
        let computed = Computed::new(&engine, &env, Form::Desktop, Own::default());
        Look::of(computed, env, 1., &|_| None, HashMap::new())
    }

    #[test]
    fn a_drawing_has_a_size_whatever_it_says() {
        let size = |head: &str| svg_size(format!("<svg{head}/></svg>").as_bytes());
        assert_eq!(size(" width=\"40px\" height='20'"), (40., 20.));
        assert_eq!(size(" viewBox=\"0 0 60 30\" height=\"10\""), (20., 10.));
        for broken in [
            " width=",
            " width=\u{201d}40\u{201d}",
            " height=40",
            " viewBox=",
            " width=\"",
        ] {
            assert_eq!(size(broken), (300., 150.), "{broken}");
        }
        assert_eq!(svg_size(b"<svg width=>"), (300., 150.));
    }

    #[test]
    fn a_part_with_another_ground_is_drawn_again() {
        let header = |colors: &str| {
            look(&format!(
                ".skinHeader {{ background: linear-gradient(90deg, {colors}) }}"
            ))
        };
        let backing = Backing::Part(Part::Header, Place::Home, Touch::None);
        let size = Size {
            width: DevicePixels(10),
            height: DevicePixels(10),
        };
        let red = "#ff0000, #00ff00, #0000ff";
        let kept = |colors: &str| {
            let (old, new) = (header(red), header(colors));
            old.done(backing, size, Arc::new(RenderImage::new(Vec::new())));
            new.keep_images(&old);
            // The one that is not needed any more goes back, so that its memory can be freed.
            assert_eq!(new.has(backing, size), old.images().is_empty());
            new.has(backing, size)
        };
        assert!(kept(red));
        assert!(!kept("#00ffff, #ff00ff, #ffff00"));
    }

    #[test]
    fn what_is_being_drawn_is_not_written_again() {
        let look = look(".skinHeader { background: linear-gradient(90deg, #ff0000, #00ff00, #0000ff) }");
        let backing = Backing::Part(Part::Header, Place::Home, Touch::None);
        let ask = || look.ask(backing, (100., 64.));
        ask();
        assert_eq!(look.wanted(|other| other == backing).len(), 0);
        ask();
        assert_eq!(look.wanted(|_| false).len(), 1);
    }
}
