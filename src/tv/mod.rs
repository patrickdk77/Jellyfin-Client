//! The interface on a TV: a menu at the left side instead of the header, and pages for a remote. What is selected is
//! an index and not a position of the pointer. Pages that have no form for a TV yet show their usual one in the frame.
use super::*;
use gpui_kit::{assets::IconName, component::Icon};
use jfc_core::api::{ImageKind, ImageOptions};
use std::ops::Range;

mod card;
mod home;
mod library;
mod list;
mod menu;
mod part;

use list::Kind;
use part::key;

/// Where the usual form of a page starts, in rem. It keeps `TV_SIDE` to the edges itself.
pub(super) const INSIDE: f32 = 2.5;
pub(super) const ABOVE: f32 = 2.75;
/// The left edge of a page. All sizes here are pixels of a screen with 1920x1080, and `u` makes rem of them.
const LEFT: f32 = 176.;
const RIGHT: f32 = 96.;
/// The keys that arrive closer than this come from a key that is held.
const HELD: Duration = Duration::from_millis(200);
const TOAST: Duration = Duration::from_secs(6);

fn u(pixels: f32) -> Rems {
    rems(pixels / 32.)
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Spot {
    #[default]
    Cards,
    Chips,
    Letters,
    /// Something above or below that the page does not draw itself, like the bar of the music that plays. The pointer
    /// selects there.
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
    /// The title in a grid.
    at: usize,
    chip: Option<usize>,
    letter: usize,
}

impl Place {
    pub(super) fn take(&mut self) -> Self {
        let mut place = std::mem::take(self);
        if matches!(place.spot, Spot::Outside { .. }) {
            place.spot = Spot::Cards;
        }
        place
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Form {
    Rows,
    Grid,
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
    /// The pictures on the screen that are not here yet.
    wanted: std::cell::RefCell<std::collections::HashSet<Arc<str>>>,
    /// The selected entry while the menu is open.
    menu: Option<usize>,
    entries: ScrollHandle,
    list: Option<list::List>,
    /// What the titles of the library can be filtered by.
    facets: Option<media::FilterOptions>,
    chips: ScrollHandle,
    grid: UniformListScrollHandle,
    /// The height of the page. The bar of the music that plays takes a part of the window.
    height: std::rc::Rc<std::cell::Cell<Pixels>>,
    /// The whole answer of the server is here.
    is_complete: bool,
    /// The server has sent an error instead.
    pub(super) has_failed: bool,
    /// Nothing on the page was selected yet.
    is_new: bool,
    /// Loads the part of a long list that the selection comes close to.
    part: Option<Task<()>>,
    /// The titles whose pictures are decoded, and the pictures.
    near: Range<usize>,
    decoded: Vec<Arc<str>>,
    held: Option<(String, Instant, usize)>,
    /// The letter that is shown in the middle while a key is held.
    letter: Option<(char, Task<()>)>,
    hero: home::Hero,
    toast: Option<(String, Task<()>)>,
}

impl Tv {
    /// Closes what lies over the page.
    pub(super) fn close(&mut self) {
        self.menu = None;
        self.list = None;
        self.facets = None;
        self.is_new = true;
    }

    pub(super) fn load(&mut self, is_complete: bool) {
        self.is_complete = is_complete;
        self.has_failed = false;
        self.part = None;
        self.near = 0..0;
        self.decoded.clear();
        self.art.get_mut().clear();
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
}

impl Paint {
    fn dim(&self, strength: f32) -> Hsla {
        self.ink.opacity(strength)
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

/// Takes the background of a theme for a list or menu over the page. A theme may count on a blur behind it, which not
/// every renderer has.
fn over(mut panel: Div, paint: &Paint) -> Div {
    let base = paint.panel().l;
    let ground = solid(panel.style()).map_or(base, |color| color.l * color.a + base * (1. - color.a));
    if (ground - paint.ink.l).abs() < 0.4 {
        panel.style().background = None;
    }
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
        if !is_tv() || self.client.is_none() {
            return None;
        }
        match &self.page {
            Page::Home => Some(Form::Rows),
            Page::Library(_, _, options) if matches!(options.tab(), "Suggestions" | "Upcoming") => Some(Form::Rows),
            Page::Library(..) | Page::Favorites | Page::Playlists => Some(Form::Grid),
            _ => None,
        }
    }

    fn tv_paint(&self) -> Paint {
        let (ink, paper) = self.styles.page_colors();
        let (white, black) = (white(), rgb(0x101010).into());
        let (fill, on_fill) = if paper.l > 0.6 { (black, white) } else { (white, black) };
        let accent = self.styles.custom_color("accent").map(Hsla::from);
        let accent = accent.or_else(|| card::accent(&self.styles));
        Paint {
            ink,
            paper,
            fill,
            on_fill,
            accent: accent.unwrap_or(rgb(0x00a4dc).into()),
        }
    }

    /// Width and height of the page in the pixels of `u`.
    fn tv_size(&self, window: &Window) -> (f32, f32) {
        let mut size = window.viewport_size();
        let height = self.tv.height.get();
        if height > px(0.) {
            size.height = size.height.min(height);
        }
        let side = |side: Pixels| side / window.rem_size() * 32.;
        (side(size.width), side(size.height))
    }

    /// The selection is not where the pointer is.
    pub(super) fn tv_owns_keys(&self) -> bool {
        self.tv.menu.is_some()
            || self.tv.list.is_some()
            || (self.tv_form().is_some() && !self.tv_is_outside() && !self.tv_is_covered())
    }

    /// Whether the page shows the selection there. Below a dialog it shows none.
    fn tv_selects(&self, spot: Spot) -> bool {
        self.tv.place.spot == spot && !self.tv_is_covered()
    }

    fn tv_is_covered(&self) -> bool {
        self.watching()
            || self.photos.is_some()
            || self.reader.is_some()
            || self.media_dialog.is_some()
            || self.plugins.has_dialog()
    }

    /// Runs while no key is pressed, and says whether the pointer has to select something.
    pub(super) fn tv_aims_at_old(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        if !is_tv() {
            return true;
        }
        if self.tv.menu.is_some() || self.tv.list.is_some() {
            return false;
        }
        if self.tv_form().is_none() || self.tv_is_covered() {
            if std::mem::take(&mut self.tv.is_new) && self.aim_at.is_none() && self.client.is_some() {
                // Play on a title, and on other pages what is first.
                let (x, y) = if matches!(self.page, Page::Details(_)) {
                    (640., 610.)
                } else {
                    (LEFT, 0.)
                };
                self.aim_at = Some(point(u(x), u(y)).map(|side| side.to_pixels(window.rem_size())));
            }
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

    fn tv_come_back(&mut self) {
        let rows = self.tv_shelves().len();
        let place = &mut self.tv.place;
        place.spot = Spot::Cards;
        place.row = place.row.min(rows.saturating_sub(1));
    }

    /// Nothing will come any more.
    fn tv_is_empty(&self) -> bool {
        (self.tv.is_complete || self.tv.has_failed) && !self.tv_has_cards()
    }

    fn tv_has_cards(&self) -> bool {
        match self.tv_form() {
            Some(Form::Rows) => !self.tv_shelves().is_empty(),
            _ => self.content.rows.iter().any(|(_, items)| !items.is_empty()),
        }
    }

    /// Handles a key of the remote. Without a rule of its own the key moves the pointer.
    pub(super) fn tv_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if key == "escape" && self.client.is_some() && !self.watching() && self.media_dialog.take().is_some() {
            return true;
        }
        if self.client.is_none()
            || self.tv_is_covered()
            || !matches!(key, "up" | "down" | "left" | "right" | "enter" | "escape")
        {
            return false;
        }
        if self.tv.list.is_some() {
            self.tv_list_key(key, window, cx);
            return true;
        }
        if let Some(at) = self.tv.menu {
            return self.tv_menu_key(at, key, window, cx);
        }
        if key == "escape" {
            return self.tv_back(cx);
        }
        let Some(form) = self.tv_form() else {
            let is_at_edge = key == "left" && !self.has_next("left", window);
            if is_at_edge {
                self.tv_open_menu();
            }
            return is_at_edge;
        };
        match self.tv.place.spot {
            Spot::Outside { .. } if key == "enter" => self.click(window, cx),
            Spot::Outside { .. } if self.has_next(key, window) => self.step(key, window, cx),
            Spot::Outside { .. } if key == "left" => self.tv_open_menu(),
            Spot::Outside { below } => {
                if key == if below { "up" } else { "down" } {
                    self.tv_come_back();
                }
            }
            Spot::Chips => self.tv_chips_key(key, window, cx),
            Spot::Letters => self.tv_letters_key(key, window, cx),
            Spot::Cards if form == Form::Rows => self.tv_rows_key(key, window, cx),
            Spot::Cards => self.tv_grid_key(key, window, cx),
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
        if self.tv_has_outside(window) {
            self.tv.place.spot = Spot::Outside { below };
            self.aim(window, cx);
        }
    }

    /// The page, if it has a form for a TV.
    pub(super) fn tv_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if is_tv() {
            let paint = self.tv_paint();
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
        let form = self.tv_form()?;
        self.tv.wanted.get_mut().clear();
        let page = match (form, &self.page) {
            (_, Page::Home) => self.tv_home(window, cx),
            (form, _) => self.tv_library(form, window, cx),
        };
        Some(
            div()
                .relative()
                .size_full()
                .overflow_hidden()
                .child(page)
                .into_any_element(),
        )
    }

    /// Whether a picture that just came is on the screen. One that comes ahead of the selection is decoded, so that it
    /// is ready when its row appears.
    pub(super) fn tv_waits_for(
        &self,
        url: &str,
        image: Option<&Arc<Image>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.tv_form().is_none() || self.avatar.as_deref() == Some(url) || self.tv.wanted.borrow().contains(url) {
            return true;
        }
        if let Some(image) = image.filter(|_| self.tv.decoded.iter().any(|near| **near == *url)) {
            image.clone().get_render_image(window, cx);
        }
        false
    }

    /// What lies around and over every page.
    pub(super) fn tv_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let paint = self.tv.paint;
        let format = if has_24_hours() { "%H:%M" } else { "%-I:%M %p" };
        let time = jiff::Zoned::now().strftime(format).to_string();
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
        let height = self.tv.height.clone();
        let measure = canvas(
            move |page, window, _| {
                if height.replace(page.size.height) != page.size.height {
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
                let mut clock = self
                    .styles
                    .look(clock, "skinHeader > headerTop > headerRight > headerClock");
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
        if self.tv.menu.is_none() {
            let (_, height) = self.tv_size(window);
            let shown = self.tv_entries();
            let shown: Vec<_> = shown.iter().map(|entry| (&entry.name, entry.is_here)).collect();
            let key = key((
                shown,
                self.avatar.as_ref().is_some_and(|url| self.images.contains_key(url)),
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
        } else {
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
        if self.tv.list.is_some() {
            parts.push(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .bg(rgba(0x00000073))
                    .into_any_element(),
            );
            parts.push(self.tv_list(cx));
        }
        if self.notice.is_empty() {
            self.tv.toast = None;
        } else {
            if self.tv.toast.as_ref().is_none_or(|(text, _)| *text != self.notice) {
                let task = cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(TOAST).await;
                    let _ = this.update(cx, |app, cx| {
                        app.notice.clear();
                        cx.notify();
                    });
                });
                self.tv.toast = Some((self.notice.clone(), task));
            }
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
                .child(self.notice.clone());
            parts.push(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom(u(54.))
                    .flex()
                    .justify_center()
                    .child(self.styles.look(toast, "toastContainer > toast"))
                    .into_any_element(),
            );
        }
        parts
    }
}
