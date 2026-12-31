//! What the pages and the sheets of a phone are made of: colors, buttons, and the lines of a list.

use super::{Screen, is_phone};
use crate::Desktop;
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
}

impl Look {
    pub(super) fn is_light(&self) -> bool {
        self.paper.l > 0.6
    }

    /// The color of the words that matter less.
    pub(super) fn low(&self) -> Hsla {
        self.ink.opacity(0.6)
    }

    /// The color for what has gone wrong.
    pub(super) fn error(&self) -> Hsla {
        rgb(if self.is_light() { 0xb00020 } else { 0xffaaaa }).into()
    }

    pub(super) fn rule(&self) -> Hsla {
        self.ink.opacity(0.1)
    }

    /// The color for the sign of the place that is open. Without a color of its own the accent would not stand out.
    pub(super) fn sign(&self) -> Hsla {
        if self.accent.s < 0.15 { self.ink } else { self.accent }
    }

    /// The color of words that lead somewhere.
    pub(super) fn link(&self) -> Hsla {
        if self.is_light() {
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
    Danger,
}

/// One line of words.
pub(super) fn words(size: Pixels, height: f32) -> Div {
    div().truncate().text_size(size).line_height(size * height)
}

impl Desktop {
    /// The colors of the theme.
    pub(super) fn phone_look(&self) -> Look {
        let (ink, paper) = self.styles.page_colors();
        Look {
            ink,
            paper,
            accent: self.phone_accent().alpha(1.),
        }
    }

    /// The part of the background that is behind an element in this place. The page scrolls below the line at the top,
    /// and the background can be a gradient over the whole window.
    pub(super) fn phone_ground(&self, at: Point<Pixels>, screen: &Screen) -> Div {
        let page = self
            .styles
            .look(div().bg(rgb(0x101010)), "backgroundContainer")
            .when_some(self.styles.custom_color("background"), |d, color| d.bg(color))
            .absolute()
            .left(-at.x)
            .top(-at.y)
            .w(screen.size.width)
            .h(screen.size.height);
        div().absolute().inset_0().overflow_hidden().child(page)
    }

    /// The same for the places, which are a little lighter than a dark page and a little darker than a light one.
    pub(super) fn phone_floor(&self, at: Point<Pixels>, look: &Look, screen: &Screen) -> Div {
        let shade = div().absolute().inset_0().bg(look.ink.opacity(0.035));
        self.phone_ground(at, screen).child(shade)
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
            second.when(!is_on, |d| d.opacity(0.6))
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
            .cursor_pointer()
            .children(icon)
            .child(div().min_w_0().truncate().child(name));
        match kind {
            Kind::Plain => button.bg(white().opacity(0.12)),
            Kind::Main => {
                let button = button.bg(rgb(FILL)).text_color(white());
                self.styles.accent(button)
            }
            Kind::Danger => button.bg(rgb(DANGER)).text_color(white()),
        }
    }

    /// A field that is as high as a finger needs it. `label` is for a screen reader.
    pub(super) fn phone_input(
        &self,
        screen: &Screen,
        label: impl Into<SharedString>,
        input: &Entity<crate::InputState>,
    ) -> Stateful<Div> {
        let side = |side: f32| screen.dp(side);
        let field = Input::new(input).appearance(false).aria_label(label);
        let focus = input.clone();
        div()
            .id("field")
            .h(side(51.))
            .px(side(4.))
            .flex()
            .items_center()
            .rounded(side(10.))
            .border(side(1.5))
            .border_color(self.phone_bright())
            .bg(white().opacity(0.05))
            .text_size(side(16.))
            .child(div().flex_1().min_w_0().child(field))
            .on_click(move |_, window, cx| focus.read(cx).focus_handle(cx).focus(window, cx))
    }

    /// Whether the page stands in the frame of a phone.
    pub(crate) fn is_on_phone(&self) -> bool {
        is_phone() && self.client.is_some()
    }
}
