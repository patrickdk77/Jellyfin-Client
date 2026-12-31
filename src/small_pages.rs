//! The small pages that show a theme on a desktop: a Home and the page of a film, drawn with the parts and the colors of
//! that theme.
use super::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use look::{Form, Look};
use preview::{Sample, Shown};
use std::rc::Rc;
use styles::State;

/// The window that a small page stands for, in pixels of the web page. On a desktop it has the shape of the own one.
fn window_size(form: Form, shape: f32) -> (f32, f32) {
    match form {
        Form::Desktop => (1180., 1180. * shape.clamp(0.5, 0.8)),
        Form::Tv => (1280., 720.),
        Form::Phone => (412., 780.),
    }
}

impl Desktop {
    /// The small pages of these themes, next to each other if `room` is wide enough. They are not higher than it.
    pub(super) fn small_pages(
        &mut self,
        enabled: Vec<String>,
        room: Size<Pixels>,
        form: Form,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let own = window.viewport_size();
        let (width, height) = window_size(form, own.height / own.width);
        let rem = window.rem_size();
        let gap = rem;
        let has_two = form == Form::Phone || room.width > rem * 36.;
        let each = if has_two { (room.width - gap) / 2. } else { room.width };
        let unit = (f32::from(each) / width).min(f32::from(room.height) / height);
        // The parts of a theme are made anew for every size, so a window that grows does not do it for every pixel.
        let unit = (unit * 50.).floor() / 50.;
        self.load_sample();
        let small = self.styles.trial(enabled, unit, form, cx);
        let note = match &small.state {
            State::Loading => Some(t!("Loading...").to_owned()),
            State::Failed(problems) => problems.first().cloned(),
            State::There => None,
        };
        let frame = || {
            let frame = div().relative().flex_none().overflow_hidden().rounded_lg().border_1();
            let frame = frame.w(px(width * unit)).h(px(height * unit));
            frame.border_color(veil(0xffffff30))
        };
        let row = div().flex().justify_center().gap(gap);
        let Some(look) = small.look else {
            let empty = frame()
                .flex()
                .items_center()
                .justify_center()
                .bg(veil(0xffffff0c))
                .p_2()
                .children(note);
            return row.child(empty);
        };
        let settings = self.store.get();
        let name = settings
            .active()
            .map(|server| server.name.trim())
            .filter(|name| !name.is_empty());
        let name = name.unwrap_or("Kasafin").to_owned();
        let side = px(36. * unit);
        let logo = ui::logo(side, window, cx);
        let small = Small {
            look: look.clone(),
            form,
            unit,
            sample: &self.sample,
            width,
            name,
            logo,
        };
        look::with(look, || {
            let home = frame().child(small.home());
            row.child(home).children(has_two.then(|| frame().child(small.film())))
        })
        .children(note.map(|note| {
            let sign = div().absolute().top_2().right_2().px_2().py_1().rounded_md();
            sign.max_w(relative(0.94))
                .bg(panel(0x202124))
                .text_color(ink(0xf6f6f6))
                .text_sm()
                .child(note)
        }))
        .relative()
    }
}

/// Draws the small pages.
struct Small<'a> {
    look: Rc<Look>,
    form: Form,
    /// How large a pixel of the page is.
    unit: f32,
    sample: &'a Sample,
    /// The width of its page.
    width: f32,
    /// What the header calls the server.
    name: String,
    logo: Arc<RenderImage>,
}

impl Small<'_> {
    fn u(&self, size: f32) -> Pixels {
        px(size * self.unit)
    }

    /// The page of a small window with the header on it.
    fn window(&self, place: Place) -> Div {
        let page = div().size_full().flex().flex_col().overflow_hidden();
        let page = page
            .text_size(self.u(16.))
            .line_height(relative(1.4))
            .text_color(ink(0xf6f6f6));
        let page = self.look.page(place, page.bg(look::page(0x101010)));
        Part::Page.font(page).child(self.header(place == Place::Home))
    }

    fn sign(&self, icon: IconName, size: f32) -> Icon {
        Icon::new(icon).size(self.u(size))
    }

    fn header(&self, is_home: bool) -> Div {
        let (side, above) = self.look.header_gap();
        let header = Part::Header.dress(div().bg(panel(0x080808))).flex_none().relative();
        let header = header.mx(self.u(side)).mt(self.u(above)).h(self.u(64.)).px(self.u(20.));
        let is_narrow = self.form == Form::Phone;
        let tab = |name: &'static str, is_on: bool| {
            let part = if is_on { Part::TabOn } else { Part::Tab };
            let tab = div()
                .h(self.u(40.))
                .px(self.u(14.))
                .rounded(self.u(6.))
                .flex()
                .items_center();
            let tab = if is_on {
                tab.bg(raise_more(0x404040)).text_color(ink(0xffffff))
            } else {
                tab
            };
            part.on(tab).child(part.words(name))
        };
        let hides_second = Part::Tab.is_hidden() && !Part::TabOn.is_hidden();
        let tabs = div()
            .flex()
            .items_center()
            .gap(self.u(8.))
            .child(tab(t!("Home"), is_home));
        let tabs = tabs.children((!hides_second).then(|| tab(t!("Favorites"), false)));
        let more = [t!("Themes"), t!("Plugins"), t!("Settings")]
            .into_iter()
            .filter(|_| !is_narrow);
        let tabs = tabs.children(more.map(|name| tab(name, false)));
        let tabs = if Part::Tabs.at(Place::Home).is_boxed() {
            Part::Tabs.dress(div()).p(self.u(4.)).child(tabs)
        } else {
            tabs
        };
        let button = |icon| {
            let button = div()
                .size(self.u(36.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center();
            Part::HeaderButton.on(button).child(self.sign(icon, 20.))
        };
        let signs = [IconName::Cast, IconName::Search, IconName::CircleUser];
        let signs = signs.into_iter().skip(if is_narrow { 1 } else { 0 });
        let right = div().flex().items_center().gap(self.u(4.)).children(signs.map(button));
        let right = if Part::HeaderButtons.at(Place::Home).is_boxed() {
            Part::HeaderButtons
                .dress(div())
                .px(self.u(8.))
                .py(self.u(4.))
                .child(right)
        } else {
            right
        };
        let brand = (!Part::Logo.is_hidden()).then(|| {
            let logo = img(ImageSource::Render(self.logo.clone()))
                .size(self.u(36.))
                .flex_none();
            let name = (!is_narrow).then(|| self.name.clone());
            Part::HeaderTitle
                .on(div())
                .flex()
                .items_center()
                .gap(self.u(8.))
                .text_size(self.u(18.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(logo)
                .children(name)
        });
        header
            .flex()
            .items_center()
            .child(div().flex_1().flex().children(brand))
            .child(tabs)
            .child(div().flex_1().flex().justify_end().child(right))
    }

    fn heading(&self, place: Place, name: &'static str) -> Div {
        let part = Part::Heading.at(place);
        let heading = part.on(div().text_size(self.u(20.)).font_weight(FontWeight::MEDIUM));
        heading.mt(self.u(18.)).mb(self.u(8.)).child(part.words(name))
    }

    fn card(&self, place: Place, title: Option<&Shown>, is_library: bool, width: f32, height: f32) -> Div {
        let (whole, words, image) = if is_library {
            (Part::LibraryBox, Part::LibraryText, Part::LibraryImage)
        } else {
            (Part::CardBox, Part::CardText, Part::CardImage)
        };
        let (whole, words, image) = (whole.at(place), words.at(place), image.at(place));
        let picture = title.and_then(|title| title.picture.clone());
        let corners = self.u(6.);
        let ground = div().rounded(corners).bg(raise(0x252a31));
        let ground = match &picture {
            Some(_) => image.on(ground),
            None => image.round(Part::CardSign.at(place).dress(ground)),
        };
        let progress = title.map_or(0., |title| title.progress);
        let groove = Part::Progress.at(place);
        let bar = |width: f32| div().absolute().bottom_0().left_0().h(self.u(4.)).w(relative(width));
        let fill = Part::ProgressFill.at(place).on(bar(progress).bg(accent(0x00a4dc)));
        let bars = (progress > 0. && !groove.is_hidden()).then(|| {
            let groove = groove.is_boxed().then(|| groove.on(bar(1.)));
            groove.into_iter().chain([fill])
        });
        let ground = ground
            .relative()
            .w_full()
            .h(self.u(height))
            .overflow_hidden()
            .flex_none();
        let ground = ground.children(picture.map(|picture| {
            let picture = img(picture).size_full().rounded(corners).object_fit(ObjectFit::Cover);
            image.round(picture)
        }));
        let ground = ground.children(bars.into_iter().flatten());
        let line = |part: look::Spot, text: String, size: f32| {
            let text = if text.is_empty() {
                "\u{a0}".into()
            } else {
                part.words(text)
            };
            part.on(div()).w_full().truncate().text_size(self.u(size)).child(text)
        };
        let name = title.map(|title| title.name.clone()).unwrap_or_default();
        let more = title.map(|title| title.line.clone()).filter(|_| !is_library);
        let text = div().flex().flex_col().pt(self.u(4.));
        let text = if whole.is_boxed() {
            text.px(self.u(8.)).pb(self.u(7.))
        } else {
            text
        };
        let text = text.children((!words.is_hidden()).then(|| line(words, name, 16.)));
        let dim = |line: Div| Part::CardMore.at(place).on(line.text_color(dim(0xa9a9a9)));
        let text = text.children(more.map(|more| dim(line(Part::CardMore.at(place), more, 14.))));
        whole
            .dress(div().rounded(corners))
            .w(self.u(width))
            .flex_none()
            .child(ground)
            .child(text)
    }

    /// As many cards as there is room for, all of the same width.
    fn cards(&self, place: Place, titles: &[Shown], is_library: bool, count: usize, ratio: f32) -> Div {
        let (gap, _) = self.look.space(place).unwrap_or((14., 14.));
        let width = (self.width - self.margin() * 2. - gap * (count as f32 - 1.)) / count as f32;
        let cards = (0..count).map(|n| self.card(place, titles.get(n), is_library, width, width * ratio));
        div().flex().gap(self.u(gap)).children(cards)
    }

    fn margin(&self) -> f32 {
        if self.form == Form::Phone { 16. } else { 32. }
    }

    fn home(&self) -> Div {
        let place = Place::Home;
        let [few, some, many] = if self.form == Form::Phone { [2, 2, 3] } else { [4, 4, 7] };
        let page = div().flex_1().min_h_0().px(self.u(self.margin()));
        let page = page
            .child(self.heading(place, t!("My Media")))
            .child(self.cards(place, &self.sample.libraries, true, few, 0.5625))
            .child(self.heading(place, t!("Continue Watching")))
            .child(self.cards(place, &self.sample.wide, false, some, 0.5625))
            .child(self.heading(place, t!("Latest")))
            .child(self.cards(place, &self.sample.posters, false, many, 1.5));
        self.window(place).child(page)
    }

    fn film(&self) -> Div {
        let sample = self.sample;
        let margin = self.margin();
        let backdrop = sample.backdrop.clone();
        let fade = linear_gradient(
            180.,
            linear_color_stop(look::shade(0x03061030), 0.),
            linear_color_stop(self.look.page_at(Place::Title, 0.6, 0x08090a), 1.),
        );
        let top = div().absolute().inset_0().child(div().absolute().inset_0().bg(fade));
        let poster = Part::CardImage.at(Place::Title);
        let poster = poster.on(div().rounded(self.u(6.)).bg(raise(0x252a31)));
        let poster = poster.w(self.u(150.)).h(self.u(225.)).flex_none().overflow_hidden();
        let poster = poster.children(sample.film.picture.clone().map(|picture| {
            let picture = img(picture)
                .size_full()
                .rounded(self.u(6.))
                .object_fit(ObjectFit::Cover);
            Part::CardImage.at(Place::Title).round(picture)
        }));
        let name = if sample.film.name.is_empty() {
            t!("Movies").to_owned()
        } else {
            sample.film.name.clone()
        };
        let name = Part::Name
            .on(div().text_size(self.u(30.)).font_weight(FontWeight::SEMIBOLD))
            .child(Part::Name.words(name));
        let (fact, tag) = (Part::Facts.at(Place::Title), Part::Rating.at(Place::Title));
        let piece = |part: look::Spot, text: String| {
            let piece = div().child(text);
            if part.is_boxed() {
                part.dress(piece.rounded(self.u(3.))).px(self.u(7.))
            } else {
                piece
            }
        };
        let rating = sample.rating.clone();
        let rating = rating.map(|rating| piece(if tag.is_boxed() { tag } else { fact }, rating));
        let facts = div().text_color(ink(0xe0e5eb));
        let facts = if fact.is_boxed() { facts } else { fact.on(facts) };
        let facts = facts.flex().items_center().gap(self.u(15.));
        let facts = facts
            .children(sample.facts.iter().cloned().map(|text| piece(fact, text)))
            .children(rating);
        let round = |part: Part, icon| {
            let button = part.on(div().rounded_full().bg(raise(0x292929)));
            let button = button.size(self.u(40.)).flex().items_center().justify_center();
            button.child(self.sign(icon, 20.))
        };
        let play = Part::Play.dress(
            div()
                .rounded(self.u(6.))
                .bg(accent(0x007da5))
                .text_color(on_accent(0xffffff)),
        );
        let play = play
            .h(self.u(40.))
            .px(self.u(16.))
            .flex()
            .items_center()
            .gap(self.u(8.));
        let play = play.child(self.sign(IconName::Play, 20.)).child(t!("Play"));
        let hides_more = Part::More.is_hidden();
        let buttons = div().flex().items_center().gap(self.u(8.)).child(play);
        let buttons = buttons
            .child(round(Part::Button, IconName::Check))
            .child(round(Part::Heart, IconName::Star))
            .children((!hides_more).then(|| round(Part::More, IconName::EllipsisVertical)));
        let is_centered = Part::Name.at(Place::Title).is_centered();
        let words = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(self.u(9.))
            .child(name)
            .child(facts)
            .child(buttons);
        let words = words.when(is_centered, |words| words.items_center());
        let hero = div()
            .relative()
            .flex_none()
            .h(self.u(410.))
            .flex()
            .items_end()
            .gap(self.u(22.));
        let hero = hero.px(self.u(margin)).pb(self.u(18.));
        let picture = backdrop.map(|picture| {
            let picture = img(picture).absolute().inset_0().size_full();
            picture.object_fit(ObjectFit::Cover)
        });
        let has_poster = self.form != Form::Phone && !is_centered;
        let hero = hero
            .children(picture)
            .child(top)
            .children(has_poster.then_some(poster.relative()));
        let hero = hero.child(words.relative());
        let boxed = |part: Part, el: Div| {
            if part.at(Place::Title).is_boxed() {
                el.p(self.u(10.))
            } else {
                el
            }
        };
        let choice = Part::Tracks.on(div().rounded(self.u(6.)).bg(raise(0x292929)));
        let choice = choice.px(self.u(10.)).py(self.u(4.)).child("1080p H264");
        let tracks = boxed(Part::TracksBox, Part::TracksBox.dress(div()))
            .flex()
            .items_center()
            .gap(self.u(20.));
        let tracks = tracks
            .child(Part::TracksName.on(div()).child(t!("Video")))
            .child(choice);
        let plot = Part::Plot.on(div()).w_full().line_clamp(3).child(sample.plot.clone());
        let genres = boxed(Part::Groups, Part::Groups.dress(div())).flex().gap(self.u(20.));
        let genres = genres
            .child(Part::GroupName.on(div().text_color(dim(0xa9a9a9))).child(t!("Genres")))
            .child(Part::Link.on(div()).child(sample.genres.clone()));
        let below = div()
            .flex_1()
            .min_h_0()
            .px(self.u(margin))
            .pt(self.u(6.))
            .flex()
            .flex_col();
        let below = below
            .gap(self.u(12.))
            .when(is_centered, |below| below.items_center().text_center());
        let below = below.child(tracks).child(plot).child(genres);
        self.window(Place::Title).child(hero).child(below)
    }
}
