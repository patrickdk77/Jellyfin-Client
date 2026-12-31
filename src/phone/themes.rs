//! The themes on a phone: the colors, the size of everything, own rules, and a list of all themes.

use super::{
    PhonePage, Screen,
    choices::{Color, Line, Pick, What},
    frame::Line as Top,
    parts::{Kind, Look, words},
    settings::Part,
};
use crate::{
    Desktop, apply_scale, look, percent,
    preview::{KASAFIN, shown_themes},
};
use gpui_kit::{
    assets::IconName,
    component::{Icon, input::Textarea},
    prelude::*,
    *,
};
use jfc_core::themes::catalog::{self, CatalogTheme};
use jfc_text::t;
use std::{rc::Rc, sync::atomic::Ordering};

/// The line of a theme and the one of a variant, in dp.
const THEME: f32 = 60.;
const VARIANT: f32 = 48.;
/// How much of the height of an upright phone the small phones have, and how much of the width of a page beside the list.
const MOST: f32 = 0.4;
const BESIDE: f32 = 0.46;
/// The widest that they get there, in dp.
const WIDEST: f32 = 560.;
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
            Some(Part::Theme(id)) if shown().any(|theme| theme.id == id) => {
                self.phone_theme(&id, &look, screen, window, cx)
            }
            _ => self.phone_theme_list(&look, screen, window, cx),
        }
    }

    fn phone_reload_line(&self, title: impl Into<SharedString>, screen: &Screen, cx: &mut Context<Self>) -> Top {
        let load = ("refresh", t!("Load the themes again"), IconName::RefreshCw);
        self.phone_top_of(title, Some(load), |app, _, cx| app.styles.refresh(cx), screen, cx)
    }

    /// What went wrong with the themes that are on, and with the one that is shown.
    fn phone_theme_notes(&self, look: &Look, screen: &Screen) -> Vec<AnyElement> {
        let side = |side: f32| screen.dp(side);
        let note = |text: String, color: Hsla| {
            let note = div().flex_none().px(side(16.)).py(side(6.)).text_size(side(13.));
            note.line_height(side(17.55))
                .text_color(color)
                .child(text)
                .into_any_element()
        };
        let mut problems = self.styles.problems();
        for problem in self.styles.trial_problems() {
            if !problems.contains(&problem) {
                problems.push(problem);
            }
        }
        problems
            .into_iter()
            .map(|problem| note(problem, look.error()))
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

    /// The color of the theme for one of the keys, as long as the user has not chosen another one.
    fn phone_color_line(&self, key: &'static str, look: &Look) -> Line {
        let (name, own) = match key {
            "accent" => (t!("Accent"), look.accent),
            "background" => (t!("Background"), look.paper),
            "header" => (t!("Header"), look.on(look::Part::Header, look::Part::HeaderTitle).paper),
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

    fn phone_theme_list(
        &mut self,
        look: &Look,
        screen: &Screen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PhonePage {
        let settings = self.store.get();
        let enabled = &settings.themes.enabled;
        let mut parts = self.phone_theme_notes(look, screen);
        let colors = ["accent", "background", "header", "text"].map(|key| self.phone_color_line(key, look));
        let css = Line::open("QuickCSS", |app, _, cx| app.phone_open_part(Part::Css, cx));
        let css = css.about(t!("Your own rules, on top of the theme."));
        let lines = colors.into_iter().chain([self.phone_scale_line(), css]).collect();
        parts.push(
            self.phone_group_title(t!("Appearance"), look, screen)
                .into_any_element(),
        );
        parts.extend(self.phone_draw_lines("look", lines, look, screen, cx));
        parts.push(self.phone_group_title(t!("Installed"), look, screen).into_any_element());
        let app = "Kasafin";
        // They are in the group above.
        let second = if self.styles.has_quick_css() {
            t!("Your own rules are still on.")
        } else {
            t!("By Kasafin")
        };
        let none = self.phone_theme_line(KASAFIN, [app, second], [self.styles.is_kasafin(), false], look, screen);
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
                    Some(source) => app.styles.choose(source),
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
                app.styles.choose(&source);
                cx.notify();
            }));
            parts.push(line.into_any_element());
        }
        let line = self.phone_reload_line(t!("Themes"), screen, cx);
        let shown = self.styles.enabled();
        self.phone_page_with_theme(line, shown, parts, screen, window, cx)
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
            .aria_label(if second.is_empty() {
                name.to_owned()
            } else {
                format!("{name}, {second}")
            })
            .aria_selected(is_on)
            .flex_none()
            .min_h(side(if second.is_empty() { VARIANT } else { THEME }))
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
                    .children((!second.is_empty()).then(|| {
                        let second = second.to_owned();
                        words(side(13.), 1.35).text_color(look.low()).child(second)
                    })),
            )
            .children(end.map(|end| div().flex_none().child(end)))
    }

    /// The page of a theme: its variants and what can be added to it.
    fn phone_theme(
        &mut self,
        id: &str,
        look: &Look,
        screen: &Screen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PhonePage {
        let side = |side: f32| screen.dp(side);
        let theme = shown()
            .find(|theme| theme.id == id)
            .expect("the page asks for a theme of the list");
        let enabled = self.styles.enabled();
        let mut parts = Vec::new();
        let author = div()
            .px(side(16.))
            .py(side(4.))
            .text_size(side(13.))
            .text_color(look.low());
        let author = author.child(t!("By %{author}", author = theme.author));
        parts.push(author.into_any_element());
        parts.extend(self.phone_theme_notes(look, screen));
        if !theme.variants.is_empty() {
            let title = self.phone_group_title(t!("Variants"), look, screen);
            parts.push(title.into_any_element());
        }
        parts.extend(theme.variants.iter().map(|variant| {
            let source = theme.source(variant);
            let is_on = enabled.contains(&source);
            let line = self.phone_theme_line(&source, [&variant.name, ""], [is_on, false], look, screen);
            let line = line.on_click(cx.listener(move |app, _, _, cx| {
                app.styles.choose(&source);
                cx.notify();
            }));
            line.into_any_element()
        }));
        if !theme.addons.is_empty() {
            let title = self.phone_group_title(t!("Add-ons"), look, screen);
            parts.push(title.into_any_element());
        }
        let lines = theme.addons.iter().map(|addon| {
            let source = theme.source(addon);
            let is_on = enabled.contains(&source);
            let choose = move |app: &mut Self, _: &mut Window, _: &mut Context<Self>| app.styles.choose(&source);
            Line::switch(addon.name.clone(), is_on, choose)
        });
        parts.extend(self.phone_draw_lines("addons", lines.collect(), look, screen, cx));
        let line = self.phone_reload_line(theme.name.clone(), screen, cx);
        let shown = shown_themes(&enabled, Some(theme), None);
        self.phone_page_with_theme(line, shown, parts, screen, window, cx)
    }

    /// A list with the small phones that show these themes. They stay where they are while the list moves: above it on an
    /// upright phone, and beside it on a wide screen.
    fn phone_page_with_theme(
        &mut self,
        line: Top,
        themes: Vec<String>,
        parts: Vec<AnyElement>,
        screen: &Screen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PhonePage {
        let side = |side: f32| screen.dp(side);
        let look = &self.phone_look();
        let page = screen.page();
        let margin = side(screen.margin());
        let is_beside = screen.has_rail();
        let room = if is_beside {
            let width = (page.size.width * BESIDE).min(side(WIDEST)) - margin * 1.5;
            size(width, page.size.height - screen.room() - side(12.) - screen.end())
        } else {
            size(page.size.width - margin * 2., screen.size.height * MOST - side(16.))
        };
        let (small, area) = self.phone_small_pages(themes, room, look, screen, window, cx);
        // They go up with the line at the top.
        let top = screen.room() - self.phone_line_settled(screen);
        let small = div().absolute().left_0().top(top).occlude().child(small.pt(side(4.)));
        let list = div()
            .id(("themes", self.generation.load(Ordering::Relaxed)))
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .pb(screen.end());
        let (small, list) = if is_beside {
            let beside = area.width + margin * 1.5;
            (small.pl(margin), list.pl(beside).pt(screen.room() + side(4.)))
        } else {
            let ground = self.phone_ground(point(page.left(), top), screen);
            let small = div()
                .absolute()
                .left_0()
                .right_0()
                .top(top)
                // The lines go away below it.
                .occlude()
                .child(ground)
                .child(small.relative().top_0());
            (small.pb(side(12.)), list.pt(screen.room() + area.height + side(16.)))
        };
        let parts = div().w_full().px(side(screen.margin() - 16.)).children(parts);
        PhonePage {
            line: Some(line),
            content: div()
                .relative()
                .size_full()
                .child(list.child(parts))
                .child(small)
                .into_any_element(),
        }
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
