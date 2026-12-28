//! The player of a phone: two lines at the lower edge, the buttons on the picture, and what a finger does there.

use super::{
    Screen, device, is_phone,
    sheet::Drawer,
    touch::{Finger, Half, Jump, Taps},
};
#[cfg(any(test, target_os = "android"))]
use crate::player::WordsAt;
use crate::{
    Desktop,
    player::{
        MENUS, MORE, Offer, Video, chapter_name, episode_title, jump_icon, menu_face, step_icon, step_label, timestamp,
    },
};
use gpui_kit::{
    assets::IconName,
    component::{Icon, progress::ProgressCircle},
    prelude::*,
    *,
};
use jfc_core::{api::Item, mpv::State, session::NowPlaying};
use jfc_text::{percent, plural, t};
use std::time::{Duration, Instant};

/// How long the controls stay after the last touch.
const VISIBLE: Duration = Duration::from_secs(3);
/// How often the app asks whether the rotation of the phone is locked. The user can change that over the video.
const ASK_AGAIN: Duration = Duration::from_secs(1);
/// The darkest that the app makes the screen. Some phones turn it off at 0.
const DARKEST: f32 = 0.01;
/// The loudest, with the help of mpv above the end of the phone.
const LOUDEST: f32 = 1.3;

const ACCENT: u32 = 0x00a4dc;
/// Dark enough for white words.
const FILL: u32 = 0x007da9;
const TITLE: &str = "skinHeader osdHeader > headerTop > headerLeft > <h3 pageTitle";
const SKIP: &str = "skip-button-container > <button skip-button emby-button";
const CARD: &str = "upNextContainer";
const PLAY: &str = "upNextContainer > upNextDialog-buttons > <button btnStartNow raised raised-mini emby-button";
const HIDE: &str = "upNextContainer > upNextDialog-buttons > <button btnHide raised raised-mini emby-button";

/// The buttons on the picture, each with its size on a phone and on a tablet.
const MIDDLE: [(&str, [f32; 2]); 5] = [
    ("previous", [48., 56.]),
    ("left", [56., 64.]),
    ("space", [72., 88.]),
    ("right", [56., 64.]),
    ("next", [48., 56.]),
];
/// The chapter in the lower line: the one before, the list and the one after.
const CHAPTER: [&str; 3] = ["pagedown", "Chapters", "pageup"];
/// The lists that have a button in the lower line. Everything else is behind the three dots.
pub(super) const LISTS: [&str; 3] = ["Audio", "Subtitle", MORE];

/// What a finger is on.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Spot {
    Picture,
    /// The seek bar of this entry of the queue.
    Bar(u64),
    /// The part of a list that a finger can pull.
    Sheet,
    /// The part of a list that scrolls. It keeps its fingers for itself.
    Lines,
    /// Next to a list.
    Beside,
    /// A question that has to be answered.
    Question,
}

/// What a slide has changed so far. 1 is the brightest, or the end of the volume of the phone.
#[derive(Clone, Copy, Debug)]
struct Level {
    half: Half,
    value: f32,
}

/// What can appear and go away while nothing else changes on the screen.
#[derive(Default, PartialEq)]
struct Signs {
    /// How much of a video that stands still has come.
    loaded: Option<i64>,
    skip: Option<String>,
    has_notice: bool,
    is_asking: bool,
    jumps: Option<u32>,
    /// The picture keeps away from it.
    sheet: Bounds<Pixels>,
}

/// What only the player of a phone needs.
#[derive(Default)]
pub(crate) struct Controls {
    finger: Option<(Spot, Finger)>,
    taps: Taps,
    /// When the user closed the controls, and whether the video was paused then.
    closed: Option<(Instant, bool)>,
    level: Option<Level>,
    /// The brightness that the user has chosen in this player.
    brightness: Option<f32>,
    /// Whether the app holds the screen upright or on its side.
    turned: Option<bool>,
    is_locked: bool,
    asked: Option<Instant>,
    /// The list that is open.
    pub(super) drawer: Drawer,
    /// How far the statistics are scrolled.
    stats: ScrollHandle,
    signs: Signs,
    /// What only the page of a song needs.
    pub(super) song: super::song::SongPage,
}

/// What a finger finds. A question lies over a list, and a list over everything else. A button that reaches into the seek
/// bar wins over it.
fn spot(is_asking: bool, list: Option<Spot>, bar: Option<u64>, has_button: bool) -> Spot {
    if is_asking {
        return Spot::Question;
    }
    let bar = bar.filter(|_| !has_button).map(Spot::Bar);
    list.or(bar).unwrap_or(Spot::Picture)
}

impl Controls {
    /// Forgets the finger that is down. What it has started ends without doing anything.
    fn forget(&mut self) {
        self.finger = None;
        self.level = None;
        self.taps = Taps::default();
        self.drawer.pulled = px(0.);
    }

    /// The finger does nothing more, but it is still down.
    fn stray(&mut self) {
        if let Some((spot, finger)) = &mut self.finger {
            *spot = Spot::Picture;
            finger.stray();
            self.level = None;
            self.taps.cancel();
            self.drawer.pulled = px(0.);
        }
    }

    /// Whether the finger holds the seek bar of another title than this one.
    fn holds_old_bar(&self, entry: Option<u64>) -> bool {
        matches!(self.finger, Some((Spot::Bar(own), _)) if Some(own) != entry)
    }

    /// Gives the brightness and the rotation back to the system.
    fn let_go(&mut self) {
        if self.brightness.take().is_some() {
            device::set_brightness(None);
        }
        if self.turned.take().is_some() {
            device::turn(None);
        }
    }
}

impl Drop for Controls {
    fn drop(&mut self) {
        self.let_go();
    }
}

/// How bright the screen is for a brightness that the user has chosen. The eye tells dark steps apart better than
/// bright ones, so half of the way is a quarter of the light.
fn light(level: f32) -> f32 {
    (level * level).max(DARKEST)
}

/// The volume of the phone and the one of mpv as one number, and back. Above 1 the phone is at its end.
fn loudness(phone: f32, mpv: f64) -> f32 {
    phone * mpv as f32 / 100.
}

fn volumes(level: f32) -> (f32, f64) {
    (level.min(1.), f64::from(level.max(1.) * 100.).round())
}

/// The icons that the library only has as an outline.
pub(super) fn filled(icon: IconName, stroke: &str) -> Icon {
    let svg = crate::ClientAssets.load(&icon.path());
    let svg = svg.ok().flatten().unwrap_or_default();
    let svg = String::from_utf8_lossy(&svg).replace("fill=\"none\"", "fill=\"currentColor\"");
    Icon::default().data(svg.replace("stroke-width=\"2\"", stroke).as_bytes())
}

/// Where everything is, in the pixels of the window.
impl Screen {
    /// The room below the lower line.
    pub(super) fn bottom(&self) -> Pixels {
        let least = match (self.is_tablet(), self.is_upright()) {
            (true, _) => 50.,
            (false, true) => 20.,
            (false, false) => 12.,
        };
        self.dp(least).max(self.safe.bottom)
    }

    /// The line with the chapter and the buttons.
    fn line(&self) -> Bounds<Pixels> {
        let margin = self.pick(if self.is_upright() { 4. } else { 0. }, 12.) + self.side();
        let top = self.size.height - self.bottom() - self.dp(48.);
        Bounds::new(point(margin, top), size(self.size.width - margin * 2., self.dp(48.)))
    }

    /// The seek bar.
    fn seek(&self) -> Bounds<Pixels> {
        let margin = self.pick(if self.is_upright() { 16. } else { 12. }, 24.) + self.side();
        let above = match (self.is_tablet(), self.is_upright()) {
            (true, _) => 30.,
            (false, true) => 32.,
            (false, false) => 28.,
        };
        let top = self.line().top() - self.dp(above);
        Bounds::new(point(margin, top), size(self.size.width - margin * 2., self.dp(32.)))
    }

    /// Where a finger holds the seek bar.
    fn grip(&self) -> Bounds<Pixels> {
        let height = self.dp(48.);
        Bounds::new(point(px(0.), self.line().top() - height), size(self.size.width, height))
    }

    /// Whether something that can be clicked is the seek bar. Nothing else goes from one edge to the other.
    fn is_bar(&self, area: Bounds<Pixels>) -> bool {
        area.size.width >= self.size.width - self.dp(1.)
    }

    /// The part of the video below the finger.
    fn ratio(&self, x: Pixels) -> f32 {
        let bar = self.seek();
        ((x - bar.left()) / bar.size.width).clamp(0., 1.)
    }

    fn head(&self) -> Point<Pixels> {
        let left = self.pick(if self.is_upright() { 4. } else { 0. }, 12.) + self.side();
        let top = match (self.is_tablet(), self.is_upright()) {
            (true, _) => self.dp(48.),
            (false, true) => self.safe.top,
            (false, false) => self.safe.top + self.dp(6.),
        };
        point(left, top)
    }

    /// How high a list can be. It leaves the picture free, with two lines of a subtitle below it.
    fn most(&self, picture: Pixels) -> Pixels {
        let free = self.size.height - self.safe.top - picture - self.dp(52.);
        match self.is_upright() {
            true => free.max(self.size.height * 0.6),
            false => self.size.height - self.dp(20.),
        }
    }

    /// Where the middle of an upright picture is. A list moves it up, but never behind the camera.
    fn middle(&self, height: Pixels, sheet: Option<Pixels>) -> Pixels {
        let Some(sheet) = sheet else {
            return self.size.height / 2.;
        };
        let middle = (sheet / 2.).max(self.safe.top + height / 2.);
        middle.min(self.size.height / 2.)
    }

    /// How far the offers are from the right and the lower edge while a list is open. They stand next to it. On an upright
    /// screen they stand on the picture, because the words are between it and the list.
    fn beside(&self, list: Bounds<Pixels>, picture: Bounds<Pixels>) -> [Option<Pixels>; 2] {
        let room = self.dp(12.);
        if self.is_upright() {
            return [None, Some(self.size.height - picture.bottom().min(list.top()) + room)];
        }
        [Some(self.size.width - list.left() + room), None]
    }

    /// Whether the words of an upright video fit between the picture and the controls.
    fn has_room_for_words(&self, picture: Bounds<Pixels>) -> bool {
        self.is_upright() && self.seek().top() - self.size.height / 2. - picture.size.height / 2. >= self.dp(64.)
    }

    /// The first subtitle stands below an upright picture and the second one above it. An open list moves the picture up,
    /// and then there is no room above.
    #[cfg(any(test, target_os = "android"))]
    pub(crate) fn words_next_to(&self, picture: Bounds<Pixels>) -> [WordsAt; 2] {
        let [near, far] = [4., 12.].map(|room| self.dp(room));
        if picture.top() < self.safe.top + self.dp(60.) {
            return [
                WordsAt::Below(picture.bottom() + near),
                WordsAt::Below(picture.top() + near),
            ];
        }
        [
            WordsAt::Below(picture.bottom() + far),
            WordsAt::Above(picture.top() - far),
        ]
    }

    /// How large a window is for the size of the subtitles. On a tablet the words would be larger than on paper.
    #[cfg(any(test, target_os = "android"))]
    pub(crate) fn words(&self) -> Pixels {
        self.size.width.min(self.size.height).min(self.dp(505.))
    }
}

impl Video {
    pub(super) fn now(&self) -> Option<std::sync::Arc<NowPlaying>> {
        self.session.as_ref()?.now_playing()
    }

    /// Whether a phone draws what plays, and not the small bar.
    pub(crate) fn has_phone_form(&self) -> bool {
        is_phone() && !self.minimized
    }

    /// Whether the player of a phone shows a video. A song has its own page.
    pub(crate) fn is_on_phone(&self) -> bool {
        self.has_phone_form() && self.track.is_none()
    }

    /// Where the picture of the video is. On an upright phone mpv draws nothing else, and the app moves it.
    pub(crate) fn phone_picture(&self, screen: &Screen) -> Bounds<Pixels> {
        let window = Bounds::new(Point::default(), screen.size);
        if self.fit != "Auto" {
            return window;
        }
        let [width, height] = self.shape().map(|side| DevicePixels(side as i32));
        let mut picture = ObjectFit::Contain.get_bounds(window, size(width, height));
        if screen.is_upright() {
            let sheet = self.phone_sheet().map(|_| self.phone.drawer.area.get().top());
            let sheet = sheet.filter(|top| *top > px(0.));
            let middle = screen.middle(picture.size.height, sheet);
            picture.origin.y = middle - picture.size.height / 2.;
        }
        picture
    }

    /// Whether the app draws the words below the picture, where mpv does not draw.
    pub(crate) fn phone_has_words_below(&self, screen: &Screen) -> bool {
        self.fit == "Auto" && screen.has_room_for_words(self.phone_picture(screen))
    }

    pub(super) fn phone_most(&self, screen: &Screen) -> Pixels {
        if self.track.is_some() {
            return screen.size.height - screen.safe.top - screen.dp(20.);
        }
        screen.most(self.phone_picture(screen).size.height)
    }

    /// Whether the controls are there. The user closes and opens them with a tap, and they go away by themselves.
    pub(crate) fn phone_is_open(&self, state: &State) -> bool {
        let phone = &self.phone;
        let now = Instant::now();
        let was_closed = |(at, paused): (Instant, bool)| self.active <= at && paused == state.paused;
        let is_closed = phone.closed.is_some_and(was_closed) || phone.taps.jump(now).is_some();
        let is_used = self.active.elapsed() < VISIBLE || self.target.is_some() || state.paused || !state.loaded;
        // They stay as long as a finger is down.
        let is_held = self.controls_visible && phone.finger.is_some();
        self.phone_sheet().is_some() || self.phone_is_seeking() || (!is_closed && (is_used || is_held))
    }

    /// How much of the window the controls cover at the top and at the bottom. The words keep away from it.
    pub(crate) fn phone_covers(&self, screen: &Screen) -> [f32; 2] {
        let is_over = self.controls_visible && self.phone_sheet().is_none() && !self.phone_has_words_below(screen);
        if !is_over {
            return [0.; 2];
        }
        let height = screen.size.height;
        let head = screen.head().y + screen.dp(48.);
        [head / height, (height - screen.seek().top()) / height]
    }

    /// How much of the right side a list covers over a video on its side.
    #[cfg(target_os = "android")]
    pub(crate) fn phone_covers_right(&self, screen: &Screen) -> Pixels {
        let sheet = self.phone_sheet().filter(|_| !screen.is_upright());
        let sheet = sheet
            .map(|_| self.phone.drawer.area.get())
            .filter(|sheet| !sheet.is_empty());
        sheet.map_or(px(0.), |sheet| screen.size.width - sheet.left())
    }

    /// Whether a finger is on the seek bar.
    pub(crate) fn phone_is_seeking(&self) -> bool {
        matches!(self.phone.finger, Some((Spot::Bar(_), _)))
    }

    /// Forgets a finger that has nothing to do with what is on the screen now.
    fn phone_forget(&mut self) {
        if self.phone_is_seeking() {
            self.seek_hover = None;
        }
        self.phone.forget();
    }

    fn phone_signs(&self, state: &State) -> Signs {
        Signs {
            loaded: (state.buffering || !state.loaded).then_some(state.buffer_percent),
            skip: self.skip_label(),
            has_notice: self.notice.is_some(),
            is_asking: self.asking,
            jumps: self.phone.taps.jump(Instant::now()).map(|jump| jump.count),
            sheet: self.phone.drawer.area.get(),
        }
    }

    /// Shows the controls, or takes them away.
    fn phone_toggle(&mut self) {
        let state = self.player.state();
        if self.controls_visible {
            self.phone.closed = Some((Instant::now(), state.paused));
        } else {
            self.phone.closed = None;
            self.active = Instant::now();
        }
    }

    /// How far the open list is scrolled.
    pub(super) fn phone_list(&self) -> &ScrollHandle {
        if self.menu.is_some() {
            &self.menu_scroll
        } else {
            &self.phone.stats
        }
    }

    /// What a slide starts from.
    fn phone_level(&self, half: Half) -> Level {
        let value = match half {
            Half::Left => {
                let own = self.phone.brightness;
                own.or_else(|| device::brightness().map(f32::sqrt)).unwrap_or(0.5)
            }
            Half::Right => loudness(device::volume().unwrap_or(1.), self.player.state().volume),
        };
        Level { half, value }
    }

    /// Moves the brightness or the volume by a `part` of its whole range.
    fn phone_slide(&mut self, half: Half, part: f32) {
        let old = self.phone.level.unwrap_or_else(|| self.phone_level(half));
        let most = if half == Half::Left { 1. } else { LOUDEST };
        let value = (old.value + part).clamp(0., most);
        self.phone.level = Some(Level { half: old.half, value });
        // Another device can turn the sound off, and there is no button for it here.
        if old.half == Half::Right && part > 0. && self.player.state().muted {
            self.player.set_muted(false);
        }
        let [before, now] = [old.value, value].map(|value| (value * 100.).round());
        if before == now {
            return;
        }
        match old.half {
            Half::Left => {
                self.phone.brightness = Some(value);
                device::set_brightness(Some(light(value)));
            }
            Half::Right => {
                let (phone, mpv) = volumes(value);
                device::set_volume(phone);
                self.player.set_volume(mpv);
            }
        }
    }

    /// What is below a finger.
    fn phone_spot(&self, at: Point<Pixels>, has_button: bool, screen: &Screen) -> Spot {
        let list = self.phone_sheet().map(|kind| {
            let sheet = self.phone.drawer.area.get();
            let head = sheet.top() + Self::phone_sheet_top(kind, screen);
            match sheet.contains(&at) {
                true if at.y > head && self.phone_list().max_offset().y > px(0.) => Spot::Lines,
                true => Spot::Sheet,
                false => Spot::Beside,
            }
        });
        let has_bar = self.controls_visible && self.osd_total(&self.player.state()).is_some();
        let bar = self.now().filter(|_| has_bar && screen.grip().contains(&at));
        spot(self.asking, list, bar.map(|now| now.entry_id), has_button)
    }
}

impl Desktop {
    /// Runs all the time.
    pub(crate) fn phone_tick(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !is_phone() {
            return;
        }
        self.phone_page_tick(window, cx);
        let Some(video) = &mut self.video else { return };
        if !video.is_on_phone() {
            if !video.is_song_on_phone() {
                video.phone_forget();
            } else if video.follow_lyrics() {
                cx.notify();
            }
            return video.phone.let_go();
        }
        let now = Instant::now();
        // Nobody sees the question behind a list.
        let is_behind = video.asking && video.phone_sheet().is_some();
        if is_behind || video.phone.holds_old_bar(video.now().map(|now| now.entry_id)) {
            video.phone_forget();
            cx.notify();
        }
        if is_behind {
            video.menu = None;
            video.stats = false;
        }
        if video.phone.taps.is_alone(now) {
            video.phone_toggle();
            cx.notify();
        }
        if video.phone.asked.is_none_or(|at| at.elapsed() >= ASK_AGAIN) {
            video.phone.asked = Some(now);
            let is_locked = device::is_rotation_locked();
            if is_locked != video.phone.is_locked {
                video.phone.is_locked = is_locked;
                if !is_locked && video.phone.turned.take().is_some() {
                    device::turn(None);
                }
                cx.notify();
            }
        }
        let state = video.player.state();
        let signs = video.phone_signs(&state);
        if video.phone.signs != signs {
            video.phone.signs = signs;
            cx.notify();
        }
        // The next title can have no chapters or no subtitles.
        let now = video.now();
        let is_empty = |kind: &&str| MENUS.contains(kind) && !video.has_menu(kind, now.as_deref(), &state);
        if video.menu.as_ref().is_some_and(is_empty) {
            self.phone_close(cx);
        }
    }

    /// Whether the player shows pictures that are not here yet, like the ones of the queue.
    pub(crate) fn phone_wants_pictures(&self) -> bool {
        let video = self.video.as_ref().filter(|video| video.has_phone_form());
        video.is_some_and(|video| video.menu == Some("Queue") || video.next.is_some())
    }

    /// Whether the button belongs to the list that is open.
    pub(crate) fn phone_has_in_list(&self, target: &ClickTarget) -> bool {
        let video = self.video.as_ref().filter(|video| video.has_phone_form());
        video.is_some_and(|video| video.phone.drawer.area.get().contains(&target.bounds.center()))
    }

    /// Presses a button of the player.
    pub(super) fn phone_press(&mut self, key: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(video) = &mut self.video else { return };
        // The list of the three dots shows what the decoder changes to.
        if key != "decoder" {
            video.menu = None;
        }
        video.key(key, window);
        video.phone.drawer.pulled = px(0.);
        if key == "i" {
            video.phone.stats = ScrollHandle::new();
        }
        cx.notify();
    }

    /// Opens a list, also from another one.
    pub(super) fn phone_open(&mut self, kind: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(video) = &mut self.video else { return };
        video.touch();
        video.stats = false;
        video.menu = Some(kind);
        video.phone.drawer.pulled = px(0.);
        video.phone_show_choice(&Screen::of(window));
        cx.notify();
    }

    pub(super) fn phone_close(&mut self, cx: &mut Context<Self>) {
        let Some(video) = &mut self.video else { return };
        video.touch();
        video.menu = None;
        video.stats = false;
        video.phone.drawer.pulled = px(0.);
        cx.notify();
    }

    pub(super) fn phone_choose(&mut self, choice: &crate::player::Choice, cx: &mut Context<Self>) {
        if let Some(video) = &mut self.video {
            video.touch();
            video.choose(choice);
            cx.notify();
        }
    }

    /// Turns the screen while the rotation of the phone is locked.
    fn phone_turn(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(video) = &mut self.video else { return };
        let is_upright = !Screen::of(window).is_upright();
        video.touch();
        video.phone.turned = Some(is_upright);
        device::turn(Some(is_upright));
        cx.notify();
    }

    /// Follows a finger. True if the finger belongs to the player from its start to its end.
    fn phone_touch(&mut self, event: &TouchDragEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let screen = Screen::of(window);
        let Some(video) = &mut self.video else { return false };
        let now = Instant::now();
        let at = event.position;
        video.unattended = 0;
        cx.notify();
        if event.phase == TouchPhase::Started {
            let spot = video.phone_spot(at, Self::phone_buttons(at, window) > 0, &screen);
            if spot == Spot::Lines {
                return false;
            }
            let has_edges = spot == Spot::Picture;
            video.phone.finger = Some((spot, Finger::new(at, has_edges)));
            match spot {
                Spot::Bar(_) => video.seek_hover = Some(screen.ratio(at.x)),
                Spot::Picture => video.phone.taps.begin(Half::of(at, &screen), now),
                _ => {}
            }
            return true;
        }
        if video.phone.holds_old_bar(video.now().map(|now| now.entry_id)) {
            video.phone_forget();
        }
        let Some((spot, mut finger)) = video.phone.finger.take() else {
            return false;
        };
        let up = finger.follow(at, &screen);
        let half = Half::of(finger.start, &screen);
        if event.phase == TouchPhase::Moved {
            match spot {
                Spot::Bar(_) => video.seek_hover = Some(screen.ratio(at.x)),
                Spot::Picture if !finger.is_tap() => {
                    video.phone.taps.cancel();
                    if finger.is_slide() {
                        let height = video.phone_picture(&screen).size.height;
                        video.phone_slide(half, up / height);
                    }
                }
                Spot::Sheet => video.phone.drawer.pulled = (video.phone.drawer.pulled - up).max(px(0.)),
                _ => {}
            }
            video.phone.finger = Some((spot, finger));
            return true;
        }
        video.phone.level = None;
        let is_done = event.phase == TouchPhase::Ended;
        match spot {
            Spot::Bar(_) => {
                let total = video.osd_total(&video.player.state());
                let ratio = video.seek_hover.take();
                if let Some((total, ratio)) = total.zip(ratio).filter(|_| is_done) {
                    video.touch();
                    // The bar stays there until the video has come.
                    video.osd_go(total * f64::from(ratio), false);
                    video.osd_send();
                }
            }
            Spot::Sheet => {
                let closes = video.phone.drawer.let_go(&screen);
                if is_done && finger.is_tap() {
                    self.phone_click(at, window, cx);
                } else if is_done && closes {
                    self.phone_close(cx);
                }
            }
            // Next to the statistics there can be a button.
            Spot::Beside if is_done && finger.is_tap() => {
                if !self.phone_click(at, window, cx) {
                    self.phone_close(cx);
                }
            }
            Spot::Question if is_done && finger.is_tap() => {
                self.phone_click(at, window, cx);
            }
            Spot::Picture if is_done && finger.is_tap() => {
                if !video.phone.taps.is_second() && self.phone_click(at, window, cx) {
                    return true;
                }
                let Some(video) = &mut self.video else { return true };
                if video.phone.taps.end(half, now) {
                    // Only the sign of the jump is there then.
                    video.phone.closed = Some((now, video.player.state().paused));
                    video.osd_seek(half == Half::Left, false);
                }
            }
            _ => video.phone.taps.cancel(),
        }
        true
    }

    /// How many buttons are there, without the seek bar. A click goes to all of them, so one of two has to ignore it.
    fn phone_buttons(at: Point<Pixels>, window: &Window) -> usize {
        let screen = Screen::of(window);
        let targets = window.click_targets(Some(at));
        targets.iter().filter(|target| !screen.is_bar(target.bounds)).count()
    }

    /// Presses the button that is there. False if there is none.
    fn phone_click(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let is_there = !window.click_targets(Some(at)).is_empty();
        if is_there {
            if let Some(video) = &mut self.video {
                video.active = Instant::now();
            }
            Self::click_at(at, window, cx);
        }
        is_there
    }

    /// A second finger is down.
    fn phone_stray(&mut self, cx: &mut Context<Self>) {
        let Some(video) = &mut self.video else { return };
        if video.phone_is_seeking() {
            video.seek_hover = None;
        }
        video.phone.stray();
        cx.notify();
    }

    /// Follows a finger that scrolls a list. At its start the list goes down with the finger.
    fn phone_scroll(&mut self, event: &ScrollEvent, window: &Window, cx: &mut Context<Self>) -> bool {
        let screen = Screen::of(window);
        let Some(video) = &mut self.video else { return false };
        video.touch();
        let list = video.phone_list().clone();
        let [is_taken, closes] = video.phone.drawer.scroll(event, &list, &screen);
        if is_taken {
            cx.notify();
        }
        if closes {
            self.phone_close(cx);
        }
        is_taken
    }

    /// Takes every touch on the player, except the ones on a list that scrolls.
    fn phone_touches(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let app = cx.weak_entity();
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hitbox: Hitbox, window, _| {
                let (other, pinched) = (app.clone(), app.clone());
                // Two fingers do nothing here, and only the first one comes as a `TouchDragEvent`.
                window.on_mouse_event(move |_: &PinchEvent, phase, _, cx| {
                    if phase.capture() {
                        let _ = pinched.update(cx, |app, cx| app.phone_stray(cx));
                    }
                });
                window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                    let is_start = event.phase == TouchPhase::Started;
                    if !phase.bubble() || (is_start && !hitbox.is_hovered_at(event.position, window)) {
                        return;
                    }
                    let is_taken = app.update(cx, |app, cx| app.phone_touch(event, window, cx));
                    if is_taken.unwrap_or(false) {
                        cx.stop_propagation();
                        if is_start {
                            window.prevent_default();
                        }
                    }
                });
                window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                    if !phase.capture() {
                        return;
                    }
                    let is_taken = other.update(cx, |app, cx| {
                        let video = app.video.as_ref();
                        let sheet = video.filter(|video| video.phone_sheet().is_some());
                        let is_on_list =
                            sheet.is_some_and(|video| video.phone.drawer.area.get().contains(&event.position));
                        is_on_list && app.phone_scroll(event, window, cx)
                    });
                    if is_taken.unwrap_or(false) {
                        cx.stop_propagation();
                        if event.touch_phase == TouchPhase::Ended {
                            window.stop_touch_momentum();
                        }
                    }
                });
            },
        )
        .absolute()
        .inset_0()
    }

    /// The color of the theme for what is chosen.
    pub(super) fn phone_accent(&self) -> Hsla {
        let accent = self.styles.custom_color("accent").map(Hsla::from);
        let accent = accent.or_else(|| crate::tv::accent(&self.styles));
        accent.unwrap_or(rgb(ACCENT).into())
    }

    /// The same for words on something dark.
    pub(super) fn phone_bright(&self) -> Hsla {
        let accent = self.phone_accent();
        Hsla {
            s: accent.s * 0.85,
            l: accent.l.max(0.62),
            ..accent
        }
    }

    /// Takes the look of a theme for something over the video. The words are white, so a bright ground stays away.
    /// Nothing behind it can be read back for a blur.
    pub(super) fn phone_over<T: Styled>(&self, element: T, look: &'static str, ground: Rgba) -> T {
        let mut element = self.styles.look(element, look);
        let style = element.style();
        style.backdrop_filter = None;
        let color = style.background.as_ref().and_then(|fill| fill.color()?.as_solid());
        if color.is_none_or(|color| color.a < 0.5 || color.l > 0.55) {
            return element.bg(ground).text_color(white());
        }
        element.text_color(white())
    }

    /// The picture of a title on a small card.
    pub(super) fn phone_picture(&self, item: &Item, area: Size<Pixels>, corners: Pixels) -> Div {
        let frame = div()
            .flex_none()
            .w(area.width)
            .h(area.height)
            .rounded(corners)
            .overflow_hidden();
        let frame = frame.relative().bg(white().opacity(0.08));
        match self.picture_url(item, true) {
            Some(url) => self.image_frame(frame, url, false),
            None => frame,
        }
    }

    /// A button that is large enough for a finger.
    pub(super) fn phone_button(&self, screen: &Screen, id: &'static str, icon: Icon, side: f32) -> Stateful<Div> {
        div()
            .id(id)
            .flex_none()
            .size(screen.dp(48.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .child(icon.size(screen.dp(side)))
    }

    /// Everything that lies over a video. `None` where another form of the player is used.
    pub(crate) fn phone_player(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if let Some(song) = self.phone_song(window, cx) {
            return Some(song);
        }
        let video = self.video.as_ref().filter(|video| video.is_on_phone())?;
        let screen = &Screen::of(window);
        let state = video.player.state();
        let now = video.now();
        let picture = video.phone_picture(screen);
        let phone = &video.phone;
        let jump = phone.taps.jump(Instant::now());
        let sheet = video.phone_sheet().filter(|_| !video.asking).zip(now.as_deref());
        let is_seeking = video.phone_is_seeking();
        let is_open = video.controls_visible && sheet.is_none() && phone.level.is_none() && !video.asking;
        let mut parts = vec![self.phone_touches(cx).into_any_element()];
        let is_dark = (is_open && !is_seeking) || !screen.is_upright() && (is_open || sheet.is_some());
        if is_dark || video.asking {
            let shade = div().absolute().bg(black().opacity(0.35));
            let shade = if screen.is_upright() {
                shade
                    .left(picture.left())
                    .top(picture.top())
                    .w(picture.size.width)
                    .h(picture.size.height)
            } else {
                shade.inset_0()
            };
            parts.push(shade.into_any_element());
        }
        if is_open {
            parts.extend(phone_shades(screen));
        }
        #[cfg(target_os = "android")]
        parts.extend(video.subtitles(window));
        if is_open && !is_seeking {
            parts.push(self.phone_head(video, screen, cx));
            parts.push(self.phone_middle(video, now.as_deref(), &state, picture, screen, cx));
            parts.push(self.phone_line_below(video, now.as_deref(), &state, picture, screen, cx));
            if video.phone.is_locked && self.phone_turns_on_picture(picture, screen) {
                let corner = point(picture.right() - screen.dp(48.), picture.bottom() - screen.dp(48.));
                let button = self.phone_turn_button(screen, 23., cx);
                parts.push(button.absolute().left(corner.x).top(corner.y).into_any_element());
            }
        } else if (state.buffering || !state.loaded)
            && sheet.is_none()
            && phone.level.is_none()
            && jump.is_none()
            && !video.asking
        {
            // Only the reason why the video stands still.
            parts.push(self.phone_ring(&state, picture, screen));
        }
        if is_open {
            parts.extend(self.phone_seek_bar(video, &state, screen, cx));
        }
        if video.seek_hover.is_some() && is_open {
            parts.extend(self.phone_preview(video, &state, screen, window, cx));
        }
        if let Some(jump) = jump {
            parts.push(self.phone_jump(video, jump, picture, screen));
        }
        if let Some(level) = phone.level {
            parts.push(phone_sign(level, state.muted, picture, screen));
        }
        // The statistics stay open while the video goes on.
        if video.menu.is_none() && !is_seeking && !video.asking {
            let list = sheet.map(|_| phone.drawer.area.get()).filter(|list| !list.is_empty());
            let beside = list.map_or([None; 2], |list| screen.beside(list, picture));
            parts.extend(self.phone_offers(video, &state, is_open, beside, screen, cx));
        }
        if is_open && !is_seeking && self.plugins.has_blocks("player") {
            let place = div().absolute().left(screen.seek().left());
            let place = place.bottom(screen.size.height - screen.seek().top() + screen.dp(12.));
            parts.push(place.child(self.plugins.slot("player", None, cx)).into_any_element());
        }
        if video.asking {
            parts.push(self.phone_question(picture, screen, cx));
        }
        if let Some((kind, now)) = sheet {
            parts.push(self.phone_sheet(video, kind, now, &state, screen, cx));
        }
        let page = self.styles.look(StyleRefinement::default(), "backgroundContainer");
        let place = div().absolute().inset_0().overflow_hidden().text_color(white());
        let place = place.when_some(page.text.font_family, |d, font| d.font_family(font));
        let app = cx.weak_entity();
        let place = place.when(self.phone_wants_pictures(), |d| {
            d.on_children_prepainted(move |_, _, cx| {
                let _ = app.update(cx, |app, cx| app.load_ahead(cx));
            })
        });
        Some(place.children(parts).into_any_element())
    }

    /// The name of the title. In a group it says which one.
    fn phone_head(&self, video: &Video, screen: &Screen, cx: &mut Context<Self>) -> AnyElement {
        let [title, detail] = video.osd_words();
        let group = self.group.as_ref().filter(|_| video.sync.is_some());
        let group = group.map(|group| group.name.clone());
        let detail: Vec<_> = [Some(detail), group]
            .into_iter()
            .flatten()
            .filter(|text| !text.is_empty())
            .collect();
        let at = screen.head();
        let back = self.phone_button(
            screen,
            "back",
            Icon::new(IconName::ArrowLeft),
            if screen.is_tablet() { 26. } else { 24. },
        );
        let back = back.on_click(cx.listener(|app, _, window, cx| app.phone_press("back", window, cx)));
        let line = |size: Pixels| div().truncate().text_size(size).line_height(size * 1.35);
        let title = line(screen.pick(16., 19.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(title);
        let title = self.styles.look(title, TITLE).text_color(white());
        let detail = (!detail.is_empty()).then(|| line(screen.pick(13., 15.)).opacity(0.72).child(detail.join(" | ")));
        div()
            .absolute()
            .left(at.x)
            .right(at.x)
            .top(at.y)
            .h(screen.dp(48.))
            .flex()
            .items_center()
            .gap(screen.pick(4., 8.))
            .child(back)
            .child(div().flex_1().min_w_0().child(title).children(detail))
            .into_any_element()
    }

    /// The buttons on the picture. A button that has nothing to do leaves its place empty, so pause is in the middle.
    fn phone_middle(
        &self,
        video: &Video,
        now: Option<&NowPlaying>,
        state: &State,
        picture: Bounds<Pixels>,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (buttons, sum) = self.phone_step_buttons(video, now, state, false, screen, cx);
        let most = screen.pick(if screen.is_upright() { 12. } else { 40. }, 56.);
        let gap = ((screen.size.width - screen.side() * 2. - sum) / 4.).clamp(px(0.), most);
        div()
            .absolute()
            .left_0()
            .right_0()
            .top(phone_center(picture, screen) - screen.pick(72., 88.) / 2.)
            .flex()
            .items_center()
            .justify_center()
            .gap(gap)
            .children(buttons)
            .into_any_element()
    }

    /// The buttons that go somewhere, and how wide all of them are. The one in the middle is white on the page of a song.
    pub(super) fn phone_step_buttons(
        &self,
        video: &Video,
        now: Option<&NowPlaying>,
        state: &State,
        is_song: bool,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> (Vec<AnyElement>, Pixels) {
        let steps = video.osd_steps(now, state);
        let playback = &self.store.get().playback;
        let places = MIDDLE.map(|(key, [phone, tablet])| (key, screen.pick(phone, tablet)));
        let large = screen.pick(72., 88.);
        let buttons = places.map(|(key, side)| {
            let place = div().flex_none().size(side);
            if !steps.contains(&key) {
                return place.into_any_element();
            }
            let icon = step_icon(key, state.paused);
            let icon = match key {
                "left" | "right" => {
                    let seconds = if key == "left" {
                        playback.seek_back
                    } else {
                        playback.seek_forward
                    };
                    jump_icon(icon, seconds, screen.pick(40., 48.) / screen.rem).into_any_element()
                }
                "space" => filled(icon, "stroke-width=\"1\"")
                    .size(screen.pick(34., 42.))
                    .into_any_element(),
                _ => filled(icon, "stroke-width=\"2\"")
                    .size(screen.pick(26., 30.))
                    .into_any_element(),
            };
            let button = place
                .id(key)
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer();
            let button = button.when(key == "space", |d| {
                let (ground, ring) = if is_song {
                    (white(), black().opacity(0.5))
                } else {
                    (black().opacity(0.45), white())
                };
                d.rounded_full()
                    .bg(ground)
                    .when(is_song, |d| d.text_color(rgb(0x111111)))
                    .children(phone_progress(state, large, ring))
            });
            button
                .role(Role::Button)
                .aria_label(step_label(key, state.paused, playback))
                .child(icon)
                .on_click(cx.listener(move |app, _, window, cx| app.phone_press(key, window, cx)))
                .into_any_element()
        });
        let sum = places.iter().fold(px(0.), |sum, (_, side)| sum + *side);
        (buttons.into(), sum)
    }

    /// The ring of the pause button alone.
    fn phone_ring(&self, state: &State, picture: Bounds<Pixels>, screen: &Screen) -> AnyElement {
        let side = screen.pick(72., 88.);
        let ring = div().size(side).rounded_full().bg(black().opacity(0.45));
        let place = div()
            .absolute()
            .left_0()
            .right_0()
            .top(phone_center(picture, screen) - side / 2.);
        let place = place.flex().justify_center();
        place
            .child(ring.children(phone_progress(state, side, white())))
            .into_any_element()
    }

    /// The button is on the picture if the lines are not there.
    fn phone_turns_on_picture(&self, picture: Bounds<Pixels>, screen: &Screen) -> bool {
        screen.is_upright() && picture.bottom() <= screen.grip().top()
    }

    fn phone_turn_button(&self, screen: &Screen, side: f32, cx: &mut Context<Self>) -> Stateful<Div> {
        let icon = if screen.is_upright() {
            IconName::Maximize
        } else {
            IconName::Minimize
        };
        let button = self.phone_button(screen, "turn", Icon::new(icon), side);
        button.on_click(cx.listener(|app, _, window, cx| app.phone_turn(window, cx)))
    }

    /// The chapter with the ones before and after it, and the buttons for the lists.
    fn phone_line_below(
        &self,
        video: &Video,
        now: Option<&NowPlaying>,
        state: &State,
        picture: Bounds<Pixels>,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_tablet = screen.is_tablet();
        let area = screen.line();
        let chapters = video.has_menu("Chapters", now, state).then(|| video.chapters());
        // The video does not always stop exactly at the start of a chapter.
        let name = chapters.map(|chapters| phone_chapter(&chapters, video.osd_position(state) + 0.05));
        let chapter = name.map(|name| {
            let [before, list, after] = CHAPTER;
            let arrow = |key: &'static str, icon: IconName| {
                let arrow = self.phone_button(screen, key, Icon::new(icon), if is_tablet { 24. } else { 22. });
                arrow.on_click(cx.listener(move |app, _, window, cx| app.phone_press(key, window, cx)))
            };
            let name = div()
                .id(list)
                .h(screen.dp(48.))
                .min_w(screen.dp(28.))
                .flex()
                .items_center()
                .cursor_pointer()
                .text_size(screen.pick(14., 16.))
                .font_weight(FontWeight::MEDIUM)
                .child(div().min_w_0().truncate().child(name))
                .on_click(cx.listener(|app, event: &ClickEvent, window, cx| {
                    // The arrows reach over its ends.
                    if Self::phone_buttons(event.position(), window) < 2 {
                        app.phone_open(list, window, cx);
                    }
                }));
            [
                arrow(before, IconName::ChevronLeft).mr(screen.dp(-10.)),
                name,
                arrow(after, IconName::ChevronRight).ml(screen.dp(-10.)),
            ]
        });
        let lists = LISTS.into_iter().filter(|kind| video.has_menu(kind, now, state));
        let lists = lists.map(|kind| {
            let icon = Icon::new(menu_face(kind).1);
            let button = self.phone_button(screen, kind, icon, if is_tablet { 26. } else { 24. });
            let button = button.when(is_tablet, |d| d.w(screen.dp(56.)));
            button
                .on_click(cx.listener(move |app, _, window, cx| app.phone_open(kind, window, cx)))
                .into_any_element()
        });
        let lists: Vec<_> = lists.collect();
        let turn = (video.phone.is_locked && !self.phone_turns_on_picture(picture, screen)).then(|| {
            let button = self.phone_turn_button(screen, if is_tablet { 26. } else { 24. }, cx);
            button.when(is_tablet, |d| d.w(screen.dp(56.)))
        });
        div()
            .absolute()
            .left(area.left())
            .top(area.top())
            .w(area.size.width)
            .h(area.size.height)
            .flex()
            .items_center()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .children(chapter.into_iter().flatten()),
            )
            .children(lists)
            .children(turn)
            .into_any_element()
    }

    /// The seek bar with a gap at the start of every chapter. A gamepad can select it.
    fn phone_seek_bar(
        &self,
        video: &Video,
        state: &State,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let total = video.osd_total(state)?;
        let is_down = video.phone_is_seeking();
        let area = screen.seek();
        let grip = screen.grip();
        let width = area.size.width;
        let played = match video.seek_hover.filter(|_| is_down) {
            Some(ratio) => ratio,
            None => (video.osd_position(state) / total).clamp(0., 1.) as f32,
        };
        let here = (state.cached_until.unwrap_or_default() / total).clamp(0., 1.) as f32;
        let chapters = video.chapters();
        let starts = chapters.iter().map(|(start, _)| (start / total) as f32);
        let height = match (is_down, screen.is_tablet()) {
            (true, _) => screen.dp(5.),
            (false, true) => screen.dp(4.),
            (false, false) => screen.dp(3.5),
        };
        let gap = screen.pick(2.5, 3.);
        let middle = area.center().y - grip.top();
        let pieces = pieces(starts).into_iter().map(|[from, to]| {
            let end = if to < 1. { gap } else { px(0.) };
            let long = (width * (to - from) - end).max(px(1.));
            let part = |until: f32| width * ((until - from).clamp(0., to - from));
            let fill = |until: f32| {
                let fill = div().absolute().left_0().top_0().h_full().w(part(until).min(long));
                fill.rounded_full()
            };
            div()
                .absolute()
                .left(area.left() + width * from)
                .top(middle - height / 2.)
                .w(long)
                .h(height)
                .rounded_full()
                .bg(white().opacity(0.28))
                .child(fill(here).bg(white().opacity(0.28)))
                .child(fill(played).bg(self.phone_accent()))
        });
        let knob = if is_down { screen.dp(20.) } else { screen.pick(14., 16.) };
        let knob = div()
            .absolute()
            .left(area.left() + width * played - knob / 2.)
            .top(middle - knob / 2.)
            .size(knob)
            .rounded_full()
            .bg(self.phone_accent());
        let bar = div()
            .id("seek")
            .absolute()
            .left_0()
            .top(grip.top())
            .w_full()
            .h(grip.size.height)
            .children(pieces.collect::<Vec<_>>())
            .child(knob);
        let bar = bar.on_click(cx.listener(move |app, event: &ClickEvent, window, cx| {
            // A button can reach into the bar.
            if Self::phone_buttons(event.position(), window) > 0 {
                return;
            }
            let ratio = Screen::of(window).ratio(event.position().x);
            if let Some(video) = &mut app.video {
                video.seek(total * f64::from(ratio));
                cx.notify();
            }
        }));
        Some(bar.into_any_element())
    }

    /// The preview picture above the finger, with the time and the chapter there.
    fn phone_preview(
        &self,
        video: &Video,
        state: &State,
        screen: &Screen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let total = video.osd_total(state)?;
        let ratio = video.seek_hover?;
        let time = total * f64::from(ratio);
        let side = |side: f32| screen.dp(side);
        let area = screen.seek();
        let wide = side(224.);
        let picture = video.preview.as_ref().map(|tile| {
            let inner = wide - side(4.);
            let frame = div()
                .w(wide)
                .rounded(side(8.))
                .border(side(2.))
                .border_color(white())
                .bg(black());
            let frame = frame.overflow_hidden().mb(side(8.));
            let height = inner * (tile.height as f32 / tile.width.max(1) as f32);
            let shown = video.preview_picture(inner, window, cx);
            frame.child(
                div()
                    .w_full()
                    .h(height)
                    .rounded(side(6.))
                    .overflow_hidden()
                    .children(shown),
            )
        });
        let chapters = video.chapters();
        let name = chapter_name(&chapters, time + 0.05).filter(|_| chapters.len() > 1);
        let line = |size: f32, height: f32| div().text_center().text_size(side(size)).line_height(side(height));
        let time = line(20., 22.).font_weight(FontWeight::BOLD).child(timestamp(time));
        let name = name.map(|name| line(14., 19.).font_weight(FontWeight::MEDIUM).truncate().child(name));
        let x = area.left() + area.size.width * ratio - wide / 2.;
        let edge = side(8.) + screen.side();
        let last = (screen.size.width - wide - edge).max(edge);
        let place = div().absolute().left(x.clamp(edge, last)).w(wide);
        let place = place.bottom(screen.size.height - area.top() + side(13.));
        Some(place.children(picture).child(time).children(name).into_any_element())
    }

    /// The half of the picture that was tapped twice.
    fn phone_jump(&self, video: &Video, jump: Jump, picture: Bounds<Pixels>, screen: &Screen) -> AnyElement {
        let is_back = jump.half == Half::Left;
        let playback = &video.store.get().playback;
        let seconds = if is_back {
            playback.seek_back
        } else {
            playback.seek_forward
        };
        let area = if screen.is_upright() {
            picture
        } else {
            Bounds::new(Point::default(), screen.size)
        };
        let half = area.size.width / 2.;
        let round = area.size.height / 2.;
        let arrows = [0.35, 0.65, 1.].map(|strength| {
            let arrow = filled(IconName::Play, "stroke-width=\"2\"").size(screen.dp(18.));
            let arrow = arrow.when(is_back, |icon| icon.rotate(radians(std::f32::consts::PI)));
            div().opacity(strength).child(arrow)
        });
        let words = seconds * f64::from(jump.count);
        let words = plural!("%{count} second", "%{count} seconds", count = words);
        let arrows = div().flex().when(is_back, |d| d.flex_row_reverse()).children(arrows);
        div()
            .absolute()
            .top(area.top())
            .left(if is_back { area.left() } else { area.left() + half })
            .w(half)
            .h(area.size.height)
            .bg(white().opacity(0.2))
            .map(|d| match is_back {
                true => d.rounded_tr(round).rounded_br(round),
                false => d.rounded_tl(round).rounded_bl(round),
            })
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(screen.dp(6.))
            .child(arrows)
            .child(
                div()
                    .text_size(screen.dp(15.))
                    .line_height(screen.dp(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(words),
            )
            .into_any_element()
    }

    /// The button that skips, the card of the next episode and a message, at the right side above the two lines.
    pub(super) fn phone_offers(
        &self,
        video: &Video,
        state: &State,
        is_open: bool,
        beside: [Option<Pixels>; 2],
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let side = |side: f32| screen.dp(side);
        let button = |id: &'static str, look: &'static str, ground: Rgba| {
            let button = div()
                .id(id)
                .h(side(48.))
                .px(side(20.))
                .flex()
                .items_center()
                .justify_center();
            let button = self.phone_over(button.rounded(side(24.)), look, ground);
            let button = button.gap(side(10.)).text_size(side(15.)).line_height(side(20.));
            button
                .cursor_pointer()
                .font_weight(FontWeight::SEMIBOLD)
                .whitespace_nowrap()
        };
        let skip = video.skip_label().map(|label| {
            let icon = filled(IconName::SkipForward, "stroke-width=\"2\"").size(side(20.));
            let skip = button("skip", SKIP, rgb(FILL)).child(label).child(icon);
            skip.on_click(cx.listener(|app, _, window, cx| app.phone_offer(Offer::Skip, window, cx)))
        });
        // On its side there is no room for the card and the controls.
        let next = video.next.as_ref().filter(|_| !is_open || screen.is_upright());
        let next = next.map(|next| {
            let left = (state.duration.unwrap_or_default() - state.position).max(0.).ceil();
            let words = div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(side(13.))
                        .line_height(side(17.5))
                        .opacity(0.6)
                        .child(t!("Next episode in %{seconds} s", seconds = left)),
                )
                .child(
                    div()
                        .mt(side(2.))
                        .truncate()
                        .text_size(side(15.))
                        .line_height(side(20.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(episode_title(next)),
                );
            let picture = self.phone_picture(next, size(side(112.), side(63.)), side(8.));
            let hide = button("dismiss-next", HIDE, rgba(0xffffff1f))
                .flex_1()
                .child(t!("Hide"));
            let hide = hide.on_click(cx.listener(|app, _, window, cx| app.phone_offer(Offer::Hide, window, cx)));
            let icon = filled(IconName::Play, "stroke-width=\"2\"").size(side(18.));
            let play = button("play-next", PLAY, rgb(FILL))
                .flex_1()
                .child(icon)
                .child(t!("Play now"));
            let play = play.on_click(cx.listener(|app, _, window, cx| app.phone_offer(Offer::PlayNext, window, cx)));
            self.phone_over(div(), CARD, rgb(0x1e1f22))
                .w(side(328.))
                .max_w_full()
                .rounded(side(16.))
                .p(side(12.))
                .child(div().flex().items_center().gap(side(12.)).child(picture).child(words))
                .child(div().mt(side(12.)).flex().gap(side(8.)).child(hide).child(play))
        });
        let message = video.notice.as_ref().map(|(_, text)| {
            div()
                .max_w(side(400.))
                .rounded(side(12.))
                .px(side(16.))
                .py(side(12.))
                .bg(rgb(0x1e1f22))
                .text_size(side(14.))
                .line_height(side(19.))
                .child(text.clone())
        });
        if skip.is_none() && next.is_none() && message.is_none() {
            return None;
        }
        let above = screen.size.height - screen.seek().top() + side(12.);
        let bottom = if next.is_some() && !is_open {
            side(if screen.is_upright() { 40. } else { 20. })
        } else {
            above
        };
        let edge = side(if screen.is_upright() { 16. } else { 12. }) + screen.side();
        let [right, lifted] = beside;
        Some(
            div()
                .absolute()
                .left(edge)
                .right(right.unwrap_or(edge))
                .bottom(lifted.unwrap_or(bottom))
                .flex()
                .flex_col()
                .items_end()
                .gap(side(12.))
                .children(message)
                .children(skip)
                .children(next)
                .into_any_element(),
        )
    }

    fn phone_offer(&mut self, offer: Offer, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(video) = &mut self.video {
            video.take_offer(offer, window);
            // Nobody has asked for the controls.
            video.phone.closed = Some((Instant::now(), video.player.state().paused));
            cx.notify();
        }
    }

    /// "Still watching?", below the picture or in the middle.
    pub(super) fn phone_question(
        &self,
        picture: Bounds<Pixels>,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        const LOOK: &str = "dialogContainer > focuscontainer dialog";
        let side = |side: f32| screen.dp(side);
        let button = |key: &'static str, name: &'static str, ground: Rgba| {
            let button = div().id(key).flex_1().h(side(48.)).rounded(side(24.)).bg(ground);
            let button = button.flex().items_center().justify_center().cursor_pointer();
            let button = button
                .text_size(side(15.))
                .line_height(side(20.))
                .font_weight(FontWeight::SEMIBOLD);
            button
                .child(name)
                .on_click(cx.listener(move |app, _, window, cx| app.phone_press(key, window, cx)))
        };
        let card = self.phone_over(div(), LOOK, rgb(0x1e1f22));
        let card = card
            .w(side(328.))
            .max_w_full()
            .rounded(side(16.))
            .px(side(16.))
            .pt(side(20.))
            .pb(side(16.))
            .child(
                div()
                    .text_center()
                    .text_size(side(18.))
                    .line_height(side(24.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t!("Still watching?")),
            )
            .child(
                div()
                    .mt(side(18.))
                    .flex()
                    .gap(side(8.))
                    .child(button("stop", t!("Stop"), rgba(0xffffff1f)))
                    .child(button("space", t!("Continue"), rgb(FILL))),
            );
        let below = picture.bottom() + side(29.);
        let place = div()
            .absolute()
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .px(side(16.));
        let fits = screen.is_upright() && screen.size.height - below > side(150.);
        let place = if fits {
            place.top(below)
        } else {
            place.top_0().bottom_0().items_center()
        };
        place.child(card).into_any_element()
    }
}

/// What stands between the arrows for the chapters. A video can begin before its first one.
fn phone_chapter(chapters: &[(f64, String)], position: f64) -> String {
    chapter_name(chapters, position).unwrap_or_else(|| menu_face(CHAPTER[1]).0.to_owned())
}

/// The parts of the seek bar between the starts of the chapters.
pub(super) fn pieces(starts: impl Iterator<Item = f32>) -> Vec<[f32; 2]> {
    let mut edges = vec![0.];
    for start in starts.filter(|start| *start < 1.) {
        if edges.last().is_some_and(|last| start > *last) {
            edges.push(start);
        }
    }
    edges.push(1.);
    edges.windows(2).map(|edge| [edge[0], edge[1]]).collect()
}

/// The middle of the buttons on the picture. On its side they are a little higher, because the lines are below them.
fn phone_center(picture: Bounds<Pixels>, screen: &Screen) -> Pixels {
    let above = if screen.is_upright() {
        px(0.)
    } else {
        screen.pick(8., 12.)
    };
    picture.center().y - above
}

/// The ring around the pause button while the video loads.
pub(super) fn phone_progress(state: &State, side: Pixels, color: Hsla) -> Option<Div> {
    if state.loaded && !state.buffering {
        return None;
    }
    let ring = ProgressCircle::new("loading").color(color).size(side);
    let ring = if state.loaded {
        ring.value(state.buffer_percent as f32)
    } else {
        ring.loading(true)
    };
    Some(div().absolute().top_0().left_0().child(ring))
}

/// The dark parts behind the controls. A gradient has two colors only.
pub(super) fn phone_shades(screen: &Screen) -> [AnyElement; 2] {
    let shade = |angle: f32, dark: f32, height: Pixels| {
        let stops = [(dark, 0.), (0., 1.)].map(|(dark, at)| linear_color_stop(black().opacity(dark), at));
        let shade = div().absolute().left_0().right_0().h(height);
        shade.bg(linear_gradient(angle, stops[0], stops[1]))
    };
    let above = shade(180., 0.75, screen.pick(110., 130.)).top_0();
    let below = shade(0., 0.85, screen.pick(150., 200.)).bottom_0();
    [above.into_any_element(), below.into_any_element()]
}

/// The value that a slide has reached.
fn phone_sign(level: Level, is_muted: bool, picture: Bounds<Pixels>, screen: &Screen) -> AnyElement {
    let side = |side: f32| screen.dp(side);
    let icon = match level.half {
        Half::Left => IconName::Sun,
        Half::Right if is_muted || level.value <= 0. => IconName::VolumeX,
        Half::Right => IconName::Volume2,
    };
    let bar = div().w(side(110.)).h(side(4.)).rounded_full().bg(white().opacity(0.3));
    let bar = bar.child(
        div()
            .h_full()
            .w(relative(level.value.min(1.)))
            .rounded_full()
            .bg(white()),
    );
    let value = div().w(side(42.)).text_right().font_weight(FontWeight::SEMIBOLD);
    let value = value.child(percent((level.value * 100.).round()));
    let sign = div()
        .h(side(44.))
        .px(side(18.))
        .rounded_full()
        .bg(black().opacity(0.8))
        .flex()
        .items_center()
        .gap(side(12.))
        .text_size(side(14.))
        .line_height(side(19.))
        .child(Icon::new(icon).size(side(22.)))
        .child(bar)
        .child(value);
    let top = picture.top().max(screen.safe.top) + side(if screen.is_upright() { 16. } else { 20. });
    let place = div().absolute().left_0().right_0().top(top).flex().justify_center();
    place.child(sign).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{
        CHAPTER, Controls, Finger, Half, LISTS, Level, MIDDLE, Spot, loudness, phone_center, phone_chapter, pieces,
        spot, volumes,
    };
    use crate::{
        phone::Screen,
        player::{BUTTONS, MENUS, NOT_ON_PHONES, WordsAt, steps},
    };
    use gpui_kit::{Bounds, Edges, Pixels, Point, point, px, size};
    use std::time::Instant;

    /// A phone with its camera hole at the top, and at the left when it lies on its side.
    fn upright() -> Screen {
        let safe = Edges {
            top: px(32.),
            ..Default::default()
        };
        Screen::new(size(px(360.), px(780.)), safe, px(16.))
    }

    fn on_its_side() -> Screen {
        let safe = Edges {
            left: px(32.),
            ..Default::default()
        };
        Screen::new(size(px(780.), px(360.)), safe, px(16.))
    }

    fn tablet() -> Screen {
        Screen::new(size(px(1280.), px(800.)), Edges::default(), px(16.))
    }

    fn picture(screen: &Screen, sheet: Option<Pixels>, shape: f32) -> Bounds<Pixels> {
        let area = size(screen.size.width, screen.size.width / shape);
        let middle = point(screen.size.width / 2., screen.middle(area.height, sheet));
        Bounds::centered_at(middle, area)
    }

    /// Everything that the player of the desktop can do, and where a phone has it.
    #[test]
    fn no_control_is_lost_on_a_phone() {
        // `hidden` has these besides the menus that are nowhere else.
        let is_elsewhere = |kind: &&str| LISTS.contains(kind) || CHAPTER.contains(kind) || NOT_ON_PHONES.contains(kind);
        let dots = MENUS.into_iter().filter(|kind| !is_elsewhere(kind));
        let dots = dots.chain(["backspace", "decoder", "i"]);
        let shown: Vec<_> = MIDDLE
            .iter()
            .map(|(key, _)| *key)
            .chain(CHAPTER)
            .chain(LISTS)
            .chain(dots)
            .collect();
        for key in steps(true, true, true).into_iter().chain(BUTTONS).chain(MENUS) {
            // A phone has no windows, and a song has the page of the desktop.
            let is_gone = NOT_ON_PHONES.contains(&key) || matches!(key, "f" | "favorite");
            let places = shown.iter().filter(|other| **other == key).count();
            assert_eq!(places, usize::from(!is_gone), "{key}");
        }
    }

    #[test]
    fn everything_is_where_the_design_has_it() {
        let at = |x: f32, y: f32| point(px(x), px(y));
        let places = |screen: Screen| [screen.head(), screen.seek().origin, screen.line().origin];
        assert_eq!(places(upright()), [at(4., 32.), at(16., 680.), at(4., 712.)]);
        assert_eq!(places(on_its_side()), [at(32., 6.), at(44., 272.), at(32., 300.)]);
        assert_eq!(places(tablet()), [at(12., 48.), at(24., 672.), at(12., 702.)]);
        let window = |screen: Screen| Bounds::new(Point::default(), screen.size);
        assert_eq!(phone_center(picture(&upright(), None, 16. / 9.), &upright()), px(390.));
        assert_eq!(phone_center(window(on_its_side()), &on_its_side()), px(172.));
        assert_eq!(phone_center(window(tablet()), &tablet()), px(388.));
    }

    #[test]
    fn a_finger_finds_the_seek_bar_and_no_button() {
        for screen in [upright(), on_its_side(), tablet()] {
            let grip = screen.grip();
            assert_eq!(grip.size.height, px(48.));
            assert!(grip.contains(&screen.seek().center()));
            assert!(!grip.intersects(&screen.line()));
            let bar = screen.seek();
            assert_eq!(
                [bar.left() - px(20.), bar.center().x, bar.right() + px(9.)].map(|x| screen.ratio(x)),
                [0., 0.5, 1.]
            );
        }
    }

    #[test]
    fn a_button_wins_over_the_seek_bar_and_a_question_over_a_list() {
        assert_eq!(spot(false, None, None, false), Spot::Picture);
        assert_eq!(spot(false, None, Some(7), false), Spot::Bar(7));
        assert_eq!(spot(false, None, Some(7), true), Spot::Picture);
        for list in [Spot::Lines, Spot::Sheet, Spot::Beside] {
            assert_eq!(spot(false, Some(list), None, true), list);
            assert_eq!(spot(true, Some(list), None, false), Spot::Question);
        }
        for screen in [upright(), on_its_side(), tablet()] {
            assert!(screen.is_bar(screen.grip()));
            // "Skip" stands 12 dp above the bar, and a finger holds the bar higher than that.
            let above = screen.seek().top() - screen.dp(12.);
            let skip = Bounds::new(point(px(200.), above - screen.dp(48.)), size(px(130.), screen.dp(48.)));
            assert!(skip.intersects(&screen.grip()) && !screen.is_bar(skip));
        }
    }

    #[test]
    fn offers_stand_next_to_the_statistics() {
        let at = |x: f32, y: f32, wide: f32, high: f32| Bounds::new(point(px(x), px(y)), size(px(wide), px(high)));
        // At the left of the list.
        let screen = on_its_side();
        let beside = screen.beside(at(428., 20., 340., 340.), at(70., 0., 640., 360.));
        assert_eq!(beside, [Some(px(364.)), None]);
        // On the picture, so that the words below it can be read.
        let picture = at(0., 32., 360., 202.);
        let beside = |top: f32| upright().beside(at(0., top, 360., 780. - top), picture);
        assert_eq!(beside(290.), [None, Some(px(558.))]);
        // Half a screen is so low that the list covers a part of the picture.
        assert_eq!(beside(200.), [None, Some(px(592.))]);
    }

    /// Controls with a finger that is down, and what it has done so far.
    fn held(spot: Spot) -> Controls {
        let level = Level {
            half: Half::Left,
            value: 0.5,
        };
        let mut controls = Controls::default();
        controls.finger = Some((spot, Finger::new(point(px(100.), px(300.)), false)));
        controls.level = Some(level);
        controls.drawer.pulled = px(80.);
        controls.taps.begin(Half::Left, Instant::now());
        controls.taps.end(Half::Left, Instant::now());
        controls.taps.begin(Half::Left, Instant::now());
        controls
    }

    #[test]
    fn a_finger_ends_with_the_video() {
        let mut controls = held(Spot::Picture);
        assert!(controls.taps.is_second());
        controls.forget();
        assert!(controls.finger.is_none() && controls.level.is_none() && !controls.taps.is_second());
        assert_eq!(controls.drawer.pulled, px(0.));
        // Even the first tap is gone, so nothing opens later.
        assert!(!controls.taps.is_alone(Instant::now() + super::VISIBLE));
    }

    #[test]
    fn two_fingers_do_nothing() {
        for spot in [Spot::Picture, Spot::Bar(7), Spot::Sheet, Spot::Beside, Spot::Question] {
            let mut controls = held(spot);
            controls.stray();
            assert!(controls.level.is_none() && !controls.taps.is_second() && controls.drawer.pulled == px(0.));
            let (spot, finger) = controls.finger.as_ref().unwrap();
            assert!(*spot == Spot::Picture && !finger.is_tap() && !finger.is_slide());
        }
        // A list that scrolls has its fingers for itself.
        let mut controls = Controls::default();
        controls.drawer.pulled = px(20.);
        controls.stray();
        assert_eq!(controls.drawer.pulled, px(20.));
    }

    #[test]
    fn the_seek_bar_of_one_title_does_not_move_the_next() {
        let controls = held(Spot::Bar(7));
        assert!(!controls.holds_old_bar(Some(7)));
        assert!(controls.holds_old_bar(Some(8)) && controls.holds_old_bar(None));
        assert!(!held(Spot::Picture).holds_old_bar(Some(8)));
    }

    #[test]
    fn a_video_can_begin_before_its_first_chapter() {
        let chapters = [(10., "One".to_owned()), (40., "Two".to_owned())];
        let name = |position| phone_chapter(&chapters, position);
        assert_eq!([name(0.), name(10.), name(50.)], ["Chapters", "One", "Two"]);
    }

    #[test]
    fn an_open_list_moves_the_picture_up() {
        let screen = upright();
        let film = |sheet: Option<f32>| picture(&screen, sheet.map(px), 16. / 9.);
        assert_eq!(film(None).center().y, px(390.));
        let above = film(Some(352.));
        assert!(above.top() > px(70.) && above.bottom() < px(352.), "{above:?}");
        // The camera hole stays free, also when the list is long.
        assert_eq!(film(Some(200.)).top(), px(32.));
        // A small list leaves it where it is.
        assert_eq!(film(Some(900.)).center().y, px(390.));
        assert!(screen.most(film(None).size.height) + film(None).size.height < px(780.));
    }

    #[test]
    fn words_stand_below_a_picture_that_leaves_room() {
        let has_room = |screen: Screen, shape: f32| screen.has_room_for_words(picture(&screen, None, shape));
        assert!(has_room(upright(), 16. / 9.));
        assert!(has_room(upright(), 4. / 3.));
        // A video of a phone fills the screen, and half a screen is too low.
        assert!(!has_room(upright(), 9. / 16.));
        assert!(!has_room(
            Screen {
                size: size(px(360.), px(390.)),
                ..upright()
            },
            16. / 9.
        ));
        assert!(!has_room(on_its_side(), 16. / 9.));
    }

    #[test]
    fn words_go_with_the_picture() {
        let words = |sheet: Option<f32>| {
            let picture = picture(&upright(), sheet.map(px), 16. / 9.);
            (picture, upright().words_next_to(picture))
        };
        let (picture, places) = words(None);
        let [below, above] = [picture.bottom() + px(12.), picture.top() - px(12.)];
        assert_eq!(places, [WordsAt::Below(below), WordsAt::Above(above)]);
        let (picture, places) = words(Some(300.));
        let [below, above] = [picture.bottom() + px(4.), picture.top() + px(4.)];
        assert_eq!(places, [WordsAt::Below(below), WordsAt::Below(above)]);
        // They have the same size when the phone is turned, and are not larger than on paper on a tablet.
        assert_eq!(
            [upright().words(), on_its_side().words(), tablet().words()],
            [360., 360., 505.].map(px)
        );
    }

    #[test]
    fn a_narrow_window_makes_everything_smaller() {
        let screen = Screen::new(size(px(240.), px(780.)), Edges::default(), px(16.));
        let sum: f32 = MIDDLE.iter().map(|(_, [phone, _])| phone).sum();
        assert!(screen.dp(sum) <= px(240.));
        let screen = Screen::new(size(px(360.), px(780.)), Edges::default(), px(32.));
        assert!(screen.dp(sum) <= px(360.));
    }

    #[test]
    fn the_sound_goes_on_above_the_end_of_the_phone() {
        assert_eq!(volumes(0.45), (0.45, 100.));
        assert_eq!(volumes(1.), (1., 100.));
        assert_eq!(volumes(1.3), (1., 130.));
        for level in [0., 0.45, 1., 1.12, 1.3] {
            let (phone, mpv) = volumes(level);
            assert!((loudness(phone, mpv) - level).abs() < 0.001, "{level}");
        }
        // Another device has made only the video quieter.
        assert_eq!(loudness(0.5, 40.), 0.2);
    }

    #[test]
    fn the_bar_has_a_part_for_every_chapter() {
        assert_eq!(pieces([].into_iter()), [[0., 1.]]);
        assert_eq!(
            pieces([0., 0.25, 0.5].into_iter()),
            [[0., 0.25], [0.25, 0.5], [0.5, 1.]]
        );
        // Chapters of another version can be behind the end.
        assert_eq!(pieces([0.5, 0.5, 1.2].into_iter()), [[0., 0.5], [0.5, 1.]]);
    }
}
