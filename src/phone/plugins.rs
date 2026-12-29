//! The plugins on a phone: a list with a switch for each, and a page with the settings of one.

use super::{
    PhonePage, Screen,
    choices::{Ask, Color, Line, Pick, What, typed_color, with_custom},
    parts::{Look, words},
    settings::Part,
};
use crate::{
    Desktop,
    plugins::shown_number,
    tv::{Question, color_name},
};
use gpui_kit::{
    assets::IconName,
    component::{
        Icon,
        slider::{Slider, SliderState, SliderValue},
    },
    prelude::*,
    *,
};
use jfc_plugins::{Manifest, Setting, SettingKind};
use jfc_text::t;
use serde_json::{Value, json};
use std::rc::Rc;

/// The least height of a plugin in the list, and the lines of its description there, in dp.
const PLUGIN: f32 = 76.;
/// How far a finger on a slider moves until it is known where it goes, in dp.
const SLOP: f32 = 8.;

/// A finger on a slider, which can also be one that wants to scroll the page.
pub(super) struct Slides {
    slider: EntityId,
    start: Point<Pixels>,
    /// What the slider had before.
    before: SliderValue,
    way: Way,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    Rests,
    Sideways,
    /// Up or down, so the slider stays as it is.
    Along,
}

impl Way {
    /// The finger is so many dp away from its start.
    fn follow(self, [x, y]: [f32; 2]) -> Self {
        match self {
            Self::Rests if x.abs().max(y.abs()) < SLOP => Self::Rests,
            Self::Rests if x.abs() > y.abs() => Self::Sideways,
            Self::Rests => Self::Along,
            way => way,
        }
    }

    /// Whether the slider goes to the finger. A tap moves it too.
    fn takes(self, phase: TouchPhase) -> bool {
        match phase {
            TouchPhase::Moved => self == Self::Sideways,
            TouchPhase::Ended => self != Self::Along,
            _ => false,
        }
    }
}

/// The name of a setting. Some plugins say in it how it is stored, which nobody can change.
fn label(setting: &Setting) -> &str {
    setting.label.trim_end_matches(" (stored locally in plain text)")
}

fn shown_text(value: &Value) -> String {
    value.as_str().map_or_else(|| value.to_string(), str::to_owned)
}

/// The number at this part of a slider, from 0 to 1, on one of its steps.
fn number_at(part: f64, [min, max]: [f64; 2], step: f64) -> f64 {
    let steps = ((max - min) * part.clamp(0., 1.) / step).round();
    (((min + steps * step) * 1e6).round() / 1e6).min(max)
}

/// The entries of a setting that is a list, with the lines of a text at their end.
fn with_entries(value: &Value, text: &str) -> Value {
    let known = value.as_array().into_iter().flatten().cloned();
    let new = text.lines().map(str::trim).filter(|line| !line.is_empty());
    Value::Array(known.chain(new.map(|line| json!(line))).collect())
}

/// The entries without the one at this place.
fn without_entry(value: &Value, at: usize) -> Value {
    let entries = value.as_array().into_iter().flatten().enumerate();
    Value::Array(
        entries
            .filter(|(n, _)| *n != at)
            .map(|(_, entry)| entry.clone())
            .collect(),
    )
}

/// What is known about a plugin besides its settings.
fn facts(manifest: &Manifest) -> Vec<String> {
    let mut facts = vec![if manifest.author.is_empty() {
        t!("Version %{version}", version = manifest.version)
    } else {
        t!(
            "Version %{version} by %{author}",
            version = manifest.version,
            author = manifest.author
        )
    }];
    let allowed = manifest.permissions.iter().cloned().map(String::from);
    let allowed = allowed.collect::<Vec<_>>().join(", ");
    if !allowed.is_empty() {
        facts.push(t!("It may use: %{parts}", parts = allowed));
    }
    facts
}

impl Desktop {
    /// The plugin whose settings are open.
    pub(crate) fn phone_open_plugin(&self) -> Option<String> {
        match self.phone.opened.last() {
            Some(Part::Plugin(id) | Part::Entries(id, _)) => Some(id.clone()),
            _ => None,
        }
    }

    pub(super) fn phone_plugins(&mut self, screen: &Screen, window: &mut Window, cx: &mut Context<Self>) -> PhonePage {
        let look = self.phone_look();
        let is_there = |id: &str| self.plugins.installed().iter().any(|plugin| plugin.manifest.id == id);
        match self.phone.opened.last().cloned() {
            Some(Part::Entries(id, key)) if is_there(&id) => self.phone_plugin_entries(id, key, screen, cx),
            Some(Part::Plugin(id)) if is_there(&id) => self.phone_plugin(id, &look, screen, window, cx),
            _ => self.phone_plugin_list(&look, screen, cx),
        }
    }

    fn phone_plugin_list(&self, look: &Look, screen: &Screen, cx: &mut Context<Self>) -> PhonePage {
        let side = |side: f32| screen.dp(side);
        let errors = self.plugins.errors().iter().map(|error| {
            let note = div().flex_none().px(side(16.)).py(side(6.)).text_size(side(13.));
            note.line_height(side(17.55))
                .text_color(look.error())
                .child(error.clone())
                .into_any_element()
        });
        let mut parts: Vec<_> = errors.collect();
        let plugins = self.plugins.installed();
        if plugins.is_empty() {
            parts.push(self.phone_note(t!("There are no plugins."), screen));
        }
        for plugin in plugins {
            let (manifest, is_on) = (&plugin.manifest, plugin.enabled);
            let (id, other) = (manifest.id.clone(), manifest.id.clone());
            let words = div()
                .flex_1()
                .min_w_0()
                .child(
                    words(side(16.), 1.35)
                        .font_weight(FontWeight::MEDIUM)
                        .child(manifest.name.clone()),
                )
                .child(
                    div()
                        .text_size(side(13.))
                        .line_height(side(17.55))
                        .line_clamp(2)
                        .text_ellipsis()
                        .text_color(look.low())
                        .child(manifest.description.clone()),
                );
            let open = div()
                .id("open")
                .role(Role::Button)
                .aria_label(manifest.name.clone())
                .flex_1()
                .min_w_0()
                .min_h(side(PLUGIN))
                .pl(side(16.))
                .py(side(10.))
                .flex()
                .items_center()
                .gap(side(14.))
                .cursor_pointer()
                .child(
                    div()
                        .flex_none()
                        .opacity(0.8)
                        .child(Icon::new(IconName::Puzzle).size(side(24.))),
                )
                .child(words)
                .on_click(cx.listener(move |app, _, _, cx| app.phone_open_part(Part::Plugin(id.clone()), cx)));
            let switch = div()
                .id("switch")
                .role(Role::Switch)
                .aria_label(manifest.name.clone())
                .aria_toggled(is_on.into())
                .flex_none()
                .min_h(side(PLUGIN))
                .px(side(16.))
                .flex()
                .items_center()
                .cursor_pointer()
                .child(self.phone_set_switch(is_on, look, screen))
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.enable_plugin(&other, !is_on);
                    cx.notify();
                }));
            let line = div()
                .id(SharedString::from(manifest.id.clone()))
                .flex_none()
                .flex()
                .child(open)
                .child(switch);
            parts.push(line.into_any_element());
        }
        let load = ("rescan", t!("Look for plugins again"), IconName::RefreshCw);
        let line = self.phone_top_of(t!("Plugins"), Some(load), |app, _, _| app.plugins.rescan(), screen, cx);
        self.phone_list_page(line, parts, screen)
    }

    /// Sets one setting of a plugin to what it was at first.
    fn phone_reset_setting(&mut self, id: &str, setting: &Setting, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(field) = self.plugins.input(id, &setting.key).cloned() {
            let text = setting.default.as_str().unwrap_or_default().to_owned();
            field.update(cx, |field, cx| field.set_value(text, window, cx));
        }
        self.plugins.forget_sliders(id);
        self.tv_set_plugin(id, &setting.key, setting.default.clone());
        self.tell(t!("%{setting} is as it was at first", setting = label(setting)));
    }

    /// A setting that is no slider.
    fn phone_plugin_line(&self, id: &str, setting: &Setting, value: &Value) -> Line {
        let name = label(setting).to_owned();
        let place = (id.to_owned(), setting.key.clone());
        let set = move |app: &mut Self, value: Value| app.tv_set_plugin(&place.0, &place.1, value);
        let line = match setting.kind {
            SettingKind::Boolean => {
                let is_on = value.as_bool().unwrap_or(false);
                Line::switch(name, is_on, move |app, _, _| set(app, json!(!is_on)))
            }
            SettingKind::Select => {
                let current = shown_text(value);
                let known = setting.options.iter().find(|choice| choice.value == current);
                let shown = known.map_or(current.clone(), |choice| choice.label.clone());
                let options: Vec<_> = setting
                    .options
                    .iter()
                    .map(|choice| (choice.label.clone(), choice.value.clone()))
                    .collect();
                let line = Line::list(name, "", move |_| {
                    let picks = options.iter().map(|(name, value)| {
                        let (set, value) = (set.clone(), value.clone());
                        Pick::value(name.clone(), value == current, move |app, _, _| set(app, json!(value)))
                    });
                    with_custom(picks.collect())
                });
                line.value(shown)
            }
            SettingKind::Color => {
                let current = value.as_str().and_then(typed_color);
                let color = Color {
                    name: name.clone().into(),
                    has_none: false,
                    shown: Box::new(move |_| current.unwrap_or(transparent_black().into())),
                    current: Box::new(move |_| current),
                    set: Box::new(move |app, color| {
                        if let Some(Rgba { r, g, b, .. }) = color {
                            let [r, g, b] = [r, g, b].map(|part| (part * 255.).round() as u8);
                            set(app, json!(format!("#{r:02x}{g:02x}{b:02x}")));
                        }
                    }),
                };
                let line = Line::new(name, What::Color(Rc::new(color)));
                line.value(current.map(color_name).unwrap_or_default())
            }
            SettingKind::List => {
                let entries = value.as_array().map_or(0, Vec::len);
                let part = Part::Entries(id.to_owned(), setting.key.clone());
                let line = Line::open(name, move |app, _, cx| app.phone_open_part(part.clone(), cx));
                line.value(entries.to_string())
            }
            SettingKind::Text | SettingKind::Secret | SettingKind::Number => {
                let is_number = setting.kind == SettingKind::Number;
                let field = self.plugins.input(id, &setting.key).cloned();
                Line::text(Ask {
                    name: name.into(),
                    about: setting.description.clone().into(),
                    text: if value.is_null() {
                        String::new()
                    } else {
                        shown_text(value)
                    },
                    example: SharedString::default(),
                    is_secret: setting.kind == SettingKind::Secret,
                    take: Box::new(move |app, text, window, cx| {
                        if is_number {
                            match text.replace(',', ".").parse::<f64>() {
                                Ok(number) => set(app, json!(number)),
                                Err(_) => app.notice = t!("\"%{text}\" is not a number.", text = text),
                            }
                            return;
                        }
                        // The desktop has a field of its own for it.
                        if let Some(field) = &field {
                            field.update(cx, |field, cx| field.set_value(text.clone(), window, cx));
                        }
                        set(app, json!(text));
                    }),
                })
            }
        };
        line.about(setting.description.clone())
    }

    /// A number with its slider below the name.
    fn phone_plugin_slider(
        &mut self,
        id: &str,
        setting: &Setting,
        value: &Value,
        look: &Look,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let side = |side: f32| screen.dp(side);
        let slider = self.plugins.slider_of(id, setting, value, cx)?;
        let name = label(setting).to_owned();
        let shown = shown_number(&slider, cx).to_string();
        let head = div()
            .flex()
            .items_center()
            .gap(side(14.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(side(16.))
                    .line_height(side(20.8))
                    .child(name.clone()),
            )
            .child(
                words(side(14.), 1.35)
                    .flex_none()
                    .text_color(look.bright())
                    .child(shown),
            );
        let about = (!setting.description.is_empty()).then(|| {
            let about = div().mt(side(2.)).text_size(side(13.)).line_height(side(17.55));
            about.text_color(look.low()).child(setting.description.clone())
        });
        let fingers = self.phone_slides(id, setting, &slider, cx);
        let slider = Slider::new(&slider).bg(look.accent).text_color(look.accent);
        let slider = slider.accessibility_label(name);
        let (place, own) = (id.to_owned(), setting.clone());
        let line = div()
            .id(SharedString::from(setting.key.clone()))
            .relative()
            .flex_none()
            .px(side(16.))
            .pt(side(10.));
        let names = div().id("names").relative().child(head).children(about);
        let names = self.phone_line_rests(
            names,
            move |app, window, cx| app.phone_reset_setting(&place, &own, window, cx),
            cx,
        );
        let slider = div()
            .relative()
            .h(side(48.))
            .flex()
            .items_center()
            .child(div().flex_1().min_w_0().child(slider))
            .children(fingers);
        Some(line.child(names).child(slider).into_any_element())
    }

    /// Takes a finger on the whole height of a slider. The line of the slider alone is too thin for one.
    fn phone_slides(
        &self,
        id: &str,
        setting: &Setting,
        slider: &Entity<SliderState>,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let range = [setting.min?, setting.max?];
        let step = setting.step.filter(|step| *step > 0.).unwrap_or(1.);
        let (app, slider) = (cx.weak_entity(), slider.clone());
        let (id, key) = (id.to_owned(), setting.key.clone());
        let fingers = canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |area: Bounds<Pixels>, hitbox: Hitbox, window, _| {
                window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                    if !phase.bubble() {
                        return;
                    }
                    let is_start = event.phase == TouchPhase::Started;
                    let own = slider.entity_id();
                    let part = f64::from((event.position.x - area.left()) / area.size.width);
                    let number = number_at(part, range, step);
                    let is_taken = app.update(cx, |app, cx| {
                        if is_start && hitbox.is_hovered_at(event.position, window) {
                            app.phone.slides = Some(Slides {
                                slider: own,
                                start: event.position,
                                before: slider.read(cx).value(),
                                way: Way::Rests,
                            });
                        }
                        let Some(finger) = app.phone.slides.as_mut().filter(|finger| finger.slider == own) else {
                            return false;
                        };
                        let by = event.position - finger.start;
                        let unit = Screen::of(window).dp(1.);
                        finger.way = finger.way.follow([by.x / unit, by.y / unit]);
                        let (is_taken, before) = (finger.way.takes(event.phase), finger.before);
                        let is_over = !matches!(event.phase, TouchPhase::Started | TouchPhase::Moved);
                        if is_taken {
                            slider.update(cx, |slider, cx| slider.set_value(number as f32, window, cx));
                        } else if is_over {
                            slider.update(cx, |slider, cx| slider.set_value(before, window, cx));
                        }
                        if is_over {
                            app.phone.slides = None;
                        }
                        if is_over && is_taken {
                            app.tv_set_plugin(&id, &key, json!(number));
                        }
                        cx.notify();
                        true
                    });
                    if is_taken.unwrap_or(false) {
                        cx.stop_propagation();
                        if is_start {
                            window.prevent_default();
                        }
                    }
                });
            },
        );
        Some(fingers.absolute().inset_0())
    }

    fn phone_plugin(
        &mut self,
        id: String,
        look: &Look,
        screen: &Screen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PhonePage {
        let side = |side: f32| screen.dp(side);
        self.plugins.make_fields(&id, window, cx);
        let plugin = self.plugins.installed().iter().find(|plugin| plugin.manifest.id == id);
        let Some((manifest, is_on)) = plugin.map(|plugin| (plugin.manifest.clone(), plugin.enabled)) else {
            return self.phone_plugin_list(look, screen, cx);
        };
        let own = id.clone();
        let turn = Line::switch(t!("Turned on"), is_on, move |app, _, _| app.enable_plugin(&own, !is_on));
        let mut parts = vec![self.phone_set_line("turn", turn, look, screen, cx)];
        let text = [manifest.description.clone()].into_iter().chain(facts(&manifest));
        let text = text.filter(|line| !line.is_empty()).map(|line| div().child(line));
        let about = div()
            .flex_none()
            .px(side(16.))
            .pb(side(8.))
            .flex()
            .flex_col()
            .gap(side(4.))
            .text_size(side(14.))
            .line_height(side(18.9))
            .text_color(look.ink.opacity(0.72))
            .children(text);
        parts.push(about.into_any_element());
        if !manifest.settings.is_empty() {
            parts.push(self.phone_rule(screen, look.rule()).into_any_element());
        }
        let values = self.plugins.engine.settings(&id).unwrap_or_default();
        for setting in &manifest.settings {
            let value = values.get(&setting.key).unwrap_or(&setting.default);
            if let Some(slider) = self.phone_plugin_slider(&id, setting, value, look, screen, cx) {
                parts.push(slider);
                continue;
            }
            let mut line = self.phone_plugin_line(&id, setting, value);
            let (place, own) = (id.clone(), setting.clone());
            line.reset = Some(Rc::new(
                move |app: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                    app.phone_reset_setting(&place, &own, window, cx);
                },
            ));
            let place = SharedString::from(setting.key.clone());
            parts.push(self.phone_set_line(place, line, look, screen, cx));
        }
        let reset = ("reset", t!("Reset settings"), IconName::RotateCcw);
        let reset = (!manifest.settings.is_empty()).then_some(reset);
        let line = self.phone_top_of(manifest.name, reset, |app, _, _| app.ask(Question::Plugin), screen, cx);
        self.phone_list_page(line, parts, screen)
    }

    /// Puts the lines of a text at the end of a setting that is a list.
    fn phone_add_entries(&mut self, id: &str, key: &str, text: &str) {
        if let Some((_, value)) = self.tv_setting_of(id, key) {
            self.tv_set_plugin(id, key, with_entries(&value, text));
        }
    }

    /// The entries of a setting that is a list. The + adds another one, and "Paste" one for each line.
    fn phone_plugin_entries(&self, id: String, key: String, screen: &Screen, cx: &mut Context<Self>) -> PhonePage {
        let side = |side: f32| screen.dp(side);
        let found = self.tv_setting_of(&id, &key);
        let (name, value) = found
            .map(|(setting, value)| (label(setting).to_owned(), value))
            .unwrap_or_default();
        let entries = value.as_array().cloned().unwrap_or_default();
        let mut parts = Vec::new();
        if entries.is_empty() {
            parts.push(self.phone_note(t!("The list is empty. The + adds something."), screen));
        }
        for (n, entry) in entries.iter().enumerate() {
            let text = shown_text(entry);
            let (rest, place) = (without_entry(&value, n), (id.clone(), key.clone()));
            let remove = self.phone_button(screen, "remove", Icon::new(IconName::Close), 20.);
            let label = t!("Remove %{entry}", entry = text);
            let remove = remove.role(Role::Button).aria_label(label);
            let remove = remove.on_click(cx.listener(move |app, _, _, cx| {
                app.tv_set_plugin(&place.0, &place.1, rest.clone());
                cx.notify();
            }));
            let words = div()
                .flex_1()
                .min_w_0()
                .text_size(side(16.))
                .line_height(side(20.8))
                .child(text);
            let line = div()
                .id(("entry", n))
                .flex_none()
                .min_h(side(56.))
                .pl(side(16.))
                .pr(side(4.));
            let line = line.flex().items_center().child(words).child(remove);
            parts.push(line.into_any_element());
        }
        let place = (id.clone(), key.clone());
        let paste = self.phone_button(screen, "paste", Icon::new(IconName::ClipboardPaste), 21.);
        let paste = paste.role(Role::Button).aria_label(t!("Paste"));
        let paste = paste.on_click(cx.listener(move |app, _, _, cx| {
            let text = cx.read_from_clipboard().and_then(|data| data.text());
            app.phone_add_entries(&place.0, &place.1, &text.unwrap_or_default());
            cx.notify();
        }));
        let add = move |app: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            let place = (id.clone(), key.clone());
            let ask = Ask {
                name: t!("New entry").into(),
                about: SharedString::default(),
                text: String::new(),
                example: SharedString::default(),
                is_secret: false,
                take: Box::new(move |app, text, _, _| app.phone_add_entries(&place.0, &place.1, &text)),
            };
            app.phone_open_ask(Rc::new(ask), window, cx);
        };
        let mut line = self.phone_top_of(name, Some(("add", t!("New entry"), IconName::Plus)), add, screen, cx);
        line.buttons.insert(0, paste.into_any_element());
        self.phone_list_page(line, parts, screen)
    }
}

#[cfg(test)]
mod tests {
    use super::{Way, number_at, with_entries, without_entry};
    use gpui_kit::TouchPhase;
    use serde_json::{Value, json};

    #[test]
    fn a_finger_chooses_a_step_of_a_slider() {
        let speed = |part: f64| number_at(part, [0.5, 3.], 0.05);
        assert_eq!([speed(0.), speed(0.2), speed(0.22), speed(1.)], [0.5, 1., 1.05, 3.]);
        // The finger can be beside it, and the last step can be shorter.
        assert_eq!([speed(-4.), speed(9.)], [0.5, 3.]);
        assert_eq!(number_at(0.99, [0., 10.], 4.), 8.);
        assert_eq!(number_at(1., [0., 10.], 4.), 10.);
    }

    #[test]
    fn a_finger_that_scrolls_the_page_leaves_a_slider_alone() {
        // Each finger goes these ways and then up. Says where the slider followed it.
        let follow = |ways: &[[f32; 2]]| {
            let mut way = Way::Rests;
            let mut takes = Vec::new();
            for by in ways {
                way = way.follow(*by);
                takes.push(way.takes(TouchPhase::Moved));
            }
            takes.push(way.takes(TouchPhase::Ended));
            takes
        };
        // A thumb does not go straight up.
        assert_eq!(follow(&[[2., -6.], [5., -20.], [40., -200.]]), [false; 4]);
        assert_eq!(follow(&[[5., 1.], [9., 2.], [60., 30.]]), [false, true, true, true]);
        // A tap.
        assert_eq!(follow(&[]), [true]);
        assert_eq!(follow(&[[3., -3.]]), [false, true]);
        // It comes down, or the system takes it away.
        for phase in [TouchPhase::Started, TouchPhase::Cancelled] {
            assert!(!Way::Rests.takes(phase) && !Way::Sideways.takes(phase));
        }
    }

    #[test]
    fn a_list_grows_and_shrinks() {
        let list = json!(["one", "two"]);
        // Everything that was pasted comes in, line by line.
        assert_eq!(
            with_entries(&list, " three \n\nfour"),
            json!(["one", "two", "three", "four"])
        );
        assert_eq!(with_entries(&Value::Null, "one"), json!(["one"]));
        assert_eq!(with_entries(&list, " "), list);
        assert_eq!(without_entry(&list, 0), json!(["two"]));
        assert_eq!(without_entry(&list, 5), list);
    }
}
