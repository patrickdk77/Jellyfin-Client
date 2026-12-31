//! Where the user is in the shows of Home, and what is new in the ones without a next episode. `Items/Latest` says neither,
//! so the app asks for it when the page is there.

use crate::{
    Desktop,
    browse::{self, Content, Page},
    cache,
    live::AGAIN,
    tv,
};
use gpui_kit::{AppContext, Context, Task, Window};
use jfc_core::api::{Client, Error, Item, ItemsQuery, LibraryChange, Result, UserData};
use jfc_core::news::{New, Newest, Words};
use jfc_text::{plural, t};
use std::{
    collections::{HashMap, HashSet},
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

/// From a message of the server to the question. More of them can follow.
const WAIT: Duration = Duration::from_secs(1);
/// How many of the newest episodes and of the next episodes the server sends for a library.
const NEWEST: usize = 200;
const BEGUN: usize = 50;
/// The app asks for this many shows of a library one by one, and for the library if there are more.
const FEW: usize = 2;
/// If more titles than this have changed, the app asks for all shows again.
const CHANGED: usize = 100;

#[derive(Default)]
pub(crate) struct News {
    shows: HashMap<String, Words>,
    /// The shows whose words are not older than the last message of the server about them.
    fresh: HashSet<String>,
    /// Titles that have changed. Nobody has looked up yet which show they belong to.
    changed: HashSet<String>,
    /// When the app looks for shows without words.
    due: Option<Instant>,
    /// How many answers in a row had an error.
    failed: usize,
    task: Option<Task<()>>,
}

/// The shows of one row, and whether the app needs words for them.
#[derive(Debug, PartialEq)]
struct Row {
    library: Option<String>,
    shows: Vec<(String, bool)>,
}

/// The shows of a row that need words, and their library.
type Lacking<'a> = (Option<&'a str>, Vec<&'a str>);

/// What the server has said about the shows.
#[derive(Default)]
struct Answer {
    shows: HashMap<String, Words>,
    /// The shows without an answer.
    missing: Vec<String>,
    /// The titles that it could not look up.
    changed: HashSet<String>,
    has_failed: bool,
}

/// "S1 E11 · A Letter"
fn label(episode: &Item) -> String {
    match tv::episode_number(episode) {
        Some(number) if episode.name.is_empty() => number,
        Some(number) => format!("{number} \u{b7} {}", episode.name),
        None => episode.name.clone(),
    }
}

/// Where the user is, or what is new if no episode comes next. Empty as long as nobody knows it.
fn line(words: &Words) -> String {
    let number = |episode: &Item| tv::episode_number(episode).unwrap_or_else(|| episode.name.clone());
    if let Some(next) = &words.next {
        return match tv::time_left(next) {
            Some(left) => format!("{} \u{b7} {left}", number(next)),
            None => t!("Next: %{episode}", episode = number(next)),
        };
    }
    let new = words.new.as_ref().map(|new| match new {
        New::Episode(episode) => t!("New: %{episode}", episode = label(episode)),
        New::Episodes(ends) => {
            let last = ends[1].index_number_end.or(ends[1].index_number).unwrap_or_default();
            t!(
                "New: %{first} to %{last}",
                first = number(&ends[0]),
                last = format!("E{last}")
            )
        }
        New::Season(episode) => t!(
            "New: %{season}",
            season = browse::season_name(episode).unwrap_or_default()
        ),
        New::Count(count) => plural!("New: %{count} episode", "New: %{count} episodes", count = *count),
    });
    new.unwrap_or_default()
}

impl News {
    /// Messages of the server can be missing, so nobody knows what is still right.
    pub(crate) fn forget(&mut self) {
        self.fresh = Default::default();
        self.changed.clear();
        (self.due, self.failed) = (Some(Instant::now()), 0);
    }

    /// Notes titles that have changed. `titles` are the ones on the page.
    fn change(&mut self, ids: &[&String], titles: &[&Item], now: Instant) {
        let mut shows = HashMap::new();
        let next = self.shows.values().filter_map(|words| words.next.as_ref());
        for item in titles.iter().copied().chain(next) {
            let show = show_of(item);
            // The server names the season of an episode too.
            let season = item.season_id.as_ref().filter(|_| show.is_some());
            shows.extend(season.map(|season| (season.clone(), show.clone())));
            shows.insert(item.id.clone(), show);
        }
        for id in ids {
            match shows.get(*id) {
                Some(Some(show)) => {
                    self.fresh.remove(show);
                }
                Some(None) => {}
                None => {
                    self.changed.insert((*id).clone());
                }
            }
        }
        if self.changed.len() > CHANGED {
            self.forget();
        }
        (self.due, self.failed) = (Some(now + WAIT), 0);
    }

    /// Puts what the server says about the episodes into the words, until it has said which one comes next.
    fn mark(&mut self, marks: &[UserData]) {
        for next in self.shows.values_mut().filter_map(|words| words.next.as_mut()) {
            // One that was watched is not the next one any more, but it is where the user was.
            if let Some(mark) = marks.iter().find(|mark| mark.item_id == next.id && !mark.played) {
                next.user_data = mark.clone();
            }
        }
    }

    /// The rows with shows, and what the app does not know about them.
    fn rows(&self, content: &Content) -> Vec<Row> {
        let libraries = content.rows.first().map_or(&[][..], |(_, views)| views);
        let rows = content.names().into_iter().zip(&content.rows);
        let rows = rows.filter_map(|((name, nth), (_, items))| {
            let name = name.strip_prefix("Latest ")?;
            let shows = items.iter().filter(|item| item.kind == "Series");
            let shows: Vec<_> = shows
                .map(|show| (show.id.clone(), !self.fresh.contains(&show.id)))
                .collect();
            let library = libraries.iter().filter(|view| view.name == name).nth(nth);
            (!shows.is_empty()).then(|| Row {
                library: library.map(|view| view.id.clone()),
                shows,
            })
        });
        rows.collect()
    }

    /// Takes an answer. An error leaves the words as they were, and the app asks again later.
    fn take(&mut self, answer: Answer, now: Instant) {
        self.shows.extend(answer.shows);
        self.fresh.retain(|show| !answer.missing.contains(show));
        self.changed.extend(answer.changed);
        if answer.has_failed {
            let again = AGAIN.get(self.failed).map(|wait| now + *wait);
            // A message that came meanwhile has set its own time.
            self.due = self.due.or(again);
            self.failed += 1;
        } else {
            self.failed = 0;
        }
    }
}

/// The show that a title is or belongs to.
fn show_of(item: &Item) -> Option<String> {
    match item.kind.as_str() {
        "Series" => Some(item.id.clone()),
        "Season" | "Episode" => item.series_id.clone(),
        _ => None,
    }
}

/// Asks for everything that the rows lack, with one request at a time. `is_open` says whether the page is still there.
fn ask(client: &Client, mut rows: Vec<Row>, changed: HashSet<String>, is_open: impl Fn() -> bool) -> Answer {
    let mut answer = Answer::default();
    if !changed.is_empty() {
        let query = ItemsQuery {
            ids: changed.iter().cloned().collect(),
            ..Default::default()
        };
        match client.items(&query) {
            Ok(page) => {
                let changed: HashSet<_> = page.items.iter().filter_map(show_of).collect();
                for (show, lacks) in rows.iter_mut().flat_map(|row| &mut row.shows) {
                    *lacks |= changed.contains(show);
                }
            }
            Err(_) => (answer.changed, answer.has_failed) = (changed, true),
        }
    }
    let lacking = rows.iter().map(|row| {
        let shows = row.shows.iter().filter(|(_, lacks)| *lacks);
        (row.library.as_deref(), shows.map(|(id, _)| id.as_str()).collect())
    });
    let mut lacking: Vec<Lacking> = lacking.collect();
    let mut next = HashMap::new();
    let is_whole = ask_next(client, &lacking, &mut next, &is_open).and_then(|is_whole| {
        // Only a show without a next episode says what is new.
        let mut watched = lacking.clone();
        for (_, shows) in &mut watched {
            shows.retain(|show| matches!(next.get(*show), Some(None)));
        }
        Ok(ask_new(client, &watched, &mut answer.shows, &is_open)? && is_whole)
    });
    answer.has_failed |= !is_whole.unwrap_or(false);
    let next = next.into_iter().filter(|(_, next)| next.is_some());
    answer
        .shows
        .extend(next.map(|(show, next)| (show, Words { new: None, next })));
    for (_, shows) in &mut lacking {
        shows.retain(|show| !answer.shows.contains_key(*show));
    }
    let missing = lacking.iter().flat_map(|(_, shows)| shows);
    answer.missing = missing.map(|show| (*show).to_owned()).collect();
    answer
}

/// An answer with an error is `None`, and the app goes on with the next question. Without a server that makes no sense.
fn heard<T>(answer: Result<T>, has_failed: &mut bool) -> Result<Option<T>> {
    match answer {
        Err(error @ Error::Unreachable { .. }) => Err(error),
        answer => {
            *has_failed |= answer.is_err();
            Ok(answer.ok())
        }
    }
}

/// Says whether everything is here.
fn ask_new(
    client: &Client,
    rows: &[Lacking],
    known: &mut HashMap<String, Words>,
    is_open: impl Fn() -> bool,
) -> Result<bool> {
    let mut has_failed = false;
    for (library, shows) in rows {
        let library = library.filter(|_| shows.len() > FEW && is_open());
        let newest = library.map(|library| client.newest_episodes(library, Some(NEWEST)));
        // Without them the shows get a question of their own.
        let newest = newest.map(|answer| heard(answer, &mut false)).transpose()?.flatten();
        let newest = newest.map(|episodes| Newest {
            is_all: episodes.len() < NEWEST,
            episodes,
        });
        for show in shows {
            let mut new = newest.as_ref().and_then(|newest| newest.of(show));
            if new.is_none() {
                if !is_open() {
                    return Ok(!has_failed);
                }
                let Some(episodes) = heard(client.newest_episodes(show, None), &mut has_failed)? else {
                    continue;
                };
                new = Newest { episodes, is_all: true }.of(show);
            }
            known.insert((*show).to_owned(), Words { new, next: None });
        }
    }
    Ok(!has_failed)
}

fn ask_next(
    client: &Client,
    rows: &[Lacking],
    known: &mut HashMap<String, Option<Item>>,
    is_open: impl Fn() -> bool,
) -> Result<bool> {
    let mut has_failed = false;
    for (library, shows) in rows {
        let library = library.filter(|_| shows.len() > FEW && is_open());
        let begun = library.map(|library| client.next_up(None, BEGUN, &[("parentId".into(), library.into())]));
        let begun = begun.map(|answer| heard(answer, &mut false)).transpose()?.flatten();
        for show in shows {
            let mut begun = begun.iter().flatten();
            let mut next = begun.find(|next| next.series_id.as_deref() == Some(show)).cloned();
            if next.is_none() {
                if !is_open() {
                    return Ok(!has_failed);
                }
                let Some(first) = heard(client.next_up(Some(show), 1, &[]), &mut has_failed)? else {
                    continue;
                };
                next = first.into_iter().next();
            }
            known.insert((*show).to_owned(), next);
        }
    }
    Ok(!has_failed)
}

impl Desktop {
    /// Whether the shows in this row of Home say which episode comes next or is new.
    pub(crate) fn has_news(&self, row: &str, items: &[Item]) -> bool {
        let is_latest = self.page == Page::Home && row.starts_with("Latest ") && !self.store.get().ui.hide_updated;
        is_latest && items.iter().any(|item| item.kind == "Series")
    }

    /// Where the user is in a show, or what is new in it.
    pub(crate) fn news_of(&self, show: &str) -> String {
        self.news.shows.get(show).map(line).unwrap_or_default()
    }

    /// Home has other rows. `known` are the words from the disk.
    pub(crate) fn news_rows(&mut self, known: HashMap<String, Words>) {
        if self.news.shows.is_empty() {
            self.news.shows = known;
        }
        if self.page == Page::Home && self.tv.is_complete {
            self.news.due = Some(Instant::now());
        }
    }

    pub(crate) fn news_marks(&mut self, marks: &[UserData]) {
        self.news.mark(marks);
        let ids: Vec<_> = marks.iter().map(|mark| &mark.item_id).collect();
        self.news_change(&ids);
    }

    pub(crate) fn news_library(&mut self, change: &LibraryChange) {
        // A new episode gets its name a moment later. A scan of everything says nothing about that.
        let updated = change
            .items_updated
            .iter()
            .filter(|_| change.items_updated.len() <= CHANGED);
        let gone = change.items_removed.iter().chain(&change.folders_removed_from);
        let ids: Vec<_> = change.items_added.iter().chain(gone).chain(updated).collect();
        self.news_change(&ids);
    }

    fn news_change(&mut self, ids: &[&String]) {
        let titles: Vec<_> = self.content.rows.iter().flat_map(|(_, items)| items).collect();
        self.news.change(ids, &titles, Instant::now());
    }

    /// Asks for the words that are missing on Home. The rows and the pictures on the screen come first.
    pub(crate) fn news_tick(&mut self, window: &Window, cx: &mut Context<Self>) {
        let now = Instant::now();
        if self.page != Page::Home || self.news.task.is_some() || self.news.due.is_none_or(|due| due > now) {
            return;
        }
        let is_shown = |url: &String| self.images.contains_key(url);
        let has_pictures = self.requests.borrow().visible.iter().all(is_shown);
        if !self.tv.is_complete || !has_pictures || self.live_is_busy(window) || self.store.get().ui.hide_updated {
            return;
        }
        self.news.due = None;
        let rows = self.news.rows(&self.content);
        let mut shows = rows.iter().flat_map(|row| &row.shows);
        let is_known = self.news.changed.is_empty() && !shows.any(|(_, lacks)| *lacks);
        let Some(client) = self.client.clone().filter(|_| !is_known && !rows.is_empty()) else {
            return;
        };
        // A message that comes from now on is newer than the answer.
        let shows = rows.iter().flat_map(|row| &row.shows);
        self.news.fresh.extend(shows.map(|(show, _)| show.clone()));
        let changed = std::mem::take(&mut self.news.changed);
        let (generation, epoch) = (self.generation.clone(), self.generation.load(Ordering::Relaxed));
        let is_open = move || generation.load(Ordering::Relaxed) == epoch;
        let task = cx.background_spawn(async move { ask(&client, rows, changed, is_open) });
        self.news.task = Some(cx.spawn(async move |this, cx| {
            let answer = task.await;
            let _ = this.update(cx, |app, cx| {
                app.news.task = None;
                app.news.take(answer, Instant::now());
                if app.page == Page::Home {
                    let rows = app.news.rows(&app.content);
                    let shown: HashSet<_> = rows.into_iter().flat_map(|row| row.shows).map(|(id, _)| id).collect();
                    app.news.shows.retain(|show, _| shown.contains(show));
                }
                let (dir, shows) = (app.cache_dir.clone(), app.news.shows.clone());
                cx.background_spawn(async move { cache::save_news(&dir, &shows) })
                    .detach();
                cx.notify();
            });
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::{AGAIN, Answer, CHANGED, Client, HashSet, Instant, Item, New, News, Row, WAIT, Words, ask, line};
    use crate::browse::{Content, tests::serve};
    use jfc_core::api::UserData;
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    fn item(value: serde_json::Value) -> Item {
        serde_json::from_value(value).unwrap()
    }

    fn show(id: &str) -> Item {
        item(json!({"Id": id, "Type": "Series"}))
    }

    /// Half an hour long.
    fn episode(show: &str, number: i32, minutes: i64) -> Item {
        item(
            json!({"Id": format!("{show}{number}"), "Type": "Episode", "Name": "A Letter", "SeriesId": show,
            "SeasonId": format!("{show}-season"), "ParentIndexNumber": 1, "IndexNumber": number,
            "RunTimeTicks": 18_000_000_000_i64, "UserData": {"PlaybackPositionTicks": minutes * 600_000_000}}),
        )
    }

    fn mark(id: &str, played: bool, minutes: i64) -> UserData {
        serde_json::from_value(json!({"ItemId": id, "Played": played, "PlaybackPositionTicks": minutes * 600_000_000}))
            .unwrap()
    }

    #[test]
    fn a_show_says_where_the_user_is_and_else_what_is_new() {
        let words = |new: Option<New>, next: Option<Item>| line(&Words { new, next });
        assert_eq!(words(None, None), "");
        let new = || Some(New::Episode(episode("a", 11, 0).into()));
        assert_eq!(words(new(), Some(episode("a", 6, 27))), "S1 E6 \u{b7} 3 min left");
        assert_eq!(words(new(), Some(episode("a", 9, 0))), "Next: S1 E9");
        assert_eq!(words(new(), None), "New: S1 E11 \u{b7} A Letter");
        let new = New::Episodes([episode("a", 9, 0), episode("a", 11, 0)].into());
        assert_eq!(words(Some(new), None), "New: S1 E9 to E11");
        assert_eq!(
            words(Some(New::Season(episode("a", 1, 0).into())), None),
            "New: Season 1"
        );
        assert_eq!(words(Some(New::Count(14)), None), "New: 14 episodes");
        // A show with an episode for every day has no numbers.
        let daily = || item(json!({"Type": "Episode", "Name": "March 4"}));
        assert_eq!(words(None, Some(daily())), "Next: March 4");
        assert_eq!(words(Some(New::Episode(daily().into())), None), "New: March 4");
    }

    /// A library with the shows a, b, c, d and e. "a" is begun, "c" is not, and the others were watched. The newest
    /// episodes of "d" are not among the ones of the library. The server fails with everything that has `lost` in its
    /// address.
    fn server(lost: &'static str) -> (Client, Arc<Mutex<Vec<String>>>) {
        let log = Arc::<Mutex<Vec<String>>>::default();
        let seen = log.clone();
        let client = serve(move |request, _| {
            let path = request.split(' ').nth(1).unwrap();
            let has = |part: &str| path.split(['?', '&']).any(|other| other == part);
            let name = |keys: [&str; 2]| {
                let mut ids = path.split(['?', '&']).filter_map(|part| part.split_once('='));
                ids.find(|(key, _)| keys.contains(key))
                    .map_or("", |(_, id)| id)
                    .to_owned()
            };
            let of = name(["parentId", "seriesId"]);
            let part = path.split('?').next().unwrap();
            seen.lock()
                .unwrap()
                .push(format!("{part} {of}{}", name(["ids", "ids"])));
            if !lost.is_empty() && path.contains(lost) {
                return ("500 Internal Server Error", String::new());
            }
            let came = |show: &str, number: i32, day: i32| {
                let mut episode = serde_json::to_value(episode(show, number, 0)).unwrap();
                episode["DateCreated"] = format!("2026-03-{day:02}T10:00:00Z").into();
                episode
            };
            let items = match (part, of.as_str()) {
                ("/Shows/NextUp", "library") => vec![json!(episode("a", 6, 27))],
                ("/Shows/NextUp", "b" | "d" | "e") => vec![],
                ("/Shows/NextUp", show) => vec![json!(episode(show, 1, 0))],
                (_, "library") => {
                    // As many as were asked for, so there can be more.
                    let old = (0..197).map(|n| came("e", 200 - n, 1));
                    let new = [came("a", 11, 9), came("b", 3, 8), came("b", 2, 8)];
                    new.into_iter().chain(old).collect()
                }
                (_, "b") => vec![came("b", 3, 8), came("b", 2, 8)],
                (_, "d") => vec![came("d", 4, 1)],
                (_, "e") => (1..4).map(|n| came("e", n, 1)).collect(),
                _ if has("ids=x") => vec![json!(episode("b", 9, 0)), json!({"Id": "x", "Type": "Movie"})],
                _ => vec![],
            };
            ("200 OK", json!({"Items": items}).to_string())
        });
        (client, log)
    }

    fn row(shows: &[(&str, bool)]) -> Vec<Row> {
        let shows = shows.iter().map(|(id, lacks)| ((*id).to_owned(), *lacks));
        vec![Row {
            library: Some("library".into()),
            shows: shows.collect(),
        }]
    }

    fn said(answer: &Answer) -> Vec<String> {
        let shows = answer.shows.iter();
        let mut lines: Vec<_> = shows.map(|(show, words)| format!("{show}: {}", line(words))).collect();
        lines.sort();
        lines
    }

    #[test]
    fn one_question_for_a_library_and_one_for_every_show_that_is_missing() {
        let (client, log) = server("");
        let rows = row(&["a", "b", "c", "d", "e"].map(|show| (show, true)));
        let answer = ask(&client, rows, HashSet::new(), || true);
        assert_eq!(
            said(&answer),
            [
                "a: S1 E6 \u{b7} 3 min left",
                "b: New: S1 E2 to E3",
                "c: Next: S1 E1",
                "d: New: S1 E4 \u{b7} A Letter",
                "e: New: Season 1",
            ]
        );
        assert!(!answer.has_failed && answer.missing.is_empty());
        let right = [
            "/Shows/NextUp library",
            "/Shows/NextUp b",
            "/Shows/NextUp c",
            "/Shows/NextUp d",
            "/Shows/NextUp e",
            "/Items library",
            "/Items d",
            "/Items e",
        ];
        assert_eq!(*log.lock().unwrap(), right);
    }

    #[test]
    fn a_changed_title_costs_the_questions_about_its_show() {
        let (client, log) = server("");
        let known = row(&["a", "b", "c", "d"].map(|show| (show, false)));
        let answer = ask(&client, known, ["x".into()].into(), || true);
        assert_eq!(said(&answer), ["b: New: S1 E2 to E3"]);
        assert_eq!(*log.lock().unwrap(), ["/Items x", "/Shows/NextUp b", "/Items b"]);
        // Nobody is on the page any more.
        let answer = ask(&client, row(&[("a", true)]), HashSet::new(), || false);
        assert_eq!((answer.missing, answer.has_failed), (vec!["a".to_owned()], false));
        assert_eq!(log.lock().unwrap().len(), 3);
    }

    #[test]
    fn an_error_leaves_the_words_and_the_app_asks_again() {
        // The server does not say what comes next, or not what is new.
        for lost in ["seriesId=b", "parentId=b"] {
            let mut news = News::default();
            let old = Words {
                new: None,
                next: Some(episode("b", 2, 0)),
            };
            news.shows.insert("b".into(), old);
            let now = Instant::now();
            for wait in AGAIN {
                news.fresh = ["a", "b", "c"].map(str::to_owned).into();
                let (client, _) = server(lost);
                let rows = row(&["a", "b", "c"].map(|show| (show, true)));
                news.take(ask(&client, rows, HashSet::new(), || true), now);
                assert_eq!(news.due.take(), Some(now + wait));
                // The others have their words.
                assert_eq!(line(&news.shows["c"]), "Next: S1 E1");
                assert_eq!(line(&news.shows["b"]), "Next: S1 E2");
                assert!(!news.fresh.contains("b") && news.fresh.contains("c"));
            }
            let (client, _) = server("ids=x");
            news.take(ask(&client, Vec::new(), ["x".into()].into(), || true), now);
            // It waits for the next message now, and has not forgotten what it did not find out.
            assert_eq!((news.due, news.changed.contains("x")), (None, true));
        }
    }

    #[test]
    fn a_message_is_about_the_shows_of_its_titles() {
        let mut news = News {
            fresh: ["a", "b", "c"].map(str::to_owned).into(),
            ..Default::default()
        };
        let next = Some(episode("c", 4, 0));
        news.shows.insert("c".into(), Words { new: None, next });
        let (begun, film) = (episode("b", 2, 5), item(json!({"Id": "film", "Type": "Movie"})));
        let now = Instant::now();
        let mut change = |ids: &[&str]| {
            let ids: Vec<_> = ids.iter().map(|id| (*id).to_owned()).collect();
            news.change(&ids.iter().collect::<Vec<_>>(), &[&show("a"), &begun, &film], now);
            assert_eq!(news.due, Some(now + WAIT));
            let mut fresh: Vec<_> = news.fresh.iter().cloned().collect();
            fresh.sort();
            (fresh.join(""), news.changed.clone())
        };
        // An episode was watched that is on the page, and one that comes next.
        assert_eq!(change(&["b2", "b-season", "film"]), ("ac".into(), HashSet::new()));
        assert_eq!(change(&["c4", "c-season"]), ("a".into(), HashSet::new()));
        // Nobody knows the last one here.
        assert_eq!(change(&["x"]), ("a".into(), ["x".to_owned()].into()));
        let many: Vec<_> = (0..CHANGED).map(|n| n.to_string()).collect();
        let many: Vec<_> = many.iter().map(String::as_str).collect();
        assert_eq!(change(&many), (String::new(), HashSet::new()));
    }

    #[test]
    fn a_position_from_another_device_shows_at_once() {
        let mut news = News::default();
        let next = Some(episode("a", 6, 0));
        news.shows.insert("a".into(), Words { new: None, next });
        news.mark(&[mark("a6", false, 20)]);
        assert_eq!(line(&news.shows["a"]), "S1 E6 \u{b7} 10 min left");
        // The next one is not known yet.
        news.mark(&[mark("a6", true, 0)]);
        assert_eq!(line(&news.shows["a"]), "S1 E6 \u{b7} 10 min left");
    }

    #[test]
    fn every_row_with_shows_knows_its_library() {
        let views = [("x", "Shows"), ("y", "Films"), ("z", "Shows")];
        let views = views.map(|(id, name)| item(json!({"Id": id, "Name": name})));
        let film = || item(json!({"Id": "film", "Type": "Movie"}));
        let row = |name: &str, items: Vec<Item>| (format!("Latest {name}"), items);
        let content = Content {
            rows: vec![
                ("My Media".into(), views.into()),
                ("Next Up".into(), vec![episode("a", 1, 0)]),
                row("Shows", vec![show("a"), film()]),
                row("Films", vec![film()]),
                row("Shows", vec![show("b")]),
            ],
            ..Default::default()
        };
        let mut news = News::default();
        news.fresh.insert("b".into());
        let of = |library: &str, show: &str, lacks| Row {
            library: Some(library.into()),
            shows: vec![(show.into(), lacks)],
        };
        assert_eq!(news.rows(&content), [of("x", "a", true), of("z", "b", false)]);
    }
}
