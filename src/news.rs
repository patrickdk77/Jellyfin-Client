//! Where the user is in the shows of Home, and what is new in the ones without a next episode. `Items/Latest` says neither,
//! so the app asks for it when the page is there.

use crate::{
    Desktop,
    browse::{self, Content, Page},
    cache,
    live::AGAIN,
    tv,
};
use gpui_kit::{AppContext, Context, Task};
use jfc_core::api::{Client, Error, Item, ItemsQuery, LibraryChange, Result, UserData};
use jfc_core::news::{New, Newest, Words};
use jfc_text::{plural, t};
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// From a message of the server to the question. More of them can follow.
const WAIT: Duration = Duration::from_secs(1);
/// The app asks for this many shows at the same time.
const AT_ONCE: usize = 4;
/// If more titles than this have changed, the app asks for all shows again.
const CHANGED: usize = 100;

#[derive(Default)]
pub(crate) struct News {
    shows: HashMap<String, Words>,
    /// The shows whose words are not older than the last message of the server about them.
    fresh: HashSet<String>,
    /// The shows whose next episode stands in another row of Home.
    read: HashSet<String>,
    /// Titles that have changed. Nobody has looked up yet which show they belong to.
    changed: HashSet<String>,
    /// When the app looks for shows without words.
    due: Option<Instant>,
    /// Whether something had an error since the app has asked, and how many times in a row that was so.
    has_lost: bool,
    failed: usize,
    task: Option<Task<()>>,
}

/// A show on Home.
#[derive(Clone, Debug, PartialEq)]
struct Show {
    id: String,
    /// Whether the app needs words for it.
    lacks: bool,
    /// Whether the user has not watched any of it.
    is_new: bool,
}

/// What the server has said.
#[derive(Debug)]
enum Answer {
    Show(String, Box<Words>),
    /// A show with an error in place of an answer.
    Lost(String),
    /// Nobody has asked for this one, because the page is gone.
    Left(String),
    /// The titles that it could not look up.
    Changed(HashSet<String>),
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

    /// Takes the next episodes of the shows that stand in the rows of Home, so that nobody has to ask for them.
    fn read(&mut self, content: &Content) {
        let mut here = HashMap::new();
        for name in ["Continue Watching", "Next Up"] {
            let rows = content.rows.iter().filter(|(row, _)| row == name);
            for item in rows.flat_map(|(_, items)| items) {
                if item.kind == "Episode"
                    && !item.user_data.played
                    && let Some(show) = &item.series_id
                {
                    here.entry(show.clone()).or_insert_with(|| item.clone());
                }
            }
        }
        // What stood there and is gone was watched meanwhile.
        for show in std::mem::take(&mut self.read) {
            if !here.contains_key(&show) {
                self.fresh.remove(&show);
            }
        }
        for (show, next) in here {
            self.read.insert(show.clone());
            self.fresh.insert(show.clone());
            let next = Some(next);
            self.shows.insert(show, Words { new: None, next });
        }
    }

    /// The shows in the rows with new titles. The ones on the screen come first.
    fn shows(&self, content: &Content, is_seen: impl Fn(&str) -> bool) -> Vec<Show> {
        let rows = content.rows.iter().filter(|(name, _)| name.starts_with("Latest "));
        let mut seen = HashSet::new();
        let shows = rows
            .flat_map(|(_, items)| items)
            // Without its marks nobody knows whether the user has begun a show.
            .filter(|item| item.kind == "Series" && !browse::lacks_marks(item) && seen.insert(&item.id));
        let mut shows: Vec<_> = shows
            .map(|show| Show {
                id: show.id.clone(),
                lacks: !self.fresh.contains(&show.id),
                is_new: show.user_data.played_percentage.is_none_or(|part| part <= 0.) && !show.user_data.played,
            })
            .collect();
        shows.sort_by_key(|show| !is_seen(&show.id));
        shows
    }

    /// Takes an answer. An error leaves the words as they were.
    fn take(&mut self, answer: Answer) {
        match answer {
            Answer::Show(show, words) => _ = self.shows.insert(show, *words),
            Answer::Left(show) => _ = self.fresh.remove(&show),
            Answer::Lost(show) => {
                self.fresh.remove(&show);
                self.has_lost = true;
            }
            Answer::Changed(titles) => {
                self.changed.extend(titles);
                self.has_lost = true;
            }
        }
    }

    /// After the last answer. The app asks again later for what had an error.
    fn finish(&mut self, now: Instant) {
        if std::mem::take(&mut self.has_lost) {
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

/// Asks for the shows that lack words, and tells each answer when it comes. `is_open` says whether the page is still there.
fn ask(
    client: &Client,
    mut shows: Vec<Show>,
    changed: HashSet<String>,
    is_open: impl Fn() -> bool + Sync,
    tell: impl Fn(Answer) + Sync,
) {
    if !changed.is_empty() {
        let query = ItemsQuery {
            ids: changed.iter().cloned().collect(),
            ..Default::default()
        };
        match client.items(&query) {
            Ok(page) => {
                let changed: HashSet<_> = page.items.iter().filter_map(show_of).collect();
                for show in &mut shows {
                    show.lacks |= changed.contains(&show.id);
                }
            }
            Err(_) => tell(Answer::Changed(changed)),
        }
    }
    shows.retain(|show| show.lacks);
    ask_each(shows, |show| words_of(client, show), is_open, tell);
}

/// Several shows at the same time, so that a slow answer does not hold up the others.
fn ask_each(
    shows: Vec<Show>,
    words: impl Fn(&Show) -> Result<Words> + Sync,
    is_open: impl Fn() -> bool + Sync,
    tell: impl Fn(Answer) + Sync,
) {
    let threads = shows.len().min(AT_ONCE);
    let (jobs, is_away) = (Mutex::new(shows.into_iter()), AtomicBool::new(false));
    let next = || jobs.lock().unwrap().next();
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                while let Some(show) = next() {
                    if !is_open() {
                        tell(Answer::Left(show.id));
                    } else if is_away.load(Ordering::Relaxed) {
                        // Without a server the other questions make no sense.
                        tell(Answer::Lost(show.id));
                    } else {
                        tell(match words(&show) {
                            Ok(words) => Answer::Show(show.id, words.into()),
                            Err(error) => {
                                is_away.fetch_or(matches!(error, Error::Unreachable { .. }), Ordering::Relaxed);
                                Answer::Lost(show.id)
                            }
                        });
                    }
                }
            });
        }
    });
}

/// Which episode comes next in a show, and what is new in one without a next episode.
fn words_of(client: &Client, show: &Show) -> Result<Words> {
    let mut next = client.next_up(Some(&show.id), 1, &[])?.into_iter().next();
    // A show that nobody has begun starts with its first episode. The server can name a special before it.
    let is_special = |next: &Item| next.parent_index_number == Some(0) && next.user_data.playback_position_ticks == 0;
    if show.is_new && next.as_ref().is_some_and(is_special) {
        next = client.first_episode(&show.id)?.or(next);
    }
    if next.is_some() {
        return Ok(Words { new: None, next });
    }
    let episodes = client.newest_episodes(&show.id, None)?;
    let new = Newest { episodes, is_all: true }.of(&show.id);
    Ok(Words { new, next: None })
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
        if self.page == Page::Home {
            self.news.read(&self.content);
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

    /// Asks for the words that are missing on Home. A slow server can need a minute for its last row, so this does not
    /// wait for the others.
    pub(crate) fn news_tick(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        if self.page != Page::Home || self.news.task.is_some() || self.news.due.is_none_or(|due| due > now) {
            return;
        }
        if self.is_covered() || self.live.is_away || self.store.get().ui.hide_updated {
            return;
        }
        self.news.due = None;
        let shows = {
            let requests = self.requests.borrow();
            let is_seen = |show: &str| requests.visible.iter().any(|url| url.contains(show));
            self.news.shows(&self.content, is_seen)
        };
        let is_known = self.news.changed.is_empty() && !shows.iter().any(|show| show.lacks);
        let Some(client) = self.client.clone().filter(|_| !is_known && !shows.is_empty()) else {
            return;
        };
        // A message that comes from now on is newer than the answer.
        self.news.fresh.extend(shows.iter().map(|show| show.id.clone()));
        let changed = std::mem::take(&mut self.news.changed);
        let (generation, epoch) = (self.generation.clone(), self.generation.load(Ordering::Relaxed));
        let is_open = move || generation.load(Ordering::Relaxed) == epoch;
        let (tell, answers) = flume::unbounded();
        std::thread::spawn(move || {
            ask(&client, shows, changed, is_open, |answer| _ = tell.send(answer));
        });
        self.news.task = Some(cx.spawn(async move |this, cx| {
            while let Ok(answer) = answers.recv_async().await {
                let took = this.update(cx, |app, cx| {
                    for answer in std::iter::once(answer).chain(answers.try_iter()) {
                        app.news.take(answer);
                    }
                    cx.notify();
                });
                if took.is_err() {
                    return;
                }
            }
            let _ = this.update(cx, |app, cx| {
                app.news.task = None;
                app.news.finish(Instant::now());
                if app.page == Page::Home {
                    let shows = app.news.shows(&app.content, |_| false);
                    let shown: HashSet<_> = shows.into_iter().map(|show| show.id).collect();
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
    use super::{
        AGAIN, AT_ONCE, Answer, CHANGED, Client, HashSet, Instant, Item, New, News, Show, WAIT, Words, ask, ask_each,
        line,
    };
    use crate::browse::{Content, tests::serve};
    use jfc_core::api::UserData;
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    fn item(value: serde_json::Value) -> Item {
        serde_json::from_value(value).unwrap()
    }

    fn show(id: &str) -> Item {
        item(json!({"Id": id, "Type": "Series", "UserData": {}}))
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

    /// The shows a, b, c, d and e. "a" is begun, "c" and "s" are not, and the others were watched. The server names a
    /// special of "s" first. It fails with everything that has `lost` in its address.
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
                ("/Shows/NextUp", "a") => vec![json!(episode("a", 6, 27))],
                ("/Shows/NextUp", "b" | "d" | "e") => vec![],
                ("/Shows/NextUp", "s") => {
                    let mut special = json!(episode("s", 1, 0));
                    special["ParentIndexNumber"] = 0.into();
                    vec![special]
                }
                ("/Shows/NextUp", show) => vec![json!(episode(show, 1, 0))],
                (_, "b") => vec![came("b", 3, 8), came("b", 2, 8)],
                (_, "d") => vec![came("d", 4, 1)],
                ("/Shows/s/Episodes", _) if has("season=1") && has("limit=1") => vec![json!(episode("s", 1, 0))],
                (_, "e") => (1..4).map(|n| came("e", n, 1)).collect(),
                _ if has("ids=x") => vec![json!(episode("b", 9, 0)), json!({"Id": "x", "Type": "Movie"})],
                _ => vec![],
            };
            ("200 OK", json!({"Items": items}).to_string())
        });
        (client, log)
    }

    fn shows(ids: &[&str], lacks: bool) -> Vec<Show> {
        let show = |id: &&str| Show {
            id: (*id).to_owned(),
            lacks,
            is_new: ["c", "s"].contains(id),
        };
        ids.iter().map(show).collect()
    }

    /// The answers, with the lines of the shows, sorted.
    fn said(client: &Client, shows: Vec<Show>, changed: &[&str], is_open: bool) -> Vec<String> {
        let (changed, lines) = (
            changed.iter().map(|id| (*id).to_owned()).collect(),
            Mutex::new(Vec::new()),
        );
        ask(
            client,
            shows,
            changed,
            || is_open,
            |answer| {
                lines.lock().unwrap().push(match answer {
                    Answer::Show(show, words) => format!("{show}: {}", line(&words)),
                    other => format!("{other:?}"),
                });
            },
        );
        let mut lines = lines.into_inner().unwrap();
        lines.sort();
        lines
    }

    #[test]
    fn every_show_that_is_missing_gets_its_own_question() {
        let (client, log) = server("");
        let lines = said(&client, shows(&["a", "b", "c", "d", "e", "s"], true), &[], true);
        let right = [
            "a: S1 E6 \u{b7} 3 min left",
            "b: New: S1 E2 to E3",
            "c: Next: S1 E1",
            "d: New: S1 E4 \u{b7} A Letter",
            "e: New: Season 1",
            // Not the special.
            "s: Next: S1 E1",
        ];
        assert_eq!(lines, right);
        // Only the ones without a next episode cost a second one.
        assert_eq!(log.lock().unwrap().len(), 6 + 3 + 1);
    }

    #[test]
    fn a_slow_answer_does_not_hold_up_the_others() {
        let names: Vec<_> = (0..3 * AT_ONCE).map(|n| format!("show{n}")).collect();
        let mut ids = vec!["slow"];
        ids.extend(names.iter().map(String::as_str));
        let (go, wait) = flume::bounded(1);
        let words = |show: &Show| {
            if show.id == "slow" {
                wait.recv().unwrap();
            }
            Ok(Words::default())
        };
        let order = Mutex::new(Vec::new());
        let tell = |answer| {
            let Answer::Show(show, _) = answer else {
                panic!("{answer:?}")
            };
            let mut order = order.lock().unwrap();
            order.push(show);
            if order.len() == names.len() {
                go.send(()).unwrap();
            }
        };
        ask_each(shows(&ids, true), words, || true, tell);
        assert_eq!(order.into_inner().unwrap().last().unwrap(), "slow");
    }

    #[test]
    fn a_changed_title_costs_the_questions_about_its_show() {
        let (client, log) = server("");
        let known = || shows(&["a", "b", "c", "d"], false);
        assert_eq!(said(&client, known(), &["x"], true), ["b: New: S1 E2 to E3"]);
        assert_eq!(*log.lock().unwrap(), ["/Items x", "/Shows/NextUp b", "/Items b"]);
        // Nobody is on the page any more.
        assert_eq!(said(&client, shows(&["a"], true), &[], false), ["Left(\"a\")"]);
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
            let run = |news: &mut News, lost, ids: &[&str], changed: &[&str]| {
                let (client, _) = server(lost);
                let changed = changed.iter().map(|id| (*id).to_owned()).collect();
                let news = Mutex::new(news);
                ask(
                    &client,
                    shows(ids, true),
                    changed,
                    || true,
                    |answer| news.lock().unwrap().take(answer),
                );
                news.into_inner().unwrap().finish(now);
            };
            for wait in AGAIN {
                news.fresh = ["a", "b", "c"].map(str::to_owned).into();
                run(&mut news, lost, &["a", "b", "c"], &[]);
                assert_eq!(news.due.take(), Some(now + wait));
                // The others have their words.
                assert_eq!(line(&news.shows["c"]), "Next: S1 E1");
                assert_eq!(line(&news.shows["b"]), "Next: S1 E2");
                assert!(!news.fresh.contains("b") && news.fresh.contains("c"));
            }
            run(&mut news, "ids=x", &[], &["x"]);
            // It waits for the next message now, and has not forgotten what it did not find out.
            assert_eq!((news.due, news.changed.contains("x")), (None, true));
        }
    }

    #[test]
    fn the_other_rows_of_home_say_what_comes_next() {
        let page = |rows: Vec<(&str, Vec<Item>)>| Content {
            rows: rows.into_iter().map(|(name, items)| (name.to_owned(), items)).collect(),
            ..Default::default()
        };
        let latest = || ("Latest Shows", vec![show("a"), show("b"), show("c")]);
        let mut news = News::default();
        let mut home = page(vec![
            ("Next Up", vec![episode("a", 7, 0), episode("b", 2, 0)]),
            ("Continue Watching", vec![episode("a", 6, 27)]),
            latest(),
        ]);
        news.read(&home);
        assert_eq!(line(&news.shows["a"]), "S1 E6 \u{b7} 3 min left");
        assert_eq!(line(&news.shows["b"]), "Next: S1 E2");
        let lacking = |news: &News, home: &Content| {
            let shows = news.shows(home, |id| id == "c").into_iter();
            shows.filter(|show| show.lacks).map(|show| show.id).collect::<Vec<_>>()
        };
        assert_eq!(lacking(&news, &home), ["c"]);
        // "b" was watched to its end, so nobody knows any more what is right there. What is on the screen comes first.
        home = page(vec![("Continue Watching", vec![episode("a", 6, 27)]), latest()]);
        news.read(&home);
        assert_eq!(lacking(&news, &home), ["c", "b"]);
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
    fn only_the_shows_in_the_rows_with_new_titles_get_words() {
        let film = || item(json!({"Id": "film", "Type": "Movie"}));
        let begun = item(json!({"Id": "b", "Type": "Series", "UserData": {"PlayedPercentage": 40.0}}));
        // The server still counts the episodes of this one.
        let light = item(json!({"Id": "d", "Type": "Series"}));
        let content = Content {
            rows: vec![
                ("My Media".into(), vec![show("view")]),
                ("Next Up".into(), vec![episode("x", 1, 0)]),
                ("Latest Shows".into(), vec![show("a"), film(), begun]),
                ("Latest Films".into(), vec![film()]),
                // One can be in two libraries.
                ("Latest More".into(), vec![show("a"), show("c"), light]),
            ],
            ..Default::default()
        };
        let mut news = News::default();
        news.fresh.insert("c".into());
        let shows = news.shows(&content, |_| true);
        let told: Vec<_> = shows
            .iter()
            .map(|show| (show.id.as_str(), show.lacks, show.is_new))
            .collect();
        assert_eq!(told, [("a", true, true), ("b", true, false), ("c", false, true)]);
    }
}
