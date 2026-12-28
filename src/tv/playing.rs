//! What plays while the user looks around, here or on another device: a sign next to the clock, a line in the menu and
//! the list that steers the other device. And what the player has of its own for a song and an audiobook.
use super::{list::Line, songs::COVER, *};
use crate::player::{Hidden, Video, chapter_label, chapter_name, episode_title, step_label, timestamp};
use jfc_core::api::MediaStream;

/// How wide the sign next to the clock is at most.
pub(super) const SIGN: f32 = 480.;
/// The lines behind the three dots of a song and of an audiobook, in their order.
const DOTS: [&str; 8] = ["Queue", "Chapters", "Speed", "Sleep", "Audio", "Quality", "m", "i"];

/// What the sign and the menu say about something that plays.
pub(super) struct Playing<'a> {
    item: Option<&'a Item>,
    pub(super) name: String,
    pub(super) about: String,
}

pub(super) fn is_book(track: &Item) -> bool {
    track.kind == "AudioBook"
}

/// The large line on the page of a song and the lines below it. In an audiobook the chapter is the large one.
pub(super) fn names(track: &Item, chapters: &[(f64, String)], position: f64) -> (String, Vec<String>) {
    let chapters = if chapters.len() > 1 { chapters } else { &[] };
    let artists = track.artists.join(", ");
    let album = track
        .album
        .clone()
        .filter(|album| *album != track.name || !is_book(track));
    let mut lines = Vec::new();
    let mut name = track.name.clone();
    if is_book(track) {
        // Without the author nobody knows if this is who reads.
        let authors: Vec<_> = track.album_artists.iter().map(|author| author.name.as_str()).collect();
        let readers = track.artists.iter().map(String::as_str);
        let readers: Vec<_> = readers
            .filter(|name| !authors.is_empty() && !authors.contains(name))
            .collect();
        let readers = readers.join(", ");
        if let Some(at) = chapters.iter().rposition(|(start, _)| *start <= position) {
            let number = at + 1;
            name = chapter_name(chapters, position).unwrap_or_default();
            if name.trim().is_empty() {
                name = t!("Chapter %{number}", number = number);
            }
            lines.push(t!(
                "Chapter %{number} of %{count}",
                number = number,
                count = chapters.len()
            ));
            lines.push(if readers.is_empty() {
                joined([track.name.clone(), artists])
            } else {
                t!("%{book}, read by %{name}", book = track.name, name = readers)
            });
        } else if readers.is_empty() {
            lines.extend([Some(artists), album].into_iter().flatten());
        } else {
            let readers = t!("Read by %{name}", name = readers);
            lines.extend([Some(authors.join(", ")), Some(readers), album].into_iter().flatten());
        }
    } else {
        let chapter = chapter_label(chapters, position);
        lines.extend([Some(artists), album, chapter].into_iter().flatten());
    }
    lines.retain(|line| !line.is_empty());
    (name, lines)
}

/// "FLAC, Stereo". The server also says there which track is the default one.
pub(super) fn format(sound: &MediaStream) -> Option<String> {
    let parts: Vec<_> = sound.display_title.as_deref()?.split(" - ").collect();
    let layout = sound.channel_layout.as_deref()?.split('(').next()?;
    let at = parts.iter().position(|part| part.eq_ignore_ascii_case(layout))?;
    Some(parts[..=at].join(", "))
}

/// Puts what is behind the three dots of a song in its order. `format` is what its sound is like.
pub(super) fn sorted(mut lines: Vec<Hidden>, format: Option<String>, is_muted: bool) -> Vec<Hidden> {
    lines.sort_by_key(|line| DOTS.iter().position(|key| *key == line.key).unwrap_or(DOTS.len()));
    for line in &mut lines {
        match line.key {
            "Audio" => line.value = format.clone().unwrap_or(std::mem::take(&mut line.value)),
            "m" => {
                line.name = t!("Sound");
                line.value = if is_muted { t!("Off") } else { t!("On") }.into();
            }
            "i" => line.icon = IconName::Info,
            _ => {}
        }
    }
    lines
}

/// "The Lamp Goes On, The Tidemarks" or "Harbor Street, S2 E4, Fog Bell"
fn whole_name(item: &Item) -> String {
    let [first, second] = if item.kind == "Episode" {
        [item.series_name.clone().unwrap_or_default(), episode_title(item)]
    } else {
        [item.name.clone(), item.artists.join(", ")]
    };
    joined([first, second])
}

fn joined(parts: [String; 2]) -> String {
    let parts = parts.into_iter().filter(|part| !part.is_empty());
    parts.collect::<Vec<_>>().join(", ")
}

impl Desktop {
    /// The song that plays while another page is open.
    pub(super) fn tv_own_song(&self) -> Option<Playing<'_>> {
        let video = self.video.as_ref().filter(|video| video.minimized)?;
        let track = video.track.as_ref()?;
        let about = Some(track.artists.join(", ")).filter(|artists| !artists.is_empty());
        Some(Playing {
            item: Some(track),
            name: track.name.clone(),
            about: about.or(track.album_artist.clone()).unwrap_or_default(),
        })
    }

    /// The other device that plays instead of this one, and what is on there.
    pub(super) fn tv_other_device(&self) -> Option<Playing<'_>> {
        let target = self.target.as_ref()?;
        let device = target.name().to_owned();
        Some(match target.item() {
            Some(item) => Playing {
                item: Some(item),
                name: item.series_name.clone().unwrap_or_else(|| item.name.clone()),
                about: device,
            },
            None => Playing {
                item: None,
                name: device,
                about: t!("Nothing plays there now").into(),
            },
        })
    }

    /// The picture of what plays, or a sign for it.
    pub(super) fn tv_small_cover(&self, playing: &Playing, side: f32, corner: f32, window: &Window) -> AnyElement {
        let url = playing.item.and_then(|item| self.tv_art(item, &COVER, window));
        if let Some(image) = url.and_then(|url| self.artwork(url.to_string())) {
            let image = img(image).size(u(side)).flex_none().rounded(u(corner));
            return image.object_fit(ObjectFit::Cover).into_any_element();
        }
        let icon = match playing.item {
            None => IconName::Cast,
            Some(item) if is_book(item) => IconName::BookOpen,
            Some(item) if item.media_type == "Video" => IconName::Film,
            Some(_) => IconName::Music,
        };
        let ground = div().size(u(side)).flex_none().rounded(u(corner));
        let ground = ground.flex().items_center().justify_center();
        ground.child(Icon::new(icon).size(u(side * 0.7))).into_any_element()
    }

    /// Says on every page what plays.
    pub(super) fn tv_playing_sign(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let own = self.tv_own_song();
        let is_own = own.is_some();
        let playing = own.or_else(|| self.tv_other_device())?;
        let paint = &self.tv.paint;
        let sign = div()
            .max_w(u(SIGN))
            .h(u(52.))
            .pl(u(8.))
            .pr(u(20.))
            .rounded(u(26.))
            .bg(paint.paper.opacity(0.6))
            .flex()
            .items_center()
            .gap(u(14.))
            .text_size(u(26.))
            .line_height(u(36.))
            .text_color(paint.dim(0.85))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |app, _, _, cx| {
                    app.tv_open_playing(is_own, cx);
                    cx.notify();
                }),
            )
            .child(self.tv_small_cover(&playing, 38., 19., window))
            .child(div().min_w_0().truncate().child(playing.name));
        Some(sign)
    }

    /// Opens the page of the song, or the list of the other device.
    pub(super) fn tv_open_playing(&mut self, is_own: bool, cx: &mut Context<Self>) {
        if !is_own {
            return self.tv_open_list(Kind::Remote, cx);
        }
        if let Some(video) = &mut self.video {
            video.minimized = false;
            video.osd.open();
        }
    }

    /// Opens a page. The song that plays goes on next to the clock.
    pub(super) fn tv_leave_for(&mut self, id: String, cx: &mut Context<Self>) {
        self.tv.list = None;
        if let Some(video) = &mut self.video {
            video.minimized = true;
        }
        if self.page != Page::Details(id.clone()) {
            self.open(id, cx);
        }
    }

    /// Where the song that plays leads to, and what the server makes of it. Nobody can leave the player in a group.
    pub(super) fn tv_track_lines_of(&self, video: &Video, track: &Item) -> Vec<Line> {
        let mut lines = Vec::new();
        if video.sync.is_none() {
            if is_book(track) {
                let id = track.id.clone();
                lines.push(Line {
                    icon: Some(IconName::BookOpen),
                    ..Line::new(&t!("Go to %{name}", name = track.name), move |app, _, cx| {
                        app.tv_leave_for(id.clone(), cx);
                    })
                });
            } else {
                lines.extend(self.tv_music_links(track));
            }
        }
        let action = |label: &'static str, name: &str, icon| {
            let track = track.clone();
            Line {
                icon: Some(icon),
                ..Line::new(name, move |app, window, cx| {
                    app.tv.list = None;
                    app.media_action(label, vec![track.clone()], false, window, cx);
                })
            }
        };
        if track.kind == "Audio" && !self.is_away() {
            lines.push(action("Instant Mix", t!("Instant Mix"), IconName::ListMusic));
            lines.push(action("Add to playlist", t!("Add to playlist"), IconName::ListPlus));
        }
        lines
    }

    /// The last line behind the three dots. A TV has no other place that ends the music.
    pub(super) fn tv_stop_line(track: &Item) -> Line {
        let name = if is_book(track) {
            t!("Stop")
        } else {
            t!("Stop the music")
        };
        Line {
            icon: Some(IconName::Square),
            is_apart: true,
            ..Line::new(name, |app, window, _| {
                app.tv.list = None;
                if let Some(video) = &mut app.video {
                    video.key("stop", window);
                }
            })
        }
    }

    /// What plays on the other device, and how far it is.
    pub(super) fn tv_remote_text(&self) -> String {
        let Some(target) = &self.target else {
            return String::new();
        };
        let Some(item) = target.item() else {
            return t!("Nothing plays there now").into();
        };
        let total = item.duration().unwrap_or_default();
        let times = [target.position(), total].map(timestamp).join(" / ");
        format!("{}\n{times}", whole_name(item))
    }

    /// What the bar of the other device has on a desktop.
    pub(super) fn tv_remote_lines(&self) -> Vec<Line> {
        let Some(target) = &self.target else { return Vec::new() };
        let line = |name: &str, icon: IconName, run: fn(&mut remote::Target)| Line {
            icon: Some(icon),
            ..Line::new(name, move |app, _, _| {
                if let Some(target) = &mut app.target {
                    run(target);
                }
            })
        };
        let end = Line {
            icon: Some(IconName::Tv),
            ..Line::new(t!("Play on this TV again"), |app, _, _| {
                app.tv.list = None;
                app.target = None;
            })
        };
        if target.item().is_none() {
            return vec![end];
        }
        let (play, icon) = if target.is_on("IsPaused") {
            (t!("Play"), IconName::Play)
        } else {
            (t!("Pause"), IconName::Pause)
        };
        let mut lines = vec![
            line(play, icon, |target| target.press("Playing/PlayPause")),
            line(t!("Next"), IconName::SkipForward, |target| {
                target.press("Playing/NextTrack")
            }),
            line(t!("Previous"), IconName::SkipBack, |target| {
                target.press("Playing/PreviousTrack")
            }),
        ];
        if target.is_on("CanSeek") {
            let playback = &self.settings.playback;
            let jumps = [
                ("left", IconName::Undo2, -playback.seek_back),
                ("right", IconName::Redo2, playback.seek_forward),
            ];
            lines.extend(jumps.map(|(key, icon, by)| Line {
                icon: Some(icon),
                ..Line::new(&step_label(key, false, playback), move |app, _, _| {
                    if let Some(target) = &mut app.target {
                        target.seek(target.position() + by);
                    }
                })
            }));
        }
        let volume = target.volume().map(|volume| percent(volume.round()));
        let is_muted = target.is_on("IsMuted");
        lines.extend([
            Line {
                icon: Some(IconName::Volume1),
                value: volume.unwrap_or_default().into(),
                is_apart: true,
                ..Line::new(t!("Volume"), |app, _, cx| app.tv_open_list(Kind::Volume, cx))
            },
            Line {
                value: if is_muted { t!("Off") } else { t!("On") }.into(),
                ..line(
                    t!("Sound"),
                    if is_muted { IconName::VolumeX } else { IconName::Volume2 },
                    |target| target.press("Command/ToggleMute"),
                )
            },
            Line {
                is_apart: true,
                ..line(t!("Stop"), IconName::Square, |target| target.press("Playing/Stop"))
            },
            end,
        ]);
        lines
    }

    /// How loud the other device can be. Up makes it louder.
    pub(super) fn tv_volume_lines(&self) -> Vec<Line> {
        let now = self.target.as_ref().and_then(remote::Target::volume);
        let steps = (0..=20).rev().map(|step| f64::from(step) * 5.);
        let line = |volume: f64| Line {
            is_checked: now.is_some_and(|now| (now / 5.).round() * 5. == volume),
            ..Line::new(&percent(volume), move |app, _, _| {
                if let Some(target) = &mut app.target {
                    target.set_volume(volume);
                }
            })
        };
        steps.map(line).collect()
    }

    /// Closes the list of the other device when that is gone.
    pub(super) fn tv_follow_remote(&mut self) {
        let kind = self.tv.list.as_ref().map(|list| list.kind);
        if self.target.is_none() && matches!(kind, Some(Kind::Remote | Kind::Volume)) {
            self.tv.list = None;
            self.tv_note_move();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Hidden, IconName, Item, format, names, sorted, whole_name};
    use serde_json::{Value, json};

    fn item(value: Value) -> Item {
        serde_json::from_value(value).unwrap()
    }

    fn chapters(names: &[&str]) -> Vec<(f64, String)> {
        let chapters = names.iter().enumerate();
        chapters.map(|(n, name)| (n as f64 * 60., (*name).to_owned())).collect()
    }

    #[test]
    fn an_audiobook_shows_its_chapter() {
        let book = json!({"Name": "The Log Book", "Type": "AudioBook", "Album": "The Log Book",
            "Artists": ["Ada Holt"], "AlbumArtists": [{"Id": "1", "Name": "Tobias Wren"}]});
        let own = |book: &Value, chapters: &[(f64, String)], at: f64| names(&item(book.clone()), chapters, at);
        let two = chapters(&["First Light", "The Second\nLamp", ""]);
        let lines = |lines: &[&str]| lines.iter().map(|line| (*line).to_owned()).collect::<Vec<_>>();
        let expected = lines(&["Chapter 2 of 3", "The Log Book, read by Ada Holt"]);
        assert_eq!(own(&book, &two, 60.), ("The Second Lamp".into(), expected));
        assert_eq!(own(&book, &two, 130.).0, "Chapter 3");
        // One chapter is the whole book.
        let expected = lines(&["Tobias Wren", "Read by Ada Holt"]);
        assert_eq!(own(&book, &two[..1], 0.), ("The Log Book".into(), expected));

        // An author who is the only one that is known does not have to be the reader.
        let mut alone = book.clone();
        alone["AlbumArtists"] = json!([]);
        assert_eq!(own(&alone, &two, 0.).1[1], "The Log Book, Ada Holt");
        assert_eq!(own(&alone, &[], 0.).1, ["Ada Holt"]);
        alone["AlbumArtists"] = json!([{"Id": "1", "Name": "Ada Holt"}]);
        assert_eq!(own(&alone, &two, 0.).1[1], "The Log Book, Ada Holt");
        alone["Artists"] = json!([]);
        assert_eq!(own(&alone, &two, 0.).1[1], "The Log Book");
    }

    #[test]
    fn a_song_keeps_its_name() {
        let song = json!({"Name": "Low Water", "Type": "Audio", "Album": "Low Water", "Artists": ["The Tidemarks"]});
        let song = item(song);
        let expected = (
            "Low Water".to_owned(),
            vec!["The Tidemarks".to_owned(), "Low Water".into()],
        );
        assert_eq!(names(&song, &chapters(&["All of it"]), 0.), expected);
        let lines = names(&song, &chapters(&["Intro", "Song"]), 70.).1;
        assert_eq!(lines.last().unwrap(), "Chapter 2, Song");
    }

    #[test]
    fn the_dots_of_a_song_have_their_order() {
        let line = |key: &'static str, value: &str| Hidden {
            key,
            icon: IconName::ChartColumn,
            name: key,
            value: value.into(),
        };
        let sorted = |is_muted: bool| {
            let lines = [
                ("Speed", "1"),
                ("Audio", "?"),
                ("Sleep", "Off"),
                ("i", "Off"),
                ("new", ""),
                ("m", "Off"),
            ];
            let lines = lines
                .into_iter()
                .chain([("Queue", "")])
                .map(|(key, value)| line(key, value));
            sorted(lines.collect(), Some("FLAC, Stereo".into()), is_muted)
        };
        let keys: Vec<_> = sorted(false).iter().map(|line| line.key).collect();
        assert_eq!(keys, ["Queue", "Speed", "Sleep", "Audio", "m", "i", "new"]);
        let shown = |is_muted: bool| {
            let lines = sorted(is_muted);
            [3, 4].map(|n| (lines[n].name, lines[n].value.clone()))
        };
        assert_eq!(
            shown(false),
            [("Audio", "FLAC, Stereo".to_owned()), ("Sound", "On".into())]
        );
        assert_eq!(shown(true)[1], ("Sound", "Off".to_owned()));
    }

    #[test]
    fn the_format_of_a_song_is_short() {
        let sound = |title: &str, layout: &str| {
            let stream = json!({"Type": "Audio", "DisplayTitle": title, "ChannelLayout": layout});
            format(&serde_json::from_value(stream).unwrap())
        };
        assert_eq!(sound("FLAC - Stereo", "stereo").unwrap(), "FLAC, Stereo");
        assert_eq!(sound("AAC - Mono - Default", "mono").unwrap(), "AAC, Mono");
        assert_eq!(sound("FLAC - 5.1 - Default", "5.1(side)").unwrap(), "FLAC, 5.1");
        assert_eq!(sound("Commentary", "stereo"), None);
    }

    #[test]
    fn what_another_device_plays_has_its_whole_name() {
        let song = item(json!({"Name": "Ropes", "Type": "Audio", "Artists": ["Ada Holt", "The Tidemarks"]}));
        assert_eq!(whole_name(&song), "Ropes, Ada Holt, The Tidemarks");
        let episode = json!({"Name": "Fog Bell", "Type": "Episode", "SeriesName": "Harbor Street",
            "ParentIndexNumber": 2, "IndexNumber": 4});
        assert_eq!(whole_name(&item(episode)), "Harbor Street, S2 E4, Fog Bell");
        assert_eq!(whole_name(&item(json!({"Name": "A Film", "Type": "Movie"}))), "A Film");
    }
}
