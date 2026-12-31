//! The interface on a TV: a menu at the left side instead of the header, and pages for a remote. What is selected is
//! an index and not a position of the pointer. Pages that have no form for a TV yet show their usual one in the frame.
use super::*;
use gpui_kit::{assets::IconName, component::Icon};
use jfc_core::api::{ImageKind, ImageOptions};
use std::ops::Range;

mod actions;
pub(crate) mod admin;
mod card;
mod detail;
mod dialogs;
mod download;
pub(crate) mod edit;
mod entry;
mod guide;
mod home;
mod library;
mod list;
mod menu;
mod part;
mod photos;
mod player;
mod playing;
mod plugin;
mod reader;
mod search;
mod settings;
mod sign_in;
mod songs;
mod timers;
mod title;

pub(crate) use actions::Chosen;
pub(crate) use card::{
    COUNT, PICTURE, PLAYED, SUBTITLE, Shape, TITLE, accent, caption, icon, is_played, is_watchable, progress,
};
pub(super) use card::{episode_number, length, time_left};
pub(super) use entry::CUSTOM;
pub(crate) use guide::{Rows, Show, Slot, day_name, now, when};
use home::find;
pub(super) use home::is_4k;
pub(crate) use library::{LETTERS, clear_filters, is_filtered};
use list::Kind;
pub(super) use list::Question;
pub(crate) use menu::library_icon;
use part::key;
pub(super) use photos::{Enlarged, Viewer};
pub(super) use player::Osd;
pub(super) use reader::{Reading, with_names};
pub(super) use search::WIDE;
pub(crate) use settings::{COLORS, color_name};
pub(crate) use songs::{are_songs, place_in_book};
pub(crate) use timers::{Order, days, state_of};
pub(super) use title::{has_mark, next_episode, play_label, unwatched};

/// Where the usual form of a page starts, in rem. It keeps `TV_SIDE` to the edges itself.
pub(super) const INSIDE: f32 = 2.5;
pub(super) const ABOVE: f32 = 2.75;
/// The left edge of a page. All sizes here are pixels of a screen with 1920x1080, and `u` makes rem of them.
const LEFT: f32 = 176.;
const RIGHT: f32 = 96.;
/// The keys that arrive closer than this come from a key that is held.
const HELD: Duration = Duration::from_millis(200);
/// How long a message stays, and the time for each of its letters if that is longer.
const TOAST: Duration = Duration::from_secs(6);
const LETTER: Duration = Duration::from_millis(80);
/// The space for the clock, and how wide the name of a SyncPlay group before it can be.
const CLOCK: f32 = 170.;
const GROUP: f32 = 420.;
const CLOCK_LOOK: &str = "skinHeader > headerTop > headerRight > headerClock";
/// Any error can be the reason, and the notice says which one it was.
const NOT_LOADED: &str = texts!("This could not be loaded");

/// An OK that comes this soon after another one was meant for what was selected before.
const SECOND_PRESS: Duration = Duration::from_millis(700);

fn u(pixels: f32) -> Rems {
    rems(pixels / 32.)
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Spot {
    #[default]
    Cards,
    Chips,
    Letters,
    /// The description on the page of a title. OK opens all of it.
    Words,
    /// The buttons on the page of a title, and below them the version and the tracks.
    Buttons,
    Tracks,
    /// The field on the page to search.
    Field,
    /// The groups of the settings or the servers at the left side, and the lines at the right.
    Groups,
    Lines,
    /// Something above or below that the page does not draw itself, like what a plugin shows. The pointer selects
    /// there.
    Outside {
        below: bool,
    },
}

/// Where the selection is on a page. It stays with the page in the history.
#[derive(Clone, Default)]
pub(super) struct Place {
    spot: Spot,
    /// The row on a page with rows, and for every row the selected card and the first one on the screen.
    row: usize,
    cards: Vec<(usize, usize)>,
    /// A key has moved the selection in the rows.
    has_moved: bool,
    /// The title in a grid.
    at: usize,
    chip: Option<usize>,
    letter: usize,
    button: title::Press,
    track: usize,
    /// The season that the user has opened on the page of a show, and the one whose episodes are in the row.
    pub(super) season: Option<String>,
    shown: Option<String>,
    /// The width of the page that `row` counts the rows of a long list for.
    width: f32,
    /// The word whose results are in the rows.
    results: Option<String>,
    /// The open group of the settings, what is open in it, and the selected line with its name.
    group: settings::Group,
    opened: settings::Opened,
    line: usize,
    line_id: String,
    /// The time that the guide shows.
    guide: guide::Here,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Form {
    Rows,
    Grid,
    Title,
    Search,
    Settings,
    Downloads,
    SignIn,
    Guide,
    /// The pages that change a title.
    Edit,
}

#[derive(Default)]
pub(super) struct Tv {
    pub(super) place: Place,
    /// The colors of this frame, and a number that changes with them, the theme and the settings.
    paint: Paint,
    look: u64,
    drawn_with: Option<(u64, Arc<Settings>)>,
    finish: [std::rc::Rc<card::Finish>; 3],
    parts: std::cell::RefCell<part::Parts>,
    /// The addresses of the pictures on the cards.
    art: std::cell::RefCell<HashMap<u64, Vec<Arc<str>>>>,
    /// The selected entry while the menu is open.
    menu: Option<usize>,
    /// Its name. The libraries can arrive while the menu is open.
    entry: String,
    entries: ScrollHandle,
    /// Width and height of the page in the pixels of `u`.
    screen: (f32, f32),
    /// Where the button is that plays, on the page of a title without a form for a TV, or the one that changes nothing
    /// in a dialog that asks.
    first: std::rc::Rc<std::cell::Cell<Option<Point<Pixels>>>>,
    /// What a list knew about the title that is being opened.
    pub(super) known: Option<Item>,
    season: Option<title::Season>,
    /// The rows of buttons on the page of a title.
    lines: [ScrollHandle; 2],
    list: Option<list::List>,
    /// What the titles of the library can be filtered by.
    pub(super) facets: Option<media::FilterOptions>,
    /// The server did not send them.
    pub(super) facets_failed: bool,
    chips: ScrollHandle,
    grid: UniformListScrollHandle,
    /// The place of the page. What is above and below takes a part of the window.
    bounds: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    /// The whole answer of the server is here.
    pub(super) is_complete: bool,
    /// The server has sent an error instead.
    pub(super) has_failed: bool,
    /// Nothing on the page was selected yet.
    is_new: bool,
    /// Loads the part of a long list that the selection comes close to.
    pub(super) part: Option<Task<()>>,
    /// The titles whose pictures are loaded, the pictures that are decoded, and the ones for `Requests::nearby`.
    near: Range<usize>,
    /// The titles whose decoded pictures stay on a desktop and a phone.
    kept: Range<usize>,
    pub(super) decoded: Vec<Arc<str>>,
    ahead: Vec<(f32, Arc<str>)>,
    held: Option<(String, Instant, usize)>,
    /// The letter that is shown in the middle while a key is held.
    letter: Option<(char, Task<()>)>,
    hero: home::Hero,
    /// The fields of the settings that the desktop makes while it draws them.
    fields: HashMap<&'static str, Entity<InputState>>,
    /// When the user has chosen an action to give it another key.
    bound_at: Option<Instant>,
    /// When something was selected that the user has not gone to, because the line before is gone or a page or list has
    /// opened. An OK that comes soon after that is not for it.
    moved_at: Option<Instant>,
    /// OK is down on a card, and the card whose menu is open.
    hold: Option<actions::Hold>,
    chosen: Option<actions::Chosen>,
    guide: guide::Guide,
    /// The other devices that can play, once the server has sent them.
    devices: Option<Vec<serde_json::Value>>,
    sign_in: sign_in::SignIn,
    /// What the list at the side asks for before a download, and the title whose mark is open.
    wanted: Option<Box<downloads::Wanted>>,
    marked: Option<Item>,
    /// What the list at the side has instead of a dialog. None while the server is asked for it, and the number of
    /// times that a list had to ask.
    asked: Option<media::Dialog>,
    asks: usize,
    /// What to say when the server has saved a change, and the place of the entry then.
    saved: Option<(&'static str, Option<usize>)>,
    small: edit::Small,
    /// The field for the name of a new playlist or for a search, and the groups of SyncPlay.
    name: Option<Entity<InputState>>,
    groups: Option<serde_json::Value>,
    downloads: ScrollHandle,
    /// The line of the administration whose list is open.
    subject: String,
    /// The height of the window. The page can have less.
    window: f32,
    /// The rows of results that have all their titles.
    whole: Vec<String>,
    toast: Option<(String, Task<()>)>,
    /// The message that was shown last. The user can read it again in the list of the account.
    message: String,
}

impl Tv {
    /// A list does not stay open when a photo or a book comes or goes.
    pub(super) fn close_list(&mut self) {
        self.list = None;
    }

    /// Closes what lies over the page.
    pub(super) fn close(&mut self) {
        self.menu = None;
        self.list = None;
        self.facets = None;
        self.is_new = true;
    }

    pub(super) fn load(&mut self) {
        self.part = None;
        self.season = None;
        self.saved = None;
        self.first.set(None);
        self.near = 0..0;
        self.decoded.clear();
        self.ahead.clear();
        self.refresh();
    }

    /// Another answer of the server for the same page is here or on its way.
    pub(super) fn refresh(&mut self) {
        self.has_failed = false;
        self.whole.clear();
        self.art.get_mut().clear();
        self.guide.renew();
    }

    /// Whether an OK was meant for what was selected before. Any other key shows that the user knows the new selection.
    pub(super) fn is_late(&mut self, key: &str) -> bool {
        self.moved_at = self.moved_at.filter(|at| key == "enter" && at.elapsed() < SECOND_PRESS);
        self.moved_at.is_some()
    }

    /// How often the key was repeated while it was held.
    fn repeats(&mut self, key: &str) -> usize {
        let now = Instant::now();
        let count = match &self.held {
            Some((last, at, count)) if last == key && now - *at < HELD => count + 1,
            _ => 0,
        };
        self.held = Some((key.to_owned(), now, count));
        count
    }
}

/// The colors of the page. The selection is white, or black where the page is light.
#[derive(Clone, Copy, Default)]
struct Paint {
    ink: Hsla,
    paper: Hsla,
    fill: Hsla,
    on_fill: Hsla,
    accent: Hsla,
    /// The line of the song that plays.
    playing: Hsla,
}

impl Paint {
    fn dim(&self, strength: f32) -> Hsla {
        self.ink.opacity(strength)
    }

    /// A color for text on the page, like the accent for the tab that is open.
    fn bright(&self, color: Hsla) -> Hsla {
        Hsla {
            l: if self.paper.l > 0.6 { 0.3 } else { 0.73 },
            ..color
        }
    }

    fn error(&self) -> Hsla {
        rgb(if self.paper.l > 0.6 { 0xb00020 } else { 0xffaaaa }).into()
    }

    /// What lies over the page is a little lighter than the page.
    fn panel(&self) -> Hsla {
        Hsla {
            l: (self.paper.l + 0.024).min(1.),
            ..self.paper
        }
    }
}

fn solid(style: &StyleRefinement) -> Option<Hsla> {
    style.background.as_ref()?.color()?.as_solid()
}

/// Changes what the theme makes of something that is open or chosen, if it looks like the selection.
fn calm(mut chosen: Div, paint: &Paint) -> Div {
    match solid(chosen.style()) {
        Some(color) if color.a > 0.5 && (color.l - paint.fill.l).abs() < 0.3 => {
            chosen.bg(color.opacity(0.25)).text_color(paint.ink)
        }
        _ => chosen,
    }
}

/// How light something looks that lies on a ground.
fn lightness(style: &StyleRefinement, ground: f32) -> f32 {
    solid(style).map_or(ground, |color| color.l * color.a + ground * (1. - color.a))
}

/// Leaves out a color of the theme that nobody can read on this ground.
fn readable(text: &mut TextStyleRefinement, ground: f32) {
    text.color = text.color.filter(|color| (color.l - ground).abs() > 0.3);
}

/// Leaves out a color of the theme that nobody can read on the page. It is for the light card or the light list of the
/// theme, which a TV does not draw.
fn on_page(text: &mut TextStyleRefinement, paint: &Paint) {
    readable(text, paint.paper.l);
}

/// Some themes mark a title with a line at its left side. The text keeps away from it.
fn marked(mut title: Div) -> Div {
    let has_line = title.style().border_widths.left.is_some();
    title.when(has_line, |d| d.pl(u(16.)))
}

/// Takes the background of a theme for a list or menu over the page. A theme may count on a blur behind it, which not
/// every renderer has.
fn over(mut panel: Div, paint: &Paint) -> Div {
    let ground = lightness(panel.style(), paint.panel().l);
    if (ground - paint.ink.l).abs() < 0.4 {
        panel.style().background = None;
    }
    panel.style().backdrop_filter = None;
    panel.rounded_none().shadow(Vec::new())
}

fn button(line: Div, paint: &Paint, is_selected: bool) -> Div {
    line.when(is_selected, |d| {
        d.bg(paint.fill)
            .text_color(paint.on_fill)
            .font_weight(FontWeight::SEMIBOLD)
    })
}

impl Desktop {
    /// The form of the page, if it has one for a TV.
    pub(super) fn tv_form(&self) -> Option<Form> {
        if !is_tv() {
            return None;
        }
        if self.client.is_none() {
            return Some(Form::SignIn);
        }
        match &self.page {
            Page::Home => Some(Form::Rows),
            Page::Search(_) => Some(Form::Search),
            Page::Settings | Page::Themes | Page::Plugins => Some(Form::Settings),
            Page::Admin(section) if admin::place(section).is_some() => Some(Form::Settings),
            Page::Downloads(_) => Some(Form::Downloads),
            Page::Library(_, _, options) if matches!(options.tab(), "Suggestions" | "Upcoming") => Some(Form::Rows),
            Page::Library(..) | Page::Favorites | Page::Playlists | Page::Extras(..) => Some(Form::Grid),
            Page::LiveTv | Page::Recordings | Page::Timers(_) => Some(Form::Grid),
            Page::Guide(_) => Some(Form::Guide),
            Page::Identify(_) | Page::Images(_) | Page::Subtitles(_) | Page::Lyrics(_) => Some(Form::Edit),
            Page::Details(_) => self.tv_opened().is_none_or(title::has_form).then_some(Form::Title),
            _ => None,
        }
    }

    /// Selects what comes first on a page, if it was not open before.
    pub(super) fn tv_start_page(&mut self, was_open: bool) {
        let form = self.tv_form();
        if form == Some(Form::SignIn) {
            // The next account must not get what was typed for this one, and not read its messages.
            self.tv.fields.clear();
            self.tv.message.clear();
            self.tv.guide = Default::default();
        } else {
            self.tv.sign_in = Default::default();
        }
        if was_open {
            self.tv_guide_go_on();
        }
        match form {
            Some(Form::Title) => {
                if !was_open {
                    self.tv.place.spot = Spot::Buttons;
                }
                self.tv_show_pieces();
            }
            Some(Form::Search) if !was_open => self.tv.place.spot = Spot::Field,
            // The settings are not in the content of a page, so only the selection tells that they were open.
            Some(Form::Settings) if !matches!(self.tv.place.spot, Spot::Groups | Spot::Lines) => {
                self.tv_start_settings();
            }
            Some(Form::Downloads) => self.tv.place.spot = Spot::Lines,
            Some(Form::Edit) => self.tv_start_edit(),
            // The page before has left the row somewhere else.
            _ => self.tv.chips.scroll_to_item(self.tv.place.chip.unwrap_or(0)),
        }
        self.tv_fit_rows();
    }

    /// Where the name of a page has to end, from the right side.
    fn tv_head_end(&self) -> f32 {
        let sign = if self.group.is_some() || !self.selected_items.is_empty() {
            GROUP
        } else if self.tv_own_song().is_some() || self.target.is_some() {
            playing::SIGN
        } else {
            0.
        };
        RIGHT + CLOCK + 64. + sign
    }

    /// Where the page starts. The page of a title and the ones that change it have no icons at the side.
    fn tv_left(&self) -> f32 {
        if matches!(self.tv_form(), Some(Form::Title | Form::Edit)) {
            RIGHT
        } else {
            LEFT
        }
    }

    /// Lies in a button and remembers its place, or that of the first one if none of them plays.
    pub(super) fn tv_start_here(&self, is_play: bool) -> impl IntoElement + use<> {
        let first = self.tv.first.clone();
        let place = move |button: Bounds<Pixels>, _: &mut Window, _: &mut App| {
            if is_play || first.get().is_none() {
                first.set(Some(button.center()));
            }
        };
        canvas(place, |_, _, _, _| {}).absolute().inset_0()
    }

    fn tv_paint(&self) -> Paint {
        let (ink, paper) = self.styles.page_colors();
        let (white, black) = (white(), rgb(0x101010).into());
        let (fill, on_fill) = if paper.l > 0.6 { (black, white) } else { (white, black) };
        let own = self.styles.custom_color("accent").map(Hsla::from);
        let accent = own.or_else(|| card::accent(&self.styles));
        let accent = accent.unwrap_or(rgb(0x00a4dc).into());
        // Some themes have an accent with two colors. The name of a page has only one of them.
        let title = StyleRefinement::default();
        let title = self
            .styles
            .look(title, "skinHeader > headerTop > headerLeft > <h3 pageTitle");
        let title = title.text.color.filter(|color| own.is_none() && color.s > 0.4);
        let mut paint = Paint {
            ink,
            paper,
            fill,
            on_fill,
            accent,
            playing: ink,
        };
        let playing = title.unwrap_or(accent);
        // A gray one would look like a line that is off.
        if playing.s > 0.2 {
            paint.playing = Hsla {
                a: 1.,
                ..paint.bright(playing)
            };
        }
        paint
    }

    /// Width and height of the page in the pixels of `u`.
    fn tv_size(&self, window: &Window) -> (f32, f32) {
        let mut size = window.viewport_size();
        let height = self.tv.bounds.get().size.height;
        if height > px(0.) {
            size.height = size.height.min(height);
        }
        let side = |side: Pixels| side / window.rem_size() * 32.;
        (side(size.width), side(size.height))
    }

    /// The selection is not where the pointer is.
    pub(super) fn tv_owns_keys(&self) -> bool {
        if self.tv_plays() {
            return !self.tv_points_in_player();
        }
        if is_tv() && self.photos.is_some() {
            return self.media_dialog.is_none() && !self.plugins.has_dialog();
        }
        if is_tv()
            && let Some(reader) = &self.reader
        {
            return self.media_dialog.is_none() && !self.plugins.has_dialog() && !reader.tv.has_link();
        }
        let is_over = self.tv.menu.is_some() || self.tv.list.is_some();
        !self.tv_is_covered() && (is_over || (self.tv_form().is_some() && !self.tv_is_outside()))
    }

    /// Whether the page shows the selection there. Below a dialog it shows none.
    fn tv_selects(&self, spot: Spot) -> bool {
        self.tv.place.spot == spot && !self.tv_is_covered()
    }

    pub(super) fn tv_is_covered(&self) -> bool {
        self.is_covered() || self.media_dialog.is_some()
    }

    /// Selects something again, because a dialog covers what was selected.
    pub(super) fn tv_aim_again(&mut self) {
        self.tv.is_new = true;
        self.tv.first.set(None);
        self.aim_at = None;
    }

    /// Whether the user has chosen an action only a moment ago.
    pub(crate) fn tv_has_just_bound(&self) -> bool {
        self.tv.bound_at.is_some_and(|at| at.elapsed() < SECOND_PRESS)
    }

    /// Whether a dialog asks before something is gone.
    fn tv_is_asked(&self) -> bool {
        matches!(
            self.media_dialog,
            Some(media::Dialog::Delete(_) | media::Dialog::Ask(_))
        )
    }

    /// Runs while no key is pressed, and says whether the pointer has to select something.
    pub(super) fn tv_aims_at_old(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        if !is_tv() {
            if self.tv.is_new && self.tv_is_asked() {
                self.aim_at = self.tv.first.get();
                self.tv.is_new = self.aim_at.is_none();
            }
            return !(self.tv.is_new && self.tv_is_asked());
        }
        let is_covered = self.tv_is_covered();
        if !is_covered && (self.tv.menu.is_some() || self.tv.list.is_some()) {
            return false;
        }
        if self.tv_form().is_none() || is_covered {
            if self.tv.is_new && self.aim_at.is_none() && self.client.is_some() {
                // Play on a title, and on other pages and in other dialogs what is first.
                let is_title = matches!(self.page, Page::Details(_)) && self.content.item.is_some();
                let is_title = is_title && self.tv_form().is_none();
                let above = point(u(LEFT), u(0.)).map(|side| side.to_pixels(window.rem_size()));
                self.aim_at = if is_title || self.tv_is_asked() {
                    self.tv.first.get()
                } else {
                    Some(above)
                };
                if self.aim_at.is_none() {
                    // The page is not drawn yet.
                    return false;
                }
            }
            self.tv.is_new = false;
            return true;
        }
        if self.tv_is_outside() {
            if self.tv_has_outside(window) {
                return true;
            }
            self.tv_come_back();
            cx.notify();
        }
        if self.tv_is_empty() && self.tv_chips().is_empty() {
            self.tv_open_menu();
            cx.notify();
        }
        false
    }

    fn tv_is_outside(&self) -> bool {
        matches!(self.tv.place.spot, Spot::Outside { .. })
    }

    fn tv_has_outside(&self, window: &Window) -> bool {
        keys::stops(window.click_targets(None), window.viewport_size())
            .iter()
            .any(|target| !target.visible.is_empty())
    }

    /// Selects something on the page again when the selection is outside of it.
    pub(super) fn tv_come_back(&mut self) {
        if !self.tv_is_outside() {
            return;
        }
        let rows = self.tv_shelves().len();
        let form = self.tv_form();
        let place = &mut self.tv.place;
        let is_above = place.spot == Spot::Outside { below: false };
        place.row = place.row.min(rows.saturating_sub(1));
        place.spot = match form {
            Some(Form::Title) if is_above || rows == 0 => Spot::Buttons,
            Some(Form::Search) if is_above || rows == 0 => Spot::Field,
            // A group without lines gets the selection back from them.
            Some(Form::Settings | Form::Downloads) => Spot::Lines,
            Some(Form::Edit) => Spot::Chips,
            _ => Spot::Cards,
        };
    }

    /// Whether the page has something to select, also while the rest of it is on its way.
    pub(super) fn tv_is_usable(&self) -> bool {
        self.tv_form().is_some() && self.tv_has_cards()
    }

    /// Nothing will come any more.
    fn tv_is_empty(&self) -> bool {
        (self.tv.is_complete || self.tv.has_failed) && !self.tv_has_cards()
    }

    fn tv_has_cards(&self) -> bool {
        match self.tv_form() {
            Some(Form::Rows) => !self.tv_shelves().is_empty(),
            Some(Form::Title) => self.tv_opened().is_some(),
            // These have something to select at once.
            Some(Form::Search | Form::Settings | Form::SignIn) => true,
            Some(Form::Guide) => self.tv_guide_has_rows(),
            Some(Form::Downloads) => self.tv_has_downloads(),
            Some(Form::Edit) => !self.content.server_data.is_null(),
            _ => self.content.rows.iter().any(|(_, items)| !items.is_empty()),
        }
    }

    /// Handles a key of the remote. Without a rule of its own the key moves the pointer.
    pub(super) fn tv_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.tv_plays() {
            return self.tv_player_key(key, window, cx);
        }
        if self.reader.is_some() {
            return self.tv_reader_key(key, window, cx);
        }
        if self.client.is_none() {
            let is_known = matches!(key, "up" | "down" | "left" | "right" | "enter" | "escape");
            return is_known && self.tv_sign_in_key(key, window, cx);
        }
        if key == "enter" && self.tv_is_asked() && self.tv.is_new {
            // Nothing is selected yet, and the pointer can be on the button that deletes.
            return true;
        }
        if self.photos.is_some() {
            return self.tv_photo_key(key, window, cx);
        }
        if self.tv_is_covered() || !matches!(key, "up" | "down" | "left" | "right" | "enter" | "escape") {
            return false;
        }
        if self.tv.list.is_some() {
            self.tv_list_key(key, window, cx);
            return true;
        }
        if self.tv.menu.is_some() {
            return self.tv_menu_key(key, window, cx);
        }
        if key == "escape" {
            if !self.selected_items.is_empty() {
                self.selected_items.clear();
                return true;
            }
            return self.tv_leaves_set() || self.tv_back(cx);
        }
        let Some(form) = self.tv_form() else {
            let is_at_edge = key == "left" && !self.has_next("left", window);
            if is_at_edge {
                self.tv_open_menu();
            }
            return is_at_edge;
        };
        if self.tv.place.spot == Spot::Cards && self.tv.is_late(key) {
            return true;
        }
        match self.tv.place.spot {
            Spot::Outside { .. } if key == "enter" => self.click(window, cx),
            Spot::Outside { .. } if self.has_next(key, window) => self.step(key, window, cx),
            Spot::Outside { .. } if key == "left" => self.tv_open_menu(),
            Spot::Outside { below } => {
                if key == if below { "up" } else { "down" } {
                    self.tv_come_back();
                }
            }
            _ if form == Form::Edit => self.tv_edit_key(key, window, cx),
            Spot::Cards if form == Form::Grid => self.tv_grid_key(key, window, cx),
            Spot::Cards if form == Form::Guide => self.tv_guide_key(key, window, cx),
            Spot::Cards => self.tv_rows_key(key, window, cx),
            Spot::Chips if form != Form::Title => self.tv_chips_key(key, window, cx),
            Spot::Letters => self.tv_letters_key(key, window, cx),
            Spot::Field => self.tv_field_key(key, window, cx),
            Spot::Lines if form == Form::Downloads => self.tv_downloads_key(key, window, cx),
            Spot::Groups | Spot::Lines => self.tv_settings_key(key, window, cx),
            Spot::Words | Spot::Buttons | Spot::Tracks | Spot::Chips => self.tv_title_key(key, window, cx),
        }
        true
    }

    /// Without a page to go back to, Android puts the app into the background.
    fn tv_back(&mut self, cx: &mut Context<Self>) -> bool {
        let has_page = !self.history.is_empty();
        if has_page {
            self.back(cx);
        }
        has_page
    }

    /// Selects what lies outside of the page in this direction.
    fn tv_leave(&mut self, below: bool, window: &mut Window, cx: &mut Context<Self>) {
        // The block of a plugin can be on the screen below the rows.
        let top = self.tv.bounds.get().top();
        let is_above = |target: &ClickTarget| !target.visible.is_empty() && target.visible.bottom() <= top;
        let is_there = below || window.click_targets(None).iter().any(is_above);
        if is_there && self.tv_has_outside(window) {
            self.tv.place.spot = Spot::Outside { below };
            self.aim(window, cx);
        }
    }

    /// Draws everything again when the colors, the theme or the settings are others than in the last frame.
    fn tv_follow_look(&mut self, paint: Paint) {
        let colors = [paint.ink, paint.paper, paint.fill, paint.accent];
        let colors = colors.map(|color| [color.h, color.s, color.l, color.a].map(f32::to_bits));
        let colors = key((self.styles.revision, colors));
        let is_same =
            |(known, settings): &(u64, Arc<Settings>)| *known == colors && Arc::ptr_eq(settings, &self.settings);
        if !self.tv.drawn_with.as_ref().is_some_and(is_same) {
            self.tv.look += 1;
            self.tv.drawn_with = Some((colors, self.settings.clone()));
            self.tv.finish = card::Finish::all(&self.styles, &paint);
        }
        self.tv.paint = paint;
    }

    /// The page, if it has a form for a TV.
    pub(super) fn tv_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if is_tv() && self.photos.is_some() {
            // The photo hides all of it, and has colors of its own.
            return Some(div().into_any_element());
        }
        if is_tv() && self.reader.is_some() {
            // The book hides all of it, and has colors of its own.
            return Some(div().into_any_element());
        }
        if is_tv() {
            let paint = self.tv_paint();
            self.tv_follow_look(paint);
            self.tv.screen = self.tv_size(window);
            self.tv.window = window.viewport_size().height / window.rem_size() * 32.;
            // A field that has the keyboard is white, like everything that is selected. The one for a name is not.
            let is_visible = (paint.accent.l - paint.fill.l).abs() > 0.3;
            let has_name = self.tv.list.as_ref().is_some_and(|list| list.kind.has_field());
            let caret = match is_visible {
                _ if has_name => paint.ink,
                true => paint.accent,
                false => paint.on_fill,
            };
            if Theme::global(cx).caret != caret {
                Theme::global_mut(cx).caret = caret;
            }
        }
        let form = self.tv_form()?;
        self.tv_fit_rows();
        let page = match (form, &self.page) {
            (Form::SignIn, _) => self.tv_sign_in(window, cx),
            (Form::Settings, _) => self.tv_settings(window, cx),
            (Form::Downloads, _) => self.tv_downloads(window, cx),
            (Form::Search, _) => self.tv_search(window, cx),
            (Form::Guide, _) => self.tv_guide(window, cx),
            (Form::Edit, _) => self.tv_edit(window, cx),
            (_, Page::Home) => self.tv_home(window, cx),
            (Form::Title, _) => self.tv_title(window, cx),
            (form, _) => self.tv_library(form, window, cx),
        };
        self.requests.borrow_mut().nearby.extend_from_slice(&self.tv.ahead);
        Some(
            div()
                .relative()
                .size_full()
                .overflow_hidden()
                .child(page)
                .into_any_element(),
        )
    }

    /// Whether a picture that just came is on the screen. One that is close to it is decoded, so that it is ready when
    /// its card appears.
    pub(super) fn tv_waits_for(
        &self,
        url: &str,
        image: Option<&Arc<Image>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let is_visible = self.requests.borrow().visible.iter().any(|shown| shown == url);
        if is_visible || self.avatar.as_deref() == Some(url) {
            return true;
        }
        let is_close = self.requests.borrow().built.contains(url) || self.tv.decoded.iter().any(|near| **near == *url);
        if let Some(image) = image.filter(|_| is_close) {
            image.clone().get_render_image(window, cx);
        }
        false
    }

    /// What lies around and over every page.
    pub(super) fn tv_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let paint = self.tv.paint;
        let time = jiff::Zoned::now().strftime(clock_format()).to_string();
        let clock = |shift: f32| {
            div()
                .absolute()
                .right(u(RIGHT - shift))
                .top(u(50. + shift))
                .text_size(u(32.))
                .line_height(u(44.))
                .font_weight(FontWeight::MEDIUM)
                .child(time.clone())
        };
        let bounds = self.tv.bounds.clone();
        let measure = canvas(
            move |page, window, _| {
                if bounds.replace(page) != page {
                    window.on_next_frame(|window, _| window.refresh());
                }
            },
            |_, _, _, _| {},
        );
        let mut parts = vec![
            measure.absolute().inset_0().into_any_element(),
            clock(2.).text_color(paint.paper.opacity(0.8)).into_any_element(),
            {
                let clock = clock(0.).text_color(paint.ink);
                let mut clock = self.styles.look(clock, CLOCK_LOOK);
                if clock
                    .style()
                    .text
                    .color
                    .is_some_and(|color| (color.l - paint.paper.l).abs() < 0.3)
                {
                    clock = clock.text_color(paint.ink);
                }
                clock.into_any_element()
            },
        ];
        let sign = match &self.group {
            _ if !self.selected_items.is_empty() => Some(self.tv_selection_sign(cx)),
            Some(group) => Some(self.tv_group_sign(&group.name, cx)),
            None => self.tv_playing_sign(window, cx),
        };
        parts.extend(sign.map(|sign| {
            // The clock is there once more without being seen, because its width depends on the time and the font.
            let clock = div().flex_none().text_size(u(32.)).line_height(u(44.));
            let clock = clock.font_weight(FontWeight::MEDIUM).child(time.clone());
            let clock = self.styles.look(clock, CLOCK_LOOK).invisible();
            let place = div().absolute().right(u(RIGHT)).top(u(46.)).flex().items_center();
            place.gap(u(24.)).child(sign).child(clock).into_any_element()
        }));
        let has_icons = !matches!(self.tv_form(), Some(Form::Title | Form::Edit));
        if self.tv.menu.is_none() && has_icons {
            let (_, height) = self.tv_size(window);
            let shown = self.tv_entries();
            let shown: Vec<_> = shown.iter().map(|entry| (&entry.name, entry.is_here)).collect();
            let key = key((
                shown,
                self.avatar.as_ref().is_some_and(|url| self.images.contains_key(url)),
                self.downloads
                    .overview
                    .progress
                    .as_ref()
                    .map(|progress| progress.percent().map(f64::round).map(f64::to_bits)),
            ));
            let rail = self.tv_part(("rail", 0), key, (144., height), cx, || |app, _, cx| app.tv_rail(cx));
            let is_old = self.tv_form().is_none();
            // The usual form of a page has pictures and lists that reach below the icons.
            let shade = linear_gradient(
                90.,
                linear_color_stop(paint.paper, 0.45),
                linear_color_stop(paint.paper.opacity(0.), 1.),
            );
            parts.push(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .w(u(LEFT))
                    .h_full()
                    .when(is_old, |d| d.bg(shade))
                    .child(rail)
                    .into_any_element(),
            );
        }
        if self.tv.menu.is_some() {
            self.tv_keep_entry();
            parts.push(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .bg(rgba(0x00000073))
                    .into_any_element(),
            );
            parts.push(self.tv_menu(window, cx));
        }
        self.tv_follow_dialog(cx);
        self.tv_follow_card();
        self.tv_follow_remote();
        if self.tv.list.is_some() && self.photos.is_none() && self.reader.is_none() {
            let lines = self.tv_keep_line(cx);
            parts.push(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .bg(rgba(0x00000073))
                    .into_any_element(),
            );
            parts.push(self.tv_list(lines, cx));
        }
        parts.extend(self.tv_notice(54., cx));
        parts
    }

    /// The message of the app for as long as it takes to read it.
    fn tv_notice(&mut self, bottom: f32, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.notice.is_empty() {
            self.tv.toast = None;
            return None;
        }
        if self.tv.toast.as_ref().is_none_or(|(text, _)| *text != self.notice) {
            let time = TOAST.max(LETTER * self.notice.chars().count().min(300) as u32);
            let task = cx.spawn(async move |this, cx| {
                cx.background_executor().timer(time).await;
                let _ = this.update(cx, |app, cx| {
                    app.notice.clear();
                    cx.notify();
                });
            });
            self.tv.toast = Some((self.notice.clone(), task));
            self.tv.message = self.notice.clone();
        }
        Some(self.tv_toast(&self.notice, bottom))
    }

    /// Says on every page that others in the group can pause and seek here.
    fn tv_group_sign(&self, name: &str, cx: &mut Context<Self>) -> Div {
        let open = cx.listener(|app, _, _, cx| app.go(Page::SyncPlay, cx));
        self.tv_sign(IconName::Users, name.to_owned(), open)
    }

    /// A few words next to the clock.
    fn tv_sign(
        &self,
        icon: IconName,
        text: String,
        open: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Div {
        let paint = &self.tv.paint;
        div()
            .max_w(u(GROUP))
            .h(u(52.))
            .px(u(20.))
            .rounded(u(26.))
            .bg(paint.paper.opacity(0.6))
            .flex()
            .items_center()
            .gap(u(14.))
            .text_size(u(26.))
            .line_height(u(36.))
            .text_color(paint.dim(0.85))
            .on_mouse_down(MouseButton::Left, open)
            .child(Icon::new(icon).size(u(30.)))
            .child(div().min_w_0().truncate().child(text))
    }

    /// A message for a short time.
    fn tv_toast(&self, text: &str, bottom: f32) -> AnyElement {
        let toast = div()
            .max_w(u(1200.))
            .px(u(36.))
            .py(u(20.))
            .rounded(u(16.))
            .bg(rgb(0x2c2c2c))
            .text_color(white())
            .text_size(u(28.))
            .line_height(u(38.))
            .shadow_lg()
            .child(text.to_owned());
        div()
            .absolute()
            .left_0()
            .right_0()
            .bottom(u(bottom))
            .flex()
            .justify_center()
            .child(self.styles.look(toast, "toastContainer > toast"))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Hsla, Instant, SECOND_PRESS, StyleRefinement, Styled, TextStyleRefinement, Tv, hsla, lightness, readable,
    };

    #[test]
    fn a_text_of_the_theme_has_to_be_readable_on_its_ground() {
        let (dark, light) = (hsla(0., 0., 0.1, 1.), hsla(0., 0., 0.9, 1.));
        let is_kept = |color: Hsla, ground: f32| {
            let mut text = TextStyleRefinement {
                color: Some(color),
                ..Default::default()
            };
            readable(&mut text, ground);
            text.color.is_some()
        };
        assert!(is_kept(light, 0.1) && !is_kept(dark, 0.1));
        // On a light box dark words are the right ones, and light ones on a page that shines through.
        let solid = StyleRefinement::default().bg(light);
        assert!(is_kept(dark, lightness(&solid, 0.1)) && !is_kept(light, lightness(&solid, 0.1)));
        let thin = StyleRefinement::default().bg(light.opacity(0.1));
        assert!(is_kept(light, lightness(&thin, 0.1)) && !is_kept(dark, lightness(&thin, 0.1)));
        assert_eq!(lightness(&StyleRefinement::default(), 0.1), 0.1);
    }

    #[test]
    fn an_ok_soon_after_the_selection_has_moved_does_nothing() {
        let mut tv = Tv::default();
        assert!(!tv.is_late("enter"));
        tv.moved_at = Some(Instant::now());
        assert!(tv.is_late("enter") && tv.is_late("enter"));
        // Any other key works, and the next OK belongs to it.
        assert!(!tv.is_late("down") && !tv.is_late("enter"));
        tv.moved_at = Instant::now().checked_sub(SECOND_PRESS);
        assert!(!tv.is_late("enter"));
    }
}
