use super::{
    card::{Cards, Row, Seat, Shape, episode_number, length},
    *,
};

/// Where the selected row starts. The film that is selected in it fills the space above.
const ROW: f32 = 474.;
const GAP: f32 = 28.;
/// From the title of a row to its cards, and from the end of the pictures to the title of the next row.
const TITLE: f32 = 62.;
const BELOW: f32 = 138.;
/// The backdrop changes when the selection has not moved for this long.
const REST: Duration = Duration::from_millis(350);
const BACKDROP: (f32, f32) = (1480., 832.);
const BACKDROP_PIXELS: u32 = 1280;

/// The picture of the selected film.
#[derive(Default)]
pub(super) struct Hero {
    id: String,
    has_backdrop: bool,
    picture: Option<Arc<RenderImage>>,
    task: Option<Task<()>>,
    /// Whether a video is HDR. Lists do not say it.
    hdr: HashMap<String, bool>,
}

/// A row of the page.
pub(super) struct Shelf {
    /// Its place in the content.
    index: usize,
    title: String,
    shape: Shape,
    len: usize,
}

impl Shelf {
    fn width(&self) -> f32 {
        if self.shape == Shape::Wide { 380. } else { 224. }
    }

    fn height(&self) -> f32 {
        let below = if self.shape == Shape::Wide { BELOW + 8. } else { BELOW };
        TITLE + self.shape.height(self.width()) + below
    }

    /// How many cards are complete on a screen of this width.
    fn fitting(&self, screen: f32) -> usize {
        (((screen - LEFT + GAP) / (self.width() + GAP)) as usize).max(1)
    }
}

/// Moves the selection in a row, and the row only as far as the card needs it to be complete.
fn slide((at, first): (usize, usize), key: &str, len: usize, fitting: usize) -> (usize, usize) {
    if key == "left" {
        let at = at.saturating_sub(1);
        (at, first.min(at))
    } else {
        let at = (at + 1).min(len - 1);
        (at, first.max((at + 1).saturating_sub(fitting)))
    }
}

/// Cuts the picture to 16:9 and lets its left and lower side fade out, so that it fits every background.
fn faded(bytes: &[u8]) -> Option<Arc<RenderImage>> {
    let picture = ::image::load_from_memory(bytes).ok()?;
    let (width, height) = (picture.width(), picture.height());
    let (wide, high) = (width.min(height * 16 / 9), height.min(width * 9 / 16));
    let picture = picture.crop_imm((width - wide) / 2, (height - high) / 3, wide, high);
    let mut picture = picture.into_rgba8();
    let across: Vec<f32> = (0..wide)
        .map(|x| opacity(x as f32 / wide as f32, [(0., 0.), (0.28, 0.25), (0.7, 0.95)]))
        .collect();
    let down: Vec<f32> = (0..high)
        .map(|y| opacity(1. - y as f32 / high as f32, [(0., 0.), (0.18, 0.15), (0.55, 1.)]))
        .collect();
    for (row, down) in picture.chunks_exact_mut(wide as usize * 4).zip(down) {
        for (pixel, across) in row.as_chunks_mut::<4>().0.iter_mut().zip(&across) {
            pixel.swap(0, 2);
            pixel[3] = (across * down * 255.) as u8;
        }
    }
    Some(Arc::new(RenderImage::new([::image::Frame::new(picture)])))
}

/// The opacity at a place, between the points before and after it.
fn opacity(at: f32, points: [(f32, f32); 3]) -> f32 {
    for pair in points.windows(2) {
        let ((from, low), (to, high)) = (pair[0], pair[1]);
        if at < to {
            return low + (high - low) * (at - from) / (to - from);
        }
    }
    points[2].1
}

/// "4K HDR"
fn quality(item: &Item, is_hdr: bool) -> Option<String> {
    let size = match (item.width?, item.height?) {
        (width, height) if width > 3200 || height > 1800 => "4K",
        (width, height) if width >= 1200 || height >= 700 => "HD",
        _ => "",
    };
    let parts = [size, if is_hdr { "HDR" } else { "" }];
    let parts: Vec<_> = parts.into_iter().filter(|part| !part.is_empty()).collect();
    (!parts.is_empty()).then(|| parts.join(" "))
}

impl Desktop {
    pub(super) fn tv_shelves(&self) -> Vec<Shelf> {
        if self.tv_form() != Some(Form::Rows) {
            return Vec::new();
        }
        let is_home = self.page == Page::Home;
        let is_upcoming = matches!(&self.page, Page::Library(_, _, options) if options.tab() == "Upcoming");
        let shelf = |(index, (name, items)): (usize, &(String, Vec<Item>))| {
            let is_wide = is_upcoming
                || (is_home && index == 0)
                || matches!(name.as_str(), "Continue Watching" | "Next Up" | "On Now");
            Shelf {
                index,
                title: match name.strip_prefix("Latest ") {
                    Some(library) if is_home => format!("Recently Added in {library}"),
                    _ => name.clone(),
                },
                shape: Shape::of(items, is_wide),
                len: items.len(),
            }
        };
        let rows = self.content.rows.iter().enumerate();
        let rows = rows.filter(|(_, (_, items))| !items.is_empty());
        if !is_home {
            return rows.map(shelf).collect();
        }
        let settings = self.store.get();
        let place = |name: &str| {
            let name = if name.starts_with("Latest ") { "Latest" } else { name };
            let section = browse::HOME_SECTIONS.iter().find(|(_, label)| *label == name)?.0;
            settings.ui.home_sections.iter().position(|shown| shown == section)
        };
        // The menu lists the libraries.
        let mut shown: Vec<_> = rows
            .clone()
            .filter(|(index, _)| *index > 0)
            .filter_map(|row| Some((place(&row.1.0)?, row)))
            .collect();
        shown.sort_by_key(|(place, _)| *place);
        let mut shelves: Vec<_> = shown.into_iter().map(|(_, row)| shelf(row)).collect();
        if shelves.is_empty() && self.tv.is_complete {
            shelves.extend(rows.take(1).map(shelf));
        }
        shelves
    }

    /// Keeps the selected title when the server sends the rows again.
    pub(super) fn tv_keep_rows(&mut self, old: &[Shelf], before: &[(String, Vec<Item>)]) {
        let shelves = self.tv_shelves();
        let place = &mut self.tv.place;
        let known = std::mem::take(&mut place.cards);
        let name = |rows: &[(String, Vec<Item>)], shelf: &Shelf| rows[shelf.index].0.clone();
        let rows = &self.content.rows;
        place.cards = shelves
            .iter()
            .map(|shelf| {
                let same = old.iter().position(|old| name(before, old) == name(rows, shelf));
                let Some((n, (at, first))) = same.and_then(|n| Some((n, *known.get(n)?))) else {
                    return (0, 0);
                };
                let id = before[old[n].index].1.get(at).map(|item| &item.id);
                let items = &rows[shelf.index].1;
                let moved = items.iter().position(|item| Some(&item.id) == id);
                let moved = moved.unwrap_or(at).min(shelf.len - 1);
                (moved, (first + moved).saturating_sub(at).min(moved))
            })
            .collect();
        let row = old.get(place.row).map(|old| name(before, old));
        let row = shelves.iter().position(|shelf| Some(name(rows, shelf)) == row);
        place.row = row.unwrap_or(place.row).min(shelves.len().saturating_sub(1));
    }

    pub(super) fn tv_rows_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let shelves = self.tv_shelves();
        let row = self.tv.place.row;
        let Some(shelf) = shelves.get(row) else {
            match key {
                "left" => self.tv_open_menu(),
                "up" => {
                    self.tv_enter_chips();
                }
                _ => {}
            }
            return;
        };
        let fitting = shelf.fitting(self.tv_size(window).0);
        self.tv.place.cards.resize(shelves.len(), (0, 0));
        let (at, first) = self.tv.place.cards[row];
        match key {
            "left" if at == 0 => self.tv_open_menu(),
            "left" | "right" => self.tv.place.cards[row] = slide((at, first), key, shelf.len, fitting),
            "up" if row == 0 && !self.tv_enter_chips() => self.tv_leave(false, window, cx),
            "up" => self.tv.place.row = row.saturating_sub(1),
            "down" if row + 1 < shelves.len() => self.tv.place.row += 1,
            "down" if self.page == Page::Home && self.plugins.is_on_home() => {
                self.tv.place.row = shelves.len();
                self.tv.place.spot = Spot::Outside { below: true };
            }
            "down" => self.tv_leave(true, window, cx),
            "enter" => self.open_card(shelf.index, at, window, cx),
            _ => {}
        }
    }

    /// Loads the pictures of the next row and the next cards before they are on the screen.
    fn tv_look_ahead_rows(&mut self, shelves: &[Shelf], screen: f32, window: &mut Window, cx: &mut Context<Self>) {
        const MOST: usize = 1000;
        let place = &self.tv.place;
        let at = place.cards.get(place.row).map_or(0, |(at, _)| *at);
        let near = place.row * MOST + at..shelves.len() * MOST;
        if self.tv.near == near {
            return;
        }
        let shown = shelves.iter().enumerate().skip(place.row).take(3);
        let urls = shown.flat_map(|(n, shelf)| {
            let first = place.cards.get(n).map_or(0, |(_, first)| *first);
            let items = self.content.rows[shelf.index].1.iter().skip(first);
            let items = items.take(shelf.fitting(screen) + 3);
            items.filter_map(|item| self.tv_art(item, &Cards::of(shelf.shape), window))
        });
        let urls: Vec<_> = urls.collect();
        self.tv_prepare(&urls, window, cx);
        (self.tv.near, self.tv.decoded) = (near, urls);
    }

    /// The rows from the selected one on, with their first line at `top`.
    pub(super) fn tv_rows(&mut self, top: f32, window: &mut Window, cx: &mut Context<Self>) -> Vec<Div> {
        let (screen, bottom) = self.tv_size(window);
        let shelves = self.tv_shelves();
        self.tv_look_ahead_rows(&shelves, screen, window, cx);
        let mut y = top;
        let mut parts = Vec::new();
        let place = &self.tv.place;
        let is_selecting = self.tv_selects(Spot::Cards);
        let title = |title: &str, y: f32| {
            let title = div()
                .absolute()
                .left(u(LEFT))
                .top(u(y))
                .w(u(screen - LEFT - RIGHT))
                .truncate()
                .text_size(u(32.))
                .line_height(u(44.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.to_owned());
            let mut title = self.styles.look(
                title,
                "homeSectionsContainer > verticalSection > sectionTitleContainer sectionTitleContainer-cards > <h2 sectionTitle sectionTitle-cards",
            );
            let has_line = title.style().border_widths.left.is_some();
            title.when(has_line, |d| d.pl(u(16.)))
        };
        if shelves.is_empty() {
            if self.tv_is_empty() {
                return parts;
            }
            let cards = Cards::of(Shape::Wide);
            let row = Row {
                n: 0,
                seat: Seat::Shelf { row: 0, first: 0 },
                items: vec![None; 5],
                selected: is_selecting.then_some(0),
                cards,
            };
            let row = self.tv_cards(row, window, cx);
            parts.push(div().absolute().left(u(LEFT)).top(u(y + TITLE)).child(row));
            return parts;
        }
        for (n, shelf) in shelves.iter().enumerate().skip(place.row) {
            if y >= bottom {
                break;
            }
            let (at, first) = place.cards.get(n).copied().unwrap_or_default();
            let cards = Cards::of(shelf.shape);
            let items = &self.content.rows[shelf.index].1;
            let row = Row {
                n: n - place.row,
                seat: Seat::Shelf { row: n, first },
                items: items
                    .iter()
                    .skip(first)
                    .take(shelf.fitting(screen) + 1)
                    .map(Some)
                    .collect(),
                selected: (is_selecting && n == place.row).then(|| at - first),
                cards,
            };
            let row = div()
                .absolute()
                .left(u(LEFT))
                .top(u(y + TITLE))
                .child(self.tv_cards(row, window, cx));
            parts.push(title(&shelf.title, y));
            parts.push(row);
            y += shelf.height();
        }
        if self.page == Page::Home && self.plugins.is_on_home() && y < bottom {
            let slot = self.plugins.slot("home", None, cx);
            let place = div().absolute().left(u(LEFT)).right(u(RIGHT)).top(u(y));
            parts.push(place.child(slot));
        }
        parts
    }

    /// A click of a mouse on a card.
    pub(super) fn tv_press_card(&mut self, seat: Seat, column: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.tv.place.spot = Spot::Cards;
        match seat {
            Seat::Grid { first } => {
                self.tv.place.at = first + column;
                self.tv_grid_key("enter", window, cx);
            }
            Seat::Shelf { row, first } => {
                let rows = self.tv_shelves().len();
                let place = &mut self.tv.place;
                place.cards.resize(rows, (0, 0));
                place.row = row;
                if let Some(card) = place.cards.get_mut(row) {
                    card.0 = first + column;
                }
                self.tv_rows_key("enter", window, cx);
            }
        }
    }

    fn tv_selected(&self) -> Option<&Item> {
        let shelves = self.tv_shelves();
        let shelf = shelves.get(self.tv.place.row)?;
        let at = self.tv.place.cards.get(self.tv.place.row).map_or(0, |(at, _)| *at);
        self.content.rows[shelf.index].1.get(at)
    }

    pub(super) fn tv_home(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let (screen, bottom) = self.tv_size(window);
        // A large interface scale leaves less space above the row.
        let row = ROW.min(bottom - 606.).max(120.);
        let selected = self.tv_selected().cloned();
        self.tv_load_hero(selected.as_ref(), cx);
        let picture = self.tv.hero.picture.clone().map(|picture| {
            img(picture)
                .absolute()
                .right_0()
                .top_0()
                .w(u(BACKDROP.0))
                .h(u(BACKDROP.1))
        });
        // Without room for the name there is only the picture.
        let hero = selected.filter(|_| row >= 260.).map(|item| {
            let is_hdr = self.tv.hero.hdr.get(&item.id) == Some(&true);
            let program = item.current_program.as_ref().map(|program| program.id.clone());
            let key = key((&item.id, &item.name, &item.overview, program, is_hdr, row.to_bits()));
            let size = (screen - LEFT - RIGHT, row);
            self.tv_part(("hero", 0), key, size, cx, || {
                move |app, _, _| app.tv_hero(&item, row).into_any_element()
            })
        });
        let rows = self.tv_rows(row, window, cx);
        div()
            .size_full()
            .children(picture)
            .child(div().absolute().left(u(LEFT)).top_0().children(hero))
            .children(rows)
    }

    /// The facts about a title in a space of this height.
    fn tv_hero(&self, item: &Item, height: f32) -> Div {
        const INFO: &str = "#itemDetailPage page libraryPage itemDetailPage > detailPageWrapperContainer > detailPagePrimaryContainer padded-left padded-right > infoWrapper";
        let paint = &self.tv.paint;
        let show = item.current_program.as_deref().unwrap_or(item);
        let is_episode = item.kind == "Episode";
        let series = item.series_name.clone().filter(|name| is_episode && !name.is_empty());
        let name = series.clone().unwrap_or_else(|| show.name.clone());
        let is_long = name.chars().count() > 26;
        let size = if is_long { 48. } else { 68. };
        let name = div()
            .text_size(u(size))
            .line_height(u(size * 1.12))
            .font_weight(FontWeight::BOLD)
            .w(u(900.))
            // Room for letters like g, which the line height would cut off.
            .pb(u(14.))
            .line_clamp(if is_long { 2 } else { 1 })
            .text_ellipsis()
            .child(name);
        let plain = |text: String| div().flex_none().child(text);
        let tag = |text: String| {
            let tag = div()
                .flex_none()
                .border(u(2.))
                .border_color(paint.dim(0.45))
                .rounded(u(6.))
                .px(u(10.))
                .text_size(u(24.))
                .line_height(u(36.))
                .child(text);
            self.styles.look(
                tag,
                "infoWrapper > itemMiscInfo itemMiscInfo-primary > mediaInfoItem mediaInfoText mediaInfoOfficialRating",
            )
        };
        let year = if item.kind == "Series" {
            browse::series_caption(item, false)
        } else {
            show.production_year.map(|year| year.to_string())
        };
        let is_hdr = self.tv.hero.hdr.get(&item.id) == Some(&true);
        let rating = show.community_rating.map(|rating| {
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(u(10.))
                .child(Icon::new(IconName::Star).size(u(28.)))
                .child(format!("{rating:.1}"))
        });
        let mut facts: Vec<Div> = Vec::new();
        facts.extend(item.current_program.is_some().then(|| plain(item.name.clone())));
        if series.is_some() {
            facts.extend(episode_number(item).map(plain));
            facts.push(div().min_w_0().truncate().child(item.name.clone()));
        } else {
            facts.extend(year.map(plain));
        }
        facts.extend(
            show.duration()
                .filter(|_| !show.is_folder)
                .map(|time| plain(length(time))),
        );
        facts.extend(
            show.official_rating
                .clone()
                .filter(|rating| !rating.is_empty())
                .map(tag),
        );
        facts.extend(quality(item, is_hdr).map(tag));
        facts.extend(rating);
        let facts = div()
            .mt(u(6.))
            .h(u(40.))
            .flex()
            .items_center()
            .gap(u(28.))
            .text_size(u(28.))
            .line_height(u(40.))
            .text_color(paint.dim(0.85))
            .children(facts);
        let plot = show.overview.as_deref().unwrap_or_default();
        let plot = plot.split_whitespace().collect::<Vec<_>>().join(" ");
        let lines = ((height - 260. - if is_long { 32. } else { 0. }) / 42.).max(0.) as usize;
        let plot = div()
            .mt(u(22.))
            .w(u(900.))
            .text_size(u(28.))
            .line_height(u(42.))
            .text_color(paint.dim(0.8))
            .line_clamp(lines.min(3))
            .text_ellipsis()
            .child(plot);
        let info = div().size_full().overflow_hidden().pt(u(96.));
        self.styles
            .look(info, INFO)
            .bg(transparent_black())
            .border_0()
            .shadow(vec![])
            .child(self.styles.look(
                name,
                "infoWrapper > nameContainer > <h1 itemName infoText parentNameLast",
            ))
            .child(
                self.styles
                    .look(facts, "infoWrapper > itemMiscInfo itemMiscInfo-primary"),
            )
            .children((lines > 0).then(|| {
                self.styles.look(
                    plot,
                    "detailPageContent > detailPagePrimaryContent > <p overview detail-clamp-text",
                )
            }))
    }

    /// Loads the backdrop of the selected title once the selection rests on it.
    fn tv_load_hero(&mut self, item: Option<&Item>, cx: &mut Context<Self>) {
        let (Some(item), Some(client)) = (item, self.client.clone()) else {
            return;
        };
        let has_backdrop = self.settings.ui.backdrops;
        let was_on = std::mem::replace(&mut self.tv.hero.has_backdrop, has_backdrop);
        if self.tv.hero.id == item.id && was_on == has_backdrop {
            return;
        }
        let is_first = std::mem::replace(&mut self.tv.hero.id, item.id.clone()).is_empty();
        let show = item.current_program.as_deref().unwrap_or(item);
        let tags = [
            (Some(&show.id), show.backdrop_image_tags.first(), ImageKind::Backdrop),
            (
                show.parent_backdrop_item_id.as_ref(),
                show.parent_backdrop_image_tags.first(),
                ImageKind::Backdrop,
            ),
            (Some(&show.id), show.image_tags.get("Thumb"), ImageKind::Thumb),
        ];
        let url = tags.into_iter().filter(|_| has_backdrop).find_map(|(id, tag, kind)| {
            let options = ImageOptions {
                tag: Some(tag?.clone()),
                max_width: Some(BACKDROP_PIXELS),
                quality: Some(80),
                format: Some("Jpg".into()),
                ..Default::default()
            };
            client.image_url(id?, kind, &options).ok()
        });
        let id = item.id.clone();
        let is_video = item.media_type == "Video" && item.width.is_some() && !self.tv.hero.hdr.contains_key(&id);
        let dir = self.cache_dir.clone();
        self.tv.hero.task = Some(cx.spawn(async move |this, cx| {
            if !is_first {
                cx.background_executor().timer(REST).await;
            }
            let (from, video) = (client.clone(), id.clone());
            let picture = cx.background_spawn(async move { faded(&cache::artwork(&dir, &from, &url?)?.bytes) });
            let picture = picture.await;
            let _ = this.update(cx, |app, cx| {
                if let Some(old) = std::mem::replace(&mut app.tv.hero.picture, picture) {
                    cx.drop_image(old, None);
                }
                cx.notify();
            });
            if !is_video {
                return;
            }
            let video = cx.background_spawn(async move { client.item(&video) }).await;
            let Ok(video) = video else { return };
            let range = video.video().and_then(|stream| stream.video_range.as_deref());
            let is_hdr = range == Some("HDR");
            let _ = this.update(cx, |app, cx| {
                app.tv.hero.hdr.insert(id, is_hdr);
                if is_hdr {
                    cx.notify();
                }
            });
        }));
    }
}

impl Cards {
    fn of(shape: Shape) -> Self {
        let is_wide = shape == Shape::Wide;
        Self {
            shape,
            width: if is_wide { 380. } else { 224. },
            gap: GAP,
            text: if is_wide { 26. } else { 24. },
            shift: if is_wide { 8. } else { 0. },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{faded, opacity, quality, slide};
    use jfc_core::api::Item;
    use serde_json::json;

    #[test]
    fn a_row_moves_when_the_card_does_not_fit() {
        let go = |mut card, keys: &[&str]| {
            for key in keys {
                card = slide(card, key, 6, 4);
            }
            card
        };
        assert_eq!(go((0, 0), &["right"; 3]), (3, 0));
        assert_eq!(go((0, 0), &["right"; 4]), (4, 1));
        assert_eq!(go((0, 0), &["right"; 9]), (5, 2));
        assert_eq!(go((5, 2), &["left"; 3]), (2, 2));
        assert_eq!(go((5, 2), &["left"; 4]), (1, 1));
        assert_eq!(go((5, 2), &["left"; 9]), (0, 0));
    }

    #[test]
    fn the_backdrop_fades_to_the_left_and_down() {
        assert_eq!(opacity(0.14, [(0., 0.), (0.28, 0.25), (0.7, 0.95)]), 0.125);
        assert_eq!(opacity(0.9, [(0., 0.), (0.28, 0.25), (0.7, 0.95)]), 0.95);

        let mut bytes = std::io::Cursor::new(Vec::new());
        let poster = ::image::RgbImage::from_pixel(320, 480, ::image::Rgb([200, 100, 50]));
        poster.write_to(&mut bytes, ::image::ImageFormat::Png).unwrap();
        let picture = faded(bytes.get_ref()).unwrap();
        let size = picture.size(0);
        assert_eq!((size.width.0, size.height.0), (320, 180));
        let pixels = picture.as_bytes(0).unwrap();
        let pixel = |x: usize, y: usize| &pixels[(y * 320 + x) * 4..][..4];
        assert_eq!(pixel(319, 0), [50, 100, 200, 242]);
        assert_eq!(pixel(0, 0)[3], 0);
        assert!(pixel(319, 179)[3] < 2);
        assert!(faded(b"no picture").is_none());
    }

    #[test]
    fn a_video_says_how_sharp_it_is() {
        let video = |width, height| serde_json::from_value::<Item>(json!({"Width": width, "Height": height})).unwrap();
        assert_eq!(quality(&video(3840, 1600), true).unwrap(), "4K HDR");
        assert_eq!(quality(&video(1920, 800), false).unwrap(), "HD");
        assert_eq!(quality(&video(720, 576), false), None);
        assert_eq!(quality(&Item::default(), true), None);
    }
}
