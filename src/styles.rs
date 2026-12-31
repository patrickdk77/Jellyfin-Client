use super::{
    Desktop, is_tv,
    look::{self, Form, Look, Own},
    phone::is_phone,
    preview::KASAFIN,
};
use gpui_kit::{
    component::{
        color_picker::ColorPickerState,
        input::TextareaState,
        theme::{Theme, ThemeColor},
    },
    prelude::*,
    *,
};
use jfc_core::{
    store::{Store, ThemeSettings},
    themes::{self, ThemeStore, catalog},
};
use jfc_css as css;
use std::{
    borrow::Cow,
    cell::RefCell,
    collections::{BTreeMap, HashMap, HashSet},
    path::PathBuf,
    rc::Rc,
    sync::Arc,
    time::Duration,
};

pub struct Styles {
    store: Store,
    themes: ThemeStore,
    editor: Entity<TextareaState>,
    engine: css::Engine,
    cache: RefCell<css::StyleCache>,
    native: RefCell<HashMap<&'static str, StyleRefinement>>,
    styled: bool,
    env: css::Env,
    plugins: Vec<String>,
    dirty: bool,
    compiling: bool,
    /// The style sheets with the ones of the web page before them, for the look of the parts.
    whole: Option<Arc<css::Engine>>,
    /// For which window and which colors of the user the look is.
    looked: Option<Looked>,
    /// What the look was made of: the style sheets of the themes and the ones of the plugins.
    loaded: Option<(Arc<themes::Styles>, Vec<String>)>,
    /// Works out the look for another window or other colors of the user.
    looking: Option<Task<()>>,
    /// The names by which a style sheet calls its fonts, with the ones that the files have.
    fonts: HashMap<String, SharedString>,
    font_files: HashSet<PathBuf>,
    pictures: HashMap<Arc<str>, look::Picture>,
    /// The grounds that are drawn at the moment.
    drawing: HashSet<(usize, look::Backing)>,
    /// The theme that the page of a theme shows small.
    trial: Option<Trial>,
    /// The colors of the library without a theme.
    stock: ThemeColor,
    error: Option<String>,
    local: Vec<themes::ThemeInfo>,
    selected: String,
    pointed: Option<String>,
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

/// The window, the size of a pixel of the web page and the colors of the user.
type Looked = (css::Env, f32, Own);

/// The style sheets alone, the themes of the user, the variables for the plugins, and whether there is any style sheet.
type Compiled = (css::Engine, Vec<themes::ThemeInfo>, BTreeMap<String, String>, bool);

mod trial;
pub use trial::State;
use trial::Trial;

impl Styles {
    pub fn new(store: Store, window: &mut Window, cx: &mut Context<Desktop>) -> std::io::Result<Self> {
        let themes = ThemeStore::open(store.dir(), store.get().themes.clone())?;
        let editor = cx.new(|cx| TextareaState::new(window, cx).default_value(themes.quick_css()));
        themes.tidy();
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
                .map_or_else(|| KASAFIN.into(), |(t, _)| t.id.clone()),
            pointed: None,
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
            whole: None,
            looked: None,
            loaded: None,
            looking: None,
            fonts: installed_fonts(cx),
            font_files: Default::default(),
            pictures: Default::default(),
            drawing: Default::default(),
            trial: None,
            stock: Theme::global(cx).colors,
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
        look::set_density(window.scale_factor());
        self.follow_window(cx);
        self.end_trial(cx);
        if !self.dirty || self.compiling {
            return;
        }
        let settings = self.store.get();
        let loaded = self.themes.styles();
        // The look from before stays until all style sheets are there. Then this is called again.
        if loaded.enabled != settings.themes.enabled || loaded.waiting {
            return;
        }
        let active = main_theme(&settings.themes.enabled);
        if self.active != active {
            self.active = active.into();
            self.pickers.clear();
        }
        self.elegant = active == "catalog:elegantfin/ElegantFin";
        self.dirty = false;
        self.compiling = true;
        // Fonts and pictures come later than the style sheets and do not change them.
        let before = self
            .loaded
            .as_ref()
            .filter(|(old, plugins)| old.sheets == loaded.sheets && *plugins == self.plugins);
        let wanted = (self.env, self.scale, self.own_colors(&self.active));
        let is_done =
            |(old, _): &(Arc<themes::Styles>, _)| old.fonts == loaded.fonts && old.pictures == loaded.pictures;
        if before.is_some_and(is_done) && self.looked == Some(wanted) {
            self.compiling = false;
            return;
        }
        let before = before.map(|_| self.whole.clone());
        let is_new = before.is_none();
        self.loaded = Some((loaded.clone(), self.plugins.clone()));
        let is_known = !is_new && self.looked == Some(wanted) && self.looking.is_none();
        let known = is_known.then(look::now);
        // What it works out has the style sheets from before, and it could be ready last.
        self.looking = None;
        let computed = known.map(|look| look.computed().cloned());
        let (env, _, own) = wanted;
        let form = form();
        let plugins = self.plugins.clone();
        let fonts = self.font_files.clone();
        let sheets = loaded.clone();
        let task = cx.background_spawn(async move {
            let whole = before.unwrap_or_else(|| whole_engine(&loaded, &plugins).map(Arc::new));
            let computed = computed.unwrap_or_else(|| compute(whole.as_deref(), &env, form, own));
            (whole, computed, read_fonts(&loaded, &fonts), pictures(&loaded.pictures))
        });
        cx.spawn(async move |this, cx| {
            let (whole, computed, fonts, pictures) = task.await;
            let compiled = this.update(cx, |app, cx| {
                let styles = &mut app.styles;
                styles.take_fonts(fonts, cx);
                styles.pictures = pictures;
                styles.whole = whole;
                styles.looked = Some(wanted);
                styles.take_computed(computed, wanted, cx);
                cx.notify();
                is_new.then(|| styles.compile(sheets, cx))
            });
            let Ok(compiled) = compiled else { return };
            let compiled = match compiled {
                Some(task) => Some(task.await),
                None => None,
            };
            let _ = this.update(cx, |app, cx| {
                app.styles.compiling = false;
                if let Some((engine, local, tokens, styled)) = compiled {
                    app.plugins.engine.post(jfc_plugins::Event::ThemeChanged { tokens });
                    app.styles.native.get_mut().clear();
                    app.styles.styled = styled;
                    app.styles.revision += 1;
                    app.styles.engine = engine;
                    app.styles.local = local;
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The style sheets alone, for the plugins and for what is not a part yet, and the themes in the folder of the user.
    fn compile(&self, loaded: Arc<themes::Styles>, cx: &App) -> Task<Compiled> {
        let (themes, plugins, elegant, env) = (self.themes.clone(), self.plugins.clone(), self.elegant, self.env);
        cx.background_executor().spawn(async move {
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
            (engine, themes.local_themes(), tokens, sheets.len() > 1)
        })
    }

    /// The colors that the user chose for the theme that is on.
    fn own_colors(&self, theme: &str) -> Own {
        let colors = self.store.get().ui.theme_colors.get(theme).cloned().unwrap_or_default();
        let color = |key| colors.get(key).copied().map(|color| look::from_gpui(rgba(color)));
        Own {
            accent: color("accent"),
            text: color("text"),
            background: color("background"),
            header: color("header"),
        }
    }

    /// Works out the look again if the theme, the window or a color of the user is another one now.
    fn follow_window(&mut self, cx: &mut Context<Desktop>) {
        let own = self.own_colors(&self.active);
        let wanted = (self.env, self.scale, own);
        if self.looking.is_some() || self.looked == Some(wanted) || (self.compiling && self.looked.is_some()) {
            return;
        }
        self.looked = Some(wanted);
        let engine = self.whole.clone();
        let (env, _, own) = wanted;
        if engine.is_none() && own == Own::default() {
            return self.take_look(Look::default(), cx);
        }
        let form = form();
        let task = cx.background_spawn(async move { compute(engine.as_deref(), &env, form, own) });
        self.looking = Some(cx.spawn(async move |this, cx| {
            let computed = task.await;
            let _ = this.update(cx, |app, cx| {
                app.styles.looking = None;
                app.styles.take_computed(computed, wanted, cx);
                cx.notify();
            });
        }));
    }

    /// Everything is drawn with what a theme says from now on, or as without one.
    fn take_computed(&mut self, computed: Option<look::Computed>, (env, scale, _): Looked, cx: &mut App) {
        let fonts = self.font_names();
        let look = computed.map(|computed| Look::of(computed, env, scale, &fonts, self.pictures.clone()));
        let look = look.unwrap_or_default();
        let links = look.links().iter().map(|link| link.to_string()).collect();
        self.themes.show_pictures(links);
        self.take_look(look, cx);
    }

    /// Everything is drawn with this look from now on.
    fn take_look(&mut self, look: Look, cx: &mut App) {
        let old = look::set(Rc::new(look));
        if old.computed().is_none() && look::now().computed().is_none() {
            return;
        }
        look::now().keep_images(&old);
        for image in old.images() {
            cx.drop_image(image, None);
        }
        self.revision += 1;
        let mut colors = look::component_colors(self.stock);
        Theme::update(cx, |theme| {
            // The background belongs to the player, which clears it for its video.
            colors.background = theme.colors.background;
            theme.colors = colors;
        });
    }

    /// Draws the grounds that the last frame asked for.
    pub fn draw_grounds(&mut self, cx: &mut Context<Desktop>) {
        if let Some(links) = look::now().new_links() {
            self.themes
                .show_pictures(links.iter().map(|link| link.to_string()).collect());
        }
        let trial = self.trial.as_ref().and_then(Trial::look);
        for look in [Some(look::now()), trial].into_iter().flatten() {
            self.draw_grounds_of(&look, cx);
        }
    }

    fn draw_grounds_of(&mut self, look: &Rc<Look>, cx: &mut Context<Desktop>) {
        let id = Rc::as_ptr(look) as usize;
        for wanted in look.wanted(|backing| self.drawing.contains(&(id, backing))) {
            self.drawing.insert((id, wanted.backing));
            let renderer = cx.svg_renderer();
            let (backing, size, is_new) = (wanted.backing, wanted.size, wanted.is_new);
            let small = size.map(|side| DevicePixels((side.0 / 8).max(1)));
            let is_large = size.width.0 * size.height.0 > 500_000;
            // A large one with pictures and soft edges takes a second. Until then it stands there without its details.
            let steps = [(is_new && is_large).then_some(small), Some(size)];
            let look = Rc::downgrade(look);
            let svg = cx.background_spawn(async move {
                renderer
                    .parse_svg(wanted.svg.as_bytes())
                    .ok()
                    .map(|svg| (renderer, svg))
            });
            cx.spawn(async move |this, cx| {
                let drawing = svg.await.map(Arc::new);
                for size in steps.into_iter().flatten() {
                    // Another theme may have come in the meantime.
                    let (Some(drawing), true) = (drawing.clone(), look.strong_count() > 0) else {
                        break;
                    };
                    let task = cx.background_spawn(async move {
                        let (renderer, svg) = &*drawing;
                        renderer.render_parsed(svg, SvgSize::ExactSize(size)).ok()
                    });
                    let image = task.await;
                    let Some(image) = image else { break };
                    let _ = this.update(cx, |_, cx| {
                        let old = look.upgrade().and_then(|look| look.done(backing, size, image));
                        if let Some(old) = old {
                            cx.drop_image(old, None);
                        }
                        cx.notify();
                    });
                }
                let _ = this.update(cx, |app, _| {
                    app.styles.drawing.remove(&(id, backing));
                    if let Some(look) = look.upgrade()
                        && !look.has(backing, wanted.size)
                    {
                        look.give_up(backing);
                    }
                });
            })
            .detach();
        }
    }

    /// Whether the app has its own look, which is the theme "Kasafin" of the lists. `choose_none` turns it on.
    pub fn is_kasafin(&self) -> bool {
        self.store.get().themes.enabled.is_empty()
    }

    /// Whether the user has own rules, which also change the look without a theme.
    pub fn has_quick_css(&self) -> bool {
        let loaded = self.themes.styles();
        loaded
            .sheets
            .iter()
            .any(|sheet| sheet.origin == themes::Origin::QuickCss)
    }

    /// The themes that are on.
    pub fn enabled(&self) -> Vec<String> {
        self.store.get().themes.enabled.clone()
    }

    /// Gives gpui the fonts of the theme.
    fn take_fonts(&mut self, fonts: Vec<(themes::Font, Vec<u8>)>, cx: &App) {
        let mut files = Vec::new();
        for (font, bytes) in fonts {
            if self.font_files.insert(font.path) {
                self.fonts.insert(font.family.to_lowercase(), font.file_family.into());
                files.push(Cow::Owned(bytes));
            }
        }
        if !files.is_empty()
            && let Err(error) = cx.text_system().add_fonts(files)
        {
            self.error = Some(error.to_string());
        }
    }

    /// Finds the font that gpui has for a name of a style sheet.
    fn font_names(&self) -> impl Fn(&str) -> Option<SharedString> + use<> {
        let fonts = self.fonts.clone();
        move |name| fonts.get(&name.to_lowercase()).cloned()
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

    /// Takes the colors, fonts, corners, borders and shadows of a theme, but nothing that moves the element or changes
    /// its size.
    pub fn look<T: Styled>(&self, el: T, classes: &'static str) -> T {
        self.refine(el, classes)
    }

    /// The color of the text and the one behind everything.
    pub fn page_colors(&self) -> (Hsla, Hsla) {
        (look::ink(0xf6f6f6), look::page(0x101010))
    }

    /// Whether the page has the same color everywhere.
    pub fn has_plain_page(&self) -> bool {
        let page = self.look(StyleRefinement::default(), "backgroundContainer");
        let fill = page.background.as_ref().and_then(|fill| fill.color());
        self.custom_color("background").is_some() || fill.is_none_or(|fill| fill.as_solid().is_some())
    }

    fn refine<T: Styled>(&self, mut el: T, classes: &'static str) -> T {
        if !self.styled {
            return el;
        }
        let mut native = self.native.borrow_mut();
        let refinement = native.entry(classes).or_insert_with(|| {
            let mut el = StyleRefinement::default();
            let mut cache = self.cache.borrow_mut();
            let mut walker = css::Walker::new(&self.engine, &self.env, &mut cache);
            let root = walker.enter(
                &css::ElementInfo {
                    tag: "html",
                    classes: &[form_class(), "size-large"],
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
                        id,
                        classes: &classes,
                        ..Default::default()
                    },
                    css::SiblingInfo::ONLY,
                );
            }
            let s = &*style;
            let scaled = |n: f32| px(n * self.scale);
            if s.color != css::Rgba::new(1., 1., 1., 1.) {
                el = el.text_color(color(s.color))
            }
            if let Some(family) = s.font_family.first() {
                el = el.font_family(family.to_string());
            }
            if s.font_weight != 400. {
                el = el.font_weight(FontWeight(s.font_weight))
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

    /// Does what a click on a variant or an addition of a theme or on a file of the user does.
    pub fn choose(&mut self, source: &str) {
        self.store
            .update(|settings| settings.themes.enabled = after_click(&settings.themes.enabled, source));
        self.themes.configure(self.store.get().themes.clone());
        // The small pages show what is on now, and not what another click would do.
        self.pointed = None;
    }

    /// Turns every theme off, so that the app looks as it does without one.
    pub fn choose_none(&mut self) {
        self.choose(KASAFIN);
    }

    /// Loads the themes from the Internet again.
    pub fn refresh(&mut self, cx: &mut App) {
        if let Some((_, Some(old))) = self.preview.take() {
            old.remove_asset(cx);
        }
        self.themes.refresh();
        if let Some(trial) = &self.trial {
            trial.refresh();
        }
        self.local = self.themes.local_themes();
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
            || local().map_or("Kasafin", |t| t.name.as_str()),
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

    /// The entry of the list of the themes that is open.
    pub fn selected(&self) -> &str {
        &self.selected
    }

    pub fn select(&mut self, id: &str) {
        self.selected = id.to_owned();
        self.pointed = None;
    }

    pub fn list(&self) -> &ScrollHandle {
        &self.list
    }

    pub fn themes_dir(&self) -> PathBuf {
        self.themes.themes_dir()
    }

    /// The choice that the pointer is on.
    pub fn pointed(&self) -> Option<&str> {
        self.pointed.as_deref()
    }

    /// The pointer came to a choice or left it. Says whether that changed something.
    pub fn point(&mut self, source: Option<&str>, is_here: bool) -> bool {
        let now = if is_here {
            source.map(str::to_owned)
        } else if self.pointed.as_deref() == source {
            None
        } else {
            return false;
        };
        let changed = self.pointed != now;
        self.pointed = now;
        changed
    }

    pub fn local(&self) -> &[themes::ThemeInfo] {
        &self.local
    }

    pub fn is_loading(&self) -> bool {
        self.themes.styles().loading
    }
}

/// The style sheets of the themes, the plugins and the user on top of the ones of the web page. `None` without any.
fn whole_engine(loaded: &themes::Styles, plugins: &[String]) -> Option<css::Engine> {
    let (quick, theme): (Vec<_>, Vec<_>) = loaded
        .sheets
        .iter()
        .partition(|sheet| sheet.origin == themes::Origin::QuickCss);
    let own = |sheet: &'_ themes::Sheet| !sheet.css.trim().is_empty();
    if !theme.iter().chain(&quick).any(|sheet| own(sheet)) && plugins.iter().all(|css| css.trim().is_empty()) {
        return None;
    }
    let sheet = |sheet: &&'_ themes::Sheet| -> (String, Option<String>) { (sheet.css.clone(), sheet.base_url.clone()) };
    let texts: Vec<_> = theme
        .iter()
        .map(sheet)
        .chain(plugins.iter().map(|css| (css.clone(), None)))
        .chain(quick.iter().map(sheet))
        .collect();
    let sheets: Vec<_> = std::iter::once(look::web_sheet())
        .chain(texts.iter().map(|(css, base)| css::Sheet {
            css,
            base_url: base.as_deref(),
            ..Default::default()
        }))
        .collect();
    Some(css::Engine::compile(&sheets))
}

/// The themes that are on after a click on one of the choices, which the small pages show before it.
pub(super) fn after_click(enabled: &[String], source: &str) -> Vec<String> {
    if source == KASAFIN {
        return Vec::new();
    }
    let mut list = enabled.to_vec();
    let own = catalog::find(source);
    let is_variant = own.is_some_and(|(theme, v)| theme.variants.contains(v));
    if list.iter().any(|other| other == source) {
        // A click on the variant that is on changes nothing.
        list.retain(|other| is_variant || other != source);
        return list;
    }
    if let Some((theme, _)) = own {
        let first = theme.variants.first().map(|variant| theme.source(variant));
        let has_variant = theme.variants.iter().any(|v| list.contains(&theme.source(v)));
        // An addition needs the theme that it belongs to. Only one variant of all themes can be on.
        let variant = if is_variant {
            Some(source.to_owned())
        } else {
            first.filter(|_| !has_variant)
        };
        if let Some(variant) = variant {
            list.retain(|other| {
                catalog::find(other).is_none_or(|(other, v)| other == theme && theme.addons.contains(v))
            });
            list.insert(0, variant);
        }
    }
    if !is_variant {
        list.push(source.to_owned());
    }
    list
}

/// What the style sheets and the colors of the user do to the app. `None` without any.
fn compute(whole: Option<&css::Engine>, env: &css::Env, form: Form, own: Own) -> Option<look::Computed> {
    (whole.is_some() || own != Own::default())
        .then(|| look::Computed::new(whole.unwrap_or(look::web()), env, form, own))
}

/// The theme among the ones that are on that is not only an addition to another one, or "default".
fn main_theme(enabled: &[String]) -> &str {
    let is_main = |source: &&String| catalog::find(source).is_none_or(|(theme, v)| theme.variants.contains(v));
    enabled.iter().find(is_main).map_or("default", String::as_str)
}

/// Reads the fonts of a theme that gpui does not have yet.
fn read_fonts(loaded: &themes::Styles, known: &HashSet<PathBuf>) -> Vec<(themes::Font, Vec<u8>)> {
    let fonts = loaded
        .fonts
        .iter()
        .filter(|font| font.is_latin() && !known.contains(&font.path));
    fonts
        .filter_map(|font| Some((font.clone(), std::fs::read(&font.path).ok()?)))
        .collect()
}

/// A picture with more pixels is left out. It takes four bytes of memory for each of them, however small its file is.
const MOST_PIXELS: f32 = 40e6;
/// The same for a drawing: the bytes of its text, and how often it can use a piece of itself again, which can double it
/// every time.
const MOST_DRAWN: usize = 1 << 20;
const MOST_REUSED: usize = 16;

/// Reads the pictures of a theme with their own sizes.
fn pictures(loaded: &[themes::Picture]) -> HashMap<Arc<str>, look::Picture> {
    let read = loaded.iter().filter_map(|picture| {
        let bytes = std::fs::read(&picture.path).ok()?;
        let size = if picture.kind == "image/svg+xml" {
            let reused = bytes.windows(4).filter(|text| text == b"<use").count();
            if bytes.len() > MOST_DRAWN || reused > MOST_REUSED {
                return None;
            }
            look::svg_size(&bytes)
        } else {
            let file = ::image::ImageReader::new(std::io::Cursor::new(&bytes));
            let (width, height) = file.with_guessed_format().ok()?.into_dimensions().ok()?;
            let size = (width as f32, height as f32);
            if size.0 * size.1 > MOST_PIXELS {
                return None;
            }
            size
        };
        let (kind, bytes) = (picture.kind, bytes.into());
        Some((picture.url.as_str().into(), look::Picture { kind, bytes, size }))
    });
    read.collect()
}

/// The fonts of the system by their names in lower case.
fn installed_fonts(cx: &App) -> HashMap<String, SharedString> {
    let mut fonts: HashMap<_, SharedString> = HashMap::new();
    for name in cx.text_system().all_font_names() {
        fonts.insert(name.to_lowercase(), name.into());
    }
    let mono = Theme::global(cx).mono_font_family.clone();
    for name in ["monospace", "ui-monospace"] {
        fonts.insert(name.into(), mono.clone());
    }
    fonts
}

fn form() -> Form {
    match (is_tv(), is_phone()) {
        (true, _) => Form::Tv,
        (_, true) => Form::Phone,
        _ => Form::Desktop,
    }
}

/// The class by which a theme tells a TV, a phone and a desktop apart.
fn form_class() -> &'static str {
    match form() {
        Form::Tv => "layout-tv",
        Form::Phone => "layout-mobile",
        Form::Desktop => "layout-desktop",
    }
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

pub(super) fn backdrop(filters: &[css::FilterFunction], scale: f32) -> BackdropFilter {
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
    use super::{KASAFIN, MOST_REUSED, after_click, backdrop, catalog, css, main_theme, pictures, px, themes};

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

    #[test]
    fn a_picture_that_takes_too_much_memory_is_left_out() {
        let dir = tempfile::tempdir().unwrap();
        let has = |name: &str, kind: &'static str, bytes: Vec<u8>| {
            let path = dir.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            let picture = themes::Picture {
                url: name.into(),
                kind,
                path,
                changed: None,
            };
            pictures(&[picture]).contains_key(name)
        };
        let png = |width: u32, height: u32| {
            let mut bytes = std::io::Cursor::new(Vec::new());
            let image = ::image::GrayImage::new(width, height);
            image.write_to(&mut bytes, ::image::ImageFormat::Png).unwrap();
            bytes.into_inner()
        };
        assert!(has("a", "image/png", png(80, 50)));
        assert!(!has("b", "image/png", png(8000, 5010)));
        let svg = |uses: usize, text: usize| {
            let (uses, text) = ("<use href='#a'/>".repeat(uses), " ".repeat(text));
            format!("<svg width='8' height='8'>{uses}{text}</svg>").into_bytes()
        };
        assert!(has("c", "image/svg+xml", svg(MOST_REUSED, 0)));
        assert!(!has("d", "image/svg+xml", svg(MOST_REUSED + 1, 0)));
        assert!(!has("e", "image/svg+xml", svg(0, 1 << 20)));
    }

    #[test]
    fn a_choice_turns_the_other_themes_off() {
        let theme = |id: &str| catalog::themes().iter().find(|theme| theme.id == id).unwrap();
        let (netflin, jelly) = (theme("netflin"), theme("jellythemes"));
        let (main, addon) = (netflin.source(&netflin.variants[0]), netflin.source(&netflin.addons[0]));
        let (obsidian, void) = ("catalog:jellythemes/Obsidian", "catalog:jellythemes/Void");
        let mut enabled = vec!["own.css".to_owned()];
        let mut click = |source: &str| {
            enabled = after_click(&enabled, source);
            enabled.clone()
        };
        click(&main);
        assert_eq!(click(&addon), [&main, "own.css", &addon]);
        // The variant that is on stays on.
        let on = click(&main);
        assert_eq!(on, [&main, "own.css", &addon]);
        assert_eq!(main_theme(&on), main);
        click(obsidian);
        assert_eq!(click(void), [void, "own.css"]);
        // An addition brings its theme, and goes alone.
        assert_eq!(click(&addon), [&main, "own.css", &addon]);
        assert_eq!(click(&addon), [&main, "own.css"]);
        click(void);
        assert_eq!(click("own.css"), [void]);
        assert_eq!(click(KASAFIN), [""; 0]);
        assert!(jelly.variants.iter().any(|variant| jelly.source(variant) == void));
    }
}
