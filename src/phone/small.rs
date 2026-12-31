//! The small phones that show a theme: Home and the page of a film. They are made of the same pieces as the real pages, so
//! they look like the app does with this theme.

use super::{
    Screen,
    card::{frame_of, heading_of, inside, name_of, play_sign, progress_of, second_of},
    facts::Fact,
    frame::{BAR, boxed_buttons, line_skin, place_face},
    parts::{Look, flat_skin, page_ink, page_words, skin_at, with_font, words},
    title::{FILM, OVER, name_face, play_face},
    tracks::track_face,
};
use crate::{
    Desktop,
    look::{self, Form, Part, Place},
    preview::{PHONE, Sample, Shown},
    styles::State,
    tv::Shape,
};
use gpui_kit::{assets::IconName, component::Icon, prelude::*, *};
use jfc_text::{t, texts};

/// The part of a small phone that its status bar has, in dp.
const STATUS: f32 = 22.;
/// The space between the two phones, in dp of the real one.
pub(super) const BETWEEN: f32 = 12.;
/// The case around a small phone and its round corners, in dp of the real one. With this width it covers the square corners
/// of the page in it.
const CASE: f32 = 3.;
const CORNER: f32 = 9.;

/// How many pixels a dp of a small phone has, if two of them stand in this room. The look of a theme is made anew for every
/// size, so it goes in steps.
fn unit(room: Size<Pixels>, gap: Pixels, case: Pixels) -> f32 {
    let (width, height) = ((room.width - gap) / 2. - case * 2., room.height - case * 2.);
    let unit = (width / px(PHONE.0)).min(height / px(PHONE.1));
    ((unit * 100.).floor() / 100.).max(0.1)
}

impl Desktop {
    /// Two small phones with these themes, next to each other and as large as the room lets them be, and how large that is.
    /// They say when a theme is on its way or cannot be loaded.
    pub(super) fn phone_small_pages(
        &mut self,
        enabled: Vec<String>,
        room: Size<Pixels>,
        look: &Look,
        screen: &Screen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Div, Size<Pixels>) {
        let (gap, case) = (screen.dp(BETWEEN), screen.dp(CASE));
        let unit = unit(room, gap, case);
        self.load_sample();
        let theme = self.styles.trial(enabled, unit, Form::Phone, cx);
        let is_loading = theme.state == State::Loading;
        let area = size(px(PHONE.0 * unit), px(PHONE.1 * unit));
        let safe = Edges {
            top: px(STATUS * unit),
            ..Default::default()
        };
        let small = &Screen::new(area, safe, px(16. * unit));
        let area = size(area.width + case * 2., area.height + case * 2.);
        let frame = || {
            let frame = div()
                .relative()
                .flex_none()
                .overflow_hidden()
                .w(area.width)
                .h(area.height);
            frame
                .rounded(screen.dp(CORNER))
                .border(case)
                .border_color(look.paper.blend(look.ink.opacity(0.25)))
        };
        let sign = |text: SharedString| {
            let sign = words(screen.dp(12.), 1.35)
                .px(screen.dp(8.))
                .py(screen.dp(3.))
                .rounded(screen.dp(6.));
            let [ground, ink] = [look::panel(0x202124), look::ink(0xf6f6f6)];
            let sign = sign.bg(ground).text_color(look::legible(ink, ground)).child(text);
            let line = div()
                .absolute()
                .left_0()
                .right_0()
                .bottom(screen.dp(8.))
                .flex()
                .justify_center();
            line.child(sign.max_w(relative(0.94)))
        };
        let pages = match theme.look {
            Some(theme) => {
                let logo = crate::ui::logo(small.dp(28.), window, cx);
                let server = self
                    .settings
                    .active()
                    .map(|server| server.name.clone())
                    .unwrap_or_default();
                look::with(theme, || {
                    let home = small_home(&self.sample, server, logo, small);
                    [frame().child(home), frame().child(self.phone_small_film(small))]
                })
            }
            // It is not there yet, so there is only its place.
            None => [frame(), frame()].map(|frame| frame.bg(look.ink.opacity(0.06))),
        };
        let row = div().relative().flex().justify_center().gap(gap).children(pages);
        let row = match theme.state {
            _ if is_loading => row.child(sign(t!("Loading...").into())),
            State::Failed(problems) => row.child(sign(problems.join(", ").into())),
            _ => row,
        };
        (row, size(area.width * 2. + gap, area.height))
    }

    fn phone_small_film(&self, screen: &Screen) -> Div {
        let side = |side: f32| screen.dp(side);
        let (sample, place) = (&self.sample, Place::Title);
        let look = &Look::page(place);
        let picture = sample.backdrop.clone().map(|picture| {
            let picture = img(picture).absolute().top_0().left_0().w_full().h(side(FILM));
            picture.object_fit(ObjectFit::Cover)
        });
        // The page itself comes up over the lower end of the picture.
        let below = look::now().page_at(place, FILM / PHONE.1, 0x101010);
        let fade = |top: f32, height: f32, alpha: [f32; 2]| {
            let [from, to] = alpha.map(|alpha| below.opacity(alpha));
            let strip = div().absolute().left_0().w_full().top(side(top)).h(side(height));
            strip.bg(linear_gradient(
                180.,
                linear_color_stop(from, 0.),
                linear_color_stop(to, 1.),
            ))
        };
        let fades = [fade(FILM - 130., 70., [0., 0.75]), fade(FILM - 60., 61., [0.75, 1.])];
        let has_picture = picture.is_some();
        let back = div().absolute().left(side(4.)).top(screen.safe.top).size(side(48.));
        let back = back.flex().items_center().justify_center();
        let round = div().absolute().inset(side(4.)).rounded_full().bg(black().opacity(0.5));
        let back = back.text_color(white()).child(round);
        let back = back.child(div().relative().child(Icon::new(IconName::ArrowLeft).size(side(22.))));
        let name = if sample.film.name.is_empty() {
            t!("Movies").to_owned()
        } else {
            sample.film.name.clone()
        };
        let texts = sample.facts.iter().cloned().map(Fact::Text);
        let facts = self.phone_facts(
            texts.chain(sample.rating.clone().map(Fact::Tag)).collect(),
            14.,
            look,
            screen,
        );
        let progress = Some(sample.film.progress).filter(|part| *part > 0.);
        let play = play_face(t!("Play").into(), None, progress, look, screen);
        let act = |part: Part, icon: Icon, name: &'static str| {
            let color = if look::now().is_plain() {
                look.ink
            } else {
                page_ink(part.at(place), look)
            };
            let act = div()
                .flex_1()
                .min_w_0()
                .h(side(60.))
                .flex()
                .flex_col()
                .items_center()
                .justify_center();
            let name = look.weaken(words(side(12.), 1.35), 0.72).child(name);
            act.gap(side(5.))
                .text_color(color)
                .child(icon.size(side(23.)))
                .child(name)
        };
        let acts = div().mt(side(8.)).mx(side(-8.)).flex().children([
            act(Part::Button, Icon::new(IconName::Check), t!("Watched")),
            act(Part::Heart, Icon::new(IconName::Heart), t!("Favorite")),
            act(Part::More, Icon::new(IconName::Ellipsis), t!("More")),
        ]);
        let quality = track_face(IconName::Layers, "1080p H264".into(), screen, look).flex_none();
        let plot = if sample.plot.is_empty() {
            // Home does not always know it.
            self.phone_gray_text(look, screen)
        } else {
            let plot = Part::Plot.on(div()).w_full().line_clamp(4).text_ellipsis();
            let plot = plot.text_size(side(15.)).line_height(side(21.75));
            let plot = page_words(plot, Part::Plot.at(place), look);
            plot.child(sample.plot.clone()).into_any_element()
        };
        // Without its genres there is at least its year.
        let (group_name, value) = match (sample.genres.is_empty(), sample.facts.first()) {
            (true, Some(year)) => (t!("Year"), year.clone()),
            _ => (t!("Genres"), sample.genres.clone()),
        };
        let group = look.on(Part::Groups, Part::Group);
        let label = div().flex_none().w(side(96.)).text_color(group.low()).child(group_name);
        let label = page_words(label, Part::GroupName.at(place), &group);
        let value = div()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_color(group.link())
            .child(value);
        let value = page_words(value, Part::Link.at(place), &group);
        let genres = Part::Groups
            .dress(div())
            .mt(side(12.))
            .text_size(side(14.))
            .line_height(side(19.));
        let is_boxed = Part::Groups.at(place).is_boxed();
        let genres = genres.when(is_boxed, |d| d.px(side(12.))).py(side(10.));
        let genres = genres.child(div().relative().flex().child(label).child(value));
        let above = if has_picture { side(FILM - OVER) } else { screen.room() };
        let content = div().relative().px(side(screen.margin())).pt(above);
        let content = content
            .child(name_face(name, 26., look, screen))
            .child(facts.mt(side(6.)))
            .child(play.mt(side(14.)).w_full())
            .child(acts)
            .child(div().mt(side(8.)).flex().child(quality))
            .child(div().mt(side(8.)).child(plot))
            .child(genres);
        window_of(place, look, screen)
            .children(picture)
            .children(has_picture.then_some(fades).into_iter().flatten())
            .child(content)
            .child(back)
            .child(small_bar(place, look, screen))
    }
}

/// The page of a small phone, with nothing on it.
fn window_of(place: Place, look: &Look, screen: &Screen) -> Div {
    let page = div().size_full().relative().overflow_hidden().bg(look::page(0x101010));
    let page = with_font(look::now().page(place, page)).text_color(look.ink);
    page.text_size(screen.dp(16.)).line_height(screen.dp(21.6))
}

/// The places at the lower end.
fn small_bar(place: Place, look: &Look, screen: &Screen) -> Div {
    let on = look.on(Part::Header, Part::HeaderTitle);
    let bar = div()
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .h(screen.dp(BAR))
        .overflow_hidden();
    // The part of the page that is behind it.
    let page = div()
        .absolute()
        .left_0()
        .bottom_0()
        .w(screen.size.width)
        .h(screen.size.height);
    let page = look::now().page(place, page.bg(look::page(0x101010)));
    let shade = div().absolute().inset_0().bg(look.ink.opacity(0.035));
    let places = [
        (texts!("Home"), IconName::House),
        (texts!("Libraries"), IconName::LibraryBig),
        (texts!("Search"), IconName::Search),
        (texts!("Account"), IconName::CircleUser),
    ];
    let places = places.into_iter().enumerate();
    let places = places.map(|(n, (name, icon))| place_face(name, icon, None, n == 0, 11., &on, screen).flex_1());
    let places = div().relative().flex().children(places);
    let bar = bar.child(page).child(shade).children(flat_skin(Part::Header));
    bar.child(
        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(px(1.))
            .bg(look.ink.opacity(0.07)),
    )
    .child(places)
}

fn small_home(sample: &Sample, server: String, logo: std::sync::Arc<RenderImage>, screen: &Screen) -> Div {
    let side = |side: f32| screen.dp(side);
    let place = Place::Home;
    let look = &Look::page(place);
    let row = |titles: &[Shown], width: f32, shape: Shape, [plays, has_second]: [bool; 2]| {
        let count = (PHONE.0 / width).ceil() as usize;
        let cards = (0..count).map(|n| small_card(titles.get(n), width, shape, [plays, has_second], look, screen));
        div().flex().gap(side(screen.gap())).children(cards)
    };
    let heading = |name: &'static str| heading_of(place, name, screen).pt(side(12.)).pb(side(4.));
    let content = div()
        .absolute()
        .left(side(screen.margin()))
        .right_0()
        .top(screen.room())
        .child(heading(t!("My Media")))
        .child(row(&sample.libraries, 126., Shape::Wide, [false, false]))
        .child(heading(t!("Continue Watching")))
        .child(row(&sample.wide, 212., Shape::Wide, [true, true]))
        .child(heading(t!("Latest")))
        .child(row(&sample.posters, 102., Shape::Poster, [false, true]));
    let on = look.on(Part::Header, Part::HeaderTitle);
    let title = Part::HeaderTitle.font(words(side(18.), 1.35).font_weight(FontWeight::SEMIBOLD));
    let logo = img(ImageSource::Render(logo)).size(side(28.));
    let cast = div().size(side(48.)).flex().items_center().justify_center();
    let cast = cast.child(Icon::new(IconName::Cast).size(side(22.))).into_any_element();
    let line = div()
        .absolute()
        .left_0()
        .right_0()
        .top(screen.safe.top)
        .h(screen.line_height())
        .pr(side(4.))
        .flex()
        .items_center()
        .text_color(on.ink)
        .children(line_skin(screen.safe.top, screen))
        .child(div().relative().pl(side(screen.margin())).pr(side(10.)).child(logo))
        .child(div().relative().flex_1().min_w_0().child(title.child(server)))
        .children(boxed_buttons(vec![cast], 1., screen));
    window_of(place, look, screen)
        .child(content)
        .child(line)
        .child(small_bar(place, look, screen))
}

fn small_card(
    title: Option<&Shown>,
    width: f32,
    shape: Shape,
    [plays, has_second]: [bool; 2],
    look: &Look,
    screen: &Screen,
) -> Div {
    let place = Place::Home;
    let picture = title.and_then(|title| title.picture.clone());
    let area = [width, shape.height(width)].map(|side| screen.dp(side));
    let progress = title.map(|title| title.progress).filter(|part| *part > 0.);
    let picture = frame_of(Part::CardImage.at(place), picture, IconName::Film, area, look, screen)
        .children(progress.map(|part| progress_of(place, part, screen)))
        .children(plays.then(|| play_sign(place, screen)));
    let text = |text: Option<&String>| {
        text.filter(|text| !text.is_empty())
            .map_or("\u{a0}".into(), Clone::clone)
    };
    let name = name_of(place, text(title.map(|title| &title.name)), shape, screen);
    let second = has_second.then(|| second_of(place, text(title.map(|title| &title.line)), look, screen));
    let words = inside(place, look, screen)
        .pt(screen.dp(7.))
        .pb(screen.dp(4.))
        .child(name)
        .children(second);
    let card = div()
        .relative()
        .flex_none()
        .w(area[0])
        .children(skin_at(Part::CardBox.at(place)));
    card.child(picture).child(words)
}

#[cfg(test)]
mod tests {
    use super::{BETWEEN, CASE, CORNER, PHONE, unit};
    use gpui_kit::{px, size};

    #[test]
    fn two_small_phones_fit_into_their_room() {
        for (width, height) in [(328., 296.), (300., 280.), (560., 700.), (328., 1000.), (400., 240.)] {
            let unit = unit(size(px(width), px(height)), px(BETWEEN), px(CASE));
            let fits = |unit: f32| {
                let [across, down] = [PHONE.0, PHONE.1].map(|side| side * unit + CASE * 2.);
                across * 2. + BETWEEN <= width && down <= height
            };
            // They are as large as the room lets them be.
            assert!(fits(unit) && !fits(unit + 0.02), "{width} x {height}");
        }
    }

    #[test]
    fn the_case_covers_the_corners_of_the_page() {
        // How far the corner of the page is from the middle of the round corner.
        assert!((CORNER - CASE) * 2f32.sqrt() < CORNER);
    }
}
