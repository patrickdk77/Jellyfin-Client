use super::*;
use egg::{Code, Drawing, Egg, Poster};
use gpui_kit::component::WindowExt;
use jfc_core::api::{ImageKind, ImageOptions, ItemsQuery, ParentalRating, Result};
use jfc_core::session::PlaybackSession;
use jfc_core::store::{self, Ui};
use std::{collections::HashSet, time::Instant};

const STEP_TIME: Duration = Duration::from_secs(30);
const FADE: Duration = Duration::from_secs(1);
const BATCH: usize = 60;
const US_RATINGS: [(&str, i64); 10] = [
    ("G", 0),
    ("TV-G", 0),
    ("TV-Y", 0),
    ("TV-Y7", 7),
    ("PG", 10),
    ("TV-PG", 10),
    ("PG-13", 13),
    ("TV-14", 14),
    ("R", 17),
    ("TV-MA", 17),
];
/// These count as 18. The server gives NC-17 the value of R, and no value to the others.
const ADULT: [&str; 6] = ["NC-17", "X", "Unrated", "Not Rated", "NR", "UR"];

#[derive(PartialEq)]
pub(super) enum Input {
    Key(String),
    Button,
    Scroll,
    Move(Point<Pixels>),
    /// A finger that something can follow. Its tap or its scroll comes after that.
    Finger,
}

struct Swallowed {
    input: Input,
    at: Instant,
    repeated: bool,
}

#[derive(Default)]
struct Gesture {
    mouse: Option<Point<Pixels>>,
    swallowed: Option<Swallowed>,
}

impl Gesture {
    /// Whether the input must not reach the app, or `None` if it is not one. The rest of the gesture that closed the
    /// screensaver is held back too: a held key, more scrolling, or the click right after a mouse movement.
    fn input(&mut self, input: Input, shown: bool, now: Instant) -> Option<bool> {
        if input == Input::Finger {
            return (!shown).then_some(false);
        }
        if let Input::Move(position) = input
            && self.mouse.replace(position) == Some(position)
        {
            return None;
        }
        let last = self.swallowed.take();
        let same = last.as_ref().is_some_and(|last| last.input == input);
        let swallow = shown
            || last.as_ref().is_some_and(|last| {
                let gap = match (same, last.repeated) {
                    (true, false) => 1000,
                    (true, true) => 250,
                    (false, _) => 500,
                };
                now - last.at < Duration::from_millis(gap)
            });
        if shown || (swallow && same) {
            self.swallowed = Some(Swallowed {
                input,
                at: now,
                repeated: !shown,
            });
        } else if swallow {
            self.swallowed = last;
        }
        Some(swallow)
    }
}

#[derive(Debug, PartialEq)]
enum Wanted {
    Nothing,
    NoChange,
    Titles,
    Song,
}

#[derive(Clone, Copy)]
struct Playing {
    loaded: bool,
    paused: bool,
    audio: bool,
}

fn wanted(slideshow: bool, playing: Option<Playing>) -> Wanted {
    match playing {
        _ if slideshow => Wanted::Nothing,
        None | Some(Playing { paused: true, .. }) => Wanted::Titles,
        Some(Playing { loaded: false, .. }) => Wanted::NoChange,
        Some(Playing { audio: true, .. }) => Wanted::Song,
        Some(_) => Wanted::Nothing,
    }
}

#[derive(Clone)]
pub(super) struct Picture {
    id: u64,
    pub(super) image: Arc<RenderImage>,
}

impl Picture {
    fn fill(&self, fit: ObjectFit) -> Img {
        img(self.image.clone()).absolute().inset_0().size_full().object_fit(fit)
    }
}

fn shade() -> Div {
    div().absolute().inset_0().bg(rgba(0x00000099))
}

struct Loader {
    client: Client,
    dir: Arc<std::path::PathBuf>,
    svg: SvgRenderer,
    size: [u32; 2],
    date_format: String,
}

impl Loader {
    /// A picture that is on the screen already is used again.
    fn picture(
        &self,
        (item, kind, tag): (&str, ImageKind, Option<&String>),
        options: ImageOptions,
        shown: &[Picture],
    ) -> Option<Picture> {
        let options = ImageOptions {
            tag: tag.cloned(),
            ..options
        };
        let url = self.client.image_url(item, kind, &options).ok()?;
        let image = cache::artwork(&self.dir, &self.client, &url)?;
        if let Some(picture) = shown.iter().find(|picture| picture.id == image.id) {
            return Some(picture.clone());
        }
        Some(Picture {
            id: image.id,
            image: image.to_image_data(self.svg.clone()).ok()?,
        })
    }

    fn backdrop(&self) -> ImageOptions {
        let [width, height] = self.size;
        ImageOptions {
            fill_width: Some(width),
            fill_height: Some(height),
            format: Some("Jpg".into()),
            ..Default::default()
        }
    }
}

struct Title {
    backdrop: Picture,
    logo: Option<Picture>,
    name: String,
    year: Option<i32>,
}

impl Title {
    fn load(loader: &Loader, item: &Item) -> Option<Self> {
        let [width, height] = loader.size;
        let backdrop = item.backdrop_image_tags.first()?;
        let logo = ImageOptions {
            max_width: Some(width * 35 / 100),
            max_height: Some(height * 14 / 100),
            format: Some("Png".into()),
            ..Default::default()
        };
        Some(Self {
            backdrop: loader.picture((&item.id, ImageKind::Backdrop, Some(backdrop)), loader.backdrop(), &[])?,
            logo: item
                .image_tags
                .get("Logo")
                .and_then(|tag| loader.picture((&item.id, ImageKind::Logo, Some(tag)), logo, &[])),
            name: item.name.clone(),
            year: item.production_year,
        })
    }

    fn view(&self, window: &Window) -> Div {
        let Size { width, height } = window.viewport_size();
        let name = match &self.logo {
            Some(Picture { image: logo, .. }) => {
                let size = logo.size(0).map(|side| px(side.0 as f32 / window.scale_factor()));
                img(logo.clone()).w(size.width).h(size.height).into_any_element()
            }
            None => div()
                .text_size(height * 0.06)
                .font_weight(FontWeight::SEMIBOLD)
                .child(self.name.clone())
                .into_any_element(),
        };
        let year = self
            .year
            .map(|year| div().text_size(height * 0.025).child(year.to_string()));
        div()
            .absolute()
            .inset_0()
            .child(self.backdrop.fill(ObjectFit::Cover))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(relative(0.6))
                    .bg(linear_gradient(
                        180.,
                        linear_color_stop(rgba(0x00000000), 0.),
                        linear_color_stop(rgba(0x000000b3), 1.),
                    )),
            )
            .child(
                div()
                    .absolute()
                    .left(width * 0.05)
                    .right(width * 0.05)
                    .bottom(height * 0.05)
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(height * 0.015)
                    .text_color(white())
                    .child(name)
                    .children(year),
            )
    }
}

/// The song, the artists and the album with its year. For an audiobook the chapter, the book and the author.
fn song_lines(item: &Item, chapter: Option<String>) -> Vec<String> {
    let list = |names: Vec<&str>| Some(names.join(", ")).filter(|names| !names.is_empty());
    let artists = || list(item.artists.iter().map(String::as_str).collect());
    let album_artists = || {
        let names = item.album_artists.iter().map(|artist| artist.name.as_str());
        list(names.collect()).or(item.album_artist.clone())
    };
    let album = item.album.clone().filter(|album| !album.is_empty());
    let name = item.name.clone();
    let lines = if item.kind == "AudioBook" {
        let title = chapter.unwrap_or(name.clone());
        let book = album.unwrap_or(name);
        let authors = item.people.iter().filter(|person| person.kind == "Author");
        let authors = list(authors.map(|person| person.name.as_str()).collect());
        let author = authors.or_else(album_artists).or_else(artists);
        [Some(title.clone()), Some(book).filter(|book| *book != title), author]
    } else {
        let album = match (album, item.production_year) {
            (Some(album), Some(year)) => Some(format!("{album} ({year})")),
            (album, year) => album.or(year.map(|year| year.to_string())),
        };
        [Some(name), artists().or_else(album_artists), album]
    };
    lines.into_iter().flatten().collect()
}

/// Left and bottom distance of cover and text as shares of the window. The steps are small, but over time they go through
/// a large part of it, so that nothing burns in.
fn place(step: usize) -> [f32; 2] {
    let wave = |steps: usize| {
        let n = step % (2 * steps);
        n.min(2 * steps - n) as f32 / steps as f32
    };
    [0.05 + 0.3 * wave(6), 0.05 + 0.2 * wave(4)]
}

#[derive(Clone)]
struct Song {
    /// What plays, or `None` for artwork of the library.
    item: Option<String>,
    lines: Vec<String>,
    backdrop: Option<Picture>,
    cover: Option<Picture>,
    step: usize,
    moved: Instant,
}

impl Song {
    fn load(loader: &Loader, item: &Item, lines: Vec<String>, shown: Option<Self>) -> Self {
        let (step, moved) = shown
            .as_ref()
            .map_or((0, Instant::now()), |song| (song.step, song.moved));
        let shown: Vec<_> = shown
            .into_iter()
            .flat_map(|song| [song.backdrop, song.cover])
            .flatten()
            .collect();
        let own = item.image_tags.get("Primary").map(|tag| (&item.id, Some(tag)));
        let album = item
            .album_id
            .as_ref()
            .zip(item.album_primary_image_tag.as_ref().map(Some));
        // For a book in several files the server can have the cover at their folder only.
        let folder = item
            .parent_id
            .as_ref()
            .filter(|_| item.kind == "AudioBook")
            .map(|id| (id, None));
        let cover = own.or(album).or(folder);
        let cover = |options| {
            let (id, tag) = cover?;
            loader.picture((id, ImageKind::Primary, tag), options, &shown)
        };
        let own = item.backdrop_image_tags.first().map(|tag| (&item.id, tag));
        let parent = item
            .parent_backdrop_item_id
            .as_ref()
            .zip(item.parent_backdrop_image_tags.first());
        let backdrop = own
            .or(parent)
            .and_then(|(id, tag)| loader.picture((id, ImageKind::Backdrop, Some(tag)), loader.backdrop(), &shown));
        let side = Some(loader.size[1] * 30 / 100);
        Self {
            item: Some(item.id.clone()),
            lines,
            backdrop: backdrop.or_else(|| cover(loader.backdrop())),
            cover: cover(ImageOptions {
                max_width: side,
                max_height: side,
                format: Some("Jpg".into()),
                ..Default::default()
            }),
            step,
            moved,
        }
    }

    /// The same song with another chapter or at the next place, if it is time for one of them.
    fn next(&self, lines: Vec<String>) -> Option<Self> {
        let moves = self.moved.elapsed() >= STEP_TIME;
        (moves || lines != self.lines).then(|| Self {
            lines,
            step: self.step + usize::from(moves),
            moved: if moves { Instant::now() } else { self.moved },
            ..self.clone()
        })
    }

    /// Whether background, cover and text are the same.
    fn same(&self, other: &Self) -> [bool; 3] {
        let same = |a: &Option<Picture>, b: &Option<Picture>| a.as_ref().map(|a| a.id) == b.as_ref().map(|b| b.id);
        let cover = self.step == other.step && same(&self.cover, &other.cover);
        [
            same(&self.backdrop, &other.backdrop),
            cover,
            cover && self.lines == other.lines,
        ]
    }

    fn view(&self, window: &Window) -> [Div; 3] {
        let Size { width, height } = window.viewport_size();
        let unit = height.min(width * 0.6);
        let [left, bottom] = place(self.step);
        let (left, bottom) = (width * left, height * bottom);
        let cover = self.cover.as_ref().map(|cover| {
            let [w, h] = [cover.image.size(0).width, cover.image.size(0).height].map(|side| side.0.max(1) as f32);
            let scale = 0.3 / w.max(h);
            (cover.image.clone(), unit * (w * scale), unit * (h * scale))
        });
        let text = left + cover.as_ref().map_or(px(0.), |(_, width, _)| *width + unit * 0.03);
        let sizes = [0.05, 0.032, 0.026];
        let lines = self.lines.iter().zip(sizes).enumerate().map(|(n, (line, size))| {
            let line = div().text_size(unit * size).child(line.clone());
            if n == 0 {
                line.font_weight(FontWeight::SEMIBOLD).line_clamp(2).text_ellipsis()
            } else {
                line.opacity(0.8).truncate()
            }
        });
        [
            div()
                .absolute()
                .inset_0()
                .bg(rgb(0x101319))
                .children(self.backdrop.as_ref().map(|backdrop| backdrop.fill(ObjectFit::Cover)))
                .children(self.backdrop.as_ref().map(|_| shade())),
            div()
                .absolute()
                .left(left)
                .bottom(bottom)
                .children(cover.map(|(cover, width, height)| img(cover).w(width).h(height).rounded_lg())),
            div()
                .absolute()
                .left(text)
                .right(width * 0.05)
                .bottom(bottom)
                .flex()
                .flex_col()
                .gap(unit * 0.01)
                .text_color(white())
                .children(lines),
        ]
    }
}

struct Photo {
    picture: Picture,
    lines: Vec<String>,
}

impl Photo {
    fn load(loader: &Loader, item: &Item) -> Option<Self> {
        let [width, height] = loader.size.map(Some);
        let options = ImageOptions {
            max_width: width,
            max_height: height,
            format: Some("Jpg".into()),
            ..Default::default()
        };
        let tag = item.image_tags.get("Primary")?;
        let lines = [item.album.clone(), browse::release_date(item, &loader.date_format)];
        Some(Self {
            picture: loader.picture((&item.id, ImageKind::Primary, Some(tag)), options, &[])?,
            lines: lines.into_iter().flatten().filter(|line| !line.is_empty()).collect(),
        })
    }

    fn view(&self, window: &Window) -> Div {
        let Size { width, height } = window.viewport_size();
        let text = div()
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .pt(height * 0.1)
            .px(width * 0.05)
            .pb(height * 0.05)
            .bg(linear_gradient(
                180.,
                linear_color_stop(rgba(0x00000000), 0.),
                linear_color_stop(rgba(0x000000b3), 1.),
            ))
            .text_color(white())
            .text_size(height * 0.025)
            .children(self.lines.iter().map(|line| div().truncate().child(line.clone())));
        div()
            .absolute()
            .inset_0()
            .child(self.picture.fill(ObjectFit::Cover))
            .child(shade())
            .child(self.picture.fill(ObjectFit::Contain))
            .when(!self.lines.is_empty(), |view| view.child(text))
    }
}

struct Logo {
    picture: Picture,
    step: usize,
}

impl Logo {
    fn load(svg: SvgRenderer) -> Option<Self> {
        let logo = include_bytes!("../assets/kasafin.svg").to_vec();
        let logo = Image::from_bytes(ImageFormat::Svg, logo);
        Some(Self {
            picture: Picture {
                id: logo.id,
                image: logo.to_image_data(svg).ok()?,
            },
            step: 0,
        })
    }

    fn next(&self) -> Self {
        Self {
            picture: self.picture.clone(),
            step: self.step + 1,
        }
    }

    /// Left and top distance as shares of the free room.
    fn place(&self) -> [f32; 2] {
        [0.618, 0.755].map(|step| (0.5 + self.step as f32 * step).fract())
    }

    fn view(&self, window: &Window) -> Div {
        let side = window.rem_size() * 9.;
        let room = window.viewport_size();
        let [left, top] = self.place();
        div().absolute().inset_0().bg(black()).child(
            img(self.picture.image.clone())
                .absolute()
                .left((room.width - side) * left)
                .top((room.height - side) * top)
                .size(side),
        )
    }
}

enum Scene {
    Title(Title),
    Song(Song),
    Photo(Photo),
    Logo(Logo),
    Poster(Poster),
    Drawing(Drawing),
}

impl Scene {
    fn load(loader: &Loader, item: &Item) -> Option<Self> {
        let chapter = match item.kind.as_str() {
            "Photo" => return Photo::load(loader, item).map(Self::Photo),
            "AudioBook" => item.album.clone(),
            _ if !item.backdrop_image_tags.is_empty() => return Title::load(loader, item).map(Self::Title),
            _ => None,
        };
        let song = Song::load(loader, item, song_lines(item, chapter), None);
        song.cover.is_some().then_some(Self::Song(Song { item: None, ..song }))
    }

    fn load_poster(loader: &Loader, item: &Item) -> Option<Self> {
        let options = ImageOptions {
            max_height: Some(loader.size[1] / 4),
            format: Some("Jpg".into()),
            ..Default::default()
        };
        let tag = item.image_tags.get("Primary")?;
        let picture = loader.picture((&item.id, ImageKind::Primary, Some(tag)), options, &[])?;
        Some(Self::Poster(Poster::new(picture)))
    }

    fn song(&self) -> Option<&String> {
        match self {
            Self::Song(song) => song.item.as_ref(),
            _ => None,
        }
    }

    fn pictures(&self) -> impl Iterator<Item = &Arc<RenderImage>> {
        let (back, front) = match self {
            Self::Title(title) => (Some(&title.backdrop), &title.logo),
            Self::Song(song) => (song.backdrop.as_ref(), &song.cover),
            Self::Photo(photo) => (Some(&photo.picture), &None),
            Self::Logo(logo) => (Some(&logo.picture), &None),
            Self::Poster(poster) => (Some(&poster.picture), &None),
            Self::Drawing(_) => (None, &None),
        };
        back.into_iter().chain(front).map(|picture| &picture.image)
    }

    /// The parts from back to front. The first one covers the whole window.
    fn view(&self, window: &Window) -> Vec<Div> {
        match self {
            Self::Title(title) => vec![title.view(window)],
            Self::Song(song) => song.view(window).into(),
            Self::Photo(photo) => vec![photo.view(window)],
            Self::Logo(logo) => vec![logo.view(window)],
            Self::Poster(poster) => vec![poster.view(window)],
            Self::Drawing(drawing) => vec![drawing.view(window)],
        }
    }
}

#[derive(PartialEq)]
enum Subject {
    /// Artwork of the library, with what is open.
    Titles(Option<String>),
    Song(String),
}

struct Shown {
    scene: Scene,
    previous: Option<Scene>,
    same: [bool; 3],
    since: Instant,
    count: usize,
}

pub(super) struct Screensaver {
    used: Instant,
    gesture: Gesture,
    shown: Option<Shown>,
    next: Option<Scene>,
    queue: Vec<Item>,
    request: Option<Task<()>>,
    subject: Option<Subject>,
    checked: Option<Instant>,
    code: Code,
    egg: Option<Egg>,
    last_egg: Option<Egg>,
}

impl Screensaver {
    pub(super) fn new() -> Self {
        Self {
            used: Instant::now(),
            gesture: Gesture::default(),
            shown: None,
            next: None,
            queue: Vec::new(),
            request: None,
            subject: None,
            checked: None,
            code: Code::default(),
            egg: None,
            last_egg: None,
        }
    }

    fn show(&mut self, scene: Scene, window: &mut Window) {
        let (last, count) = match self.shown.take() {
            Some(shown) => (Some((shown.scene, shown.previous)), shown.count + 1),
            None => (None, 0),
        };
        let (previous, before) = last.unzip();
        let same = match (&scene, &previous) {
            (Scene::Song(song), Some(Scene::Song(previous))) => song.same(previous),
            (Scene::Drawing(drawing), _) => [drawing.is_cut(); 3],
            _ => [false; 3],
        };
        self.shown = Some(Shown {
            scene,
            previous,
            same,
            since: Instant::now(),
            count,
        });
        self.release(before.flatten(), window);
    }

    /// Frees the pictures that no other scene uses.
    fn release(&self, scene: Option<Scene>, window: &mut Window) {
        let shown = self
            .shown
            .iter()
            .flat_map(|shown| [Some(&shown.scene), shown.previous.as_ref()]);
        let used: Vec<_> = shown
            .chain([self.next.as_ref()])
            .flatten()
            .flat_map(Scene::pictures)
            .collect();
        for picture in scene.iter().flat_map(Scene::pictures) {
            if !used.iter().any(|used| Arc::ptr_eq(used, picture)) {
                let _ = window.drop_image(picture.clone());
            }
        }
    }
}

fn interval(ui: &Ui) -> Duration {
    Duration::from_secs(ui.backdrop_screensaver_interval.max(1))
}

/// Whether the input was held back from the app.
pub(super) fn input(app: &WeakEntity<Desktop>, input: Input, window: &mut Window, cx: &mut App) -> bool {
    let swallow = app.update(cx, |app, cx| {
        let saver = &mut app.screensaver;
        let key = match &input {
            Input::Key(key) => Some(key.clone()),
            _ => None,
        };
        if saver.egg.is_some() && key.as_ref().is_some_and(|key| saver.code.held(key, Instant::now())) {
            return true;
        }
        let swallow = saver.gesture.input(input, saver.shown.is_some(), Instant::now());
        if swallow.is_some() {
            app.close_screensaver(window, cx);
        }
        match (swallow, key) {
            (Some(false), Some(key)) => app.start_egg(&key, window, cx),
            _ => swallow.unwrap_or_default(),
        }
    });
    let swallow = swallow.unwrap_or_default();
    if swallow {
        cx.stop_propagation();
    }
    swallow
}

/// Has to be the first child of the window, so that it sees the mouse before everything else.
pub(super) fn mouse(cx: &Context<Desktop>) -> impl IntoElement {
    fn on<E: MouseEvent>(app: &WeakEntity<Desktop>, window: &mut Window, kind: fn(&E) -> Input) {
        let app = app.clone();
        window.on_mouse_event(move |event: &E, phase, window, cx| {
            if phase.capture() {
                input(&app, kind(event), window, cx);
            }
        });
    }
    let app = cx.weak_entity();
    canvas(
        |_, _, _| (),
        move |_, _, window, _| {
            on::<MouseMoveEvent>(&app, window, |event| Input::Move(event.position));
            on::<MouseDownEvent>(&app, window, |_| Input::Button);
            on::<MouseUpEvent>(&app, window, |_| Input::Button);
            on::<ScrollEvent>(&app, window, |_| Input::Scroll);
            on::<PinchEvent>(&app, window, |_| Input::Scroll);
            on::<TouchDragEvent>(&app, window, |_| Input::Finger);
        },
    )
    .absolute()
}

fn rating_names(known: &[ParentalRating], limit: i64) -> Vec<String> {
    let common = US_RATINGS
        .into_iter()
        .filter(|(name, _)| !known.iter().any(|rating| rating.name == *name));
    known
        .iter()
        .filter(|rating| !ADULT.contains(&rating.name.as_str()))
        .filter_map(|rating| Some((rating.name.as_str(), rating.value?)))
        .chain(common)
        .chain(ADULT.map(|name| (name, 18)))
        .filter(|(_, age)| *age <= limit)
        .map(|(name, _)| name.to_owned())
        .collect()
}

type Types = &'static [&'static str];

const VIDEOS: Types = &["Movie", "Series"];

/// The types of artwork in a library, none if it has nothing to show.
fn library_types(kind: &str) -> Types {
    match kind {
        "movies" => &["Movie"],
        "tvshows" => &["Series"],
        "music" => &["MusicArtist", "MusicAlbum"],
        "books" => &["AudioBook"],
        "homevideos" | "photos" => &["Photo"],
        "" | "mixed" | "unknown" => VIDEOS,
        _ => &[],
    }
}

/// Whether the screensaver can show pictures from a library of this kind.
pub(super) fn has_artwork(kind: &str) -> bool {
    !library_types(kind).is_empty()
}

#[derive(Debug, PartialEq)]
struct Source {
    library: Option<String>,
    types: Types,
}

const EVERYTHING: Source = Source {
    library: None,
    types: VIDEOS,
};

fn source(client: &Client, library: &str, open: Option<&Item>) -> Result<Source> {
    let source = |library: &Item, types| Source {
        library: Some(library.id.clone()),
        types,
    };
    let types = |library: &Item| library_types(library.collection_type.as_deref().unwrap_or_default());
    if library == "all" {
        return Ok(EVERYTHING);
    }
    if !library.is_empty()
        && let Some(view) = client.all_views()?.iter().find(|view| view.id == library)
        && !types(view).is_empty()
    {
        return Ok(source(view, types(view)));
    }
    let Some(open) = open else { return Ok(EVERYTHING) };
    let ancestors = client.ancestors(&open.id).unwrap_or_default();
    let Some(library) = ancestors.iter().find(|item| item.kind == "CollectionFolder") else {
        return Ok(EVERYTHING);
    };
    let types = match (open.kind.as_str(), open.media_type.as_str()) {
        ("Movie", _) => library_types("movies"),
        ("Episode", _) => library_types("tvshows"),
        ("Photo", _) => library_types("photos"),
        ("AudioBook", _) => library_types("books"),
        (_, "Audio") => library_types("music"),
        _ => types(library),
    };
    Ok(if types.is_empty() {
        EVERYTHING
    } else {
        source(library, types)
    })
}

fn titles(client: &Client, ui: &Ui, open: Option<&Item>) -> Result<Vec<Item>> {
    let source = source(client, &ui.screensaver_library, open)?;
    let ratings = client.parental_ratings()?;
    let today = jiff::Zoned::now().date();
    let load = |source: &Source| {
        let titles = source_titles(client, ui, &ratings, source)?.into_iter();
        let has_videos = source.types.iter().any(|kind| VIDEOS.contains(kind));
        Ok(titles.partition(|title| !(has_videos && holidays::is_out_of_season(title, today))))
    };
    let (mut titles, mut waiting): (Vec<_>, Vec<_>) = load(&source)?;
    // In a library about a holiday the few others would come again and again.
    if titles.len() <= waiting.len() && source != EVERYTHING {
        (titles, waiting) = load(&EVERYTHING)?;
    }
    // Without any other title the screensaver would not start.
    Ok(if titles.is_empty() { waiting } else { titles })
}

/// Movies and series with a poster. If "Artwork from" has none of them, they come from all libraries.
fn posters(client: &Client, ui: &Ui, open: Option<&Item>) -> Result<Vec<Item>> {
    let all = Ui {
        screensaver_library: "all".into(),
        ..ui.clone()
    };
    for ui in [ui, &all] {
        let mut titles = titles(client, ui, open)?;
        titles.retain(|title| VIDEOS.contains(&title.kind.as_str()) && title.image_tags.contains_key("Primary"));
        if !titles.is_empty() {
            return Ok(titles);
        }
    }
    Ok(Vec::new())
}

fn source_titles(client: &Client, ui: &Ui, ratings: &[ParentalRating], source: &Source) -> Result<Vec<Item>> {
    let limit = ui.screensaver_agerating_max;
    let (picture, has_ratings) = match source.types[0] {
        "Movie" | "Series" => (Some("Backdrop"), true),
        "AudioBook" => (None, false),
        _ => (Some("Primary"), false),
    };
    let query = |ratings, unrated: bool| ItemsQuery {
        parent_id: source.library.clone(),
        types: source.types.iter().map(|kind| (*kind).to_owned()).collect(),
        sort_by: vec!["Random".into()],
        official_ratings: ratings,
        recursive: true,
        limit: Some(BATCH),
        extra: [
            picture.map(|kind| ("imageTypes", kind)),
            unrated.then_some(("hasOfficialRating", "false")),
        ]
        .into_iter()
        .flatten()
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .collect(),
        ..Default::default()
    };
    // "No limit" is below 0, so it gives no names, and the server filters nothing.
    let mut queries = vec![query(rating_names(ratings, limit), false)];
    if limit >= 0 && !has_ratings {
        queries.push(query(Vec::new(), true));
    }
    let mut titles = Vec::new();
    for query in queries {
        let page = client.items(&query)?;
        let total = page.total_record_count as f64;
        titles.extend(
            page.items
                .into_iter()
                .zip(1..)
                .map(|(item, n)| (f64::from(n) / total, item)),
        );
    }
    titles.sort_by(|(a, _), (b, _)| a.total_cmp(b));
    titles.truncate(BATCH);
    let titles = titles.into_iter().rev().map(|(_, item)| item).collect();
    if source.types == library_types("books") {
        return books(client, titles);
    }
    Ok(titles)
}

/// Books with a cover, each of them once. The cover of a book in several files can be at their folder.
fn books(client: &Client, mut files: Vec<Item>) -> Result<Vec<Item>> {
    let has_cover = |item: &Item| item.image_tags.contains_key("Primary");
    let folders: HashSet<_> = files
        .iter()
        .filter(|file| !has_cover(file))
        .flat_map(|file| file.parent_id.clone())
        .collect();
    let mut covers = HashSet::new();
    if !folders.is_empty() {
        let query = ItemsQuery {
            ids: folders.into_iter().collect(),
            ..Default::default()
        };
        let folders = client.items(&query)?.items.into_iter();
        covers.extend(folders.filter(has_cover).map(|folder| folder.id.clone()));
    }
    let mut seen = HashSet::new();
    files.retain(|file| {
        (has_cover(file) || file.parent_id.as_ref().is_some_and(|id| covers.contains(id)))
            && seen.insert(song_lines(file, file.album.clone()))
    });
    Ok(files)
}

impl Desktop {
    pub(super) fn close_screensaver(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let saver = &mut self.screensaver;
        saver.used = Instant::now();
        saver.request = None;
        saver.subject = None;
        saver.egg = None;
        saver.queue.clear();
        let next = saver.next.take();
        saver.release(next, window);
        if let Some(shown) = saver.shown.take() {
            saver.release(Some(shown.scene), window);
            saver.release(shown.previous, window);
            cx.notify();
        }
    }

    /// Whether this was the last key of the code.
    fn start_egg(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let video = self.video.as_ref().filter(|video| video.track.is_none());
        let is_busy = video.is_some_and(|video| !video.minimized || video.showing_video()) || self.has_slideshow();
        let saver = &mut self.screensaver;
        if self.client.is_none() || is_busy || window.has_focused_input(cx) {
            saver.code = Code::default();
            return false;
        }
        if !saver.code.typed(key, Instant::now()) {
            return false;
        }
        let egg = Egg::choose(saver.last_egg, egg::random());
        saver.egg = Some(egg);
        saver.last_egg = saver.egg;
        if egg != Egg::Poster {
            saver.show(Scene::Drawing(Drawing::new(egg)), window);
            cx.notify();
        }
        true
    }

    fn has_slideshow(&self) -> bool {
        self.photos.as_ref().is_some_and(|photos| photos.slideshow.is_some())
    }

    pub(super) fn screensaver_tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let settings = self.store.get();
        let ui = &settings.ui;
        #[cfg(not(mobile))]
        let hidden = self.hidden.is_some();
        #[cfg(mobile)]
        let hidden = false;
        let player = self.video.as_ref().map(|video| {
            // Between two entries of the queue the player still has the state of the last one.
            let now = video.session.as_ref().and_then(PlaybackSession::now_playing);
            (video, video.player.state(), now)
        });
        let playing = player.as_ref().map(|(video, state, now)| Playing {
            loaded: state.loaded && now.is_some(),
            paused: state.paused,
            audio: video.track.is_some(),
        });
        let wanted = wanted(self.has_slideshow(), playing);
        let egg = self.screensaver.egg;
        let is_off = ui.screensaver == store::Screensaver::None && egg.is_none();
        #[cfg(mobile)]
        {
            let stays_on = is_tv() && ui.keep_tv_on && self.client.is_some() && !is_off;
            if self.awake.is_some() != stays_on {
                self.awake = stays_on.then(|| player::stay_awake(true));
            }
        }
        if self.client.is_none() || hidden || is_off || wanted == Wanted::Nothing {
            return self.close_screensaver(window, cx);
        }
        if let Some(Shown {
            scene: Scene::Drawing(drawing),
            ..
        }) = &self.screensaver.shown
        {
            if drawing.is_over() {
                self.close_screensaver(window, cx);
            }
            return;
        }
        if wanted == Wanted::NoChange {
            return;
        }
        let saver = &mut self.screensaver;
        if !window.is_visible() {
            if saver.shown.is_none() {
                saver.used = Instant::now();
            }
            return;
        }
        if egg.is_none() && saver.used.elapsed() < Duration::from_secs(ui.screensaver_time) {
            return;
        }
        let song = player
            .as_ref()
            .filter(|_| wanted == Wanted::Song && ui.screensaver == store::Screensaver::Backdrops && egg.is_none())
            .and_then(|(video, state, _)| {
                let item = video.track.as_ref()?;
                let chapters = (item.kind == "AudioBook").then(|| video.chapters());
                let mut started = chapters
                    .into_iter()
                    .flatten()
                    .filter(|(start, _)| *start <= state.position);
                let chapter = started.next_back().map(|(_, name)| name);
                Some((item, song_lines(item, chapter)))
            });
        let id = song.as_ref().map(|(item, _)| &item.id);
        let playing = player.as_ref().and_then(|(.., now)| Some(&now.as_ref()?.item));
        let photo = self.photos.as_ref().map(photos::Photos::current);
        let book = self.reader.as_ref().map(|reader| &reader.item);
        let open = photo.or(book).or(playing);
        let subject = match id {
            Some(id) => Subject::Song(id.clone()),
            None => Subject::Titles(open.map(|item| item.id.clone())),
        };
        if saver.subject.as_ref() != Some(&subject) {
            saver.subject = Some(subject);
            saver.request = None;
            saver.queue.clear();
            let next = saver.next.take();
            saver.release(next, window);
        }
        if let Some(shown) = &mut saver.shown
            && shown.since.elapsed() > FADE * 2
        {
            let previous = shown.previous.take();
            saver.release(previous, window);
        }
        let next = match &saver.shown {
            Some(shown) if shown.since.elapsed() < FADE => return,
            Some(shown) if shown.scene.song() != id => saver.next.take(),
            Some(shown) => match (&shown.scene, &song) {
                (Scene::Song(shown), Some((_, lines))) => shown.next(lines.clone()).map(Scene::Song),
                (Scene::Poster(shown), _) if shown.is_over(window) => match saver.next.take() {
                    Some(Scene::Poster(next)) => Some(Scene::Poster(next.follow(shown, window))),
                    next => next,
                },
                (Scene::Poster(_), _) => None,
                _ if shown.since.elapsed() >= interval(ui) => saver.next.take(),
                _ => None,
            },
            None if saver.checked != Some(saver.used) => {
                saver.checked = Some(saver.used);
                return self.sync_home(None, cx);
            }
            None if self.home_sync.is_some() => return,
            None => saver.next.take(),
        };
        if let Some(next) = next {
            saver.show(next, window);
            cx.notify();
        }
        let is_current = id.is_some() && saver.shown.as_ref().and_then(|shown| shown.scene.song()) == id;
        if !is_current && saver.next.is_none() && saver.request.is_none() {
            let open = open.cloned();
            let song = song.map(|(item, lines)| (item.clone(), lines));
            self.load_scene(song, open, window, cx);
        }
    }

    fn load_scene(
        &mut self,
        song: Option<(Item, Vec<String>)>,
        open: Option<Item>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(client) = self.client.clone() else { return };
        let size = window.viewport_size();
        let settings = self.store.get();
        let loader = Loader {
            client,
            dir: self.cache_dir.clone(),
            svg: cx.svg_renderer(),
            size: [size.width, size.height].map(|side| (f32::from(side) * window.scale_factor()).round() as u32),
            date_format: settings.ui.date_format.clone(),
        };
        let saver = &mut self.screensaver;
        let shown = saver.shown.as_ref().map(|shown| &shown.scene);
        let is_egg = saver.egg.is_some();
        if settings.ui.screensaver == store::Screensaver::Logo && !is_egg {
            let logo = match shown {
                Some(Scene::Logo(logo)) => Some(logo.next()),
                _ => Logo::load(loader.svg),
            };
            saver.next = logo.map(Scene::Logo);
            return;
        }
        let first = shown.is_none_or(|scene| scene.song().is_some());
        let shown = match shown {
            Some(Scene::Song(song)) if first => Some(song.clone()),
            _ => None,
        };
        let mut queue = std::mem::take(&mut saver.queue);
        let wait = interval(&settings.ui);
        let task = cx.background_spawn(async move {
            if let Some((item, lines)) = song {
                return (Some(Scene::Song(Song::load(&loader, &item, lines, shown))), queue);
            }
            if queue.is_empty() {
                let list = if is_egg { posters } else { titles };
                queue = list(&loader.client, &settings.ui, open.as_ref()).unwrap_or_default();
            }
            let load = if is_egg { Scene::load_poster } else { Scene::load };
            let mut tries = std::iter::from_fn(|| queue.pop()).take(3);
            let mut scene = tries.find_map(|item| load(&loader, &item));
            if is_egg && scene.is_none() {
                let logo = Logo::load(loader.svg);
                scene = logo.map(|logo| Scene::Poster(Poster::new(logo.picture)));
            }
            (scene, queue)
        });
        let request = cx.spawn_in(window, async move |this, cx| {
            let (scene, queue) = task.await;
            if scene.is_none() && !first {
                cx.background_executor().timer(wait).await;
            }
            let _ = this.update_in(cx, |app, window, cx| {
                if scene.is_none() && first {
                    return app.close_screensaver(window, cx);
                }
                let saver = &mut app.screensaver;
                saver.request = None;
                if scene.is_some() {
                    saver.queue = queue;
                }
                saver.next = scene;
            });
        });
        self.screensaver.request = Some(request);
    }

    pub(super) fn screensaver_view(&self, window: &Window) -> Option<Deferred> {
        fn fade(part: Div, id: (&'static str, usize), from: f32, to: f32) -> AnyElement {
            let fade = move |part: Div, progress| part.opacity(from + (to - from) * progress);
            part.with_animation(id, Animation::new(FADE), fade).into_any_element()
        }
        let shown = self.screensaver.shown.as_ref()?;
        let mut parts = shown.scene.view(window).into_iter();
        let previous = shown.previous.as_ref().map(|scene| scene.view(window));
        let mut previous = previous.into_iter().flatten();
        let mut view = div().absolute().inset_0().occlude();
        for (n, same) in shown.same.into_iter().enumerate() {
            let id = shown.count * shown.same.len() + n;
            let old = previous.next().filter(|_| !same);
            view = view
                .children(old.map(|part| match n {
                    0 => part.into_any_element(),
                    _ => fade(part, ("screensaver-old", id), 1., 0.),
                }))
                .children(parts.next().map(|part| match same {
                    true => part.into_any_element(),
                    false => fade(part, ("screensaver", id), 0., 1.),
                }));
        }
        // Tooltips are drawn over everything else, but only the last one of a frame.
        let no_tooltip = canvas(
            |_, window, cx| {
                window.set_tooltip(AnyTooltip {
                    view: cx.new(|_| EmptyView).into(),
                    mouse_position: Point::default(),
                    check_visible_and_update: std::rc::Rc::new(|_, _, _| true),
                });
            },
            |_, _, _, _| {},
        );
        Some(deferred(view.child(no_tooltip.absolute())).with_priority(usize::MAX))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Arc, Duration, Gesture, HashMap, ImageKind, ImageOptions, Input, Instant, Item, Loader, Logo, ParentalRating,
        Playing, STEP_TIME, Scene, Song, SvgRenderer, Ui, Wanted, books, cache, library_types, place, point, posters,
        px, rating_names, song_lines, store, titles, wanted,
    };
    use crate::browse::{Profile, ProfileEdit, missing, tests::serve};
    use serde_json::{Value, json};

    fn ui(screensaver_agerating_max: i64) -> Ui {
        Ui {
            screensaver_agerating_max,
            ..Default::default()
        }
    }

    fn item(value: Value) -> Item {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn only_a_playing_video_and_a_slideshow_keep_it_away() {
        let state = |loaded, paused, audio| Some(Playing { loaded, paused, audio });
        // The same with an open photo, as long as its slideshow does not run.
        let playing = |loaded, paused, audio| wanted(false, state(loaded, paused, audio));
        assert_eq!(wanted(false, None), Wanted::Titles);
        assert_eq!(playing(true, false, false), Wanted::Nothing);
        assert_eq!(playing(true, true, false), Wanted::Titles);
        assert_eq!(playing(true, false, true), Wanted::Song);
        assert_eq!(playing(true, true, true), Wanted::Titles);
        for audio in [false, true] {
            assert_eq!(playing(false, false, audio), Wanted::NoChange);
            assert_eq!(playing(false, true, audio), Wanted::Titles);
        }
        for playing in [
            None,
            state(true, false, true),
            state(true, true, true),
            state(false, false, true),
        ] {
            assert_eq!(wanted(true, playing), Wanted::Nothing);
        }
    }

    #[test]
    fn a_song_and_a_book_are_named() {
        let lines = |value, chapter: Option<&str>| song_lines(&item(value), chapter.map(Into::into)).join(" | ");
        let song = json!({
            "Name": "Tunnel", "Type": "Audio", "Album": "Night Drive", "ProductionYear": 2019,
            "Artists": ["One", "Two"], "AlbumArtist": "Band", "AlbumArtists": [{"Name": "Band"}]
        });
        assert_eq!(lines(song, Some("Chapter 1")), "Tunnel | One, Two | Night Drive (2019)");
        let song = json!({"Name": "Reel", "Type": "Audio", "AlbumArtist": "Band", "ProductionYear": 2008});
        assert_eq!(lines(song, None), "Reel | Band | 2008");
        assert_eq!(
            lines(json!({"Name": "Take 1", "Type": "Audio", "Album": ""}), None),
            "Take 1"
        );
        let song = json!({"Name": "Band", "Type": "Audio", "Artists": ["Band"], "Album": "Band"});
        assert_eq!(lines(song, None), "Band | Band | Band");

        let mut book = json!({
            "Name": "Long Night", "Type": "AudioBook", "Album": "Long Night", "ProductionYear": 2021,
            "Artists": ["Reader"], "AlbumArtists": [{"Name": "Writer"}]
        });
        assert_eq!(lines(book.clone(), Some("Dusk")), "Dusk | Long Night | Writer");
        assert_eq!(lines(book.clone(), None), "Long Night | Writer");
        book["Name"] = "Part 2".into();
        assert_eq!(lines(book.clone(), None), "Part 2 | Long Night | Writer");
        book["People"] = json!([{"Name": "Reader", "Type": "Composer"}, {"Name": "Author", "Type": "Author"}]);
        book["Album"] = Value::Null;
        assert_eq!(lines(book, Some("Dusk")), "Dusk | Part 2 | Author");
        let book = json!({"Name": "Part 1", "Type": "AudioBook", "Album": "Tales", "Artists": ["Writer"]});
        assert_eq!(lines(book, None), "Part 1 | Tales | Writer");
    }

    #[test]
    fn the_place_moves_in_small_steps() {
        let mut places = Vec::new();
        for step in 0..24 {
            let ([left, bottom], next) = (place(step), place(step + 1));
            assert!((0.05..0.351).contains(&left) && (0.05..0.251).contains(&bottom));
            for (a, b) in [left, bottom].into_iter().zip(next) {
                assert!((0.049..0.051).contains(&(a - b).abs()));
            }
            places.push([left, bottom].map(|share| (share * 1000.).round() as i32));
        }
        assert_eq!(place(24), place(0));
        places.sort();
        places.dedup();
        assert!(places.len() >= 12, "{places:?}");
    }

    #[test]
    fn pictures_stay_while_they_are_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let loader = Loader {
            client: serve(|_, _| ("404 Not Found", String::new())),
            dir: Arc::new(dir.path().to_owned()),
            svg: SvgRenderer::new(Arc::new(())),
            size: [1000, 500],
            date_format: "%Y-%m-%d".into(),
        };
        let store = |id: &str, kind, tag: Option<&str>, color| {
            let cover = ImageOptions {
                max_width: Some(150),
                max_height: Some(150),
                format: Some("Jpg".into()),
                ..Default::default()
            };
            let photo = ImageOptions {
                max_width: Some(1000),
                max_height: Some(500),
                format: Some("Jpg".into()),
                ..Default::default()
            };
            for (options, size) in [(cover, 1), (loader.backdrop(), 2), (photo, 3)] {
                let options = ImageOptions {
                    tag: tag.map(Into::into),
                    ..options
                };
                let url = loader.client.image_url(id, kind, &options).unwrap();
                let mut bytes = std::io::Cursor::new(Vec::new());
                let picture = ::image::RgbaImage::from_pixel(size, 1, ::image::Rgba([color, 0, 0, 255]));
                picture.write_to(&mut bytes, ::image::ImageFormat::Png).unwrap();
                cache::write(&cache::artwork_path(dir.path(), &url), bytes.get_ref()).unwrap();
            }
        };
        store("one", ImageKind::Primary, Some("a"), 1);
        store("two", ImageKind::Primary, Some("b"), 1);
        store("album", ImageKind::Primary, Some("c"), 3);
        store("band", ImageKind::Backdrop, Some("d"), 4);
        store("folder", ImageKind::Primary, None, 5);
        let load = |value, shown: Option<&Song>| Song::load(&loader, &item(value), vec!["x".into()], shown.cloned());
        let one = load(
            json!({"Id": "one", "Type": "Audio", "ImageTags": {"Primary": "a"}}),
            None,
        );
        let back = |song: &Song| song.backdrop.as_ref().unwrap().image.size(0).width.0;
        assert_eq!((back(&one), one.cover.as_ref().unwrap().image.size(0).width.0), (2, 1));

        let mut shown = one.clone();
        shown.step = 7;
        let album = json!({"AlbumId": "album", "AlbumPrimaryImageTag": "c"});
        let mut two = json!({"Id": "two", "Type": "Audio", "ImageTags": {"Primary": "b"}});
        two.as_object_mut().unwrap().extend(album.as_object().unwrap().clone());
        let two = load(two, Some(&shown));
        assert_eq!((two.step, two.same(&shown)), (7, [true; 3]));
        let image = |song: &Song| song.cover.as_ref().unwrap().image.clone();
        assert!(Arc::ptr_eq(&image(&two), &image(&one)));

        let three = json!({
            "Id": "three", "Type": "Audio", "AlbumId": "album", "AlbumPrimaryImageTag": "c",
            "ParentBackdropItemId": "band", "ParentBackdropImageTags": ["d"]
        });
        let three = load(three, Some(&two));
        assert_eq!(three.same(&two), [false; 3]);
        let cover_only = json!({"Id": "four", "Type": "Audio", "AlbumId": "album", "AlbumPrimaryImageTag": "c"});
        assert_eq!(load(cover_only, Some(&three)).same(&three), [false, true, true]);

        let part = json!({"Id": "part", "Type": "AudioBook", "ParentId": "folder"});
        let part = load(part, None);
        assert!(part.cover.is_some() && back(&part) == 2);
        let bare = load(
            json!({"Id": "bare", "Type": "Audio", "ParentId": "folder"}),
            Some(&part),
        );
        assert!(bare.cover.is_none() && bare.backdrop.is_none());

        let scene = |value| Scene::load(&loader, &item(value));
        let album = json!({"Id": "one", "Type": "MusicAlbum", "Name": "Album", "ImageTags": {"Primary": "a"}});
        let book = json!({"Id": "p", "Type": "AudioBook", "Name": "Part 1", "Album": "Book", "ParentId": "folder"});
        for (value, line) in [(album, "Album"), (book, "Book")] {
            let Some(Scene::Song(song)) = scene(value) else {
                panic!("no cover")
            };
            assert_eq!((song.item, song.lines), (None, vec![line.to_owned()]));
        }
        assert!(scene(json!({"Id": "bare", "Type": "MusicArtist", "Name": "Artist"})).is_none());
        let photo = json!({
            "Id": "two", "Type": "Photo", "Name": "IMG_1", "Album": "Trip", "PremiereDate": "2020-05-17T10:00:00Z",
            "ImageTags": {"Primary": "b"}
        });
        let Some(Scene::Photo(photo)) = scene(photo) else {
            panic!("no photo")
        };
        assert_eq!(
            (photo.picture.image.size(0).width.0, photo.lines.join(" ")),
            (3, "Trip 2020-05-17".into())
        );
    }

    #[test]
    fn a_long_song_moves_and_a_chapter_only_changes_the_text() {
        let mut song = Song {
            item: Some("book".into()),
            lines: vec!["Dusk".into()],
            backdrop: None,
            cover: None,
            step: 3,
            moved: Instant::now(),
        };
        assert!(song.next(song.lines.clone()).is_none());
        let next = song.next(vec!["Dawn".into()]).unwrap();
        assert_eq!((next.step, next.same(&song)), (3, [true, true, false]));
        song.moved -= STEP_TIME;
        let next = song.next(song.lines.clone()).unwrap();
        assert_eq!((next.step, next.same(&song)), (4, [true, false, false]));
        assert!(next.next(song.lines.clone()).is_none());
    }

    #[test]
    fn the_logo_goes_to_another_place_each_time() {
        let mut logo = Logo::load(SvgRenderer::new(Arc::new(()))).unwrap();
        let size = logo.picture.image.size(0);
        assert!(size.width == size.height && size.width.0 > 200);
        for _ in 0..200 {
            let next = logo.next();
            assert!(Arc::ptr_eq(&next.picture.image, &logo.picture.image));
            let ([x, y], [left, top]) = (logo.place(), next.place());
            assert!([left, top].iter().all(|share| (0.0..1.0).contains(share)));
            assert!((x - left).abs() > 0.3 && (y - top).abs() > 0.2);
            logo = next;
        }
        let logo = Scene::Logo(logo);
        assert_eq!((logo.song(), logo.pictures().count()), (None, 1));
    }

    #[test]
    fn ratings_up_to_the_limit_are_named() {
        let names = |known: &[(&str, Option<i64>)], limit| {
            let known = known.iter().map(|(name, value)| ParentalRating {
                name: (*name).into(),
                value: *value,
            });
            rating_names(&known.collect::<Vec<_>>(), limit).join(" ")
        };
        let us = [
            ("Unrated", None),
            ("N/A", None),
            ("G", Some(0)),
            ("TV-PG-V", Some(10)),
            ("R", Some(17)),
            ("NC-17", Some(17)),
            ("TV-MA", Some(17)),
            ("TV-MA-LSV", Some(17)),
            ("TV-AO", Some(18)),
            ("21", Some(21)),
            ("XXX", Some(1000)),
            ("Banned", Some(1001)),
        ];
        let mut expected = String::new();
        for (limit, more) in [
            (0, "G TV-G TV-Y"),
            (7, "TV-Y7"),
            (10, "TV-PG-V PG TV-PG"),
            (13, "PG-13"),
            (14, "TV-14"),
            (17, "R TV-MA TV-MA-LSV"),
            (18, "TV-AO NC-17 X Unrated Not Rated NR UR"),
        ] {
            let sorted = |names: &str| {
                let mut names: Vec<_> = names.split("Not Rated").flat_map(str::split_whitespace).collect();
                names.sort_unstable();
                names.join(" ")
            };
            expected = format!("{expected} {more}");
            let names = names(&us, limit);
            assert_eq!(sorted(&names), sorted(&expected), "{limit}");
            assert_eq!(names.contains("Not Rated"), limit == 18);
        }
        let other = [
            ("FSK-6", Some(6)),
            ("FSK-12", Some(12)),
            ("PG", Some(15)),
            ("NR", Some(0)),
        ];
        assert_eq!(names(&other, 10), "FSK-6 G TV-G TV-Y TV-Y7 TV-PG");
        assert_eq!(names(&other, 13), "FSK-6 FSK-12 G TV-G TV-Y TV-Y7 TV-PG PG-13");
    }

    #[test]
    fn titles_are_asked_for_by_name() {
        let (tx, requests) = flume::unbounded();
        let client = serve(move |request, _| {
            let url = url::Url::parse(&format!("http://server{}", request.split(' ').nth(1).unwrap())).unwrap();
            let query: HashMap<String, String> = url.query_pairs().into_owned().collect();
            let body = if url.path() == "/Localization/ParentalRatings" {
                r#"[{"Name":"PG","Value":10,"RatingScore":{"score":10}},{"Name":"NC-17","Value":17},{"Name":"Unrated"}]"#
            } else {
                r#"{"TotalRecordCount":4,"Items":[{"Id":"a"},{"Id":"b"}]}"#
            };
            tx.send(query).unwrap();
            ("200 OK", body.into())
        });
        let load = |limit| {
            let mut titles = titles(&client, &ui(limit), None).unwrap();
            let order: Vec<_> = std::iter::from_fn(|| titles.pop())
                .map(|item| item.id.clone())
                .collect();
            assert_eq!(order.concat(), "ab");
            let mut queries = requests.drain().skip(1);
            let query = queries.next().unwrap();
            assert!(queries.next().is_none());
            assert_eq!(query["includeItemTypes"], "Movie,Series");
            assert_eq!((&*query["imageTypes"], &*query["sortBy"]), ("Backdrop", "Random"));
            for name in [
                "parentId",
                "maxOfficialRating",
                "hasParentalRating",
                "hasOfficialRating",
            ] {
                assert!(!query.contains_key(name));
            }
            query.get("officialRatings").cloned().unwrap_or_default()
        };
        assert_eq!(load(0), "G|TV-G|TV-Y");
        assert_eq!(load(10), "PG|G|TV-G|TV-Y|TV-Y7|TV-PG");
        let all = "PG|G|TV-G|TV-Y|TV-Y7|TV-PG|PG-13|TV-14|R|TV-MA";
        assert_eq!(load(17), all);
        assert_eq!(load(18), format!("{all}|NC-17|X|Unrated|Not Rated|NR|UR"));
        assert_eq!(load(-1), "");
        let broken = serve(|_, _| ("500 Internal Server Error", String::new()));
        assert!(titles(&broken, &ui(10), None).is_err());
    }

    #[test]
    fn a_title_about_a_holiday_waits_for_it() {
        let client = serve(|request, _| {
            let body = match request.contains("parentId=christmas") {
                _ if request.contains("/Localization/") => "[]",
                _ if request.contains("/UserViews") => r#"{"Items":[{"Id":"christmas","CollectionType":"movies"}]}"#,
                true => r#"{"TotalRecordCount":1,"Items":[{"Id":"c","Name":"Christmas","Type":"Movie"}]}"#,
                false => {
                    r#"{"TotalRecordCount":3,"Items":[{"Id":"a","Name":"Harbor Street"},{"Id":"b","Name":"Home",
                    "Overview":"A family on Independence Day."},{"Id":"c","Name":"Christmas"}]}"#
                }
            };
            ("200 OK", body.into())
        });
        let ids = |library: &str| {
            let ui = Ui {
                screensaver_library: library.into(),
                ..ui(10)
            };
            let titles = titles(&client, &ui, None).unwrap();
            titles.iter().map(|title| title.id.clone()).collect::<Vec<_>>()
        };
        // No day of the year is close to both.
        let all = ids("all");
        assert!(all.contains(&"a".into()) && all.len() < 3, "{all:?}");
        // If all titles of a library have to wait, they come from the others.
        assert_eq!(ids("christmas").contains(&"a".into()), !all.contains(&"c".into()));
    }

    #[test]
    fn holidays_come_early_if_there_is_nothing_else() {
        let today = jiff::Zoned::now().date();
        let movie = |name: &&str| json!({"Id": "a", "Name": name, "Type": "Movie"});
        let is_far = |movie: &Value| super::holidays::is_out_of_season(&item(movie.clone()), today);
        let movie = ["Christmas", "Independence Day"]
            .iter()
            .map(movie)
            .find(is_far)
            .unwrap();
        let client = serve(move |request, _| {
            let items = json!({"TotalRecordCount": 1, "Items": [movie]});
            let is_list = request.contains("/Localization/");
            ("200 OK", if is_list { "[]".into() } else { items.to_string() })
        });
        assert_eq!(titles(&client, &ui(10), None).unwrap().len(), 1);
    }

    #[test]
    fn artwork_comes_from_the_library_that_is_open_or_chosen() {
        let (tx, requests) = flume::unbounded();
        let client = serve(move |request, _| {
            let url = url::Url::parse(&format!("http://server{}", request.split(' ').nth(1).unwrap())).unwrap();
            let libraries = [
                ("films", "movies"),
                ("series", "tvshows"),
                ("songs", "music"),
                ("books", "books"),
                ("photos", "homevideos"),
                ("clips", "musicvideos"),
                ("mixed", ""),
            ];
            let libraries = libraries.map(|(id, kind)| {
                let kind = Some(kind).filter(|kind| !kind.is_empty());
                json!({"Id": id, "Type": "CollectionFolder", "CollectionType": kind})
            });
            let body = match url.path().split('/').collect::<Vec<_>>()[1..] {
                ["Localization", _] => json!([{"Name": "PG", "Value": 10}, {"Name": "R", "Value": 17}]),
                ["UserViews"] => json!({ "Items": libraries }),
                ["Items", id, "Ancestors"] => {
                    let library = libraries.iter().find(|library| library["Id"] == *id);
                    json!([{"Id": "folder", "Type": "Folder"}, library.unwrap_or(&json!({"Type": "UserRootFolder"}))])
                }
                _ => {
                    let query: HashMap<String, String> = url.query_pairs().into_owned().collect();
                    let value = |name: &str| query.get(name).cloned().unwrap_or_default();
                    let asked = ["parentId", "includeItemTypes", "imageTypes", "officialRatings"].map(value);
                    tx.send(asked).unwrap();
                    let items = match value("parentId").as_str() {
                        "series" => json!([]),
                        id => json!([{"Id": id, "Type": "Movie", "ImageTags": {"Primary": "a"}}]),
                    };
                    json!({"TotalRecordCount": 1, "Items": items})
                }
            };
            ("200 OK", body.to_string())
        });
        let asked = |library: &str, open: Option<Value>| {
            let ui = Ui {
                screensaver_library: library.into(),
                ..ui(10)
            };
            titles(&client, &ui, open.map(item).as_ref()).unwrap();
            let asked = requests.drain().map(|[library, types, pictures, ratings]| {
                assert!(ratings.is_empty() || ratings.starts_with("PG|") && !ratings.contains("|R|"));
                format!(
                    "{library} {types} {pictures}{}",
                    if ratings.is_empty() { " unrated" } else { "" }
                )
            });
            asked.collect::<Vec<_>>().join(", ")
        };
        let open =
            |library: &str, kind: &str, media: &str| Some(json!({"Id": library, "Type": kind, "MediaType": media}));
        let everything = " Movie,Series Backdrop";
        let songs = "songs MusicArtist,MusicAlbum Primary, songs MusicArtist,MusicAlbum Primary unrated";
        let photos = "photos Photo Primary, photos Photo Primary unrated";
        for (library, open, expected) in [
            ("", None, everything),
            ("", open("films", "Movie", "Video"), "films Movie Backdrop"),
            ("", open("mixed", "Movie", "Video"), "mixed Movie Backdrop"),
            ("", open("songs", "Audio", "Audio"), songs),
            (
                "",
                open("books", "AudioBook", "Audio"),
                "books AudioBook , books AudioBook  unrated",
            ),
            (
                "",
                open("books", "Book", "Book"),
                "books AudioBook , books AudioBook  unrated",
            ),
            ("", open("photos", "Photo", "Photo"), photos),
            ("", open("mixed", "Video", "Video"), "mixed Movie,Series Backdrop"),
            ("", open("clips", "MusicVideo", "Video"), everything),
            ("", open("gone", "Movie", "Video"), everything),
            ("all", open("photos", "Photo", "Photo"), everything),
            ("all", None, everything),
            ("photos", None, photos),
            ("photos", open("films", "Movie", "Video"), photos),
            ("films", open("photos", "Photo", "Photo"), "films Movie Backdrop"),
            ("mixed", None, "mixed Movie,Series Backdrop"),
            ("removed", None, everything),
            ("removed", open("films", "Movie", "Video"), "films Movie Backdrop"),
            ("clips", None, everything),
            (
                "",
                open("series", "Episode", "Video"),
                "series Series Backdrop,  Movie,Series Backdrop",
            ),
        ] {
            let case = format!("{library:?} with {open:?}");
            assert_eq!(asked(library, open), expected, "{case}");
        }
        let no_limit = Ui {
            screensaver_library: "photos".into(),
            ..ui(-1)
        };
        titles(&client, &no_limit, None).unwrap();
        let asked: Vec<_> = requests.drain().map(|query| query.join(" ")).collect();
        assert_eq!(asked, ["photos Photo Primary "]);
        let listed = [
            "movies",
            "tvshows",
            "music",
            "books",
            "homevideos",
            "",
            "playlists",
            "livetv",
            "boxsets",
        ];
        let listed = listed.map(|kind| !library_types(kind).is_empty());
        assert_eq!(listed, [true, true, true, true, true, true, false, false, false]);
    }

    #[test]
    fn posters_are_asked_for_like_titles() {
        let (tx, requests) = flume::unbounded();
        let client = serve(move |request, _| {
            let url = url::Url::parse(&format!("http://server{}", request.split(' ').nth(1).unwrap())).unwrap();
            let body = match url.path() {
                "/Localization/ParentalRatings" => json!([{"Name": "PG", "Value": 10}, {"Name": "R", "Value": 17}]),
                "/UserViews" => json!({"Items": [
                    {"Id": "films", "CollectionType": "movies"}, {"Id": "songs", "CollectionType": "music"}
                ]}),
                _ => {
                    let query: HashMap<String, String> = url.query_pairs().into_owned().collect();
                    let kind = if query.get("parentId").is_some_and(|id| id == "songs") {
                        "MusicAlbum"
                    } else {
                        "Movie"
                    };
                    tx.send(query).unwrap();
                    json!({"TotalRecordCount": 2, "Items": [
                        {"Id": "a", "Type": kind, "ImageTags": {"Primary": "x"}}, {"Id": "b", "Type": kind}
                    ]})
                }
            };
            ("200 OK", body.to_string())
        });
        for limit in [-1, 10, 18] {
            for library in ["", "all", "films", "songs"] {
                let ui = |library: &str| Ui {
                    screensaver_library: library.into(),
                    ..ui(limit)
                };
                titles(&client, &ui(library), None).unwrap();
                if library == "songs" {
                    titles(&client, &ui("all"), None).unwrap();
                }
                let expected: Vec<_> = requests.drain().collect();
                assert_eq!(expected[0].contains_key("officialRatings"), limit >= 0);
                let posters = posters(&client, &ui(library), None).unwrap();
                assert_eq!(requests.drain().collect::<Vec<_>>(), expected, "{library}");
                let ids: Vec<_> = posters.iter().map(|item| (&*item.kind, &*item.id)).collect();
                assert_eq!(ids, [("Movie", "a")]);
            }
        }
    }

    #[test]
    fn a_book_in_several_files_comes_up_once() {
        let client = serve(|request, _| {
            assert!(request.contains("ids=") && request.contains("with") && request.contains("without"));
            let folders = json!([
                {"Id": "with", "Type": "Folder", "ImageTags": {"Primary": "a"}},
                {"Id": "without", "Type": "Folder"}
            ]);
            ("200 OK", json!({ "Items": folders }).to_string())
        });
        let file = |id: &str, album: &str, folder: &str, tags: Value| {
            item(json!({
                "Id": id, "Name": id, "Type": "AudioBook", "Album": album, "ParentId": folder, "ImageTags": tags
            }))
        };
        let own = json!({"Primary": "b"});
        let files = vec![
            file("1", "Tales", "with", json!({})),
            file("2", "Tales", "with", json!({})),
            file("3", "Bare", "without", json!({})),
            file("4", "Night", "without", own.clone()),
        ];
        let ids = |files: Vec<Item>| files.iter().map(|file| file.id.clone()).collect::<String>();
        assert_eq!(ids(books(&client, files).unwrap()), "14");
        let quiet = serve(|_, _| unreachable!());
        assert_eq!(ids(books(&quiet, vec![file("5", "Night", "x", own)]).unwrap()), "5");
    }

    #[test]
    fn its_settings_follow_the_user() {
        let (tx, posted) = flume::unbounded();
        let mut stored = json!({"CustomPrefs": {"later": "x"}});
        let client = serve(move |request, body| {
            if !request.contains("/DisplayPreferences/usersettings?userId=viewer&client=Jellyfin") {
                return ("200 OK", "{}".into());
            }
            if request.starts_with("POST") {
                stored = serde_json::from_str(body).unwrap();
                tx.send(stored["CustomPrefs"].clone()).unwrap();
            }
            ("200 OK", stored.to_string())
        });
        let load = |local: &mut store::Settings| {
            let mut home = Profile {
                settings: local.shared(),
                ..Default::default()
            };
            home.update(Profile::load(&client).unwrap());
            home.apply(None, local);
            home
        };
        // As the first version of the screensaver saved it.
        let saved = json!({"ui": {
            "screensaver": "None", "screensaver_time": 180, "backdrop_screensaver_interval": 5
        }});
        let mut local: store::Settings = serde_json::from_value(saved.clone()).unwrap();
        let home = load(&mut local);
        assert_eq!(local.ui.screensaver, store::Screensaver::None);
        assert_eq!(
            (local.ui.screensaver_time, local.ui.screensaver_agerating_max),
            (180, 10)
        );
        assert!(home.unsent(&local).is_none());
        let stored = |values: &Value, name: &str| values[name].as_str().map(str::to_owned);
        ProfileEdit::Missing(local.shared()).save(&client).unwrap();
        let uploaded = posted.try_recv().unwrap();
        let expected = json!({
            "later": "x", "screensaver": "None", "screensaver_time": "180", "backdrop_screensaver_interval": "5"
        });
        assert_eq!(uploaded, expected);
        assert!(missing(|_| None, &store::Settings::default().shared()).is_empty());

        for library in ["all", "0123", ""] {
            let home = load(&mut local);
            local.ui.screensaver = store::Screensaver::Logo;
            local.ui.screensaver_time = 60;
            local.ui.backdrop_screensaver_interval = 10;
            local.ui.screensaver_agerating_max = -1;
            local.ui.screensaver_library = library.into();
            home.unsent(&local).unwrap().save(&client).unwrap();
            let posted = posted.try_recv().unwrap();
            for (name, value) in [
                ("screensaver", "Logo"),
                ("screensaver_time", "60"),
                ("backdrop_screensaver_interval", "10"),
                ("screensaver_agerating_max", "-1"),
                ("screensaver_library", library),
                ("later", "x"),
            ] {
                assert_eq!(stored(&posted, name).as_deref(), Some(value), "{name}");
            }
            let mut other = store::Settings::default();
            load(&mut other);
            assert_eq!(other.ui, local.ui);
        }
    }

    #[test]
    fn the_input_that_closes_it_does_not_reach_the_app() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let key = |key: &str| Input::Key(key.into());
        let mouse = |x| Input::Move(point(px(x), px(0.)));
        let mut gesture = Gesture::default();
        assert_eq!(gesture.input(mouse(1.), false, at(10)), Some(false));
        assert_eq!(gesture.input(mouse(1.), true, at(5000)), None);

        assert_eq!(gesture.input(mouse(2.), true, at(6000)), Some(true));
        assert_eq!(gesture.input(Input::Button, false, at(6400)), Some(true));
        assert_eq!(gesture.input(Input::Button, false, at(6600)), Some(false));

        assert_eq!(gesture.input(key("enter"), true, at(9000)), Some(true));
        for ms in [9700, 9740, 9780] {
            assert_eq!(gesture.input(key("enter"), false, at(ms)), Some(true));
        }
        assert_eq!(gesture.input(key("enter"), false, at(10_100)), Some(false));
        assert_eq!(gesture.input(key("enter"), false, at(10_200)), Some(false));

        // A finger in the player is somebody who is there. On the screensaver its tap closes it, and not the finger.
        assert_eq!(gesture.input(Input::Finger, false, at(20_000)), Some(false));
        assert_eq!(gesture.input(Input::Finger, true, at(30_000)), None);
        assert_eq!(gesture.input(Input::Button, true, at(30_050)), Some(true));
        assert_eq!(gesture.input(Input::Finger, false, at(30_060)), Some(false));
        assert_eq!(gesture.input(Input::Button, false, at(30_070)), Some(true));
    }
}
