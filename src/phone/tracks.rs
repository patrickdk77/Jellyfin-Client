//! The version, the audio and the subtitles of a title, chosen before it starts.

use super::{
    Screen,
    dialog::Parts,
    frame::Sheet,
    parts::{Look, words},
    sheet::{End, phone_head},
};
use crate::{
    Desktop,
    look::Part,
    player::{audio_lines, chosen_track, track_lines},
};
use gpui_kit::{assets::IconName, component::Icon, prelude::*, *};
use jfc_core::{
    api::{Item, MediaSource, MediaStream},
    quality::{format_label, version_labels},
    session::NO_SUBTITLE,
};
use jfc_text::{t, texts};

/// The height of a line of the sheet, in dp.
const LINE: f32 = 52.;
/// How wide the name on a button can be, in dp.
const MOST: f32 = 220.;

/// What can be chosen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Track {
    Version,
    Audio,
    Subtitles,
}

/// What stands in a sheet: the version or the track, its name and its value, and whether it is on.
pub(super) struct Choice {
    id: Option<String>,
    index: Option<i32>,
    name: String,
    value: String,
    is_on: bool,
}

impl Track {
    /// Its name in English and its sign.
    fn face(self) -> (&'static str, IconName) {
        match self {
            Self::Version => (texts!("Version"), IconName::Layers),
            Self::Audio => (texts!("Audio"), IconName::AudioLines),
            Self::Subtitles => (texts!("Subtitles"), IconName::Captions),
        }
    }

    /// How the server calls such a stream.
    fn kind(self) -> &'static str {
        match self {
            Self::Subtitles => "Subtitle",
            _ => "Audio",
        }
    }
}

/// The versions with a name and the bit rate, each with its id.
fn versions(sources: &[MediaSource]) -> Vec<(String, [String; 2])> {
    let name = |source: &MediaSource| {
        let format = format_label(source);
        let has_same = sources.iter().filter(|other| format_label(other) == format).count() > 1;
        match has_same && !source.name.is_empty() && source.name != format {
            true => format!("{format}, {}", source.name),
            false => format,
        }
    };
    let names: Vec<_> = sources.iter().map(name).collect();
    let lines = sources.iter().enumerate().map(|(n, source)| {
        // "4K HEVC, 24 Mbps"
        let label = version_labels(std::slice::from_ref(source)).pop().unwrap_or_default();
        let bits = label.strip_prefix(&format_label(source)).unwrap_or_default();
        let bits = bits.trim_start_matches(", ").to_owned();
        let is_clear = names.iter().filter(|name| **name == names[n]).count() == 1;
        let name = if is_clear {
            names[n].clone()
        } else {
            t!("%{name}, version %{number}", name = names[n], number = n + 1)
        };
        (source.id.clone(), [name, bits])
    });
    lines.filter(|(id, _)| !id.is_empty()).collect()
}

/// What the button of the version says. Two with the same format have only their names to tell them apart.
fn version_name(open: &MediaSource, sources: &[MediaSource]) -> String {
    let format = format_label(open);
    let same = sources.iter().filter(|source| format_label(source) == format);
    if same.count() > 1 && !open.name.is_empty() {
        open.name.clone()
    } else {
        format
    }
}

/// The tracks of a kind, each with its name and its format. `auto` is what plays without a choice.
fn tracks(streams: &[MediaStream], track: Track, auto: Option<String>) -> Vec<(Option<i32>, [String; 2])> {
    let short = audio_lines(streams);
    let lines = track_lines(streams, track.kind()).into_iter();
    let lines = lines.map(|(index, name, value)| {
        let Some(at) = index else {
            return (None, [name, auto.clone().unwrap_or_default()]);
        };
        let mut own = short.iter().filter(|(other, ..)| track == Track::Audio && *other == at);
        // The streams of a channel can all have the same index.
        match (own.next(), own.next()) {
            (Some((_, name, format)), None) => (index, [name.clone(), format.clone()]),
            _ => (index, [name, value.to_owned()]),
        }
    });
    lines.collect()
}

impl Desktop {
    /// The track that plays if the user chooses this one, by its name.
    fn phone_plays(&self, item: &Item, track: Track, choice: Option<i32>) -> Option<String> {
        // Without the tracks of the version nobody knows.
        let has_tracks = self
            .opened_source(item)
            .is_some_and(|source| !source.media_streams.is_empty());
        let index = match track {
            Track::Audio => self.tracks_with(item, choice, self.selected_subtitle).0,
            _ => Some(self.tracks_with(item, self.selected_audio, choice).1),
        };
        chosen_track(self.opened_streams(item), track.kind(), index).filter(|_| has_tracks)
    }

    fn phone_chosen(&self, track: Track) -> Option<i32> {
        match track {
            Track::Audio => self.selected_audio,
            _ => self.selected_subtitle,
        }
    }

    /// What can be chosen for a title, and what the buttons for it say.
    pub(super) fn phone_track_names(&self, item: &Item, is_wide: bool) -> Vec<(Track, String)> {
        if item.is_folder || !matches!(item.media_type.as_str(), "Audio" | "Video") {
            return Vec::new();
        }
        let mut names = Vec::new();
        let sources = &item.media_sources;
        let versions = versions(sources);
        if versions.len() > 1
            && let Some(open) = self.opened_source(item)
        {
            let label = versions.iter().find(|(id, _)| *id == open.id);
            let whole = label.map(|(_, [name, bits])| match bits.is_empty() {
                true => name.clone(),
                false => format!("{name}, {bits}"),
            });
            names.push((
                Track::Version,
                whole.filter(|_| is_wide).unwrap_or_else(|| version_name(open, sources)),
            ));
        }
        let streams = self.opened_streams(item);
        for track in [Track::Audio, Track::Subtitles] {
            if !streams.iter().any(|stream| stream.kind == track.kind()) {
                continue;
            }
            let choice = self.phone_chosen(track);
            let (_, subtitle) = self.tracks_with(item, self.selected_audio, self.selected_subtitle);
            let is_off = track == Track::Subtitles && subtitle == NO_SUBTITLE;
            let name = if is_off && is_wide {
                Some(t!("Subtitles off").to_owned())
            } else {
                self.phone_plays(item, track, choice)
            };
            let name = name.or_else(|| {
                let lines = track_lines(streams, track.kind()).into_iter();
                lines
                    .map(|(index, name, _)| (index, name))
                    .find(|(index, _)| *index == choice)
                    .map(|(_, name)| name)
            });
            names.push((track, name.unwrap_or_default()));
        }
        names
    }

    /// The buttons that say what will play. Each one opens a sheet.
    pub(super) fn phone_track_buttons(
        &self,
        item: &Item,
        look: &Look,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let side = |side: f32| screen.dp(side);
        let is_tablet = screen.is_tablet();
        let names = self.phone_track_names(item, is_tablet);
        if names.is_empty() {
            return None;
        }
        let buttons = names.into_iter().map(|(track, name)| {
            let (kind, icon) = track.face();
            let chip = track_face(icon, name.clone(), screen, look);
            let id = item.id.clone();
            div()
                .id(kind)
                .role(Role::Button)
                .aria_label(format!("{}: {name}", t(kind)))
                .flex_none()
                .h(side(48.))
                .min_w(side(48.))
                .flex()
                .items_center()
                .cursor_pointer()
                .child(chip)
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.phone_open_sheet(Sheet::Tracks(track, id.clone()), cx);
                }))
        });
        let margin = side(screen.margin());
        let line = div()
            .id("tracks")
            .mx(-margin)
            .px(margin)
            .h(side(48.))
            .flex()
            .gap(side(6.))
            .overflow_x_scroll()
            .restrict_scroll_to_axis();
        Some(line.children(buttons).into_any_element())
    }

    pub(super) fn phone_track_choices(&self, track: Track) -> Vec<Choice> {
        let Some(item) = self.tv_opened() else {
            return Vec::new();
        };
        if track == Track::Version {
            let open = self.opened_source(item).map(|source| &source.id);
            let lines = versions(&item.media_sources).into_iter();
            let lines = lines.map(|(id, [name, value])| Choice {
                is_on: Some(&id) == open,
                id: Some(id),
                index: None,
                name,
                value,
            });
            return lines.collect();
        }
        let chosen = self.phone_chosen(track);
        let auto = self.phone_plays(item, track, None);
        let lines = tracks(self.opened_streams(item), track, auto).into_iter();
        let lines = lines.map(|(index, [name, value])| Choice {
            id: None,
            index,
            name,
            value,
            is_on: index == chosen,
        });
        lines.collect()
    }

    /// The sheet with the versions or the tracks. `None` if the title is gone.
    pub(super) fn phone_track_list(&self, track: Track, screen: &Screen, cx: &mut Context<Self>) -> Option<Parts> {
        self.tv_opened()?;
        let head = phone_head(screen, t(track.face().0).into(), None, Vec::new());
        let lines = self.phone_track_choices(track).into_iter().enumerate();
        let lines = lines.map(|(n, choice)| {
            let Choice {
                id,
                index,
                name,
                value,
                is_on,
            } = choice;
            let label = if value.is_empty() {
                name.clone()
            } else {
                format!("{name}, {value}")
            };
            let end = if is_on { End::Check } else { End::Nothing };
            let line = self.phone_line(screen, ("track", n), None, [name.into(), value.into()], end);
            line.min_h(screen.dp(LINE))
                .role(Role::MenuItemRadio)
                .aria_label(label)
                .aria_toggled(if is_on { Toggled::True } else { Toggled::False })
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.phone.sheet = None;
                    match (&id, track) {
                        // The tracks that were chosen belong to the version that was open.
                        (Some(id), _) if !is_on => app.select_version(id.clone()),
                        (Some(_), _) => {}
                        (None, Track::Audio) => app.selected_audio = index,
                        (None, _) => app.selected_subtitle = index,
                    }
                    cx.notify();
                }))
                .into_any_element()
        });
        Some((head, lines.collect()))
    }

    /// Lets the sheet begin at the line that is on, with two others above it.
    pub(super) fn phone_show_track(&self) {
        let Some(Sheet::Tracks(track, _)) = &self.phone.sheet else {
            return;
        };
        let at = self.phone_track_choices(*track).iter().position(|choice| choice.is_on);
        if let Some(at) = at.filter(|at| *at > 2) {
            self.phone.list.scroll_to_top_of_item(at - 2);
        }
    }
}

/// A button that says what will play.
pub(super) fn track_face(icon: IconName, name: String, screen: &Screen, look: &Look) -> Div {
    let side = |side: f32| screen.dp(side);
    let chip = div()
        .h(side(36.))
        .px(side(if screen.is_tablet() { 16. } else { 10. }))
        .rounded(side(18.))
        .bg(look.ink.opacity(0.1));
    let name = words(side(13.), 1.35)
        .max_w(side(MOST))
        .font_weight(FontWeight::MEDIUM)
        .child(name);
    Part::Tracks
        .dress(chip)
        .flex()
        .items_center()
        .gap(side(6.))
        .child(Icon::new(icon).size(side(16.)))
        .child(name)
}

#[cfg(test)]
mod tests {
    use super::{Track, tracks, version_name, versions};
    use jfc_core::api::MediaSource;
    use serde_json::json;

    fn source(id: &str, name: &str, height: i64, bits: i64) -> MediaSource {
        let width = height * 16 / 9;
        let video = json!({"Type": "Video", "Codec": "h264", "Width": width, "Height": height});
        serde_json::from_value(json!({"Id": id, "Name": name, "Bitrate": bits, "MediaStreams": [video]})).unwrap()
    }

    #[test]
    fn a_version_has_its_format_and_its_bit_rate() {
        let film = [
            source("a", "Film", 2160, 24_000_000),
            source("b", "Film HD", 1080, 8_000_000),
        ];
        let lines = versions(&film);
        assert_eq!(lines[0], ("a".into(), ["4K H264".into(), "24 Mbps".into()]));
        assert_eq!(lines[1].1, ["1080p H264".to_owned(), "8.0 Mbps".into()]);
        assert_eq!(version_name(&film[1], &film), "1080p H264");
        // The names tell two with the same format apart.
        let film = [
            source("a", "Film", 1080, 8_000_000),
            source("b", "Long", 1080, 8_000_000),
        ];
        assert_eq!(version_name(&film[1], &film), "Long");
        assert_eq!(versions(&film)[1].1, ["1080p H264, Long".to_owned(), "8.0 Mbps".into()]);
        let film = [
            source("a", "Film", 1080, 1_000_000),
            source("b", "Film", 1080, 2_000_000),
        ];
        assert_eq!(versions(&film)[1].1[0], "1080p H264, Film, version 2");
        // The server does not play one without an id.
        assert_eq!(versions(&[source("", "Film", 1080, 1)]).len(), 0);
    }

    #[test]
    fn auto_says_what_it_takes() {
        let streams = json!([
            {"Type": "Audio", "Index": 1, "Codec": "eac3", "ChannelLayout": "5.1",
                "DisplayTitle": "English - Dolby Digital+ - 5.1 - Default"},
            {"Type": "Audio", "Index": 2, "Codec": "aac", "ChannelLayout": "stereo",
                "DisplayTitle": "French - AAC - Stereo"},
            {"Type": "Subtitle", "Index": 3, "Codec": "subrip", "DisplayTitle": "French - SUBRIP",
                "IsTextSubtitleStream": true},
        ]);
        let streams: Vec<_> = serde_json::from_value(streams).unwrap();
        let audio = tracks(&streams, Track::Audio, Some("English 5.1".into()));
        assert_eq!(audio[0], (None, ["Auto".into(), "English 5.1".into()]));
        assert_eq!(audio[1], (Some(1), ["English 5.1".into(), "Dolby Digital+".into()]));
        assert_eq!(audio.len(), 3);
        let subtitles = tracks(&streams, Track::Subtitles, Some("Off".into()));
        let names: Vec<_> = subtitles.iter().map(|(_, [name, value])| (&**name, &**value)).collect();
        assert_eq!(names, [("Auto", "Off"), ("Off", ""), ("French", "Text")]);
    }
}
