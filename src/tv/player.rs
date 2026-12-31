//! The player: the bar over the video with its lists, what the video offers by itself, and the page of a song.
use super::{card::text_line, list::Line, playing, title::Piece, *};
use crate::player::{
    Choice, Entry, Hidden, Offer, QUICK, SUBTITLE_SIZES, Video, chapter_name, episode_title, menu_face, size_label,
    step_icon, step_label, timestamp,
};
use jfc_core::{api::LyricLine, mpv::State, quality::format_label, session::NowPlaying};

const VISIBLE: Duration = Duration::from_secs(5);
const BUTTON: f32 = 68.;
/// Room for the shadow of the selected button.
const SHADOW: f32 = 40.;
/// From the lower edge of the screen to the times, and how much of it belongs to the seek bar and the preview.
const TIMES: f32 = 114.;
const SEEK: f32 = 470.;
const PREVIEW: f32 = 480.;
/// What the bar covers at the top and at the bottom.
const COVERED: [f32; 2] = [170., 250.];
const ABOVE_PREVIEW: f32 = 550.;

/// What the selection is in, from the top to the bottom.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Area {
    /// The words of a song without times.
    Lyrics,
    /// What a plugin shows here. The pointer selects there.
    Plugins,
    Offers,
    Seek,
    #[default]
    Buttons,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Press {
    /// One of `steps`.
    Step(&'static str),
    /// Makes the song a favorite.
    Favorite,
    Open(Menu),
}

impl Default for Press {
    fn default() -> Self {
        Self::Step("space")
    }
}

/// What people use all the time has a button of its own over a video. The rest is behind the three dots.
const ROW: [Menu; 4] = [Menu::Version, Menu::Audio, Menu::Subtitles, Menu::Chapters];
/// The same for a song, and for an audiobook, which is long and has nothing else in its queue.
const SONG: [Menu; 2] = [Menu::Chapters, Menu::Queue];
const BOOK: [Menu; 3] = [Menu::Chapters, Menu::Speed, Menu::Sleep];

/// The lists of the player.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Menu {
    Audio,
    AudioDelay,
    Subtitles,
    SecondSubtitle,
    SubtitleSize,
    SubtitleDelay,
    Chapters,
    Quality,
    Version,
    Speed,
    Queue,
    Aspect,
    Sleep,
    More,
}

/// The controls over a video or a song on a TV.
#[derive(Default)]
pub(crate) struct Osd {
    area: Area,
    button: Press,
    offer: Option<Offer>,
    /// The lists that the open one goes back to.
    parents: Vec<Menu>,
    /// Whether "Stop" is selected in the question if somebody is still watching.
    stops: bool,
    /// When the user closed the bar, and whether the video was paused then.
    closed: Option<(Instant, bool)>,
    /// When the bar went away by itself.
    hidden: Option<Instant>,
    /// The last press that changed what OK does.
    acted: Option<Instant>,
    /// The preview picture is decoded. No frame comes by itself when that is done.
    has_picture: bool,
    row: ScrollHandle,
    lyrics: ScrollHandle,
    /// The entry of the queue that played in the last tick.
    entry: Option<u64>,
    /// Stands for everything that the last frame showed.
    shown: u64,
}

impl Osd {
    pub(crate) fn new() -> Self {
        Self {
            acted: Some(Instant::now()),
            ..Self::default()
        }
    }

    fn select(&mut self, area: Area) {
        self.area = area;
        self.closed = None;
    }

    /// Selects the button that the user needs first.
    fn start(&mut self) {
        self.select(Area::Buttons);
        self.button = Press::default();
        self.row.scroll_to_item(0);
    }

    /// The page of a song opens again. The press that did it must not pause the song.
    pub(super) fn open(&mut self) {
        self.start();
        self.acted = Some(Instant::now());
    }

    fn is_quick(&self) -> bool {
        self.acted.is_some_and(|at| at.elapsed() < QUICK)
    }
}

impl Menu {
    /// The name in `Video::choices` and `Video::has_menu`.
    fn kind(self) -> &'static str {
        match self {
            Self::Audio | Self::AudioDelay => "Audio",
            Self::Subtitles | Self::SecondSubtitle | Self::SubtitleSize | Self::SubtitleDelay => "Subtitle",
            Self::Chapters => "Chapters",
            Self::Quality => "Quality",
            Self::Version => "Version",
            Self::Speed => "Speed",
            Self::Queue => "Queue",
            Self::Aspect => "Aspect",
            Self::Sleep => "Sleep",
            Self::More => "",
        }
    }

    /// The menu with this name in `MENUS`.
    fn of(kind: &str) -> Option<Self> {
        Some(match kind {
            "Audio" => Self::Audio,
            "Subtitle" => Self::Subtitles,
            "Chapters" => Self::Chapters,
            "Quality" => Self::Quality,
            "Version" => Self::Version,
            "Speed" => Self::Speed,
            "Queue" => Self::Queue,
            "Aspect" => Self::Aspect,
            "Sleep" => Self::Sleep,
            _ => return None,
        })
    }

    pub(super) fn title(self) -> &'static str {
        match self {
            Self::AudioDelay => t!("Audio delay"),
            Self::SecondSubtitle => t!("Second subtitle"),
            Self::SubtitleSize => t!("Subtitle size"),
            Self::SubtitleDelay => t!("Subtitle delay"),
            menu => menu_face(menu.kind()).0,
        }
    }

    /// The name of the line that opens it.
    fn line(self) -> &'static str {
        match self {
            Self::SubtitleSize => t!("Size"),
            Self::SubtitleDelay | Self::AudioDelay => t!("Delay"),
            menu => menu.title(),
        }
    }

    fn icon(self) -> IconName {
        menu_face(self.kind()).1
    }
}

/// Takes away names until the row fits in the `width`, and says how far the buttons are apart. The icons stay, and so
/// does every button.
fn fit_names(pieces: &mut [(Press, Piece)], width: f32, measure: impl Fn(&str) -> f32) -> f32 {
    let row = |pieces: &[(Press, Piece)]| {
        let one = |(_, piece): &(Press, Piece)| match piece.name.as_str() {
            "" => BUTTON,
            name => 56. + piece.icon.as_ref().map_or(0., |_| 50.) + measure(name).min(480.),
        };
        // There is one more gap where the row is parted.
        pieces.iter().map(|piece| one(piece) + 16.).sum::<f32>()
    };
    const NAMES: [Menu; 7] = [
        Menu::Chapters,
        Menu::Queue,
        Menu::Sleep,
        Menu::Speed,
        Menu::Version,
        Menu::Subtitles,
        Menu::Audio,
    ];
    for menu in NAMES {
        if row(pieces) <= width {
            return 16.;
        }
        let piece = pieces.iter_mut().find(|(press, _)| *press == Press::Open(menu));
        if let Some((_, piece)) = piece {
            piece.name.clear();
        }
    }
    if row(pieces) <= width { 16. } else { 8. }
}

/// "0.0 s", "-0.15 s"
fn delay_label(seconds: f64) -> String {
    // Without the sum a tiny negative number gives "-0.0".
    let label = format!("{:.2}", (seconds * 100.).round() / 100. + 0.);
    let label = label.strip_suffix('0').unwrap_or(&label);
    t!("%{time} s", time = decimal(label))
}

/// The delays that can be chosen in milliseconds, with the one that is on.
fn delays(now: f64) -> Vec<i64> {
    let near = (0..40).map(|n| n * 50);
    let further = (8..40).map(|n| n * 250);
    let far = (10..=60).map(|n| n * 1000);
    let later: Vec<_> = near.chain(further).chain(far).collect();
    let earlier = later.iter().rev().map(|delay| -delay);
    let mut delays: Vec<_> = earlier.chain(later.iter().copied().skip(1)).collect();
    let now = (now * 1000.).round() as i64;
    if let Err(at) = delays.binary_search(&now) {
        delays.insert(at, now);
    }
    delays
}

/// The line of the song that is sung, if the lyrics have times.
fn sung(lines: &[LyricLine], position: f64) -> Option<usize> {
    let ticks = position * 10_000_000.;
    lines
        .iter()
        .rposition(|line| line.start.is_some_and(|start| start as f64 <= ticks))
}

fn is_timed(lines: &[LyricLine]) -> bool {
    lines.iter().any(|line| line.start.is_some())
}

/// Changes a color of the theme that could not be read on what is behind the text.
fn readable(mut text: Div, paint: &Paint) -> Div {
    let color = text.style().text.color;
    if color.is_some_and(|color| color.a < 0.5 || (color.l - paint.paper.l).abs() < 0.3) {
        text = text.text_color(paint.ink);
    }
    text
}

impl Video {
    fn osd_now(&self) -> Option<Arc<NowPlaying>> {
        self.session.as_ref()?.now_playing()
    }

    /// Keeps the bar away after a press that was not meant for it. The next one opens it again.
    fn osd_stay_closed(&mut self) {
        if !self.controls_visible {
            self.osd.closed = Some((Instant::now(), self.player.state().paused));
        }
    }

    fn osd_presses(&self, state: &State) -> Vec<Press> {
        let now = self.osd_now();
        let row: &[Menu] = match &self.track {
            None => &ROW,
            Some(track) if playing::is_book(track) => &BOOK,
            Some(_) => &SONG,
        };
        let menus = row.iter().copied();
        let menus = menus.filter(|menu| self.has_menu(menu.kind(), now.as_deref(), state));
        // What is on can be seen, and turned off, without a look behind the three dots.
        let others = [
            (Press::Step("backspace"), self.last_channel().is_some()),
            (
                Press::Open(Menu::Sleep),
                self.sleep_label().is_some() && !row.contains(&Menu::Sleep),
            ),
            (Press::Step("i"), self.stats),
            (Press::Step("m"), state.muted),
        ];
        let others = others.into_iter().filter(|(_, is_shown)| *is_shown);
        let steps = self.osd_steps(now.as_deref(), state).into_iter();
        steps
            .map(Press::Step)
            .chain(self.is_favorite_song().map(|_| Press::Favorite))
            .chain(menus.map(Press::Open))
            .chain(others.map(|(press, _)| press))
            .chain([Press::Open(Menu::More)])
            .collect()
    }

    /// The offer that OK takes. Over a video without the bar it is the first one.
    fn osd_offer(&self) -> Option<Offer> {
        let offers = self.offers();
        let is_selected = !self.controls_visible || self.osd.area == Area::Offers;
        let chosen = self.osd.offer.filter(|offer| offers.contains(offer));
        chosen.or(offers.first().copied()).filter(|_| is_selected)
    }
}

impl Desktop {
    /// Whether the keys belong to the player.
    pub(crate) fn tv_plays(&self) -> bool {
        is_tv() && self.watching() && self.media_dialog.is_none() && !self.plugins.has_dialog()
    }

    /// Whether the pointer selects something in the player.
    pub(super) fn tv_points_in_player(&self) -> bool {
        let video = self.video.as_ref().filter(|video| video.controls_visible);
        video.is_some_and(|video| video.osd.area == Area::Plugins) && self.tv.list.is_none()
    }

    /// The rows of the controls from top to bottom.
    fn tv_areas(&self, video: &Video) -> Vec<Area> {
        let state = video.player.state();
        let lyrics = &video.track_info.lyrics.lyrics;
        let has_lyrics = video.track.is_some() && !lyrics.is_empty() && !is_timed(lyrics);
        let areas = [
            (Area::Lyrics, has_lyrics),
            (Area::Plugins, self.plugins.has_blocks("player")),
            (Area::Offers, !video.offers().is_empty()),
            (Area::Seek, video.osd_total(&state).is_some()),
            (Area::Buttons, true),
        ];
        let areas = areas.into_iter().filter(|(_, is_shown)| *is_shown);
        areas.map(|(area, _)| area).collect()
    }

    /// Handles a key of the remote. The keys for play, pause and so on do not come here.
    pub(super) fn tv_player_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let is_pointing = self.tv_points_in_player();
        let is_done = self.tv_press_in_player(key, window, cx);
        if is_pointing && !self.tv_points_in_player() {
            // What the pointer is on looks selected. Nobody has moved a mouse here, which would open the bar again.
            let away = Point::default();
            if let Some(video) = &mut self.video {
                video.mouse = away;
            }
            self.point_at(away, window, cx);
        }
        // So that the frame of this press shows everything.
        self.tv_player_tick(window, cx);
        is_done
    }

    fn tv_press_in_player(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !matches!(key, "up" | "down" | "left" | "right" | "enter" | "escape") {
            return false;
        }
        let repeats = self.tv.repeats(key);
        let Some(video) = &mut self.video else { return false };
        // OK only counts once while it is held, and not for a button that was not there yet.
        if key == "enter" && (repeats > 0 || video.osd.is_quick()) {
            return true;
        }
        if video.asking {
            match key {
                "left" => video.osd.stops = false,
                "right" => video.osd.stops = true,
                "enter" => {
                    video.osd.acted = Some(Instant::now());
                    video.key(if video.osd.stops { "stop" } else { "space" }, window);
                }
                "escape" => video.touch(),
                _ => {}
            }
            return true;
        }
        video.touch();
        if self.tv.list.is_some() {
            self.tv_list_key(key, window, cx);
            return true;
        }
        let state = video.player.state();
        if !video.controls_visible {
            let has_card = video.next.is_some();
            match key {
                "enter" if video.has_new_offer() => video.key("space", window),
                "enter" => match video.osd_offer() {
                    Some(offer) => self.tv_take_offer(offer, window),
                    None if state.loaded => video.key("space", window),
                    None => {}
                },
                "left" | "right" if has_card => self.tv_step_offer(key),
                "left" | "right" => self.seek_by_key(key, key == "left"),
                "escape" if has_card => self.tv_take_offer(Offer::Hide, window),
                // This was meant for the bar.
                "escape" if video.osd.hidden.is_some_and(|at| at.elapsed() < QUICK) => video.osd_stay_closed(),
                "escape" => video.key("back", window),
                _ => {
                    video.controls_visible = true;
                    video.osd.start();
                }
            }
            return true;
        }
        if key == "escape" {
            if video.track.is_some() {
                video.key("back", window);
            } else {
                video.controls_visible = false;
                video.target = None;
                video.osd_stay_closed();
            }
            return true;
        }
        let area = self.tv_area();
        if let Some(video) = &mut self.video
            && !video.osd_presses(&state).contains(&video.osd.button)
        {
            // Pause looked selected when this key was pressed. The button does not get the selection back now.
            video.osd.button = Press::default();
        }
        match (area, key) {
            (Area::Plugins, "enter") => self.click(window, cx),
            (Area::Plugins, _) if self.has_next(key, window) => self.step(key, window, cx),
            (Area::Lyrics, "up" | "down") if self.tv_scroll_lyrics(key, window) => {}
            (_, "up" | "down") => {
                let areas = self.video.as_ref().map(|video| self.tv_areas(video));
                let areas = areas.unwrap_or_default();
                let at = areas.iter().position(|other| *other == area).unwrap_or(0);
                let next = if key == "up" { at.checked_sub(1) } else { Some(at + 1) };
                if let Some(next) = next.and_then(|next| areas.get(next)) {
                    if let Some(video) = &mut self.video {
                        video.osd.select(*next);
                        video.osd.offer = None;
                    }
                    if *next == Area::Plugins {
                        self.step(key, window, cx);
                    }
                }
            }
            (Area::Buttons, "enter") => self.tv_press_button(self.tv_button_at(), window, cx),
            (Area::Buttons, _) => {
                let at = self.tv_button_at();
                self.tv_select_button(if key == "left" { at.saturating_sub(1) } else { at + 1 });
            }
            (Area::Seek, "left" | "right") => self.seek_by_key(key, key == "left"),
            (Area::Offers, "left" | "right") => self.tv_step_offer(key),
            (Area::Offers, _) => {
                if let Some(offer) = self.video.as_ref().and_then(Video::osd_offer) {
                    self.tv_take_offer(offer, window);
                }
            }
            (_, "enter") => {
                if let Some(video) = &mut self.video {
                    // OK after a move goes there at once.
                    if !video.osd_send() {
                        video.key("space", window);
                    }
                }
            }
            _ => {}
        }
        true
    }

    /// The row with the selection. The one from before can be gone.
    fn tv_area(&self) -> Area {
        let Some(video) = &self.video else { return Area::Buttons };
        let areas = self.tv_areas(video);
        let area = video.osd.area;
        if areas.contains(&area) { area } else { Area::Buttons }
    }

    fn tv_button_at(&self) -> usize {
        let Some(video) = &self.video else { return 0 };
        let presses = video.osd_presses(&video.player.state());
        let find = |wanted: Press| presses.iter().position(|press| *press == wanted);
        // The button can be gone. Nothing may start then with a press that was meant for it.
        find(video.osd.button).or_else(|| find(Press::default())).unwrap_or(0)
    }

    fn tv_select_button(&mut self, at: usize) {
        let Some(video) = &mut self.video else { return };
        if let Some(press) = video.osd_presses(&video.player.state()).get(at) {
            video.osd.select(Area::Buttons);
            video.osd.button = *press;
            // The space between the two halves of the row is an element as well.
            let presses = video.osd_presses(&video.player.state());
            let half = presses.iter().position(|press| !matches!(press, Press::Step(_)));
            let gap = usize::from(half.is_some_and(|half| at >= half));
            video.osd.row.scroll_to_item(at + gap);
        }
    }

    fn tv_press_button(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(video) = &mut self.video else { return };
        let press = video.osd_presses(&video.player.state()).get(at).copied();
        match press {
            Some(Press::Step("space")) if !video.player.state().loaded => {}
            Some(Press::Step(key @ ("previous" | "next" | "backspace" | "i" | "m"))) => {
                // Two presses would leave out a title, and the last two buttons go away.
                video.osd.acted = Some(Instant::now());
                video.key(key, window);
            }
            Some(Press::Step(key)) => video.key(key, window),
            Some(Press::Favorite) => {
                video.osd.acted = Some(Instant::now());
                self.change_favorite_song(cx);
            }
            Some(Press::Open(menu)) => {
                video.osd.parents.clear();
                self.tv_open_list(Kind::Player(menu), cx);
            }
            _ => {}
        }
    }

    fn tv_step_offer(&mut self, key: &str) {
        let Some(video) = &mut self.video else { return };
        let offers = video.offers();
        let at = offers.iter().position(|offer| Some(*offer) == video.osd_offer());
        let at = at.unwrap_or(0);
        let next = if key == "left" { at.saturating_sub(1) } else { at + 1 };
        video.osd.offer = offers.get(next).or(offers.last()).copied();
        video.osd_stay_closed();
    }

    fn tv_take_offer(&mut self, offer: Offer, window: &mut Window) {
        let Some(video) = &mut self.video else { return };
        video.osd.acted = Some(Instant::now());
        video.take_offer(offer, window);
        video.osd_stay_closed();
    }

    /// Shows the position that a key moves, with its preview picture.
    pub(crate) fn tv_show_position(&mut self) {
        let is_free = is_tv() && self.tv.list.is_none();
        let Some(video) = self.video.as_mut().filter(|video| is_free && !video.minimized) else {
            return;
        };
        if video.osd_total(&video.player.state()).is_some() {
            video.controls_visible = true;
            video.osd.select(Area::Seek);
        }
    }

    /// A key was let go.
    pub(crate) fn tv_release(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        // The next press is a new one, however soon it comes.
        self.tv.held = None;
        self.tv_let_go(key, window, cx);
        self.phone_let_go(key, window, cx);
        if let Some(video) = &mut self.video {
            video.release(key);
        }
        if let Some(target) = &mut self.target {
            target.release();
        }
    }

    fn tv_scroll_lyrics(&self, key: &str, window: &Window) -> bool {
        let Some(video) = &self.video else { return false };
        let handle = &video.osd.lyrics;
        let step = u(240.).to_pixels(window.rem_size());
        let y = handle.offset().y + if key == "up" { step } else { -step };
        let y = y.clamp(-handle.max_offset().y, px(0.));
        let has_moved = y != handle.offset().y;
        handle.set_offset(point(px(0.), y));
        has_moved
    }

    /// Opens the list of the audio tracks or of the subtitles, or closes it. The remote has a key for each.
    pub(crate) fn tv_show_tracks(&mut self, is_subtitles: bool, cx: &mut Context<Self>) {
        let menu = if is_subtitles { Menu::Subtitles } else { Menu::Audio };
        let Some(video) = &mut self.video else { return };
        video.touch();
        if self
            .tv
            .list
            .as_ref()
            .is_some_and(|list| list.kind == Kind::Player(menu))
        {
            self.tv.list = None;
            return;
        }
        video.controls_visible = true;
        video.osd.parents.clear();
        let presses = video.osd_presses(&video.player.state());
        let at = presses.iter().position(|press| *press == Press::Open(menu));
        self.tv_select_button(at.unwrap_or(presses.len() - 1));
        self.tv_open_list(Kind::Player(menu), cx);
    }

    /// Goes back to the list that has opened this one, or closes it.
    pub(super) fn tv_leave_player_list(&mut self, menu: Menu, cx: &mut Context<Self>) {
        let parent = self.video.as_mut().and_then(|video| video.osd.parents.pop());
        match parent {
            Some(parent) => self.tv_open_list_on(Kind::Player(parent), menu.line(), cx),
            None => self.tv.list = None,
        }
    }

    /// The name of a list. Behind the three dots of a song is what can be done with it.
    pub(super) fn tv_player_title(&self, menu: Menu) -> String {
        let track = self.video.as_ref().and_then(|video| video.track.as_ref());
        match track.filter(|_| menu == Menu::More) {
            Some(track) => track.name.clone(),
            None => menu.title().into(),
        }
    }

    pub(super) fn tv_player_lines(&self, menu: Menu) -> Vec<Line> {
        let Some(video) = &self.video else { return Vec::new() };
        let Some(now) = video.osd_now() else { return Vec::new() };
        let state = video.player.state();
        let playback = &video.store.get().playback;
        let choices = |menu: Menu| video.choices(menu.kind(), &now, &state).into_iter();
        let line = |entry: Entry| {
            let is_switch = entry.choice.is_switch();
            Line {
                name: entry.name,
                value: entry.value,
                is_checked: entry.is_on && !is_switch,
                ..Line::new("", move |app, _, _| {
                    if let Some(video) = &mut app.video {
                        video.choose(&entry.choice);
                    }
                    if !is_switch {
                        app.tv.list = None;
                    }
                })
            }
        };
        let open = |to: Menu, value: String| Line {
            value: value.into(),
            ..Line::new(to.line(), move |app, _, cx| {
                if let Some(video) = &mut app.video {
                    video.osd.parents.push(menu);
                }
                app.tv_open_list(Kind::Player(to), cx);
            })
        };
        match menu {
            Menu::Audio => {
                let (night, tracks): (Vec<_>, Vec<_>) = choices(menu).partition(|entry| entry.choice.is_switch());
                let mut lines: Vec<_> = tracks.into_iter().map(line).collect();
                let is_apart = !lines.is_empty();
                lines.extend(night.into_iter().map(|night| Line {
                    is_apart,
                    ..line(night)
                }));
                lines.push(open(Menu::AudioDelay, delay_label(state.audio_delay)));
                lines
            }
            Menu::Subtitles => {
                let is_first = |entry: &Entry| matches!(entry.choice, Choice::Subtitle(_));
                let (tracks, second): (Vec<_>, Vec<_>) = choices(menu).partition(is_first);
                let mut lines: Vec<_> = tracks.into_iter().map(line).collect();
                let first = lines.len();
                if let Some(second) = second.into_iter().find(|entry| entry.is_on) {
                    lines.push(open(Menu::SecondSubtitle, second.name.to_string()));
                }
                if video.has_subtitle_size(&now) {
                    lines.push(open(Menu::SubtitleSize, size_label(playback.subtitle_style.size)));
                }
                if first > 1 {
                    lines.push(open(Menu::SubtitleDelay, delay_label(state.subtitle_delay)));
                }
                if let Some(line) = lines.get_mut(first) {
                    line.is_apart = true;
                }
                lines
            }
            Menu::SecondSubtitle => {
                let second = choices(menu).filter(|entry| matches!(entry.choice, Choice::SecondSubtitle(_)));
                second.map(line).collect()
            }
            Menu::SubtitleSize => {
                let now = playback.subtitle_style.size;
                let line = |(size, _): (f64, &str)| Line {
                    is_checked: size == now,
                    ..Line::new(&size_label(size), move |app, _, _| {
                        if let Some(video) = &app.video {
                            video.set_subtitle_size(size);
                        }
                    })
                };
                SUBTITLE_SIZES.map(line).into()
            }
            Menu::SubtitleDelay | Menu::AudioDelay => {
                let is_audio = menu == Menu::AudioDelay;
                let now = if is_audio {
                    state.audio_delay
                } else {
                    state.subtitle_delay
                };
                let line = |delay: i64| Line {
                    is_checked: (now * 1000.).round() as i64 == delay,
                    value: match delay {
                        0 => "",
                        ..0 => t!("Earlier"),
                        _ => t!("Later"),
                    }
                    .into(),
                    ..Line::new(&delay_label(delay as f64 / 1000.), move |app, _, _| {
                        if let Some(video) = &app.video {
                            let seconds = delay as f64 / 1000.;
                            if is_audio {
                                video.player.set_audio_delay(seconds);
                            } else {
                                video.player.set_subtitle_delay(seconds);
                            }
                        }
                    })
                };
                delays(now).into_iter().map(line).collect()
            }
            Menu::Queue => {
                let entry = |entry: Entry| {
                    // The mark of the song that plays stands where the others have their length.
                    let has_mark = video.track.is_some() && matches!(entry.choice, Choice::Queue(_)) && entry.is_on;
                    let value = if has_mark { "".into() } else { entry.value.clone() };
                    Line { value, ..line(entry) }
                };
                let mut lines: Vec<_> = choices(menu).map(entry).collect();
                // The first title comes after shuffle and repeat.
                if let Some(line) = lines.get_mut(if video.listed().can_shuffle { 2 } else { 1 }) {
                    line.is_apart = true;
                }
                lines
            }
            Menu::Chapters | Menu::Version | Menu::Sleep | Menu::Quality | Menu::Speed | Menu::Aspect => {
                choices(menu).map(line).collect()
            }
            Menu::More => {
                let presses = video.osd_presses(&state).into_iter();
                let row = presses.filter_map(|press| match press {
                    Press::Open(menu) => Some(menu.kind()),
                    Press::Step(_) | Press::Favorite => None,
                });
                // The last channel has a button, and a TV has no windows.
                let shown: Vec<_> = row.chain(["backspace", "f"]).collect();
                let mut hidden = video.hidden(&shown, &now, &state);
                let mut links = Vec::new();
                if let Some(track) = &video.track {
                    let streams = now.source.media_streams.iter();
                    let sound = streams
                        .filter(|stream| stream.kind == "Audio")
                        .find(|stream| Some(stream.index) == now.audio_stream_index);
                    hidden = playing::sorted(hidden, sound.and_then(playing::format), state.muted);
                    links = self.tv_track_lines_of(video, track);
                }
                let first = if links.is_empty() {
                    hidden.iter().position(|line| Menu::of(line.key).is_none())
                } else {
                    Some(0)
                };
                let line = |(n, hidden): (usize, Hidden)| {
                    let Hidden { key, icon, name, value } = hidden;
                    let line = match Menu::of(key) {
                        Some(menu) => open(menu, value),
                        None => Line {
                            value: value.into(),
                            ..Line::new(name, move |app, window, _| {
                                if let Some(video) = &mut app.video {
                                    video.key(key, window);
                                }
                            })
                        },
                    };
                    Line {
                        icon: Some(icon),
                        is_apart: Some(n) == first,
                        ..line
                    }
                };
                let mut lines = links;
                lines.extend(hidden.into_iter().enumerate().map(line));
                let first = lines.len();
                let plugins = self.plugins.buttons("player", &now.item).map(|(id, name)| Line {
                    icon: Some(IconName::Puzzle),
                    ..Line::new(name, move |app, _, _| {
                        app.tv.list = None;
                        if let Some(now) = app.video.as_ref().and_then(Video::osd_now) {
                            app.plugins.press_button(id, &now.item);
                        }
                    })
                });
                lines.extend(plugins);
                if let Some(line) = lines.get_mut(first) {
                    line.is_apart = true;
                }
                lines.extend(video.track.as_ref().map(Self::tv_stop_line));
                lines
            }
        }
    }
}

impl Video {
    /// Everything that a frame shows and that can change without a key press.
    fn osd_shown(&self, state: &State) -> u64 {
        let is_open = self.controls_visible;
        let position = self.osd_position(state);
        let total = self.osd_total(state);
        let now = self.osd_now();
        let now = now.as_ref().map(|now| {
            let tracks = (
                now.audio_stream_index,
                now.subtitle_stream_index,
                now.second_subtitle_index,
            );
            (
                now.entry_id,
                &now.source.id,
                tracks,
                now.quality.map(jfc_core::quality::Quality::label),
                now.is_automatic,
            )
        });
        let clock = jiff::Timestamp::now().as_second();
        let left = total.map_or(0, |total| (total - position) as i64);
        let times = is_open.then(|| {
            (
                position as u64,
                total.map(|total| total as u64),
                clock / 60,
                (clock + left) / 60,
            )
        });
        let next = self
            .next
            .as_ref()
            .map(|item| (&item.id, (total.unwrap_or_default() - position).ceil() as i64));
        let sound = (
            state.muted,
            state.audio_delay.to_bits(),
            state.subtitle_delay.to_bits(),
            state.rate.to_bits(),
        );
        let listed = self.listed();
        let others = (listed.has_previous, listed.has_next);
        let picture = (&state.hwdec, state.width > 0, state.chapters.len(), others);
        let preview = self
            .preview
            .as_ref()
            .map(|tile| (&tile.url, tile.x, tile.y, self.osd.has_picture));
        let lyrics = &self.track_info.lyrics.lyrics;
        let line = self.track.as_ref().and_then(|_| sung(lyrics, state.position));
        let messages = (
            self.status(state),
            self.notice.as_ref().map(|(_, text)| text),
            self.skip_label(),
            self.sleep_label(),
        );
        key((
            (is_open, times, now, state.paused, state.loaded),
            (next, messages, self.asking, self.stats.then_some(clock)),
            is_open.then_some((sound, picture, preview, line)),
        ))
    }
}

impl Desktop {
    /// Runs after every key press and all the time in between. It hides the bar, moves the video to where the user
    /// wanted it, and asks for a new frame if it would show something else. Without the bar that is nearly never.
    pub(crate) fn tv_player_tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !is_tv() {
            return;
        }
        let kind = self.tv.list.as_ref().map(|list| list.kind);
        let is_in_front = self.video.as_ref().is_some_and(|video| !video.minimized);
        if kind.is_some_and(|kind| !stays_open(kind, is_in_front)) {
            self.tv.list = None;
        }
        let has_list = kind.is_some_and(|kind| stays_open(kind, is_in_front));
        let entry = self.video.as_ref().and_then(Video::osd_now).map(|now| now.entry_id);
        let is_other = matches!(kind, Some(Kind::Player(_)))
            && self
                .video
                .as_ref()
                .is_some_and(|video| entry.is_some() && video.osd.entry != entry);
        // The next title can have no chapters.
        let is_empty = is_other && self.tv_lines(cx).is_empty();
        let Some(video) = self.video.as_mut().filter(|video| !video.minimized) else {
            return;
        };
        let state = video.player.state();
        video.osd.entry = entry.or(video.osd.entry);
        let has_list = has_list && !video.asking && !is_empty;
        if !has_list {
            self.tv.list = None;
        }
        video.osd.stops &= video.asking;
        if video.next.is_none() {
            video.osd.offer = None;
        }

        let was_closed = |(at, paused): (Instant, bool)| video.active <= at && paused == state.paused;
        let is_closed = video.osd.closed.is_some_and(was_closed);
        let is_used = video.active.elapsed() < VISIBLE || video.target.is_some();
        let is_open =
            video.track.is_some() || (!video.asking && (has_list || (!is_closed && (is_used || state.paused))));
        if is_open && !video.controls_visible {
            video.osd.start();
        }
        if !is_open && video.controls_visible {
            video.osd.hidden = Some(Instant::now());
        }
        video.controls_visible = is_open;
        let is_seeking = is_open && video.osd.area == Area::Seek && !has_list;
        let total = video.osd_total(&state).filter(|_| is_seeking);
        let hover = total.map(|total| (video.osd_position(&state) / total) as f32);
        if video.seek_hover != hover {
            video.seek_hover = hover;
            let client = self.client.as_ref();
            video.preview = client.and_then(|client| video.preview_tile(client, &state, window));
        }
        video.osd.has_picture = video.preview_sheet(window, cx).is_some();

        let height = window.viewport_size().height / window.rem_size() * 32.;
        let is_over_video = is_open && video.track.is_none();
        let [above, below] = COVERED;
        let below = if video.preview.is_some() { ABOVE_PREVIEW } else { below };
        let covered = [above, below].map(|part| if is_over_video { part / height } else { 0. });
        video.cover(covered, window, cx);
        if video.osd.shown != video.osd_shown(&state) {
            cx.notify();
        }
    }

    /// The colors of the player. Over a video they are always bright on dark, also with a bright theme.
    pub(super) fn tv_player_paint(&self) -> Paint {
        let paint = self.tv_paint();
        // A photo can be open while a song plays small.
        let is_song = self
            .video
            .as_ref()
            .is_some_and(|video| video.track.is_some() && !video.minimized);
        if is_song || (paint.paper.l < 0.3 && paint.ink.l > 0.6) {
            return paint;
        }
        let (bright, dark) = (white(), rgb(0x101010).into());
        Paint {
            ink: bright,
            paper: dark,
            fill: bright,
            on_fill: dark,
            ..paint
        }
    }

    /// Everything that lies over the video, and the whole page of a song.
    pub(crate) fn tv_player(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.tv_follow_look(self.tv_player_paint());
        let side = |side: Pixels| side / window.rem_size() * 32.;
        let size = window.viewport_size();
        self.tv.screen = (side(size.width), side(size.height));
        let lines = self.tv_keep_line(cx);
        // What is behind the dots of a song can fail, or say what it has done.
        let is_song = self.video.as_ref().is_some_and(|video| video.track.is_some());
        let message = is_song.then(|| self.tv_notice(COVERED[1] + 20., cx)).flatten();
        let Some(video) = &mut self.video else {
            return div().into_any_element();
        };
        let state = video.player.state();
        video.osd.shown = video.osd_shown(&state);
        let Some(video) = &self.video else {
            return div().into_any_element();
        };
        let paint = self.tv.paint;
        let screen = self.tv.screen;
        let is_open = video.controls_visible;
        let mut parts = Vec::new();
        if video.track.is_some() {
            parts.push(self.tv_song(video, &state, screen));
        } else if is_open {
            // A gradient has two colors only.
            let shade = |angle: f32, from: f32, to: f32| {
                let stops = [(from, 0.), (to, 1.)].map(|(dark, at)| linear_color_stop(black().opacity(dark), at));
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bg(linear_gradient(angle, stops[0], stops[1]))
            };
            parts.push(shade(180., 0.6, 0.).top_0().h(u(216.)).into_any_element());
            parts.push(shade(0., 0.9, 0.55).bottom_0().h(u(281.)).into_any_element());
            parts.push(shade(0., 0.55, 0.).bottom(u(281.)).h(u(237.)).into_any_element());
        }
        #[cfg(target_os = "android")]
        if video.track.is_none() {
            parts.extend(video.subtitles(window));
        }
        if is_open || !state.loaded {
            parts.push(self.tv_player_top(video, &state, screen.0, cx));
        }
        let status = video.status(&state);
        if !status.is_empty() {
            let status = div().text_size(u(32.)).line_height(u(44.)).child(status);
            let place = div().absolute().inset_0().flex().items_center().justify_center();
            parts.push(place.text_color(paint.ink).child(status).into_any_element());
        }
        // The preview picture can lie over them.
        parts.extend(self.tv_offers(video, &state, cx));
        if is_open {
            if video.osd_total(&state).is_some() {
                parts.push(self.tv_seek_bar(video, &state, screen.0, cx));
            }
            parts.push(self.tv_player_buttons(video, &state, screen.0, cx));
            if self.plugins.has_blocks("player") {
                let place = div().absolute().left(u(RIGHT)).bottom(u(COVERED[1] + 20.));
                parts.push(place.child(self.plugins.slot("player", None, cx)).into_any_element());
            }
        }
        if let Some((_, text)) = &video.notice {
            let bottom = if is_open { COVERED[1] + 20. } else { 54. };
            parts.push(self.tv_toast(text, bottom));
        } else {
            parts.extend(message);
        }
        if video.stats {
            parts.push(self.tv_stats(video, &state, screen.1));
        }
        if self.tv.list.is_some() {
            parts.push(self.tv_list(lines, cx));
        }
        if video.asking {
            parts.push(self.tv_question(video, cx));
        }
        let page = self.styles.look(StyleRefinement::default(), "backgroundContainer");
        div()
            .absolute()
            .inset_0()
            .text_color(paint.ink)
            .when_some(page.text.font_family, |d, font| d.font_family(font))
            .children(parts)
            .into_any_element()
    }

    /// The name of the title and where it is, and the time.
    fn tv_player_top(&self, video: &Video, state: &State, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let is_song = video.track.is_some();
        let words = if is_song { Default::default() } else { video.osd_words() };
        let [time, end] = video.osd_clock(state);
        let key = key((&words, &time, &end));
        self.tv_part(("player-top", 0), key, (width, 160.), cx, move || {
            move |app, _, _| {
                const TITLE: &str = "skinHeader osdHeader > headerTop > headerLeft > <h3 pageTitle";
                const CLOCK: &str = "skinHeader osdHeader > headerTop > headerRight > headerClock";
                let paint = &app.tv.paint;
                let line = |size: f32, height: f32| div().text_size(u(size)).line_height(u(height)).truncate();
                let [title, detail] = &words;
                let title = line(40., 54.).font_weight(FontWeight::SEMIBOLD).child(title.clone());
                let title = readable(app.styles.look(title, TITLE), paint);
                let clock = line(32., 44.).font_weight(FontWeight::MEDIUM).child(time.clone());
                let clock = readable(app.styles.look(clock, CLOCK), paint);
                let small = |text: &String| line(26., 36.).text_color(paint.dim(0.72)).child(text.clone());
                div()
                    .size_full()
                    .px(u(RIGHT))
                    .pt(u(54.))
                    .flex()
                    .gap(u(96.))
                    .child(div().flex_1().min_w_0().child(title).child(small(detail).mt(u(4.))))
                    .child(div().flex_none().text_right().child(clock).child(small(&end).mt(u(6.))))
                    .into_any_element()
            }
        })
    }

    fn tv_seek_bar(&self, video: &Video, state: &State, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let total = video.osd_total(state).unwrap_or(1.);
        let position = video.osd_position(state).clamp(0., total).floor();
        let is_selected = video.osd.area == Area::Seek && self.tv.list.is_none();
        let is_live = video.osd_is_live();
        let chapters = video.chapters();
        // A chapter can start within a second, and the video does not always stop exactly there.
        let name = chapter_name(&chapters, video.osd_position(state) + 0.05);
        let name = name.filter(|_| chapters.len() > 1 && video.track.is_none());
        let name = name.map(SharedString::from);
        let marks = chapters.iter().map(|(start, _)| *start);
        let marks = marks.filter(|start| *start > 0. && *start < total);
        let marks: Vec<_> = marks.filter(|_| chapters.len() > 1).collect();
        let preview = video.preview.as_ref().filter(|_| is_selected);
        let height = preview.map(|tile| PREVIEW * tile.height as f32 / tile.width.max(1) as f32);
        let height = height.map(|height| height.min(SEEK - 160.));
        let shown = preview.map(|tile| (&tile.url, tile.x, tile.y, video.osd.has_picture));
        let key = key((
            (
                position as u64,
                total.to_bits(),
                is_selected,
                shown,
                width.to_bits(),
                is_live,
            ),
            &name,
            marks.iter().map(|mark| mark.to_bits()).collect::<Vec<_>>(),
        ));
        let bar = self.tv_part(("player-seek", 0), key, (width, SEEK), cx, move || {
            move |app, window, cx| {
                let paint = app.tv.paint;
                let long = width - 2. * RIGHT;
                let at = |time: f64| (time / total) as f32 * long;
                let line = |color: Hsla, end: f32| {
                    let line = div().absolute().left_0().bottom(u(52.)).w(u(end)).h(u(12.));
                    line.rounded(u(6.)).bg(color)
                };
                let marks = marks.iter().map(|mark| {
                    let mark = div().absolute().left(u(at(*mark))).w(u(4.));
                    mark.bottom(u(52.)).h(u(12.)).bg(rgb(0x101010))
                });
                let small = |text: String| {
                    let line = div().absolute().bottom_0().text_size(u(26.)).line_height(u(36.));
                    line.text_color(paint.dim(0.72)).child(text)
                };
                let left = if is_live {
                    small(t!("Live").into())
                } else {
                    small(t!("%{time} left", time = timestamp(total.floor() - position)))
                };
                // The selected one is larger, because there may be neither a picture nor a chapter above it.
                let side = if is_selected { 48. } else { 36. };
                let knob = div()
                    .absolute()
                    .left(u(at(position) - side / 2.))
                    .bottom(u(58. - side / 2.));
                let knob = knob.size(u(side)).rounded(u(side / 2.)).bg(white());
                let knob = knob.when(is_selected, |d| d.border(u(8.)).border_color(paint.accent));
                let picture = height.map(|height| {
                    let picture = app.video.as_ref();
                    let width = u(PREVIEW).to_pixels(window.rem_size());
                    let picture = picture.and_then(|video| video.preview_picture(width, window, cx));
                    let frame = div().w(u(PREVIEW)).h(u(height)).rounded(u(12.)).overflow_hidden();
                    // The picture follows a moment later.
                    let frame = frame.bg(black()).children(picture);
                    let ring = div().absolute().top(u(-4.)).left(u(-4.)).right(u(-4.)).bottom(u(-4.));
                    let ring = ring.rounded(u(16.)).border(u(4.)).border_color(white());
                    div().relative().child(frame).child(ring)
                });
                // The whole name of the chapter. The time is below the bar already.
                let style = window.text_style();
                let name = name.clone().map(|name| {
                    let rem = window.rem_size();
                    let line = text_line(&name, &style, u(26.).to_pixels(rem), None, window);
                    let wide = (line.width / u(1.).to_pixels(rem) + 56.).min(long);
                    let (ground, ink) = if is_selected {
                        (paint.fill, paint.on_fill)
                    } else {
                        (rgba(0x090b10ee).into(), white())
                    };
                    let text = div().w(u(wide)).py(u(4.)).whitespace_nowrap().text_center();
                    let text = text.text_size(u(26.)).line_height(u(38.)).rounded(u(12.));
                    (text.bg(ground).text_color(ink).child(name), wide)
                });
                // Both stand above the position, as far as the screen lets them.
                let above = |wide: f32, bottom: f32| {
                    let left = (at(position) - wide / 2.).clamp(0., (long - wide).max(0.));
                    div().absolute().left(u(left)).bottom(u(bottom)).w(u(wide))
                };
                let bottom = if name.is_some() { 144. } else { 86. };
                let picture = picture.map(|picture| above(PREVIEW, bottom).child(picture));
                let name = name.map(|(name, wide)| above(wide, 86.).child(name));
                let area = div().absolute().left(u(RIGHT)).bottom_0().w(u(long)).h_full();
                let area = area
                    .child(line(paint.dim(0.3), long))
                    .child(line(paint.accent, at(position)))
                    .children(marks)
                    .child(knob)
                    .child(small(format!("{} / {}", timestamp(position), timestamp(total))).left_0())
                    .child(left.right_0())
                    .children(picture)
                    .children(name);
                div().relative().size_full().child(area).into_any_element()
            }
        });
        // Only the line takes a click. Above it is the space for the preview.
        let line = div().absolute().left(u(RIGHT)).right(u(RIGHT)).bottom(u(34.)).h(u(48.));
        let line = line.on_mouse_down(
            MouseButton::Left,
            cx.listener(move |app, event: &MouseDownEvent, window, _| {
                let x = event.position.x / window.rem_size() * 32.;
                if let Some(video) = &mut app.video {
                    video.touch();
                    video.seek(total * f64::from(((x - RIGHT) / (width - 2. * RIGHT)).clamp(0., 1.)));
                }
            }),
        );
        let place = div().absolute().left_0().right_0().bottom(u(TIMES));
        place.child(bar).child(line).into_any_element()
    }

    fn tv_player_buttons(&self, video: &Video, state: &State, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let now = video.osd_now();
        let presses = video.osd_presses(state);
        let is_book = video.track.as_ref().is_some_and(playing::is_book);
        let has = |key: &'static str| presses.contains(&Press::Step(key));
        // A book in one file has only its chapters to go to.
        let is_alone = is_book && !has("previous") && !has("next");
        let is_favorite = video.is_favorite_song() == Some(true);
        let piece = |press: Press| {
            let playback = &video.store.get().playback;
            let (icon, name) = match press {
                Press::Step(key @ ("left" | "right")) => {
                    let mut jump = Piece::new(Some((step_icon(key, false), 48.)), String::new());
                    let is_back = key == "left";
                    jump.seconds = Some(if is_back {
                        playback.seek_back
                    } else {
                        playback.seek_forward
                    });
                    return jump;
                }
                Press::Step("pagedown") if is_alone => (IconName::SkipBack, String::new()),
                Press::Step("pageup") if is_alone => (IconName::SkipForward, String::new()),
                Press::Step("backspace") => (IconName::Undo2, String::new()),
                Press::Step("i") if video.track.is_some() => (IconName::Info, String::new()),
                Press::Step("i") => (IconName::ChartColumn, String::new()),
                Press::Step("m") => (IconName::VolumeX, String::new()),
                Press::Step(key) => (step_icon(key, state.paused), String::new()),
                Press::Favorite => (IconName::Heart, String::new()),
                Press::Open(Menu::Sleep) if is_book => {
                    let name = match (video.sleep_minutes(), video.sleep_label()) {
                        (Some(left), _) => t!("%{minutes} min", minutes = left),
                        (None, Some(_)) => t!("When this ends").into(),
                        (None, None) => Menu::Sleep.title().into(),
                    };
                    (Menu::Sleep.icon(), name)
                }
                Press::Open(Menu::Sleep) => (Menu::Sleep.icon(), String::new()),
                Press::Open(Menu::More) => (IconName::Ellipsis, String::new()),
                Press::Open(Menu::Version) => {
                    let name = now.as_ref().map(|now| format_label(&now.source));
                    (Menu::Version.icon(), name.unwrap_or_default())
                }
                Press::Open(menu @ (Menu::Audio | Menu::Subtitles | Menu::Speed)) => {
                    let name = now.as_ref().map(|now| video.menu_value(menu.kind(), now, state));
                    let name = name.filter(|name| !name.is_empty());
                    (menu.icon(), name.unwrap_or_else(|| menu.title().into()))
                }
                Press::Open(menu) => (menu.icon(), menu.title().into()),
            };
            let mut piece = Piece::new(Some((icon, 32.)), name);
            piece.is_on = match press {
                Press::Step("i") => video.stats,
                Press::Open(Menu::Sleep) => !is_book && video.sleep_label().is_some(),
                _ => false,
            };
            piece.is_full = press == Press::Favorite && is_favorite;
            piece
        };
        let pieces: Vec<_> = presses.iter().map(|press| (*press, piece(*press))).collect();
        let title_of = |press: Press| match press {
            Press::Step("backspace") => (
                t!("Last channel").into(),
                video.last_channel().map(|channel| channel.name.clone()),
            ),
            Press::Step("i") => (t!("Statistics").into(), None),
            Press::Step("m") => (t!("The sound is off").into(), None),
            Press::Step(key) => (step_label(key, state.paused, &video.store.get().playback), None),
            Press::Favorite if is_favorite => (t!("Remove from favorites").into(), None),
            Press::Favorite => (t!("Add to favorites").into(), None),
            Press::Open(Menu::Version) => (t!("Version").into(), now.as_ref().map(|now| format_label(&now.source))),
            Press::Open(menu) => {
                let value = now.as_ref().map(|now| video.menu_value(menu.kind(), now, state));
                (menu.title().to_owned(), value.filter(|value| !value.is_empty()))
            }
        };
        let selected = (video.osd.area == Area::Buttons || !self.tv_areas(video).contains(&video.osd.area))
            .then(|| self.tv_button_at());
        // Everybody knows these, and a button with a name says it itself.
        let is_clear =
            |press: &Press| matches!(press, Press::Step("space" | "left" | "right") | Press::Open(Menu::More));
        let title = selected.and_then(|at| presses.get(at)).filter(|press| !is_clear(press));
        let title: Option<(String, Option<String>)> = title.map(|press| title_of(*press));
        let shown = pieces.iter().map(|(_, piece)| {
            let icon = piece.icon.as_ref().map(|(icon, _)| icon.path());
            let looks = (piece.is_on, piece.is_full);
            (icon, &piece.name, piece.seconds.map(f64::to_bits), looks)
        });
        let key = key((shown.collect::<Vec<_>>(), selected, &title, width.to_bits()));
        let size = (width - 2. * (RIGHT - SHADOW), BUTTON + 2. * SHADOW);
        let row = self.tv_part(("player-buttons", 0), key, size, cx, move || {
            move |app, window, cx| {
                const LOOK: &str = "#videoOsdPage page libraryPage > videoOsdBottom videoOsdBottom-maincontrols > osdControls > buttons focuscontainer-x > <button paper-icon-button-light autoSize";
                let mut style = window.text_style();
                style.font_weight = FontWeight::MEDIUM;
                let rem = window.rem_size();
                let mut pieces = pieces.clone();
                let mut is_cut = false;
                let gap = fit_names(&mut pieces, width - 2. * RIGHT, |name| {
                    let line = text_line(&name.to_owned().into(), &style, u(26.).to_pixels(rem), None, window);
                    line.width / u(1.).to_pixels(rem)
                });
                if let Some((_, piece)) = selected.and_then(|at| pieces.get(at)) {
                    let name = SharedString::from(piece.name.clone());
                    let line = text_line(&name, &style, u(26.).to_pixels(rem), None, window);
                    is_cut = line.width > u(480.).to_pixels(rem);
                }
                let mut row = Vec::new();
                for (n, (press, piece)) in pieces.iter().enumerate() {
                    let press = *press;
                    if !matches!(press, Press::Step(_)) && row.len() == n {
                        row.push(div().flex_1());
                    }
                    let mut line = app.tv_button(piece, selected == Some(n), BUTTON, LOOK);
                    // Nothing behind the bar may be read back, the video would lose its HDR.
                    line.style().backdrop_filter = None;
                    row.push(line.on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |app, _, window, cx| {
                            // The row can have got another button since it was drawn.
                            let video = app.video.as_ref();
                            let presses = video.map(|video| video.osd_presses(&video.player.state()));
                            if let Some(n) = presses.and_then(|all| all.iter().position(|other| *other == press)) {
                                app.tv_select_button(n);
                                app.tv_press_button(n, window, cx);
                                cx.notify();
                            }
                        }),
                    ));
                }
                // What an icon means, or what is chosen there.
                let title = title.clone().zip(selected).and_then(|((title, value), at)| {
                    let has_name = !is_cut && pieces.get(at).is_some_and(|(_, piece)| !piece.name.is_empty());
                    (!has_name).then(|| match value {
                        Some(value) => format!("{title}: {value}"),
                        None => title,
                    })
                });
                let title = title.map(|title| {
                    let line = div().absolute().top_0().left_0().right_0().flex().justify_center();
                    let line = line.text_size(u(26.)).line_height(u(36.)).text_color(app.tv.paint.ink);
                    // The times are at both sides.
                    let wide = (width - 2. * RIGHT - 640.).max(200.);
                    line.child(div().max_w(u(wide)).truncate().child(title))
                });
                let handle = app.video.as_ref().map(|video| video.osd.row.clone());
                let buttons = div()
                    .id("player-buttons")
                    .size_full()
                    .p(u(SHADOW))
                    .overflow_x_scroll()
                    .track_scroll(&handle.unwrap_or_default())
                    .flex()
                    .gap(u(gap))
                    .children(row);
                div().relative().size_full().child(buttons).children(title).into_any_element()
            }
        });
        let place = div().absolute().left(u(RIGHT - SHADOW)).bottom(u(36. - SHADOW));
        place.child(row).into_any_element()
    }

    /// The button that skips, and the next episode.
    fn tv_offers(&self, video: &Video, state: &State, cx: &mut Context<Self>) -> Option<AnyElement> {
        const SKIP: &str = "skip-button-container > <button skip-button emby-button";
        const CARD: &str = "upNextContainer";
        const PLAY: &str =
            "upNextContainer > upNextDialog-buttons > <button btnStartNow raised raised-mini emby-button";
        const HIDE: &str = "upNextContainer > upNextDialog-buttons > <button btnHide raised raised-mini emby-button";
        if video.asking || video.offers().is_empty() {
            return None;
        }
        let paint = &self.tv.paint;
        let selected = video.osd_offer().filter(|_| self.tv.list.is_none());
        let button = |offer: Offer, name: String, look: &'static str| {
            let piece = Piece::new(None, name);
            let mut line = self.tv_button(&piece, selected == Some(offer), BUTTON, look);
            line.style().backdrop_filter = None;
            line.on_mouse_down(
                MouseButton::Left,
                cx.listener(move |app, _, window, _| app.tv_take_offer(offer, window)),
            )
        };
        let skip = video.skip_label().map(|label| button(Offer::Skip, label, SKIP));
        let next = video.next.as_ref().map(|next| {
            let left = (state.duration.unwrap_or_default() - state.position).max(0.).ceil();
            let card = div().w(u(640.)).p(u(32.)).rounded(u(16.)).flex().flex_col();
            let card = self.styles.look(card.bg(paint.panel()), CARD);
            let small = div().text_size(u(26.)).line_height(u(36.)).text_color(paint.dim(0.72));
            let title = div()
                .text_size(u(34.))
                .line_height(u(46.))
                .font_weight(FontWeight::SEMIBOLD);
            let buttons = div().mt(u(24.)).flex().gap(u(16.));
            let buttons = buttons
                .child(button(Offer::PlayNext, t!("Play now").into(), PLAY))
                .child(button(Offer::Hide, t!("Hide").into(), HIDE));
            over(card, paint)
                .rounded(u(16.))
                .bg(paint.panel().opacity(0.96))
                .child(small.child(t!("Next episode in %{seconds} s", seconds = left)))
                .child(title.mt(u(4.)).truncate().child(episode_title(next)))
                .child(buttons)
        });
        let bottom = if video.controls_visible { COVERED[1] } else { 96. };
        Some(
            div()
                .absolute()
                .right(u(RIGHT))
                .bottom(u(bottom))
                .flex()
                .items_end()
                .gap(u(28.))
                .children(skip)
                .children(next)
                .into_any_element(),
        )
    }

    fn tv_question(&self, video: &Video, cx: &mut Context<Self>) -> AnyElement {
        const LOOK: &str = "dialogContainer > focuscontainer dialog > formDialogFooter > <button raised formDialogFooterItem emby-button";
        let paint = &self.tv.paint;
        let button = |key: &'static str, icon: IconName, name: &str, is_selected: bool| {
            let piece = Piece::new(Some((icon, 32.)), name.into());
            let mut line = self.tv_button(&piece, is_selected, 76., LOOK);
            line.style().backdrop_filter = None;
            line.on_mouse_down(
                MouseButton::Left,
                cx.listener(move |app, _, window, _| {
                    if let Some(video) = &mut app.video {
                        video.key(key, window);
                    }
                }),
            )
        };
        let panel = div().w(u(760.)).p(u(56.)).flex().flex_col().items_center();
        let panel = over(
            self.styles.look(panel, "dialogContainer > focuscontainer dialog"),
            paint,
        );
        let title = div()
            .text_size(u(48.))
            .line_height(u(64.))
            .font_weight(FontWeight::BOLD);
        let words = video.osd_words();
        let name = words
            .into_iter()
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join(", ");
        let name = div()
            .mt(u(12.))
            .max_w_full()
            .text_size(u(28.))
            .line_height(u(38.))
            .text_center()
            .line_clamp(2)
            .text_ellipsis()
            .text_color(paint.dim(0.72))
            .child(name);
        let buttons = div().mt(u(40.)).flex().gap(u(20.));
        let buttons = buttons
            .child(button("space", IconName::Play, t!("Continue"), !video.osd.stops))
            .child(button("stop", IconName::Close, t!("Stop"), video.osd.stops));
        div()
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x000000a6))
            .child(
                panel
                    .rounded(u(16.))
                    .bg(paint.panel())
                    .child(title.child(t!("Still watching?")))
                    .child(name)
                    .child(buttons),
            )
            .into_any_element()
    }

    fn tv_stats(&self, video: &Video, state: &State, height: f32) -> AnyElement {
        let paint = &self.tv.paint;
        let lines = video.stats_lines(state);
        // A remote cannot scroll here, so the lines are as high as the space allows.
        let space = height - COVERED[0] - TIMES - 120.;
        let line = (space / (lines.len() as f32 + 2.)).min(36.);
        let lines = lines.into_iter().map(|(label, value)| {
            let row = div().flex().gap(u(line * 0.5));
            if value.is_empty() {
                return row
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(paint.accent)
                    .child(label);
            }
            let label = div()
                .w(u(line * 6.5))
                .flex_none()
                .text_color(paint.dim(0.62))
                .child(label);
            row.child(label).child(div().flex_1().min_w_0().truncate().child(value))
        });
        div()
            .absolute()
            .left(u(RIGHT))
            .top(u(COVERED[0]))
            .w(u(line * 40.))
            .p(u(line * 0.8))
            .rounded(u(16.))
            .bg(paint.panel().opacity(0.9))
            .text_size(u(line * 0.7))
            .line_height(u(line))
            .children(lines)
            .into_any_element()
    }

    /// The page of a song: its cover, its names and the lyrics.
    fn tv_song(&self, video: &Video, state: &State, (width, height): (f32, f32)) -> AnyElement {
        const LINE: f32 = 62.;
        let paint = &self.tv.paint;
        let Some(track) = &video.track else {
            return div().into_any_element();
        };
        let page = div().absolute().inset_0().bg(paint.paper);
        let page = self.styles.look(page, "backgroundContainer");
        let (top, bottom) = (COVERED[0], COVERED[1] + 60.);
        let area = (height - top - bottom).max(160.);
        let size = area.min(720.).min(width * 0.36);
        let cover = div()
            .flex_none()
            .size(u(size))
            .rounded(u(16.))
            .overflow_hidden()
            .bg(paint.dim(0.1));
        let cover = cover.flex().items_center().justify_center();
        let cover = match &video.track_info.cover {
            Some(picture) => {
                let picture = img(picture.clone()).size_full().rounded(u(16.));
                cover.child(picture.object_fit(ObjectFit::Cover))
            }
            None => cover.child(Icon::new(IconName::Music).size(u(120.))),
        };
        let text = |size: f32, height: f32| div().text_size(u(size)).line_height(u(height)).truncate();
        // A chapter can start within a second, and the sound does not always stop exactly there.
        let position = video.osd_position(state) + 0.05;
        let (name, details) = playing::names(track, &video.chapters(), position);
        let details: Vec<_> = details
            .into_iter()
            .map(|detail| text(32., 46.).text_color(paint.dim(0.72)).child(detail))
            .collect();
        let space = area - 76. - 46. * details.len() as f32 - 36.;
        let title = if playing::is_book(track) {
            // The name of a chapter can be a whole sentence.
            let title = div().text_size(u(56.)).line_height(u(76.));
            title.line_clamp(2).text_ellipsis()
        } else {
            text(56., 76.)
        };
        let names = div()
            .flex_none()
            .child(title.font_weight(FontWeight::BOLD).child(name))
            .children(details);
        let lines = &video.track_info.lyrics.lyrics;
        let line = |line: &LyricLine| {
            div()
                .py(u(8.))
                .text_size(u(36.))
                .line_height(u(LINE - 16.))
                .child(line.text.clone())
        };
        let lyrics = if is_timed(lines) {
            let now = sung(lines, state.position);
            let first = now.unwrap_or(0).saturating_sub(1);
            let count = (space / LINE) as usize;
            let lines = lines.iter().enumerate().skip(first).take(count);
            let lines = lines.map(|(n, text)| {
                let is_now = Some(n) == now;
                line(text)
                    .text_color(paint.dim(if is_now { 1. } else { 0.45 }))
                    .when(is_now, |d| d.font_weight(FontWeight::SEMIBOLD))
            });
            div().children(lines).into_any_element()
        } else {
            let is_selected = video.osd.area == Area::Lyrics && self.tv.list.is_none();
            div()
                .id("player-lyrics")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&video.osd.lyrics)
                .pl(u(28.))
                .border_l(u(4.))
                .border_color(if is_selected { paint.fill } else { transparent_black() })
                .text_color(paint.dim(if is_selected { 1. } else { 0.72 }))
                .children(lines.iter().map(line))
                .into_any_element()
        };
        let has_lyrics = !lines.is_empty();
        let words = div()
            .flex_1()
            .min_w_0()
            .h(u(area))
            .flex()
            .flex_col()
            .gap(u(36.))
            .when(!has_lyrics, |d| d.justify_center())
            .child(names)
            .when(has_lyrics, |d| {
                d.child(div().flex_1().min_h_0().overflow_hidden().child(lyrics))
            });
        let row = div().absolute().left(u(RIGHT)).right(u(RIGHT)).top(u(top)).h(u(area));
        let row = row.flex().items_center().gap(u(96.));
        page.child(row.child(cover).child(words)).into_any_element()
    }
}

/// Whether an open list belongs to what is on the screen. A song has a way to the playlists, and a new one needs a name.
fn stays_open(kind: Kind, is_player: bool) -> bool {
    match kind {
        Kind::AddTo(_) | Kind::Name(_) => true,
        Kind::Player(_) => is_player,
        _ => !is_player,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_way_to_a_playlist_stays_open_with_and_without_the_player() {
        use super::{Kind, Menu, stays_open};
        for is_player in [false, true] {
            assert!(stays_open(Kind::AddTo("playlist"), is_player));
            assert!(stays_open(Kind::Name("playlist"), is_player));
            assert_eq!(stays_open(Kind::Player(Menu::More), is_player), is_player);
            assert_eq!(stays_open(Kind::Card, is_player), !is_player);
        }
    }

    use super::{BOOK, BUTTON, LyricLine, Menu, Piece, Press, ROW, SONG, delay_label, delays, fit_names, sung};
    use crate::player::{MENUS, steps};

    #[test]
    fn a_tv_has_every_menu_of_the_desktop() {
        assert_eq!(ROW.map(Menu::kind), ["Version", "Audio", "Subtitle", "Chapters"]);
        for menu in MENUS {
            assert_eq!(Menu::of(menu).map(Menu::kind), Some(menu));
        }
    }

    #[test]
    fn every_button_stays_when_the_row_is_full() {
        let steps = steps(true, true, true).into_iter().map(Press::Step);
        let presses = steps.chain(ROW.map(Press::Open)).chain([Press::Open(Menu::More)]);
        let pieces = presses.map(|press| {
            let has_name = ROW.iter().any(|menu| Press::Open(*menu) == press);
            let name = if has_name { "Name" } else { "" };
            let icon = gpui_kit::assets::IconName::Play;
            (press, Piece::new(Some((icon, 32.)), name.into()))
        });
        let pieces: Vec<_> = pieces.collect();
        let names = |width: f32| {
            let mut pieces = pieces.clone();
            let gap = fit_names(&mut pieces, width, |_| 100.);
            assert_eq!(pieces.len(), 12);
            let names = pieces.iter().filter(|(_, piece)| !piece.name.is_empty()).count();
            (names, gap)
        };
        let round = BUTTON + 16.;
        let all = 8. * round + 4. * 222.;
        assert_eq!((names(all), names(all - 1.)), ((4, 16.), (3, 16.)));
        assert_eq!((names(12. * round), names(11. * round)), ((0, 16.), (0, 8.)));
    }

    #[test]
    fn a_song_and_an_audiobook_keep_their_buttons_on_a_small_screen() {
        for menus in [&SONG[..], &BOOK] {
            let presses = steps(false, true, false).into_iter().map(Press::Step);
            let presses = presses.chain(menus.iter().map(|menu| Press::Open(*menu)));
            let piece = |press: Press| {
                let name = if matches!(press, Press::Open(_)) { "Name" } else { "" };
                (press, Piece::new(None, name.into()))
            };
            let mut pieces: Vec<_> = presses.map(piece).collect();
            let count = pieces.len() as f32;
            assert_eq!(fit_names(&mut pieces, count * (BUTTON + 16.), |_| 100.), 16.);
            assert!(pieces.iter().all(|(_, piece)| piece.name.is_empty()));
        }
    }

    #[test]
    fn the_delay_that_is_on_can_be_chosen() {
        let labels = [0., -0.0001, 0.05, -1.5, 12.].map(delay_label);
        assert_eq!(labels, ["0.0 s", "0.0 s", "0.05 s", "-1.5 s", "12.0 s"]);
        let all = delays(0.);
        assert!(all.is_sorted() && all.contains(&50) && all.contains(&-50));
        assert_eq!((all[0], all[all.len() / 2]), (-60_000, 0));
        assert_eq!(delays(0.33).len(), all.len() + 1);
        assert!(delays(-90.).starts_with(&[-90_000, -60_000]));
    }

    #[test]
    fn the_line_that_is_sung() {
        let line = |start: Option<i64>| LyricLine {
            text: String::new(),
            start: start.map(|seconds| seconds * 10_000_000),
        };
        let lines = [line(Some(5)), line(None), line(Some(9))];
        assert_eq!(sung(&lines, 4.9), None);
        assert_eq!(sung(&lines, 5.), Some(0));
        assert_eq!(sung(&lines, 60.), Some(2));
        assert_eq!(sung(&[line(None)], 60.), None);
    }
}
