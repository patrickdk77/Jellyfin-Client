//! What the desktop asks and shows in a dialog, as lists at the side: "Edit", delete, playlists, a new name, media info,
//! refresh, SyncPlay, and what can be done with several titles at once.
use super::{
    list::{Line, apart},
    *,
};
use gpui_kit::component::input::Input;
use jfc_text::decimal;
use media::Dialog;
use serde_json::Value;

/// The sentence below "Edit". Forms with much to type are not for a remote.
const ELSEWHERE: &str = texts!("You can change the title, the description and the people on a computer or a phone.");

/// The list for a dialog. The others have no list yet.
fn kind_of(dialog: &Dialog) -> Option<Kind> {
    match dialog {
        Dialog::Delete(_) => Some(Kind::Delete),
        Dialog::Refresh(_) => Some(Kind::Refresh),
        Dialog::Info(_) => Some(Kind::Info),
        Dialog::Lists(kind, ..) => Some(Kind::AddTo(kind)),
        _ => None,
    }
}

/// What "Delete" asks, and the answer that changes nothing.
fn question(items: &[Item]) -> [String; 2] {
    let [item] = items else {
        let count = items.len();
        return [
            plural!("Delete %{count} item?", "Delete %{count} items?", count = count),
            t!("Keep them").into(),
        ];
    };
    let question = match item.kind.as_str() {
        "Movie" => t!("Delete this film?"),
        "Series" => t!("Delete this show?"),
        "Season" => t!("Delete this season?"),
        "Episode" => t!("Delete this episode?"),
        "BoxSet" => t!("Delete this collection?"),
        "Playlist" => t!("Delete this playlist?"),
        "MusicAlbum" => t!("Delete this album?"),
        "Audio" => t!("Delete this song?"),
        "Book" | "AudioBook" => t!("Delete this book?"),
        "Photo" => t!("Delete this photo?"),
        _ => t!("Delete this title?"),
    };
    [question.into(), t!("Keep it").into()]
}

/// The entries of the menu of a title below the ones that play it. "Edit" has the rest.
fn of_title(
    mut actions: Vec<(&'static str, IconName)>,
    item: &Item,
    can_collect: bool,
) -> Vec<(&'static str, IconName)> {
    // A TV has no place for an address that was copied.
    actions.retain(|(name, _)| match *name {
        "Copy Stream URL" => false,
        "Select" => media::can_select(item),
        _ => true,
    });
    if can_collect {
        let list = actions.iter().position(|(name, _)| *name == "Add to playlist");
        let at = list.map_or(0, |at| at + 1);
        actions.insert(at, (texts!("Add to collection"), IconName::FolderPlus));
    }
    for (name, icon) in &mut actions {
        if *name == "Media Info" {
            // The other sign is the one of the description.
            *icon = IconName::Film;
        }
    }
    actions
}

/// The lines of "Edit": the action, its name and what it is for.
fn edits(
    actions: &[(&'static str, IconName)],
    item: &Item,
) -> Vec<(&'static str, IconName, &'static str, &'static str)> {
    const ORDER: [&str; 5] = [
        "Identify",
        "Edit images",
        "Edit subtitles",
        "Edit lyrics",
        "Refresh metadata",
    ];
    let has_posters = matches!(
        item.kind.as_str(),
        "Movie" | "Series" | "Season" | "Episode" | "Video" | "MusicVideo" | "Trailer" | "BoxSet"
    );
    let line = |label: &&str| {
        let (label, icon) = actions.iter().find(|(name, _)| name == label)?;
        let (name, about) = match *label {
            "Identify" => (
                t!("Identify"),
                match item.kind.as_str() {
                    "Movie" => t!("When the server took it for another film"),
                    "Series" => t!("When the server took it for another show"),
                    _ => t!("When the server took it for something else"),
                },
            ),
            "Edit images" if has_posters => (t!("Images"), t!("Poster, backdrop, logo")),
            "Edit images" => (t!("Images"), ""),
            "Edit subtitles" => (t!("Subtitles"), t!("Look for more, or delete one")),
            "Edit lyrics" => (t!("Lyrics"), t!("Look for others, or delete them")),
            _ => (t(label), ""),
        };
        Some((*label, *icon, name, about))
    };
    ORDER.iter().filter_map(line).collect()
}

/// The facts of one kind in "Media Info", in a few short lines.
#[derive(Debug, PartialEq)]
struct Facts {
    name: String,
    lines: Vec<String>,
}

fn rate(bits: f64) -> String {
    if bits < 1e6 {
        t!("%{rate} kbps", rate = number(bits / 1e3, 0))
    } else {
        t!("%{rate} Mbps", rate = number(bits / 1e6, 1))
    }
}

/// A number without zeros at its end: 48, 44.1 and 23.976.
fn short(value: f64) -> String {
    let text = format!("{value:.3}");
    decimal(text.trim_end_matches('0').trim_end_matches('.'))
}

/// A codec writes "level 4.1" as 41, 123 or 9.
fn level(codec: &str, level: f64) -> String {
    let level = match codec {
        "h264" => level / 10.,
        "hevc" => level / 30.,
        "av1" => 2. + (level / 4.).floor() + (level % 4.) / 10.,
        _ => return decimal(level),
    };
    number(level, 1)
}

/// What the server knows about a track, except for what it is not.
pub(super) struct Track<'a>(pub(super) &'a Value);

impl Track<'_> {
    /// Also without the words that stand for nothing.
    fn text(&self, key: &str) -> Option<String> {
        let text = self.0[key].as_str()?.trim();
        (!matches!(text, "" | "Unknown" | "None")).then(|| text.to_owned())
    }

    fn number(&self, key: &str) -> Option<f64> {
        self.0[key].as_f64().filter(|number| *number > 0.)
    }

    fn is(&self, key: &str) -> bool {
        self.0[key].as_bool() == Some(true)
    }

    /// The title that the server made. The marks at its end have words of their own here.
    pub(super) fn title(&self) -> String {
        let marks = ["Default", "Forced", "External", "HearingImpaired"];
        let marks = marks.map(|mark| self.text(&format!("Localized{mark}")).unwrap_or_default());
        let title = self.text("DisplayTitle").or_else(|| self.text("Title"));
        let title = title.unwrap_or_default();
        let layout = self.text("ChannelLayout").unwrap_or_default();
        let mut text = String::new();
        for part in title.split(" - ").filter(|part| !marks.iter().any(|mark| mark == part)) {
            if !text.is_empty() {
                // "AAC Stereo" is one thing.
                text.push_str(if part.eq_ignore_ascii_case(&layout) { " " } else { ", " });
            }
            text.push_str(part);
        }
        text
    }

    /// The codec, the language and the layout if the title does not say them.
    fn rest_of(&self, title: &str) -> impl Iterator<Item = String> {
        let title = title.to_lowercase();
        let layout = self.text("ChannelLayout").filter(|layout| !title.contains(layout));
        let codec = self.text("Codec").map(|codec| codec.to_uppercase());
        let codec = codec.filter(|codec| !title.contains(&codec.to_lowercase()));
        // Without a title of its own the server writes the language there.
        let language = self.text("Language").filter(|_| self.text("DisplayTitle").is_none());
        [layout, codec, self.text("CodecTag"), language].into_iter().flatten()
    }

    fn video(&self) -> Vec<String> {
        let title = self.title();
        let [width, height] = ["Width", "Height"].map(|side| self.number(side));
        let size = width.zip(height);
        let size = size.map(|(width, height)| t!("%{width} x %{height}", width = width, height = height));
        let frames = self.number("RealFrameRate").or_else(|| self.number("AverageFrameRate"));
        let picture = [
            size,
            self.text("AspectRatio"),
            frames.map(|rate| t!("%{rate} fps", rate = short(rate))),
            self.number("BitDepth").map(|bits| t!("%{count} bit", count = bits)),
            self.is("IsInterlaced").then(|| t!("interlaced").to_owned()),
            self.is("IsAnamorphic").then(|| t!("anamorphic").to_owned()),
        ];
        let codec = self.text("Codec").unwrap_or_default();
        let mut colors = Vec::new();
        for color in ["ColorSpace", "ColorTransfer", "ColorPrimaries"] {
            colors.extend(self.text(color).filter(|color| !colors.contains(color)));
        }
        let level = self.number("Level").map(|number| level(&codec, number));
        let coding = [
            self.text("Profile"),
            level.map(|level| t!("level %{level}", level = level)),
            self.number("BitRate").map(rate),
        ];
        let coding = coding
            .into_iter()
            .flatten()
            .chain(colors)
            .chain(self.text("PixelFormat"));
        let mut ranges = Vec::new();
        for range in ["VideoRange", "VideoRangeType"] {
            let range = self.text(range).filter(|range| !title.contains(range.as_str()));
            ranges.extend(range.filter(|range| !ranges.contains(range)));
        }
        let vision = self.number("DvProfile").map(|profile| match self.number("DvLevel") {
            Some(level) => t!(
                "Dolby Vision profile %{profile}, level %{level}",
                profile = profile,
                level = level
            ),
            None => t!("Dolby Vision profile %{profile}", profile = profile),
        });
        let is_avc = self.is("IsAVC") || self.is("IsAvc");
        let frames = self.number("RefFrames").map(|count| {
            plural!(
                "%{count} reference frame",
                "%{count} reference frames",
                count = count as usize
            )
        });
        let rare = self
            .rest_of(&title)
            .chain(is_avc.then(|| "AVC".to_owned()))
            .chain(frames);
        let rare = ranges.into_iter().chain(vision).chain(rare);
        vec![
            title.clone(),
            joined(picture.into_iter().flatten()),
            joined(coding),
            joined(rare),
        ]
    }

    fn audio(&self) -> Vec<String> {
        let title = self.title();
        let channels = self.number("Channels").map(|count| {
            let count = count as usize;
            plural!("%{count} channel", "%{count} channels", count = count)
        });
        let hertz = self.number("SampleRate");
        let sound = [
            channels,
            hertz.map(|hertz| t!("%{rate} kHz", rate = short(hertz / 1e3))),
            self.number("BitRate").map(rate),
            self.number("BitDepth").map(|bits| t!("%{count} bit", count = bits)),
        ];
        let rare = self.rest_of(&title).chain(self.text("Profile"));
        let rare = rare.chain(self.marks(false));
        let sound = sound.into_iter().flatten().chain(rare);
        vec![title.clone(), joined(sound)]
    }

    fn subtitle(&self) -> String {
        let title = self.title();
        let form = if self.is("IsTextSubtitleStream") {
            t!("text")
        } else {
            t!("picture")
        };
        let rest = self.rest_of(&title).chain([form.to_owned()]).chain(self.marks(true));
        joined([title.clone()].into_iter().chain(rest))
    }

    /// `with_default` is false where the heading says it.
    fn marks(&self, with_default: bool) -> impl Iterator<Item = String> {
        let marks = [
            (with_default && self.is("IsDefault"), t!("standard")),
            (self.is("IsForced"), t!("forced")),
            (self.is("IsHearingImpaired"), t!("for the hearing impaired")),
            (self.is("IsExternal"), t!("in a file of its own")),
        ];
        marks
            .into_iter()
            .filter(|(is_on, _)| *is_on)
            .map(|(_, name)| name.to_owned())
    }
}

pub(super) fn joined(facts: impl IntoIterator<Item = String>) -> String {
    let facts = facts.into_iter().filter(|fact| !fact.is_empty());
    facts.collect::<Vec<_>>().join(", ")
}

/// "Media Info". The answer has every field of the dialog on the desktop that says more than "No".
fn media_info(item: &Value) -> Vec<Facts> {
    let sources = item["MediaSources"].as_array().filter(|sources| !sources.is_empty());
    let sources = sources.map_or_else(|| std::slice::from_ref(item), Vec::as_slice);
    let mut parts = Vec::new();
    let mut add = |name: String, lines: Vec<String>| {
        let lines: Vec<_> = lines.into_iter().filter(|line| !line.is_empty()).collect();
        if !lines.is_empty() {
            parts.push(Facts { name, lines });
        }
    };
    for source in sources {
        if sources.len() > 1 {
            let name = source["Name"].as_str().unwrap_or_default();
            add(t!("Version").into(), vec![name.to_owned()]);
        }
        let file = [
            source["Container"].as_str().map(str::to_owned),
            source["Size"].as_u64().map(downloads::size),
            source["Bitrate"].as_f64().map(rate),
        ];
        add(t!("File").into(), vec![joined(file.into_iter().flatten())]);
        let streams = source["MediaStreams"].as_array().filter(|streams| !streams.is_empty());
        let own = || item["MediaStreams"].as_array().filter(|_| sources.len() == 1);
        let streams = streams.or_else(own).into_iter().flatten();
        let mut subtitles = Vec::new();
        for stream in streams {
            let track = Track(stream);
            match stream["Type"].as_str().unwrap_or_default() {
                "Video" => add(t!("Video").into(), track.video()),
                "Audio" if track.is("IsDefault") => add(t!("Audio, standard").into(), track.audio()),
                "Audio" => add(t!("Audio").into(), track.audio()),
                "Subtitle" => subtitles.push(track.subtitle()),
                other => {
                    let title = track.title();
                    let facts = joined([title.clone()].into_iter().chain(track.rest_of(&title)));
                    let name = Some(other).filter(|name| !name.is_empty());
                    add(
                        name.map_or_else(|| t!("Stream").to_owned(), language::server_word),
                        vec![facts],
                    );
                }
            }
        }
        add(t!("Subtitles").into(), subtitles);
    }
    parts
}

impl manage::Refresh {
    /// The switches are for the other two modes only, see `refresh_items`.
    fn set_mode(&mut self, mode: &'static str) {
        self.mode = mode;
        if mode == "scan" {
            (self.images, self.trickplay) = (false, false);
        }
    }

    fn turn(&mut self, is_trickplay: bool) {
        let switch = if is_trickplay {
            &mut self.trickplay
        } else {
            &mut self.images
        };
        *switch = !*switch;
        if *switch && self.mode == "scan" {
            self.mode = "missing";
        }
    }
}

impl Desktop {
    /// The title whose menu was open: the one of a card with its place, or the one of the page.
    fn tv_subject(&self) -> Option<(Option<(usize, usize)>, &Item)> {
        let at = match &self.tv.chosen {
            Some(_) => Some(self.tv_chosen()?),
            None => None,
        };
        Some((at, self.media_item(at)?))
    }

    /// Runs an action of the desktop for the title whose menu is open.
    fn tv_action(&self, label: &'static str, name: &str, icon: IconName) -> Line {
        Line {
            icon: Some(icon),
            ..Line::new(name, move |app, window, cx| {
                let subject = app.tv_subject().map(|(at, _)| at);
                app.tv.list = None;
                if let Some(at) = subject {
                    app.run_action(label, at, window, cx);
                }
            })
        }
    }

    /// What can be done with a title besides playing it, from the entries of the desktop.
    pub(super) fn tv_title_actions(
        &self,
        item: &Item,
        actions: Vec<(&'static str, IconName)>,
    ) -> Vec<(&'static str, IconName)> {
        let manage = self.manage_actions(std::slice::from_ref(item), false);
        let can_collect = !self.is_away() && manage.iter().any(|(name, _)| *name == "Add to collection");
        of_title(actions, item, can_collect)
    }

    /// The last lines in the menu of a title.
    pub(super) fn tv_change_lines(&self, item: &Item) -> Vec<Line> {
        if self.is_away() {
            return Vec::new();
        }
        let manage = self.manage_actions(std::slice::from_ref(item), false);
        let edit = (!edits(&manage, item).is_empty()).then(|| Line {
            icon: Some(IconName::Pencil),
            ..Line::new(t!("Edit"), |app, _, cx| app.tv_open_list(Kind::Edit, cx))
        });
        let delete = item
            .can_delete
            .then(|| self.tv_action("Delete", t!("Delete"), IconName::Trash));
        apart(edit.into_iter().chain(delete))
    }

    pub(super) fn tv_edit_lines(&self) -> Vec<Line> {
        let Some((_, item)) = self.tv_subject() else {
            return Vec::new();
        };
        let manage = self.manage_actions(std::slice::from_ref(item), false);
        let line = |(label, icon, name, about)| Line {
            about: SharedString::from(about),
            ..self.tv_action(label, name, icon)
        };
        edits(&manage, item).into_iter().map(line).collect()
    }

    /// Opens the list for a dialog. The dialog comes back if there is none for it.
    pub(crate) fn tv_show_dialog(&mut self, dialog: Dialog, cx: &mut Context<Self>) -> Option<Dialog> {
        let Some(kind) = kind_of(&dialog).filter(|_| is_tv()) else {
            return Some(dialog);
        };
        self.tv.asked = Some(dialog);
        // One that waits for the server is open already.
        if self.tv.list.as_ref().is_none_or(|list| list.kind != kind) {
            self.tv_open_list(kind, cx);
        }
        cx.notify();
        None
    }

    /// Opens the list for an action whose dialog comes from the server. The number tells the answers apart.
    pub(crate) fn tv_wait_for(&mut self, label: &str, cx: &mut Context<Self>) -> Option<usize> {
        let kind = match label {
            "Add to playlist" => Kind::AddTo("playlist"),
            "Add to collection" => Kind::AddTo("collection"),
            "Media Info" => Kind::Info,
            _ => return None,
        };
        if !is_tv() {
            return None;
        }
        self.tv.asks += 1;
        self.tv.asked = None;
        self.tv_open_list(kind, cx);
        cx.notify();
        Some(self.tv.asks)
    }

    /// Whether the list that has asked for this answer is still open. An error closes it.
    pub(crate) fn tv_takes(&mut self, ask: usize, is_error: bool) -> bool {
        let is_open = self.tv.asks == ask
            && self.tv.asked.is_none()
            && matches!(
                self.tv.list.as_ref().map(|list| list.kind),
                Some(Kind::AddTo(_) | Kind::Info)
            );
        if is_open && is_error {
            self.tv.list = None;
            self.tv_note_move();
        }
        is_open
    }

    pub(super) fn tv_dialog_title(&self, kind: Kind) -> String {
        match (kind, &self.tv.asked) {
            (Kind::Delete, Some(Dialog::Delete(items))) => {
                let [question, _] = question(items);
                question
            }
            (Kind::Edit, _) => t!("Edit").into(),
            (Kind::Refresh, _) => t!("Refresh metadata").into(),
            (Kind::Info, _) => t!("Media Info").into(),
            (Kind::AddTo("playlist"), _) => t!("Add to playlist").into(),
            (Kind::AddTo(_), _) => t!("Add to collection").into(),
            (Kind::Name("playlist"), _) => t!("New playlist").into(),
            (Kind::Name("group"), _) => t!("New group").into(),
            (Kind::Name(_), _) => t!("New collection").into(),
            (Kind::Selection, _) => t!("%{count} selected", count = self.selected_items.len()),
            (Kind::Groups, _) => "SyncPlay".into(),
            _ => String::new(),
        }
    }

    /// What stands above the lines: a name in bold letters, and a text.
    pub(super) fn tv_dialog_text(&self, kind: Kind) -> (String, String) {
        match (kind, &self.tv.asked) {
            (Kind::Delete, Some(Dialog::Delete(items))) => {
                let names: Vec<_> = items.iter().map(|item| item.name.as_str()).collect();
                let has_files = items
                    .iter()
                    .any(|item| !matches!(item.kind.as_str(), "BoxSet" | "Playlist"));
                let text = if has_files {
                    t!("The files on the server are deleted too.")
                } else {
                    ""
                };
                (names.join(", "), text.into())
            }
            (Kind::Page(ask), _) => self.tv_ask_text(ask),
            (Kind::AddTo(_) | Kind::Info, None) => (String::new(), t!("Loading").into()),
            (Kind::Name(_), _) => (String::new(), t!("Name").into()),
            (Kind::Groups, _) => match (&self.group, &self.tv.groups) {
                (Some(group), _) if group.joined => (group.name.clone(), group.participants.clone()),
                (Some(group), _) => (group.name.clone(), t!("Connecting...").into()),
                (None, None) => (String::new(), t!("Loading").into()),
                (None, Some(list)) if syncplay::groups(list).next().is_none() => {
                    (String::new(), t!("No groups").into())
                }
                _ => Default::default(),
            },
            _ => Default::default(),
        }
    }

    /// What stands below the lines, and whether a line is above it.
    pub(super) fn tv_text_below(&self, kind: Kind) -> Option<(&'static str, bool)> {
        match kind {
            // Without this right the user has never seen that form.
            Kind::Edit if self.policy.is_administrator => Some((t(ELSEWHERE), true)),
            Kind::Groups => Some((t!("Everybody in a group can pause and seek for all."), false)),
            _ => None,
        }
    }

    pub(super) fn tv_asked_lines(&self, kind: Kind) -> Vec<Line> {
        match (kind, &self.tv.asked) {
            (Kind::Delete, Some(Dialog::Delete(items))) => {
                let [_, no] = question(items);
                let delete = Line::new(t!("Delete"), |app, _, cx| {
                    app.tv.list = None;
                    if let Some(Dialog::Delete(items)) = app.tv.asked.take() {
                        app.delete_items(items, cx);
                    }
                });
                vec![Line::new(&no, |app, _, _| app.tv.list = None), delete]
            }
            (Kind::Refresh, Some(Dialog::Refresh(refresh))) => self.tv_refresh_lines(refresh),
            (Kind::AddTo(kind), Some(Dialog::Lists(_, _, lists))) => {
                let new = if kind == "playlist" {
                    t!("New playlist")
                } else {
                    t!("New collection")
                };
                let new = Line {
                    icon: Some(IconName::Plus),
                    ..Line::new(new, move |app, window, cx| app.tv_ask_name(kind, window, cx))
                };
                let line = |(n, list): (usize, &Item)| Line {
                    value: list
                        .child_count
                        .map(|count| grouped(count.max(0) as usize))
                        .unwrap_or_default()
                        .into(),
                    is_apart: n == 0,
                    ..Line::new(&list.name, move |app, _, cx| app.tv_add_to(Some(n), String::new(), cx))
                };
                let lists = lists.iter().enumerate().map(line);
                [new].into_iter().chain(lists).collect()
            }
            (Kind::Name(_), _) => {
                let field = Line::new(t!("Name"), |app, window, cx| {
                    if let Some(name) = app.tv.name.clone() {
                        app.tv_type(&name, window, cx);
                    }
                });
                let create = Line {
                    icon: Some(IconName::Plus),
                    ..Line::new(t!("Create"), |app, window, cx| app.tv_create(window, cx))
                };
                vec![field, create]
            }
            (Kind::Groups, _) => self.tv_group_lines(),
            _ => Vec::new(),
        }
    }

    fn tv_refresh_lines(&self, refresh: &manage::Refresh) -> Vec<Line> {
        let change = |app: &mut Self, change: &dyn Fn(&mut manage::Refresh)| {
            if let Some(Dialog::Refresh(refresh)) = &mut app.tv.asked {
                change(refresh);
            }
        };
        let modes = [
            ("scan", t!("New and changed files")),
            ("missing", t!("What is missing")),
            ("all", t!("Replace everything")),
        ];
        let modes = modes.map(|(mode, name)| Line {
            is_checked: refresh.mode == mode,
            ..Line::new(name, move |app, _, _| change(app, &|refresh| refresh.set_mode(mode)))
        });
        let switch = |name: &str, is_trickplay: bool, is_on: bool| Line {
            switch: Some(is_on),
            ..Line::new(name, move |app, _, _| {
                change(app, &|refresh| refresh.turn(is_trickplay))
            })
        };
        let images = switch(t!("Replace images"), false, refresh.images);
        let trickplay = refresh
            .has_trickplay()
            .then(|| switch(t!("Replace trickplay pictures"), true, refresh.trickplay));
        let start = Line {
            icon: Some(IconName::RefreshCw),
            is_apart: true,
            ..Line::new(t!("Refresh"), |app, _, cx| {
                app.tv.list = None;
                if let Some(Dialog::Refresh(refresh)) = app.tv.asked.take() {
                    app.refresh_items(refresh, cx);
                }
            })
        };
        let mut lines: Vec<_> = modes.into();
        lines.extend(apart([images].into_iter().chain(trickplay)));
        lines.push(start);
        lines
    }

    /// Puts the titles into one of the lists, or into a new one with this name.
    fn tv_add_to(&mut self, list: Option<usize>, name: String, cx: &mut Context<Self>) {
        self.tv.list = None;
        if let Some(Dialog::Lists(kind, ids, lists)) = self.tv.asked.take() {
            let id = list.and_then(|n| lists.get(n)).map(|list| list.id.clone());
            self.add_to_list(kind, id, name, ids, cx);
        }
    }

    /// Asks for the name of a new playlist, collection or group. The keyboard opens at once.
    fn tv_ask_name(&mut self, kind: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let name = cx.new(|cx| InputState::new(window, cx));
        self.tv.name = Some(name.clone());
        self.tv_open_list(Kind::Name(kind), cx);
        self.tv_type(&name, window, cx);
    }

    /// The button of the keyboard that goes on, and the line "Create".
    pub(super) fn tv_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(Kind::Name(kind)), Some(field)) = (self.tv.list.as_ref().map(|list| list.kind), self.tv.name.clone())
        else {
            return;
        };
        let name = field.read(cx).value().trim().to_owned();
        if name.is_empty() {
            return self.tv_type(&field, window, cx);
        }
        self.focus.focus(window, cx);
        if kind == "group" {
            self.tv.list = None;
            self.enter_group(name, None);
        } else {
            self.tv_add_to(None, name, cx);
        }
    }

    /// The field for the name and the line below it.
    pub(super) fn tv_draw_name(&self, at: usize, lines: &[Line], cx: &mut Context<Self>) -> Div {
        let paint = self.tv.paint.on_panel(Part::Menu);
        let field = self.tv.name.as_ref().map(|name| {
            let field = Input::new(name)
                .appearance(false)
                .px_0()
                .h(u(60.))
                .text_size(u(32.))
                .line_height(u(44.))
                .text_color(paint.ink);
            div()
                .h(u(88.))
                .mb(u(18.))
                .px(u(28.))
                .flex()
                .items_center()
                .rounded(u(16.))
                .border(u(4.))
                .border_color(if at == 0 { paint.fill } else { paint.dim(0.25) })
                .child(div().flex_1().min_w_0().child(field))
        });
        let create = lines.get(1).map(|line| self.tv_line(1, line, at == 1, &paint, cx));
        div().children(field).children(create)
    }

    /// "Media Info" as a text, which Up and Down move.
    pub(super) fn tv_draw_info(&self, scroll: &ScrollHandle) -> AnyElement {
        let paint = self.tv.paint.on_panel(Part::Menu);
        let mut parts = match &self.tv.asked {
            Some(Dialog::Info(item)) => media_info(&item.raw),
            _ => Vec::new(),
        };
        if parts.is_empty() && self.tv.asked.is_some() {
            parts.push(Facts {
                name: String::new(),
                lines: vec![t!("No stream details available").into()],
            });
        }
        let parts = parts.into_iter().map(|part| {
            let name = div().text_size(u(24.)).line_height(u(34.)).child(part.name);
            let line = |line: String| div().text_size(u(28.)).line_height(u(40.)).child(line);
            div()
                .mb(u(26.))
                .child(name.text_color(paint.dim(0.55)))
                .children(part.lines.into_iter().map(line))
        });
        div()
            .id("tv-info")
            .flex_1()
            .min_h_0()
            .mx(u(32.))
            .overflow_y_scroll()
            .track_scroll(scroll)
            .children(parts)
            .into_any_element()
    }

    /// The group has ended. If its list is open, it shows the others now.
    pub(crate) fn tv_follow_group(&mut self, cx: &mut Context<Self>) {
        if self.tv.list.as_ref().is_some_and(|list| list.kind == Kind::Groups) {
            self.tv_show_groups(cx);
        }
    }

    /// Asks for the groups. The list is open at once, and an answer after it was closed changes nothing.
    pub(crate) fn tv_show_groups(&mut self, cx: &mut Context<Self>) {
        self.tv.groups = None;
        self.tv_open_list(Kind::Groups, cx);
        if self.group.is_some() {
            return cx.notify();
        }
        self.run_task(
            cx,
            |client| Ok(client.request("GET", "SyncPlay/List", &[], None)),
            |app, groups, _| {
                let is_open = app.tv.list.as_ref().is_some_and(|list| list.kind == Kind::Groups);
                match groups {
                    Ok(groups) => app.tv.groups = Some(groups),
                    Err(e) if is_open => {
                        app.tv.list = None;
                        app.tv_note_move();
                        app.notice = e.to_string();
                    }
                    Err(_) => {}
                }
            },
        );
    }

    fn tv_group_lines(&self) -> Vec<Line> {
        if self.group.is_some() {
            let leave = Line::new(t!("Leave group"), |app, _, _| {
                app.tv.list = None;
                app.group = None;
            });
            return vec![Line {
                icon: Some(IconName::LogOut),
                ..leave
            }];
        }
        let can_create = self.policy.sync_play_access == "CreateAndJoinGroups";
        let new = can_create.then(|| Line {
            icon: Some(IconName::Plus),
            ..Line::new(t!("New group"), |app, window, cx| app.tv_ask_name("group", window, cx))
        });
        let groups = self.tv.groups.iter().flat_map(syncplay::groups);
        let groups = groups.enumerate().map(|(n, (id, name, participants))| Line {
            about: participants.into(),
            is_apart: n == 0 && can_create,
            ..Line::new(&name.clone(), move |app, _, _| {
                app.tv.list = None;
                app.enter_group(name.clone(), Some(id.clone()));
            })
        });
        new.into_iter().chain(groups).collect()
    }

    /// Marks the title of a card, or takes the mark away. Other cards say why they cannot be marked.
    pub(super) fn tv_select_card(&mut self, row: usize, at: usize, cx: &mut Context<Self>) {
        let place = Some((row, at));
        if self.media_item(place).is_some_and(media::can_select) {
            self.toggle_item(place, cx);
        } else {
            self.notice = t!("Only films, shows, seasons and episodes can be selected.").into();
        }
    }

    /// What can be done with all titles that are selected.
    pub(super) fn tv_selection_lines(&self) -> Vec<Line> {
        let items = &self.selected_items;
        let is_there = !self.is_away();
        let manage = self.manage_actions(items, false);
        let can = |label: &str| is_there && manage.iter().any(|(name, _)| *name == label);
        let can_load = is_there && (self.may_save() || items.iter().all(|item| self.may_download(item)));
        let line = |(label, icon, _): (&'static str, IconName, bool)| Line {
            icon: Some(icon),
            ..Line::new(t(label), move |app, window, cx| {
                app.tv.list = None;
                let items = app.selected_items.clone();
                if label == "Play" {
                    app.selected_items.clear();
                }
                app.media_action(label, items, false, window, cx);
            })
        };
        let common = [
            (texts!("Play"), IconName::Play, true),
            (texts!("Add to playlist"), IconName::ListPlus, is_there),
            (
                texts!("Add to collection"),
                IconName::FolderPlus,
                can("Add to collection"),
            ),
            (texts!("Download"), IconName::Download, can_load),
        ];
        let rare = [
            (texts!("Refresh metadata"), IconName::RefreshCw, can("Refresh metadata")),
            (texts!("Delete"), IconName::Trash, can("Delete")),
        ];
        let nothing = Line {
            icon: Some(IconName::X),
            ..Line::new(t!("Select nothing"), |app, _, _| {
                app.tv.list = None;
                app.selected_items.clear();
            })
        };
        let is_shown = |(.., is_shown): &(&str, IconName, bool)| *is_shown;
        let mut lines: Vec<_> = common.into_iter().filter(is_shown).map(line).collect();
        lines.extend(apart(rare.into_iter().filter(is_shown).map(line)));
        lines.extend(apart([nothing]));
        lines
    }

    /// Says next to the clock how many titles are selected.
    pub(super) fn tv_selection_sign(&self, cx: &mut Context<Self>) -> Div {
        let text = t!("%{count} selected", count = self.selected_items.len());
        let open = cx.listener(|app, _, _, cx| {
            app.tv_open_list(Kind::Selection, cx);
            cx.notify();
        });
        self.tv_sign(IconName::SquareCheck, text, open)
    }
}

#[cfg(test)]
mod tests {
    use super::{Desktop, Facts, IconName, Item, edits, media_info, of_title, question};
    use crate::manage::Refresh;
    use serde_json::json;

    fn item(kind: &str, name: &str) -> Item {
        serde_json::from_value(json!({"Id": name, "Type": kind, "Name": name})).unwrap()
    }

    #[test]
    fn delete_says_what_goes() {
        let ask = |kind: &str| question(&[item(kind, "A")]);
        assert_eq!(ask("Movie"), ["Delete this film?", "Keep it"]);
        assert_eq!(ask("Series")[0], "Delete this show?");
        assert_eq!(ask("Playlist")[0], "Delete this playlist?");
        assert_eq!(ask("Trailer")[0], "Delete this title?");
        let both = question(&[item("Movie", "A"), item("Series", "B")]);
        assert_eq!(both, ["Delete 2 items?", "Keep them"]);
    }

    #[test]
    fn a_menu_has_only_what_a_tv_can_do() {
        let names = |kind: &str, can_collect: bool| {
            let item = item(kind, "A");
            let actions = of_title(Desktop::media_actions(&item, false, true), &item, can_collect);
            actions.into_iter().map(|(name, _)| name).collect::<Vec<_>>()
        };
        let film = [
            "Play",
            "Select",
            "Add to playlist",
            "Add to collection",
            "Download",
            "Media Info",
        ];
        assert_eq!(names("Movie", true), film);
        assert!(!names("Movie", false).contains(&"Add to collection"));
        // Only films, shows, seasons and episodes can be selected.
        assert!(names("Season", true).contains(&"Select"));
        for kind in ["Playlist", "MusicAlbum"] {
            assert_eq!(names(kind, false), ["Play All", "Add to playlist", "Download All"]);
        }
        assert_eq!(names("MusicArtist", true), ["Add to collection", "Download All"]);
        assert!(names("Person", false).is_empty());
    }

    #[test]
    fn edit_has_what_works_with_a_remote() {
        let icon = IconName::Pencil;
        let all = [
            "Add to collection",
            "Identify",
            "Edit metadata",
            "Edit images",
            "Refresh metadata",
            "Edit subtitles",
            "Delete",
        ];
        let lines = |actions: &[&'static str], kind: &str| {
            let actions: Vec<_> = actions.iter().map(|name| (*name, icon)).collect();
            let lines = edits(&actions, &item(kind, "A")).into_iter();
            lines.map(|(.., name, about)| (name, about)).collect::<Vec<_>>()
        };
        let film = [
            ("Identify", "When the server took it for another film"),
            ("Images", "Poster, backdrop, logo"),
            ("Subtitles", "Look for more, or delete one"),
            ("Refresh metadata", ""),
        ];
        assert_eq!(lines(&all, "Movie"), film);
        let song = [
            ("Images", ""),
            ("Lyrics", "Look for others, or delete them"),
            ("Refresh metadata", ""),
        ];
        let actions = ["Edit metadata", "Edit images", "Refresh metadata", "Edit lyrics"];
        assert_eq!(lines(&actions, "Audio"), song);
        // Without the right to do any of it the menu has no "Edit".
        assert!(lines(&["Add to collection", "Delete"], "Movie").is_empty());
    }

    #[test]
    fn a_switch_of_the_refresh_is_on_only_where_it_does_something() {
        let mut refresh = Refresh {
            items: Vec::new(),
            mode: "scan",
            images: false,
            trickplay: false,
        };
        let state = |refresh: &Refresh| (refresh.mode, refresh.images, refresh.trickplay);
        refresh.turn(false);
        assert_eq!(state(&refresh), ("missing", true, false));
        refresh.set_mode("all");
        refresh.turn(true);
        assert_eq!(state(&refresh), ("all", true, true));
        refresh.turn(false);
        assert_eq!(state(&refresh), ("all", false, true));
        refresh.set_mode("scan");
        assert_eq!(state(&refresh), ("scan", false, false));
    }

    fn part(name: &str, lines: &[&str]) -> Facts {
        Facts {
            name: name.into(),
            lines: lines.iter().map(|line| line.to_string()).collect(),
        }
    }

    #[test]
    fn media_info_has_a_few_short_lines() {
        let mark = json!({"LocalizedDefault": "Default", "LocalizedHearingImpaired": "Hearing Impaired"});
        let track = |own: serde_json::Value| {
            let mut track = mark.clone();
            track.as_object_mut().unwrap().extend(own.as_object().unwrap().clone());
            track
        };
        let streams = json!([
            {"Type": "Video", "Codec": "h264", "DisplayTitle": "1080p H264 SDR", "Width": 1920, "Height": 1080,
             "AspectRatio": "16:9", "RealFrameRate": 23.976025, "BitDepth": 8, "Profile": "High", "Level": 40,
             "BitRate": 11600000, "ColorSpace": "bt709", "ColorTransfer": "bt709", "ColorPrimaries": "bt709",
             "PixelFormat": "yuv420p", "VideoRange": "Unknown", "VideoRangeType": "Unknown", "IsInterlaced": false,
             "IsDefault": true, "IsAVC": false},
            track(json!({"Type": "Audio", "Codec": "dts", "DisplayTitle": "English - DTS - 5.1 - Default",
             "Language": "eng", "ChannelLayout": "5.1", "Channels": 6, "SampleRate": 48000, "BitRate": 640000,
             "IsDefault": true, "Level": 0, "VideoRange": "Unknown"})),
            track(json!({"Type": "Audio", "Codec": "aac", "DisplayTitle": "French - AAC - Stereo",
             "ChannelLayout": "stereo", "Channels": 2, "SampleRate": 44100, "BitRate": 192000, "IsDefault": false})),
            track(json!({"Type": "Subtitle", "Codec": "subrip", "DisplayTitle": "English - Default - SUBRIP",
             "IsTextSubtitleStream": true, "IsDefault": true, "Width": 0, "Height": 0})),
            track(json!({"Type": "Subtitle", "Codec": "subrip", "DisplayTitle": "English - Hearing Impaired - SUBRIP",
             "IsTextSubtitleStream": true, "IsHearingImpaired": true})),
            track(json!({"Type": "Subtitle", "Codec": "PGSSUB", "DisplayTitle": "Japanese - PGSSUB",
             "IsTextSubtitleStream": false})),
        ]);
        let source = json!({"Container": "mkv", "Size": 10_100_000_000_u64, "Bitrate": 12_400_000, "Path": "private",
            "MediaStreams": streams});
        let expected = [
            part("File", &["mkv, 10.1 GB, 12.4 Mbps"]),
            part(
                "Video",
                &[
                    "1080p H264 SDR",
                    "1920 x 1080, 16:9, 23.976 fps, 8 bit",
                    "High, level 4.0, 11.6 Mbps, bt709, yuv420p",
                ],
            ),
            part("Audio, standard", &["English, DTS 5.1", "6 channels, 48 kHz, 640 kbps"]),
            part("Audio", &["French, AAC Stereo", "2 channels, 44.1 kHz, 192 kbps"]),
            part(
                "Subtitles",
                &[
                    "English, SUBRIP, text, standard",
                    "English, SUBRIP, text, for the hearing impaired",
                    "Japanese, PGSSUB, picture",
                ],
            ),
        ];
        assert_eq!(media_info(&json!({"MediaSources": [source]})), expected);
        assert!(media_info(&json!({"Name": "A"})).is_empty());
    }

    #[test]
    fn media_info_loses_no_field() {
        let video = json!({"Type": "Video", "Codec": "hevc", "CodecTag": "dvh1", "DisplayTitle": "4K HEVC", "Level": 153,
            "IsAVC": true, "IsAnamorphic": true, "IsInterlaced": true, "AverageFrameRate": 25, "VideoRange": "HDR",
            "VideoRangeType": "DOVIWithHDR10", "ColorSpace": "bt2020nc", "ColorTransfer": "smpte2084",
            "ColorPrimaries": "bt2020", "RefFrames": 2, "DvProfile": 8, "DvLevel": 6});
        let audio = json!({"Type": "Audio", "Codec": "flac", "Title": "Comment", "Language": "ger", "Profile": "LC",
            "ChannelLayout": "7.1", "Channels": 1, "BitDepth": 24, "IsForced": true, "IsExternal": true});
        let source = |name: &str| json!({"Name": name, "MediaStreams": [video, audio]});
        let parts = media_info(&json!({"MediaSources": [source("One"), source("Two")]}));
        let expected = [
            part("Version", &["One"]),
            part(
                "Video",
                &[
                    "4K HEVC",
                    "25 fps, interlaced, anamorphic",
                    "level 5.1, bt2020nc, smpte2084, bt2020",
                    "HDR, DOVIWithHDR10, Dolby Vision profile 8, level 6, dvh1, AVC, 2 reference frames",
                ],
            ),
            part(
                "Audio",
                &[
                    "Comment",
                    "1 channel, 24 bit, 7.1, FLAC, ger, LC, forced, in a file of its own",
                ],
            ),
            part("Version", &["Two"]),
        ];
        assert_eq!(parts[..4], expected);
        assert_eq!(parts.len(), 6);
    }
}
