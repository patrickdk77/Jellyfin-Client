use super::Desktop;
use gpui_kit::{
    component::input::{Textarea, TextareaState},
    prelude::*,
    *,
};
use jfc_core::{
    store::Store,
    themes::{self, ThemeStore, catalog},
};
use jfc_css as css;
use std::cell::RefCell;

pub struct Styles {
    store: Store,
    themes: ThemeStore,
    editor: Entity<TextareaState>,
    engine: css::Engine,
    cache: RefCell<css::StyleCache>,
    env: css::Env,
    plugins: Vec<String>,
    dirty: bool,
    compiling: bool,
    error: Option<String>,
    local: Vec<themes::ThemeInfo>,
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
            store,
            themes,
            editor,
            engine: css::Engine::compile(&[]),
            cache: RefCell::default(),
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
        self.env.width = size.width.into();
        self.env.height = size.height.into();
        if !self.dirty || self.compiling {
            return;
        }
        self.dirty = false;
        self.compiling = true;
        let themes = self.themes.clone();
        let plugins = self.plugins.clone();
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
            sheets.extend(plugins.iter().map(|css| css::Sheet {
                css,
                origin: css::Origin::Plugin,
                ..Default::default()
            }));
            sheets.extend(quick);
            let engine = css::Engine::compile(&sheets);
            let tokens = engine.root_variables(&env);
            (engine, themes.local_themes(), tokens)
        });
        cx.spawn(async move |this, cx| {
            let (engine, local, tokens) = task.await;
            let _ = this.update(cx, |app, cx| {
                app.plugins.engine.post(jfc_plugins::Event::ThemeChanged { tokens });
                app.styles.engine = engine;
                app.styles.local = local;
                app.styles.compiling = false;
                cx.notify();
            });
        })
        .detach();
    }

    pub fn apply<T: Styled>(&self, mut el: T, classes: &str) -> T {
        if self.plugins.is_empty() && self.themes.styles().sheets.is_empty() {
            return el;
        }
        let mut cache = self.cache.borrow_mut();
        let mut walker = css::Walker::new(&self.engine, &self.env, &mut cache);
        let root = walker.enter(
            &css::ElementInfo {
                tag: "html",
                classes: &["layout-desktop", "size-large"],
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
            let classes: Vec<_> = node.split_ascii_whitespace().filter(|s| !s.starts_with('#')).collect();
            let id = node
                .split_ascii_whitespace()
                .find_map(|s| s.strip_prefix('#'))
                .unwrap_or("");
            style = walker.enter(
                &css::ElementInfo {
                    tag: "div",
                    id,
                    classes: &classes,
                    ..Default::default()
                },
                css::SiblingInfo::ONLY,
            );
        }
        let s = &*style;
        if s.display == css::Display::None || s.visibility == css::Visibility::Hidden {
            return el.hidden();
        }
        if s.color != css::Rgba::new(1., 1., 1., 1.) {
            el = el.text_color(color(s.color))
        }
        if let Some(family) = s.font_family.first() {
            el = el.font_family(family.to_string());
        }
        if s.font_size != 16. {
            el = el.text_size(px(s.font_size))
        }
        if s.font_weight != 400. {
            el = el.font_weight(FontWeight(s.font_weight))
        }
        if s.opacity != 1. {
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
                linear_color_stop(color(first.color), 0.),
                linear_color_stop(color(last.color), 1.),
            ));
        }
        let r = s.border_radius;
        if [r.top_left, r.top_right, r.bottom_right, r.bottom_left]
            .iter()
            .any(|v| *v != css::Length::ZERO)
        {
            el = el
                .rounded_tl(px(r.top_left.resolve(100.).unwrap_or_default()))
                .rounded_tr(px(r.top_right.resolve(100.).unwrap_or_default()))
                .rounded_bl(px(r.bottom_left.resolve(100.).unwrap_or_default()))
                .rounded_br(px(r.bottom_right.resolve(100.).unwrap_or_default()));
        }
        if s.border_style.top != css::LineStyle::None {
            el = el
                .border_color(color(s.border_color.top))
                .border_t(px(s.border_width.top));
        }
        if s.border_style.right != css::LineStyle::None {
            el = el
                .border_color(color(s.border_color.right))
                .border_r(px(s.border_width.right));
        }
        if s.border_style.bottom != css::LineStyle::None {
            el = el
                .border_color(color(s.border_color.bottom))
                .border_b(px(s.border_width.bottom));
        }
        if s.border_style.left != css::LineStyle::None {
            el = el
                .border_color(color(s.border_color.left))
                .border_l(px(s.border_width.left));
        }
        if !s.box_shadow.is_empty() {
            el.style().box_shadow = Some(
                s.box_shadow
                    .iter()
                    .map(|shadow| BoxShadow {
                        offset: point(px(shadow.x), px(shadow.y)),
                        blur_radius: px(shadow.blur),
                        spread_radius: px(shadow.spread),
                        color: color(shadow.color),
                        inset: shadow.inset,
                    })
                    .collect(),
            );
        }
        if !s.effects.backdrop_filter.is_empty() {
            el = el.backdrop_filter(backdrop(&s.effects.backdrop_filter))
        }
        el
    }

    pub fn view(&self, _: &mut Window, cx: &mut Context<Desktop>) -> AnyElement {
        let loaded = self.themes.styles();
        let settings = self.store.get();
        let mut view = div()
            .id("themes")
            .size_full()
            .overflow_y_scroll()
            .px_8()
            .py_4()
            .child(div().text_2xl().mb_3().child("QuickCSS"))
            .child(Textarea::new(&self.editor).h(px(150.)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .mt_2()
                    .mb_6()
                    .child(
                        div()
                            .id("save-css")
                            .cursor_pointer()
                            .rounded_md()
                            .bg(rgb(0x00a4dc))
                            .text_color(white())
                            .px_4()
                            .py_2()
                            .child("Apply")
                            .on_click(cx.listener(|app, _, _, cx| {
                                let styles = &mut app.styles;
                                styles.error = styles
                                    .themes
                                    .set_quick_css(&styles.editor.read(cx).value())
                                    .err()
                                    .map(|e| e.to_string());
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .id("themes-dir")
                            .cursor_pointer()
                            .px_3()
                            .py_2()
                            .child("Open themes folder")
                            .on_click(
                                cx.listener(|app, _, _, cx| cx.open_with_system(&app.styles.themes.themes_dir())),
                            ),
                    )
                    .child(
                        div()
                            .id("themes-refresh")
                            .cursor_pointer()
                            .px_3()
                            .py_2()
                            .child(if loaded.loading { "Loading..." } else { "Refresh" })
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.styles.themes.refresh();
                                app.styles.dirty = true;
                                cx.notify();
                            })),
                    ),
            )
            .children(
                self.error
                    .iter()
                    .cloned()
                    .chain(loaded.problems.iter().map(|p| format!("{}: {}", p.source, p.message)))
                    .map(|e| div().text_color(rgb(0xffaaaa)).child(e)),
            );
        let mut groups = vec![(
            "Local themes".to_string(),
            self.local
                .iter()
                .map(|t| (t.source.clone(), t.name.clone()))
                .collect::<Vec<_>>(),
        )];
        for theme in catalog::themes() {
            let variants = theme
                .variants
                .iter()
                .chain(&theme.addons)
                .map(|v| (theme.source(v), v.name.clone()))
                .collect();
            groups.push((theme.name.clone(), variants));
        }
        for (name, items) in groups {
            if items.is_empty() {
                continue;
            }
            view =
                view.child(div().mt_4().mb_2().text_lg().child(name))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_2()
                            .children(items.into_iter().map(|(source, label)| {
                                let enabled = settings.themes.enabled.contains(&source);
                                div()
                                    .id(SharedString::from(source.clone()))
                                    .cursor_pointer()
                                    .rounded_md()
                                    .px_3()
                                    .py_2()
                                    .text_sm()
                                    .bg(rgb(if enabled { 0x007fa9 } else { 0x333339 }))
                                    .hover(|s| s.bg(rgb(0x466070)))
                                    .child(label)
                                    .on_click(cx.listener(move |app, _, _, cx| {
                                        let styles = &mut app.styles;
                                        styles.store.update(|settings| {
                                            let list = &mut settings.themes.enabled;
                                            if list.contains(&source) {
                                                list.retain(|s| s != &source)
                                            } else {
                                                list.push(source.clone())
                                            }
                                        });
                                        styles.themes.configure(styles.store.get().themes.clone());
                                        cx.notify();
                                    }))
                            })),
                    );
        }
        view.into_any_element()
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

fn backdrop(filters: &[css::FilterFunction]) -> BackdropFilter {
    use css::FilterFunction::*;
    let mut result = BackdropFilter::blur(px(0.));
    let luma = [0.213, 0.715, 0.072];
    for &filter in filters {
        let mut m = BackdropFilter::IDENTITY;
        match filter {
            Blur(radius) => {
                let prev: f32 = result.blur_radius.into();
                result.blur_radius = px(prev.hypot(radius));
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
    use super::{backdrop, css, px};
    use css::FilterFunction::*;

    #[test]
    fn backdrop_preserves_css_filter_order() {
        let result = backdrop(&[Blur(3.), Brightness(0.5), Invert(1.), Blur(4.), Opacity(0.6)]);
        assert_eq!(result.blur_radius, px(5.));
        assert_eq!(result.color_matrix[0], -0.5);
        assert_eq!(result.color_matrix[4], 1.);
        assert_eq!(result.color_matrix[18], 0.6);
        assert_eq!(backdrop(&[Invert(1.), Brightness(0.5)]).color_matrix[4], 0.5);
    }
}
