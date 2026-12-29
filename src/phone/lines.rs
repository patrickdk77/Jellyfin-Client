//! A title as a line: in a library with descriptions, in a list of songs, in a playlist, and in the list of playlists.

use super::{
    Screen,
    card::Shelf,
    parts::{Look, words},
    player::filled,
};
use crate::{
    Desktop, browse, downloads,
    player::timestamp,
    tv::{self, SUBTITLE, Shape, TITLE},
};
use gpui_kit::{assets::IconName, component::Icon, prelude::*, *};
use jfc_core::api::Item;
use jfc_text::{plural, t};

const HEART: u32 = 0xff6b81;

/// The sizes of a line, in dp.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Strip {
    pub(super) height: f32,
    pub(super) picture: [f32; 2],
    pub(super) shape: Shape,
    /// Two lines of the description stand below the facts.
    has_plot: bool,
}

impl Strip {
    pub(super) const SONG: Self = Self::new(64., [48.; 2], Shape::Square);
    /// The lines of a playlist, with songs or with other titles.
    pub(super) const COVER: Self = Self::new(72., [54.; 2], Shape::Square);
    pub(super) const STILL: Self = Self::new(72., [96., 54.], Shape::Wide);

    const fn new(height: f32, picture: [f32; 2], shape: Shape) -> Self {
        Self {
            height,
            picture,
            shape,
            has_plot: false,
        }
    }

    /// The line of a library with descriptions.
    pub(super) fn plot(shape: Shape) -> Self {
        let picture = match shape {
            Shape::Poster => [60., 90.],
            Shape::Wide => [128., 72.],
            Shape::Square => [84.; 2],
        };
        Self {
            has_plot: true,
            ..Self::new(104., picture, shape)
        }
    }

    /// The same sizes for the marks on a picture. It has no play sign, because the line has a menu for that.
    fn shelf(&self) -> Shelf {
        Shelf {
            index: 0,
            name: SharedString::default(),
            goal: None,
            shape: self.shape,
            width: self.picture[0],
            plays: false,
            has_second: true,
            away: 0.,
        }
    }
}

/// The line below the name of a title: "2019, 1 h 52 min", "Harbor Street, S2 E4, 47 min", "Mira Voss, 3:45".
pub(super) fn facts(item: &Item) -> String {
    let is_named = |text: &String| !text.trim().is_empty();
    let time = || tv::time_left(item).or_else(|| item.duration().map(tv::length));
    let year = || item.production_year.map(|year| year.to_string());
    let artist = || {
        let artists = Some(item.artists.join(", ")).filter(is_named);
        artists.or_else(|| item.album_artist.clone())
    };
    let parts = match item.kind.as_str() {
        "Episode" => [item.series_name.clone(), tv::episode_number(item), time()],
        "Audio" => [artist(), None, item.duration().map(timestamp)],
        "Series" => [browse::series_caption(item, false), None, None],
        "MusicAlbum" => [item.album_artist.clone(), year(), None],
        // The server calls an empty playlist one of songs, and it stays that with films in it.
        "BoxSet" | "Playlist" => [count(item), None, None],
        "MusicArtist" => [None, None, None],
        _ => [year(), None, time()],
    };
    let parts = parts.into_iter().flatten().filter(is_named);
    parts.collect::<Vec<_>>().join(", ")
}

/// "7 titles"
pub(super) fn count(list: &Item) -> Option<String> {
    let count = list.raw["ChildCount"].as_i64()?;
    Some(plural!("%{count} title", "%{count} titles", count = count))
}

/// The first letters of the description. The line has no room for more.
fn plot(item: &Item) -> String {
    let words = item.overview.as_deref().unwrap_or_default().split_whitespace();
    let text = words.take(60).collect::<Vec<_>>().join(" ");
    text.chars().take(300).collect()
}

impl Desktop {
    /// The picture of a title in a line, with its marks.
    pub(super) fn phone_line_picture(
        &self,
        item: &Item,
        strip: &Strip,
        has_marks: bool,
        look: &Look,
        screen: &Screen,
        window: &Window,
    ) -> Div {
        let size = strip.picture.map(|side| screen.dp(side));
        let image = self.phone_art(item, strip.shape, size[0], 0., window);
        let picture = self.phone_frame_of(image, tv::icon(item), strip.shape, size, look, screen);
        let marks = has_marks.then(|| self.phone_marks(item, &strip.shelf(), look, screen));
        picture.children(marks.into_iter().flatten())
    }

    /// The name of a title and the lines below it.
    pub(super) fn phone_line_words(&self, item: &Item, strip: &Strip, look: &Look, screen: &Screen) -> Div {
        let side = |side: f32| screen.dp(side);
        let shape = strip.shape as usize;
        let name = words(side(15.), 1.35).font_weight(FontWeight::SEMIBOLD);
        let name = self.phone_themed(name.child(browse::card_name(item)), TITLE[shape], look);
        let facts = words(side(12.), 1.35).text_color(look.low()).child(facts(item));
        let facts = self.phone_themed(facts, SUBTITLE[shape], look);
        let heart = item.user_data.is_favorite.then(|| {
            let heart = filled(IconName::Heart, "stroke-width=\"2\"").size(side(11.));
            div().flex_none().text_color(rgb(HEART)).child(heart)
        });
        // Without the server everything on the page is here.
        let mark = self.mark_of(&item.id).filter(|_| !self.is_away());
        let facts = div()
            .mt(side(2.))
            .flex()
            .items_center()
            .gap(side(5.))
            .children(mark.map(downloads::small))
            .child(facts.min_w_0())
            .children(heart);
        let plot = strip.has_plot.then(|| plot(item)).filter(|plot| !plot.is_empty());
        let plot = plot.map(|plot| {
            div()
                .mt(side(4.))
                .text_size(side(13.))
                .line_height(side(17.))
                .text_color(look.ink.opacity(0.72))
                .line_clamp(2)
                .text_ellipsis()
                .child(plot)
        });
        div().flex_1().min_w_0().child(name).child(facts).children(plot)
    }

    /// A title in a line. A tap opens it, and its dots open the menu of its card.
    pub(super) fn phone_title_line(
        &self,
        at: (usize, usize),
        item: &Item,
        strip: &Strip,
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let look = &self.phone_look();
        let side = |side: f32| screen.dp(side);
        let (name, facts) = (browse::card_name(item), facts(item));
        let label = if facts.is_empty() {
            name.clone()
        } else {
            format!("{name}, {facts}")
        };
        let has_menu = Self::has_card_menu(item);
        let more = (has_menu && !self.phone_is_choosing()).then(|| {
            let more = self.phone_button(screen, "more", Icon::new(IconName::EllipsisVertical), 20.);
            let more = more
                .role(Role::Button)
                .aria_label(t!("More about %{title}", title = name));
            more.on_click(cx.listener(move |app, _, _, cx| {
                cx.stop_propagation();
                app.phone_open_menu(Some(at), cx);
            }))
        });
        let start = self.offset;
        let line = div()
            .id(("line", at.1))
            .role(Role::Button)
            .aria_label(label)
            .flex_none()
            .h(side(strip.height))
            .flex()
            .items_center()
            .gap(side(12.))
            .cursor_pointer()
            .child(self.phone_line_picture(item, strip, item.kind != "Playlist", look, screen, window))
            .child(self.phone_line_words(item, strip, look, screen))
            .children(more)
            .on_click(cx.listener(move |app, _, window, cx| {
                app.open_card(at.0, app.phone_now_at(at.1, start), window, cx);
            }));
        if has_menu {
            self.phone_card_menu(line, at, cx)
        } else {
            line
        }
    }

    /// A line with only a name, for a genre or a studio.
    pub(super) fn phone_name_line(
        &self,
        n: usize,
        item: &Item,
        width: f32,
        look: &Look,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let side = |side: f32| screen.dp(side);
        let arrow = Icon::new(IconName::ChevronRight).size(side(20.));
        let name = words(side(16.), 1.35).font_weight(FontWeight::MEDIUM);
        let start = self.offset;
        div()
            .id(("name", n))
            .role(Role::Button)
            .aria_label(item.name.clone())
            .flex_none()
            .w(side(width))
            .h(side(56.))
            .flex()
            .items_center()
            .gap(side(12.))
            .cursor_pointer()
            .child(name.flex_1().min_w_0().child(item.name.clone()))
            .child(div().flex_none().text_color(look.low()).child(arrow))
            .on_click(cx.listener(move |app, _, window, cx| {
                app.open_card(0, app.phone_now_at(n, start), window, cx);
            }))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Item, facts, plot};
    use serde_json::json;

    fn item(value: serde_json::Value) -> Item {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn a_line_says_what_the_title_is() {
        let minutes = |minutes: f64| (minutes * 600_000_000.) as i64;
        let film = json!({"Type": "Movie", "ProductionYear": 2019, "RunTimeTicks": minutes(112.)});
        assert_eq!(facts(&item(film)), "2019, 1 h 52 min");
        let started = json!({
            "Type": "Movie", "ProductionYear": 2019, "RunTimeTicks": minutes(112.),
            "UserData": {"PlaybackPositionTicks": minutes(64.)},
        });
        assert_eq!(facts(&item(started)), "2019, 48 min left");
        let episode = json!({
            "Type": "Episode", "SeriesName": "Harbor Street", "ParentIndexNumber": 2, "IndexNumber": 4,
            "RunTimeTicks": minutes(47.),
        });
        assert_eq!(facts(&item(episode)), "Harbor Street, S2 E4, 47 min");
        let song = json!({"Type": "Audio", "Artists": ["Mira Voss"], "RunTimeTicks": minutes(3.75)});
        assert_eq!(facts(&item(song)), "Mira Voss, 3:45");
        assert_eq!(facts(&item(json!({"Type": "Playlist", "ChildCount": 7}))), "7 titles");
        // Nothing is known about it, and no comma stands alone.
        assert_eq!(facts(&item(json!({"Type": "Folder"}))), "");
        assert_eq!(
            facts(&item(json!({"Type": "Episode", "SeriesName": "", "IndexNumber": 3}))),
            "E3"
        );
    }

    #[test]
    fn a_long_description_is_cut_before_it_is_measured() {
        let long = "somewhere ".repeat(5000);
        assert!(plot(&item(json!({"Type": "Movie", "Overview": long}))).len() <= 300);
        assert_eq!(
            plot(&item(json!({"Type": "Movie", "Overview": " A  keeper\n hears "}))),
            "A keeper hears"
        );
    }
}
