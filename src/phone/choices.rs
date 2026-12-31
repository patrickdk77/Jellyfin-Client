//! The lines of the settings, and the sheets that they open: a list of values, a field for text, and colors.

use super::{
    Screen,
    dialog::Parts,
    frame::Sheet,
    parts::{Kind, Look, Run, Under, words},
    sheet::{phone_handle, phone_head},
};
use crate::{
    Desktop, InputEvent, InputState,
    look::{self, Part},
    settings::{Choice, Setting},
    tv::{COLORS, CUSTOM, color_name},
};
use gpui_kit::{assets::IconName, component::Icon, prelude::*, *};
use jfc_text::t;
use std::rc::Rc;

/// The least height of a line with the space above and below its words, and the width of a value, in dp.
const LINE: f32 = 56.;
const AROUND: f32 = 11.;
const VALUE: f32 = 130.;
/// A line of a list in a sheet.
const PICK: f32 = 50.;
/// A round field with a color, and the place that a finger finds it in.
const COLOR: f32 = 32.;
const SPOT: f32 = 52.;

/// A line of a list in a sheet.
#[derive(Clone)]
pub(super) struct Pick {
    pub(super) name: SharedString,
    pub(super) is_on: bool,
    pub(super) kind: PickKind,
    pub(super) run: Rc<Run>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum PickKind {
    /// One of the values. The sheet closes.
    Value,
    /// Something that is on or off, and the list stays.
    Switch,
    /// It does something, and the list stays.
    Act,
}

impl Pick {
    pub(super) fn new(
        name: impl Into<SharedString>,
        kind: PickKind,
        is_on: bool,
        run: impl Fn(&mut Desktop, &mut Window, &mut Context<Desktop>) + 'static,
    ) -> Self {
        Self {
            name: name.into(),
            is_on,
            kind,
            run: Rc::new(run),
        }
    }

    /// One of the values of a setting. The one that is on changes nothing.
    pub(super) fn value(
        name: impl Into<SharedString>,
        is_on: bool,
        run: impl Fn(&mut Desktop, &mut Window, &mut Context<Desktop>) + 'static,
    ) -> Self {
        Self::new(name, PickKind::Value, is_on, move |app, window, cx| {
            if !is_on {
                run(app, window, cx);
            }
        })
    }
}

/// Puts the value on top that is on and has no name in the list.
pub(super) fn with_custom(mut picks: Vec<Pick>) -> Vec<Pick> {
    if !picks.iter().any(|pick| pick.is_on) {
        picks.insert(0, Pick::value(t(CUSTOM), true, |_, _, _| {}));
    }
    picks
}

type Picks = dyn Fn(&Desktop) -> Vec<Pick>;
type Take = dyn Fn(&mut Desktop, String, &mut Window, &mut Context<Desktop>);
type Chosen = dyn Fn(&Desktop) -> Option<Rgba>;
type Choose = dyn Fn(&mut Desktop, Option<Rgba>);

/// A list that a line opens. It is made again for every frame.
pub(super) struct Choices {
    pub(super) name: SharedString,
    pub(super) about: SharedString,
    pub(super) picks: Box<Picks>,
}

/// A text that a line asks for.
pub(super) struct Ask {
    pub(super) name: SharedString,
    pub(super) about: SharedString,
    /// What the field starts with, and what stands in an empty one.
    pub(super) text: String,
    pub(super) example: SharedString,
    pub(super) is_secret: bool,
    pub(super) take: Box<Take>,
}

/// A color that a line asks for. `None` is the one of the theme.
pub(super) struct Color {
    pub(super) name: SharedString,
    pub(super) has_none: bool,
    /// The color that is seen, and the one that somebody has chosen.
    pub(super) shown: Box<dyn Fn(&Desktop) -> Rgba>,
    pub(super) current: Box<Chosen>,
    pub(super) set: Box<Choose>,
}

/// What a line does.
#[derive(Clone)]
pub(super) enum What {
    /// It only says something.
    Fact,
    /// It opens a page.
    Open(Rc<Run>),
    /// It does something here.
    Press(Rc<Run>),
    Switch(bool, Rc<Run>),
    List(Rc<Choices>),
    Text(Rc<Ask>),
    Color(Rc<Color>),
}

/// A line of the settings.
#[derive(Clone)]
pub(super) struct Line {
    pub(super) name: SharedString,
    /// What it does, in a sentence.
    pub(super) about: SharedString,
    pub(super) value: SharedString,
    pub(super) what: What,
    /// What a long press does: it sets the line back.
    pub(super) reset: Option<Rc<Run>>,
}

impl Line {
    pub(super) fn new(name: impl Into<SharedString>, what: What) -> Self {
        Self {
            name: name.into(),
            about: SharedString::default(),
            value: SharedString::default(),
            what,
            reset: None,
        }
    }

    pub(super) fn about(self, about: impl Into<SharedString>) -> Self {
        Self {
            about: about.into(),
            ..self
        }
    }

    pub(super) fn value(self, value: impl Into<SharedString>) -> Self {
        Self {
            value: value.into(),
            ..self
        }
    }

    pub(super) fn open(
        name: impl Into<SharedString>,
        run: impl Fn(&mut Desktop, &mut Window, &mut Context<Desktop>) + 'static,
    ) -> Self {
        Self::new(name, What::Open(Rc::new(run)))
    }

    pub(super) fn switch(
        name: impl Into<SharedString>,
        is_on: bool,
        run: impl Fn(&mut Desktop, &mut Window, &mut Context<Desktop>) + 'static,
    ) -> Self {
        Self::new(name, What::Switch(is_on, Rc::new(run)))
    }

    /// `about` stands below the name, and in the sheet too.
    pub(super) fn list(
        name: impl Into<SharedString>,
        about: impl Into<SharedString>,
        picks: impl Fn(&Desktop) -> Vec<Pick> + 'static,
    ) -> Self {
        let (name, about) = (name.into(), about.into());
        let choices = Choices {
            name: name.clone(),
            about: SharedString::default(),
            picks: Box::new(picks),
        };
        Self::new(name, What::List(Rc::new(choices))).about(about)
    }

    pub(super) fn text(ask: Ask) -> Self {
        let (name, about) = (ask.name.clone(), ask.about.clone());
        let shown = match (ask.is_secret, ask.text.is_empty()) {
            (_, true) if ask.example.is_empty() => t!("Not set").into(),
            (_, true) => ask.example.clone(),
            (true, false) => "\u{2022}".repeat(6).into(),
            (false, false) => ask.text.clone().into(),
        };
        Self::new(name, What::Text(Rc::new(ask))).about(about).value(shown)
    }
}

impl From<Setting> for Line {
    fn from(setting: Setting) -> Self {
        let name = t(setting.name);
        if let Some(change) = setting.other() {
            let is_on = setting.value.as_deref() == Some(t!("On"));
            let line = Self::switch(name, is_on, move |app, _, _| app.change_setting(&*change));
            return line.about(setting.about);
        }
        // It has no name if somebody has edited the file.
        let value = setting.value.unwrap_or_else(|| t(CUSTOM).into());
        let choices = setting.choices;
        let line = Self::list(name, setting.about, move |_| {
            let pick = |choice: Choice| {
                let change = choice.change;
                Pick::value(choice.name, choice.is_on, move |app, _, _| app.change_setting(&*change))
            };
            with_custom(choices().into_iter().map(pick).collect())
        });
        line.value(value)
    }
}

/// The color for what somebody has typed, like "00A4DC" or "#00A4DC80".
pub(super) fn typed_color(text: &str) -> Option<Rgba> {
    let digits = text.trim().trim_start_matches('#');
    Rgba::try_from(format!("#{digits}").as_str()).ok()
}

impl Desktop {
    /// The colors of a sheet, which is dark on every page without a theme.
    pub(super) fn phone_sheet_look(&self) -> Look {
        if !look::now().is_plain() {
            return self.phone_look_of(Under::Sheet);
        }
        Look {
            ink: white(),
            paper: black(),
            ..self.phone_look()
        }
    }

    pub(super) fn phone_set_switch(&self, is_on: bool, look: &Look, screen: &Screen) -> Div {
        let side = |side: f32| screen.dp(side);
        // Some themes have a white accent.
        let is_bright = is_on && look.accent.l > 0.75;
        let [on, dot] = match (is_on, look::now().is_plain()) {
            (true, false) => look.switched(),
            (false, false) => [look.ink.opacity(0.24), look.ink],
            (true, true) if is_bright => [look.accent, black().opacity(0.8)],
            (true, true) => [look.accent, white()],
            (false, true) => [look.ink.opacity(0.24), white()],
        };
        let knob = div().size(side(20.)).rounded_full();
        let knob = knob.bg(dot);
        let switch = div().flex_none().w(side(44.)).h(side(26.)).p(side(3.));
        let switch = switch.rounded_full().bg(on).flex();
        switch.when(is_on, |d| d.justify_end()).child(knob)
    }

    pub(super) fn phone_spot(&self, color: Rgba, look: &Look, screen: &Screen) -> Div {
        let spot = div().flex_none().size(screen.dp(COLOR)).rounded_full().bg(color);
        spot.border(screen.dp(2.)).border_color(look.ink.opacity(0.5))
    }

    /// What a tap on a line does.
    pub(super) fn phone_press_line(&mut self, what: &What, window: &mut Window, cx: &mut Context<Self>) {
        match what {
            What::Fact => {}
            What::Open(run) | What::Press(run) | What::Switch(_, run) => run(self, window, cx),
            What::List(choices) => self.phone_open_sheet(Sheet::List(choices.clone()), cx),
            What::Text(ask) => self.phone_open_ask(ask.clone(), window, cx),
            What::Color(color) => self.phone_open_color(color.clone(), window, cx),
        }
        cx.notify();
    }

    /// A line with its sentence, and with its value or its switch at the right end.
    pub(super) fn phone_set_line(
        &self,
        id: impl Into<ElementId>,
        line: Line,
        look: &Look,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let side = |side: f32| screen.dp(side);
        let Line {
            name,
            about,
            value,
            what,
            reset,
        } = line;
        let label = match value.is_empty() {
            true => name.clone(),
            false => format!("{name}, {value}").into(),
        };
        let words = div()
            .flex_1()
            .min_w_0()
            .child(
                Part::Setting
                    .font(div())
                    .text_size(side(16.))
                    .line_height(side(20.8))
                    .child(name),
            )
            .children((!about.is_empty()).then(|| {
                let about = div().mt(side(2.)).text_size(side(13.)).child(about);
                about.line_height(side(17.55)).text_color(look.low())
            }));
        let value = (!value.is_empty()).then(|| {
            let is_fact = matches!(what, What::Fact);
            let value = self::words(side(14.), 1.35).flex_none().child(value);
            let most = if is_fact {
                relative(0.66).into()
            } else {
                Length::from(side(VALUE))
            };
            let color = if is_fact { look.low() } else { look.bright() };
            value.max_w(most).text_color(color)
        });
        let end = match &what {
            What::Switch(is_on, _) => Some(self.phone_set_switch(*is_on, look, screen)),
            What::Open(_) => {
                let arrow = Icon::new(IconName::ChevronRight).size(side(20.));
                Some(div().flex_none().opacity(0.55).child(arrow))
            }
            What::Color(color) => Some(self.phone_spot((color.shown)(self), look, screen)),
            _ => None,
        };
        let line = div()
            .id(id)
            .relative()
            .flex_none()
            .min_h(side(LINE))
            .px(side(16.))
            .py(side(AROUND))
            .flex()
            .items_center()
            .gap(side(14.))
            .child(words)
            .children(value)
            .children(end);
        let role = match &what {
            What::Fact => return line.into_any_element(),
            What::Switch(..) => Role::Switch,
            _ => Role::Button,
        };
        let is_on = matches!(&what, What::Switch(true, _));
        let line = line.role(role).aria_label(label).cursor_pointer();
        let line = line.when(role == Role::Switch, |d| d.aria_toggled(is_on.into()));
        let line = line.on_click(cx.listener(move |app, _, window, cx| app.phone_press_line(&what, window, cx)));
        match reset {
            Some(reset) => self.phone_line_rests(line, move |app, window, cx| reset(app, window, cx), cx),
            None => line,
        }
        .into_any_element()
    }

    /// Does something when a finger rests on an element, and for a right click.
    pub(super) fn phone_line_rests(
        &self,
        element: Stateful<Div>,
        run: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (app, run) = (cx.weak_entity(), Rc::new(run));
        let other = run.clone();
        let rests = canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hitbox: Hitbox, window, _| {
                window.on_mouse_event(move |event: &LongPressEvent, phase, window, cx| {
                    let is_start = phase.bubble() && event.phase == TouchPhase::Started;
                    if is_start && hitbox.is_hovered_at(event.start_position, window) {
                        window.prevent_default();
                        cx.stop_propagation();
                        let _ = app.update(cx, |app, cx| {
                            run(app, window, cx);
                            cx.notify();
                        });
                    }
                });
            },
        );
        element.child(rests.absolute().inset_0()).on_aux_click(cx.listener(
            move |app, event: &ClickEvent, window, cx| {
                if event.is_secondary() {
                    other(app, window, cx);
                    cx.notify();
                }
            },
        ))
    }

    /// A title above some lines.
    pub(super) fn phone_group_title(&self, title: impl Into<SharedString>, look: &Look, screen: &Screen) -> Div {
        let side = |side: f32| screen.dp(side);
        words(side(13.), 1.35)
            .flex_none()
            .px(side(16.))
            .pt(side(18.))
            .pb(side(6.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(look.low())
            .map(|d| self.phone_card_words(d, Part::FormHeading, look))
            .child(Part::FormHeading.words(title))
    }

    /// The field of a sheet with this text. The keyboard opens at once.
    fn phone_make_field(
        &mut self,
        text: String,
        example: SharedString,
        is_secret: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let field = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(example)
                .default_value(text)
                .masked(is_secret)
                .input_action(TextInputAction::Done)
        });
        cx.subscribe_in(&field, window, |app, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                app.phone_take_text(window, cx);
            }
        })
        .detach();
        self.phone.field = Some(field);
    }

    pub(super) fn phone_open_ask(&mut self, ask: Rc<Ask>, window: &mut Window, cx: &mut Context<Self>) {
        self.phone_make_field(ask.text.clone(), ask.example.clone(), ask.is_secret, window, cx);
        if let Some(field) = self.phone.field.clone() {
            field.update(cx, |field, cx| {
                let end = field.value().len();
                field.set_selected_range(end..end, cx);
            });
            field.read(cx).focus_handle(cx).focus(window, cx);
        }
        self.phone_open_sheet(Sheet::Text(ask), cx);
    }

    pub(super) fn phone_open_color(&mut self, color: Rc<Color>, window: &mut Window, cx: &mut Context<Self>) {
        let own = (color.current)(self)
            .map(color_name)
            .filter(|name| name.starts_with('#'));
        self.phone_make_field(own.unwrap_or_default(), "00A4DC".into(), false, window, cx);
        self.phone_open_sheet(Sheet::Color(color), cx);
    }

    /// Takes what stands in the field of the open sheet.
    fn phone_take_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = &self.phone.field else { return };
        let text = field.read(cx).value().trim().to_owned();
        match self.phone.sheet.clone() {
            Some(Sheet::Text(ask)) => {
                self.phone.sheet = None;
                (ask.take)(self, text, window, cx);
            }
            Some(Sheet::Color(color)) => match typed_color(&text) {
                Some(typed) => {
                    self.phone.sheet = None;
                    (color.set)(self, Some(typed));
                }
                None => {
                    self.notice = t!("\"%{text}\" is not a color. White is FFFFFF.", text = text);
                    return cx.notify();
                }
            },
            _ => return,
        }
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// The list opens at the line that is on.
    pub(super) fn phone_show_pick(&self) {
        let Some(Sheet::List(choices)) = &self.phone.sheet else {
            return;
        };
        let picks = (choices.picks)(self);
        let at = picks.iter().position(|pick| pick.is_on && pick.kind == PickKind::Value);
        if let Some(at) = at.filter(|at| *at > 4) {
            self.phone.list.scroll_to_top_of_item(at - 2);
        }
    }

    pub(super) fn phone_list_sheet(&self, choices: &Choices, screen: &Screen, cx: &mut Context<Self>) -> Parts {
        let side = |side: f32| screen.dp(side);
        let look = self.phone_sheet_look();
        let head = phone_head(screen, choices.name.clone(), None, Vec::new());
        let head = head.when(!choices.about.is_empty(), |d| {
            let about = div().px(side(16.)).pb(side(6.)).text_size(side(13.));
            let about = about.line_height(side(17.55)).child(choices.about.clone());
            d.child(look.weaken(about, 0.6))
        });
        let lines = (choices.picks)(self).into_iter().enumerate().map(|(n, pick)| {
            let Pick { name, is_on, kind, run } = pick;
            let is_chosen = is_on && kind == PickKind::Value;
            let end = match kind {
                PickKind::Switch => Some(self.phone_set_switch(is_on, &look, screen)),
                _ if is_chosen => Some(div().flex_none().child(Icon::new(IconName::Check).size(side(20.)))),
                _ => None,
            };
            let role = match kind {
                PickKind::Switch => Role::Switch,
                PickKind::Value => Role::RadioButton,
                PickKind::Act => Role::Button,
            };
            div()
                .id(("pick", n))
                .role(role)
                .aria_label(name.clone())
                .when(role != Role::Button, |d| d.aria_toggled(is_on.into()))
                .flex_none()
                .min_h(side(PICK))
                .px(side(16.))
                .py(side(6.))
                .flex()
                .items_center()
                .gap(side(16.))
                .text_size(side(15.))
                .line_height(side(20.))
                .cursor_pointer()
                .when(is_chosen, |d| d.text_color(self.phone_bright()))
                .child(div().flex_1().min_w_0().child(name))
                .children(end)
                .on_click(cx.listener(move |app, _, window, cx| {
                    if kind == PickKind::Value {
                        app.phone.sheet = None;
                    }
                    run(app, window, cx);
                    cx.notify();
                }))
                .into_any_element()
        });
        (head, lines.collect())
    }

    /// The field of the open sheet with its button. Above the keyboard of a phone on its side both are in one line.
    fn phone_sheet_field(
        &self,
        (label, has_label): (SharedString, bool),
        save: &'static str,
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let side = |side: f32| screen.dp(side);
        let look = self.phone_sheet_look();
        let input = self.phone.field.as_ref()?;
        let is_secret = matches!(&self.phone.sheet, Some(Sheet::Text(ask)) if ask.is_secret);
        let end = if is_secret {
            Some(self.phone_eye_button(screen, "sheet-eye", input, window, cx))
        } else {
            self.phone_empty_button(screen, input, cx)
        };
        // On a phone on its side the keyboard leaves no room for it.
        let field = if has_label && !screen.is_low() {
            self.phone_field((&label, input), end, &look, screen, window, cx)
        } else {
            div().child(self.phone_bare_field((&label, input), end, &look, screen, window, cx))
        };
        let button = self.phone_wide_button(screen, "save", save, None, Kind::Main);
        let button = button.on_click(cx.listener(|app, _, window, cx| app.phone_take_text(window, cx)));
        let form = div().flex_none().px(side(16.)).pt(side(4.));
        Some(if screen.is_low() {
            let line = form.flex().items_end().gap(side(10.));
            line.child(field.flex_1()).child(button.flex_none().mb(side(1.)))
        } else {
            form.child(field).child(button.w_full().mt(side(14.)))
        })
    }

    pub(super) fn phone_text_sheet(
        &self,
        ask: &Ask,
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Parts {
        let is_low = screen.is_low();
        let label = if is_low || ask.about.is_empty() {
            ask.name.clone()
        } else {
            ask.about.clone()
        };
        // The name of the sheet says it already.
        let has_label = !ask.about.is_empty();
        let field = self.phone_sheet_field((label, has_label), t!("Save"), screen, window, cx);
        let head = if is_low {
            div().flex_none().child(phone_handle(screen))
        } else {
            phone_head(screen, ask.name.clone(), None, Vec::new())
        };
        let field = field.map(|field| field.into_any_element());
        (head, field.into_iter().collect())
    }

    pub(super) fn phone_color_sheet(
        &self,
        color: &Rc<Color>,
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Parts {
        let side = |side: f32| screen.dp(side);
        let look = self.phone_sheet_look();
        let field = self.phone_sheet_field(
            (t!("Color, like 00A4DC").into(), true),
            t!("Use this color"),
            screen,
            window,
            cx,
        );
        let field = field.map(|field| field.into_any_element());
        if screen.is_low() {
            let head = div().flex_none().child(phone_handle(screen));
            return (head, field.into_iter().collect());
        }
        let head = phone_head(screen, color.name.clone(), None, Vec::new());
        if screen.keyboard > px(0.) {
            // Below the colors the button would be behind the keyboard.
            return (head, field.into_iter().collect());
        }
        let current = (color.current)(self);
        let spots = COLORS.iter().enumerate().map(|(n, (name, value))| {
            let value = rgb(*value);
            let is_on = current == Some(value);
            let ring = div().size(side(COLOR + 10.)).rounded_full().border(side(2.));
            let ring = ring.border_color(if is_on { look.ink } else { transparent_black() });
            let ring = ring.flex().items_center().justify_center();
            let color = color.clone();
            div()
                .id(("color", n))
                .role(Role::RadioButton)
                .aria_label(t(name))
                .aria_toggled(is_on.into())
                .size(side(SPOT))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .child(ring.child(self.phone_spot(value, &look, screen)))
                .on_click(cx.listener(move |app, _, window, cx| {
                    app.phone.sheet = None;
                    (color.set)(app, Some(value));
                    app.focus.focus(window, cx);
                    cx.notify();
                }))
        });
        let spots = div()
            .flex_none()
            .px(side(8.))
            .pb(side(8.))
            .flex()
            .flex_wrap()
            .children(spots);
        let none = color.has_none.then(|| {
            let choices = color.clone();
            let line = Line::new(
                t!("Color of the theme"),
                What::Press(Rc::new(move |app: &mut Self, _, _| {
                    app.phone.sheet = None;
                    (choices.set)(app, None);
                })),
            );
            self.phone_set_line("no-color", line, &look, screen, cx)
        });
        let parts = none.into_iter().chain([spots.into_any_element()]).chain(field);
        (head, parts.collect())
    }
}

#[cfg(test)]
mod tests {
    use super::{Line, Pick, What, typed_color, with_custom};
    use crate::{
        SettingsSection,
        settings::{self, Known},
    };
    use gpui_kit::rgba;
    use jfc_core::store::Settings;

    #[test]
    fn a_setting_becomes_a_switch_or_a_list() {
        let settings = Settings::default();
        let known = Known {
            settings: &settings,
            audio_devices: &[],
            monitors: Vec::new(),
            libraries: &[],
            places: &[],
            is_moving: false,
        };
        let groups = settings::of(SettingsSection::Playback, &known);
        let lines: Vec<Line> = groups
            .into_iter()
            .flat_map(|group| group.settings)
            .map(Line::from)
            .collect();
        let line = |name: &str| lines.iter().find(|line| line.name == name).unwrap();
        assert!(matches!(line("Next episode popup").what, What::Switch(..)));
        assert!(matches!(line("Seek backward").what, What::List(_)));
        assert_eq!(line("Seek backward").value, "30 seconds");
        // "Off" is one of three values here.
        assert!(matches!(line("Intro").what, What::List(_)));
        for line in &lines {
            assert!(!line.about.is_empty(), "{}", line.name);
            assert_eq!(
                matches!(line.what, What::Switch(..)),
                line.value.is_empty(),
                "{}",
                line.name
            );
        }
    }

    #[test]
    fn a_value_without_a_name_stands_on_top() {
        let picks = |is_on| with_custom(vec![Pick::value("One", is_on, |_, _, _| {})]);
        assert_eq!(picks(true).len(), 1);
        let picks = picks(false);
        assert!(picks[0].name == "Custom" && picks[0].is_on);
    }

    #[test]
    fn a_color_can_be_typed_with_and_without_a_sign() {
        assert_eq!(typed_color(" 00a4dc "), Some(rgba(0x00a4dcff)));
        assert_eq!(typed_color("#00A4DC80"), Some(rgba(0x00a4dc80)));
        assert_eq!(typed_color("blue"), None);
        assert_eq!(typed_color(""), None);
    }
}
