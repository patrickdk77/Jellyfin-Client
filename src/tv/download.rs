//! The downloads on a TV: the page, and the lists at the side that ask what to take along and what to do with it.
use super::{
    list::{Line, apart},
    *,
};
use downloads::{Act, Mark, Wanted, Which};

/// The space above the first line of the page.
const TOP: f32 = 132.;
const PART: f32 = 64.;

/// How high a line is. A poster needs more than the picture of an episode.
fn height(line: &downloads::Line) -> f32 {
    match line.mark {
        _ if !is_wide(&line.item) => 132.,
        Mark::Loading(_) | Mark::Stopped(_) => 126.,
        _ => 112.,
    }
}

fn is_wide(item: &Item) -> bool {
    matches!(item.kind.as_str(), "Episode" | "Video" | "MusicVideo")
}

impl Desktop {
    fn tv_downloads_lines(&self) -> Vec<&downloads::Line> {
        let shown = self.downloads.shown.iter().flat_map(|shown| &shown.parts);
        shown.flat_map(|part| &part.lines).collect()
    }

    /// Whether the page has the line for how many episodes of a show stay here.
    fn tv_downloads_keeps(&self) -> bool {
        let head = self.downloads.shown.as_ref().and_then(|shown| shown.head.as_ref());
        head.is_some_and(|(item, ..)| item.kind == "Series")
    }

    pub(super) fn tv_has_downloads(&self) -> bool {
        self.tv_downloads_keeps() || !self.tv_downloads_lines().is_empty()
    }

    /// Keeps the selection on its line when others come or go.
    pub(super) fn tv_keep_download(&mut self) {
        let extra = usize::from(self.tv_downloads_keeps());
        let ids: Vec<_> = self
            .tv_downloads_lines()
            .iter()
            .map(|line| line.item.id.clone())
            .collect();
        let place = &mut self.tv.place;
        if place.line < extra && place.line_id.is_empty() {
            return;
        }
        let now = find(&ids, place.line.saturating_sub(extra), |id| *id == place.line_id);
        if now.map(|at| at + extra) == Some(place.line) {
            return;
        }
        let is_new = place.line_id.is_empty();
        let at = now.unwrap_or(place.line.saturating_sub(extra).min(ids.len().saturating_sub(1)));
        place.line = at + extra;
        place.line_id = ids.get(at).cloned().unwrap_or_default();
        if now.is_none() && !is_new {
            self.tv_note_move();
        }
    }

    pub(super) fn tv_downloads_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.tv_keep_download();
        if self.tv.is_late(key) {
            return;
        }
        let extra = usize::from(self.tv_downloads_keeps());
        let count = self.tv_downloads_lines().len() + extra;
        let at = self.tv.place.line;
        let next = match key {
            "left" => return self.tv_open_menu(),
            "up" if at == 0 => return self.tv_leave(false, window, cx),
            "up" => at - 1,
            "down" if at + 1 >= count => return self.tv_leave(true, window, cx),
            "down" => at + 1,
            "enter" if at < extra => return self.tv_open_list(Kind::Keep, cx),
            "enter" => {
                let item = self.tv_downloads_lines().get(at - extra).map(|line| line.item.clone());
                self.tv.marked = item;
                if self.tv.marked.is_some() {
                    self.tv_open_list(Kind::Mark, cx);
                }
                return;
            }
            _ => return,
        };
        self.tv.place.line = next;
        let line = next
            .checked_sub(extra)
            .and_then(|at| self.tv_downloads_lines().get(at).copied());
        self.tv.place.line_id = line.map(|line| line.item.id.clone()).unwrap_or_default();
    }

    pub(super) fn tv_downloads(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Div {
        self.tv_keep_download();
        let paint = self.tv.paint;
        let (screen, _) = self.tv.screen;
        let title = |text: String| {
            let title = div()
                .truncate()
                .text_size(u(48.))
                .line_height(u(66.))
                .font_weight(FontWeight::BOLD)
                .child(text);
            self.styles
                .look(title, "skinHeader > headerTop > headerLeft > <h3 pageTitle")
        };
        let shown = self.downloads.shown.clone();
        let open = match &self.page {
            Page::Downloads(open) => open.clone(),
            _ => None,
        };
        let head = shown.as_ref().and_then(|shown| shown.head.clone());
        let (name, facts) = match &head {
            Some((item, facts, _)) => (item.name.clone(), facts.clone()),
            None => (t!("Downloads").to_owned(), downloads::room(&self.downloads.overview)),
        };
        let facts = div()
            .truncate()
            .text_size(u(28.))
            .text_color(paint.dim(0.62))
            .child(facts);
        let head_line = div()
            .absolute()
            .left(u(LEFT))
            .top(u(48.))
            .w(u(screen - LEFT - self.tv_head_end()))
            .flex()
            .items_center()
            .gap(u(48.))
            .child(title(name).flex_none().max_w(relative(0.6)))
            .child(facts.flex_1().min_w_0());
        let page = div().size_full().child(head_line);
        let message = |glyph: IconName, title: String, text: String| {
            div()
                .absolute()
                .inset_0()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(u(16.))
                .child(Icon::new(glyph).size(u(84.)).text_color(paint.dim(0.55)))
                .child(div().text_size(u(40.)).font_weight(FontWeight::SEMIBOLD).child(title))
                .child(
                    div()
                        .max_w(u(1100.))
                        .text_center()
                        .text_size(u(30.))
                        .text_color(paint.dim(0.72))
                        .child(text),
                )
        };
        if let Some(moving) = self.downloads.moving.clone() {
            return page.child(message(IconName::Download, moving, String::new()));
        }
        if self.downloads.gone.is_some() {
            return page.child(message(
                IconName::Unplug,
                t!("The place with your downloads is not there.").into(),
                t!("Is the drive connected? Nothing is lost, the app only waits for it.").into(),
            ));
        }
        let Some(shown) = shown.filter(|shown| shown.open == open) else {
            return page;
        };
        // The page of a show has its line for the next episodes, also without an episode.
        if shown.parts.is_empty() && head.is_none() {
            return page.child(message(
                IconName::Download,
                t!("Nothing is downloaded").into(),
                t!("Open a film, a show or an album, then the dots, then Download.").into(),
            ));
        }
        let selects = self.tv_selects(Spot::Lines);
        let selected = selects.then_some(self.tv.place.line);
        let mut column = div()
            .id("tv-downloads")
            .absolute()
            .left(u(LEFT - 32.))
            .right(u(RIGHT - 32.))
            .top(u(TOP))
            .bottom(u(54.))
            .overflow_y_scroll()
            .track_scroll(&self.tv.downloads)
            .flex()
            .flex_col();
        let (mut n, mut child, mut selected_child) = (0, 0, None);
        if let Some((.., keep)) = head.filter(|(item, ..)| item.kind == "Series") {
            let choices = downloads::keep_choices();
            let value = choices.into_iter().find(|(count, _)| *count == keep);
            let line = Line {
                value: value.map(|(_, name)| name).unwrap_or_default().into(),
                ..Line::new(t!("Keep the next here"), |_, _, _| {})
            };
            let is_selected = selected == Some(0);
            selected_child = is_selected.then_some(0);
            column = column.child(self.tv_line(0, &line, is_selected, &paint, cx).flex_none());
            (n, child) = (1, 1);
        }
        for part in &shown.parts {
            if !part.name.is_empty() {
                let name = div()
                    .flex_none()
                    .h(u(PART))
                    .px(u(32.))
                    .flex()
                    .items_end()
                    .pb(u(6.))
                    .text_size(u(30.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(part.name.clone());
                column = column.child(name);
                child += 1;
            }
            for line in &part.lines {
                let is_selected = selected == Some(n);
                if is_selected {
                    selected_child = Some(child);
                }
                column = column.child(self.tv_download(n, line, is_selected, cx));
                n += 1;
                child += 1;
            }
        }
        if let Some(at) = selected_child {
            self.tv.downloads.scroll_to_item(at);
        }
        page.child(column)
    }

    fn tv_download(&self, n: usize, line: &downloads::Line, is_selected: bool, cx: &mut Context<Self>) -> Div {
        let paint = self.tv.paint;
        let is_wide = is_wide(&line.item);
        let is_square = matches!(
            line.item.kind.as_str(),
            "Audio" | "MusicAlbum" | "Playlist" | "AudioBook"
        );
        let [width, tall] = match (is_wide, is_square) {
            (true, _) => [146., 82.],
            (_, true) => [104., 104.],
            _ => [70., 104.],
        };
        let art = self.picture_url(&line.item, is_wide).and_then(|url| self.artwork(url));
        let art = art.map(|image| img(image).size_full().rounded(u(9.)).object_fit(ObjectFit::Cover));
        let picture = div()
            .w(u(width))
            .h(u(tall))
            .rounded(u(9.))
            .overflow_hidden()
            .bg(paint.dim(0.1))
            .children(art);
        let quiet = if is_selected {
            paint.on_fill.opacity(0.7)
        } else {
            paint.dim(0.62)
        };
        let warning = matches!(line.mark, Mark::Failed(_)).then(|| {
            Icon::new(IconName::TriangleAlert)
                .size(u(26.))
                .flex_none()
                .text_color(rgb(0xff8a7a))
        });
        let bar = line.percent().map(|percent| {
            let full = div().h_full().w(relative(percent / 100.)).bg(paint.accent);
            div()
                .mt(u(10.))
                .h(u(7.))
                .rounded_full()
                .overflow_hidden()
                .bg(if is_selected {
                    paint.on_fill.opacity(0.22)
                } else {
                    paint.dim(0.22)
                })
                .child(full)
        });
        let facts = div()
            .flex()
            .items_center()
            .gap(u(10.))
            .text_size(u(25.))
            .line_height(u(34.))
            .text_color(quiet)
            .children(warning)
            .child(div().min_w_0().truncate().child(line.facts.clone()));
        let words = div()
            .flex_1()
            .min_w_0()
            .child(div().truncate().line_height(u(42.)).child(line.name.clone()))
            .child(facts)
            .children(bar);
        let row = div()
            .flex_none()
            .h(u(height(line)))
            .rounded(u(16.))
            .px(u(32.))
            .gap(u(30.))
            .flex()
            .items_center()
            .text_size(u(30.));
        button(row, &paint, is_selected)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |app, _, window, cx| {
                    app.tv.place.line = n;
                    app.tv.place.spot = Spot::Lines;
                    app.tv.place.line_id.clear();
                    app.tv_downloads_key("enter", window, cx);
                    cx.notify();
                }),
            )
            .child(div().w(u(146.)).flex_none().flex().justify_center().child(picture))
            .child(words)
            .child(
                div()
                    .flex_none()
                    .text_size(u(27.))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(quiet)
                    .child(line.right.join(", ")),
            )
    }

    /// What can be done with the title of a mark, or with a line of the page.
    pub(super) fn tv_mark_lines(&self) -> Vec<Line> {
        let (Some(item), Some(store)) = (&self.tv.marked, &self.downloads.store) else {
            return Vec::new();
        };
        // A show has none while nothing of it is here.
        let keeps = store.parent(&item.id).is_some_and(|parent| parent.keep.is_some());
        let Some(mark) = self.mark_of(&item.id).or(keeps.then_some(Mark::Here)) else {
            return Vec::new();
        };
        let is_page = matches!(self.page, Page::Downloads(_));
        let mut acts = downloads::acts(store, mark, item);
        if is_page && mark == Mark::Here && store.title(&item.id).is_some() {
            acts.insert(0, Act::Play);
        }
        acts.retain(|act| *act != Act::Quality || !self.is_away());
        let line = |act: Act| {
            let item = item.clone();
            Line {
                icon: Some(act.icon()),
                ..Line::new(act.name(), move |app, window, cx| {
                    app.tv.list = None;
                    app.act(act, &item, window, cx);
                })
            }
        };
        let mut lines: Vec<_> = acts.into_iter().map(line).collect();
        if is_page {
            let is_stopped = self.downloads.overview.is_stopped;
            let is_open = |mark: &Mark| matches!(mark, Mark::Waiting | Mark::Loading(_));
            let name = if is_stopped {
                t!("Go on with all downloads")
            } else {
                t!("Stop all downloads")
            };
            let glyph = if is_stopped {
                IconName::Play
            } else {
                IconName::CirclePause
            };
            let stop = self.downloads.overview.marks.values().any(is_open).then(|| Line {
                icon: Some(glyph),
                ..Line::new(name, move |app, _, _| {
                    app.tv.list = None;
                    app.stop_downloads(!is_stopped);
                })
            });
            let watched = Line {
                icon: Some(IconName::Check),
                ..Line::new(t!("Remove what is watched"), |app, _, _| {
                    app.tv.list = None;
                    app.remove_watched_downloads();
                })
            };
            let all = Line {
                icon: Some(IconName::Trash),
                ..Line::new(t!("Remove everything"), |app, _, cx| {
                    app.tv_open_list(Kind::Ask(Question::Downloads), cx)
                })
            };
            let rest = [watched, all].into_iter().filter(|_| mark == Mark::Here);
            lines.extend(apart(stop.into_iter().chain(rest)));
        }
        lines
    }

    /// The mark on a card. Without the server everything on the page is here.
    pub(super) fn tv_download_mark(&self, item: &Item) -> Option<Mark> {
        self.mark_of(&item.id).filter(|_| !self.is_away())
    }

    /// What the list says about the download.
    pub(super) fn tv_mark_text(&self) -> String {
        let (Some(item), Some(store)) = (&self.tv.marked, &self.downloads.store) else {
            return String::new();
        };
        let text = downloads::describe(store, &self.downloads.overview, item);
        match downloads::short_name(item) {
            short if short != item.name && matches!(self.page, Page::Downloads(_)) => format!("{short}. {text}"),
            _ => text,
        }
    }

    /// Opens the list of the mark of the title that is open.
    pub(super) fn tv_open_mark(&mut self, cx: &mut Context<Self>) {
        self.tv.marked = self.tv_opened().cloned();
        self.tv_open_list(Kind::Mark, cx);
    }

    /// How many episodes of the open show stay here.
    pub(super) fn tv_keep_lines(&self) -> Vec<Line> {
        let head = self.downloads.shown.as_ref().and_then(|shown| shown.head.clone());
        let Some((item, _, keep)) = head else { return Vec::new() };
        let choice = |(count, name): (Option<usize>, String)| {
            let item = item.clone();
            Line::choice(&name, count == keep, move |app, _, _| {
                app.keep_episodes(item.clone(), count)
            })
        };
        downloads::keep_choices().into_iter().map(choice).collect()
    }

    /// Opens the list that asks what to take along.
    pub(crate) fn tv_ask_download(&mut self, wanted: Wanted, cx: &mut Context<Self>) {
        self.tv.wanted = Some(Box::new(wanted));
        self.tv_open_list(Kind::Wanted, cx);
    }

    fn tv_change_wanted(&mut self, change: impl FnOnce(&mut Wanted)) {
        if let Some(wanted) = &mut self.tv.wanted {
            change(wanted);
        }
    }

    /// A film starts to load with OK on a quality. A show has more to choose, so OK on a line changes it.
    pub(super) fn tv_wanted_lines(&self) -> Vec<Line> {
        let Some(wanted) = &self.tv.wanted else {
            return Vec::new();
        };
        let start = |app: &mut Self, cx: &mut Context<Self>| {
            app.tv.list = None;
            if let Some(wanted) = app.tv.wanted.take() {
                app.start_download(*wanted, cx);
            }
        };
        let titles = wanted.chosen(wanted.which);
        if wanted.is_single() {
            let line = |quality: Option<jfc_core::quality::Quality>| {
                let original = wanted.opened().filter(|_| quality.is_none());
                let facts = original.filter(|source| source.video().is_some()).map(|source| {
                    let facts = jfc_core::quality::version_labels(std::slice::from_ref(source)).remove(0);
                    t!("%{facts}, all sound tracks", facts = facts)
                });
                Line {
                    value: wanted.size(&titles, quality).into(),
                    about: facts.unwrap_or_default().into(),
                    ..Line::new(&downloads::quality_label(quality), move |app, _, cx| {
                        app.tv_change_wanted(|wanted| wanted.quality = quality);
                        start(app, cx);
                    })
                }
            };
            return wanted.qualities().into_iter().map(line).collect();
        }
        let mut lines = Vec::new();
        if wanted.is_show() {
            for which in [Which::All, Which::NotWatched, Which::Next] {
                let titles = wanted.chosen(which);
                if titles.is_empty() {
                    continue;
                }
                lines.push(Line {
                    value: wanted.size(&titles, wanted.quality).into(),
                    is_checked: wanted.which == which,
                    ..Line::new(&wanted.which_name(which), move |app, _, _| {
                        app.tv_change_wanted(|wanted| {
                            if which == Which::Next && wanted.which == which {
                                // Another OK takes the next number.
                                let counts = downloads::COUNTS;
                                let at = counts.iter().position(|count| *count == wanted.count);
                                wanted.count = counts[(at.unwrap_or(0) + 1) % counts.len()];
                            }
                            wanted.which = which;
                        });
                    })
                });
            }
        }
        let mut more = Vec::new();
        if wanted.may_keep() {
            more.push(Line {
                value: if wanted.keep { t!("On") } else { t!("Off") }.into(),
                about: t!("A watched one goes away, the next comes").into(),
                ..Line::new(&wanted.keep_name(), |app, _, _| {
                    app.tv_change_wanted(|wanted| wanted.keep = !wanted.keep)
                })
            });
        }
        let qualities = wanted.qualities();
        if qualities.len() > 1 {
            more.push(Line {
                value: downloads::quality_label(wanted.quality).into(),
                ..Line::new(t!("Quality"), |app, _, _| {
                    app.tv_change_wanted(|wanted| {
                        let steps = wanted.qualities();
                        let at = steps.iter().position(|step| *step == wanted.quality);
                        wanted.quality = steps[(at.unwrap_or(0) + 1) % steps.len()];
                    });
                })
            });
        }
        lines.extend(apart(more));
        let size = if wanted.is_show() {
            String::new()
        } else {
            wanted.size(&titles, wanted.quality)
        };
        lines.push(Line {
            icon: Some(IconName::Download),
            value: size.into(),
            is_apart: true,
            ..Line::new(t!("Download"), move |app, _, cx| start(app, cx))
        });
        lines
    }

    /// What the list says below its lines.
    pub(super) fn tv_wanted_text(&self) -> String {
        let Some(wanted) = &self.tv.wanted else {
            return String::new();
        };
        let free = wanted.free.map(downloads::free_text).unwrap_or_default();
        let converts = wanted.is_single() && wanted.qualities().len() > 1;
        if converts || wanted.quality.is_some() {
            format!(
                "{} {free}",
                t!(
                    "Without \"%{original}\" the server converts while it loads.",
                    original = t!("Original", context = "quality")
                )
            )
        } else {
            free
        }
    }

    /// What signing out does with the downloads. The first line changes nothing.
    pub(super) fn tv_sign_out_lines(&self) -> Vec<Line> {
        let answer = |name: &str, deletes: bool| {
            Line::new(name, move |app, window, cx| {
                app.tv.list = None;
                app.sign_out(deletes, window, cx);
            })
        };
        vec![
            Line::new(t!("Stay signed in"), |app, _, _| app.tv.list = None),
            answer(t!("Sign out, keep the downloads"), false),
            answer(t!("Sign out, delete the downloads"), true),
        ]
    }
}
