use super::{
    Desktop, is_tv,
    phone::{self, is_phone},
};
use gpui_kit::{
    component::{
        color_picker::{ColorPickerEvent, ColorPickerState, ColorSelect},
        input::{Textarea, TextareaState},
        switch::Switch,
    },
    prelude::*,
    *,
};
use jfc_core::{
    store::Store,
    themes::{self, ThemeStore, catalog},
};
use jfc_css as css;
use jfc_text::{t, texts};
use std::{cell::RefCell, sync::Arc, time::Duration};

pub struct Styles {
    store: Store,
    themes: ThemeStore,
    editor: Entity<TextareaState>,
    engine: css::Engine,
    cache: RefCell<css::StyleCache>,
    native: RefCell<std::collections::HashMap<(&'static str, css::State, bool), StyleRefinement>>,
    styled: bool,
    env: css::Env,
    plugins: Vec<String>,
    dirty: bool,
    compiling: bool,
    error: Option<String>,
    local: Vec<themes::ThemeInfo>,
    selected: String,
    /// How far the list of the themes is scrolled.
    list: ScrollHandle,
    preview: Option<(String, Option<Arc<Image>>)>,
    pub(super) pickers: std::collections::HashMap<&'static str, Entity<ColorPickerState>>,
    active: String,
    pub elegant: bool,
    pub scale: f32,
    /// Another number after every change of the theme.
    pub revision: usize,
}

impl Styles {
    pub fn new(store: Store, window: &mut Window, cx: &mut Context<Desktop>) -> std::io::Result<Self> {
        let themes = ThemeStore::open(store.dir(), store.get().themes.clone())?;
        let editor = cx.new(|cx| TextareaState::new(window, cx).default_value(themes.quick_css()));
        let updates = themes.subscribe();
        cx.spawn(async move |this, cx| {
            while updates.recv_async().await.is_ok() {
                if this
                    .update(cx, |app, cx| {
                        app.styles.dirty = true;
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        Ok(Self {
            selected: store
                .get()
                .themes
                .enabled
                .iter()
                .find_map(|s| catalog::find(s))
                .map_or_else(|| "abyss".into(), |(t, _)| t.id.clone()),
            list: Default::default(),
            preview: None,
            active: String::new(),
            pickers: Default::default(),
            scale: 1.,
            revision: 0,
            elegant: false,
            store,
            themes,
            editor,
            engine: css::Engine::compile(&[]),
            cache: RefCell::default(),
            native: Default::default(),
            styled: false,
            env: css::Env::default(),
            plugins: vec![],
            dirty: true,
            compiling: false,
            error: None,
            local: vec![],
        })
    }

    pub fn set_plugins(&mut self, css: Vec<String>) {
        if self.plugins != css {
            self.plugins = css;
            self.dirty = true;
        }
    }

    pub fn frame(&mut self, window: &Window, cx: &mut Context<Desktop>) {
        let size = window.viewport_size();
        let previous = (self.env, self.scale);
        self.scale = window.rem_size() / px(16.);
        self.env.width = f32::from(size.width) / self.scale;
        self.env.height = f32::from(size.height) / self.scale;
        if previous != (self.env, self.scale) {
            self.native.get_mut().clear();
        }
        if !self.dirty || self.compiling {
            return;
        }
        let settings = self.store.get();
        let active = settings
            .themes
            .enabled
            .iter()
            .find(|source| catalog::find(source).is_none_or(|(theme, v)| theme.variants.contains(v)))
            .map_or("default", String::as_str);
        if self.active != active {
            self.active = active.into();
            self.pickers.clear();
        }
        self.elegant = active == "catalog:elegantfin/ElegantFin";
        self.dirty = false;
        self.compiling = true;
        let themes = self.themes.clone();
        let plugins = self.plugins.clone();
        let elegant = self.elegant;
        let env = self.env;
        let task = cx.background_executor().spawn(async move {
            let loaded = themes.styles();
            let mut sheets = vec![css::Sheet {
                css: "html {color:white}",
                origin: css::Origin::Base,
                ..Default::default()
            }];
            let mut quick = Vec::new();
            for sheet in &loaded.sheets {
                let mut src = css::Sheet {
                    css: &sheet.css,
                    base_url: sheet.base_url.as_deref(),
                    ..Default::default()
                };
                if sheet.origin == themes::Origin::QuickCss {
                    src.origin = css::Origin::User;
                    quick.push(src);
                } else {
                    sheets.push(src);
                }
            }
            if elegant {
                sheets.push(css::Sheet {
                    css: ".skinHeader .emby-tab-button-active, #itemDetailPage .btnPlay { background: #e0e6ed !important; color: #121926 !important; border-color: transparent !important; }",
                    ..Default::default()
                });
            }
            sheets.extend(plugins.iter().map(|css| css::Sheet {
                css,
                origin: css::Origin::Plugin,
                ..Default::default()
            }));
            sheets.extend(quick);
            let engine = css::Engine::compile(&sheets);
            let tokens = engine.root_variables(&env);
            (engine, themes.local_themes(), tokens,sheets.len()>1)
        });
        cx.spawn(async move |this, cx| {
            let (engine, local, tokens, styled) = task.await;
            let _ = this.update(cx, |app, cx| {
                app.plugins.engine.post(jfc_plugins::Event::ThemeChanged { tokens });
                app.styles.native.get_mut().clear();
                app.styles.styled = styled;
                app.styles.revision += 1;
                app.styles.engine = engine;
                app.styles.local = local;
                app.styles.compiling = false;
                cx.notify();
            });
        })
        .detach();
    }

    pub fn set_color(&self, key: &str, color: Option<Rgba>) {
        self.store.update(|s| {
            let colors = s.ui.theme_colors.entry(self.active.clone()).or_default();
            if let Some(color) = color {
                let channels = [color.r, color.g, color.b, color.a].map(|channel| (channel * 255.).round() as u8);
                colors.insert(key.into(), u32::from_be_bytes(channels));
            } else {
                colors.remove(key);
            }
        });
    }

    pub fn custom_color(&self, key: &str) -> Option<Rgba> {
        self.store
            .get()
            .ui
            .theme_colors
            .get(&self.active)?
            .get(key)
            .copied()
            .map(rgba)
    }

    pub fn accent<T: Styled>(&self, el: T) -> T {
        let Some(accent) = self.custom_color("accent") else {
            return el;
        };
        let light = 0.299 * accent.r + 0.587 * accent.g + 0.114 * accent.b > 0.58;
        el.bg(accent).text_color(if light { black() } else { white() })
    }

    pub fn apply<T: Styled>(&self, el: T, classes: &'static str) -> T {
        self.apply_state(el, classes, css::State::default())
    }

    pub fn apply_state<T: Styled>(&self, el: T, classes: &'static str, state: css::State) -> T {
        self.refine(el, classes, state, true)
    }

    /// Takes the colors, fonts, corners, borders and shadows of a theme, but nothing that moves the element or changes
    /// its size.
    pub fn look<T: Styled>(&self, el: T, classes: &'static str) -> T {
        self.refine(el, classes, css::State::default(), false)
    }

    /// The color of the text and the one behind everything.
    pub fn page_colors(&self) -> (Hsla, Hsla) {
        let page = self.look(StyleRefinement::default(), "backgroundContainer");
        let paper = page.background.as_ref().and_then(|fill| fill.color());
        let paper = paper.and_then(|color| color.as_solid()).filter(|color| color.a == 1.);
        let text = self.custom_color("text").map(Hsla::from).or(page.text.color);
        let paper = self.custom_color("background").map(Hsla::from).or(paper);
        (
            text.unwrap_or(rgb(0xf6f6f6).into()),
            paper.unwrap_or(rgb(0x101010).into()),
        )
    }

    /// Whether the page has the same color everywhere.
    pub fn has_plain_page(&self) -> bool {
        let page = self.look(StyleRefinement::default(), "backgroundContainer");
        let fill = page.background.as_ref().and_then(|fill| fill.color());
        self.custom_color("background").is_some() || fill.is_none_or(|fill| fill.as_solid().is_some())
    }

    fn refine<T: Styled>(&self, mut el: T, classes: &'static str, state: css::State, is_placed: bool) -> T {
        if !self.styled {
            return el;
        }
        let mut native = self.native.borrow_mut();
        let refinement = native.entry((classes, state, is_placed)).or_insert_with(|| {
            let mut el = StyleRefinement::default();
            let mut cache = self.cache.borrow_mut();
            let mut walker = css::Walker::new(&self.engine, &self.env, &mut cache);
            let root = walker.enter(
                &css::ElementInfo {
                    tag: "html",
                    classes: &[form(), "size-large"],
                    ..Default::default()
                },
                css::SiblingInfo::ONLY,
            );
            let body = walker.enter(
                &css::ElementInfo {
                    tag: "body",
                    classes: &[],
                    ..Default::default()
                },
                css::SiblingInfo::ONLY,
            );
            let mut style = body.clone();
            for node in classes.split('>') {
                let words = || node.split_ascii_whitespace();
                let classes: Vec<_> = words().filter(|s| !s.starts_with(['#', '<'])).collect();
                let id = words().find_map(|s| s.strip_prefix('#')).unwrap_or("");
                let tag = words().find_map(|s| s.strip_prefix('<'));
                style = walker.enter(
                    &css::ElementInfo {
                        tag: tag.unwrap_or(
                            if classes
                                .iter()
                                .any(|c| matches!(*c, "emby-tab-button" | "button-submit" | "emby-button"))
                            {
                                "button"
                            } else {
                                "div"
                            },
                        ),
                        state,
                        id,
                        classes: &classes,
                        ..Default::default()
                    },
                    css::SiblingInfo::ONLY,
                );
            }
            let s = &*style;
            let scaled = |n: f32| px(n * self.scale);
            if is_placed {
                if s.display == css::Display::None || s.visibility != css::Visibility::Visible {
                    return el.hidden();
                }
                el = layout(el, s, self.scale);
            }
            if s.color != css::Rgba::new(1., 1., 1., 1.) {
                el = el.text_color(color(s.color))
            }
            if let Some(family) = s.font_family.first() {
                el = el.font_family(family.to_string());
            }
            if is_placed && s.font_size != 16. {
                el = el.text_size(scaled(s.font_size))
            }
            if s.font_weight != 400. {
                el = el.font_weight(FontWeight(s.font_weight))
            }
            if is_placed && s.opacity != 1. {
                el = el.opacity(s.opacity)
            }
            let mut background = s;
            if classes == "backgroundContainer" {
                for ancestor in [&*body, &*root] {
                    if background.background_color.a == 0. && background.background_image.is_empty() {
                        background = ancestor;
                    }
                }
            }
            if background.background_color.a > 0. {
                el = el.bg(color(background.background_color))
            }
            if let Some(css::Image::LinearGradient { angle, stops, .. }) = background.background_image.first()
                && let [first, .., last] = stops.as_slice()
            {
                el = el.bg(linear_gradient(
                    angle.degrees(1., 1.),
                    linear_color_stop(
                        color(first.color),
                        first.position.and_then(|p| p.resolve(1.)).unwrap_or(0.).clamp(0., 1.),
                    ),
                    linear_color_stop(
                        color(last.color),
                        last.position.and_then(|p| p.resolve(1.)).unwrap_or(1.).clamp(0., 1.),
                    ),
                ));
            }
            let r = s.border_radius;
            if [r.top_left, r.top_right, r.bottom_right, r.bottom_left]
                .iter()
                .any(|v| *v != css::Length::ZERO)
            {
                el = el
                    .rounded_tl(scaled(r.top_left.resolve(100.).unwrap_or_default()))
                    .rounded_tr(scaled(r.top_right.resolve(100.).unwrap_or_default()))
                    .rounded_bl(scaled(r.bottom_left.resolve(100.).unwrap_or_default()))
                    .rounded_br(scaled(r.bottom_right.resolve(100.).unwrap_or_default()));
            }
            if s.border_style.top != css::LineStyle::None {
                el = el
                    .border_color(color(s.border_color.top))
                    .border_t(scaled(s.border_width.top));
            }
            if s.border_style.right != css::LineStyle::None {
                el = el
                    .border_color(color(s.border_color.right))
                    .border_r(scaled(s.border_width.right));
            }
            if s.border_style.bottom != css::LineStyle::None {
                el = el
                    .border_color(color(s.border_color.bottom))
                    .border_b(scaled(s.border_width.bottom));
            }
            if s.border_style.left != css::LineStyle::None {
                el = el
                    .border_color(color(s.border_color.left))
                    .border_l(scaled(s.border_width.left));
            }
            if !s.box_shadow.is_empty() {
                el.style().box_shadow = Some(
                    s.box_shadow
                        .iter()
                        .map(|shadow| BoxShadow {
                            offset: point(scaled(shadow.x), scaled(shadow.y)),
                            blur_radius: scaled(shadow.blur),
                            spread_radius: scaled(shadow.spread),
                            color: color(shadow.color),
                            inset: shadow.inset,
                        })
                        .collect(),
                );
            }
            if !s.effects.backdrop_filter.is_empty() {
                el = el.backdrop_filter(backdrop(&s.effects.backdrop_filter, self.scale))
            }
            el
        });
        el.style().refine(refinement);
        el
    }

    /// Turns a theme, an addition to one or a file on or off. `variants` is the theme if only one of them can be on.
    pub fn choose(&self, variants: Option<&themes::catalog::CatalogTheme>, source: &str) {
        self.store.update(|settings| {
            let list = &mut settings.themes.enabled;
            let is_on = list.iter().any(|s| s == source);
            if variants.is_some() {
                list.retain(|s| {
                    catalog::find(s).is_none_or(|(t, v)| !is_on && Some(t) == variants && t.addons.contains(v))
                });
                if !is_on {
                    list.insert(0, source.to_owned());
                }
            } else if is_on {
                list.retain(|s| s != source);
            } else {
                list.push(source.to_owned());
            }
        });
        self.themes.configure(self.store.get().themes.clone());
    }

    /// Turns every theme off, so that the app looks as it does without one.
    pub fn choose_none(&self) {
        self.store.update(|settings| settings.themes.enabled.clear());
        self.themes.configure(self.store.get().themes.clone());
    }

    /// Loads the themes from the Internet again.
    pub fn refresh(&mut self, cx: &mut App) {
        if let Some((_, Some(old))) = self.preview.take() {
            old.remove_asset(cx);
        }
        self.themes.refresh();
        self.dirty = true;
    }

    /// Uses what is in the editor.
    pub fn apply_css(&mut self, cx: &App) {
        self.error = self
            .themes
            .set_quick_css(&self.editor.read(cx).value())
            .err()
            .map(|e| e.to_string());
    }

    /// The picture of a theme, which is loaded when it is asked for the first time.
    pub fn preview(&mut self, theme: &catalog::CatalogTheme, cx: &mut Context<Desktop>) -> Option<Arc<Image>> {
        let url = theme.previews.first().and_then(|p| themes::normalize_link(p))?;
        if self.preview.as_ref().is_none_or(|(key, _)| key != &url) {
            if let Some((_, Some(old))) = self.preview.replace((url.clone(), None)) {
                old.remove_asset(cx);
            }
            let request = url.clone();
            let task = cx.background_spawn(async move {
                let agent: ureq::Agent = ureq::Agent::config_builder()
                    .https_only(true)
                    .tls_config(jfc_core::api::tls_config())
                    .timeout_global(Some(Duration::from_secs(12)))
                    .build()
                    .into();
                let bytes = agent
                    .get(&request)
                    .call()
                    .ok()?
                    .body_mut()
                    .with_config()
                    .limit(12 * 1024 * 1024)
                    .read_to_vec()
                    .ok()?;
                super::art_image(bytes)
            });
            cx.spawn(async move |this, cx| {
                let image = task.await;
                let _ = this.update(cx, |app, cx| {
                    if let Some((key, preview)) = &mut app.styles.preview
                        && *key == url
                    {
                        *preview = image;
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        self.preview.as_ref()?.1.clone()
    }

    /// The name of the theme whose colors can be changed.
    pub fn active_name(&self) -> &str {
        let local = || self.local.iter().find(|t| t.source == self.active);
        catalog::find(&self.active).map_or_else(
            || local().map_or(t!("Default"), |t| t.name.as_str()),
            |(_, v)| v.name.as_str(),
        )
    }

    /// What went wrong with the themes that are on.
    pub fn problems(&self) -> Vec<String> {
        let loaded = self.themes.styles();
        let problems = loaded.problems.iter().map(|p| format!("{}: {}", p.source, p.message));
        self.error.iter().cloned().chain(problems).collect()
    }

    pub fn editor(&self) -> &Entity<TextareaState> {
        &self.editor
    }

    pub fn local(&self) -> &[themes::ThemeInfo] {
        &self.local
    }

    pub fn is_loading(&self) -> bool {
        self.themes.styles().loading
    }

    pub fn view(&mut self, scroll: &ScrollHandle, window: &mut Window, cx: &mut Context<Desktop>) -> AnyElement {
        let loaded = self.themes.styles();
        let settings = self.store.get();
        let enabled = &settings.themes.enabled;
        let width = phone::page_width(window) / px(self.scale);
        let compact = width < 800.;
        let stacked = width < 580.;
        let mut menu = div()
            .id("catalog")
            .track_scroll(&self.list)
            .h_full()
            .when(!stacked, |m| m.overflow_y_scroll())
            .w(px(if compact { 166. } else { 234. }) * self.scale)
            .when(stacked, |m| {
                m.w_full()
                    .h(rems(3.5))
                    .flex()
                    .overflow_x_scroll()
                    .restrict_scroll_to_axis()
                    .p_1()
            })
            .flex_shrink_0()
            .p_3()
            .bg(rgba(0x00000030));
        let entries = [
            ("appearance", t!("Appearance")),
            ("css", "QuickCSS"),
            ("local", t!("Local themes")),
        ]
        .into_iter()
        .chain(
            catalog::themes()
                .iter()
                .filter(|t| !t.variants.is_empty() || !t.addons.is_empty())
                .map(|t| (t.id.as_str(), t.name.as_str())),
        );
        for (id, name) in entries {
            let active = enabled.iter().any(|s| {
                catalog::find(s).map_or_else(
                    || id == "local" && self.local.iter().any(|t| t.source == *s),
                    |(t, _)| t.id == id,
                )
            });
            menu = menu.child(
                div()
                    .id(id)
                    .flex()
                    .items_center()
                    .px_3()
                    .py_2()
                    .mb_1()
                    .rounded_md()
                    .cursor_pointer()
                    .when(stacked, |d| d.flex_shrink_0().whitespace_nowrap().mb_0().gap_1())
                    .when(id == self.selected, |d| d.bg(rgba(0xffffff22)))
                    .hover(|d| d.bg(rgba(0xffffff18)))
                    .child(div().flex_1().text_sm().child(name))
                    .when(active, |d| d.child(div().size_2().rounded_full().bg(rgb(0x36c9ff))))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.styles.selected = id.into();
                        app.scroll = Default::default();
                        cx.notify();
                    })),
            );
        }
        let theme = catalog::themes().iter().find(|t| t.id == self.selected);
        let mut pane = div()
            .id(SharedString::from(format!("theme-{}", self.selected)))
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .track_scroll(scroll)
            .p_5();
        let mut heading =
            div()
                .flex()
                .items_center()
                .gap_2()
                .mb_4()
                .flex_wrap()
                .child(div().flex_1().text_2xl().child(theme.map_or_else(
                    || {
                        if self.selected == "appearance" {
                            t!("Appearance")
                        } else if self.selected == "css" {
                            "QuickCSS"
                        } else {
                            t!("Local themes")
                        }
                    },
                    |t| t.name.as_str(),
                )));
        let mut sections = Vec::new();
        let mut preview = None;
        if self.selected == "appearance" {
            let scale = super::interface_scale(&settings.ui, window.viewport_size());
            pane = pane.child(heading).child(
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
                                super::apply_scale(&app.store.get().ui, window, cx);
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                super::ui::button("smaller", "-")
                                    .on_click(cx.listener(|app, _, window, cx| app.change_scale(-10, window, cx))),
                            )
                            .child(div().w(rems(3.5)).text_center().child(super::percent(scale)))
                            .child(
                                super::ui::button("larger", "+")
                                    .on_click(cx.listener(|app, _, window, cx| app.change_scale(10, window, cx))),
                            )
                            .child(
                                super::ui::button("reset-scale", t!("Reset"))
                                    .on_click(cx.listener(|app, _, window, cx| app.change_scale(0, window, cx))),
                            ),
                    ),
            );
            let name = self.active_name();
            pane = pane.child(div().text_lg().mb_2().child(t!("%{theme} colors", theme = name)));
            for (key, label) in [
                ("background", texts!("Background")),
                ("header", texts!("Header")),
                ("accent", texts!("Accent")),
                ("text", texts!("Text")),
            ] {
                let value = self.custom_color(key);
                let state = self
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
                            super::ui::button(key, t!("Reset")).on_click(cx.listener(move |app, _, window, cx| {
                                app.styles.set_color(key, None);
                                state.update(cx, |s, cx| s.clear_value(window, cx));
                                cx.notify();
                            })),
                        ),
                );
            }
        } else if self.selected == "css" {
            heading = heading.child(
                super::ui::button("apply", t!("Apply"))
                    .bg(rgb(0x007fa9))
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.styles.apply_css(cx);
                        cx.notify();
                    })),
            );
            pane = pane.child(heading).child(
                Textarea::new(&self.editor)
                    .h((window.viewport_size().height - px(200.) * self.scale).max(px(160.) * self.scale)),
            );
        } else {
            if theme.is_none() && !cfg!(mobile) {
                heading = heading.child(
                    super::ui::button("folder", t!("Open folder"))
                        .on_click(cx.listener(|app, _, _, cx| cx.open_with_system(&app.styles.themes.themes_dir()))),
                );
            }
            pane = pane.child(
                heading.child(
                    super::ui::button(
                        "refresh",
                        if loaded.loading {
                            t!("Loading...")
                        } else {
                            t!("Refresh")
                        },
                    )
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.styles.refresh(cx);
                        cx.notify();
                    })),
                ),
            );
            if let Some(t) = theme {
                pane = pane.child(
                    div()
                        .text_sm()
                        .opacity(0.75)
                        .mb_4()
                        .child(t!("By %{author}", author = t.author)),
                );
                if let Some(image) = self.preview(t, cx) {
                    preview = Some(
                        img(image.clone())
                            .w_full()
                            .h(px(if compact { 180. } else { 310. }) * self.scale)
                            .mt_5()
                            .rounded_lg()
                            .object_fit(ObjectFit::Contain),
                    );
                }
                for (title, choices) in [(texts!("Variants"), &t.variants), (texts!("Add-ons"), &t.addons)] {
                    sections.push((
                        title,
                        choices
                            .iter()
                            .map(|v| (t.source(v), v.name.clone()))
                            .collect::<Vec<_>>(),
                    ));
                }
            } else {
                if self.local.is_empty() {
                    pane = pane.child(t!("No local themes"));
                }
                sections.push((
                    texts!("Installed"),
                    self.local.iter().map(|t| (t.source.clone(), t.name.clone())).collect(),
                ));
            }
        }
        for (title, choices) in sections {
            if choices.is_empty() {
                continue;
            }
            let base = title == "Variants";
            pane = pane
                .child(div().mt_5().mb_2().font_weight(FontWeight::SEMIBOLD).child(t(title)))
                .child(
                    div()
                        .grid()
                        .grid_cols(if compact || choices.len() == 1 { 1 } else { 2 })
                        .gap_2()
                        .children(choices.into_iter().map(|(source, label)| {
                            let active = enabled.contains(&source);
                            div()
                                .id(SharedString::from(source.clone()))
                                .flex()
                                .items_center()
                                .gap_3()
                                .cursor_pointer()
                                .p_3()
                                .rounded_lg()
                                .border_1()
                                .border_color(if active { rgb(0x38bdec) } else { rgba(0xffffff18) })
                                .bg(rgba(if active { 0x008ab532 } else { 0xffffff09 }))
                                .hover(|d| d.bg(rgba(0xffffff18)))
                                .child(
                                    div()
                                        .size_4()
                                        .flex_shrink_0()
                                        .rounded_sm()
                                        .when(base, |d| d.rounded_full())
                                        .border_1()
                                        .border_color(rgba(0xffffff77))
                                        .when(active, |d| d.bg(rgb(0x20b5ee))),
                                )
                                .child(div().text_sm().child(label))
                                .on_click(cx.listener(move |app, _, _, cx| {
                                    app.styles.choose(theme.filter(|_| base), &source);
                                    cx.notify();
                                }))
                        })),
                );
        }
        let problems = self.problems().into_iter();
        pane = pane
            .children(preview)
            .children(problems.map(|e| div().mt_3().text_color(rgb(0xffaaaa)).child(e)));
        div()
            .size_full()
            .flex()
            .when(stacked, |d| d.flex_col())
            .child(menu)
            .child(pane.min_h_0())
            .into_any_element()
    }
}
/// The class by which a theme tells a TV, a phone and a desktop apart.
fn form() -> &'static str {
    match (is_tv(), is_phone()) {
        (true, _) => "layout-tv",
        (_, true) => "layout-mobile",
        _ => "layout-desktop",
    }
}

fn layout<T: Styled>(mut el: T, s: &css::ComputedStyle, scale: f32) -> T {
    use css::Align;
    let length = |value: css::Length| -> Option<DefiniteLength> {
        match value {
            css::Length::Px(n) => Some(px(n * scale).into()),
            css::Length::Percent(p) => Some(relative(p / 100.)),
            css::Length::Calc { percent: 0., px: n } => Some(px(n * scale).into()),
            _ => None,
        }
    };
    el = match s.display {
        css::Display::Flex | css::Display::InlineFlex => el.flex(),
        css::Display::Grid | css::Display::InlineGrid => el.grid(),
        _ => el,
    };
    if matches!(s.display, css::Display::Grid | css::Display::InlineGrid) {
        let mut count = 0usize;
        for track in &s.grid_template_columns {
            count += match track {
                css::Track::Size(_) => 1,
                css::Track::Repeat(css::RepeatCount::Times(n), tracks) => (*n as usize).saturating_mul(tracks.len()),
                _ => 0,
            };
        }
        if count > 0 {
            el = el.grid_cols(count.min(128) as u16);
        }
    }
    el = match s.flex_direction {
        css::FlexDirection::Column => el.flex_col(),
        css::FlexDirection::ColumnReverse => el.flex_col_reverse(),
        css::FlexDirection::RowReverse => el.flex_row_reverse(),
        _ => el,
    };
    el = match s.flex_wrap {
        css::FlexWrap::Wrap => el.flex_wrap(),
        css::FlexWrap::WrapReverse => el.flex_wrap_reverse(),
        _ => el,
    };
    el = match s.align_items {
        Align::Center => el.items_center(),
        Align::Start | Align::FlexStart => el.items_start(),
        Align::End | Align::FlexEnd => el.items_end(),
        Align::Stretch => el.items_stretch(),
        Align::Baseline => el.items_baseline(),
        _ => el,
    };
    el = match s.justify_content {
        Align::Center => el.justify_center(),
        Align::Start | Align::FlexStart => el.justify_start(),
        Align::End | Align::FlexEnd => el.justify_end(),
        Align::SpaceBetween => el.justify_between(),
        Align::SpaceAround => el.justify_around(),
        Align::SpaceEvenly => el.justify_evenly(),
        _ => el,
    };
    if s.flex_grow != 0. {
        el = el.flex_grow(s.flex_grow);
    }
    if s.flex_shrink != 1. {
        el.style().flex_shrink = Some(s.flex_shrink);
    }
    if let Some(n) = length(s.width) {
        el = el.w(n);
    }
    if let Some(n) = length(s.height) {
        el = el.h(n);
    }
    if let Some(n) = length(s.min_width) {
        el = el.min_w(n);
    }
    if let Some(n) = length(s.min_height) {
        el = el.min_h(n);
    }
    if let Some(n) = length(s.max_width) {
        el = el.max_w(n);
    }
    if let Some(n) = length(s.max_height) {
        el = el.max_h(n);
    }
    let style = el.style();
    for (value, target) in [
        (s.margin.top, &mut style.margin.top),
        (s.margin.bottom, &mut style.margin.bottom),
        (s.margin.left, &mut style.margin.left),
        (s.margin.right, &mut style.margin.right),
    ] {
        if value != css::Length::ZERO
            && let Some(n) = length(value)
        {
            *target = Some(n.into());
        }
    }
    for (value, target) in [
        (s.padding.top, &mut style.padding.top),
        (s.padding.bottom, &mut style.padding.bottom),
        (s.padding.left, &mut style.padding.left),
        (s.padding.right, &mut style.padding.right),
        (s.column_gap, &mut style.gap.width),
        (s.row_gap, &mut style.gap.height),
    ] {
        if value != css::Length::ZERO
            && let Some(n) = length(value)
        {
            *target = Some(n);
        }
    }
    for (value, target) in [
        (s.overflow_x, &mut style.overflow.x),
        (s.overflow_y, &mut style.overflow.y),
    ] {
        match value {
            css::Overflow::Hidden => *target = Some(Overflow::Hidden),
            css::Overflow::Clip => *target = Some(Overflow::Clip),
            _ => {}
        }
    }
    el = match s.text_align {
        css::TextAlign::Center => el.text_center(),
        css::TextAlign::Right => el.text_right(),
        _ => el,
    };
    el = match s.line_height {
        css::LineHeight::Number(n) => el.line_height(px(s.font_size * n * scale)),
        css::LineHeight::Px(n) => el.line_height(px(n * scale)),
        _ => el,
    };
    if s.font_style != css::FontStyle::Normal {
        el = el.italic();
    }
    if s.text_decoration.underline {
        el = el.underline();
    }
    if s.text_decoration.line_through {
        el = el.line_through();
    }
    if s.white_space == css::WhiteSpace::NoWrap {
        el = el.whitespace_nowrap();
    }
    if s.text_overflow == css::TextOverflow::Ellipsis {
        el = el.text_ellipsis();
    }
    if let Some(lines) = s.line_clamp {
        el = el.line_clamp(lines as usize);
    }
    el
}

fn color(c: css::Rgba) -> Hsla {
    Rgba {
        r: c.r,
        g: c.g,
        b: c.b,
        a: c.a,
    }
    .into()
}

fn backdrop(filters: &[css::FilterFunction], scale: f32) -> BackdropFilter {
    use css::FilterFunction::*;
    let mut result = BackdropFilter::blur(px(0.));
    let luma = [0.213, 0.715, 0.072];
    for &filter in filters {
        let mut m = BackdropFilter::IDENTITY;
        match filter {
            Blur(radius) => {
                let prev: f32 = result.blur_radius.into();
                result.blur_radius = px(prev.hypot(radius * scale));
                continue;
            }
            Opacity(alpha) => m[18] = alpha,
            DropShadow(_) => continue,
            HueRotate(angle) => {
                let (sin, cos) = angle.to_radians().sin_cos();
                let rotation = [[-0.213, -0.715, 0.928], [0.143, 0.140, -0.283], [-0.787, 0.715, 0.072]];
                for i in 0..3 {
                    for j in 0..3 {
                        m[5 * i + j] = m[5 * i + j] * cos + luma[j] * (1. - cos) + rotation[i][j] * sin;
                    }
                }
            }
            Sepia(amount) => {
                let sepia = [[0.393, 0.769, 0.189], [0.349, 0.686, 0.168], [0.272, 0.534, 0.131]];
                for i in 0..3 {
                    for j in 0..3 {
                        m[5 * i + j] = m[5 * i + j] * (1. - amount) + sepia[i][j] * amount;
                    }
                }
            }
            Saturate(value) | Grayscale(value) => {
                let amount = if matches!(filter, Saturate(_)) {
                    value
                } else {
                    1. - value
                };
                for i in 0..3 {
                    for j in 0..3 {
                        m[5 * i + j] = m[5 * i + j] * amount + luma[j] * (1. - amount);
                    }
                }
            }
            Brightness(value) | Contrast(value) | Invert(value) => {
                for i in 0..3 {
                    m[6 * i] = if matches!(filter, Invert(_)) {
                        1. - 2. * value
                    } else {
                        value
                    };
                    m[5 * i + 4] = match filter {
                        Contrast(_) => (1. - value) * 0.5,
                        Invert(_) => value,
                        _ => 0.,
                    };
                }
            }
        }
        let previous = result.color_matrix;
        for i in 0..4 {
            for j in 0..5 {
                result.color_matrix[5 * i + j] = (0..4).map(|k| m[5 * i + k] * previous[5 * k + j]).sum::<f32>()
                    + if j == 4 { m[5 * i + 4] } else { 0. };
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::{backdrop, css, layout, px};
    use gpui_kit::{FlexDirection, StyleRefinement, TextAlign, relative};

    #[test]
    fn scaled_layout_keeps_percentages_relative() {
        let engine = css::Engine::compile(&[css::Sheet {
            css: ".card { display:flex; flex-direction:column; width:50%; padding:6px 10px; gap:4px; text-align:center; line-height:1.5 }",
            ..Default::default()
        }]);
        let mut cache = css::StyleCache::default();
        let env = css::Env::default();
        let mut walker = css::Walker::new(&engine, &env, &mut cache);
        let style = walker.enter(
            &css::ElementInfo {
                tag: "div",
                classes: &["card"],
                ..Default::default()
            },
            css::SiblingInfo::ONLY,
        );
        let native = layout(StyleRefinement::default(), &style, 1.5);
        assert_eq!(native.size.width, Some(relative(0.5).into()));
        assert_eq!(native.flex_direction, Some(FlexDirection::Column));
        assert_eq!(native.padding.top, Some(px(9.).into()));
        assert_eq!(native.padding.left, Some(px(15.).into()));
        assert_eq!(native.gap.width, Some(px(6.).into()));
        assert_eq!(native.text.text_align, Some(TextAlign::Center));
        assert_eq!(native.text.line_height, Some(px(36.).into()));
    }
    use css::FilterFunction::*;

    #[test]
    fn backdrop_preserves_css_filter_order() {
        let result = backdrop(&[Blur(3.), Brightness(0.5), Invert(1.), Blur(4.), Opacity(0.6)], 1.);
        assert_eq!(result.blur_radius, px(5.));
        assert_eq!(result.color_matrix[0], -0.5);
        assert_eq!(result.color_matrix[4], 1.);
        assert_eq!(result.color_matrix[18], 0.6);
        assert_eq!(backdrop(&[Invert(1.), Brightness(0.5)], 1.).color_matrix[4], 0.5);
    }
}
