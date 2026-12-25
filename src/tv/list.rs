use super::*;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Kind {
    Account,
    Sort,
    Filter,
    /// The values of one of `browse::FACETS`.
    Facet(usize),
    /// What can be chosen on the page of a title before it starts, and what is behind its three dots.
    Version,
    Audio,
    Subtitles,
    More,
    /// The whole text about a title.
    About,
    /// The menus of the player.
    Player(player::Menu),
}

/// A list at the right side, over the page.
pub(super) struct List {
    pub(super) kind: Kind,
    at: usize,
    /// The name of the selected line. The list can get more lines while it is open.
    name: SharedString,
    scroll: UniformListScrollHandle,
    text: ScrollHandle,
}

pub(super) type Action = dyn Fn(&mut Desktop, &mut Window, &mut Context<Desktop>);

/// The names are shared, because a queue can have hundreds of lines.
pub(super) struct Line {
    pub(super) name: SharedString,
    pub(super) value: SharedString,
    pub(super) is_checked: bool,
    pub(super) icon: Option<IconName>,
    /// A line above it.
    pub(super) is_apart: bool,
    pub(super) run: Rc<Action>,
}

impl Line {
    pub(super) fn new(name: &str, run: impl Fn(&mut Desktop, &mut Window, &mut Context<Desktop>) + 'static) -> Self {
        Self {
            name: name.to_owned().into(),
            value: SharedString::default(),
            is_checked: false,
            icon: None,
            is_apart: false,
            run: Rc::new(run),
        }
    }
}

const HEIGHT: f32 = 88.;
/// A longer name does not fit into two lines.
const TWO_LINES: usize = 56;
/// How far a key moves the text about a title.
const STEP: f32 = 200.;

impl Desktop {
    pub(super) fn tv_open_list(&mut self, kind: Kind, cx: &mut Context<Self>) {
        self.tv.menu = None;
        if kind == Kind::Filter && self.tv.facets.is_none() {
            self.load_filters(cx, |app, facets| app.tv.facets = Some(facets));
        }
        self.tv.list = Some(List {
            kind,
            at: 0,
            name: SharedString::default(),
            scroll: UniformListScrollHandle::new(),
            text: ScrollHandle::new(),
        });
        let lines = self.tv_lines();
        let at = match kind {
            Kind::Account | Kind::More | Kind::About => 0,
            _ => lines.iter().position(|line| line.is_checked).unwrap_or(0),
        };
        self.tv_select_line(at, &lines);
        if let Some(list) = &self.tv.list {
            list.scroll.scroll_to_item(at, ScrollStrategy::Center);
        }
    }

    /// Opens a list on the line with this name.
    pub(super) fn tv_open_list_on(&mut self, kind: Kind, name: &str, cx: &mut Context<Self>) {
        self.tv_open_list(kind, cx);
        let lines = self.tv_lines();
        let at = lines.iter().position(|line| line.name == name);
        self.tv_select_line(at.unwrap_or(0), &lines);
    }

    fn tv_select_line(&mut self, at: usize, lines: &[Line]) {
        let name = lines.get(at).map(|line| line.name.clone());
        if let Some(list) = &mut self.tv.list {
            list.at = at;
            list.name = name.unwrap_or_default();
            list.scroll.scroll_to_item(at, ScrollStrategy::Nearest);
        }
    }

    /// The lines of the list. The selection stays on its line when there are others now.
    pub(super) fn tv_keep_line(&mut self) -> Vec<Line> {
        let lines = self.tv_lines();
        let Some(list) = &self.tv.list else { return lines };
        let at = list.at;
        let now = find(&lines, at, |line| line.name == list.name);
        if now != Some(at) && !lines.is_empty() {
            // The next title has other tracks and chapters.
            let is_player = matches!(list.kind, Kind::Player(_));
            let chosen = lines.iter().position(|line| line.is_checked).filter(|_| is_player);
            let now = now.or(chosen).unwrap_or(at.min(lines.len() - 1));
            self.tv_select_line(now, &lines);
        }
        lines
    }

    pub(super) fn tv_lines(&self) -> Vec<Line> {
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
                        value: value.map_or(&options.facets[n], |(_, name)| name).clone().into(),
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
                        app.tv_open_list_on(Kind::Filter, browse::FACETS[facet].0, cx);
                    })
                };
                choices.into_iter().flatten().map(line).collect()
            }
            Kind::Version | Kind::Audio | Kind::Subtitles => self.tv_track_lines(kind),
            Kind::More => self.tv_more_lines(),
            Kind::About => Vec::new(),
            Kind::Player(menu) => self.tv_player_lines(menu),
        }
    }

    pub(super) fn tv_list_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let lines = self.tv_keep_line();
        let Some((kind, at)) = self.tv.list.as_ref().map(|list| (list.kind, list.at)) else {
            return;
        };
        if kind == Kind::About && matches!(key, "up" | "down") {
            if let Some(list) = &self.tv.list {
                let step = u(STEP).to_pixels(window.rem_size());
                let y = list.text.offset().y + if key == "up" { step } else { -step };
                let y = y.clamp(-list.text.max_offset().y, px(0.));
                list.text.set_offset(point(px(0.), y));
            }
            return;
        }
        let last = lines.len().saturating_sub(1);
        match key {
            "up" => self.tv_select_line(at.saturating_sub(1), &lines),
            "down" => self.tv_select_line((at + 1).min(last), &lines),
            "enter" => {
                if let Some(line) = lines.get(at) {
                    let run = line.run.clone();
                    run(self, window, cx);
                }
            }
            "left" | "escape" => match kind {
                // Goes back to the line that has opened it.
                Kind::Facet(facet) => self.tv_open_list_on(Kind::Filter, browse::FACETS[facet].0, cx),
                Kind::About => self.tv_open_list_on(Kind::More, title::ABOUT, cx),
                Kind::Player(menu) => self.tv_leave_player_list(menu, cx),
                _ => self.tv.list = None,
            },
            _ => {}
        }
    }

    pub(super) fn tv_list(&self, lines: Vec<Line>, cx: &mut Context<Self>) -> AnyElement {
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
            Kind::Version => "Version".into(),
            Kind::Audio => "Audio".into(),
            Kind::Subtitles => "Subtitles".into(),
            Kind::More | Kind::About => self.tv_opened().map(|item| item.name.clone()).unwrap_or_default(),
            Kind::Player(menu) => menu.title().into(),
        };
        let paint = self.tv.paint;
        let is_text = list.kind == Kind::About;
        let is_player = matches!(list.kind, Kind::Player(_));
        let text = is_text.then(|| self.tv_about(&list.text));
        let lines = uniform_list(
            "tv-lines",
            lines.len(),
            cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
                let at = app.tv.list.as_ref().map_or(0, |list| list.at);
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
            .when(!is_text, |d| d.truncate())
            .child(title);
        let title = self.styles.look(
            title,
            "dialogContainer > focuscontainer dialog actionSheet > actionSheetContent > <h1 actionSheetTitle",
        );
        div()
            .absolute()
            .right_0()
            .top_0()
            .w(u(if is_text { 960. } else { 680. }))
            .h_full()
            .occlude()
            .bg(paint.panel().opacity(if is_player { 0.96 } else { 1. }))
            .shadow(vec![BoxShadow {
                offset: point(px(0.), px(0.)),
                blur_radius: px(32.),
                spread_radius: px(0.),
                color: black().opacity(0.8),
                inset: false,
            }])
            .child(over(panel, &paint).child(title).map(|d| match text {
                Some(text) => d.child(text),
                None => d.child(lines),
            }))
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
                            app.tv_select_line(n, &app.tv_lines());
                            run(app, window, cx);
                            cx.notify();
                        }),
                    )
                    .children(line.icon.map(|icon| Icon::new(icon).size(u(34.))))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .line_clamp(2)
                            .text_ellipsis()
                            // The names of tracks often differ at the end only.
                            .when(line.name.len() > TWO_LINES, |d| d.text_ellipsis_middle())
                            .child(line.name.clone()),
                    )
                    .when(!line.value.is_empty(), |d| d.child(value))
                    .when(line.is_checked, |d| d.child(Icon::new(IconName::Check).size(u(34.)))),
            )
    }
}
