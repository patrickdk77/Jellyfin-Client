//! The page of the themes on a desktop: the list at the side, and what belongs to the theme that is open there.
use super::*;
use crate::ui::{button, main_button};
use gpui_kit::component::{
    color_picker::{ColorPickerEvent, ColorPickerState, ColorSelect},
    input::Textarea,
    switch::Switch,
};
use jfc_core::themes::catalog;
use look::Form;
use preview::{KASAFIN, shown_themes};

/// What can be chosen on the page of a theme.
struct Choice {
    /// What the settings call it. `None` is the look of the app itself.
    source: Option<String>,
    name: String,
    is_on: bool,
    /// Only one of them can be on.
    is_variant: bool,
}

impl Desktop {
    pub(super) fn themes_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let enabled = self.styles.enabled();
        let width = phone::page_width(window) / window.rem_size() * 16.;
        let compact = width < 800.;
        let stacked = width < 580.;
        let selected = self.styles.selected().to_owned();
        let menu = self.themes_menu(&enabled, &selected, compact, stacked, cx);
        let theme = catalog::themes().iter().find(|theme| theme.id == selected);
        let name = match (theme, selected.as_str()) {
            (Some(theme), _) => theme.name.as_str(),
            (None, "appearance") => t!("Appearance"),
            (None, "css") => "QuickCSS",
            (None, KASAFIN) => "Kasafin",
            (None, _) => t!("Local themes"),
        };
        let mut heading = div().flex().items_center().gap_2().mb_4().flex_wrap().child(headed(
            Part::FormHeading,
            div().flex_1().text_2xl(),
            name,
        ));
        if selected == "css" {
            heading = heading.child(main_button("apply", t!("Apply"), 0x007fa9).on_click(cx.listener(
                |app, _, _, cx| {
                    app.styles.apply_css(cx);
                    cx.notify();
                },
            )));
        } else if selected != "appearance" && selected != KASAFIN {
            if theme.is_none() && !cfg!(mobile) {
                heading = heading.child(
                    button("folder", t!("Open folder"))
                        .on_click(cx.listener(|app, _, _, cx| cx.open_with_system(&app.styles.themes_dir()))),
                );
            }
            let is_loading = self.styles.is_loading();
            let label = if is_loading { t!("Loading...") } else { t!("Refresh") };
            heading = heading.child(button("refresh", label).on_click(cx.listener(|app, _, _, cx| {
                app.styles.refresh(cx);
                cx.notify();
            })));
        }
        // The small pages stay above the choices, however many there are.
        let shown = match selected.as_str() {
            "appearance" => Some(enabled.clone()),
            "css" => None,
            KASAFIN => Some(Vec::new()),
            _ => Some(shown_themes(&enabled, theme, self.styles.pointed())),
        };
        let viewport = window.viewport_size();
        let list = window.rem_size() * if stacked { 0. } else { if compact { 10.4 } else { 14.6 } };
        let room = size(
            phone::page_width(window) - list - window.rem_size() * 2.5,
            viewport.height * 0.42,
        );
        let above = div().flex_none().px_5().pt_5().child(heading);
        let author = theme
            .map(|theme| theme.author.as_str())
            .or((selected == KASAFIN).then_some("Kasafin"));
        let above = above.children(author.map(|author| {
            let author = t!("By %{author}", author = author);
            div().text_sm().opacity(faint(0.75)).mb_3().child(author)
        }));
        let above = above.children(shown.map(|shown| self.small_pages(shown, room, Form::Desktop, window, cx)));
        let mut pane = div()
            .id(SharedString::from(format!("theme-{selected}")))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .px_5()
            .pt_3()
            .pb_5();
        match (theme, selected.as_str()) {
            (Some(theme), _) => {
                let choice = |is_variant: bool| {
                    let enabled = &enabled;
                    move |v: &catalog::Variant| Choice {
                        is_on: enabled.contains(&theme.source(v)),
                        source: Some(theme.source(v)),
                        name: v.name.clone(),
                        is_variant,
                    }
                };
                let variants = theme.variants.iter().map(choice(true)).collect();
                let addons = theme.addons.iter().map(choice(false)).collect();
                pane = pane.children(Self::theme_choices(texts!("Variants"), variants, compact, cx));
                pane = pane.children(Self::theme_choices(texts!("Add-ons"), addons, compact, cx));
            }
            (None, "appearance") => pane = self.appearance(pane, window, cx),
            (None, "css") => {
                let height = (viewport.height - px(200.) * self.styles.scale).max(px(160.) * self.styles.scale);
                pane = pane.child(Part::Field.on(Textarea::new(self.styles.editor())).h(height));
            }
            (None, KASAFIN) => {
                let own = Choice {
                    source: None,
                    name: "Kasafin".into(),
                    is_on: self.styles.is_kasafin(),
                    is_variant: true,
                };
                pane = pane.children(Self::theme_choices(texts!("Variants"), vec![own], compact, cx));
                if self.styles.has_quick_css() {
                    let open = button("open-css", "QuickCSS").on_click(cx.listener(|app, _, _, cx| {
                        app.styles.select("css");
                        app.scroll = Default::default();
                        cx.notify();
                    }));
                    let text = div()
                        .flex_1()
                        .min_w(rems(12.))
                        .child(t!("Your own rules are still on."));
                    pane = pane.child(div().flex().flex_wrap().items_center().gap_3().child(text).child(open));
                }
            }
            _ => {
                let choice = |theme: &jfc_core::themes::ThemeInfo| Choice {
                    is_on: enabled.contains(&theme.source),
                    source: Some(theme.source.clone()),
                    name: theme.name.clone(),
                    is_variant: false,
                };
                let local: Vec<_> = self.styles.local().iter().map(choice).collect();
                if local.is_empty() {
                    pane = pane.child(t!("No local themes"));
                }
                pane = pane.children(Self::theme_choices(texts!("Installed"), local, compact, cx));
            }
        }
        let mut problems = self.styles.problems();
        let own = self.styles.trial_problems().into_iter();
        problems.extend(own.filter(|text| !problems.contains(text)).collect::<Vec<_>>());
        pane = pane.children(
            problems
                .into_iter()
                .map(|e| div().mt_3().text_color(signal(0xffaaaa)).child(e)),
        );
        let page = div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .child(above)
            .child(pane);
        div()
            .size_full()
            .flex()
            .when(stacked, |d| d.flex_col())
            .child(menu)
            .child(page)
            .into_any_element()
    }

    /// The list of the themes, with a mark at the ones that are on.
    fn themes_menu(
        &self,
        enabled: &[String],
        selected: &str,
        compact: bool,
        stacked: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let mut menu = Part::Drawer
            .on(div().bg(panel_veil(0x00000030)))
            .id("catalog")
            .track_scroll(self.styles.list())
            .h_full()
            .when(!stacked, |m| m.overflow_y_scroll())
            .w(px(if compact { 166. } else { 234. }) * self.styles.scale)
            .when(stacked, |m| {
                m.w_full()
                    .h(rems(3.5))
                    .flex()
                    .overflow_x_scroll()
                    .restrict_scroll_to_axis()
                    .p_1()
            })
            .flex_shrink_0()
            .p_3();
        let entries = [
            ("appearance", t!("Appearance")),
            ("css", "QuickCSS"),
            ("local", t!("Local themes")),
            (KASAFIN, "Kasafin"),
        ];
        let themes = catalog::themes().iter();
        let themes = themes.filter(|theme| !theme.variants.is_empty() || !theme.addons.is_empty());
        for (id, name) in entries
            .into_iter()
            .chain(themes.map(|theme| (theme.id.as_str(), theme.name.as_str())))
        {
            let is_on = |source: &String| match catalog::find(source) {
                Some((theme, _)) => theme.id == id,
                None => id == "local" && self.styles.local().iter().any(|theme| theme.source == *source),
            };
            let active = enabled.iter().any(is_on) || (id == KASAFIN && self.styles.is_kasafin());
            let is_open = id == selected;
            let part = if is_open { Part::DrawerLineOn } else { Part::DrawerLine };
            let mark = if is_open {
                part.at(Place::Home).ink(0x36c9ff)
            } else {
                accent_ink(0x36c9ff)
            };
            let line = div().rounded_md();
            let line = part.dress(if is_open { line.bg(veil(0xffffff22)) } else { line });
            menu = menu.child(
                line.id(id)
                    .flex()
                    .items_center()
                    .px_3()
                    .py_2()
                    .mb_1()
                    .cursor_pointer()
                    .when(stacked, |d| d.flex_shrink_0().whitespace_nowrap().mb_0().gap_1())
                    .hover(|d| part.hover(d.bg(veil(0xffffff18))))
                    .child(div().flex_1().text_sm().child(name))
                    .when(active, |d| d.child(div().size_2().rounded_full().bg(mark)))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.styles.select(id);
                        app.scroll = Default::default();
                        cx.notify();
                    })),
            );
        }
        menu
    }

    fn theme_choices(title: &'static str, choices: Vec<Choice>, compact: bool, cx: &mut Context<Self>) -> Option<Div> {
        if choices.is_empty() {
            return None;
        }
        let columns = if compact || choices.len() == 1 { 1 } else { 2 };
        let lines = choices.into_iter().map(|choice| {
            let Choice {
                source,
                name,
                is_on,
                is_variant,
            } = choice;
            let id = source.clone().unwrap_or_else(|| KASAFIN.to_owned());
            let pointed = source.clone();
            div()
                .id(SharedString::from(id))
                .flex()
                .items_center()
                .gap_3()
                .cursor_pointer()
                .p_3()
                .rounded_lg()
                .border_1()
                .border_color(if is_on { accent(0x38bdec) } else { veil(0xffffff18) })
                .bg(if is_on {
                    accent_veil(0x008ab532)
                } else {
                    veil(0xffffff09)
                })
                .hover(|d| d.bg(veil(0xffffff18)))
                .child(
                    div()
                        .size_4()
                        .flex_shrink_0()
                        .rounded_sm()
                        .when(is_variant, |d| d.rounded_full())
                        .border_1()
                        .border_color(veil(0xffffff77))
                        .when(is_on, |d| d.bg(accent(0x20b5ee))),
                )
                .child(div().text_sm().child(name))
                .on_hover(cx.listener(move |app, is_here: &bool, _, cx| {
                    if app.styles.point(pointed.as_deref(), *is_here) {
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |app, _, _, cx| {
                    match &source {
                        Some(source) => app.styles.choose(source),
                        None => app.styles.choose_none(),
                    }
                    cx.notify();
                }))
        });
        let title = div().mt_2().mb_2().font_weight(FontWeight::SEMIBOLD).child(t(title));
        let list = div().grid().grid_cols(columns).gap_2().mb_3().children(lines);
        Some(div().child(title).child(list))
    }

    /// The size of everything and the colors that the user can change.
    fn appearance(&mut self, pane: Stateful<Div>, window: &mut Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let settings = self.store.get();
        let scale = interface_scale(&settings.ui, window.viewport_size());
        let step = |id: &'static str, label: &'static str, step: i16, cx: &mut Context<Self>| {
            button(id, label).on_click(cx.listener(move |app, _, window, cx| app.change_scale(step, window, cx)))
        };
        let mut pane = pane.child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .mb_5()
                .child(div().flex_1().min_w(rems(7.)).child(t!("Interface scale")))
                .child(
                    Switch::new("auto-scale")
                        .label(t!("Auto"))
                        .checked(settings.ui.auto_scale)
                        .on_click(cx.listener(|app, auto, window, cx| {
                            app.store.update(|s| s.ui.auto_scale = *auto);
                            apply_scale(&app.store.get().ui, window, cx);
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(step("smaller", "-", -10, cx))
                        .child(div().w(rems(3.5)).text_center().child(percent(scale)))
                        .child(step("larger", "+", 10, cx))
                        .child(step("reset-scale", t!("Reset"), 0, cx)),
                ),
        );
        let name = self.styles.active_name();
        pane = pane.child(headed(
            Part::FormHeading,
            div().text_lg().mb_2(),
            t!("%{theme} colors", theme = name),
        ));
        for (key, label) in [
            ("background", texts!("Background")),
            ("header", texts!("Header")),
            ("accent", texts!("Accent")),
            ("text", texts!("Text")),
        ] {
            let value = self.styles.custom_color(key);
            let state = self
                .styles
                .pickers
                .entry(key)
                .or_insert_with(|| {
                    let state = cx.new(|cx| {
                        let picker = ColorPickerState::new(window, cx);
                        if let Some(color) = value {
                            picker.default_value(color)
                        } else {
                            picker
                        }
                    });
                    cx.subscribe(&state, move |app, _, event: &ColorPickerEvent, cx| {
                        let ColorPickerEvent::Change(color) = event;
                        app.styles.set_color(key, color.map(Rgba::from));
                        cx.notify();
                    })
                    .detach();
                    state
                })
                .clone();
            pane = pane.child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .py_2()
                    .items_center()
                    .child(div().flex_1().min_w(rems(6.)).child(t(label)))
                    .child(
                        div()
                            .w(rems(11.))
                            .max_w_full()
                            .child(ColorSelect::new(&state).placeholder(t!("Theme"))),
                    )
                    .child(
                        button(key, t!("Reset")).on_click(cx.listener(move |app, _, window, cx| {
                            app.styles.set_color(key, None);
                            state.update(cx, |s, cx| s.clear_value(window, cx));
                            cx.notify();
                        })),
                    ),
            );
        }
        pane
    }
}
