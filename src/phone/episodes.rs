//! The seasons of a show and the episodes of the open one, on the page of the show.

use super::{
    Screen,
    card::Shelf,
    parts::{Look, pill, pill_colors, words},
    player::filled,
    sheet::shown,
    title::{CAST, Form},
};
use crate::{
    Desktop,
    browse::{self, Content, Page},
    look::{self, Part},
    offline,
    tv::{self, Shape, length},
};
use gpui_kit::{assets::IconName, component::Icon, prelude::*, *};
use jfc_core::api::{Item, ItemData};
use jfc_text::t;
use std::time::Instant;

pub(super) const EPISODES: &str = "Episodes";
pub(super) const SEASONS: &str = "Seasons";
/// The line with the seasons, and a line with an episode and its picture, in dp.
const CHIPS: f32 = 54.;
const LINE: f32 = 86.;
const PICTURE: [f32; 2] = [128., 72.];
/// How many lines without an episode stand there until the first ones come.
const WAITING: usize = 6;

/// The season that the app loads, because the user has opened it.
pub(super) struct Season {
    show: String,
    id: String,
    is_here: bool,
    has_failed: bool,
    _task: Task<()>,
}

fn row<'a>(rows: &'a [(String, Vec<Item>)], name: &str) -> &'a [Item] {
    let row = rows.iter().find(|(other, _)| other == name);
    row.map_or(&[], |(_, items)| items)
}

/// The season that is open: the one that the user has chosen, or the one with the next episode.
fn open_season<'a>(rows: &'a [(String, Vec<Item>)], chosen: Option<&String>) -> Option<&'a Item> {
    let seasons = row(rows, SEASONS);
    let next = row(rows, "Next Up").first().and_then(|next| next.season_id.as_ref());
    // A chosen one can be deleted.
    let chosen = chosen.filter(|id| seasons.iter().any(|season| season.id == **id));
    browse::open_season(seasons, chosen.or(next)).map(|at| &seasons[at])
}

/// Whether these are the episodes of a season. Specials can stand between them.
fn are_of(episodes: &[Item], season: &str) -> bool {
    episodes
        .iter()
        .any(|episode| episode.season_id.as_deref() == Some(season))
}

/// The seasons in the order of the page. The specials come last.
fn in_order(seasons: &[Item]) -> Vec<usize> {
    let mut order: Vec<_> = (0..seasons.len()).collect();
    order.sort_by_key(|n| seasons[*n].index_number == Some(0));
    order
}

/// The people of a title as cards, with the role below the name.
fn cast(item: &Item) -> Vec<Item> {
    let people = item.people.iter().map(|person| {
        let role = person.role.clone().filter(|role| !role.is_empty());
        let tag = person.primary_image_tag.clone();
        Item {
            data: ItemData {
                id: person.id.clone(),
                name: person.name.clone(),
                kind: "Person".into(),
                taglines: vec![role.unwrap_or_else(|| crate::language::server_word(&person.kind))],
                image_tags: tag.map(|tag| ("Primary".into(), tag)).into_iter().collect(),
                ..Default::default()
            },
            ..Default::default()
        }
    });
    people.collect()
}

/// Adds the rows that only the page of a phone has: the people, and the episodes of the season that is open. `old` is
/// what the page shows now.
fn fill(content: &mut Content, old: &Content, chosen: Option<&String>) {
    let Some(item) = &content.item else { return };
    let people = cast(item);
    let is_show = item.kind == "Series";
    if !people.is_empty() {
        content.rows.push((CAST.into(), people));
    }
    let open = open_season(&content.rows, chosen).filter(|_| is_show);
    let Some(open) = open.map(|season| season.id.clone()) else {
        return;
    };
    let before = row(&old.rows, EPISODES);
    let is_known = are_of(before, &open);
    match content.rows.iter_mut().find(|(name, _)| name == EPISODES) {
        Some((_, episodes)) if are_of(episodes, &open) => {}
        // Until the server has sent the others, the page keeps the ones that are there.
        Some((_, episodes)) if is_known => *episodes = before.to_vec(),
        Some((_, episodes)) => episodes.clear(),
        None if is_known => content.rows.push((EPISODES.into(), before.to_vec())),
        None => content.rows.push((EPISODES.into(), Vec::new())),
    }
}

/// The two lines beside the picture of an episode.
pub(super) fn lines(item: &Item, format: Option<&[String; 2]>) -> [String; 2] {
    let [name, second] = tv::caption(item, format, true);
    if format.is_some_and(|lines| lines.iter().any(|line| !line.trim().is_empty())) {
        return [name, second];
    }
    let parts = [item.duration().map(length), tv::time_left(item)];
    let parts: Vec<_> = parts.into_iter().flatten().collect();
    [name, parts.join(", ")]
}

/// Whether there is a file to play. The server also lists episodes that are missing or not out yet.
pub(super) fn has_file(item: &Item) -> bool {
    item.location_type.as_deref() != Some("Virtual")
}

impl Desktop {
    /// Prepares an answer of the server for the page of a title.
    pub(crate) fn phone_fill_title(&self, content: &mut Content) {
        let has_form = content.item.as_ref().is_some_and(|item| Form::of(item).is_some());
        if self.is_on_phone() && has_form && matches!(self.page, Page::Details(_)) {
            fill(content, &self.content, self.tv.place.season.as_ref());
        }
    }

    fn phone_season(&self) -> Option<&Item> {
        open_season(&self.content.rows, self.tv.place.season.as_ref())
    }

    /// Loads the episodes of the open season if they are not there. The server sends the ones of the season with the
    /// next episode with the page, so another one that the user has opened is asked for `again` after each answer.
    pub(crate) fn phone_load_season(&mut self, again: bool, cx: &mut Context<Self>) {
        if !self.is_on_phone() || !matches!(self.page, Page::Details(_)) {
            return;
        }
        let show = self.tv_opened().filter(|item| item.kind == "Series");
        let Some(show) = show.map(|item| item.id.clone()) else {
            return;
        };
        let Some(id) = self.phone_season().map(|season| season.id.clone()) else {
            return;
        };
        let same = self.phone.season.as_ref();
        if same.is_some_and(|season| season.show == show && season.id == id && !season.is_here) {
            return;
        }
        let is_there = are_of(row(&self.content.rows, EPISODES), &id);
        let comes_alone = open_season(&self.content.rows, None).is_some_and(|season| season.id == id);
        if is_there && (!again || comes_alone) {
            return;
        }
        let Some(client) = self.client.clone() else { return };
        let (series, season, asked) = (show.clone(), id.clone(), Instant::now());
        let offline = self.away_store();
        let task = cx.background_spawn(async move {
            match offline {
                Some(offline) => Ok(offline::season_episodes(&offline, &series, &season)),
                None => browse::season_episodes(&client, &series, &season),
            }
        });
        let task = cx.spawn(async move |this, cx| {
            let episodes = task.await;
            let _ = this.update(cx, |app, cx| {
                let Some(season) = &mut app.phone.season else { return };
                season.is_here = true;
                season.has_failed = episodes.is_err();
                let show = season.show.clone();
                if app.tv_opened().is_none_or(|item| item.id != show) {
                    return;
                }
                match episodes {
                    Ok(mut episodes) => {
                        app.live.keep_marks(&mut episodes, asked);
                        if let Some((_, items)) = app.content.rows.iter_mut().find(|(name, _)| name == EPISODES) {
                            *items = episodes;
                        }
                    }
                    Err(e) => app.notice = e.to_string(),
                }
                cx.notify();
            });
        });
        self.phone.season = Some(Season {
            show,
            id,
            is_here: false,
            has_failed: false,
            _task: task,
        });
    }

    /// Shows the episodes of another season.
    fn phone_choose_season(&mut self, id: &str, cx: &mut Context<Self>) {
        self.tv.place.season = Some(id.to_owned());
        if let Some((_, episodes)) = self.content.rows.iter_mut().find(|(name, _)| name == EPISODES)
            && !are_of(episodes, id)
        {
            episodes.clear();
        }
        if self.phone.season.as_ref().is_some_and(|season| season.has_failed) {
            self.notice.clear();
        }
        self.phone_load_season(false, cx);
        cx.notify();
    }

    /// Whether the page still waits for the episodes.
    fn phone_waits_for_episodes(&self) -> bool {
        match &self.phone.season {
            Some(season) if self.phone_season().is_some_and(|open| open.id == season.id) => !season.is_here,
            _ => !self.tv.is_complete && !self.tv.has_failed,
        }
    }

    /// The seasons as buttons. A long press opens the menu of one, which leads to its own page.
    fn phone_seasons(&self, look: &Look, screen: &Screen, cx: &mut Context<Self>) -> Option<AnyElement> {
        let side = |side: f32| screen.dp(side);
        let index = self.content.rows.iter().position(|(name, _)| name == SEASONS)?;
        let seasons = &self.content.rows[index].1;
        let open = self.phone_season().map(|season| season.id.clone());
        let order = in_order(seasons);
        let handle = self.shelves.get(index);
        if let Some(handle) = handle.filter(|handle| handle.children_count() == 0)
            && let Some(at) = order.iter().position(|n| Some(&seasons[*n].id) == open.as_ref())
        {
            handle.scroll_to_item(at);
        }
        let buttons = order.into_iter().map(|n| {
            let season = &seasons[n];
            let is_open = Some(&season.id) == open.as_ref();
            let (ink, ground) = if is_open {
                (look.paper, look.ink)
            } else {
                (look.ink, look.ink.opacity(0.1))
            };
            let count = season.user_data.unplayed_item_count.filter(|count| *count > 0);
            let mark = match count {
                Some(count) => {
                    let count = div()
                        .text_size(side(11.))
                        .line_height(side(18.))
                        .child(count.to_string());
                    let badge = div().min_w(side(18.)).h(side(18.)).px(side(5.)).rounded(side(9.));
                    let [ground, number] = match (look::now().is_plain(), pill_colors(is_open, look)) {
                        (true, _) if look.accent.l > 0.65 => [look.accent, black()],
                        (true, _) => [look.accent, white()],
                        // On the accent it would not be seen.
                        (false, ([ground, words], _)) if is_open => [words, ground.alpha(1.)],
                        (false, _) => [look.accent, look.on_accent],
                    };
                    let badge = badge.bg(ground).text_color(number).flex().justify_center();
                    Some(badge.child(count).into_any_element())
                }
                None => tv::is_played(season).then(|| Icon::new(IconName::Check).size(side(15.)).into_any_element()),
            };
            let chip = div()
                .h(side(36.))
                .px(side(14.))
                .rounded(side(18.))
                .bg(ground)
                .text_color(ink)
                .map(|d| pill(d, is_open, look))
                .flex()
                .items_center()
                .gap(side(6.))
                .child(
                    words(side(13.), 1.35)
                        .font_weight(FontWeight::MEDIUM)
                        .child(season.name.clone()),
                )
                .children(mark);
            let label = match tv::unwatched(season) {
                Some(left) => format!("{}, {left}", season.name),
                None if tv::is_played(season) => format!("{}, {}", season.name, t!("Watched")),
                None => season.name.clone(),
            };
            let id = season.id.clone();
            let button = div()
                .id(("season", n))
                .role(Role::Tab)
                .aria_label(label)
                .aria_selected(is_open)
                .flex_none()
                .h(side(48.))
                .min_w(side(48.))
                .flex()
                .items_center()
                .cursor_pointer()
                .child(chip)
                .on_click(cx.listener(move |app, _, _, cx| app.phone_choose_season(&id, cx)));
            self.phone_card_menu(button, (index, n), cx)
        });
        let line = div()
            .id("seasons")
            .h(side(48.))
            .px(side(screen.margin()))
            .flex()
            .gap(side(8.))
            .overflow_x_scroll()
            .restrict_scroll_to_axis();
        let line = match handle {
            Some(handle) => line.track_scroll(handle),
            None => line,
        };
        let line = div().h(side(CHIPS)).pt(side(CHIPS - 48.)).child(line.children(buttons));
        Some(line.into_any_element())
    }

    /// An episode: its picture plays it, and the words open its page.
    fn phone_episode(
        &self,
        at: (usize, usize),
        away: f32,
        look: &Look,
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let side = |side: f32| screen.dp(side);
        let item = &self.content.rows[at.0].1[at.1];
        let area = PICTURE.map(side);
        let image = self.phone_art(item, Shape::Wide, area[0], away, window);
        let shelf = Shelf {
            index: at.0,
            name: SharedString::default(),
            goal: None,
            shape: Shape::Wide,
            width: PICTURE[0],
            plays: false,
            has_second: true,
            away,
        };
        let [name, second] = lines(item, self.settings.ui.episode_format.as_ref());
        let label = if second.is_empty() {
            name.clone()
        } else {
            format!("{name}, {second}")
        };
        let has_sign = has_file(item) && self.selected_items.is_empty();
        let sign = has_sign.then(|| {
            let sign = filled(IconName::Play, "stroke-width=\"2\"").size(side(16.));
            let round = div().size(side(32.)).rounded_full().bg(black().opacity(0.6));
            let round = round
                .flex()
                .items_center()
                .justify_center()
                .text_color(white())
                .map(|d| Part::CardPlay.at(self.place()).on(d))
                .child(sign);
            let middle = div().absolute().inset_0().flex().items_center().justify_center();
            middle.child(round)
        });
        let picture = self
            .phone_frame_of(image, tv::icon(item), area, look, screen)
            .children(self.phone_marks(item, &shelf, look, screen))
            .children(sign);
        let open = cx.listener(move |app, _, window, cx| app.open_card(at.0, at.1, window, cx));
        let id = item.id.clone();
        let play = cx.listener(move |app, _, window, cx| {
            if has_sign {
                app.quick_play(&id, window, cx);
            } else {
                app.open_card(at.0, at.1, window, cx);
            }
        });
        let play = div()
            .id("play")
            .role(Role::Button)
            .aria_label(if has_sign {
                t!("Play %{episode}", episode = label)
            } else {
                label.clone()
            })
            .cursor_pointer()
            .child(picture)
            .on_click(play);
        let mark = self.mark_of(&item.id).filter(|_| !self.is_away());
        let second = words(side(13.), 1.35).text_color(look.low()).child(second);
        let second = second.whitespace_normal().line_clamp(2);
        let second = div()
            .mt(side(3.))
            .flex()
            .items_center()
            .gap(side(5.))
            .children(mark.map(crate::downloads::small))
            .child(second.min_w_0());
        let title = words(side(15.), 1.35).font_weight(FontWeight::SEMIBOLD);
        let title = Part::Item.font(title).text_color(look.ink).child(name);
        let text = div()
            .id("words")
            .role(Role::Button)
            .aria_label(label.clone())
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .justify_center()
            .cursor_pointer()
            .child(title)
            .child(second)
            .on_click(open);
        let dots = self.phone_button(screen, "dots", Icon::new(IconName::EllipsisVertical), 20.);
        let dots = dots
            .role(Role::Button)
            .aria_label(format!("{}: {label}", t!("More")))
            .on_click(cx.listener(move |app, _, _, cx| app.phone_open_menu(Some(at), cx)));
        let line = div()
            .id(("episode", at.1))
            .size_full()
            .pl(side(screen.margin()))
            .flex()
            .items_center()
            .gap(side(12.))
            .child(play)
            .child(text)
            .child(dots);
        self.phone_card_menu(line, at, cx).into_any_element()
    }

    /// The seasons and the episodes of the page. `top` is where this part starts on the page and `scrolled` how far
    /// that is moved up, so that only the episodes close to the screen are built.
    pub(super) fn phone_episodes(
        &self,
        [top, scrolled]: [Pixels; 2],
        look: &Look,
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let side = |side: f32| screen.dp(side);
        let seasons = self.phone_seasons(look, screen, cx);
        let index = self.content.rows.iter().position(|(name, _)| name == EPISODES);
        let count = index.map_or(0, |index| self.content.rows[index].1.len());
        let kind = self.tv_opened().map(|item| item.kind.as_str());
        if !matches!(kind, Some("Series" | "Season")) || (seasons.is_none() && self.tv.is_complete && count == 0) {
            return None;
        }
        let seasons_are_missing = seasons.is_none();
        let above = side(8. + if seasons.is_some() { CHIPS } else { 0. });
        let page = div().pt(side(8.)).children(seasons);
        let Some(index) = index.filter(|_| count > 0) else {
            if !self.phone_waits_for_episodes() {
                let has_failed = self.phone.season.as_ref().is_some_and(|season| season.has_failed);
                let text = if self.tv.has_failed || has_failed {
                    t!("This could not be loaded")
                } else {
                    t!("No episodes yet")
                };
                return Some(page.child(self.phone_note(text, screen)));
            }
            let gray = |width: f32, height: f32| {
                let gray = div().w(side(width)).h(side(height)).rounded(side(8.));
                gray.bg(look.ink.opacity(0.08))
            };
            let chips = (kind == Some("Series") && seasons_are_missing).then(|| {
                let chips = div().h(side(CHIPS)).px(side(screen.margin())).flex().items_center();
                chips
                    .gap(side(8.))
                    .children([92., 100., 92.].map(|width| gray(width, 36.).rounded(side(18.))))
            });
            let line = |_| {
                let line = div().h(side(LINE)).px(side(screen.margin())).flex().items_center();
                line.gap(side(12.))
                    .child(gray(PICTURE[0], PICTURE[1]))
                    .child(gray(150., 16.))
            };
            return Some(page.children(chips).children((0..WAITING).map(line)));
        };
        let columns = if screen.has_columns() { 2 } else { 1 };
        let (height, across) = (side(LINE), screen.page().size.width / columns as f32);
        let line_count = count.div_ceil(columns);
        let high = screen.page().size.height;
        let list = scrolled - top - above;
        let range = shown(list, high, height, line_count);
        let lines = range.clone().map(|line| {
            let y = height * line as f32 - list;
            let away = (y - high).max(-y - height).max(px(0.)) / high;
            let episodes = (line * columns..((line + 1) * columns).min(count)).map(|n| {
                let episode = self.phone_episode((index, n), away, look, screen, window, cx);
                div().flex_none().w(across).h_full().child(episode)
            });
            div().flex().h(height).children(episodes.collect::<Vec<_>>())
        });
        let lines: Vec<_> = lines.collect();
        let room = |count: usize| div().h(height * count as f32);
        let list = div()
            .child(room(range.start))
            .children(lines)
            .child(room(line_count - range.end));
        Some(page.child(list))
    }
}

#[cfg(test)]
mod tests {
    use super::{Content, EPISODES, SEASONS, are_of, fill, has_file, in_order, lines, open_season, row};
    use crate::phone::title::CAST;
    use jfc_core::api::Item;
    use serde_json::{Value, json};

    fn item(value: Value) -> Item {
        serde_json::from_value(value).unwrap()
    }

    fn season(id: &str, number: i32) -> Item {
        item(json!({"Id": id, "Type": "Season", "IndexNumber": number}))
    }

    fn episode(id: &str, season: &str) -> Item {
        item(json!({"Id": id, "Type": "Episode", "SeasonId": season}))
    }

    fn show(episodes: &[Item], next: Option<Item>) -> Content {
        let person = json!({"Id": "p", "Name": "Ada Example", "Type": "Actor", "Role": "Mara"});
        let mut rows = vec![(SEASONS.into(), vec![season("0", 0), season("1", 1), season("2", 2)])];
        rows.extend(next.map(|next| ("Next Up".into(), vec![next])));
        if !episodes.is_empty() {
            rows.push((EPISODES.into(), episodes.to_vec()));
        }
        Content {
            item: Some(item(json!({"Id": "show", "Type": "Series", "People": [person]}))),
            rows,
            ..Default::default()
        }
    }

    fn ids(content: &Content) -> Vec<&str> {
        row(&content.rows, EPISODES)
            .iter()
            .map(|item| item.id.as_str())
            .collect()
    }

    #[test]
    fn a_show_opens_at_the_season_with_the_next_episode() {
        let open = |next: Option<Item>, chosen: Option<&str>| {
            let show = show(&[], next);
            let chosen = chosen.map(str::to_owned);
            open_season(&show.rows, chosen.as_ref()).unwrap().id.clone()
        };
        assert_eq!(open(Some(episode("b", "2")), None), "2");
        // Watched to its end, or never started.
        assert_eq!(open(None, None), "1");
        assert_eq!(open(Some(episode("b", "2")), Some("0")), "0");
        assert_eq!(open(Some(episode("b", "2")), Some("gone")), "2");
        assert_eq!(in_order(row(&show(&[], None).rows, SEASONS)), [1, 2, 0]);
    }

    #[test]
    fn a_refresh_keeps_the_season_that_the_user_has_opened() {
        let next = || Some(episode("b", "2"));
        let sent = || show(&[episode("b", "2")], next());
        let chosen = Some("1".to_owned());
        // The page has just opened.
        let mut first = sent();
        fill(&mut first, &Content::default(), None);
        assert_eq!(ids(&first), ["b"]);
        assert_eq!(row(&first.rows, CAST)[0].taglines, ["Mara"]);
        // The user opens another season, and the server answers for the page before its episodes are here.
        let mut second = sent();
        fill(&mut second, &first, chosen.as_ref());
        assert!(ids(&second).is_empty());
        let old = show(&[episode("a", "1")], next());
        let mut third = sent();
        fill(&mut third, &old, chosen.as_ref());
        assert_eq!(ids(&third), ["a"]);
        // The downloads have no such row, and neither has an answer with an error.
        let mut fourth = show(&[], next());
        fill(&mut fourth, &old, chosen.as_ref());
        assert_eq!(ids(&fourth), ["a"]);
        let mut fifth = show(&[], next());
        fill(&mut fifth, &Content::default(), None);
        assert!(fifth.rows.iter().any(|(name, _)| name == EPISODES) && ids(&fifth).is_empty());
        assert!(are_of(&[episode("s", "0"), episode("a", "1")], "1") && !are_of(&[], "1"));
    }

    #[test]
    fn an_episode_says_how_long_it_is_and_what_is_left() {
        let minute = 600_000_000i64;
        let mut value = json!({"Type": "Episode", "Name": "The Second Key", "IndexNumber": 4,
            "RunTimeTicks": 47 * minute, "SeriesName": "Harbor Street"});
        assert_eq!(lines(&item(value.clone()), None), ["4. The Second Key", "47 min"]);
        value["UserData"] = json!({"PlaybackPositionTicks": 24 * minute});
        assert_eq!(
            lines(&item(value.clone()), None),
            ["4. The Second Key", "47 min, 23 min left"]
        );
        // The user can have lines of an own form.
        let own = ["{title}".to_owned(), "{series}".to_owned()];
        assert_eq!(lines(&item(value.clone()), Some(&own))[0], "The Second Key");
        assert!(has_file(&item(value.clone())));
        value["LocationType"] = "Virtual".into();
        assert!(!has_file(&item(value)));
    }
}
