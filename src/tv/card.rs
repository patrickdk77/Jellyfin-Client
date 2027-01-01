use super::*;
use jfc_core::store::EpisodeArtwork;
use std::hash::{DefaultHasher, Hash, Hasher};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Shape {
    Poster,
    Wide,
    Square,
}

impl Shape {
    /// The shape of a row or a grid with these titles.
    pub(crate) fn of(items: &[Item], is_wide: bool) -> Self {
        let is_square = items.first().is_some_and(|item| {
            matches!(
                item.kind.as_str(),
                "Audio" | "MusicAlbum" | "MusicArtist" | "Genre" | "MusicGenre" | "Photo" | "PhotoAlbum"
            )
        });
        match (is_wide, is_square) {
            (true, _) => Self::Wide,
            (_, true) => Self::Square,
            _ => Self::Poster,
        }
    }

    pub(crate) fn height(self, width: f32) -> f32 {
        match self {
            Self::Poster => width * 1.5,
            Self::Wide => (width * 0.5625).round(),
            Self::Square => width,
        }
    }
}

/// Where a part of a card is in Jellyfin Web, for cards of every shape.
macro_rules! part {
    ($path:literal) => {
        [
            concat!("itemsContainer focuscontainer-x > card overflowPortraitCard portraitCard card-hoverable card-withuserdata > cardBox cardBox-bottompadded > ", $path),
            concat!("itemsContainer focuscontainer-x > card overflowBackdropCard backdropCard card-hoverable card-withuserdata > cardBox cardBox-bottompadded > ", $path),
            concat!("itemsContainer focuscontainer-x > card overflowSquareCard squareCard card-hoverable card-withuserdata > cardBox cardBox-bottompadded > ", $path),
        ]
    };
}

pub(crate) type Part = [&'static str; 3];

const FRAME: Part = part!("cardScalable");
pub(crate) const PICTURE: Part = part!("cardScalable > cardImageContainer coveredImage cardContent itemAction");
pub(crate) const TITLE: Part = part!("cardText cardTextCentered cardText-first");
pub(crate) const SUBTITLE: Part = part!("cardText cardTextCentered cardText-secondary");
pub(crate) const PLAYED: Part = part!("cardScalable > cardIndicators > playedIndicator indicator");
pub(crate) const COUNT: Part = part!("cardScalable > cardIndicators > countIndicator indicator");
const BAR: Part = part!(
    "cardScalable > cardImageContainer > innerCardFooter fullInnerCardFooter innerCardFooterClear > itemProgressBar"
);
const FILL: Part = part!(
    "cardScalable > cardImageContainer > innerCardFooter fullInnerCardFooter innerCardFooterClear > itemProgressBar > itemProgressBarForeground"
);

/// The icons that only the pages of a TV use.
#[cfg(test)]
pub(super) const ICONS: &[IconName] = &[
    IconName::Clapperboard,
    IconName::Music,
    IconName::ArrowDownUp,
    IconName::Funnel,
    IconName::Heart,
    IconName::House,
    IconName::Star,
    IconName::Check,
    IconName::Film,
    IconName::RotateCcw,
    IconName::Ellipsis,
    IconName::Layers,
    IconName::AudioLines,
    IconName::Captions,
    IconName::SquareCheck,
    IconName::Settings,
    IconName::Play,
    IconName::Pause,
    IconName::SkipBack,
    IconName::SkipForward,
    IconName::BookOpen,
    IconName::SlidersHorizontal,
    IconName::Gauge,
    IconName::ListVideo,
    IconName::Proportions,
    IconName::Moon,
    IconName::Undo2,
    IconName::Redo2,
    IconName::Volume1,
    IconName::Volume2,
    IconName::Square,
    IconName::VolumeX,
    IconName::Cpu,
    IconName::ChartColumn,
    IconName::Puzzle,
    IconName::Close,
    IconName::Users,
    IconName::Palette,
    IconName::Info,
    IconName::Search,
    IconName::ChevronDown,
    IconName::Tv,
    IconName::Calendar,
    IconName::CircleDot,
    IconName::ListMusic,
    IconName::ListPlus,
    IconName::Disc3,
    IconName::CircleUser,
    IconName::ZoomIn,
    IconName::ChevronsLeft,
    IconName::ChevronsRight,
    IconName::Download,
    IconName::Pencil,
    IconName::Trash,
    IconName::Languages,
    IconName::ArrowLeft,
    IconName::ArrowRight,
    IconName::Image,
];

/// The color of what the server records.
pub(super) const RECORDING: u32 = 0xe5484d;

/// "1 h 52 min"
pub(crate) fn length(seconds: f64) -> String {
    let minutes = (seconds / 60.).round().max(1.) as u64;
    match (minutes / 60, minutes % 60) {
        (0, minutes) => t!("%{minutes} min", minutes = minutes),
        (hours, 0) => t!("%{hours} h", hours = hours),
        (hours, minutes) => t!("%{hours} h %{minutes} min", hours = hours, minutes = minutes),
    }
}

pub(crate) fn time_left(item: &Item) -> Option<String> {
    // The position in a book is no time.
    let item = Some(item).filter(|item| item.media_type != "Book")?;
    let position = item.resume_position();
    let left = item.duration()? - position;
    (position > 0. && left > 0.).then(|| t!("%{time} left", time = length(left)))
}

/// "S2 E4"
pub(crate) fn episode_number(item: &Item) -> Option<String> {
    let episode = item.index_number?;
    Some(match item.parent_index_number {
        Some(season) => format!("S{season} E{episode}"),
        None => format!("E{episode}"),
    })
}

/// The two lines below a card.
pub(crate) fn caption(item: &Item, episode_format: Option<&[String; 2]>, is_season: bool) -> [String; 2] {
    let join = |parts: [Option<String>; 2]| parts.into_iter().flatten().collect::<Vec<_>>().join(", ");
    if let Some(program) = &item.current_program {
        return [item.name.clone(), program.name.clone()];
    }
    if item.kind == "Photo" {
        // The camera has made the name of the file, and it says nothing.
        return Default::default();
    }
    if item.kind != "Episode" {
        let detail = time_left(item).or_else(|| match item.kind.as_str() {
            "Audio" | "MusicAlbum" => item.album_artist.clone(),
            "Series" => browse::series_caption(item),
            "Person" => item.taglines.first().cloned(),
            "Season" => item.series_name.clone(),
            "PhotoAlbum" => photos::count_in(item),
            "Timer" | "SeriesTimer" => timers::note(item),
            _ => item.production_year.map(|year| year.to_string()),
        });
        return [browse::card_name(item), detail.unwrap_or_default()];
    }
    let series = item.series_name.clone().unwrap_or_default();
    if let Some(lines) = episode_format {
        let (season, episode) = (item.parent_index_number, item.index_number);
        let lines = lines.each_ref().map(|line| {
            let (season, episode) = (season.unwrap_or_default(), episode.unwrap_or_default());
            browse::episode_label(line, &item.name, &series, season, episode).0
        });
        if lines.iter().any(|line| !line.trim().is_empty()) {
            return lines;
        }
    }
    if is_season {
        let number = item.index_number.map(|number| format!("{number}. "));
        let detail = time_left(item).or_else(|| item.duration().map(length));
        return [
            format!("{}{}", number.unwrap_or_default(), item.name),
            detail.unwrap_or_default(),
        ];
    }
    let detail = time_left(item).unwrap_or_else(|| item.name.clone());
    if series.is_empty() {
        return [item.name.clone(), join([episode_number(item), time_left(item)])];
    }
    [series, join([episode_number(item), Some(detail)])]
}

/// Most seasons have no picture of their own, so they get the one of the show.
pub(super) fn poster_of_season(item: &Item) -> Option<Item> {
    let has_own = item.image_tags.contains_key("Primary");
    let series = item.series_id.as_ref().zip(item.series_primary_image_tag.as_ref());
    let (id, tag) = series.filter(|_| item.kind == "Season" && !has_own)?;
    Some(Item {
        data: jfc_core::api::ItemData {
            id: id.clone(),
            kind: "Series".into(),
            image_tags: [("Primary".into(), tag.clone())].into(),
            ..Default::default()
        },
        ..Default::default()
    })
}

/// What every card of a row or a grid has in common.
#[derive(Clone, Copy)]
pub(super) struct Cards {
    pub(super) shape: Shape,
    pub(super) width: f32,
    pub(super) gap: f32,
    pub(super) text: f32,
    /// How far the title moves down below the ring.
    pub(super) shift: f32,
    /// The episodes of one season, which need no name of the show.
    pub(super) is_season: bool,
    pub(super) second: Second,
}

/// What the second line below a card says.
#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Second {
    #[default]
    Usual,
    /// For the albums on the page of their artist.
    Year,
    /// For the books on the page of another one.
    Author,
    /// Which episode of a show on Home comes next or is new.
    New,
}

impl Second {
    fn of(self, item: &Item) -> Option<String> {
        match self {
            Self::Usual | Self::New => None,
            Self::Year => Some(item.production_year.map(|year| year.to_string()).unwrap_or_default()),
            Self::Author => Some(songs::authors(item)).filter(|names| !names.is_empty()),
        }
    }
}

impl Cards {
    pub(super) fn height(&self) -> f32 {
        if self.text == 0. {
            return self.shape.height(self.width);
        }
        self.shape.height(self.width) + 14. + self.shift + self.text * 1.375 * 2.
    }
}

/// The cards of a row that are on the screen.
pub(super) struct Row<'a> {
    /// Its place on the screen.
    pub(super) n: usize,
    pub(super) seat: Seat,
    /// A title is missing while the server has not sent it yet.
    pub(super) items: Vec<Option<&'a Item>>,
    pub(super) selected: Option<usize>,
    pub(super) cards: Cards,
    /// Where the first card is on the screen.
    pub(super) left: f32,
}

/// Where the first card of a row belongs.
#[derive(Clone, Copy)]
pub(super) enum Seat {
    Shelf {
        row: usize,
        first: usize,
    },
    Grid {
        first: usize,
    },
    /// A picture that is no card.
    Still,
    /// The first entry on the screen of a list on a page that changes a title.
    Entry {
        row: usize,
        first: usize,
    },
}

/// A card for something that is no title, like an image of a provider.
pub(super) struct Plain {
    pub(super) url: Option<String>,
    /// A smaller copy to draw instead, or `None` in it while that is not ready.
    pub(super) small: Option<Option<Arc<RenderImage>>>,
    pub(super) lines: [String; 2],
}

impl Desktop {
    /// The address of the picture on a card, in the size that the card has on the screen.
    pub(super) fn tv_art(&self, item: &Item, cards: &Cards, window: &Window) -> Option<Arc<str>> {
        let width = u(cards.width).to_pixels(window.rem_size());
        let width = px(f32::from(width) * photos::overhang(item, cards.shape));
        self.sized_art(item, cards.shape == Shape::Wide, width, window)
    }

    /// The same for a card of this width. The addresses stay until the page is loaded again.
    pub(crate) fn sized_art(&self, item: &Item, is_wide: bool, width: Pixels, window: &Window) -> Option<Arc<str>> {
        let client = self.client.as_ref()?;
        let width = (f32::from(width) * window.scale_factor() / 20.).ceil() as u32 * 20;
        let mut art = self.tv.art.borrow_mut();
        let urls = art.entry(key((&item.id, is_wide, width))).or_insert_with(|| {
            let own = Some(self.settings.ui.episode_artwork);
            let own = own.filter(|mode| *mode != EpisodeArtwork::Still && item.kind == "Episode");
            let modes = own.into_iter().chain([EpisodeArtwork::Still]);
            let series = poster_of_season(item);
            let item = series.as_ref().unwrap_or(item);
            modes
                .filter_map(|mode| browse::sized_artwork(client, item, is_wide, mode, width))
                .map(Arc::from)
                .collect()
        });
        urls.iter()
            .find(|url| !matches!(self.images.get(&***url), Some(None)))
            .cloned()
    }

    /// Draws a row in one go, without an element for every part of a card, because that takes most of the time.
    pub(super) fn tv_cards(&self, row: Row, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Row {
            n,
            seat,
            items,
            selected,
            cards,
            left,
        } = row;
        let (is_home, scale) = (self.page == Page::Home, self.styles.scale.to_bits());
        let mut content = DefaultHasher::new();
        (is_home, scale, selected, left.to_bits()).hash(&mut content);
        (cards.shape as u8, cards.width.to_bits(), items.len()).hash(&mut content);
        let format = self.settings.ui.episode_format.as_ref();
        let mut images = Vec::with_capacity(items.len());
        let mut lines = Vec::with_capacity(items.len());
        for item in &items {
            let url = item.and_then(|item| self.tv_art(item, &cards, window));
            let image = url.as_ref().and_then(|url| match self.images.get(&**url) {
                Some(image) => image.clone(),
                None => {
                    self.requests.borrow_mut().visible.push(url.to_string());
                    None
                }
            });
            (url.is_some(), image.as_ref().map(|image| image.id())).hash(&mut content);
            if let Some(item) = item {
                let data = &item.user_data;
                (&item.id, data.played, data.unplayed_item_count, self.tv_is_chosen(item)).hash(&mut content);
                is_recording(item).hash(&mut content);
                data.played_percentage.map(f64::to_bits).hash(&mut content);
            }
            let caption = item.filter(|_| cards.text > 0.);
            let caption = caption.map(|item| {
                let [name, usual] = self::caption(item, format, cards.is_season);
                if cards.second == Second::New && item.kind == "Series" {
                    return [name, self.news_of(&item.id)];
                }
                [name, cards.second.of(item).unwrap_or(usual)]
            });
            caption.hash(&mut content);
            let download = item
                .filter(|_| cards.text > 0.)
                .and_then(|item| self.tv_download_mark(item));
            let download = download.map(downloads::Mark::icon);
            download.map(|(icon, _)| icon.path()).hash(&mut content);
            lines.push(caption.unwrap_or_default());
            images.push((url.is_some(), image));
        }
        let step = cards.width + cards.gap;
        let size = (step * items.len() as f32, cards.height());
        let is_card = !matches!(seat, Seat::Still);
        self.tv_part(("cards", n), content.finish(), size, cx, || {
            let pictures = items.iter().zip(images.into_iter().zip(lines)).enumerate().map(
                |(column, (item, ((has_url, image), lines)))| Picture {
                    lines: lines.map(SharedString::from),
                    is_chosen: item.is_some_and(|item| self.tv_is_chosen(item)),
                    is_recording: item.is_some_and(is_recording),
                    mark: item.filter(|_| is_card).and_then(|item| self.tv_mark(item)),
                    download: item
                        .and_then(|item| self.tv_download_mark(item))
                        .map(downloads::Mark::icon),
                    progress: item.filter(|_| is_card).and_then(progress),
                    icon: item.filter(|_| !has_url).map(icon),
                    image,
                    small: None,
                    cards,
                    is_whole: false,
                    is_selected: selected == Some(column),
                    paint: self.tv.paint,
                    finish: self.tv.finish[cards.shape as usize].clone(),
                },
            );
            let pictures: std::rc::Rc<[Picture]> = pictures.collect();
            move |_, _, cx| Self::tv_draw_pictures(pictures.clone(), step, (seat, left), cx)
        })
    }

    /// Draws a row of cards for what is no title. `row` is its place on the screen.
    pub(super) fn tv_plain_cards(
        &self,
        (row, seat): (usize, Seat),
        plain: Vec<Plain>,
        selected: Option<usize>,
        cards: Cards,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let has_failed = |url: &String| matches!(self.images.get(url), Some(None));
        let icons = plain.iter().map(|card| card.url.as_ref().is_none_or(has_failed));
        let icons: Vec<_> = icons.collect();
        let small: Vec<_> = plain.iter().map(|card| card.small.clone().flatten()).collect();
        let images = plain.iter().map(|card| {
            let image = self.artwork(card.url.clone()?);
            image.filter(|_| card.small.is_none())
        });
        let images: Vec<_> = images.collect();
        let lines: Vec<_> = plain.iter().map(|card| &card.lines).collect();
        let ids: Vec<_> = images.iter().flatten().map(|image| image.id()).collect();
        let small_ids: Vec<_> = small.iter().map(|image| image.as_ref().map(|image| image.id)).collect();
        let look = (selected, cards.shape as u8, cards.width.to_bits());
        let key = key((look, lines, ids, small_ids, &icons));
        let step = cards.width + cards.gap;
        let (size, left) = ((step * plain.len() as f32, cards.height()), self.tv_left());
        self.tv_part(("plain", row), key, size, cx, || {
            let pictures = plain
                .into_iter()
                .zip(images.into_iter().zip(small))
                .zip(icons)
                .enumerate();
            let pictures = pictures.map(|(column, ((card, (image, small)), has_icon))| Picture {
                lines: card.lines.map(SharedString::from),
                is_chosen: false,
                is_recording: false,
                mark: None,
                download: None,
                progress: None,
                icon: has_icon.then_some(IconName::Image),
                image,
                small,
                cards,
                is_whole: true,
                is_selected: selected == Some(column),
                paint: self.tv.paint,
                finish: self.tv.finish[cards.shape as usize].clone(),
            });
            let pictures: std::rc::Rc<[Picture]> = pictures.collect();
            move |_, _, cx| Self::tv_draw_pictures(pictures.clone(), step, (seat, left), cx)
        })
    }

    fn tv_draw_pictures(
        pictures: std::rc::Rc<[Picture]>,
        step: f32,
        (seat, left): (Seat, f32),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let paint = move |row: Bounds<Pixels>, _: (), window: &mut Window, cx: &mut App| {
            let (base, step) = (window.text_style(), u(step).to_pixels(window.rem_size()));
            for (column, picture) in pictures.iter().enumerate() {
                picture.paint(row.origin + point(step * column as f32, px(0.)), &base, window, cx);
            }
        };
        div()
            .size_full()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |app, event: &MouseDownEvent, window, cx| {
                    let x = event.position.x / window.rem_size() * 32.;
                    app.tv_press_card(seat, ((x - left) / step).max(0.) as usize, window, cx);
                    cx.notify();
                }),
            )
            .child(canvas(|_, _, _| (), paint).size_full())
            .into_any_element()
    }

    /// Whether "Select" has put the title into the bar above the page.
    fn tv_is_chosen(&self, item: &Item) -> bool {
        self.selected_items.iter().any(|chosen| chosen.id == item.id)
    }

    /// The mark in the corner: watched, or how many episodes are left.
    pub(super) fn tv_mark(&self, item: &Item) -> Option<Mark> {
        let data = &item.user_data;
        match data.unplayed_item_count.filter(|count| *count > 0) {
            _ if !is_watchable(item) => None,
            Some(_) if self.page == Page::Home => None,
            // The server counts photos as videos that nobody has watched.
            Some(_) if item.kind == "Folder" && (self.content.albums.is_some() || self.tv_has_photos()) => None,
            Some(100..) => Some(Mark::Count("99+".into())),
            Some(count) => Some(Mark::Count(count.to_string().into())),
            None => is_played(item).then_some(Mark::Played),
        }
    }
}

/// Whether a title can be marked as watched.
pub(crate) fn is_watchable(item: &Item) -> bool {
    item.kind != "Program"
        && (matches!(item.kind.as_str(), "Season" | "Series" | "BoxSet" | "Folder")
            || item.media_type == "Book"
            || (item.media_type == "Video" && item.kind != "TvChannel")
            || (item.media_type == "Audio" && item.kind == "AudioBook"))
}

/// Whether the server records this at the moment.
fn is_recording(item: &Item) -> bool {
    item.status.as_deref() == Some("InProgress")
}

pub(crate) fn is_played(item: &Item) -> bool {
    item.user_data.played || item.user_data.played_percentage.is_some_and(|part| part >= 100.)
}

pub(crate) fn progress(item: &Item) -> Option<f32> {
    let part = item.user_data.played_percentage? as f32 / 100.;
    // One that was watched can be in the middle again.
    let is_begun = item.user_data.playback_position_ticks > 0 && part < 1.;
    (part > 0. && (is_begun || !is_played(item))).then_some(part.min(1.))
}

/// Stands for a picture that the server does not have.
pub(crate) fn icon(item: &Item) -> IconName {
    match item.kind.as_str() {
        "Movie" => IconName::Clapperboard,
        "Series" | "Season" | "Episode" => IconName::Tv,
        "Audio" | "MusicAlbum" | "MusicArtist" | "MusicGenre" => IconName::Music,
        "TvChannel" | "Program" | "Timer" | "SeriesTimer" => IconName::Radio,
        "Playlist" => IconName::ListMusic,
        "Book" | "AudioBook" => IconName::BookOpen,
        "Photo" | "PhotoAlbum" => IconName::Image,
        "BoxSet" | "Genre" | "Studio" => IconName::Layers,
        "Person" => IconName::CircleUser,
        _ => menu::library_icon(item.collection_type.as_deref().unwrap_or_default()),
    }
}

#[derive(Clone, Hash)]
pub(super) enum Mark {
    Played,
    Count(SharedString),
}

/// How the theme wants the parts of a card to look.
#[derive(Default)]
pub(super) struct Finish {
    frame: Style,
    pub(super) title: TextStyleRefinement,
    pub(super) detail: TextStyleRefinement,
    played: Style,
    count: Style,
    bar: Style,
    fill: Style,
}

impl Finish {
    /// One for every shape.
    pub(super) fn all(styles: &Styles, paint: &Paint) -> [std::rc::Rc<Self>; 3] {
        [0, 1, 2].map(|shape| Self::new(shape, styles, paint).into())
    }

    fn new(shape: usize, styles: &Styles, paint: &Paint) -> Self {
        let look = |base: StyleRefinement, parts: &[Part]| {
            let look = parts.iter().fold(base, |look, part| styles.look(look, part[shape]));
            let mut style = Style::default();
            style.refine(&look);
            style
        };
        // The accent of Appearance comes before the one of the theme.
        let own = styles.custom_color("accent").map(Fill::from);
        let accented = |mut style: Style| {
            style.background = own.clone().or(style.background);
            style
        };
        let base = StyleRefinement::default;
        let words = |part: &Part| {
            let mut text = look(base(), std::slice::from_ref(part)).text;
            on_page(&mut text, paint);
            text
        };
        let mark = base().rounded(u(20.)).bg(paint.accent).text_color(white());
        let fill = base().rounded(u(4.)).bg(paint.accent);
        Self {
            frame: look(base().rounded(u(12.)).bg(paint.dim(0.1)), &[FRAME, PICTURE]),
            title: words(&TITLE),
            detail: words(&SUBTITLE),
            played: accented(look(mark.clone(), &[PLAYED])),
            count: accented(look(mark, &[COUNT])),
            bar: look(base().rounded(u(4.)).bg(rgba(0xffffff59)), &[BAR]),
            fill: accented(look(fill, &[FILL])),
        }
    }
}

/// The color of the progress on a card, which stands for the accent of the theme.
pub(crate) fn accent(styles: &Styles) -> Option<Hsla> {
    solid(&styles.look(StyleRefinement::default(), FILL[Shape::Poster as usize]))
}

/// Everything that a card shows. It is painted without an element for each part, because a page has many cards.
#[derive(Clone)]
struct Picture {
    lines: [SharedString; 2],
    is_chosen: bool,
    is_recording: bool,
    mark: Option<Mark>,
    /// Whether the title is on this device, in front of the second line.
    download: Option<(IconName, u32)>,
    progress: Option<f32>,
    icon: Option<IconName>,
    image: Option<Arc<Image>>,
    small: Option<Arc<RenderImage>>,
    cards: Cards,
    /// Shows all of a picture with another shape instead of its middle.
    is_whole: bool,
    is_selected: bool,
    paint: Paint,
    finish: std::rc::Rc<Finish>,
}

impl Picture {
    fn paint(&self, origin: Point<Pixels>, base: &TextStyle, window: &mut Window, cx: &mut App) {
        let rem = window.rem_size();
        let p = |pixels: f32| u(pixels).to_pixels(rem);
        let Cards {
            shape,
            width,
            text,
            shift,
            ..
        } = self.cards;
        let frame = Bounds::new(origin, size(p(width), p(shape.height(width))));
        let image = self.image.clone().and_then(|image| image.use_render_image(window, cx));
        let image = self.small.clone().or(image);
        let corners = self.finish.frame.corner_radii.to_pixels(rem);
        self.finish.frame.paint(frame, window, cx, |window, cx| {
            if let Some(image) = image {
                let ratio = image.size(0).width.0 as f32 / image.size(0).height.0.max(1) as f32;
                let is_other = !(0.95..1.05).contains(&(ratio * frame.size.height / frame.size.width));
                let fit = if self.is_whole && is_other {
                    ObjectFit::Contain
                } else {
                    ObjectFit::Cover
                };
                let whole = fit.get_bounds(frame, image.size(0));
                let _ = window.paint_image(frame, whole, corners, image, 0, false);
            } else if let Some(icon) = self.icon {
                let side = p(72.);
                let place = Bounds::centered_at(frame.center(), size(side, side));
                self.paint_icon(icon, place, self.paint.dim(0.25), window, cx);
            }
            if let Some(progress) = self.progress {
                let mut bar = frame;
                bar.origin += point(p(14.), frame.size.height - p(22.));
                bar.size = size(frame.size.width - p(28.), p(8.));
                self.finish.bar.paint(bar, window, cx, |_, _| {});
                bar.size.width *= progress;
                self.finish.fill.paint(bar, window, cx, |_, _| {});
            }
            if self.is_recording {
                // The dot that the guide has for it too.
                let middle = point(frame.right() - p(32.), frame.top() + p(32.));
                for (side, color) in [(p(40.), rgba(0x000000a0)), (p(24.), rgb(RECORDING))] {
                    let dot = Bounds::centered_at(middle, size(side, side));
                    window.paint_quad(fill(dot, color).corner_radii(side / 2.));
                }
            } else if let Some(mark) = &self.mark {
                self.paint_mark(mark, frame, base, window, cx);
            }
            if self.is_chosen {
                let corner = Bounds::new(frame.origin + point(p(12.), p(12.)), size(p(40.), p(40.)));
                window.paint_quad(fill(corner, self.paint.fill).corner_radii(p(8.)));
                let check = Bounds::centered_at(corner.center(), size(p(28.), p(28.)));
                self.paint_icon(IconName::SquareCheck, check, self.paint.on_fill, window, cx);
            }
        });
        if self.is_selected {
            let corners = corners.map(|corner| *corner + p(10.));
            let ring = quad(
                frame.dilate(p(10.)),
                corners,
                transparent_black(),
                p(6.),
                self.paint.fill,
                BorderStyle::Solid,
            );
            window.paint_quad(ring);
        }
        if text == 0. {
            return;
        }
        let mut top = frame.bottom() + p(14. + if self.is_selected { shift } else { 0. });
        let strength = if self.is_selected { 0.85 } else { 0.6 };
        let styles = [
            (&self.finish.title, text, 1.),
            (&self.finish.detail, text - 2., strength),
        ];
        for (n, (line, (look, height, strength))) in self.lines.iter().zip(styles).enumerate() {
            let mut style = base.clone();
            style.color = self.paint.dim(strength);
            style.refine(look);
            if n == 0 && self.is_selected {
                style.font_weight = FontWeight::SEMIBOLD;
            }
            let high = p(height * 1.375);
            let shift = match self.download.filter(|_| n == 1) {
                Some((icon, color)) => {
                    let side = p(height);
                    let place = Bounds::new(point(frame.left(), top + (high - side) / 2.), size(side, side));
                    self.paint_icon(icon, place, rgb(color).into(), window, cx);
                    side + p(8.)
                }
                None => px(0.),
            };
            let line = text_line(line, &style, p(height), Some(frame.size.width - shift), window);
            let _ = line.paint(
                point(frame.left() + shift, top),
                high,
                TextAlign::Left,
                None,
                window,
                cx,
            );
            top += high;
        }
    }

    fn paint_mark(&self, mark: &Mark, frame: Bounds<Pixels>, base: &TextStyle, window: &mut Window, cx: &mut App) {
        let rem = window.rem_size();
        let p = |pixels: f32| u(pixels).to_pixels(rem);
        let (style, count) = match mark {
            Mark::Played => (&self.finish.played, None),
            Mark::Count(count) => (&self.finish.count, Some(count)),
        };
        let mut text = base.clone();
        text.refine(&style.text);
        text.font_weight = FontWeight::SEMIBOLD;
        let line = count.map(|count| text_line(count, &text, p(22.), None, window));
        let width = line.as_ref().map_or(p(40.), |line| (line.width() + p(20.)).max(p(40.)));
        let place = Bounds::new(
            point(frame.right() - p(12.) - width, frame.top() + p(12.)),
            size(width, p(40.)),
        );
        style.paint(place, window, cx, |window, cx| match line {
            Some(line) => {
                let left = place.center().x - line.width() / 2.;
                let _ = line.paint(point(left, place.top()), p(40.), TextAlign::Left, None, window, cx);
            }
            None => {
                let check = Bounds::centered_at(place.center(), size(p(26.), p(26.)));
                self.paint_icon(IconName::Check, check, text.color, window, cx);
            }
        });
    }

    fn paint_icon(&self, icon: IconName, place: Bounds<Pixels>, color: Hsla, window: &mut Window, cx: &App) {
        let _ = window.paint_svg(place, icon.path(), None, TransformationMatrix::unit(), color, cx);
    }
}

/// One line of text, with an ellipsis if it is wider than `width`.
pub(super) fn text_line(
    text: &SharedString,
    style: &TextStyle,
    size: Pixels,
    width: Option<Pixels>,
    window: &Window,
) -> ShapedLine {
    let system = window.text_system();
    let runs = [style.to_run(text.len())];
    let Some(width) = width else {
        return system.shape_line(text.clone(), size, &runs, None);
    };
    let mut wrapper = system.line_wrapper(style.font(), size);
    let (text, runs) = wrapper.truncate_line(text.clone(), width, "\u{2026}", &runs, TruncateFrom::End);
    system.shape_line(text, size, &runs, None)
}

#[cfg(test)]
mod tests {
    use super::{Item, Second, Shape, caption, length, poster_of_season, progress};
    use serde_json::json;

    fn item(value: serde_json::Value) -> Item {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn times_are_short() {
        assert_eq!(length(6720.), "1 h 52 min");
        assert_eq!(length(7200.), "2 h");
        assert_eq!(length(2880.), "48 min");
        assert_eq!(length(3.), "1 min");
    }

    #[test]
    fn a_title_that_was_watched_can_be_in_the_middle_again() {
        let part = |data: serde_json::Value| progress(&item(json!({"UserData": data})));
        assert_eq!(
            part(json!({"PlayedPercentage": 25, "PlaybackPositionTicks": 5})),
            Some(0.25)
        );
        let again = json!({"Played": true, "PlayedPercentage": 25, "PlaybackPositionTicks": 5});
        assert_eq!(part(again), Some(0.25));
        // A show with some episodes watched, and one with all of them.
        assert_eq!(part(json!({"PlayedPercentage": 25})), Some(0.25));
        assert_eq!(part(json!({"Played": true, "PlayedPercentage": 100})), None);
        assert_eq!(part(json!({"Played": true})), None);
    }

    #[test]
    fn the_second_line_says_what_is_next() {
        let hour = 36_000_000_000i64;
        let film = json!({"Type": "Movie", "Name": "Film", "ProductionYear": 2019, "RunTimeTicks": 2 * hour});
        assert_eq!(caption(&item(film.clone()), None, false), ["Film", "2019"]);
        let mut started = film;
        started["UserData"] = json!({"PlaybackPositionTicks": hour});
        assert_eq!(caption(&item(started), None, false), ["Film", "1 h left"]);

        let mut episode = json!({
            "Type": "Episode", "Name": "Low Tide", "SeriesName": "Harbor Street",
            "ParentIndexNumber": 2, "IndexNumber": 4, "RunTimeTicks": hour
        });
        assert_eq!(
            caption(&item(episode.clone()), None, false),
            ["Harbor Street", "S2 E4, Low Tide"]
        );
        episode["UserData"] = json!({"PlaybackPositionTicks": hour / 2});
        assert_eq!(
            caption(&item(episode.clone()), None, false),
            ["Harbor Street", "S2 E4, 30 min left"]
        );
        assert_eq!(
            caption(&item(episode.clone()), None, true),
            ["4. Low Tide", "30 min left"]
        );
        let person = json!({"Type": "Person", "Name": "Ada Example", "Taglines": ["The Keeper"]});
        assert_eq!(caption(&item(person), None, false), ["Ada Example", "The Keeper"]);
        let season =
            json!({"Type": "Season", "Name": "Season 2", "SeriesName": "Harbor Street", "ProductionYear": 2022});
        assert_eq!(caption(&item(season), None, false), ["Season 2", "Harbor Street"]);
        let own = ["{title}".to_owned(), "{series} {season}x{episode}".to_owned()];
        assert_eq!(
            caption(&item(episode), Some(&own), false),
            ["Low Tide", "Harbor Street 2x4"]
        );
        let photo = json!({"Type": "Photo", "Name": "IMG_2023", "ProductionYear": 2024});
        assert_eq!(caption(&item(photo), None, false), ["", ""]);
        let album = json!({"Type": "PhotoAlbum", "Name": "Garden Party", "RecursiveItemCount": 71});
        assert_eq!(caption(&item(album), None, false), ["Garden Party", "71 photos"]);
        let nameless = json!({"Type": "Episode", "Name": "Pilot", "IndexNumber": 1});
        assert_eq!(caption(&item(nameless), None, false), ["Pilot", "E1"]);
    }

    #[test]
    fn a_card_does_not_repeat_the_name_of_the_page() {
        let album = item(json!({"Type": "MusicAlbum", "ProductionYear": 2022, "AlbumArtist": "The Tidemarks"}));
        assert_eq!(Second::Year.of(&album).unwrap(), "2022");
        assert_eq!(Second::Year.of(&item(json!({"Type": "MusicAlbum"}))).unwrap(), "");
        assert_eq!(Second::Usual.of(&album), None);
        let book = item(json!({"Type": "Book", "People": [{"Name": "Tobias Wren", "Type": "Author"}]}));
        assert_eq!(Second::Author.of(&book).unwrap(), "Tobias Wren");
        // A book without an author keeps the usual line.
        assert_eq!(Second::Author.of(&item(json!({"Type": "Book"}))), None);
    }

    #[test]
    fn a_season_without_a_picture_has_the_one_of_the_show() {
        let mut season = json!({"Type": "Season", "Id": "two", "SeriesId": "show", "SeriesPrimaryImageTag": "tag"});
        let show = poster_of_season(&item(season.clone())).unwrap();
        assert_eq!((show.id.as_str(), show.image_tags["Primary"].as_str()), ("show", "tag"));
        season["ImageTags"] = json!({"Primary": "own"});
        assert!(poster_of_season(&item(season)).is_none());
        let episode = json!({"Type": "Episode", "SeriesId": "show", "SeriesPrimaryImageTag": "tag"});
        assert!(poster_of_season(&item(episode)).is_none());
    }

    #[test]
    fn pictures_have_the_shape_of_their_kind() {
        let film = [item(json!({"Type": "Movie"}))];
        assert_eq!(Shape::of(&film, false), Shape::Poster);
        assert_eq!(Shape::of(&film, true), Shape::Wide);
        assert_eq!(Shape::of(&[item(json!({"Type": "MusicAlbum"}))], false), Shape::Square);
        assert_eq!(Shape::Wide.height(380.), 214.);
    }
}
