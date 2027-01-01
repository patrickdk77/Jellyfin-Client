//! The frame of every page: the five places, the line at the top, and what stands above the places.

use super::{
    Screen,
    card::Drawn,
    choices::{Ask, Choices, Color},
    device,
    episodes::Season,
    facts::Topic,
    field,
    form::{Form, Paper, act},
    home::Spot,
    is_phone,
    letters::Slide,
    library,
    menu::Subject,
    music::Music,
    parts::{Look, Under, skin, with_font, words},
    playlists::Editing,
    plugins::Slides,
    rows::Grip,
    settings::Opened,
    sheet::Drawer,
    sign_in::SignIn,
    takes::List,
    title::Kept,
    tracks::Track,
};
use crate::{
    Desktop, Item, Visited,
    browse::{self, Page},
    look::{self, Part},
};
use gpui_kit::{assets::IconName, component::Icon, prelude::*, *};
use jfc_text::{t, texts};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

/// The line at the top, and the bar at the bottom without what the system needs, in dp.
const LINE: f32 = 48.;
const TABLET_LINE: f32 = 56.;
pub(super) const BAR: f32 = 56.;
/// The space that the rail leaves at the left for the camera, and how wide a place is in it, in dp.
const HOLE: f32 = 20.;
const PLACE: f32 = 56.;
/// The line at the top is never left half way.
const RESTS: Duration = Duration::from_millis(250);
const SETTLES: Duration = Duration::from_millis(160);
/// How long a message stays that is no error, and the time for each of its letters if that is longer.
const TOAST: Duration = Duration::from_secs(5);
const LETTER: Duration = Duration::from_millis(80);
/// How long Enter has to be down on a card to open its menu.
const HOLD: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Place {
    #[default]
    Home,
    Libraries,
    Search,
    Live,
    Account,
}

impl Place {
    pub(super) const ALL: [Self; 5] = [Self::Home, Self::Libraries, Self::Search, Self::Live, Self::Account];

    /// The place that has this page as its first one.
    fn of(page: &Page) -> Option<Self> {
        match page {
            Page::Home => Some(Self::Home),
            Page::Libraries => Some(Self::Libraries),
            Page::Search(_) => Some(Self::Search),
            Page::LiveTv => Some(Self::Live),
            Page::Account => Some(Self::Account),
            _ => None,
        }
    }

    fn page(self) -> Page {
        match self {
            Self::Home => Page::Home,
            Self::Libraries => Page::Libraries,
            Self::Search => Page::Search(String::new()),
            Self::Live => Page::LiveTv,
            Self::Account => Page::Account,
        }
    }

    /// Its name in English, and its sign.
    pub(super) fn face(self) -> (&'static str, IconName) {
        match self {
            Self::Home => (texts!("Home"), IconName::House),
            Self::Libraries => (texts!("Libraries"), IconName::LibraryBig),
            Self::Search => (texts!("Search"), IconName::Search),
            Self::Live => (texts!("Live TV"), IconName::RadioTower),
            // It has the picture of the user.
            Self::Account => (texts!("Account"), IconName::CircleUser),
        }
    }

    /// The places that a user has. Without the server only the downloads are there, in the place of the libraries.
    pub(super) fn shown(is_away: bool, has_live: bool) -> Vec<Self> {
        let places = Self::ALL.into_iter();
        let places = places.filter(|place| match place {
            Self::Search => !is_away,
            Self::Live => !is_away && has_live,
            _ => true,
        });
        places.collect()
    }

    /// The same as `face`, for a server that can be away.
    pub(super) fn face_now(self, is_away: bool) -> (&'static str, IconName) {
        match self {
            Self::Libraries if is_away => (texts!("Downloads"), IconName::Download),
            _ => self.face(),
        }
    }
}

/// A list over the page. The ones of `media_dialog` are sheets too.
#[derive(Clone)]
pub(super) enum Sheet {
    Menu(Subject),
    /// The second step of the menu.
    Edit(Subject),
    Devices,
    Groups,
    NewGroup,
    /// The name of a new playlist or collection, over the list of the others.
    NewList,
    /// What else can be done with the selected titles.
    Chosen,
    /// What can be done with the download of a title, a show, an album or a playlist.
    Download(Box<Item>),
    /// What can be done with all downloads.
    Downloads,
    /// How many of the next episodes of a show stay here.
    Keep(Box<Item>),
    /// A list of the dialog that asks what to take along.
    Wanted(List),
    /// The versions or the tracks of a title, by its id. It is the one of the page.
    Tracks(Track, String),
    /// All values of a line of its facts.
    Facts(Topic, String),
    /// The sorting and the filters of the open library, and what one of `browse::FACETS` can be set to.
    Filter,
    Facet(usize),
    /// What can be done with the open library.
    Library,
    /// The name of a new playlist, over the list of all of them.
    NewPlaylist,
    /// How a library with photos is sorted.
    Wall,
    /// What is known about the open photo.
    Photo,
    /// The chapters of the open book.
    Contents,
    /// What a line of the settings opens: a list of values, a field, or colors.
    List(Rc<Choices>),
    Text(Rc<Ask>),
    Color(Rc<Color>),
    /// What can be done with the open page of Live TV.
    Live,
    /// The days of the guide, and the kinds of programs that it shows.
    Days,
    Kinds,
    /// What can be done with a channel.
    Channel,
    /// The programs of a channel from the time of the guide on.
    Day,
    /// A program, which can come from the list of its channel.
    Program {
        is_of_day: bool,
    },
    /// A list, a question or fields of the administration and of the forms.
    Paper(Paper),
}

impl Sheet {
    /// Whether it is a menu, without fields, texts and switches.
    pub(super) fn has_only_lines(&self) -> bool {
        matches!(
            self,
            Self::Menu(_)
                | Self::Edit(_)
                | Self::Devices
                | Self::Groups
                | Self::Chosen
                | Self::Download(_)
                | Self::Downloads
                | Self::Keep(_)
                | Self::Wanted(_)
                | Self::Tracks(..)
                | Self::Facet(_)
                | Self::Library
                | Self::Contents
                | Self::List(_)
                | Self::Live
                | Self::Days
                | Self::Kinds
                | Self::Channel
        )
    }

    /// The sheet that Back leads to, like the arrow at the top of this one.
    fn before(self) -> Option<Self> {
        match self {
            Self::Edit(subject) => Some(Self::Menu(subject)),
            Self::Facet(_) => Some(Self::Filter),
            Self::Program { is_of_day: true } => Some(Self::Day),
            _ => None,
        }
    }
}

/// What stands at the left end of the line at the top.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Lead {
    Nothing,
    Logo,
    Back,
    /// The same on a round ground, over a picture.
    Round,
    /// Ends the selection.
    Close,
}

/// The one line at the top of a page.
pub(crate) struct Line {
    pub(super) lead: Lead,
    pub(super) title: SharedString,
    /// A number beside the title.
    pub(super) count: SharedString,
    pub(super) second: SharedString,
    /// What stands between the title and the buttons.
    pub(super) middle: Option<AnyElement>,
    pub(super) buttons: Vec<AnyElement>,
    /// How much of the color of the page is behind the line and the status bar. 0 lets a picture through.
    pub(super) ground: f32,
}

impl Line {
    pub(super) fn new(title: impl Into<SharedString>) -> Self {
        Self {
            lead: Lead::Back,
            title: title.into(),
            count: SharedString::default(),
            second: SharedString::default(),
            middle: None,
            buttons: Vec::new(),
            ground: 1.,
        }
    }
}

/// A page in the form of a phone. It scrolls with `Desktop::scroll`, starts below `Screen::room` and ends with
/// `Screen::end`.
pub(crate) struct PhonePage {
    pub(crate) line: Option<Line>,
    pub(crate) content: AnyElement,
}

/// A place that is not open, the way the user has left it.
struct Left {
    page: Visited,
    history: Vec<Visited>,
}

/// How far the line at the top is moved away.
#[derive(Default)]
struct Hidden {
    way: Pixels,
    /// The page that this belongs to, and how far it was scrolled.
    page: Option<Page>,
    scrolled: Pixels,
    moved: Option<Instant>,
    /// From where the line goes to one of its two ends.
    settles: Option<(Instant, Pixels)>,
}

impl Hidden {
    /// Follows the page. The line goes away with it, and comes back with the first move up.
    fn follow(&mut self, page: &Page, scrolled: Pixels, height: Pixels) {
        if self.page.as_ref() != Some(page) {
            *self = Self {
                page: Some(page.clone()),
                scrolled,
                ..Default::default()
            };
        }
        let way = scrolled - self.scrolled;
        if way != px(0.) {
            self.scrolled = scrolled;
            self.moved = Some(Instant::now());
            self.settles = None;
        }
        // At the start of the page nothing would be in its place.
        self.way = (self.way + way).clamp(px(0.), height).min(scrolled.max(px(0.)));
    }

    /// The page has gone somewhere by itself. There the line would cover what the user wants to see.
    fn jump(&mut self, height: Pixels) {
        self.settles = None;
        self.way = if self.scrolled < height { px(0.) } else { height };
    }

    /// Whether the line rests half way, so that it has to go on.
    fn is_between(&self, height: Pixels) -> bool {
        self.way > px(0.) && self.way < height && self.settles.is_none()
    }

    /// Moves the line to the end that is closer. Says whether it still moves.
    fn settle(&mut self, now: Instant, height: Pixels) -> bool {
        let Some((start, from)) = self.settles else {
            return false;
        };
        let to = if from * 2. < height || self.scrolled < height {
            px(0.)
        } else {
            height
        };
        let part = (now - start).as_secs_f32() / SETTLES.as_secs_f32();
        self.way = from + (to - from) * part.min(1.);
        if part >= 1. {
            self.settles = None;
        }
        part < 1.
    }
}

/// What only the pages of a phone need.
#[derive(Default)]
pub(crate) struct Frame {
    place: Place,
    /// The places that the user can come back to.
    left: [Option<Left>; 5],
    hidden: Hidden,
    pub(super) sheet: Option<Sheet>,
    /// What is drawn now lies on this.
    pub(super) under: Cell<Under>,
    /// The sheet that is drawn, by a number for its kind.
    pub(super) drawn: usize,
    pub(super) drawer: Drawer,
    pub(super) list: ScrollHandle,
    /// The bar of the song under a finger.
    pub(super) song: Drawer,
    /// The page with everything that the other device can do.
    pub(super) has_remote: bool,
    /// The field for the name of something new.
    pub(super) field: Option<Entity<crate::InputState>>,
    pub(super) raised: Option<field::Kept>,
    /// The field for a password that the user types into. It can be readable.
    pub(crate) secret: Cell<Option<EntityId>>,
    pub(super) sign_in: SignIn,
    /// What is open on a page with settings, and the groups at the left side of a wide screen.
    pub(crate) opened: Opened,
    pub(super) groups_list: ScrollHandle,
    pub(super) is_wide: bool,
    /// The row of Home that a finger moves.
    pub(super) grip: Option<Grip>,
    /// The finger on a slider.
    pub(super) slides: Option<Slides>,
    pub(super) devices: Option<Vec<serde_json::Value>>,
    pub(super) groups: Option<Vec<serde_json::Value>>,
    pub(super) asked_groups: Option<Instant>,
    /// The names of the rows on Home, and where the user is on the page.
    pub(super) names: Vec<(String, usize)>,
    pub(crate) spot: Spot,
    /// The message that is shown, since when, and whether it is no error.
    notice: Option<(String, Instant)>,
    good_news: String,
    /// The bars of the system that are shown: the status bar and the line at the bottom, and whether the page is light.
    bars: Option<[bool; 3]>,
    /// The key that is down on a card.
    pub(super) hold: Option<Hold>,
    /// The server was away at the last look.
    pub(super) is_away: bool,
    /// How far the dialog that asks what to take along was scrolled when one of its lists opened.
    pub(super) asked_at: Pixels,
    pub(super) form: Form,
    /// The page that an open `Sheet::Paper` belongs to, and the user whose rights are open there.
    pub(super) paper_of: Option<(Page, Option<usize>)>,
    /// How high the button below the page is, which a message must not cover.
    pub(super) foot: Pixels,
    /// Whether the line at the top has the button of a form, so that it stays.
    pub(super) line_stays: bool,
    /// What to say when the server has taken an order.
    pub(super) said: Option<&'static str>,
    /// How far the list of the users was scrolled when one of them was opened.
    pub(super) list_at: Option<Pixels>,
    /// The devices of the server with their names, for the rights of a user.
    /// If they did not load, it is what stands in their place.
    pub(super) known_devices: Option<Result<Vec<(String, String)>, &'static str>>,
    pub(super) live: super::live::Kept,
    /// A picture is behind the status bar.
    pub(super) is_over_picture: bool,
    /// The season of a show that the user has opened.
    pub(super) season: Option<Season>,
    /// The title whose whole text is shown.
    pub(super) plot: Option<String>,
    pub(crate) kept: Kept,
    /// The decoded pictures of the pages.
    pub(super) drawn_pictures: RefCell<Drawn>,
    pub(super) library: library::Kept,
    /// The finger on the letters of a library.
    pub(super) slide: Option<Slide>,
    pub(super) editing: Editing,
    /// The user wants to select titles, and there is none yet.
    pub(crate) is_choosing: bool,
    /// What lies over the page.
    pub(super) cover: Cover,
    pub(super) music: Music,
}

/// What covers the whole page.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Cover {
    #[default]
    Nothing,
    Video,
    Song,
    Photo,
    Book,
}

/// Enter or the button of a gamepad is down.
pub(super) struct Hold {
    pub(super) key: String,
    pub(super) _timer: Task<()>,
}

impl Frame {
    /// The pages that the user can come back to in other places.
    pub(crate) fn visited(&mut self) -> impl Iterator<Item = &mut Visited> {
        let left = self.left.iter_mut().flatten();
        left.flat_map(|left| left.history.iter_mut().chain([&mut left.page]))
    }

    /// Leaves only the first page of a place that is not open.
    fn rewind(&mut self, place: Place) {
        if let Some(left) = &mut self.left[place as usize]
            && !left.history.is_empty()
        {
            left.page = left.history.swap_remove(0);
            left.history.clear();
        }
        // The other tabs of Live TV take the place of its first page.
        self.left[place as usize].take_if(|left| Place::of(&left.page.page) != Some(place));
    }

    /// Whether the user changes the page, so that no other answer can take its place.
    pub(crate) fn is_editing(&self) -> bool {
        self.editing.is_busy()
    }

    /// The next account has nothing to do with the playlist of this one.
    pub(crate) fn leave_playlist(&mut self) {
        self.editing.leave();
    }

    /// Shows a message that is no error.
    pub(super) fn tell(&mut self, text: String, now: Instant) {
        self.good_news.clone_from(&text);
        self.notice = Some((text, now));
    }

    /// Whether everybody has read this message. An error stays.
    fn is_read(&mut self, notice: &str, now: Instant) -> bool {
        if self.notice.as_ref().is_none_or(|(text, _)| text != notice) {
            self.notice = Some((notice.to_owned(), now));
        }
        let time = TOAST.max(LETTER * notice.chars().count() as u32);
        let is_over = self.notice.as_ref().is_some_and(|(_, at)| now - *at > time);
        !notice.is_empty() && notice == self.good_news && is_over
    }

    /// Takes pages out of the other places that are not there any more.
    pub(crate) fn forget(&mut self, is_gone: impl Fn(&Page) -> bool) {
        for place in &mut self.left {
            if let Some(left) = place {
                left.history.retain(|visited| !is_gone(&visited.page));
                if is_gone(&left.page.page) {
                    match left.history.pop() {
                        Some(last) => left.page = last,
                        None => *place = None,
                    }
                }
            }
        }
    }
}

/// Where everything is.
impl Screen {
    /// Where the page is. It is below the line at the top and the status bar too.
    pub(super) fn page(&self) -> Bounds<Pixels> {
        let left = if self.has_rail() { self.rail() } else { self.safe.left };
        let bottom = if self.keyboard > px(0.) {
            self.keyboard
        } else if self.has_rail() {
            self.over
        } else {
            self.bar() + self.over
        };
        Bounds::from_corners(
            point(left, px(0.)),
            point(self.size.width - self.safe.right, self.size.height - bottom),
        )
    }

    /// The bar at the bottom with the line of the system.
    pub(super) fn bar(&self) -> Pixels {
        self.dp(BAR) + self.safe.bottom
    }

    /// The places at the left side. A phone on its side can have its camera there.
    pub(super) fn rail(&self) -> Pixels {
        if self.is_tablet() {
            return self.dp(88.).max(self.safe.left + self.dp(76.));
        }
        self.hole() + self.dp(PLACE + 4.)
    }

    /// The space at the left of the rail. The words of a place are narrower than the place.
    fn hole(&self) -> Pixels {
        self.dp(HOLE).max(self.safe.left - self.dp(12.))
    }

    pub(super) fn line_height(&self) -> Pixels {
        self.pick(LINE, TABLET_LINE)
    }

    /// The space above a page for the status bar and the line at the top.
    pub(super) fn room(&self) -> Pixels {
        self.safe.top + self.line_height()
    }

    /// The space at the end of a page.
    pub(super) fn end(&self) -> Pixels {
        self.dp(16.) + self.free_edge()
    }

    /// What the system needs at the lower end of a page that has nothing else there.
    fn free_edge(&self) -> Pixels {
        if self.has_rail() && self.over == px(0.) && self.keyboard == px(0.) {
            self.safe.bottom
        } else {
            px(0.)
        }
    }
}

impl Desktop {
    /// The window with everything that lies over the page now.
    pub(super) fn phone_screen(&self, window: &Window) -> Screen {
        let mut screen = Screen::of(window);
        if screen.keyboard == px(0.) {
            let bars = self.phone_bars_above(&screen);
            let height = bars.iter().fold(px(0.), |sum, (_, height)| sum + screen.dp(*height));
            let below = if screen.has_rail() && !bars.is_empty() {
                screen.safe.bottom
            } else {
                px(0.)
            };
            screen.over = height + below;
        }
        screen
    }

    fn phone_places(&self) -> Vec<Place> {
        Place::shown(self.is_away(), self.phone_has_live())
    }

    /// The places come with the first answer of the server. One that comes later would move the others under a finger.
    fn phone_places_shown(&self) -> Vec<Place> {
        let is_known = !self.libraries.is_empty() || !self.home.libraries.is_empty();
        if self.loading && !is_known && self.policy.enable_live_tv_access {
            return Vec::new();
        }
        self.phone_places()
    }

    /// The space above the pages that have no form for a phone yet.
    pub(crate) fn phone_room(&self, window: &Window) -> Pixels {
        if self.is_on_phone() {
            Screen::of(window).room()
        } else {
            px(0.)
        }
    }

    /// Opens a place instead of a page, if the page is the first one of a place. Says whether it was.
    pub(crate) fn phone_goes_to_place(&mut self, page: &Page, cx: &mut Context<Self>) -> bool {
        if !is_phone() {
            return false;
        }
        if self.client.is_none() {
            // The next account starts with nothing of this one.
            self.phone.leave_playlist();
            self.phone = Frame {
                bars: self.phone.bars,
                ..Default::default()
            };
            return false;
        }
        let place = Place::of(page).filter(|place| self.phone_places().contains(place));
        let Some(place) = place.filter(|place| *place != self.phone.place || self.page != *page) else {
            return false;
        };
        if place == self.phone.place {
            self.history.clear();
            self.phone_begin(page.clone(), cx);
        } else {
            self.phone.rewind(place);
            self.phone_enter(place, cx);
        }
        true
    }

    /// Starts the open place again with its first page.
    fn phone_begin(&mut self, page: Page, cx: &mut Context<Self>) {
        self.page = page;
        self.offset = 0;
        self.reload(cx);
        self.show_word(cx);
    }

    /// Opens another place, the way the user has left it.
    fn phone_enter(&mut self, place: Place, cx: &mut Context<Self>) {
        self.phone_close_all();
        self.keep_sample();
        self.phone_closes_user(cx);
        let view = self.take_view();
        let page = Visited {
            page: self.page.clone(),
            offset: self.offset,
            view,
        };
        let history = std::mem::take(&mut self.history);
        self.phone.left[self.phone.place as usize] = Some(Left { page, history });
        self.phone.place = place;
        self.phone.hidden = Hidden::default();
        match self.phone.left[place as usize].take() {
            Some(Left { page, history }) => {
                self.history = history;
                self.phone_come_back(page, cx);
            }
            None => self.phone_begin(place.page(), cx),
        }
    }

    /// Shows a page again.
    fn phone_come_back(&mut self, last: Visited, cx: &mut Context<Self>) {
        self.history.push(last);
        self.back(cx);
    }

    /// A tap on a place. The one that is open goes to its first page, or to the top of it.
    pub(super) fn phone_tap(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        if self.phone_asks_to_leave(act(move |app, window, cx| app.phone_tap(place, window, cx)), cx) {
            return;
        }
        self.phone_close_all();
        if place != self.phone.place {
            self.phone_enter(place, cx);
        } else if self.history.is_empty() {
            if self.phone_is_missing() {
                self.refresh(cx);
            }
            let x = self.scroll.offset().x;
            self.scroll.set_offset(point(x, px(0.)));
        } else {
            let first = self.history.swap_remove(0);
            self.history.clear();
            self.phone_come_back(first, cx);
            self.scroll.set_offset(Point::default());
        }
        let word = matches!(&self.page, Page::Search(word) if word.is_empty());
        if word || (place == Place::Search && self.history.is_empty()) {
            self.search.read(cx).focus_handle(cx).focus(window, cx);
        } else {
            self.focus.focus(window, cx);
        }
        cx.notify();
    }

    /// Whether the open page has nothing to show, or not all of it because of an error.
    fn phone_is_missing(&self) -> bool {
        let is_empty = self.content.rows.is_empty() && self.content.item.is_none();
        !self.loading && self.page != Page::Account && (is_empty || self.tv.has_failed)
    }

    /// Closes everything that lies over the page.
    fn phone_close_all(&mut self) {
        self.phone.sheet = None;
        self.phone.has_remote = false;
        self.media_dialog = None;
        self.phone_end_choice();
    }

    /// Whether a tap on a title selects it.
    pub(crate) fn phone_is_choosing(&self) -> bool {
        self.phone.is_choosing || !self.selected_items.is_empty()
    }

    pub(crate) fn phone_end_choice(&mut self) {
        self.selected_items.clear();
        self.phone.is_choosing = false;
    }

    /// How far the line at the top is moved away. `has_jumped` says that the page has gone somewhere by itself.
    pub(super) fn phone_line_way(&mut self, has_jumped: bool, screen: &Screen) -> Pixels {
        let (hidden, height) = (&mut self.phone.hidden, screen.line_height());
        hidden.follow(&self.page, -self.scroll.offset().y, height);
        if has_jumped {
            hidden.jump(height);
        }
        hidden.way
    }

    /// Closes the page of the remote control or the sheet that is on top. Says whether there was one.
    pub(crate) fn phone_close_sheet(&mut self) -> bool {
        if self.phone_cover() == Cover::Video {
            return false;
        }
        match self.phone.sheet.take() {
            Some(Sheet::Paper(Paper::Lines(lines))) if lines.back.is_some() => {
                self.phone.sheet = lines.back.clone().map(Sheet::Paper);
                self.phone.drawn = 0;
                true
            }
            // The lists of `media_dialog` are still behind it.
            Some(sheet) => {
                self.phone.sheet = sheet.before();
                true
            }
            None if self.media_dialog.is_none() && !self.is_covered() => std::mem::take(&mut self.phone.has_remote),
            None => false,
        }
    }

    /// What Back does when nothing lies over the page. False if the app goes to the background.
    pub(crate) fn phone_back(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.is_on_phone() || self.is_covered() {
            return false;
        }
        let leave = act(|app, _, cx| {
            app.phone_back(cx);
        });
        if self.phone_asks_to_leave(leave, cx) {
            return true;
        }
        if self.phone_is_choosing() {
            self.phone_end_choice();
        } else if self.phone_ends_editing() {
            // The page itself stays.
        } else if self.phone_close_part() {
            // What was open on the page of the settings, and its message.
            self.notice.clear();
        } else if self.phone_leaves_user(cx) {
            // The list of the users is there again.
        } else if !self.history.is_empty() {
            self.back(cx);
        } else if !self.phone_leaves_place(cx) {
            return false;
        }
        cx.notify();
        true
    }

    /// Goes from the first page of a place to Home, which the user has left somewhere.
    pub(crate) fn phone_leaves_place(&mut self, cx: &mut Context<Self>) -> bool {
        let is_away = self.is_on_phone() && self.phone.place != Place::Home;
        if is_away {
            self.phone_enter(Place::Home, cx);
        }
        is_away
    }

    /// Shows the bars of the system over the pages. A video, a photo and a book have the whole screen.
    pub(super) fn phone_system_bars(&mut self, window: &Window) {
        let screen = Screen::of(window);
        let is_free = self.phone_has_bars() && self.screensaver_view(window).is_none();
        let has_status = is_free && (!screen.has_rail() || screen.is_tablet());
        let is_light = self.phone_is_light() && !self.phone.is_over_picture;
        let bars = [has_status, is_free, is_light];
        if self.phone.bars.replace(bars) != Some(bars) {
            device::show_bars(bars);
        }
    }

    /// Whether the bars of the system are there. They go with the buttons over a photo and a book.
    fn phone_has_bars(&self) -> bool {
        match self.phone_cover() {
            Cover::Nothing | Cover::Song => true,
            Cover::Video => false,
            Cover::Photo => self.photos.as_ref().is_some_and(|photos| photos.controls),
            Cover::Book => self.reader.as_ref().is_some_and(|reader| reader.controls),
        }
    }

    /// Whether what is below the bars of the system is light.
    fn phone_is_light(&self) -> bool {
        match self.phone_cover() {
            Cover::Nothing if floats() => self.phone_look().is_light(),
            Cover::Nothing => self.phone_look().on(Part::Header, Part::HeaderTitle).is_light(),
            Cover::Song => self.phone_look_of(Under::Song).is_light(),
            Cover::Book => self.phone_book_is_light(),
            _ => false,
        }
    }

    pub(super) fn phone_cover(&self) -> Cover {
        match &self.video {
            Some(video) if video.is_song_on_phone() => Cover::Song,
            Some(video) if !video.minimized => Cover::Video,
            _ if self.photos.is_some() => Cover::Photo,
            _ if self.reader.is_some() => Cover::Book,
            _ => Cover::Nothing,
        }
    }

    /// What the pages need all the time.
    pub(super) fn phone_page_tick(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.phone_system_bars(window);
        self.phone_follow_server();
        self.phone_follow_title();
        self.phone_follow_download();
        self.phone_follow_library();
        self.phone_follow_form();
        self.phone_follow_found(window, cx);
        self.phone_ask_groups(cx);
        if self.target.is_none() {
            self.phone.has_remote = false;
        }
        let cover = self.phone_cover();
        if std::mem::replace(&mut self.phone.cover, cover) != cover {
            // Another device can start a video while a sheet is open. After the video its list would be old.
            self.phone.sheet = None;
        }
        if !self.video.as_ref().is_some_and(|video| video.minimized) {
            // The song can end while a finger moves its bar.
            self.phone.song.reset();
        }
        let height = Screen::of(window).line_height();
        let hidden = &mut self.phone.hidden;
        if hidden.is_between(height) && hidden.moved.is_none_or(|at| at.elapsed() > RESTS) {
            hidden.settles = Some((Instant::now(), hidden.way));
            cx.notify();
        }
        self.phone_follow_notice(cx);
    }

    /// Takes a message away that nobody has to answer.
    fn phone_follow_notice(&mut self, cx: &mut Context<Self>) {
        if self.phone.is_read(&self.notice, Instant::now()) {
            self.notice.clear();
            cx.notify();
        }
    }

    /// The page in the form of a phone. `None` for a page that has none yet.
    pub(crate) fn phone_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<PhonePage> {
        if !self.is_on_phone() {
            return None;
        }
        let screen = &self.phone_screen(window);
        self.phone.is_over_picture = false;
        self.phone.is_wide = screen.has_rail() && self.page == Page::Settings;
        self.phone.foot = px(0.);
        self.phone.line_stays = false;
        let page = match &self.page {
            Page::Home => Some(self.phone_home(screen, window, cx)),
            Page::Libraries if self.is_away() => Some(self.phone_downloads(None, screen, window, cx)),
            Page::Downloads(open) => Some(self.phone_downloads(open.clone(), screen, window, cx)),
            Page::Libraries => Some(self.phone_libraries(screen, window, cx)),
            Page::Account => Some(self.phone_account(screen, cx)),
            Page::Library(..) => {
                let page = self.phone_photos(screen, window, cx);
                page.or_else(|| self.phone_library_page(screen, window, cx))
            }
            Page::Favorites => Some(self.phone_favorites(screen, window, cx)),
            Page::Playlists => Some(self.phone_playlists(screen, window, cx)),
            Page::Details(_) if self.phone_playlist_here().is_some() => self.phone_playlist(screen, window, cx),
            Page::Details(_) => {
                let page = self.phone_music(screen, window, cx);
                let page = page.or_else(|| self.phone_photos(screen, window, cx));
                let page = page.or_else(|| self.phone_photo_page(screen, window, cx));
                page.or_else(|| self.phone_title_page(screen, window, cx))
            }
            Page::Extras(_, group) => {
                let group = group.clone();
                Some(self.phone_extras(&group, screen, window, cx))
            }
            Page::Search(_) => Some(self.phone_search(screen, window, cx)),
            Page::Settings => Some(self.phone_settings(screen, window, cx)),
            Page::Themes => Some(self.phone_themes(screen, window, cx)),
            Page::Plugins => Some(self.phone_plugins(screen, window, cx)),
            Page::LiveTv => Some(self.phone_channels(screen, window, cx)),
            Page::Guide(_) => Some(self.phone_guide(screen, window, cx)),
            Page::Recordings => Some(self.phone_recordings(screen, window, cx)),
            Page::Timers(_) => Some(self.phone_schedule(screen, cx)),
            &Page::Admin(section) => Some(self.phone_admin(section, screen, window, cx)),
            Page::Editor(editor, name) => {
                let (editor, name) = (editor.clone(), name.clone());
                Some(self.phone_editor(editor, name, screen, window, cx))
            }
            Page::Metadata(id) => {
                let id = id.clone();
                Some(self.phone_metadata(id, screen, window, cx))
            }
            Page::Identify(_) | Page::Images(_) | Page::Subtitles(_) | Page::Lyrics(_) => {
                Some(self.phone_edit(screen, window, cx))
            }
            _ => None,
        };
        self.phone_drop_far(cx);
        page
    }

    /// The name of a page without a form for a phone.
    fn phone_title(&self) -> SharedString {
        let name = |value: &serde_json::Value| value["Item"]["Name"].as_str().unwrap_or_default().to_owned();
        match &self.page {
            Page::Favorites => t!("Favorites").into(),
            Page::Playlists => t!("Playlists").into(),
            Page::Search(_) => t!("Search").into(),
            Page::Settings => t!("Settings").into(),
            Page::Downloads(_) => t!("Downloads").into(),
            Page::Themes => t!("Themes").into(),
            Page::Plugins => t!("Plugins").into(),
            Page::SyncPlay => "SyncPlay".into(),
            Page::Admin(_) => t!("Administration").into(),
            Page::Extras(_, group) => browse::row_title(group).into(),
            Page::Library(_, name, _) | Page::Editor(_, name) => name.clone().into(),
            Page::Metadata(_) | Page::Identify(_) | Page::Images(_) | Page::Subtitles(_) | Page::Lyrics(_) => {
                name(&self.content.server_data).into()
            }
            Page::Custom(route) => {
                let page = self.plugins.pages().find(|(_, other)| other == route);
                page.map(|(name, _)| name.to_owned()).unwrap_or_default().into()
            }
            // It has its name below.
            Page::Details(_) | Page::Home | Page::Libraries | Page::Account => SharedString::default(),
            Page::LiveTv | Page::Guide(_) | Page::Recordings | Page::Timers(_) => SharedString::default(),
        }
    }

    /// Whether a page without a form for a phone scrolls below the line at the top.
    fn phone_moves_line(&self) -> bool {
        matches!(
            self.page,
            Page::Favorites
                | Page::Playlists
                | Page::Library(..)
                | Page::Details(_)
                | Page::Extras(..)
                | Page::Search(_)
        )
    }

    /// How far the line at the top is moved away, for a page where something stays below it.
    pub(super) fn phone_line_settled(&mut self, screen: &Screen) -> Pixels {
        let height = screen.line_height();
        let hidden = &mut self.phone.hidden;
        hidden.follow(&self.page, -self.scroll.offset().y, height);
        hidden.settle(Instant::now(), height);
        hidden.way
    }

    /// Puts the page into the frame. `line` is `None` for a page without a form for a phone.
    pub(crate) fn phone_frame(
        &mut self,
        page: Div,
        line: Option<Option<Line>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let screen = &self.phone_screen(window);
        let look = self.phone_look();
        let has_form = line.is_some();
        let mut line = line.unwrap_or_else(|| {
            let is_first = self.history.is_empty();
            let lead = if is_first { Lead::Nothing } else { Lead::Back };
            Some(Line {
                lead,
                ..Line::new(self.phone_title())
            })
        });
        if self.phone_is_choosing() {
            line = Some(self.phone_choice_line(screen, cx));
        }
        let area = screen.page();
        let moves = has_form || self.phone_moves_line();
        let hidden = &mut self.phone.hidden;
        if moves && !self.phone.line_stays {
            hidden.follow(&self.page, -self.scroll.offset().y, screen.line_height());
            if hidden.settle(Instant::now(), screen.line_height()) {
                window.request_animation_frame();
            }
        } else {
            *hidden = Hidden::default();
        }
        let way = hidden.way;
        let page = page
            .absolute()
            .left(area.left())
            .top(area.top())
            .w(area.size.width)
            .h(area.size.height)
            .when(!moves, |d| d.pt(screen.room()))
            .when(!has_form, |d| d.pb(screen.free_edge()));
        let ground = line.as_ref().map_or(1., |line| line.ground);
        let veil = div().absolute().left(area.left()).right_0().top_0().h(screen.safe.top);
        let veil = veil.opacity(ground).child(self.phone_ground(area.origin, screen));
        // The ground of the line goes on behind the status bar.
        let skin = skin(Part::Header).filter(|_| !floats() && line.is_some());
        let veil = veil.children(skin.map(|skin| {
            let skin = skin.bottom_auto().h(screen.room());
            div().absolute().inset_0().overflow_hidden().child(skin)
        }));
        let line = line.map(|line| self.phone_top_line(line, way, &look, screen, window, cx));
        let frame = div().relative().flex_1().min_h_0().overflow_hidden();
        let mut frame = with_font(frame).child(page);
        frame = frame.children(line).child(veil);
        if screen.has_rail() {
            frame = frame.child(self.phone_rail(&look, screen, cx));
        }
        let above = div().absolute().left(area.left()).right(screen.safe.right);
        if screen.keyboard > px(0.) {
            let message = self.phone_page_message(screen, cx);
            return frame.child(above.bottom(screen.keyboard).children(message));
        }
        let bars = self.phone_above(&look, screen, cx);
        if screen.has_rail() {
            frame.child(above.bottom_0().pb(screen.safe.bottom).child(bars))
        } else {
            let bottom = div().absolute().left_0().right_0().bottom_0().child(bars);
            let places = if self.selected_items.is_empty() {
                self.phone_bar(&look, screen, cx)
            } else {
                self.phone_choice_bar(&look, screen, cx)
            };
            frame.child(bottom.child(places))
        }
    }

    /// The line at the top, moved up by `way`.
    fn phone_top_line(
        &mut self,
        line: Line,
        way: Pixels,
        look: &Look,
        screen: &Screen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let side = |side: f32| screen.dp(side);
        let look = &look.on(Part::Header, Part::HeaderTitle);
        let area = screen.page();
        let is_tablet = screen.is_tablet();
        let Line {
            lead,
            title,
            count,
            second,
            middle,
            buttons,
            ground,
        } = line;
        let edge = if is_tablet { 12. } else { 4. };
        let button = |id: &'static str, name: &'static str, icon: IconName| {
            let button = self.phone_button(screen, id, Icon::new(icon), 24.);
            button.role(Role::Button).aria_label(name)
        };
        let first = match lead {
            Lead::Nothing => div().w(side(screen.margin())).into_any_element(),
            Lead::Logo => {
                let logo = img(crate::ui::logo(side(28.), window, cx)).size(side(28.));
                let logo = div()
                    .pl(side(screen.margin()))
                    .pr(side(if is_tablet { 12. } else { 10. }))
                    .child(logo);
                logo.into_any_element()
            }
            Lead::Back => {
                let back = button("back", t!("Back"), IconName::ArrowLeft).ml(side(edge - 4.).max(px(0.)));
                back.on_click(cx.listener(|app, _, _, cx| {
                    app.phone_back(cx);
                }))
                .into_any_element()
            }
            Lead::Round => {
                let round = div().absolute().inset(side(4.)).rounded_full();
                let round = round.bg(black().opacity(0.5 * (1. - ground)));
                let arrow = Icon::new(IconName::ArrowLeft).size(side(22.));
                let place = div().id("back").size(side(48.)).ml(side(edge)).relative();
                let place = place.flex().items_center().justify_center().cursor_pointer();
                place
                    .role(Role::Button)
                    .aria_label(t!("Back"))
                    // The picture is dark at its upper end, also with a light theme.
                    .when(ground < 0.5, |d| d.text_color(white()))
                    .child(round)
                    .child(div().relative().child(arrow))
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.phone_back(cx);
                    }))
                    .into_any_element()
            }
            Lead::Close => {
                let close = button("clear", t!("Clear"), IconName::Close).ml(side(edge - 4.).max(px(0.)));
                close
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.phone_end_choice();
                        cx.notify();
                    }))
                    .into_any_element()
            }
        };
        let first = match lead {
            Lead::Back | Lead::Close => boxed_button(first, ground, screen),
            _ => first,
        };
        let size = match (lead, is_tablet) {
            (Lead::Logo, false) => 18.,
            (Lead::Logo, true) | (_, false) => 20.,
            (_, true) => 22.,
        };
        let title = words(side(size), 1.35).font_weight(FontWeight::SEMIBOLD).child(title);
        let title = Part::HeaderTitle.font(title);
        let count = (!count.is_empty()).then(|| {
            let count = words(side(size * 0.7), 1.35).text_color(look.low()).child(count);
            // On one line with the name.
            count.relative().top(side(size * 0.1)).flex_none().ml(side(8.))
        });
        let title = match count {
            Some(count) => div().flex().items_center().child(title.min_w_0()).child(count),
            None => title,
        };
        let names = div()
            .map(|d| {
                if middle.is_some() {
                    d.flex_none().max_w(relative(0.4))
                } else {
                    d.flex_1()
                }
            })
            .min_w_0()
            .child(title)
            .children((!second.is_empty()).then(|| words(side(12.), 1.35).text_color(look.low()).child(second)));
        div()
            .absolute()
            .left(area.left())
            .w(area.size.width)
            .top(screen.safe.top - way)
            .h(screen.line_height())
            .pr(side(edge))
            .flex()
            .items_center()
            .when(ground > 0., |d| {
                let behind = self.phone_ground(point(area.left(), screen.safe.top - way), screen);
                let skin = line_skin(screen.safe.top, screen);
                d.occlude()
                    .child(behind.opacity(ground))
                    .children(skin.map(|skin| skin.opacity(ground)))
            })
            // Over a picture the signs keep the color that they have there.
            .when(ground >= 0.5, |d| {
                let ink = look::legible(Part::HeaderButton.at(look::Place::Home).ink(0xf6f6f6), look.paper);
                let d = Part::HeaderButton.font(d);
                d.when(!look::now().is_plain(), |d| d.text_color(ink))
            })
            .child(div().relative().flex_none().child(first))
            .child(names)
            .children(middle.map(|middle| div().flex_1().min_w_0().child(middle)))
            .children(boxed_buttons(buttons, ground, screen))
            .into_any_element()
    }

    /// The five places next to each other at the bottom.
    fn phone_bar(&self, look: &Look, screen: &Screen, cx: &mut Context<Self>) -> Div {
        let places = self.phone_places_shown().into_iter();
        let on = &look.on(Part::Header, Part::HeaderTitle);
        let places = places.map(|place| self.phone_place(place, on, 11., screen, cx).flex_1());
        let top = screen.size.height - screen.bar();
        div()
            .relative()
            .min_h(screen.bar())
            .pb(screen.safe.bottom)
            .child(self.phone_floor(point(px(0.), top), Part::Header, look, screen))
            .border_t(px(1.))
            .border_color(look.ink.opacity(0.07))
            .flex()
            .children(places)
    }

    /// The same places at the left side.
    fn phone_rail(&self, look: &Look, screen: &Screen, cx: &mut Context<Self>) -> Div {
        let side = |side: f32| screen.dp(side);
        let is_tablet = screen.is_tablet();
        let size = if is_tablet { 12. } else { 11. };
        let places = self.phone_places_shown().into_iter();
        let on = &look.on(Part::Drawer, Part::DrawerLine);
        let places = places.map(|place| self.phone_place(place, on, size, screen, cx).flex_none().w_full());
        let rail = div().absolute().left_0().top_0().bottom_0().w(screen.rail());
        let rail = rail.occlude().flex().flex_col();
        let rail = rail.child(self.phone_floor(Point::default(), Part::Drawer, look, screen));
        let rail = if is_tablet {
            let left = (screen.safe.left).max(side(4.));
            rail.pl(left)
                .pr(side(4.))
                .pt(screen.safe.top + side(28.))
                .gap(side(16.))
        } else {
            rail.pl(screen.hole()).pr(side(4.)).justify_center().gap(side(4.))
        };
        rail.children(places)
    }

    fn phone_place(
        &self,
        place: Place,
        look: &Look,
        size: f32,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let is_on = place == self.phone.place;
        let (name, icon) = place.face_now(self.is_away());
        let face = (place == Place::Account).then(|| self.phone_face(screen.dp(23.)));
        place_face(name, icon, face, is_on, size, look, screen)
            .id(name)
            .role(Role::Tab)
            .aria_label(t(name))
            .aria_selected(is_on)
            .cursor_pointer()
            .on_click(cx.listener(move |app, _, window, cx| app.phone_tap(place, window, cx)))
    }

    /// The menu of a card also opens when Enter or the button of a gamepad is held on it.
    pub(crate) fn phone_holds(
        &mut self,
        key: &str,
        pressed: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.phone.hold.as_ref().is_some_and(|hold| hold.key == pressed) {
            // The system repeats the key.
            return true;
        }
        self.phone.hold = None;
        let is_free = self.is_on_phone() && !self.is_covered() && self.phone.sheet.is_none();
        if key != "enter" || !is_free || self.media_dialog.is_some() || !self.steering() {
            return false;
        }
        let Some(target) = self.current(window) else {
            return false;
        };
        // Without the focus nobody hears that the key is up.
        if window.focused(cx).is_none() {
            self.focus.focus(window, cx);
        }
        let at = target.visible.center();
        let timer = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(HOLD).await;
            let _ = this.update_in(cx, |app, window, cx| {
                if app.phone.hold.take().is_some() {
                    // What a right click opens there.
                    let (button, modifiers, click_count) = (MouseButton::Right, Modifiers::default(), 1);
                    let down = MouseDownEvent {
                        button,
                        position: at,
                        modifiers,
                        click_count,
                        first_mouse: false,
                    };
                    let up = MouseUpEvent {
                        button,
                        position: at,
                        modifiers,
                        click_count,
                    };
                    window.defer(cx, move |window, cx| {
                        window.dispatch_event(PlatformInput::MouseDown(down), cx);
                        window.dispatch_event(PlatformInput::MouseUp(up), cx);
                    });
                }
            });
        });
        self.phone.hold = Some(Hold {
            key: pressed.to_owned(),
            _timer: timer,
        });
        true
    }

    /// The key is up again. A short press opens what is selected.
    pub(crate) fn phone_let_go(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.phone.hold.take_if(|hold| hold.key == key).is_some() {
            self.click(window, cx);
        }
    }
}

/// A place of the bar at the bottom or of the rail: its sign, or the picture of the user, and its name.
pub(super) fn place_face(
    name: &'static str,
    icon: IconName,
    face: Option<Div>,
    is_on: bool,
    size: f32,
    look: &Look,
    screen: &Screen,
) -> Div {
    let side = |side: f32| screen.dp(side);
    let pill = Part::TabOn.at(look::Place::Home);
    let has_pill = is_on && face.is_none() && !look::now().is_plain() && pill.is_boxed();
    let color = match is_on {
        true if has_pill => look::legible(pill.ink(0xffffff), pill.over(look.paper)),
        true => look.sign(),
        false => look.soft(0.7),
    };
    let sign = match face {
        Some(face) => {
            let ring = div().p(side(2.)).rounded_full().border(side(2.));
            let ring = ring.border_color(if is_on { look.sign() } else { transparent_black() });
            ring.m(side(-4.)).child(face)
        }
        None => {
            let sign = div().text_color(color);
            let icon = Icon::new(icon).size(side(23.));
            if has_pill {
                // It lies behind the sign and takes no room of its own.
                let pill = div()
                    .absolute()
                    .top(side(-4.))
                    .left(side(-16.))
                    .w(side(55.))
                    .h(side(31.));
                let icon = div().relative().child(icon);
                sign.relative().child(Part::TabOn.dress(pill)).child(icon)
            } else {
                sign.child(icon)
            }
        }
    };
    let weight = if is_on {
        FontWeight::SEMIBOLD
    } else {
        FontWeight::MEDIUM
    };
    let ink = if is_on { look.ink } else { look.soft(0.72) };
    div()
        .relative()
        .min_w_0()
        .h(side(BAR))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(side(3.))
        .child(sign)
        .child(
            // A long word like the French one for "Libraries" is a little wider than its place.
            words(side(size), 1.35)
                .mx(side(-4.))
                .font_weight(weight)
                .text_color(ink)
                .child(t(name)),
        )
}

/// What a theme paints behind the line at the top. `above` is how far the line is from the upper edge of the screen.
pub(super) fn line_skin(above: Pixels, screen: &Screen) -> Option<Div> {
    skin(Part::Header).map(|skin| match look::now().header_gap() {
        (0., _) => skin.top(-above),
        // What stands in the line keeps its place, and all of it is in the box.
        (gap, _) => {
            let gap = screen.dp(gap.min(screen.margin() - 8.));
            skin.left(gap).right(gap)
        }
    })
}

/// Whether a theme keeps the line at the top away from the sides of the screen.
fn floats() -> bool {
    look::now().header_gap().0 > 0.
}

pub(super) fn boxed_button(button: AnyElement, ground: f32, screen: &Screen) -> AnyElement {
    if ground < 0.5 || !Part::HeaderButton.at(look::Place::Home).is_boxed() {
        return button;
    }
    let ground = Part::HeaderButton.dress(div().absolute().inset(screen.dp(5.)).rounded_full());
    let button = Part::HeaderButton.font(div()).relative().child(button);
    div()
        .relative()
        .flex_none()
        .child(ground)
        .child(button)
        .into_any_element()
}

/// The buttons of the line at the top on the grounds that a theme paints behind them, if no picture is there.
pub(super) fn boxed_buttons(buttons: Vec<AnyElement>, ground: f32, screen: &Screen) -> Vec<AnyElement> {
    let buttons: Vec<_> = buttons
        .into_iter()
        .map(|button| boxed_button(button, ground, screen))
        .collect();
    if buttons.is_empty() || ground < 0.5 || !Part::HeaderButtons.at(look::Place::Home).is_boxed() {
        return buttons;
    }
    let ground = Part::HeaderButtons.dress(
        div()
            .absolute()
            .left_0()
            .right_0()
            .top(screen.dp(5.))
            .bottom(screen.dp(5.)),
    );
    let buttons = Part::HeaderButton
        .font(div())
        .relative()
        .flex()
        .items_center()
        .children(buttons);
    vec![
        div()
            .relative()
            .flex_none()
            .child(ground)
            .child(buttons)
            .into_any_element(),
    ]
}

#[cfg(test)]
mod tests {
    use super::{Frame, Hidden, Left, Place, SETTLES, Sheet};
    use crate::phone::Screen;
    use crate::{Visited, browse::Page};
    use gpui_kit::{Edges, Pixels, px, size};
    use std::time::{Duration, Instant};

    const HEIGHT: Pixels = px(48.);

    #[test]
    fn back_leads_from_a_second_step_to_the_first_one() {
        assert!(matches!(Sheet::Facet(3).before(), Some(Sheet::Filter)));
        for sheet in [Sheet::Filter, Sheet::Library, Sheet::Chosen, Sheet::NewPlaylist] {
            assert!(sheet.before().is_none());
        }
    }

    fn screen(width: f32, height: f32, safe: [f32; 4]) -> Screen {
        let [top, right, bottom, left] = safe.map(px);
        let safe = Edges {
            top,
            right,
            bottom,
            left,
        };
        Screen::new(size(px(width), px(height)), safe, px(16.))
    }

    #[test]
    fn every_place_starts_with_its_own_page() {
        for place in Place::ALL {
            assert_eq!(Place::of(&place.page()), Some(place));
        }
        assert_eq!(Place::of(&Page::Search("harbor".into())), Some(Place::Search));
        for page in [Page::Favorites, Page::Settings, Page::Details("a".into())] {
            assert_eq!(Place::of(&page), None);
        }
    }

    #[test]
    fn without_the_server_only_the_places_are_there_that_work() {
        use Place::*;
        assert_eq!(Place::shown(false, true), Place::ALL);
        assert_eq!(Place::shown(false, false), [Home, Libraries, Search, Account]);
        for has_live in [true, false] {
            let places = Place::shown(true, has_live);
            assert_eq!(
                places.iter().map(|place| place.face_now(true).0).collect::<Vec<_>>(),
                ["Home", "Downloads", "Account"]
            );
        }
        assert!(Place::ALL.iter().all(|place| place.face_now(false).0 == place.face().0));
    }

    fn visited(page: &Page) -> Visited {
        Visited {
            page: page.clone(),
            offset: 0,
            view: None,
        }
    }

    fn left(page: &Page, history: &[&Page]) -> Left {
        Left {
            page: visited(page),
            history: history.iter().map(|page| visited(page)).collect(),
        }
    }

    #[test]
    fn a_command_for_a_place_opens_its_first_page() {
        let film = Page::Details("film".into());
        let mut frame = Frame::default();
        frame.left[Place::Home as usize] = Some(left(&film, &[&Page::Home, &Page::Favorites]));
        frame.left[Place::Libraries as usize] = Some(left(&Page::Libraries, &[]));
        for place in [Place::Home, Place::Libraries, Place::Search] {
            frame.rewind(place);
            let first = frame.left[place as usize].as_ref().map(|left| &left.page.page);
            assert_eq!(first, (place != Place::Search).then_some(&place.page()));
        }
        assert_eq!(frame.visited().count(), 2);
        // The guide is a tab next to the first page, so the place starts again.
        for (page, is_kept) in [
            (Page::LiveTv, true),
            (Page::Guide(0), false),
            (Page::Timers(false), false),
        ] {
            frame.left[Place::Live as usize] = Some(left(&page, &[]));
            frame.rewind(Place::Live);
            assert_eq!(frame.left[Place::Live as usize].is_some(), is_kept, "{page:?}");
        }
    }

    #[test]
    fn a_message_has_its_whole_time_also_when_it_comes_again() {
        let start = Instant::now();
        let after = |seconds: f32| start + Duration::from_secs_f32(seconds);
        let mut frame = Frame::default();
        let text = "Added to playlist";
        frame.tell(text.into(), start);
        assert!(!frame.is_read(text, after(4.5)));
        frame.tell(text.into(), after(4.5));
        assert!(!frame.is_read(text, after(9.)));
        assert!(frame.is_read(text, after(10.)));
        // An error stays, and so does nothing.
        assert!(!frame.is_read("No network", after(20.)) && !frame.is_read("No network", after(99.)));
        assert!(!frame.is_read("", after(200.)) && !frame.is_read("", after(300.)));
    }

    #[test]
    fn a_title_that_is_gone_leaves_every_place() {
        let [film, other] = ["film", "other"].map(|id| Page::Details(id.into()));
        let mut frame = Frame::default();
        frame.left[1] = Some(left(&film, &[&Page::Libraries, &film, &other]));
        frame.left[2] = Some(left(&film, &[]));
        frame.forget(|page| *page == film);
        // The place goes back to the page before, and one without such a page starts again.
        let left = frame.left[1].as_ref().unwrap();
        assert!(left.page.page == other && left.history.len() == 1);
        assert!(frame.left[2].is_none());
        assert_eq!(frame.visited().count(), 2);
    }

    #[test]
    fn the_places_and_the_page_share_the_screen() {
        let upright = screen(360., 780., [32., 0., 20., 0.]);
        assert!(!upright.has_rail());
        assert_eq!(
            (upright.page().size, upright.room()),
            (size(px(360.), px(704.)), px(80.))
        );
        assert_eq!(upright.end(), px(16.));
        let on_its_side = screen(780., 360., [0., 0., 20., 32.]);
        assert_eq!((on_its_side.rail(), on_its_side.room()), (px(80.), px(48.)));
        assert_eq!(on_its_side.page().size, size(px(700.), px(360.)));
        assert_eq!((on_its_side.free_edge(), on_its_side.end()), (px(20.), px(36.)));
        // Something above the lower edge has the space for the system itself, and so has the keyboard.
        let busy = Screen {
            over: px(78.),
            ..on_its_side
        };
        let typing = Screen {
            keyboard: px(200.),
            ..on_its_side
        };
        assert_eq!([upright, busy, typing].map(|screen| screen.free_edge()), [px(0.); 3]);
        // The camera of another phone needs more, and with three buttons the page ends before them.
        let other = screen(780., 360., [0., 48., 0., 45.]);
        assert_eq!((other.rail(), other.page().right()), (px(93.), px(732.)));
        let tablet = screen(800., 1280., [28., 0., 20., 0.]);
        assert_eq!((tablet.rail(), tablet.room()), (px(88.), px(84.)));
        assert!(tablet.has_rail() && !screen(400., 1280., [0.; 4]).has_rail());
    }

    #[test]
    fn a_page_ends_above_the_keyboard() {
        for (width, height) in [(360., 780.), (780., 360.)] {
            let mut screen = screen(width, height, [32., 0., 20., 0.]);
            assert!(!screen.is_low());
            screen.keyboard = px(200.);
            assert_eq!(screen.page().bottom(), px(height - 200.));
            assert_eq!(screen.is_low(), width > height);
        }
    }

    fn scroll(hidden: &mut Hidden, to: &[f32]) -> Pixels {
        for to in to {
            hidden.follow(&Page::Home, px(*to), HEIGHT);
        }
        hidden.way
    }

    #[test]
    fn the_line_goes_with_the_page_and_comes_back_with_the_first_move_up() {
        let mut hidden = Hidden::default();
        assert_eq!(scroll(&mut hidden, &[0., 20.]), px(20.));
        assert_eq!(scroll(&mut hidden, &[400., 900.]), HEIGHT);
        assert_eq!(scroll(&mut hidden, &[890.]), px(38.));
        assert_eq!(scroll(&mut hidden, &[700.]), px(0.));
        // At the start of the page it is always there, also when the page is pulled down.
        assert_eq!(scroll(&mut hidden, &[900., 20.]), px(0.));
        assert_eq!(scroll(&mut hidden, &[-30., 0.]), px(0.));
        // Another page that is scrolled already starts with it.
        scroll(&mut hidden, &[500.]);
        hidden.follow(&Page::Favorites, px(800.), HEIGHT);
        assert_eq!(hidden.way, px(0.));
    }

    #[test]
    fn the_line_does_not_cover_what_the_page_has_gone_to() {
        let mut hidden = Hidden::default();
        // From M up to C.
        assert_eq!(scroll(&mut hidden, &[5000., 3000.]), px(0.));
        hidden.jump(HEIGHT);
        assert_eq!(hidden.way, HEIGHT);
        // It stays away until the user moves the page.
        assert_eq!(scroll(&mut hidden, &[3000., 2990.]), px(38.));
        // At the start of the page there is nothing to cover.
        scroll(&mut hidden, &[20.]);
        hidden.jump(HEIGHT);
        assert_eq!(hidden.way, px(0.));
    }

    #[test]
    fn the_line_does_not_stay_half_way() {
        for (from, to) in [(10., 0.), (40., 48.)] {
            let mut hidden = Hidden::default();
            scroll(&mut hidden, &[500., 500. + from]);
            assert!(hidden.is_between(HEIGHT));
            let start = Instant::now();
            hidden.settles = Some((start, hidden.way));
            assert!(hidden.settle(start + SETTLES / 2, HEIGHT));
            assert!(!hidden.settle(start + SETTLES, HEIGHT));
            assert_eq!(hidden.way, px(to));
            assert!(!hidden.is_between(HEIGHT));
        }
        // There is nothing behind it so close to the start.
        let mut hidden = Hidden::default();
        scroll(&mut hidden, &[0., 40.]);
        let start = Instant::now();
        hidden.settles = Some((start, hidden.way));
        hidden.settle(start + SETTLES, HEIGHT);
        assert_eq!(hidden.way, px(0.));
    }
}
