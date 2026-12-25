use super::*;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Kind {
    Account,
    Sort,
    Filter,
    /// The values of one of `browse::FACETS`.
    Facet(usize),
}

/// A list at the right side, over the page.
pub(super) struct List {
    kind: Kind,
    at: usize,
    scroll: UniformListScrollHandle,
}

type Action = dyn Fn(&mut Desktop, &mut Window, &mut Context<Desktop>);

struct Line {
    name: String,
    value: String,
    is_checked: bool,
    icon: Option<IconName>,
    /// A line above it.
    is_apart: bool,
    run: Rc<Action>,
}

impl Line {
    fn new(name: &str, run: impl Fn(&mut Desktop, &mut Window, &mut Context<Desktop>) + 'static) -> Self {
        Self {
            name: name.to_owned(),
            value: String::new(),
            is_checked: false,
            icon: None,
            is_apart: false,
            run: Rc::new(run),
        }
    }
}

const HEIGHT: f32 = 88.;

impl Desktop {
    pub(super) fn tv_open_list(&mut self, kind: Kind, cx: &mut Context<Self>) {
        self.tv.menu = None;
        if kind == Kind::Filter && self.tv.facets.is_none() {
            self.load_filters(cx, |app, facets| app.tv.facets = Some(facets));
        }
        self.tv.list = Some(List {
            kind,
            at: 0,
            scroll: UniformListScrollHandle::new(),
        });
        let at = match kind {
            Kind::Account => 0,
            _ => self.tv_lines().iter().position(|line| line.is_checked).unwrap_or(0),
        };
        self.tv_select_line(at);
    }

    fn tv_select_line(&mut self, at: usize) {
        if let Some(list) = &mut self.tv.list {
            list.at = at;
            list.scroll.scroll_to_item(at, ScrollStrategy::Nearest);
        }
    }

    fn tv_lines(&self) -> Vec<Line> {
        let Some(kind) = self.tv.list.as_ref().map(|list| list.kind) else {
            return Vec::new();
        };
        let options = match &self.page {
            Page::Library(_, _, options) => options.clone(),
            _ => Default::default(),
        };
        match kind {
            Kind::Account => {
                let policy = &self.policy;
                [
                    ("Profile", IconName::CircleUser, true),
                    ("Playlists", IconName::ListMusic, true),
                    ("SyncPlay", IconName::Users, policy.sync_play_access != "None"),
                    ("Play on", IconName::Cast, true),
                    ("Themes", IconName::Palette, true),
                    ("Plugins", IconName::Puzzle, true),
                    ("Admin Panel", IconName::Server, policy.is_administrator),
                    ("Select Server", IconName::ArrowLeftRight, true),
                    ("Sign Out", IconName::LogOut, true),
                    ("Exit Application", IconName::Power, true),
                ]
                .into_iter()
                .filter(|(.., is_shown)| *is_shown)
                .map(|(name, icon, _)| Line {
                    icon: Some(icon),
                    is_apart: name == "Select Server",
                    ..Line::new(name, move |app, window, cx| {
                        app.tv.list = None;
                        app.shortcut(name, window, cx);
                    })
                })
                .collect()
            }
            Kind::Sort => {
                let sorts = browse::SORTS.iter().enumerate().map(|(n, _)| Line {
                    is_checked: options.sort == n,
                    ..Line::new(library::sort_name(n), move |app, _, cx| {
                        app.tv.list = None;
                        app.tv_change(cx, |options| options.sort = n);
                    })
                });
                let directions = [("Ascending", false), ("Descending", true)].map(|(name, descending)| Line {
                    is_checked: options.descending == descending,
                    is_apart: !descending,
                    ..Line::new(name, move |app, _, cx| {
                        app.tv.list = None;
                        app.tv_change(cx, |options| options.descending = descending);
                    })
                });
                sorts.chain(directions).collect()
            }
            Kind::Filter => {
                let filters = browse::FILTERS.iter().enumerate().map(|(n, (name, _))| Line {
                    is_checked: options.filter == n,
                    ..Line::new(name, move |app, _, cx| app.tv_change(cx, |options| options.filter = n))
                });
                let facets = browse::FACETS.iter().enumerate().filter_map(|(n, (name, _))| {
                    let choices = media::filter_choices(n, self.tv.facets.as_deref()?, options.item_kind());
                    let value = choices.iter().find(|(value, _)| *value == options.facets[n]);
                    (choices.len() > 1).then(|| Line {
                        value: value.map_or_else(|| options.facets[n].clone(), |(_, name)| name.clone()),
                        ..Line::new(name, move |app, _, cx| app.tv_open_list(Kind::Facet(n), cx))
                    })
                });
                let facets = facets.enumerate().map(|(n, line)| Line {
                    is_apart: n == 0,
                    ..line
                });
                filters.chain(facets).collect()
            }
            Kind::Facet(facet) => {
                let choices = self.tv.facets.as_deref();
                let choices = choices.map(|facets| media::filter_choices(facet, facets, options.item_kind()));
                let line = |(value, name): (String, String)| Line {
                    is_checked: options.facets[facet] == value,
                    ..Line::new(&name, move |app, _, cx| {
                        let value = value.clone();
                        app.tv_change(cx, |options| options.facets[facet] = value);
                        app.tv_back_to_filters(facet, cx);
                    })
                };
                choices.into_iter().flatten().map(line).collect()
            }
        }
    }

    fn tv_back_to_filters(&mut self, facet: usize, cx: &mut Context<Self>) {
        self.tv_open_list(Kind::Filter, cx);
        let name = browse::FACETS[facet].0;
        let at = self.tv_lines().iter().position(|line| line.name == name);
        self.tv_select_line(at.unwrap_or(0));
    }

    pub(super) fn tv_list_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some((kind, at)) = self.tv.list.as_ref().map(|list| (list.kind, list.at)) else {
            return;
        };
        let lines = self.tv_lines();
        let last = lines.len().saturating_sub(1);
        match key {
            "up" => self.tv_select_line(at.saturating_sub(1)),
            "down" => self.tv_select_line((at + 1).min(last)),
            "enter" => {
                if let Some(line) = lines.get(at) {
                    let run = line.run.clone();
                    run(self, window, cx);
                }
            }
            "left" | "escape" => match kind {
                Kind::Facet(facet) => self.tv_back_to_filters(facet, cx),
                _ => self.tv.list = None,
            },
            _ => {}
        }
    }

    pub(super) fn tv_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(list) = &self.tv.list else {
            return div().into_any_element();
        };
        let title = match list.kind {
            Kind::Account => {
                let settings = self.store.get();
                settings
                    .active()
                    .map(|server| server.user_name.clone())
                    .unwrap_or_default()
            }
            Kind::Sort => "Sort by".into(),
            Kind::Filter => "Filter".into(),
            Kind::Facet(n) => browse::FACETS[n].0.into(),
        };
        let paint = self.tv.paint;
        let lines = uniform_list(
            "tv-lines",
            self.tv_lines().len(),
            cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
                let at = app.tv.list.as_ref().map_or(0, |list| list.at);
                let lines = app.tv_lines();
                let shown = lines.iter().enumerate().skip(range.start).take(range.len());
                shown
                    .map(|(n, line)| app.tv_line(n, line, n == at, &paint, cx))
                    .collect::<Vec<_>>()
            }),
        )
        .flex_1()
        .min_h_0()
        .track_scroll(&list.scroll);
        let panel = div().size_full().px(u(48.)).pt(u(54.)).pb(u(40.)).flex().flex_col();
        let panel = self
            .styles
            .look(panel, "dialogContainer > focuscontainer dialog actionSheet");
        let title = div()
            .mx(u(32.))
            .mb(u(24.))
            .text_size(u(40.))
            .line_height(u(54.))
            .font_weight(FontWeight::BOLD)
            .truncate()
            .child(title);
        let title = self.styles.look(
            title,
            "dialogContainer > focuscontainer dialog actionSheet > actionSheetContent > <h1 actionSheetTitle",
        );
        div()
            .absolute()
            .right_0()
            .top_0()
            .w(u(680.))
            .h_full()
            .occlude()
            .bg(paint.panel())
            .shadow(vec![BoxShadow {
                offset: point(px(0.), px(0.)),
                blur_radius: px(32.),
                spread_radius: px(0.),
                color: black().opacity(0.8),
                inset: false,
            }])
            .child(over(panel, &paint).child(title).child(lines))
            .into_any_element()
    }

    fn tv_line(&self, n: usize, line: &Line, is_selected: bool, paint: &Paint, cx: &mut Context<Self>) -> Div {
        let run = line.run.clone();
        let row = div()
            .size_full()
            .rounded(u(16.))
            .px(u(32.))
            .gap(u(26.))
            .flex()
            .items_center()
            .text_size(u(30.))
            .line_height(u(41.));
        let row = self.styles.look(
            row,
            "dialogContainer > focuscontainer dialog actionSheet > actionSheetContent > actionSheetScroller > <button listItem listItem-button actionSheetMenuItem emby-button",
        );
        let value = div()
            .max_w(relative(0.5))
            .flex_none()
            .truncate()
            .text_size(u(28.))
            .text_color(if is_selected {
                paint.on_fill.opacity(0.8)
            } else {
                paint.dim(0.62)
            })
            .child(line.value.clone());
        div()
            .relative()
            .w_full()
            .h(u(HEIGHT))
            .when(line.is_apart, |d| {
                let line = div().absolute().left(u(32.)).right(u(32.)).top_0().h(u(2.));
                d.child(line.bg(paint.dim(0.12)))
            })
            .child(
                button(row, paint, is_selected)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |app, _, window, cx| {
                            app.tv_select_line(n);
                            run(app, window, cx);
                            cx.notify();
                        }),
                    )
                    .children(line.icon.map(|icon| Icon::new(icon).size(u(34.))))
                    .child(div().flex_1().min_w_0().truncate().child(line.name.clone()))
                    .when(!line.value.is_empty(), |d| d.child(value))
                    .when(line.is_checked, |d| d.child(Icon::new(IconName::Check).size(u(34.)))),
            )
    }
}
