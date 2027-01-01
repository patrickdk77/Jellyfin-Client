//! The small TV on the pages of the themes: Home and the page of a film as they look with the theme that is shown, drawn
//! by the same code and with the same measures as the real ones.
use super::{
    card::{Cards, Finishes, Shape},
    home::{AT_SIDE, FULL, Fact, ROW, Space, TITLE, Words, faded},
    settings::{Group, Opened},
    title::{BUTTON, Piece, SHADOW},
    *,
};
use crate::{
    preview::{KASAFIN, Shown, shown_themes},
    styles::State,
};
use jfc_core::themes::{ThemeInfo, catalog};
use look::{Look, Place as Web};
use std::rc::Rc;

/// The space between the lines and the small pages, and between the two pages.
const GAP: f32 = 32.;
/// The lines have this width at least.
const LINES: f32 = 560.;
/// Two small pages are there only if they have this width, else there is a larger Home alone.
const PAGE: f32 = 420.;
/// The names of what is shown, and how far it is loaded, below the pages.
const BELOW: f32 = 96.;

/// Where the small pages are, at the right side of the lines.
pub(super) struct Room {
    left: f32,
    top: f32,
    width: f32,
    pages: usize,
    /// The width that is left for the lines.
    pub(super) lines: f32,
}

impl Room {
    /// Shares a part of the page. The small pages have the shape of the screen, `ratio` is its height for a width of 1.
    pub(super) fn of((left, width): (f32, f32), (top, end): (f32, f32), ratio: f32) -> Self {
        let height = (end - top - BELOW).max(0.);
        let two = (height - GAP) / 2. / ratio;
        let pages = if two >= PAGE { 2 } else { 1 };
        let most = if pages == 2 { two } else { height / ratio };
        let page = most.min(width - LINES - GAP).max(1.);
        let lines = width - page - GAP;
        Self {
            left: left + lines + GAP,
            top,
            width: page,
            pages,
            lines,
        }
    }
}

/// Draws an element with another size for everything that is measured in rem.
struct Scaled {
    rem: Pixels,
    child: AnyElement,
}

impl Element for Scaled {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let child = &mut self.child;
        let layout = window.with_rem_size(Some(self.rem), |window| child.request_layout(window, cx));
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let child = &mut self.child;
        window.with_rem_size(Some(self.rem), |window| child.prepaint(window, cx));
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let child = &mut self.child;
        window.with_rem_size(Some(self.rem), |window| child.paint(window, cx));
    }
}

impl Desktop {
    /// The themes that the small pages show: the ones that are on, or the choice that is selected before it is pressed.
    /// `None` if the open page is not about themes. `line` is the name of the selected line.
    pub(super) fn tv_shown_themes(&self, line: Option<&str>) -> Option<Vec<String>> {
        let place = &self.tv.place;
        if self.page != Page::Themes && (self.page != Page::Settings || place.group != Group::Themes) {
            return None;
        }
        let enabled = self.styles.enabled();
        let find = |id: &str| catalog::themes().iter().find(|theme| theme.id == id);
        // After OK the line is still selected. What is on shows itself, and not what another press would do.
        let line = line.filter(|line| !enabled.iter().any(|source| source == line));
        match &place.opened {
            Opened::Theme(id) if id == KASAFIN => Some(Vec::new()),
            Opened::Theme(id) => Some(shown_themes(&enabled, Some(find(id)?), line)),
            Opened::Nothing if line == Some(KASAFIN) => Some(Vec::new()),
            Opened::Nothing => {
                let own = self.styles.local().iter().map(|theme| theme.source.as_str());
                let own = line.filter(|line| own.into_iter().any(|source| source == *line));
                Some(shown_themes(&enabled, line.and_then(find), own))
            }
            Opened::Css | Opened::Color(_) => Some(enabled),
            _ => None,
        }
    }

    /// Draws something with the look of a theme that does not have to be on.
    fn tv_with_look<T>(&mut self, look: Rc<Look>, draw: impl FnOnce(&mut Self) -> T) -> T {
        look::with(look, || {
            let paint = Paint::of_theme();
            let paint = std::mem::replace(&mut self.tv.paint, paint);
            let finishes = Finishes::new(&self.tv.paint);
            let finishes = std::mem::replace(&mut self.tv.finishes, finishes);
            let drawn = draw(self);
            (self.tv.paint, self.tv.finishes) = (paint, finishes);
            drawn
        })
    }

    /// The backdrops of the first title of Home and of the film, made from the pictures on their cards.
    fn tv_make_backdrops(&mut self, cx: &mut Context<Self>) {
        let home = self.sample.wide.first().and_then(|title| title.picture.clone());
        let pictures = [(home, AT_SIDE), (self.sample.backdrop.clone(), FULL)];
        let known = key(pictures
            .each_ref()
            .map(|(picture, _)| picture.as_ref().map(|picture| picture.id())));
        if self.tv.backdrops.as_ref().is_some_and(|(old, _)| *old == known) {
            return;
        }
        self.tv_free_backdrops(cx);
        let has_backdrops = self.settings.ui.backdrops;
        let pictures = pictures.map(|(picture, fade)| (picture.filter(|_| has_backdrops), fade));
        self.tv.backdrops = Some((known, [None, None]));
        let made = cx.background_spawn(async move { pictures.map(|(picture, fade)| faded(&picture?.bytes, fade)) });
        cx.spawn(async move |this, cx| {
            let made = made.await;
            let _ = this.update(cx, |app, cx| {
                if let Some((_, pictures)) = app.tv.backdrops.as_mut().filter(|(key, _)| *key == known) {
                    *pictures = made;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Forgets the small pages with their look, when they are not on the screen any more.
    pub(super) fn tv_close_trial(&mut self, cx: &mut Context<Self>) {
        self.tv_free_backdrops(cx);
        self.tv.parts.borrow_mut().retain(|(name, _), _| *name != "trial");
    }

    fn tv_free_backdrops(&mut self, cx: &mut Context<Self>) {
        for picture in self
            .tv
            .backdrops
            .take()
            .into_iter()
            .flat_map(|(_, pictures)| pictures)
            .flatten()
        {
            cx.drop_image(picture, None);
        }
    }

    /// The small pages for these themes, with what they show below them.
    pub(super) fn tv_trial(&mut self, shown: Vec<String>, room: &Room, window: &Window, cx: &mut Context<Self>) -> Div {
        let (screen, bottom) = self.tv.screen;
        let share = room.width / screen;
        let height = bottom * share;
        let unit = self.styles.web_window().1 * share;
        let name = theme_names(&shown, self.styles.local());
        self.load_sample();
        let small = self.styles.trial(shown, unit, look::Form::Tv, cx);
        self.tv_make_backdrops(cx);
        let paint = self.tv.paint;
        let frame = |n: usize| {
            let frame = div().absolute().left_0().top(u(n as f32 * (height + GAP)));
            let frame = frame.w(u(room.width)).h(u(height));
            frame.overflow_hidden().bg(paint.dim(0.06))
        };
        let backdrops = self.tv.backdrops.as_ref();
        let backdrops = backdrops.map(|(key, made)| (*key, made.each_ref().map(Option::is_some)));
        let pages = (0..room.pages).map(|n| match &small.look {
            Some(look) => {
                let sample = (
                    &self.sample.film.name,
                    self.sample.wide.len(),
                    self.sample.posters.len(),
                );
                let time = jiff::Zoned::now().strftime(clock_format()).to_string();
                let known = (Rc::as_ptr(look) as usize, time);
                let key = key((
                    known,
                    look.drawn(),
                    unit.to_bits(),
                    sample,
                    backdrops,
                    screen.to_bits(),
                    bottom.to_bits(),
                ));
                let (look, rem) = (look.clone(), window.rem_size() * share);
                let part = self.tv_part(("trial", n), key, (room.width, height), cx, || {
                    move |app, _, cx| {
                        let page = app.tv_with_look(look.clone(), |app| {
                            if n == 0 {
                                app.tv_small_home()
                            } else {
                                app.tv_small_film()
                            }
                        });
                        if look.has_asked() {
                            // The grounds are drawn at the end of a frame, and this one has passed that.
                            let app = cx.weak_entity();
                            cx.defer(move |cx| _ = app.update(cx, |_, cx| cx.notify()));
                        }
                        let page = page.w(u(screen)).h(u(bottom)).into_any_element();
                        Scaled { rem, child: page }.into_any_element()
                    }
                });
                // The parts of the small page are not for the pointer.
                let edge = div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .border(u(2.))
                    .border_color(paint.dim(0.2));
                frame(n).child(part).child(edge)
            }
            None => frame(n),
        });
        let pages: Vec<_> = pages.collect();
        let below = room.pages as f32 * (height + GAP) - GAP + 12.;
        let line = |size: f32| div().text_size(u(size)).line_height(u(size * 1.4));
        let name = line(26.).truncate().text_color(paint.dim(0.85)).child(name);
        let words = match &small.state {
            // It starts with a long address, so it takes the line of the name too, which is next to it in the list.
            State::Failed(problems) => {
                let reason = line(24.).line_clamp(2).text_ellipsis().text_color(paint.error());
                div().child(reason.child(problems.join(", ")))
            }
            State::Loading => {
                let state = line(24.).truncate().text_color(paint.dim(0.72));
                div().child(name).child(state.child(t!("Loading...")))
            }
            State::There => div().child(name),
        };
        let words = words.absolute().top(u(below)).left_0().w(u(room.width));
        let place = div().absolute().left(u(room.left)).top(u(room.top));
        place.w(u(room.width)).children(pages).child(words)
    }

    /// The ground of a small page with the time on it.
    fn tv_trial_page(&self, place: Web) -> Div {
        let page = div().relative().overflow_hidden().bg(look::page(0x101010));
        let page = look::now().page(place, page);
        let page = Part::Page.font(page).text_color(self.tv.paint.ink);
        let clock = div()
            .absolute()
            .right(u(RIGHT))
            .top(u(50.))
            .text_size(u(32.))
            .line_height(u(44.));
        let time = jiff::Zoned::now().strftime(clock_format()).to_string();
        page.child(self.tv_clock(clock.font_weight(FontWeight::MEDIUM)).child(time))
    }

    /// The titles of the user's own Home, or the names of a row without any.
    fn tv_sample_names(&self, titles: &[Shown]) -> Vec<Shown> {
        if titles.is_empty() {
            vec![Shown::default(); 9]
        } else {
            titles.to_vec()
        }
    }

    fn tv_small_home(&self) -> Div {
        let (screen, bottom) = self.tv.screen;
        let row = ROW.min(bottom - 606.).max(120.);
        let wide = self.tv_sample_names(&self.sample.wide);
        let words = Words {
            name: wide[0].name.clone(),
            facts: vec![Fact::Text(wide[0].line.clone())],
            ..Default::default()
        };
        let words = if wide[0].name.is_empty() {
            self.tv_sample_words()
        } else {
            words
        };
        let space = Space {
            top: 96.,
            width: 900.,
            height: row,
            size: 68.,
            small: 48.,
            most: 26,
            gaps: [20., 22.],
            lines: 3,
            inset: 0.,
        };
        let cards = Cards::of(Shape::Wide);
        let below = row + TITLE + cards.height() + 32.;
        let libraries = self.tv_sample_names(&self.sample.libraries);
        let posters = self.tv_sample_names(&self.sample.posters);
        let after = below + TITLE + cards.height() + 32.;
        let place = |x: f32, y: f32| div().absolute().left(u(x)).top(u(y));
        let heading = |name: &str, y: f32| self.tv_heading(Web::Home, name.to_owned().into(), (LEFT, y, screen - LEFT));
        let added = t!("Recently Added in %{library}", library = t!("Movies"));
        let picture = self.tv.backdrops.as_ref().and_then(|(_, pictures)| pictures[0].clone());
        let picture = picture.map(|picture| self.tv_hero_picture(picture));
        self.tv_trial_page(Web::Home)
            .children(picture)
            .child(self.tv_small_rail())
            .child(
                place(LEFT, 0.)
                    .w(u(screen - LEFT))
                    .h(u(row))
                    .child(self.tv_draw_words(&words, space)),
            )
            .child(heading(t!("Continue Watching"), row))
            .child(place(LEFT, row + TITLE).child(self.tv_sample_cards(&wide, None, Some(0), cards)))
            .child(heading(t!("My Media"), below))
            .child(place(LEFT, below + TITLE).child(self.tv_sample_cards(
                &libraries,
                Some("CollectionFolder"),
                None,
                cards,
            )))
            .child(heading(&added, after))
            .child(place(LEFT, after + TITLE).child(self.tv_sample_cards(
                &posters,
                None,
                None,
                Cards::of(Shape::Poster),
            )))
    }

    /// The icons of the menu, which is closed. The first one after the search is the page.
    fn tv_small_rail(&self) -> Div {
        let paint = &self.tv.paint;
        let name = self.store.get().active().map(|server| server.user_name.clone());
        let icons = [
            IconName::Search,
            IconName::House,
            IconName::Clapperboard,
            IconName::Tv,
            IconName::Music,
            IconName::Star,
            IconName::Settings,
        ];
        let icons = icons.into_iter().enumerate().map(|(n, icon)| {
            let mark = div().absolute().left(u(14.)).top(u(20.)).w(u(6.)).h(u(32.));
            let mark = (n == 1).then(|| mark.rounded(u(3.)).bg(paint.accent));
            let line = div()
                .relative()
                .w(u(144.))
                .h(u(72.))
                .mb(u(8.))
                .flex()
                .items_center()
                .justify_center();
            let color = if n == 1 { paint.ink } else { paint.dim(0.62) };
            line.text_color(color)
                .child(Icon::new(icon).size(u(44.)))
                .children(mark)
        });
        let face = div()
            .ml(u(40.))
            .mb(u(44.))
            .child(self.tv_face(&name.unwrap_or_default(), 64.));
        div().absolute().left_0().top_0().pt(u(54.)).child(face).children(icons)
    }

    /// The film of the user's own Home that the page of a film shows.
    fn tv_sample_words(&self) -> Words {
        let sample = &self.sample;
        let name = if sample.film.name.is_empty() {
            t!("Movies").to_owned()
        } else {
            sample.film.name.clone()
        };
        let facts = sample.facts.iter().cloned().map(Fact::Text);
        Words {
            name,
            facts: facts.chain(sample.rating.clone().map(Fact::Tag)).collect(),
            plot: sample.plot.clone(),
            ..Default::default()
        }
    }

    fn tv_small_film(&self) -> Div {
        let (screen, bottom) = self.tv.screen;
        let words = self.tv_sample_words();
        let space = title::space((screen, bottom), &words, false, 2);
        let place = |x: f32, y: f32| div().absolute().left(u(x)).top(u(y));
        let small = |icon, size| Piece::new(Some((icon, size)), String::new());
        let buttons = [
            (Piece::new(Some((IconName::Play, 34.)), t!("Play").into()), Part::Play),
            (small(IconName::Check, 34.), Part::Button),
            (small(IconName::Heart, 34.), Part::Button),
            (small(IconName::Ellipsis, 34.), Part::Button),
        ];
        let buttons = buttons.iter().enumerate();
        let buttons = buttons.map(|(n, (piece, part))| self.tv_button(&self.tv.paint, piece, n == 0, BUTTON, *part));
        let buttons = place(RIGHT, space.height).flex().gap(u(20.)).children(buttons);
        let track = self.tv_chip(
            Some(IconName::Layers),
            "1080p",
            Part::Tracks.at(Web::Title),
            false,
            false,
        );
        let tracks = space.height + title::LINE[0];
        let end = tracks + 60. + 34.;
        let cast = self.tv_heading(Web::Title, t!("Cast & Crew").into(), (RIGHT, end, screen - 2. * RIGHT));
        let shape = title::person_shape();
        let persons = self.tv_sample_cards(&vec![Shown::default(); 9], Some("Person"), None, Cards::of(shape));
        let picture = self.tv.backdrops.as_ref().and_then(|(_, pictures)| pictures[1].clone());
        let picture = picture.map(|picture| {
            let picture = img(picture).absolute().left_0().top_0().w(u(screen));
            picture.h(u(screen * 9. / 16.))
        });
        self.tv_trial_page(Web::Title)
            .children(picture)
            .child(
                place(RIGHT - SHADOW, 0.)
                    .w(u(space.width + 2. * SHADOW))
                    .h(u(space.height))
                    .child(self.tv_draw_words(&words, space)),
            )
            .child(buttons)
            .child(place(RIGHT, tracks).child(track))
            .child(cast)
            .child(place(RIGHT, end + TITLE).child(persons))
    }
}

/// The names of what the small pages show, like "Obsidian" or "Flow, Compact slideshow on phones".
fn theme_names(shown: &[String], local: &[ThemeInfo]) -> String {
    let own = |source: &String| local.iter().find(|theme| theme.source == *source);
    let names = shown.iter().filter_map(|source| match catalog::find(source) {
        Some((_, variant)) => Some(variant.name.as_str()),
        None => own(source).map(|theme| theme.name.as_str()),
    });
    let names: Vec<_> = names.collect();
    if names.is_empty() {
        "Kasafin".into()
    } else {
        names.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::{BELOW, GAP, LINES, Room, ThemeInfo, theme_names};

    #[test]
    fn the_small_pages_are_next_to_the_lines_and_inside_of_the_page() {
        // The screen at a scale of 85, 100, 130, 170 and 200 percent, and where the lines start there.
        for (screen, bottom, left) in [
            (2259_f32, 1271_f32, 668_f32),
            (1920., 1080., 668.),
            (1477., 831., 160.),
            (1129., 635., 160.),
            (960., 540., 160.),
        ] {
            let (width, top, end, ratio) = (screen - left - 96., 150., bottom - 54., bottom / screen);
            let room = Room::of((left, width), (top, end), ratio);
            let pages = room.pages as f32 * (room.width * ratio + GAP) - GAP;
            assert!(room.left + room.width <= left + width + 1., "{screen}: too wide");
            assert!(top + pages + BELOW <= end + 1., "{screen}: too high");
            assert!(
                room.lines >= LINES && left + room.lines + GAP <= room.left + 1.,
                "{screen}: they overlap"
            );
            assert!(room.width >= 100., "{screen}: nobody sees anything");
        }
        // A TV with the usual scale shows both.
        assert_eq!(Room::of((668., 1156.), (150., 1026.), 0.5625).pages, 2);
    }

    #[test]
    fn the_name_says_what_is_shown() {
        assert_eq!(theme_names(&[], &[]), "Kasafin");
        let own = ThemeInfo {
            source: "local:mine.css".into(),
            name: "Mine".into(),
            ..Default::default()
        };
        let shown = ["catalog:jellythemes/Void".into(), own.source.clone()];
        assert_eq!(theme_names(&shown, &[own]), "Void, Mine");
    }
}
