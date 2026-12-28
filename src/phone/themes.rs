//! The themes on a phone: the colors, the size of everything, own rules, and a list of all themes.

use super::{
    PhonePage, Screen,
    choices::{Color, Line, Pick, What},
    frame::Line as Top,
    parts::{Kind, Look, words},
    settings::Part,
};
use crate::{Desktop, apply_scale, percent};
use gpui_kit::{
    assets::IconName,
    component::{Icon, input::Textarea},
    prelude::*,
    *,
};
use jfc_core::themes::catalog::{self, CatalogTheme};
use jfc_text::{t, texts};
use std::rc::Rc;

/// The line of a theme, in dp.
const THEME: f32 = 60.;
/// The sizes that the list offers, in percent.
const SCALES: [u16; 14] = [75, 80, 90, 100, 110, 120, 130, 140, 150, 160, 170, 180, 190, 200];

/// The themes that the user can turn on.
fn shown() -> impl Iterator<Item = &'static CatalogTheme> {
    let themes = catalog::themes().iter();
    themes.filter(|theme| !theme.variants.is_empty() || !theme.addons.is_empty())
}

/// The variant that a tap turns on, if there is nothing else to choose.
fn only_one(theme: &CatalogTheme) -> Option<String> {
    match theme.variants.as_slice() {
        [variant] if theme.addons.is_empty() => Some(theme.source(variant)),
        _ => None,
    }
}

/// The names of what is on of a theme.
fn names_on(theme: &CatalogTheme, enabled: &[String]) -> Vec<&'static str> {
    let on = enabled.iter().filter_map(|source| catalog::find(source));
    let on = on.filter(|(other, _)| other.id == theme.id);
    on.map(|(_, variant)| variant.name.as_str()).collect()
}

impl Desktop {
    pub(super) fn phone_themes(&mut self, screen: &Screen, window: &mut Window, cx: &mut Context<Self>) -> PhonePage {
        let look = self.phone_look();
        match self.phone.opened.last().cloned() {
            Some(Part::Css) => self.phone_css(&look, screen, window, cx),
            Some(Part::Theme(id)) if shown().any(|theme| theme.id == id) => self.phone_theme(&id, &look, screen, cx),
            _ => self.phone_theme_list(&look, screen, cx),
        }
    }

    fn phone_reload_line(&self, title: impl Into<SharedString>, screen: &Screen, cx: &mut Context<Self>) -> Top {
        let load = ("refresh", t!("Load the themes again"), IconName::RefreshCw);
        self.phone_top_of(title, Some(load), |app, _, cx| app.styles.refresh(cx), screen, cx)
    }

    /// What went wrong with the themes that are on, and whether they are on their way.
    fn phone_theme_notes(&self, look: &Look, screen: &Screen) -> Vec<AnyElement> {
        let side = |side: f32| screen.dp(side);
        let note = |text: String, color: Hsla| {
            let note = div().flex_none().px(side(16.)).py(side(6.)).text_size(side(13.));
            note.line_height(side(17.55))
                .text_color(color)
                .child(text)
                .into_any_element()
        };
        let loading = self
            .styles
            .is_loading()
            .then(|| note(t!("Loading...").into(), look.low()));
        let problems = self.styles.problems().into_iter();
        loading
            .into_iter()
            .chain(problems.map(|problem| note(problem, look.error())))
            .collect()
    }

    fn phone_scale_line(&self) -> Line {
        let settings = self.store.get();
        let scale = (!settings.ui.auto_scale).then(|| settings.ui.scale.clamp(75, 200));
        let about = t!("The size of everything in the app. Auto fits it to the screen.");
        let line = Line::list(t!("Interface scale"), about, move |_| {
            let auto = Pick::value(t!("Auto"), scale.is_none(), |app, window, cx| {
                app.store.update(|s| s.ui.auto_scale = true);
                apply_scale(&app.store.get().ui, window, cx);
            });
            let own = scale.filter(|own| !SCALES.contains(own));
            let mut sizes: Vec<_> = SCALES.into_iter().chain(own).collect();
            sizes.sort_unstable();
            let sizes = sizes.into_iter().map(|size| {
                Pick::value(percent(size), scale == Some(size), move |app, window, cx| {
                    app.store.update(|s| (s.ui.scale, s.ui.auto_scale) = (size, false));
                    apply_scale(&app.store.get().ui, window, cx);
                })
            });
            std::iter::once(auto).chain(sizes).collect()
        });
        line.value(scale.map_or(t!("Auto").to_owned(), percent))
    }

    /// The color of the theme for one of the three keys, as long as the user has not chosen another one.
    fn phone_color_line(&self, key: &'static str, look: &Look) -> Line {
        let (name, own) = match key {
            "accent" => (t!("Accent"), look.accent),
            "background" => (t!("Background"), look.paper),
            _ => (t!("Text"), look.ink),
        };
        let color = Color {
            name: name.into(),
            has_none: true,
            shown: Box::new(move |app| app.styles.custom_color(key).unwrap_or(own.into())),
            current: Box::new(move |app| app.styles.custom_color(key)),
            set: Box::new(move |app, color| app.styles.set_color(key, color)),
        };
        Line::new(name, What::Color(Rc::new(color)))
    }

    fn phone_theme_list(&mut self, look: &Look, screen: &Screen, cx: &mut Context<Self>) -> PhonePage {
        let settings = self.store.get();
        let enabled = &settings.themes.enabled;
        let mut parts = self.phone_theme_notes(look, screen);
        // The header has a color of its own, and a phone has none.
        let colors = ["accent", "background", "text"].map(|key| self.phone_color_line(key, look));
        let css = Line::open("QuickCSS", |app, _, cx| app.phone_open_part(Part::Css, cx));
        let css = css.about(t!("Your own rules, on top of the theme."));
        let lines = colors.into_iter().chain([self.phone_scale_line(), css]).collect();
        parts.push(
            self.phone_group_title(t!("Appearance"), look, screen)
                .into_any_element(),
        );
        parts.extend(self.phone_draw_lines("look", lines, look, screen, cx));
        parts.push(self.phone_group_title(t!("Installed"), look, screen).into_any_element());
        let none = self.phone_theme_line(
            "default",
            [t!("Default"), t!("By Kasafin")],
            [enabled.is_empty(), false],
            look,
            screen,
        );
        let none = none.on_click(cx.listener(|app, _, _, cx| {
            app.styles.choose_none();
            cx.notify();
        }));
        parts.push(none.into_any_element());
        for theme in shown() {
            let on = names_on(theme, enabled);
            let author = t!("By %{author}", author = theme.author);
            let second = if on.is_empty() || on == [theme.name.as_str()] {
                author
            } else {
                on.join(", ")
            };
            let only = only_one(theme);
            let line = self.phone_theme_line(
                &theme.id,
                [&theme.name, &second],
                [!on.is_empty(), only.is_none()],
                look,
                screen,
            );
            let line = line.on_click(cx.listener(move |app, _, _, cx| {
                match &only {
                    Some(source) => app.styles.choose(Some(theme), source),
                    None => app.phone_open_part(Part::Theme(theme.id.clone()), cx),
                }
                cx.notify();
            }));
            parts.push(line.into_any_element());
        }
        for theme in self.styles.local() {
            let source = theme.source.clone();
            let is_on = enabled.contains(&source);
            let names = [theme.name.as_str(), t!("Local theme")];
            let line = self.phone_theme_line(&source, names, [is_on, false], look, screen);
            let line = line.on_click(cx.listener(move |app, _, _, cx| {
                app.styles.choose(None, &source);
                cx.notify();
            }));
            parts.push(line.into_any_element());
        }
        let line = self.phone_reload_line(t!("Themes"), screen, cx);
        self.phone_list_page(line, parts, screen)
    }

    /// A theme in the list. The one that is on has a check, and one with more to choose an arrow.
    fn phone_theme_line(
        &self,
        id: &str,
        [name, second]: [&str; 2],
        [is_on, opens]: [bool; 2],
        look: &Look,
        screen: &Screen,
    ) -> Stateful<Div> {
        let side = |side: f32| screen.dp(side);
        let end = match (is_on, opens) {
            (true, _) => Some(Icon::new(IconName::Check).size(side(22.))),
            (false, true) => Some(Icon::new(IconName::ChevronRight).size(side(20.)).opacity(0.55)),
            _ => None,
        };
        div()
            .id(SharedString::from(id.to_owned()))
            .role(Role::Button)
            .aria_label(format!("{name}, {second}"))
            .aria_selected(is_on)
            .flex_none()
            .min_h(side(THEME))
            .px(side(16.))
            .flex()
            .items_center()
            .gap(side(14.))
            .cursor_pointer()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        words(side(16.), 1.35)
                            .font_weight(FontWeight::MEDIUM)
                            .when(is_on, |d| d.text_color(look.bright()))
                            .child(name.to_owned()),
                    )
                    .child(words(side(13.), 1.35).text_color(look.low()).child(second.to_owned())),
            )
            .children(end.map(|end| div().flex_none().child(end)))
    }

    /// The page of a theme: its picture, its variants and what can be added to it.
    fn phone_theme(&mut self, id: &str, look: &Look, screen: &Screen, cx: &mut Context<Self>) -> PhonePage {
        let side = |side: f32| screen.dp(side);
        let theme = shown()
            .find(|theme| theme.id == id)
            .expect("the page asks for a theme of the list");
        let enabled = self.store.get().themes.enabled.clone();
        let mut parts = Vec::new();
        if !theme.previews.is_empty() {
            let width = screen.page().size.width.min(side(560.)) - side(32.);
            let frame = div().mx(side(16.)).my(side(8.)).w(width).h(width * 0.5625);
            let frame = frame.rounded(side(10.)).overflow_hidden().bg(look.ink.opacity(0.08));
            let picture = self.styles.preview(theme, cx);
            let picture = picture.map(|picture| img(picture).size_full().object_fit(ObjectFit::Contain));
            parts.push(frame.children(picture).into_any_element());
        }
        let author = div()
            .px(side(16.))
            .py(side(4.))
            .text_size(side(13.))
            .text_color(look.low());
        let author = author.child(t!("By %{author}", author = theme.author));
        parts.push(author.into_any_element());
        parts.extend(self.phone_theme_notes(look, screen));
        let kinds = [
            (texts!("Variants"), &theme.variants, true),
            (texts!("Add-ons"), &theme.addons, false),
        ];
        for (title, choices, is_variant) in kinds {
            if choices.is_empty() {
                continue;
            }
            parts.push(
                self.phone_group_title(jfc_text::t(title), look, screen)
                    .into_any_element(),
            );
            let lines = choices.iter().map(|choice| {
                let source = theme.source(choice);
                let is_on = enabled.contains(&source);
                let choose = move |app: &mut Self, _: &mut Window, _: &mut Context<Self>| {
                    app.styles.choose(is_variant.then_some(theme), &source);
                };
                Line::switch(choice.name.clone(), is_on, choose)
            });
            parts.extend(self.phone_draw_lines(title, lines.collect(), look, screen, cx));
        }
        let line = self.phone_reload_line(theme.name.clone(), screen, cx);
        self.phone_list_page(line, parts, screen)
    }

    /// The editor for own rules. Its button stays above the keyboard.
    fn phone_css(&self, look: &Look, screen: &Screen, window: &Window, cx: &mut Context<Self>) -> PhonePage {
        let side = |side: f32| screen.dp(side);
        let apply = self.phone_wide_button(screen, "apply", t!("Apply"), None, Kind::Main);
        let apply = apply.on_click(cx.listener(|app, _, window, cx| {
            app.styles.apply_css(cx);
            app.focus.focus(window, cx);
            cx.notify();
        }));
        let editor = self.styles.editor();
        let is_open = editor.read(cx).focus_handle(cx).is_focused(window);
        let color = if is_open { look.sign() } else { look.ink.opacity(0.28) };
        let field = div()
            .flex_1()
            .min_h_0()
            .rounded(side(10.))
            .border(px(1.))
            .border_color(color)
            .bg(look.ink.opacity(0.05))
            .overflow_hidden()
            .text_size(side(14.))
            .child(Textarea::new(editor).appearance(false).text_color(look.ink).h_full());
        // Above the keyboard of a phone on its side the button stands beside the field.
        let is_low = screen.is_low();
        let content = div()
            .size_full()
            .pt(screen.room() + side(4.))
            .pb(screen.end())
            .px(side(screen.margin()))
            .flex()
            .gap(side(12.))
            .when(!is_low, |d| d.flex_col())
            .child(field)
            .children((!is_low).then(|| div().children(self.phone_theme_notes(look, screen))))
            .child(apply.flex_none());
        PhonePage {
            line: Some(Top::new("QuickCSS")),
            content: content.into_any_element(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{names_on, only_one, shown};

    #[test]
    fn a_tap_turns_on_a_theme_without_a_choice() {
        let theme = |id: &str| shown().find(|theme| theme.id == id).unwrap();
        assert_eq!(
            only_one(theme("neutralfin")).as_deref(),
            Some("catalog:neutralfin/NeutralFin")
        );
        // These have variants, or something that can be added.
        assert_eq!((only_one(theme("abyss")), only_one(theme("elegantfin"))), (None, None));
        let enabled = ["catalog:abyss/Abyss Lite", "catalog:neutralfin/NeutralFin"].map(str::to_owned);
        assert_eq!(names_on(theme("abyss"), &enabled), ["Abyss Lite"]);
        assert!(names_on(theme("elegantfin"), &enabled).is_empty());
    }
}
