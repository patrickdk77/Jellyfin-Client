//! The player: the bar over the video with its lists, what the video offers by itself, and the page of a song.
use super::{
    card::{episode_number, text_line},
    list::Line,
    title::{Piece, track_lines, track_name},
    *,
};
use crate::{
    browse::end_time_as,
    player::{Choice, SUBTITLE_SIZES, Video, chapter_near, step_icon, step_label, steps, timestamp},
};
use jfc_core::{
    api::LyricLine,
    mpv::State,
    quality::format_label,
    session::{NO_SUBTITLE, NowPlaying, PlaybackSession},
};

/// How long the app waits for the next press of a key before it moves the video, while the key is down and after it.
const WAIT: [Duration; 2] = [Duration::from_millis(600), Duration::from_millis(250)];
/// The video does not have to be exactly where the user wanted it to be.
const CLOSE: f64 = 3.;
const LOST: Duration = Duration::from_secs(10);
/// A press that comes so soon after a change belongs to what was there before.
const QUICK: Duration = Duration::from_millis(700);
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
    Open(Menu),
}

impl Default for Press {
    fn default() -> Self {
        Self::Step("space")
    }
}

/// What people use all the time has a button of its own over a video. The rest is behind the three dots.
const ROW: [Menu; 4] = [Menu::Version, Menu::Audio, Menu::Subtitles, Menu::Chapters];
const DOTS: [Menu; 9] = [
    Menu::Quality,
    Menu::Speed,
    Menu::Queue,
    Menu::Aspect,
    Menu::Sleep,
    Menu::Version,
    Menu::Audio,
    Menu::Subtitles,
    Menu::Chapters,
];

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

/// What appears without a key press.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Offer {
    Skip,
    PlayNext,
    Hide,
}

/// Where the user wants to go in the video.
struct Target {
    entry: u64,
    position: f64,
    pressed: Instant,
    is_down: bool,
    sent: Option<Instant>,
}

/// The controls over a video or a song.
#[derive(Default)]
pub(crate) struct Osd {
    /// What is opened or played.
    pub(crate) item: Option<Item>,
    /// How much of the screen the controls cover at the top and at the bottom.
    pub(crate) covered: [f32; 2],
    area: Area,
    button: Press,
    offer: Option<Offer>,
    /// The lists that the open one goes back to.
    parents: Vec<Menu>,
    /// Whether "Stop" is selected in the question if somebody is still watching.
    stops: bool,
    target: Option<Target>,
    /// When the user closed the bar, and whether the video was paused then.
    closed: Option<(Instant, bool)>,
    /// When the bar went away by itself.
    hidden: Option<Instant>,
    /// The last press that changed what OK does.
    acted: Option<Instant>,
    /// Since when the next episode is offered.
    offered: Option<Instant>,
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

    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Audio => "Audio",
            Self::AudioDelay => "Audio delay",
            Self::Subtitles => "Subtitles",
            Self::SecondSubtitle => "Second subtitle",
            Self::SubtitleSize => "Subtitle size",
            Self::SubtitleDelay => "Subtitle delay",
            Self::Chapters => "Chapters",
            Self::Quality => "Quality",
            Self::Version => "Version",
            Self::Speed => "Playback speed",
            Self::Queue => "Play queue",
            Self::Aspect => "Aspect ratio",
            Self::Sleep => "Sleep timer",
            Self::More => "More",
        }
    }

    /// The name of the line that opens it.
    fn line(self) -> &'static str {
        match self {
            Self::SubtitleSize => "Size",
            Self::SubtitleDelay | Self::AudioDelay => "Delay",
            menu => menu.title(),
        }
    }

    fn icon(self) -> IconName {
        match self {
            Self::Audio | Self::AudioDelay => IconName::AudioLines,
            Self::Subtitles | Self::SecondSubtitle | Self::SubtitleSize | Self::SubtitleDelay => IconName::Captions,
            Self::Chapters => IconName::BookOpen,
            Self::Quality => IconName::SlidersHorizontal,
            Self::Version => IconName::Layers,
            Self::Speed => IconName::Gauge,
            Self::Queue => IconName::ListVideo,
            Self::Aspect => IconName::Proportions,
            Self::Sleep => IconName::Moon,
            Self::More => IconName::Ellipsis,
        }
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
    for menu in [Menu::Chapters, Menu::Version, Menu::Subtitles, Menu::Audio] {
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

/// How far one press moves the position: farther the longer the key is held, and not as far in a short video.
fn step(own: f64, total: f64, repeats: usize) -> f64 {
    own.min(total / 10.) * (1. + repeats as f64 / 20.)
}

/// The position after a press. The end is not in reach, because the video would be over.
fn moved(from: f64, by: f64, total: f64) -> f64 {
    let end = total - (total * 0.01).clamp(0.5, 5.);
    (from + by).clamp(0., end.max(from))
}

/// The name of the chapter as the video has it.
fn chapter_name(chapters: &[(f64, String)], position: f64) -> Option<String> {
    let (_, name) = chapters.iter().rfind(|(start, _)| *start <= position)?;
    Some(name.replace('\n', " "))
}

/// "Chapter 7, The Second Lamp", or only the name if it has the number already.
fn chapter_label(chapters: &[(f64, String)], position: f64) -> Option<String> {
    let at = chapters.iter().rposition(|(start, _)| *start <= position)?;
    let name = chapters[at].1.replace('\n', " ");
    let number = (at + 1).to_string();
    let mut words = name.split(|letter: char| !letter.is_alphanumeric());
    let has_number = words.any(|word| word == number);
    Some(if has_number {
        name
    } else {
        format!("Chapter {number}, {name}")
    })
}

/// "0.0 s", "-0.15 s"
fn delay_label(seconds: f64) -> String {
    // Without the sum a tiny negative number gives "-0.0".
    let label = format!("{:.2}", (seconds * 100.).round() / 100. + 0.);
    let label = label.strip_suffix('0').unwrap_or(&label);
    format!("{label} s")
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

    /// The position on the seek bar. The video itself follows a little later.
    fn osd_position(&self, state: &State) -> f64 {
        self.osd
            .target
            .as_ref()
            .map_or(state.position, |target| target.position)
    }

    /// Keeps the bar away after a press that was not meant for it. The next one opens it again.
    fn osd_stay_closed(&mut self) {
        if !self.controls_visible {
            self.osd.closed = Some((Instant::now(), self.player.state().paused));
        }
    }

    /// Moves the video to where the user wants it, if it is not on its way yet.
    fn osd_send(&mut self) -> bool {
        let target = self.osd.target.as_mut().filter(|target| target.sent.is_none());
        let Some(target) = target else { return false };
        target.sent = Some(Instant::now());
        let position = target.position;
        self.seek(position);
        true
    }

    /// A channel goes on after the part that is here.
    fn osd_is_live(&self) -> bool {
        self.osd.item.as_ref().is_some_and(|item| item.kind == "TvChannel")
    }

    fn osd_total(&self, state: &State) -> Option<f64> {
        state.duration.filter(|total| state.loaded && *total > 0.)
    }

    /// Whether the menu has something to choose for what plays. The one for audio also has the delay and night mode.
    fn osd_has(&self, menu: Menu, now: Option<&NowPlaying>, state: &State) -> bool {
        let has_stream = |kind: &str| now.is_some_and(|now| now.source.media_streams.iter().any(|s| s.kind == kind));
        self.has_menu(menu.kind(), now)
            && match menu {
                Menu::Audio => has_stream("Audio") || state.tracks.iter().any(|track| track.kind == "audio"),
                Menu::Subtitles => has_stream("Subtitle"),
                _ => true,
            }
    }

    fn osd_presses(&self, state: &State) -> Vec<Press> {
        let now = self.osd_now();
        let listed = self.listed();
        let is_group = self.sync.is_some();
        let menus: &[Menu] = if self.track.is_some() {
            &[Menu::Chapters, Menu::Queue]
        } else {
            &ROW
        };
        let menus = menus.iter().copied();
        let menus = menus.filter(|menu| self.osd_has(*menu, now.as_deref(), state));
        // What is on can be seen, and turned off, without a look behind the three dots.
        let others = [
            (Press::Step("backspace"), self.osd_last_channel().is_some()),
            (Press::Open(Menu::Sleep), self.sleep_label().is_some()),
            (Press::Step("i"), self.stats),
            (Press::Step("m"), state.muted),
        ];
        let others = others.into_iter().filter(|(_, is_shown)| *is_shown);
        steps(
            is_group || listed.has_previous,
            self.has_menu("Chapters", now.as_deref()),
            is_group || listed.has_next,
        )
        .into_iter()
        .map(Press::Step)
        .chain(menus.map(Press::Open))
        .chain(others.map(|(press, _)| press))
        .chain([Press::Open(Menu::More)])
        .collect()
    }

    fn osd_last_channel(&self) -> Option<Item> {
        let session = self.session.as_ref().filter(|_| self.sync.is_none());
        session.and_then(PlaybackSession::last_channel)
    }

    /// Goes back or forward. `repeats` is there while the key is down.
    fn osd_seek(&mut self, key: &str, repeats: Option<usize>, window: &mut Window) {
        let state = self.player.state();
        let Some(total) = self.osd_total(&state) else {
            // A channel without an end has no seek bar.
            return self.key(key, window);
        };
        let playback = &self.store.get().playback;
        // The button moves as far as it says.
        let far = |own: f64| repeats.map_or(own, |repeats| step(own, total, repeats));
        let by = if key == "left" {
            -far(playback.seek_back)
        } else {
            far(playback.seek_forward)
        };
        self.osd_go(moved(self.osd_position(&state), by, total), repeats.is_some());
    }

    /// Shows the position at once. The video follows when no other press comes.
    fn osd_go(&mut self, position: f64, is_down: bool) {
        let Some(now) = self.osd_now() else { return };
        self.osd.target = Some(Target {
            entry: now.entry_id,
            position,
            pressed: Instant::now(),
            is_down,
            sent: None,
        });
    }

    fn osd_offers(&self) -> Vec<Offer> {
        let next = self.next.iter().flat_map(|_| [Offer::PlayNext, Offer::Hide]);
        self.skip_label().map(|_| Offer::Skip).into_iter().chain(next).collect()
    }

    /// The offer that OK takes. Over a video without the bar it is the first one.
    fn osd_offer(&self) -> Option<Offer> {
        let offers = self.osd_offers();
        let is_selected = !self.controls_visible || self.osd.area == Area::Offers;
        let chosen = self.osd.offer.filter(|offer| offers.contains(offer));
        chosen.or(offers.first().copied()).filter(|_| is_selected)
    }

    /// The two lines at the top.
    fn osd_words(&self) -> [String; 2] {
        let Some(item) = &self.osd.item else {
            return [self.title.clone(), String::new()];
        };
        let program = item.current_program.as_ref().map(|program| program.name.clone());
        if item.kind != "Episode" {
            return [item.name.clone(), program.unwrap_or_default()];
        }
        let number = episode_number(item);
        let episode = [number, Some(item.name.clone())].into_iter().flatten();
        let episode = episode.collect::<Vec<_>>().join(", ");
        [item.series_name.clone().unwrap_or_else(|| item.name.clone()), episode]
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
            (Area::Offers, !video.osd_offers().is_empty()),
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
            let offers = video.osd_offers();
            let has_card = offers.contains(&Offer::PlayNext);
            match key {
                // Somebody who presses OK just when the card appears wants to pause.
                "enter" if has_card && video.osd.offered.is_none_or(|at| at.elapsed() < QUICK) => {
                    video.key("space", window);
                }
                "enter" => match video.osd_offer() {
                    Some(offer) => self.tv_take_offer(offer, window),
                    None if state.loaded => video.key("space", window),
                    None => {}
                },
                "left" | "right" if has_card => self.tv_step_offer(key),
                "left" | "right" => self.tv_seek(key, repeats, window),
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
                video.osd.target = None;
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
            (Area::Seek, "left" | "right") => self.tv_seek(key, repeats, window),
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
            let half = presses.iter().position(|press| matches!(press, Press::Open(_)));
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
            Some(Press::Step(key @ ("pageup" | "pagedown"))) => {
                let state = video.player.state();
                let position = video.osd_position(&state);
                if let Some(start) = chapter_near(&video.chapters(), position, state.duration, key == "pageup") {
                    video.osd_go(start, false);
                }
            }
            Some(Press::Step(key @ ("left" | "right"))) => video.osd_seek(key, None, window),
            Some(Press::Step(key)) => video.key(key, window),
            Some(Press::Open(menu)) => {
                video.osd.parents.clear();
                self.tv_open_list(Kind::Player(menu), cx);
            }
            _ => {}
        }
    }

    fn tv_step_offer(&mut self, key: &str) {
        let Some(video) = &mut self.video else { return };
        let offers = video.osd_offers();
        let at = offers.iter().position(|offer| Some(*offer) == video.osd_offer());
        let at = at.unwrap_or(0);
        let next = if key == "left" { at.saturating_sub(1) } else { at + 1 };
        video.osd.offer = offers.get(next).or(offers.last()).copied();
        video.osd_stay_closed();
    }

    fn tv_take_offer(&mut self, offer: Offer, window: &mut Window) {
        let Some(video) = &mut self.video else { return };
        video.osd.acted = Some(Instant::now());
        match offer {
            Offer::Skip => video.key("skip", window),
            Offer::PlayNext => video.key("next", window),
            Offer::Hide => video.next_dismissed = true,
        }
        video.osd_stay_closed();
    }

    /// Moves the position on the seek bar. The video follows when the key is let go.
    fn tv_seek(&mut self, key: &str, repeats: usize, window: &mut Window) {
        let Some(video) = &mut self.video else { return };
        video.osd_seek(key, Some(repeats), window);
        if video.osd_total(&video.player.state()).is_some() {
            video.controls_visible = true;
            video.osd.select(Area::Seek);
        }
    }

    /// A key was let go.
    pub(crate) fn tv_release(&mut self, key: &str) {
        // The next press is a new one, however soon it comes.
        self.tv.held = None;
        let target = self.video.as_mut().and_then(|video| video.osd.target.as_mut());
        if let Some(target) = target.filter(|_| matches!(key, "left" | "right")) {
            target.is_down = false;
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

    pub(super) fn tv_player_lines(&self, menu: Menu) -> Vec<Line> {
        let Some(video) = &self.video else { return Vec::new() };
        let Some(now) = video.osd_now() else { return Vec::new() };
        let state = video.player.state();
        let playback = &video.store.get().playback;
        let choices = |menu: Menu| video.choices(menu.kind(), &now, &state);
        let choose = |(choice, name, is_checked): (Choice, String, bool)| Line {
            name: name.into(),
            is_checked,
            ..Line::new("", move |app, _, _| {
                if let Some(video) = &mut app.video {
                    video.choose(&choice);
                }
                app.tv.list = None;
            })
        };
        // These stay open.
        let toggle = |choice: Choice, name: &str, value: String| Line {
            value: value.into(),
            ..Line::new(name, move |app, _, _| {
                if let Some(video) = &mut app.video {
                    video.choose(&choice);
                }
            })
        };
        let press = |key: &'static str, name: &str, value: String, icon: IconName| Line {
            value: value.into(),
            icon: Some(icon),
            ..Line::new(name, move |app, window, _| {
                if let Some(video) = &mut app.video {
                    video.key(key, window);
                }
            })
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
        let on = |is_on: bool| if is_on { "On" } else { "Off" }.to_owned();
        let tracks = |kind: &str| {
            let names = track_lines(&now.source.media_streams, kind).into_iter();
            names
                .filter_map(|(index, name, value)| Some((index?, (name, value))))
                .collect::<HashMap<_, _>>()
        };
        let named = |line: Line, name: Option<&(String, &str)>| match name {
            Some((name, value)) => Line {
                name: name.clone().into(),
                value: (*value).into(),
                ..line
            },
            None => line,
        };
        let is_subtitle = |stream: &&jfc_core::api::MediaStream| stream.kind == "Subtitle";
        match menu {
            Menu::Audio => {
                let names = tracks("Audio");
                let mut lines: Vec<_> = choices(menu)
                    .into_iter()
                    .filter_map(|choice| match choice.0 {
                        Choice::Audio(index) => Some(named(choose(choice), names.get(&index))),
                        _ => None,
                    })
                    .collect();
                lines.push(Line {
                    is_apart: !lines.is_empty(),
                    ..toggle(Choice::NightMode, "Night mode", on(playback.audio_night_mode))
                });
                lines.push(open(Menu::AudioDelay, delay_label(state.audio_delay)));
                lines
            }
            Menu::Subtitles => {
                let names = tracks("Subtitle");
                let mut lines: Vec<_> = choices(menu)
                    .into_iter()
                    .filter_map(|choice| match choice.0 {
                        Choice::Subtitle(index) => Some(named(choose(choice), names.get(&index))),
                        _ => None,
                    })
                    .collect();
                let first = lines.len();
                if now.second_subtitles().next().is_some() {
                    let second = names.get(&now.second_subtitle_index);
                    let second = second.map_or_else(|| "Off".into(), |(name, _)| name.clone());
                    lines.push(open(Menu::SecondSubtitle, second));
                }
                let mut subtitles = now.source.media_streams.iter().filter(is_subtitle);
                // Styled text and pictures have their own size, and so does everything if a file of mpv decides.
                let is_plain = |codec: &str| playback.subtitle_style.override_styled || !matches!(codec, "ass" | "ssa");
                if !playback.use_mpv_config && subtitles.any(|s| s.is_text_subtitle_stream && is_plain(&s.codec)) {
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
                let names = tracks("Subtitle");
                let choices = choices(menu).into_iter();
                let line = |choice: (Choice, String, bool)| match choice.0 {
                    Choice::SecondSubtitle(index) => Some(named(choose(choice), names.get(&index))),
                    _ => None,
                };
                choices.filter_map(line).collect()
            }
            Menu::SubtitleSize => {
                let now = playback.subtitle_style.size;
                let line = |(size, _): (f64, &str)| Line {
                    is_checked: size == now,
                    ..Line::new(&size_label(size), move |app, _, _| {
                        if let Some(video) = &app.video {
                            video.store.update(|s| s.playback.subtitle_style.size = size);
                            video.player.set_subtitle_size(size);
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
                        ..0 => "Earlier",
                        _ => "Later",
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
            Menu::Chapters => {
                let lines = choices(menu).into_iter().map(choose).zip(video.chapters());
                let line = |(line, (time, name)): (Line, (f64, String))| Line {
                    name: name.replace('\n', " ").into(),
                    value: timestamp(time).into(),
                    ..line
                };
                lines.map(line).collect()
            }
            Menu::Version => {
                let lines = choices(menu).into_iter().map(choose).zip(&now.item.media_sources);
                let line = |(line, source): (Line, &jfc_core::api::MediaSource)| Line {
                    value: source.name.clone().into(),
                    ..line
                };
                lines.map(line).collect()
            }
            Menu::Queue => {
                // It can have hundreds of entries.
                let queue = video.listed();
                let mut lines = vec![
                    toggle(Choice::Shuffle, "Shuffle", on(queue.is_shuffled)),
                    toggle(Choice::Repeat, "Repeat", format!("{:?}", queue.repeat)),
                ];
                let entries = queue.entries.iter().enumerate();
                lines.extend(entries.map(|(n, (id, name, number))| Line {
                    value: number.clone().unwrap_or_default(),
                    is_apart: n == 0,
                    name: name.clone(),
                    ..choose((Choice::Queue(*id), String::new(), *id == now.entry_id))
                }));
                lines
            }
            Menu::Sleep => {
                let mut lines: Vec<_> = choices(menu).into_iter().map(choose).collect();
                // No line stands for a timer that runs, so there is one more. It changes nothing.
                if let Some(left) = video
                    .sleep_label()
                    .filter(|_| !lines.iter().any(|line| line.is_checked))
                {
                    let left = Line {
                        is_checked: true,
                        ..Line::new(&left, |app, _, _| app.tv.list = None)
                    };
                    lines.insert(0, left);
                }
                lines
            }
            Menu::Quality | Menu::Speed | Menu::Aspect => choices(menu).into_iter().map(choose).collect(),
            Menu::More => {
                let presses = video.osd_presses(&state);
                let menus = DOTS.into_iter();
                let menus = menus
                    .filter(|menu| !presses.contains(&Press::Open(*menu)) && video.osd_has(*menu, Some(&now), &state));
                let mut lines: Vec<_> = menus
                    .map(|menu| Line {
                        icon: Some(menu.icon()),
                        ..open(menu, video.osd_value(menu, &now, &state))
                    })
                    .collect();
                let first = lines.len();
                let sound = if state.muted {
                    IconName::VolumeX
                } else {
                    IconName::Volume2
                };
                lines.push(press("m", "Mute", on(state.muted), sound));
                if state.width > 0 {
                    lines.push(press("decoder", "Decoder", video.decoder_label(&state), IconName::Cpu));
                }
                lines.push(press("i", "Statistics", on(video.stats), IconName::ChartColumn));
                lines[first].is_apart = true;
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
                lines
            }
        }
    }
}

/// "Normal", or the number of a size that is not in the list.
fn size_label(size: f64) -> String {
    let known = SUBTITLE_SIZES.iter().find(|(other, _)| *other == size);
    known.map_or_else(|| size.to_string(), |(_, name)| (*name).to_owned())
}

impl Video {
    /// What a line behind the three dots shows at its right side.
    fn osd_value(&self, menu: Menu, now: &NowPlaying, state: &State) -> String {
        let chosen = || {
            let mut choices = self.choices(menu.kind(), now, state).into_iter();
            choices.find(|(.., is_on)| *is_on).map(|(_, name, _)| name)
        };
        let track = |index: Option<i32>| {
            let streams = now.source.media_streams.iter();
            // The streams of a channel can all have the same index.
            let mut streams = streams.filter(|stream| stream.kind == menu.kind());
            streams.find(|stream| Some(stream.index) == index).map(track_name)
        };
        let value = match menu {
            Menu::Audio => track(now.audio_stream_index),
            Menu::Subtitles if now.subtitle_stream_index == NO_SUBTITLE => Some("Off".into()),
            Menu::Subtitles => track(Some(now.subtitle_stream_index)),
            Menu::Queue => {
                let entries = &self.listed().entries;
                let at = entries.iter().position(|(id, ..)| *id == now.entry_id);
                at.map(|at| format!("{} of {}", at + 1, entries.len()))
            }
            Menu::Sleep => self.sleep_label().or(Some("Off".into())),
            Menu::Quality | Menu::Version | Menu::Speed | Menu::Aspect => chosen(),
            _ => None,
        };
        value.unwrap_or_default()
    }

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
        let has_list = self
            .tv
            .list
            .as_ref()
            .is_some_and(|list| matches!(list.kind, Kind::Player(_)));
        let entry = self.video.as_ref().and_then(Video::osd_now).map(|now| now.entry_id);
        let is_other = has_list
            && self
                .video
                .as_ref()
                .is_some_and(|video| entry.is_some() && video.osd.entry != entry);
        // The next title can have no chapters.
        let is_empty = is_other && self.tv_lines(cx).is_empty();
        let Some(video) = self.video.as_mut().filter(|video| !video.minimized) else {
            if has_list {
                self.tv.list = None;
            }
            return;
        };
        let state = video.player.state();
        video.osd.entry = entry.or(video.osd.entry);
        let has_list = has_list && !video.asking && !is_empty;
        if !has_list {
            self.tv.list = None;
        }
        video.osd.target.take_if(|target| {
            let is_there = !state.seeking && (state.position - target.position).abs() < CLOSE;
            let is_done = |at: Instant| at.elapsed() > LOST || (is_there && at.elapsed() > WAIT[1]);
            Some(target.entry) != entry || target.sent.is_some_and(is_done)
        });
        let is_due = |target: &Target| target.pressed.elapsed() >= WAIT[usize::from(!target.is_down)];
        if video.osd.target.as_ref().is_some_and(is_due) {
            video.osd_send();
        }
        video.osd.stops &= video.asking;
        match &video.next {
            Some(_) => video.osd.offered = video.osd.offered.or(Some(Instant::now())),
            None => (video.osd.offered, video.osd.offer) = (None, None),
        }

        let was_closed = |(at, paused): (Instant, bool)| video.active <= at && paused == state.paused;
        let is_closed = video.osd.closed.is_some_and(was_closed);
        let is_used = video.active.elapsed() < VISIBLE || video.osd.target.is_some();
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
        if video.osd.covered != covered {
            video.osd.covered = covered;
            cx.notify();
            let playback = &video.store.get().playback;
            if video.draws_subtitles() && !playback.use_mpv_config {
                // mpv leaves some room to the edge itself.
                let [above, below] = covered.map(|part| (part * 100. - 4.).max(0.).ceil() as i64);
                let first = playback.subtitle_style.position.min(100 - below).max(above);
                video.player.set_subtitle_places(first, above);
            }
        }
        if video.osd.shown != video.osd_shown(&state) {
            cx.notify();
        }
    }

    /// The colors of the player. Over a video they are always bright on dark, also with a bright theme.
    fn tv_player_paint(&self) -> Paint {
        let paint = self.tv_paint();
        let is_song = self.video.as_ref().is_some_and(|video| video.track.is_some());
        if is_song || (paint.paper.l < 0.3 && paint.ink.l > 0.6) {
            return paint;
        }
        let (bright, dark) = (white(), rgb(0x101010).into());
        Paint {
            ink: bright,
            paper: dark,
            fill: bright,
            on_fill: dark,
            accent: paint.accent,
        }
    }

    /// Everything that lies over the video, and the whole page of a song.
    pub(crate) fn tv_player(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.tv_follow_look(self.tv_player_paint());
        let side = |side: Pixels| side / window.rem_size() * 32.;
        let size = window.viewport_size();
        self.tv.screen = (side(size.width), side(size.height));
        let lines = self.tv_keep_line(cx);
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
        let now = jiff::Zoned::now();
        let time = now.strftime(clock_format()).to_string();
        let left = video.osd_total(state).filter(|_| !is_song && !video.osd_is_live());
        let end = left.and_then(|total| {
            let left = (total - video.osd_position(state)) / state.rate.max(0.1);
            end_time_as(clock_format(), &now, left, 0.)
        });
        let end = end.unwrap_or_default();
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
                    small("Live".into())
                } else {
                    small(format!("{} left", timestamp(total.floor() - position)))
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
        let piece = |press: Press| {
            let playback = &video.store.get().playback;
            let (icon, name) = match press {
                Press::Step("left") => return Piece::new(None, format!("-{}", playback.seek_back)),
                Press::Step("right") => return Piece::new(None, format!("+{}", playback.seek_forward)),
                Press::Step("backspace") => (IconName::Undo2, String::new()),
                Press::Step("i") => (IconName::ChartColumn, String::new()),
                Press::Step("m") => (IconName::VolumeX, String::new()),
                Press::Step(key) => (step_icon(key, state.paused), String::new()),
                Press::Open(Menu::Sleep) => (Menu::Sleep.icon(), String::new()),
                Press::Open(Menu::More) => (IconName::Ellipsis, String::new()),
                Press::Open(Menu::Version) => {
                    let name = now.as_ref().map(|now| format_label(&now.source));
                    (Menu::Version.icon(), name.unwrap_or_default())
                }
                Press::Open(menu @ (Menu::Audio | Menu::Subtitles)) => {
                    let name = now.as_ref().map(|now| video.osd_value(menu, now, state));
                    let name = name.filter(|name| !name.is_empty());
                    (menu.icon(), name.unwrap_or_else(|| menu.title().into()))
                }
                Press::Open(menu) => (menu.icon(), menu.title().into()),
            };
            let mut piece = Piece::new(Some((icon, 32.)), name);
            piece.is_on = match press {
                Press::Step("i") => video.stats,
                Press::Open(Menu::Sleep) => video.sleep_label().is_some(),
                _ => false,
            };
            piece
        };
        let presses = video.osd_presses(state);
        let pieces: Vec<_> = presses.iter().map(|press| (*press, piece(*press))).collect();
        let title_of = |press: Press| match press {
            Press::Step("backspace") => (
                "Last channel".into(),
                video.osd_last_channel().map(|channel| channel.name.clone()),
            ),
            Press::Step("i") => ("Statistics".into(), None),
            Press::Step("m") => ("The sound is off".into(), None),
            Press::Step(key) => (step_label(key, state.paused, &video.store.get().playback), None),
            Press::Open(Menu::Version) => ("Version".into(), now.as_ref().map(|now| format_label(&now.source))),
            Press::Open(menu) => {
                let value = now.as_ref().map(|now| video.osd_value(menu, now, state));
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
            (icon, &piece.name, piece.is_on)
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
                    if matches!(press, Press::Open(_)) && row.len() == n {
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
        if video.asking || video.osd_offers().is_empty() {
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
            let name = [episode_number(next), Some(next.name.clone())].into_iter().flatten();
            let name = name.collect::<Vec<_>>().join(", ");
            let card = div().w(u(640.)).p(u(32.)).rounded(u(16.)).flex().flex_col();
            let card = self.styles.look(card.bg(paint.panel()), CARD);
            let small = div().text_size(u(26.)).line_height(u(36.)).text_color(paint.dim(0.72));
            let title = div()
                .text_size(u(34.))
                .line_height(u(46.))
                .font_weight(FontWeight::SEMIBOLD);
            let buttons = div().mt(u(24.)).flex().gap(u(16.));
            let buttons = buttons
                .child(button(Offer::PlayNext, "Play now".into(), PLAY))
                .child(button(Offer::Hide, "Hide".into(), HIDE));
            over(card, paint)
                .rounded(u(16.))
                .bg(paint.panel().opacity(0.96))
                .child(small.child(format!("Next episode in {left} s")))
                .child(title.mt(u(4.)).truncate().child(name))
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
            .child(button("space", IconName::Play, "Continue", !video.osd.stops))
            .child(button("stop", IconName::Close, "Stop", video.osd.stops));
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
                    .child(title.child("Still watching?"))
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
            Some(picture) => cover.child(img(picture.clone()).size_full().object_fit(ObjectFit::Cover)),
            None => cover.child(Icon::new(IconName::Music).size(u(120.))),
        };
        let text = |size: f32, height: f32| div().text_size(u(size)).line_height(u(height)).truncate();
        let chapters = video.chapters();
        let chapter = chapter_label(&chapters, video.osd_position(state)).filter(|_| chapters.len() > 1);
        let details = [Some(track.artists.join(", ")), track.album.clone(), chapter];
        let details = details.into_iter().flatten().filter(|text| !text.is_empty());
        let details: Vec<_> = details
            .map(|detail| text(32., 46.).text_color(paint.dim(0.72)).child(detail))
            .collect();
        let space = area - 76. - 46. * details.len() as f32 - 36.;
        let names = div()
            .flex_none()
            .child(text(56., 76.).font_weight(FontWeight::BOLD).child(track.name.clone()))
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

#[cfg(test)]
mod tests {
    use super::{
        BUTTON, DOTS, LyricLine, Menu, Piece, Press, ROW, chapter_label, delay_label, delays, fit_names, moved, step,
        steps, sung,
    };
    use crate::player::MENUS;

    #[test]
    fn a_tv_has_every_menu_of_the_desktop() {
        assert_eq!(ROW.map(Menu::kind), ["Version", "Audio", "Subtitle", "Chapters"]);
        for menu in MENUS {
            assert!(DOTS.iter().any(|other| other.kind() == menu), "{menu}");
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
    fn a_held_key_gets_through_every_video() {
        let presses = |total: f64| {
            let mut position = 0.;
            let presses = (0..1000).take_while(|repeats| {
                let before = position;
                position = moved(position, step(30., total, *repeats), total);
                position > before
            });
            (presses.count(), position)
        };
        assert_eq!(presses(20.), (9, 19.5));
        let (film, end) = presses(7200.);
        assert!((60..100).contains(&film), "{film}");
        assert_eq!(end, 7195.);
        let (long, _) = presses(12. * 3600.);
        assert!((150..250).contains(&long), "{long}");
    }

    #[test]
    fn a_press_does_not_end_the_video() {
        assert_eq!(moved(100., 30., 7200.), 130.);
        assert_eq!(moved(5., -10., 7200.), 0.);
        assert_eq!(moved(7190., 30., 7200.), 7195.);
        // A press to the right never goes back.
        assert_eq!(moved(7198., 30., 7200.), 7198.);
    }

    #[test]
    fn chapters_have_a_number_and_a_name() {
        let chapters = [
            (0., "The Coast"),
            (60., "Chapter 2"),
            (120., "2\nLamps"),
            (180., "Part 4: Fog"),
        ];
        let chapters = chapters.map(|(start, name)| (start, name.to_owned()));
        let label = |position| chapter_label(&chapters, position);
        assert_eq!(label(59.).unwrap(), "Chapter 1, The Coast");
        assert_eq!(label(60.).unwrap(), "Chapter 2");
        assert_eq!(label(179.).unwrap(), "Chapter 3, 2 Lamps");
        assert_eq!(label(500.).unwrap(), "Part 4: Fog");
        assert_eq!(chapter_label(&chapters[1..], 10.), None);
        // Above the seek bar.
        let name = |position| super::chapter_name(&chapters, position);
        assert_eq!(name(59.).unwrap(), "The Coast");
        assert_eq!(name(179.).unwrap(), "2 Lamps");
        assert_eq!(super::chapter_name(&chapters[1..], 10.), None);
        // Right after a jump to a chapter the video is not always past its start.
        let real = [(0., "One".to_owned()), (300.3003, "Two".to_owned())];
        assert_eq!(super::chapter_name(&real, 300.3 + 0.05).unwrap(), "Two");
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
