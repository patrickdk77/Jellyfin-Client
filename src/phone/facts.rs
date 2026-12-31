//! What the page of a title says about it: the line below its name, the text, and the list of facts.

use super::{
    Screen,
    dialog::Parts,
    frame::Sheet,
    parts::{Look, with_font, words},
    player::filled,
    sheet::{End, phone_head},
};
use crate::{
    Desktop,
    browse::{self, LibraryOptions, Page},
    clock_format, has_browser,
    look::{self, Part, Place},
    tv::{self, length},
};
use gpui_kit::{assets::IconName, prelude::*, *};
use jfc_core::{api::Item, quality::format_label, store::Ui};
use jfc_text::{number, plural, t, texts};

/// The height of a line of the list that says something, and of one that opens something, in dp.
const LINE: f32 = 28.;
const TARGET: f32 = 48.;
/// How wide the names in the list are, in dp.
const NAME: f32 = 96.;
/// With more values than this a line opens a sheet with all of them.
const BESIDE: usize = 3;
/// The height of a line of that sheet, in dp.
const ENTRY: f32 = 52.;

/// One of the facts below the name of a title.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Fact {
    Text(String),
    /// It has a frame.
    Tag(String),
    /// It has a star.
    Rating(String),
}

/// What a value in the list of facts opens.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Goal {
    Person(String),
    /// The titles of the library that have the same value for this entry of `browse::FACETS`.
    Facet(usize),
    Link(String),
}

/// The lines of the list.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Topic {
    Genres,
    Directors,
    Studios,
    Tags,
    Released,
    Ends,
    Links,
}

pub(super) struct Line {
    pub(super) topic: Topic,
    pub(super) values: Vec<(String, Option<Goal>)>,
}

/// What the page knows besides the title itself.
#[derive(Default)]
pub(super) struct Known {
    /// The seasons of a show without the specials, or the episodes of a season.
    pub(super) parts: usize,
    /// How long the open version is, in seconds.
    pub(super) time: Option<f64>,
    /// When a film would be over, if it stands in the line and not in the list.
    pub(super) end: Option<String>,
    /// The line has room for the genres.
    pub(super) is_wide: bool,
}

impl Topic {
    /// Its name in English.
    fn name(self, is_one: bool) -> &'static str {
        match (self, is_one) {
            (Self::Genres, _) => texts!("Genres"),
            (Self::Directors, true) => texts!("Director"),
            (Self::Directors, false) => texts!("Directors"),
            (Self::Studios, true) => texts!("Studio"),
            (Self::Studios, false) => texts!("Studios"),
            (Self::Tags, _) => texts!("Tags"),
            (Self::Released, _) => texts!("Released"),
            (Self::Ends, _) => texts!("Ends at"),
            (Self::Links, _) => texts!("Links"),
        }
    }

    /// How the settings call it, which can hide it on the page of an episode.
    fn setting(self) -> &'static str {
        match self {
            Self::Genres => "Genres",
            Self::Directors => "Directors",
            Self::Studios => "Studios",
            Self::Tags => "Tags",
            Self::Released => "Release date",
            Self::Ends => "Ends at",
            Self::Links => "Provider links",
        }
    }
}

/// The line below the name.
pub(super) fn facts(item: &Item, ui: &Ui, known: &Known) -> Vec<Fact> {
    let is_shown = |name: &str| Desktop::is_info_shown(ui, item, name);
    let mut facts = Vec::new();
    match item.kind.as_str() {
        "Series" => {
            let years = browse::series_years(item, |start, end| match end {
                Some(end) => t!("%{first} to %{last}", first = start, last = end),
                None => t!("%{year} to Present", year = start),
            });
            facts.extend(years.map(Fact::Text));
            let seasons = plural!("%{count} season", "%{count} seasons", count = known.parts);
            facts.extend((known.parts > 0).then_some(Fact::Text(seasons)));
        }
        "Season" => {
            let episodes = plural!("%{count} episode", "%{count} episodes", count = known.parts);
            facts.extend((known.parts > 0).then_some(Fact::Text(episodes)));
            facts.extend(tv::unwatched(item).map(Fact::Text));
        }
        "Episode" => {
            let number = item.index_number.filter(|_| is_shown("Season and episode"));
            facts.extend(number.map(|number| {
                Fact::Text(match item.parent_index_number {
                    Some(season) => t!("Season %{season}, episode %{number}", season = season, number = number),
                    None => t!("Episode %{number}", number = number),
                })
            }));
        }
        _ => facts.extend(item.production_year.map(|year| Fact::Text(year.to_string()))),
    }
    let time = known.time.filter(|time| *time > 0. && is_shown("Runtime"));
    facts.extend(time.map(|time| Fact::Text(length(time))));
    if item.kind == "Episode" && is_shown("Release date") {
        facts.extend(browse::release_date(item, &ui.date_format).map(Fact::Text));
    }
    facts.extend(known.end.clone().map(Fact::Text));
    let rating = item.official_rating.clone().filter(|rating| !rating.is_empty());
    facts.extend(rating.filter(|_| is_shown("Age rating")).map(Fact::Tag));
    let stars = item.community_rating.filter(|_| is_shown("Rating"));
    facts.extend(stars.map(|stars| Fact::Rating(number(stars, 1))));
    // With several versions this is on the button that chooses one.
    if let [source] = &*item.media_sources
        && source.video().is_some()
    {
        facts.push(Fact::Tag(format_label(source)));
    }
    if known.is_wide && !item.genres.is_empty() && item.kind != "Episode" {
        facts.push(Fact::Text(item.genres.join(", ")));
    }
    facts
}

/// The list of facts. `end` is when the film would be over. Without the server only the links lead somewhere.
pub(super) fn about(item: &Item, ui: &Ui, end: Option<String>, is_away: bool) -> Vec<Line> {
    let facet = |topic, facet: usize, names: Vec<&str>| {
        let value = |name: &str| (name.to_owned(), (!is_away).then_some(Goal::Facet(facet)));
        let values = names.into_iter().filter(|name| !name.is_empty()).map(value).collect();
        Line { topic, values }
    };
    let text = |topic, text: Option<String>| Line {
        topic,
        values: text.into_iter().map(|text| (text, None)).collect(),
    };
    let directors = item.people.iter().filter(|person| person.kind == "Director");
    let directors = directors.map(|person| {
        let goal = Goal::Person(person.id.clone());
        (person.name.clone(), (!is_away && !person.id.is_empty()).then_some(goal))
    });
    let links = item.external_urls.iter().filter(|_| has_browser()).filter_map(|link| {
        let url = url::Url::parse(&link.url).ok();
        let url = url.filter(|url| matches!(url.scheme(), "https" | "http"))?;
        Some((link.name.clone(), Some(Goal::Link(url.into()))))
    });
    let is_dated = !matches!(
        item.kind.as_str(),
        "Episode" | "Season" | "Person" | "BoxSet" | "Folder"
    );
    let date = browse::release_date(item, &ui.date_format).filter(|_| is_dated);
    let lines = [
        facet(Topic::Genres, 0, item.genres.iter().map(String::as_str).collect()),
        Line {
            topic: Topic::Directors,
            values: directors.collect(),
        },
        facet(
            Topic::Studios,
            4,
            item.studios.iter().map(|studio| studio.name.as_str()).collect(),
        ),
        facet(Topic::Tags, 3, item.tags.iter().map(String::as_str).collect()),
        text(Topic::Released, date),
        text(Topic::Ends, end),
        Line {
            topic: Topic::Links,
            values: links.collect(),
        },
    ];
    let is_shown = |line: &Line| !line.values.is_empty() && Desktop::is_info_shown(ui, item, line.topic.setting());
    lines.into_iter().filter(is_shown).collect()
}

/// The start of the last line that is shown of a text, if it has more than `whole` lines. `lines` are where they start.
fn last_line(lines: &[usize], shown: usize, whole: usize) -> Option<usize> {
    (lines.len() > whole.max(shown)).then(|| lines[shown - 1])
}

impl Desktop {
    /// The line with the facts. It goes on in the next one where the screen ends.
    pub(super) fn phone_facts(&self, facts: Vec<Fact>, size: f32, look: &Look, screen: &Screen) -> Div {
        let side = |side: f32| screen.dp(side);
        let [spot, rating] = [Part::Facts, Part::Rating].map(|part| part.at(Place::Title));
        let ink = if look::now().is_plain() {
            look.soft(0.72)
        } else {
            look::legible(spot.ink(0xe0e5eb), look.paper)
        };
        // The one of a theme has a ground or a border, or neither of them.
        let tag = |tag: Div| {
            if look::now().is_plain() || !rating.is_boxed() {
                return tag;
            }
            let own = look::legible(rating.ink(0xe0e5eb), rating.over(look.paper));
            Part::Rating.dress(tag.border_0()).text_color(own)
        };
        let facts = facts.into_iter().map(|fact| {
            let line = div().flex_none().max_w_full().truncate();
            match fact {
                Fact::Text(text) => line.child(text),
                Fact::Tag(text) => tag(line.rounded(side(4.)).border_1().border_color(look.ink.opacity(0.45)))
                    .px(side(5.))
                    .text_size(side(size - 2.))
                    .line_height(side(size + 4.))
                    .child(text),
                Fact::Rating(text) => {
                    let star = filled(IconName::Star, "stroke-width=\"2\"").size(side(size - 1.));
                    line.flex().items_center().gap(side(4.)).child(star).child(text)
                }
            }
        });
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(side(12.))
            .gap_y(side(2.))
            .text_size(side(size))
            .line_height(side(size * 1.35))
            .map(|d| Part::Facts.font(d))
            .text_color(ink)
            .children(facts)
    }

    /// The part of a text that has room in `shown` lines before "more". `None` if it has not more than `whole` lines.
    fn phone_cut(
        &self,
        text: &SharedString,
        size: Pixels,
        [width, room]: [Pixels; 2],
        [shown, whole]: [usize; 2],
        window: &Window,
    ) -> Option<String> {
        let mut style = window.text_style();
        style.refine(&with_font(StyleRefinement::default()).text);
        style.refine(&Part::Plot.on(StyleRefinement::default()).text);
        let runs = [style.to_run(text.len())];
        let system = window.text_system();
        let shaped = system.shape_text(text.clone(), size, &runs, Some(width), None).ok()?;
        let (mut starts, mut start) = (Vec::new(), 0);
        for line in &shaped {
            starts.push(start);
            starts.extend(line.wrap_boundaries().iter().filter_map(|end| {
                let glyph = line.runs().get(end.run_ix)?.glyphs.get(end.glyph_ix)?;
                Some(start + glyph.index)
            }));
            start += line.len() + 1;
        }
        let last = last_line(&starts, shown, whole)?;
        let rest = text.get(last..)?.lines().next().unwrap_or_default().to_owned();
        let runs = [style.to_run(rest.len())];
        let mut wrapper = system.line_wrapper(style.font(), size);
        let end = "\u{2026}";
        let (rest, _) = wrapper.truncate_line(rest.into(), width - room, end, &runs, TruncateFrom::End);
        let rest = rest.trim_end_matches(end).trim_end();
        Some(format!("{}{rest}{end}", &text[..last]))
    }

    /// The text about a title. A tap shows all of it, and the next one only its start again. `lines` says how many are
    /// shown, and up to how many the text is whole.
    pub(super) fn phone_plot(
        &self,
        item: &Item,
        [width, size]: [f32; 2],
        lines: [usize; 2],
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let look = &self.phone_look();
        let side = |side: f32| screen.dp(side);
        let is_shown = Self::is_info_shown(&self.settings.ui, item, "Description");
        let text = item.overview.as_deref().map(str::trim).filter(|text| !text.is_empty());
        let text = match text {
            Some(text) => text,
            None if item.kind == "Episode" => t!("No episode description available"),
            None => return None,
        };
        let text = SharedString::from(text.to_owned());
        let more = t!("more");
        let block = div()
            .w(side(width))
            .max_w_full()
            .text_size(side(size))
            .line_height(side(size * 1.45));
        let block = Part::Plot.on(block);
        let ink = if look::now().is_plain() {
            look.ink.opacity(0.86)
        } else {
            look::legible(Part::Plot.at(Place::Title).ink(0xf6f6f6), look.paper)
        };
        let block = block.text_color(ink);
        // Letters of other languages can be twice as wide.
        let room = side(size * 0.62 * jfc_text::letters(more) as f32 + 14.);
        let cut = self.phone_cut(&text, side(size), [side(width), room], lines, window);
        let block = is_shown.then_some(block)?;
        let Some(cut) = cut else {
            return Some(block.child(text).into_any_element());
        };
        let is_open = self.phone.plot.as_ref() == Some(&item.id);
        let id = item.id.clone();
        let more = div()
            .absolute()
            .right_0()
            .bottom_0()
            .text_color(look.link())
            .font_weight(FontWeight::MEDIUM)
            .child(more);
        let block = block
            .id("plot")
            .role(Role::Button)
            .aria_label(text.clone())
            .aria_expanded(is_open)
            .min_h(side(TARGET))
            .cursor_pointer()
            .on_click(cx.listener(move |app, _, window, cx| {
                app.phone.plot = (!is_open).then(|| id.clone());
                cx.notify();
                // A shorter page can end above the place that it was scrolled to. The line at the top follows then.
                cx.on_next_frame(window, |_, _, cx| cx.notify());
            }));
        let words = if is_open {
            div().child(text)
        } else {
            div().relative().child(cut).child(more)
        };
        Some(block.child(words).into_any_element())
    }

    /// Opens what a value of the list stands for.
    fn phone_open_goal(&mut self, goal: &Goal, value: &str, cx: &mut Context<Self>) {
        self.phone.sheet = None;
        match goal {
            Goal::Person(id) => self.open(id.clone(), cx),
            Goal::Link(url) => self.open_link(url, cx),
            Goal::Facet(facet) => self.phone_open_facet(*facet, value.to_owned(), cx),
        }
    }

    /// Opens the titles with the same genre, studio or tag, in the library of the title that is open.
    fn phone_open_facet(&mut self, facet: usize, value: String, cx: &mut Context<Self>) {
        let Some(id) = self.tv_opened().map(|item| item.id.clone()) else {
            return;
        };
        let page = self.page.clone();
        self.run_task(
            cx,
            move |client| client.ancestors(&id),
            move |app, above, cx| {
                if app.page != page {
                    return;
                }
                let known = app.libraries.iter();
                let known = known.filter(|(id, ..)| above.iter().any(|folder| folder.id == *id));
                let folder = above.iter().filter(|folder| folder.kind == "CollectionFolder");
                let folder = folder.map(|folder| {
                    let kind = folder.collection_type.clone().unwrap_or_default();
                    (folder.id.clone(), folder.name.clone(), kind)
                });
                let Some((id, name, kind)) = known.cloned().chain(folder).next() else {
                    app.notice = t!("This could not be loaded").into();
                    return;
                };
                let mut options = LibraryOptions {
                    kind,
                    opened: Some(facet),
                    ..Default::default()
                };
                options.facets[facet] = value;
                app.go(Page::Library(id, name, options), cx);
            },
        );
    }

    /// The list of facts of the page.
    fn phone_about_lines(&self, screen: &Screen) -> Vec<Line> {
        let Some(item) = &self.content.item else {
            return Vec::new();
        };
        // On a tablet it stands below the name.
        let end = self.phone_end(item).filter(|_| !item.is_folder && !screen.is_tablet());
        about(item, &self.settings.ui, end, self.is_away())
    }

    /// How long the open version of a title is, in seconds.
    pub(super) fn phone_time(&self, item: &Item) -> Option<f64> {
        let source = self.opened_source(item).and_then(|source| source.run_time_ticks);
        source.map(|ticks| ticks as f64 / 1e7).or_else(|| item.duration())
    }

    /// When the title would be over if it started now.
    pub(super) fn phone_end(&self, item: &Item) -> Option<String> {
        let now = jiff::Zoned::now();
        browse::end(clock_format(), &now, self.phone_time(item)?, item.resume_position())
    }

    pub(super) fn phone_about(&self, look: &Look, screen: &Screen, cx: &mut Context<Self>) -> Option<Div> {
        let side = |side: f32| screen.dp(side);
        let lines = self.phone_about_lines(screen);
        if lines.is_empty() {
            return None;
        }
        // A finger needs the height, and lines of two heights would look like two lists.
        let has_goals = lines
            .iter()
            .flat_map(|line| &line.values)
            .any(|(_, goal)| goal.is_some());
        let height = if has_goals { TARGET } else { LINE };
        let look = &look.on(Part::Groups, Part::Group);
        let fact = |el: Div, part: Part| {
            if look::now().is_plain() {
                return el;
            }
            let ink = part.at(Place::Title).ink(0xa9a9a9);
            part.font(el).text_color(look::legible(ink, look.paper))
        };
        let lines = lines.into_iter().map(|line| {
            let Line { topic, values } = line;
            let name = t(topic.name(values.len() == 1));
            let opens = values.iter().any(|(_, goal)| goal.is_some());
            let row = div().flex().items_start().min_h(side(height)).line_height(side(19.));
            // The words stand in the middle of the first line.
            let above = side((height - 19.) / 2.);
            let label = div()
                .flex_none()
                .w(side(NAME))
                .pt(above)
                .text_color(look.low())
                .map(|d| fact(d, Part::GroupName))
                .child(name);
            let row = row.child(label);
            let color = match topic {
                Topic::Tags => look.ink,
                _ if look::now().is_plain() => look.link(),
                _ => look::legible(Part::Link.at(Place::Title).ink(0xf6f6f6), look.paper),
            };
            if !opens || values.len() > BESIDE || topic == Topic::Tags && values.len() > 1 {
                let names: Vec<_> = values.iter().map(|(name, _)| name.as_str()).collect();
                let names = names.join(", ");
                let text = div().flex_1().min_w_0().py(above);
                let row = row.id(name);
                if !opens {
                    return row.child(text.child(names)).into_any_element();
                }
                let row = row.role(Role::Button).aria_label(format!("{name}: {names}"));
                let open = cx.listener(move |app, _, _, cx| {
                    if let Some(item) = app.tv_opened() {
                        app.phone_open_sheet(Sheet::Facts(topic, item.id.clone()), cx);
                    }
                });
                let row = row.cursor_pointer().on_click(open);
                return row.child(text.text_color(color).child(names)).into_any_element();
            }
            let last = values.len() - 1;
            let values = values.into_iter().enumerate().map(|(n, (value, goal))| {
                let comma = (n < last && topic != Topic::Links).then_some(",");
                let link = words(side(14.), 1.35).text_color(color).child(value.clone());
                let link = div()
                    .id((name, n))
                    .h(side(TARGET))
                    .min_w(side(TARGET))
                    .max_w_full()
                    .pr(side(if topic == Topic::Links { 12. } else { 5. }))
                    .flex()
                    .items_center()
                    .child(link)
                    .children(comma);
                let Some(goal) = goal else {
                    return link.into_any_element();
                };
                link.role(if topic == Topic::Links {
                    Role::Link
                } else {
                    Role::Button
                })
                .aria_label(format!("{name}: {value}"))
                .cursor_pointer()
                .on_click(cx.listener(move |app, _, _, cx| app.phone_open_goal(&goal, &value, cx)))
                .into_any_element()
            });
            let values = div().flex_1().min_w_0().flex().flex_wrap().children(values);
            row.child(values).into_any_element()
        });
        let is_boxed = Part::Groups.at(Place::Title).is_boxed();
        let list = Part::Groups
            .dress(div())
            .when(is_boxed, |d| d.px(side(12.)).py(side(4.)));
        Some(list.text_size(side(14.)).children(lines))
    }

    /// All values of a line of the list, each on its own.
    pub(super) fn phone_fact_lines(&self, topic: Topic, screen: &Screen, cx: &mut Context<Self>) -> Option<Parts> {
        let line = self
            .phone_about_lines(screen)
            .into_iter()
            .find(|line| line.topic == topic)?;
        let head = phone_head(screen, t(topic.name(false)).into(), None, Vec::new());
        let lines = line.values.into_iter().enumerate().filter_map(|(n, (value, goal))| {
            let goal = goal?;
            let words = [value.clone().into(), SharedString::default()];
            let line = self.phone_line(screen, ("fact", n), None, words, End::Arrow);
            let line = line
                .min_h(screen.dp(ENTRY))
                .role(Role::Button)
                .aria_label(value.clone());
            let open = cx.listener(move |app, _, _, cx| app.phone_open_goal(&goal, &value, cx));
            Some(line.on_click(open).into_any_element())
        });
        Some((head, lines.collect()))
    }
}

#[cfg(test)]
mod tests {
    use super::{Fact, Goal, Item, Known, Topic, Ui, about, facts, last_line};
    use crate::{browse::FACETS, ui::EPISODE_INFO};
    use serde_json::{Value, json};

    fn item(value: Value) -> Item {
        serde_json::from_value(value).unwrap()
    }

    fn film() -> Value {
        json!({
            "Type": "Movie", "ProductionYear": 2019, "PremiereDate": "2019-10-04T00:00:00Z", "OfficialRating": "PG-13",
            "CommunityRating": 7.8, "Genres": ["Drama", "Mystery"], "Tags": ["coast"],
            "Studios": [{"Name": "Low Tide Pictures"}],
            "People": [
                {"Id": "a", "Name": "Mara Lind", "Type": "Actor"},
                {"Id": "d", "Name": "Edda Crane", "Type": "Director"},
            ],
            "ExternalUrls": [
                {"Name": "IMDb", "Url": "https://www.example.com/title"},
                {"Name": "Player", "Url": "plugin://video/play"},
            ],
        })
    }

    fn episode() -> Value {
        json!({
            "Type": "Episode", "IndexNumber": 4, "ParentIndexNumber": 2, "PremiereDate": "2023-05-12T00:00:00Z",
            "OfficialRating": "TV-14", "CommunityRating": 8.4, "Genres": ["Drama"],
            "MediaSources": [{"Id": "a", "MediaStreams": [
                {"Type": "Video", "Codec": "h264", "Width": 1920, "Height": 1080},
            ]}],
        })
    }

    fn words(facts: &[Fact]) -> Vec<String> {
        let word = |fact: &Fact| match fact {
            Fact::Text(text) => text.clone(),
            Fact::Tag(text) => format!("[{text}]"),
            Fact::Rating(text) => format!("*{text}"),
        };
        facts.iter().map(word).collect()
    }

    #[test]
    fn the_line_below_the_name_has_the_facts_of_the_design() {
        let ui = Ui::default();
        let line = |value: Value, known: &Known| words(&facts(&item(value), &ui, known));
        let known = |parts, minutes: f64| Known {
            parts,
            time: Some(minutes * 60.),
            ..Default::default()
        };
        assert_eq!(line(film(), &known(0, 112.)), ["2019", "1 h 52 min", "[PG-13]", "*7.8"]);
        let wide = Known {
            end: Some("Ends at 21:30".into()),
            is_wide: true,
            ..known(0, 112.)
        };
        let words = line(film(), &wide);
        assert_eq!(
            (words[2].as_str(), words[5].as_str()),
            ("Ends at 21:30", "Drama, Mystery")
        );
        // With one version the page says what it is, and with several the button does.
        let words = line(episode(), &known(0, 47.));
        assert_eq!(
            words,
            [
                "Season 2, episode 4",
                "47 min",
                "05/12/2023",
                "[TV-14]",
                "*8.4",
                "[1080p H264]"
            ]
        );
        let mut two = episode();
        let source = two["MediaSources"][0].clone();
        two["MediaSources"] = json!([source.clone(), source]);
        assert!(!line(two, &known(0, 47.)).contains(&"[1080p H264]".to_owned()));
        let show = json!({"Type": "Series", "PremiereDate": "2021-03-01T00:00:00Z", "EndDate": "2025-05-01T00:00:00Z"});
        assert_eq!(line(show, &known(3, 47.)), ["2021 to 2025", "3 seasons", "47 min"]);
        let season = json!({"Type": "Season", "UserData": {"UnplayedItemCount": 3}});
        assert_eq!(line(season, &known(8, 0.)), ["8 episodes", "3 unwatched"]);
    }

    #[test]
    fn the_settings_hide_every_fact_of_an_episode() {
        let ui = Ui {
            hidden_episode_info: EPISODE_INFO.map(str::to_owned).to_vec(),
            ..Default::default()
        };
        let mut value = film();
        for (key, field) in episode().as_object().unwrap() {
            value[key] = field.clone();
        }
        let item = item(value);
        let known = Known {
            time: Some(2820.),
            ..Default::default()
        };
        // What the file is stays, because nothing hides it on the desktop either.
        assert_eq!(words(&facts(&item, &ui, &known)), ["[1080p H264]"]);
        assert!(about(&item, &ui, Some("21:30".into()), false).is_empty());
        assert!(!about(&item, &Ui::default(), Some("21:30".into()), false).is_empty());
    }

    #[test]
    fn the_list_leads_to_people_titles_and_links() {
        let lines = |is_away| about(&item(film()), &Ui::default(), Some("21:30".into()), is_away);
        let shown = lines(false);
        use Topic::*;
        let topics: Vec<_> = shown.iter().map(|line| line.topic).collect();
        assert_eq!(topics, [Genres, Directors, Studios, Tags, Released, Ends, Links]);
        let goals: Vec<_> = shown.iter().map(|line| line.values[0].1.clone()).collect();
        let link = Goal::Link("https://www.example.com/title".into());
        let person = Goal::Person("d".into());
        assert_eq!(
            goals,
            [
                Some(Goal::Facet(0)),
                Some(person),
                Some(Goal::Facet(4)),
                Some(Goal::Facet(3)),
                None,
                None,
                Some(link.clone())
            ]
        );
        assert_eq!([0, 3, 4].map(|facet| FACETS[facet].0), ["Genre", "Tag", "Studio"]);
        // A link for another program is none, and without the server only links work.
        assert_eq!(shown[6].values.len(), 1);
        let goals: Vec<_> = lines(true)
            .into_iter()
            .filter_map(|line| line.values[0].1.clone())
            .collect();
        assert_eq!(goals, [link]);
    }

    #[test]
    fn a_long_text_is_cut_and_a_short_one_is_whole() {
        let lines = [0, 40, 81, 120, 160, 199];
        // A film shows three lines, but five are not worth a button.
        assert_eq!(last_line(&lines[..5], 3, 5), None);
        assert_eq!(last_line(&lines, 3, 5), Some(81));
        assert_eq!(last_line(&lines[..2], 2, 2), None);
        assert_eq!(last_line(&lines[..3], 2, 2), Some(40));
    }
}
