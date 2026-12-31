//! What the pages and the sheets of a phone are made of: colors, buttons, and the lines of a list.

use super::{Screen, is_phone};
use crate::{
    Desktop,
    look::{self, Part, Place, Spot},
};
use gpui_kit::{
    assets::IconName,
    component::{Icon, input::Input},
    prelude::*,
    *,
};
use std::rc::Rc;

/// A button that does what it says.
pub(super) const FILL: u32 = 0x007da9;
/// A button after which something is gone.
pub(super) const DANGER: u32 = 0xb3303c;

/// The colors of a page.
#[derive(Clone, Copy)]
pub(super) struct Look {
    pub(super) ink: Hsla,
    pub(super) paper: Hsla,
    pub(super) accent: Hsla,
    /// Words and signs on the accent.
    pub(super) on_accent: Hsla,
}

/// How far a sign or the ground of something that is on has to stand out from what is beside it.
const SEEN: f32 = 3.;

impl Look {
    /// The colors on a page itself.
    pub(super) fn page(place: Place) -> Self {
        let paper = look::now().page_at(place, 0.5, 0x101010);
        Self {
            ink: look::legible(look::ink(0xf6f6f6), paper),
            paper,
            accent: look::accent(super::player::ACCENT).alpha(1.),
            on_accent: look::on_accent(0xffffff),
        }
    }

    pub(super) fn is_light(&self) -> bool {
        self.paper.l > 0.6
    }

    /// The color of the words that matter less.
    pub(super) fn low(&self) -> Hsla {
        if look::now().is_plain() {
            return self.ink.opacity(0.6);
        }
        look::legible(look::dim(0xa9a9a9), self.paper)
    }

    /// The color of words that are a little weaker than others.
    pub(super) fn soft(&self, share: f32) -> Hsla {
        look::legible(self.ink.opacity(share), self.paper)
    }

    /// The color of words that wait for their turn. They can be weaker than others, but not vanish on a light page.
    pub(super) fn weak(&self, share: f32) -> Hsla {
        if look::now().is_plain() {
            return self.ink.opacity(share);
        }
        let mut shares = (0..=20).map(|step| share + (1. - share) * step as f32 / 20.);
        let is_seen = |share: &f32| look::contrast(self.ink.opacity(*share), self.paper) >= SEEN;
        self.ink.opacity(shares.find(is_seen).unwrap_or(1.))
    }

    /// Makes words weaker that have the color of what they stand in.
    pub(super) fn weaken<T: Styled>(&self, words: T, share: f32) -> T {
        if look::now().is_plain() {
            words.opacity(share)
        } else {
            words.text_color(self.low())
        }
    }

    /// The same colors on a part of a theme that has its own ground, with the color of the words that `ink` has there.
    pub(super) fn on(&self, ground: Part, ink: Part) -> Self {
        let place = Place::Home;
        if look::now().is_plain() {
            return *self;
        }
        Self {
            ink: ink.at(place).ink(0xf6f6f6),
            paper: ground.at(place).over(self.paper),
            ..*self
        }
    }

    /// The ground of what is chosen among others, and the words on it.
    pub(super) fn chosen(&self) -> [Hsla; 2] {
        let has_accent = look::now().palette().accent.is_some();
        if has_accent && look::contrast(self.accent, self.paper) >= SEEN {
            [self.accent, self.on_accent]
        } else {
            [self.ink, self.paper.alpha(1.)]
        }
    }

    /// The ground of a switch or a box that is on, and the sign on it.
    pub(super) fn switched(&self) -> [Hsla; 2] {
        let has_accent = look::now().palette().accent.is_some();
        if !has_accent && look::contrast(self.accent, self.paper) >= SEEN {
            return [self.accent, white()];
        }
        let part = Part::CheckOn.at(Place::Home);
        let ground = part.over(self.paper);
        if look::contrast(ground, self.paper) >= SEEN {
            return [ground, look::legible(part.ink(0xffffff), ground)];
        }
        self.chosen()
    }

    /// The color for what has gone wrong.
    pub(super) fn error(&self) -> Hsla {
        let color = if self.is_light() { 0xb00020 } else { 0xffaaaa };
        look::legible(look::signal(color), self.paper)
    }

    pub(super) fn rule(&self) -> Hsla {
        self.ink.opacity(0.1)
    }

    /// The color for the sign of the place that is open. Without a color of its own the accent would not stand out.
    pub(super) fn sign(&self) -> Hsla {
        if !look::now().is_plain() {
            return self.bright();
        }
        if self.accent.s < 0.15 { self.ink } else { self.accent }
    }

    /// The color of words that lead somewhere.
    pub(super) fn link(&self) -> Hsla {
        if self.is_light() || !look::now().is_plain() {
            return self.bright();
        }
        Hsla {
            l: self.accent.l.max(0.73),
            s: self.accent.s * 0.85,
            ..self.accent
        }
    }

    /// The color for the words and signs of what is on. The accent can be too close to the page.
    pub(super) fn bright(&self) -> Hsla {
        if !look::now().is_plain() {
            return look::legible(look::accent_ink(super::player::ACCENT), self.paper);
        }
        if self.is_light() {
            Hsla {
                l: self.accent.l.min(0.42),
                ..self.accent
            }
        } else {
            Hsla {
                l: self.accent.l.max(0.62),
                s: self.accent.s * 0.85,
                ..self.accent
            }
        }
    }
}

pub(super) type Run = dyn Fn(&mut Desktop, &mut Window, &mut Context<Desktop>);

/// What stands at the right end of a line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum End {
    Nothing,
    /// It is the one that is on.
    Check,
    /// It opens something else.
    Arrow,
}

/// A line of a page or of a sheet that does something.
pub(super) struct Entry {
    pub(super) icon: IconName,
    pub(super) name: SharedString,
    /// A smaller line below the name.
    pub(super) second: SharedString,
    /// The smaller line can go on in a second one.
    pub(super) wraps: bool,
    pub(super) end: End,
    pub(super) run: Rc<Run>,
}

impl Entry {
    pub(super) fn new(
        icon: IconName,
        name: impl Into<SharedString>,
        run: impl Fn(&mut Desktop, &mut Window, &mut Context<Desktop>) + 'static,
    ) -> Self {
        Self {
            icon,
            name: name.into(),
            second: SharedString::default(),
            wraps: false,
            end: End::Nothing,
            run: Rc::new(run),
        }
    }

    pub(super) fn second(mut self, second: impl Into<SharedString>) -> Self {
        self.second = second.into();
        self
    }

    pub(super) fn wraps(mut self) -> Self {
        self.wraps = true;
        self
    }

    pub(super) fn end(mut self, end: End) -> Self {
        self.end = end;
        self
    }
}

/// The size of the words in a wide button, in dp.
pub(super) const WORDS: f32 = 15.;

/// How a button with words looks.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Kind {
    Plain,
    Main,
    /// Plays the title of the page.
    Play,
    Danger,
}

/// What the words lie on.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Under {
    #[default]
    Page,
    Sheet,
    Song,
}

/// What a theme paints behind a part, for an element that lies over the page. It comes before the other children, on top
/// of the ground that the element has without a theme.
pub(super) fn skin(part: Part) -> Option<Div> {
    skin_at(part.at(Place::Home))
}

/// The same for a part that has another look on another page.
pub(super) fn skin_at(spot: Spot) -> Option<Div> {
    skin_as(spot, |skin| skin)
}

/// The same for a bar from one side of the screen to the other.
pub(super) fn flat_skin(part: Part) -> Option<Div> {
    skin_as(part.at(Place::Home), |skin| {
        let mut skin = skin.border_0().rounded_none();
        skin.style().box_shadow = None;
        skin
    })
}

/// The same with other corners or borders than the theme has there.
pub(super) fn skin_as(spot: Spot, shape: impl FnOnce(Div) -> Div) -> Option<Div> {
    let paint = || {
        spot.dress_as(div().absolute().inset_0(), |mut skin| {
            // What is behind it is the page itself.
            skin.style().backdrop_filter = None;
            shape(skin)
        })
    };
    (!look::now().is_plain()).then(paint)
}

/// Paints a button with words. A theme can give it no ground and count on another one behind it than `paper`.
pub(super) fn press<T: Styled + ParentElement>(part: Part, button: T, paper: Hsla) -> T {
    let button = part.dress(button);
    if look::now().is_plain() {
        return button;
    }
    let spot = part.at(Place::Home);
    button.text_color(look::legible(spot.ink(0xffffff), spot.over(paper)))
}

/// The ground of a field and the color of what stands in it. `share` says how much of the ink the ground has without a
/// theme.
pub(super) fn field_colors(part: Part, share: f32, look: &Look) -> (Hsla, Hsla) {
    let ground = look.ink.opacity(share);
    if look::now().is_plain() {
        return (ground, look.ink);
    }
    let spot = part.at(Place::Home);
    let ground = if spot.is_boxed() {
        spot.over(look.paper)
    } else {
        look.paper.blend(ground)
    };
    (ground, look::legible(spot.ink(0xf6f6f6), ground))
}

/// One of several choices next to each other, with its own colors without a theme. A theme paints it like a tab of the web
/// page, and the one that is on always stands out.
pub(super) fn pill(el: Div, is_on: bool, look: &Look) -> Div {
    if look::now().is_plain() {
        return el;
    }
    let ([ground, words], is_painted) = pill_colors(is_on, look);
    let spot = if is_on { Part::TabOn } else { Part::Tab }.at(Place::Home);
    if is_painted {
        spot.dress(el.bg(transparent_black())).text_color(words)
    } else {
        spot.font(spot.round(el)).bg(ground).text_color(words)
    }
}

/// The ground of such a choice with a theme and the words on it, and whether the theme paints it.
pub(super) fn pill_colors(is_on: bool, look: &Look) -> ([Hsla; 2], bool) {
    let spot = if is_on { Part::TabOn } else { Part::Tab }.at(Place::Home);
    let ground = spot.over(look.paper);
    if spot.is_boxed() && (!is_on || look::contrast(ground, look.paper) >= SEEN) {
        return ([ground, look::legible(spot.ink(0xf6f6f6), ground)], true);
    }
    let own = if is_on {
        look.chosen()
    } else {
        let ground = look.ink.opacity(0.1);
        [ground, look::legible(look.ink, look.paper.blend(ground))]
    };
    (own, false)
}

/// A small card that lies over a video or a picture. Nothing of them comes through.
pub(super) fn card_over(corners: Pixels) -> Div {
    let words = Part::Dialog.at(Place::Home).ink(0xffffff);
    let card = div()
        .relative()
        .rounded(corners)
        .bg(look::page(super::sheet::GROUND))
        .text_color(words);
    let mut card = Part::Dialog.at(Place::Home).round(card);
    let radii = card.style().corner_radii.clone();
    card.children(skin_as(Part::Dialog.at(Place::Home), |mut skin| {
        skin.style().corner_radii = radii;
        skin
    }))
}

/// The color of the words on a sheet.
pub(super) fn sheet_ink() -> Hsla {
    Part::MenuLine.at(Place::Home).ink(0xffffff)
}

/// Words with the font and the color of a part that stand on the page itself, without what the web page has behind them.
pub(super) fn page_words(words: Div, part: Spot, look: &Look) -> Div {
    if look::now().is_plain() {
        return words;
    }
    part.font(words).text_color(page_ink(part, look))
}

/// The color of such words, for a part that every theme gives one.
pub(super) fn page_ink(part: Spot, look: &Look) -> Hsla {
    look::legible(part.ink(0xf6f6f6), look.paper)
}

/// The font of a theme for everything that has none of its own.
pub(super) fn with_font<T: Styled>(el: T) -> T {
    Part::Page.font(el)
}

/// One line of words.
pub(super) fn words(size: Pixels, height: f32) -> Div {
    div().truncate().text_size(size).line_height(size * height)
}

impl Desktop {
    /// The colors of the theme on what is drawn now.
    pub(super) fn phone_look(&self) -> Look {
        self.phone_look_of(self.phone.under.get())
    }

    pub(super) fn phone_look_of(&self, under: Under) -> Look {
        let page = Look::page(self.place());
        match under {
            Under::Sheet => page.on(Part::Menu, Part::MenuLine),
            // The words of the page to sign in can have a panel behind them.
            Under::Page if self.client.is_none() && Part::SignIn.at(Place::Home).is_boxed() => {
                let panel = page.on(Part::SignIn, Part::SignIn);
                let ink = look::legible(panel.ink, panel.paper);
                Look { ink, ..panel }
            }
            Under::Page => page,
            // The words there are white without a theme, on a ground that is never light.
            Under::Song if look::now().is_plain() => Look {
                ink: white(),
                paper: rgb(super::song::GROUND).into(),
                ..page
            },
            Under::Song => page,
        }
    }

    /// Words with the font and the color of a part that stand on the page here, without what the web page has behind them.
    pub(super) fn phone_card_words(&self, words: Div, part: Part, look: &Look) -> Div {
        page_words(words, part.at(self.place()), look)
    }

    /// The color of such words, for a part that every theme gives one.
    pub(super) fn phone_ink_of(&self, part: Part, look: &Look) -> Hsla {
        page_ink(part.at(self.place()), look)
    }

    /// Draws something that does not lie on the page.
    pub(super) fn phone_draw_on<T>(&self, under: Under, draw: impl FnOnce() -> T) -> T {
        let before = self.phone.under.replace(under);
        let drawn = draw();
        self.phone.under.set(before);
        drawn
    }

    /// The part of the background that is behind an element in this place. The page scrolls below the line at the top,
    /// and the background can be a gradient over the whole window.
    pub(super) fn phone_ground(&self, at: Point<Pixels>, screen: &Screen) -> Div {
        let page = look::now()
            .page(self.place(), div().bg(look::page(0x101010)))
            .absolute()
            .left(-at.x)
            .top(-at.y)
            .w(screen.size.width)
            .h(screen.size.height);
        div().absolute().inset_0().overflow_hidden().child(page)
    }

    /// The same for the places, which are a little lighter than a dark page and a little darker than a light one. `part` is
    /// the one that a theme paints there.
    pub(super) fn phone_floor(&self, at: Point<Pixels>, part: Part, look: &Look, screen: &Screen) -> Div {
        let shade = div().absolute().inset_0().bg(look.ink.opacity(0.035));
        self.phone_ground(at, screen).child(shade).children(flat_skin(part))
    }

    pub(super) fn phone_rule(&self, screen: &Screen, color: Hsla) -> Div {
        let side = |side: f32| screen.dp(side);
        div().flex_none().h(px(1.)).mx(side(16.)).my(side(4.)).bg(color)
    }

    /// A line that a finger can press. `height` and `size` of the name are dp.
    pub(super) fn phone_entry(
        &self,
        screen: &Screen,
        id: impl Into<ElementId>,
        entry: Entry,
        [height, size]: [f32; 2],
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let side = |side: f32| screen.dp(side);
        let Entry {
            icon,
            name,
            second,
            wraps,
            end,
            run,
        } = entry;
        let is_on = end == End::Check;
        let look = self.phone_look();
        // The lines of a menu are a little smaller than the ones of a page.
        let is_small = height < 54.;
        let is_strong = size >= 16. || !second.is_empty();
        let label = if second.is_empty() {
            name.clone()
        } else {
            format!("{name}, {second}").into()
        };
        let second = (!second.is_empty()).then(|| {
            let second = words(side(13.), 1.35).font_weight(FontWeight::NORMAL).child(second);
            let second = second.when(wraps, |d| d.whitespace_normal().line_clamp(2));
            second.when(!is_on, |d| look.weaken(d, 0.6))
        });
        let end = match end {
            End::Nothing => None,
            End::Check => Some(div().child(Icon::new(IconName::Check).size(side(20.)))),
            End::Arrow => {
                let arrow = Icon::new(IconName::ChevronRight).size(side(if is_small { 18. } else { 20. }));
                let arrow = div().opacity(0.6).child(arrow);
                Some(arrow.when(is_small, |d| d.mr(side(-6.))))
            }
        };
        div()
            .id(id)
            .role(Role::Button)
            .aria_label(label)
            .flex_none()
            .min_h(side(height))
            .px(side(16.))
            .flex()
            .items_center()
            .gap(side(16.))
            .text_size(side(size))
            .line_height(side(size * 1.35))
            .cursor_pointer()
            .when(is_on, |d| d.text_color(self.phone_bright()))
            .child(
                div()
                    .flex_none()
                    .opacity(0.8)
                    .child(Icon::new(icon).size(side(if is_small { 22. } else { 24. }))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .when(is_strong, |d| d.font_weight(FontWeight::MEDIUM))
                            .child(name),
                    )
                    .children(second),
            )
            .children(end.map(|end| end.flex_none()))
            .on_click(cx.listener(move |app, _, window, cx| {
                run(app, window, cx);
                cx.notify();
            }))
    }

    /// A button with words, 48 dp high.
    pub(super) fn phone_wide_button(
        &self,
        screen: &Screen,
        id: impl Into<ElementId>,
        name: impl Into<SharedString>,
        icon: Option<Icon>,
        kind: Kind,
    ) -> Stateful<Div> {
        let side = |side: f32| screen.dp(side);
        let name = name.into();
        let part = match kind {
            Kind::Plain => Part::Raised,
            Kind::Main | Kind::Danger if self.phone.under.get() == Under::Sheet => Part::DialogSubmit,
            Kind::Main | Kind::Danger => Part::Submit,
            Kind::Play => Part::Play,
        };
        let button = div()
            .id(id)
            .role(Role::Button)
            .aria_label(name.clone())
            .h(side(48.))
            .px(side(20.))
            .rounded(side(24.))
            .flex()
            .items_center()
            .justify_center()
            .gap(side(10.))
            .text_size(side(WORDS))
            .line_height(side(20.))
            .font_weight(FontWeight::SEMIBOLD)
            .cursor_pointer();
        let button = match kind {
            Kind::Plain => press(part, button.bg(white().opacity(0.12)), self.phone_look().paper),
            Kind::Main | Kind::Play => {
                let button = button.bg(look::accent(FILL)).text_color(look::on_accent(0xffffff));
                press(part, button, self.phone_look().paper)
            }
            Kind::Danger => part.on(button).bg(rgb(DANGER)).text_color(white()),
        };
        button
            .children(icon)
            .child(div().min_w_0().truncate().child(part.words(name)))
    }

    /// A field that is as high as a finger needs it. `label` is for a screen reader.
    pub(super) fn phone_input(
        &self,
        screen: &Screen,
        label: impl Into<SharedString>,
        input: &Entity<crate::InputState>,
    ) -> Stateful<Div> {
        let side = |side: f32| screen.dp(side);
        let look = self.phone_sheet_look();
        let field = Input::new(input).appearance(false).aria_label(label);
        let field = field.when(!look::now().is_plain(), |d| d.text_color(look.ink));
        let focus = input.clone();
        div()
            .id("field")
            .h(side(51.))
            .px(side(4.))
            .flex()
            .items_center()
            .rounded(side(10.))
            .border(side(1.5))
            .map(|d| Part::DialogField.at(Place::Home).round(d))
            .border_color(self.phone_bright())
            .bg(look.ink.opacity(0.05))
            .text_size(side(16.))
            .child(div().flex_1().min_w_0().child(field))
            .on_click(move |_, window, cx| focus.read(cx).focus_handle(cx).focus(window, cx))
    }

    /// Whether the page stands in the frame of a phone.
    pub(crate) fn is_on_phone(&self) -> bool {
        is_phone() && self.client.is_some()
    }
}

/// Runs a test with a theme on. Every test has a thread of its own, and so has the look.
#[cfg(test)]
pub(super) fn with_theme<T>(css: &str, run: impl FnOnce() -> T) -> T {
    use jfc_css::{Engine, Env, Sheet};
    let theme = Sheet {
        css,
        ..Default::default()
    };
    let engine = Engine::compile(&[look::web_sheet(), theme]);
    let env = Env {
        width: 360.,
        height: 780.,
        ..Default::default()
    };
    let computed = look::Computed::new(&engine, &env, look::Form::Phone, look::Own::default());
    let look = look::Look::of(computed, env, 1., &|_| None, Default::default());
    look::with(Rc::new(look), run)
}

#[cfg(test)]
mod tests {
    use super::{Look, Part, Place, SEEN, field_colors, pill_colors, sheet_ink, skin, with_theme};
    use crate::look;
    use gpui_kit::{Hsla, Rgba, rgb, white};

    const LIGHT: &str = "html, body, .backgroundContainer { background: #eff1f5; color: #4c4f69 }
        .actionSheet, .dialog { background: #ffffff; color: #4c4f69 }
        .skinHeader { background: #dce0e8 }
        .btnPlay, .button-submit, .itemProgressBarForeground { background: #8839ef !important; color: #ffffff }";
    /// Everything has almost the same color.
    const GRAY: &str = "* { color: #777777 !important; background: #808080 !important }";

    fn readable(words: Hsla, ground: Hsla) -> bool {
        look::contrast(words, ground) >= 4.49
    }

    #[test]
    fn without_a_theme_the_colors_are_the_ones_of_before() {
        let look = Look::page(Place::Home);
        assert_eq!((look.ink, look.paper), (rgb(0xf6f6f6).into(), rgb(0x101010).into()));
        assert_eq!(
            (look.low(), look.soft(0.72)),
            (look.ink.opacity(0.6), look.ink.opacity(0.72))
        );
        assert_eq!(look.chosen(), [look.ink, look.paper]);
        assert_eq!(look.on(Part::Menu, Part::MenuLine).paper, look.paper);
        assert!(skin(Part::Header).is_none() && !look.is_light());
        assert_eq!(sheet_ink(), white());
    }

    #[test]
    fn a_page_and_a_sheet_take_the_colors_of_the_theme() {
        with_theme(LIGHT, || {
            let page = Look::page(Place::Home);
            let sheet = page.on(Part::Menu, Part::MenuLine);
            let color = |color: Hsla| Rgba::from(color);
            assert!(page.is_light() && sheet.is_light() && sheet.paper != page.paper);
            assert!((color(sheet.paper).r - 1.).abs() < 0.01 && (color(page.accent).b - 0.937).abs() < 0.01);
            // The signs of the status bar have to be dark on this one.
            assert!(page.on(Part::Header, Part::HeaderTitle).is_light());
            assert!(skin(Part::Header).is_some());
        });
    }

    #[test]
    fn all_words_can_be_read_with_every_theme() {
        for css in [
            LIGHT,
            GRAY,
            "html, body, .backgroundContainer { background: #000000 }",
            // Nobody would see that a tab with this accent is on.
            "html, body, .backgroundContainer { background: #000000 } #itemDetailPage .btnPlay { background: #600000 }",
            "html, body, .backgroundContainer { background: #ffffff; color: #fefefe }",
        ] {
            with_theme(css, || {
                let page = Look::page(Place::Home);
                let grounds = [
                    Part::Menu,
                    Part::Header,
                    Part::Drawer,
                    Part::Bar,
                    Part::Dialog,
                    Part::Message,
                ];
                let words = [
                    Part::MenuLine,
                    Part::HeaderTitle,
                    Part::DrawerLine,
                    Part::BarText,
                    Part::Dialog,
                ];
                let words = words.into_iter().chain([Part::Message]);
                let looks = grounds
                    .into_iter()
                    .zip(words)
                    .map(|(ground, words)| page.on(ground, words));
                for look in looks.chain([page]) {
                    let inks = [
                        look.ink,
                        look.low(),
                        look.soft(0.3),
                        look.bright(),
                        look.link(),
                        look.error(),
                    ];
                    for (n, ink) in inks.into_iter().enumerate() {
                        assert!(readable(ink, look.paper), "{css}: {n} {ink:?} on {:?}", look.paper);
                    }
                    for [ground, words] in [look.chosen(), pill_colors(true, &look).0] {
                        assert!(readable(words, ground), "{css}: {words:?} on {ground:?}");
                    }
                    for [ground, _] in [look.chosen(), look.switched(), pill_colors(true, &look).0] {
                        assert!(
                            look::contrast(ground, look.paper) >= SEEN,
                            "{css}: {ground:?} is not seen"
                        );
                    }
                    let (ground, words) = field_colors(Part::Field, 0.05, &look);
                    assert!(readable(words, ground), "{css}: a field");
                }
            });
        }
    }

    #[test]
    fn weak_words_do_not_vanish() {
        let look = Look::page(Place::Home);
        assert_eq!(look.weak(0.42), look.ink.opacity(0.42));
        with_theme(LIGHT, || {
            let look = Look::page(Place::Home);
            let weak = look::contrast(look.weak(0.42), look.paper);
            assert!((3. ..look::contrast(look.ink, look.paper)).contains(&weak), "{weak}");
        });
    }

    #[test]
    fn a_tab_that_cannot_be_told_from_the_page_is_chosen_in_another_way() {
        let tab = ".emby-tab-button-active { background: #ffcc00; color: #000000 }";
        let page = "body { background: #101010 }";
        with_theme(&format!("{page} {tab}"), || {
            let ([ground, _], is_painted) = pill_colors(true, &Look::page(Place::Home));
            assert!(is_painted && Rgba::from(ground).b < 0.01);
        });
        with_theme(&format!("{page} {}", tab.replace("#ffcc00", "#181818")), || {
            assert!(!pill_colors(true, &Look::page(Place::Home)).1);
        });
    }
}
