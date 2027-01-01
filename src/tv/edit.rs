//! The pages that change a title with a remote: identify, images, subtitles and lyrics. The requests are the ones of
//! the desktop, from `manage.rs`, `images.rs`, `subtitles.rs` and `lyrics.rs`. A search starts by itself, and the
//! buttons at the top change it.
use super::{
    card::{Cards, Plain, Seat, Shape},
    dialogs::{Track, joined},
    home::slide,
    library::{OPEN_TAB, RING, Step, TAB, step},
    list::Line,
    *,
};
use crate::{
    images::{self, KINDS, image_path},
    lyrics,
    manage::{has_year, identify_query},
    subtitles,
};
use serde_json::Value;

/// The pictures of the providers in the size of their cards, by address. They have posters with 2000 x 3000 pixels, and
/// each of them would take 24 MB. `None` stands for one that could not be read.
#[derive(Default)]
pub(super) struct Small {
    pictures: HashMap<String, Option<Arc<RenderImage>>>,
    /// Makes one of them at a time, because it needs all of the large one for that.
    task: Option<Task<()>>,
}

fn shrunk(bytes: &[u8], width: u32) -> Option<Arc<RenderImage>> {
    let picture = ::image::load_from_memory(bytes).ok()?;
    let picture = if picture.width() > width {
        picture.thumbnail(width, u32::MAX)
    } else {
        picture
    };
    let mut picture = picture.into_rgba8();
    for pixel in picture.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new([::image::Frame::new(picture)])))
}

/// What a list at the side of these pages is about.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Ask {
    /// The name, the year or the number of a provider that the search is for.
    Field(usize),
    Language,
    Provider,
    /// Whether the selected result is the title.
    Result,
    /// What can be done with one of several backdrops.
    Backdrop,
    /// Whether the selected image, subtitles or lyrics should go.
    Delete,
}

/// A button above the lists.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Press {
    Field(usize),
    /// One of `KINDS`.
    Kind(usize),
    Language,
    Provider,
    Again,
}

/// What a button says, and whether it is the open one or one that is used.
struct Label {
    press: Press,
    icon: Option<IconName>,
    name: String,
    is_on: bool,
}

/// Where the entries of a list are from.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Source {
    Providers,
    Server,
}

/// The places of the lists on a page: the title of the first one, from there to its entries, the same for the second
/// one, and from the end of a list to the title of the next.
struct Places {
    start: f32,
    first: f32,
    second: f32,
    between: f32,
}

const RESULTS: Places = Places {
    start: 246.,
    first: 64.,
    second: 64.,
    between: 0.,
};
const IMAGES: Places = Places {
    start: 236.,
    first: 60.,
    second: 64.,
    between: 108.,
};
const LINES: Places = Places {
    start: 236.,
    first: 54.,
    second: 54.,
    between: 34.,
};
/// The buttons at the top, and where the page below them ends when it has moved.
const BUTTONS: f32 = 134.;
const CLIP: f32 = 214.;
/// The height of a line, how wide it is and how far its text is from its sides.
const HEIGHT: f32 = 104.;
const WIDTH: f32 = 1700.;
const INSET: f32 = 32.;
/// From the last entry to the end of the screen.
const BELOW: f32 = 40.;
/// From the pictures of the results to the text about the selected one.
const ABOUT: f32 = 114.;
/// A name with more letters is cut in a button.
const LONG: usize = 44;

/// Where a list is, from the top of the page: its title, its first entry and the height of all of them.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Block {
    title: f32,
    top: f32,
    height: f32,
}

fn blocks(places: &Places, heights: &[f32]) -> Vec<Block> {
    let mut title = places.start;
    let block = |(n, height): (usize, &f32)| {
        let top = title + if n == 0 { places.first } else { places.second };
        let block = Block {
            title,
            top,
            height: *height,
        };
        title = top + height + places.between;
        block
    };
    heights.iter().enumerate().map(block).collect()
}

/// How far the page moves up so that the selected entry is on the screen.
fn shift(end: f32, bottom: f32) -> f32 {
    (end + BELOW - bottom).max(0.)
}

/// The lines of a list that are on the screen, for a page that has moved.
fn shown(block: Block, len: usize, shift: f32, bottom: f32) -> Range<usize> {
    let line = |y: f32| ((y + shift - block.top) / HEIGHT).max(0.);
    let first = line(CLIP) as usize;
    first.min(len)..(line(bottom).ceil() as usize).min(len)
}

/// The shape of an image of this kind, for a title of that kind.
pub(crate) fn shape(kind: ImageKind, title: &str) -> Shape {
    match kind {
        ImageKind::Primary => match title {
            "Audio" | "MusicAlbum" | "MusicArtist" | "Playlist" | "Genre" | "MusicGenre" | "PhotoAlbum" => {
                Shape::Square
            }
            "Episode" | "Video" | "Studio" => Shape::Wide,
            _ => Shape::Poster,
        },
        ImageKind::Box | ImageKind::BoxRear => Shape::Poster,
        ImageKind::Disc => Shape::Square,
        _ => Shape::Wide,
    }
}

/// The name of a kind of images, for a title of that kind.
pub(crate) fn kind_name(kind: usize, title: &str) -> &'static str {
    match (KINDS[kind].0, title) {
        (ImageKind::Primary, "Movie" | "Series" | "Season" | "BoxSet" | "Trailer" | "MusicVideo") => t!("Poster"),
        (ImageKind::Primary, "Audio" | "MusicAlbum" | "Book" | "AudioBook") => t!("Cover", context = "image"),
        (_, _) => t(KINDS[kind].1),
    }
}

/// The kinds of images that the title has or that a provider can have for it, and the one that is open. Nothing can be
/// done with the others.
pub(crate) fn kinds(images: &[Value], providers: &[Value], open: usize) -> Vec<usize> {
    let is_there = |name: &str| {
        let supports = |provider: &Value| {
            let kinds = provider["SupportedImages"].as_array();
            kinds.is_some_and(|kinds| kinds.iter().any(|kind| kind == name))
        };
        images.iter().any(|image| image["ImageType"] == name) || providers.iter().any(supports)
    };
    let kinds = KINDS.iter().enumerate();
    let kinds = kinds.filter(|(n, (kind, _))| *n == 0 || *n == open || is_there(&format!("{kind:?}")));
    kinds.map(|(n, _)| n).collect()
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

/// What is in a field of the search. The server has the year as a number.
pub(crate) fn typed(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        _ => String::new(),
    }
}

/// "2000 x 3000"
pub(crate) fn size_of(image: &Value) -> String {
    match (image["Width"].as_u64(), image["Height"].as_u64()) {
        (Some(width), Some(height)) if width > 0 && height > 0 => {
            t!("%{width} x %{height}", width = width, height = height)
        }
        _ => t!("Unknown size").into(),
    }
}

/// A line with subtitles or lyrics.
#[derive(Debug, Default, Hash, PartialEq)]
pub(crate) struct Entry {
    pub(crate) name: String,
    pub(crate) about: String,
    pub(crate) value: String,
}

pub(crate) fn found_subtitles(found: &Value) -> Entry {
    let format = text(found, "Format").to_uppercase();
    // Nearly all of them have this format.
    let format = Some(format).filter(|format| format != "SRT");
    let marks = [
        ("IsHashMatch", t!("fits this file")),
        ("Forced", t!("forced")),
        ("HearingImpaired", t!("for the hearing impaired")),
        ("AiTranslated", t!("translated by AI")),
        ("MachineTranslated", t!("translated by a machine")),
    ];
    let marks = marks.into_iter().filter(|(key, _)| found[key] == true);
    let about = [text(found, "ProviderName").to_owned()].into_iter().chain(format);
    let count = found["DownloadCount"].as_u64().map(|count| {
        let text = plural!("%{count} download", "%{count} downloads", count = count);
        text.replace(&count.to_string(), &grouped(count as usize))
    });
    let name = text(found, "Name");
    Entry {
        name: if name.is_empty() { t!("Unknown") } else { name }.into(),
        about: joined(about.chain(marks.map(|(_, mark)| mark.to_owned()))),
        value: count.unwrap_or_default(),
    }
}

/// Subtitles of a title of this kind. Only the ones in a file of their own can be deleted.
pub(crate) fn own_subtitles(stream: &Value, title: &str, can_delete: bool) -> Entry {
    let track = Track(stream);
    let codec = text(stream, "Codec").to_uppercase();
    let file = file_of(stream);
    let format = file
        .and_then(|file| file.rsplit_once('.'))
        .map(|(_, end)| end.to_uppercase());
    let place = match (title, file) {
        ("Movie", None) => t!("in the film"),
        ("Movie", Some(_)) => t!("a file next to the film"),
        ("Episode", None) => t!("in the episode"),
        ("Episode", Some(_)) => t!("a file next to the episode"),
        (_, None) => t!("in the video"),
        (_, Some(_)) => t!("a file next to the video"),
    };
    let marks = [
        ("IsDefault", t!("standard")),
        ("IsForced", t!("forced")),
        ("IsHearingImpaired", t!("for the hearing impaired")),
    ];
    let marks = marks.into_iter().filter(|(key, _)| stream[key] == true);
    let about = [format.unwrap_or_else(|| codec.clone())].into_iter();
    let about = about
        .chain(marks.map(|(_, mark)| mark.to_owned()))
        .chain([place.to_owned()]);
    let whole = track.title();
    let name = whole.split(", ").filter(|part| !part.eq_ignore_ascii_case(&codec));
    let name = joined(name.map(str::to_owned));
    let has_delete = can_delete && file.is_some();
    Entry {
        name: if name.is_empty() { t!("Unknown").into() } else { name },
        about: joined(about),
        value: if has_delete { t!("Delete").into() } else { String::new() },
    }
}

/// The file with only these subtitles.
pub(crate) fn file_of(stream: &Value) -> Option<&str> {
    stream["Path"].as_str().filter(|_| stream["IsExternal"] == true)
}

/// The last part of a path, of a server with Windows too.
pub(crate) fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

pub(crate) fn found_lyrics(found: &Value) -> Entry {
    let lines = list(&found["Lyrics"]["Lyrics"]);
    let (words, provider) = (lyrics::preview(lines), text(found, "ProviderName"));
    let synced = if lyrics::are_synced(lines) {
        t!("synced with the song")
    } else {
        t!("not synced with the song")
    };
    Entry {
        name: if words.is_empty() { t!("Unknown").into() } else { words },
        about: joined([provider.to_owned(), synced.to_owned()]),
        value: String::new(),
    }
}

fn own_lyrics(own: &Value) -> Entry {
    let lines = list(&own["Lyrics"]);
    let about = if own["OldInUse"] == true {
        t!("The old lyrics are still in use. Delete them to use the new ones.")
    } else if lyrics::are_synced(lines) {
        t!("Synced")
    } else {
        t!("Not synced")
    };
    Entry {
        name: lyrics::preview(lines),
        about: about.into(),
        value: t!("Delete").into(),
    }
}

/// Whether an entry of the answer can be used. The desktop leaves the others out too.
fn is_usable(page: &Page, found: &Value) -> bool {
    match page {
        Page::Identify(_) => true,
        Page::Images(_) => images::preview(found).is_some(),
        _ => !text(found, "Id").is_empty(),
    }
}

impl Desktop {
    pub(crate) fn tv_edit_id(&self) -> String {
        match &self.page {
            Page::Identify(id) | Page::Images(id) | Page::Subtitles(id) | Page::Lyrics(id) => id.clone(),
            _ => String::new(),
        }
    }

    /// The kind of the title that is changed.
    pub(crate) fn tv_edit_kind(&self) -> &str {
        text(&self.content.server_data["Item"], "Type")
    }

    /// The kind of the images on the page, as a place in `KINDS`.
    pub(crate) fn tv_image_kind(&self) -> usize {
        let kind = self.content.admin_edits.get("Type").and_then(Value::as_str);
        let kind = KINDS
            .iter()
            .position(|(own, _)| Some(format!("{own:?}").as_str()) == kind);
        kind.unwrap_or(0)
    }

    /// The providers with images of the kind that is open.
    pub(crate) fn tv_image_providers(&self) -> Vec<&str> {
        let kind = format!("{:?}", KINDS[self.tv_image_kind()].0);
        let providers = list(&self.content.server_data["Providers"]).iter();
        let providers = providers.filter(|provider| list(&provider["SupportedImages"]).iter().any(|own| *own == kind));
        providers.filter_map(|provider| provider["Name"].as_str()).collect()
    }

    pub(crate) fn tv_found(&self) -> &[Value] {
        let data = &self.content.server_data;
        match self.page {
            Page::Images(_) => list(&data["RemoteImages"]["Images"]),
            _ => list(&data["Found"]),
        }
    }

    /// What the title has of it already.
    pub(crate) fn tv_owned(&self) -> Vec<&Value> {
        let data = &self.content.server_data;
        match self.page {
            Page::Images(_) => {
                let kind = format!("{:?}", KINDS[self.tv_image_kind()].0);
                let images = list(&data["Images"]).iter();
                images.filter(|image| image["ImageType"] == kind.as_str()).collect()
            }
            Page::Subtitles(_) => {
                let streams = list(&data["Item"]["MediaStreams"]).iter();
                streams.filter(|stream| stream["Type"] == "Subtitle").collect()
            }
            Page::Lyrics(_) if !list(&data["Lyrics"]["Lyrics"]).is_empty() => vec![&data["Lyrics"]],
            _ => Vec::new(),
        }
    }

    /// The lists of the page, with the number of their entries.
    fn tv_edit_lists(&self) -> Vec<(Source, usize)> {
        let found = (Source::Providers, self.tv_found().len());
        let own = (Source::Server, self.tv_owned().len());
        match self.page {
            Page::Identify(_) => vec![found],
            Page::Images(_) if self.tv_image_providers().is_empty() => vec![own],
            Page::Images(_) => vec![own, found],
            _ => vec![found, own],
        }
    }

    /// The selected entry: its list and its place there.
    fn tv_entry(&self) -> Option<(Source, usize)> {
        let (row, lists) = (self.tv.place.row, self.tv_edit_lists());
        let (source, len) = *lists.get(row)?;
        let (at, _) = self.tv.place.cards.get(row).copied().unwrap_or_default();
        (len > 0).then(|| (source, at.min(len - 1)))
    }

    /// The fields of the search for another title: the names for `identify_query` and for the user.
    pub(crate) fn tv_edit_fields(&self) -> Vec<(String, String)> {
        let mut fields = vec![("Name".to_owned(), t!("Name").to_owned())];
        if has_year(self.tv_edit_kind()) {
            fields.push(("Year".into(), t!("Year").into()));
        }
        let ids = list(&self.content.server_data["Ids"]).iter();
        fields.extend(ids.map(|id| {
            // "TheMovieDb" has numbers for films and for collections.
            let other = Some(text(id, "Type")).filter(|kind| *kind != self.tv_edit_kind());
            let name = format!("{} {}", text(id, "Name"), other.unwrap_or_default());
            (format!("id-{}", text(id, "Key")), name.trim().to_owned())
        }));
        fields
    }

    fn tv_edit_presses(&self) -> Vec<Press> {
        let data = &self.content.server_data;
        match self.page {
            _ if data.is_null() => Vec::new(),
            Page::Identify(_) => (0..self.tv_edit_fields().len()).map(Press::Field).collect(),
            Page::Images(_) => {
                let kinds = kinds(list(&data["Images"]), list(&data["Providers"]), self.tv_image_kind());
                let providers = self.tv_image_providers().len();
                let language = (providers > 0).then_some(Press::Language);
                let provider = (providers > 1).then_some(Press::Provider);
                let kinds = kinds.into_iter().map(Press::Kind);
                kinds.chain(language).chain(provider).collect()
            }
            Page::Subtitles(_) => vec![Press::Language, Press::Again],
            _ => vec![Press::Again],
        }
    }

    fn tv_edit_label(&self, press: Press) -> Label {
        let edits = &self.content.admin_edits;
        let (icon, name, is_on) = match press {
            Press::Field(n) => {
                let fields = self.tv_edit_fields();
                let (key, name) = &fields[n];
                let value = typed(edits.get(key));
                let icon = match key.as_str() {
                    "Name" => Some(IconName::Search),
                    "Year" => Some(IconName::Calendar),
                    _ => None,
                };
                let text = match (icon.is_some(), value.is_empty()) {
                    (_, true) => name.clone(),
                    (true, _) => value.clone(),
                    (false, _) => format!("{name} {value}"),
                };
                let mut letters = text.chars();
                let mut short: String = letters.by_ref().take(LONG).collect();
                if letters.next().is_some() {
                    short.push('\u{2026}');
                }
                (icon, short, icon.is_none() && !value.is_empty())
            }
            Press::Kind(kind) => {
                let name = kind_name(kind, self.tv_edit_kind());
                (None, name.into(), kind == self.tv_image_kind())
            }
            Press::Language if matches!(self.page, Page::Images(_)) => {
                let is_all = edits.get("AllLanguages") == Some(&Value::Bool(true));
                let name = if is_all { t!("All languages") } else { t!("My language") };
                (Some(IconName::Languages), name.into(), is_all)
            }
            Press::Language => {
                let code = typed(edits.get("Language"));
                let mut languages = subtitles::languages(&self.content.server_data["Cultures"]);
                let name = languages.find(|(own, _)| *own == code).map(|(_, name)| name.to_owned());
                (Some(IconName::Languages), name.unwrap_or(code), false)
            }
            Press::Provider => {
                let name = typed(edits.get("Provider"));
                let is_one = !name.is_empty();
                let name = if is_one { name } else { t!("All providers").into() };
                (Some(IconName::Funnel), name, is_one)
            }
            Press::Again => (Some(IconName::Search), t!("Search again").into(), false),
        };
        Label {
            press,
            icon,
            name,
            is_on,
        }
    }

    /// Selects the first button of a page that was not open before.
    pub(super) fn tv_start_edit(&mut self) {
        if self.content.server_data.is_null() {
            self.tv.place = Place {
                spot: Spot::Chips,
                ..Default::default()
            };
        }
        // The page before can have moved them.
        self.tv.chips.scroll_to_item(self.tv.place.chip.unwrap_or(0));
    }

    /// Keeps what was found when the page comes back. The rest of the answer is newer.
    pub(super) fn tv_take_edit(&mut self, mut content: Content) -> Content {
        let old = std::mem::take(&mut self.content);
        if old.server_data.is_null() {
            return content;
        }
        for key in ["Found", "RemoteImages"] {
            // One that was still on its way starts again.
            if let Some(found) = old.server_data.get(key).filter(|found| !found.is_null()) {
                content.server_data[key] = found.clone();
            }
        }
        content.admin_edits = old.admin_edits;
        content
    }

    /// Starts the first search of a page.
    pub(crate) fn tv_search_first(&mut self, cx: &mut Context<Self>) {
        let has_searched = ["Found", "RemoteImages"]
            .iter()
            .any(|key| self.content.server_data.get(key).is_some());
        // On a phone the other pages show first what the title has.
        let is_there =
            self.tv_form() == Some(Form::Edit) || (phone::is_phone() && matches!(self.page, Page::Identify(_)));
        if is_there && !self.content.server_data.is_null() && !has_searched {
            self.tv_search_edit(cx);
        }
    }

    /// Asks the providers for what the buttons say.
    pub(crate) fn tv_search_edit(&mut self, cx: &mut Context<Self>) {
        let edits = &self.content.admin_edits;
        match self.page.clone() {
            Page::Identify(id) => {
                let field = |(key, _)| {
                    let value = typed(edits.get(&key)).into();
                    (key, value)
                };
                let query = identify_query(self.tv_edit_fields().into_iter().map(field));
                let kind = self.tv_edit_kind().to_owned();
                self.tv_ask_providers("Found", cx, move |client| {
                    client.identify(&id, &kind, query).map(Value::from)
                });
            }
            Page::Images(id) => {
                self.content.admin_edits.insert("Start".into(), 0.into());
                if self.tv_image_providers().is_empty() {
                    self.content.server_data["RemoteImages"] = Value::Null;
                    return;
                }
                let query = self.images_query(0);
                self.tv_ask_providers("RemoteImages", cx, move |client| {
                    client.request("GET", &format!("Items/{id}/RemoteImages"), &query, None)
                });
            }
            Page::Subtitles(id) => {
                let language = typed(edits.get("Language"));
                self.tv_ask_providers("Found", cx, move |client| {
                    subtitles::find_subtitles(client, &id, &language)
                });
            }
            Page::Lyrics(id) => {
                self.tv_ask_providers("Found", cx, move |client| lyrics::find_lyrics(client, &id));
            }
            _ => {}
        }
    }

    /// Runs a search. Another one, or another page, ends it. Saving goes on meanwhile.
    fn tv_ask_providers(
        &mut self,
        key: &'static str,
        cx: &mut Context<Self>,
        run: impl FnOnce(&Client) -> jfc_core::api::Result<Value> + Send + 'static,
    ) {
        self.stop_loading();
        self.next = None;
        self.content.server_data[key] = Value::Null;
        self.tv.place.has_moved = false;
        let Some(client) = self.loader() else { return };
        let task = cx.background_spawn(async move { run(&client) });
        self.tv.part = Some(cx.spawn(async move |this, cx| {
            let answer = task.await;
            let _ = this.update(cx, |app, cx| {
                app.tv.part = None;
                match answer {
                    Ok(found) => app.tv_take_found(key, found),
                    Err(e) => app.notice = e.to_string(),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn tv_take_found(&mut self, key: &'static str, mut found: Value) {
        let entries = if key == "Found" {
            Some(&mut found)
        } else {
            found.get_mut("Images")
        };
        if let Some(entries) = entries.and_then(Value::as_array_mut) {
            entries.retain(|entry| is_usable(&self.page, entry));
        }
        self.content.server_data[key] = found;
        let row = self
            .tv_edit_lists()
            .iter()
            .position(|(source, _)| *source == Source::Providers);
        let row = row.unwrap_or(0);
        let place = &mut self.tv.place;
        place.cards.resize(2, (0, 0));
        place.cards[row] = (0, 0);
        // Who has asked for something wants to see it. The kinds of images are there to look through.
        let is_waiting = place.spot == Spot::Chips && !place.has_moved && !matches!(self.page, Page::Images(_));
        if is_waiting && !self.tv_found().is_empty() {
            (self.tv.place.spot, self.tv.place.row) = (Spot::Cards, row);
            self.tv_note_move();
        }
    }

    /// Where the next part of the images starts, once the selection comes close to it.
    pub(super) fn tv_next_images(&self) -> Option<usize> {
        let (at, _) = self.tv.place.cards.get(1).copied().unwrap_or_default();
        let screen = 2 * self.tv_edit_fitting();
        self.next_images().filter(|_| at + screen >= self.tv_found().len())
    }

    /// Adds the next part of the images.
    pub(crate) fn tv_join_images(&mut self, mut part: Content, start: usize) {
        self.content.admin_edits.insert("Start".into(), start.into());
        let part = part.server_data["Images"].as_array_mut().map(std::mem::take);
        let part = part.unwrap_or_default().into_iter();
        let part: Vec<_> = part.filter(|image| is_usable(&self.page, image)).collect();
        if let Some(images) = self.content.server_data["RemoteImages"]["Images"].as_array_mut() {
            images.extend(part);
        }
    }

    /// The cards of this page.
    fn tv_edit_cards(&self) -> Cards {
        let kind = match self.page {
            Page::Images(_) => KINDS[self.tv_image_kind()].0,
            _ => ImageKind::Primary,
        };
        Cards::of(shape(kind, self.tv_edit_kind()))
    }

    /// How many cards are complete on the screen.
    fn tv_edit_fitting(&self) -> usize {
        let cards = self.tv_edit_cards();
        let width = self.tv.screen.0 - RIGHT + cards.gap;
        ((width / (cards.width + cards.gap)) as usize).max(1)
    }

    fn tv_has_lines(&self) -> bool {
        matches!(self.page, Page::Subtitles(_) | Page::Lyrics(_))
    }

    /// Leaves a list that has lost its last entry.
    fn tv_fit_edit(&mut self) {
        let lists = self.tv_edit_lists();
        let len = |row: usize| lists.get(row).map_or(0, |(_, len)| *len);
        let place = &mut self.tv.place;
        place.cards.resize(2, (0, 0));
        for (row, card) in place.cards.iter_mut().enumerate() {
            card.0 = card.0.min(len(row).saturating_sub(1));
            card.1 = card.1.min(card.0);
        }
        if place.spot != Spot::Cards {
            return;
        }
        if len(place.row) == 0 {
            match (0..lists.len()).find(|row| len(*row) > 0) {
                Some(row) => place.row = row,
                None => place.spot = Spot::Chips,
            }
            self.tv.moved_at = Some(Instant::now());
        }
    }

    pub(super) fn tv_edit_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.tv.is_late(key) {
            return;
        }
        let repeats = self.tv.repeats(key);
        self.tv.place.has_moved = true;
        self.tv_fit_edit();
        let presses = self.tv_edit_presses();
        let lists = self.tv_edit_lists();
        let has_lines = self.tv_has_lines();
        let len = |row: usize| lists[row].1;
        if self.tv.place.spot == Spot::Chips {
            let at = self.tv.place.chip.unwrap_or(0).min(presses.len().saturating_sub(1));
            match key {
                "left" if at == 0 => self.tv_open_menu(),
                "left" => self.tv_select_chip(at - 1),
                "right" if at + 1 < presses.len() => self.tv_select_chip(at + 1),
                "up" => self.tv_leave(false, window, cx),
                "down" => {
                    if let Some(row) = (0..lists.len()).find(|row| len(*row) > 0) {
                        (self.tv.place.spot, self.tv.place.row) = (Spot::Cards, row);
                        if has_lines {
                            self.tv.place.cards[row].0 = 0;
                        }
                    }
                }
                "enter" => {
                    if let Some(press) = presses.get(at) {
                        self.tv_press_edit(*press, window, cx);
                    }
                }
                _ => {}
            }
            return;
        }
        let row = self.tv.place.row;
        let (at, first) = self.tv.place.cards[row];
        let direction = if has_lines {
            match step(key, at, 1, len(row), repeats) {
                Step::To(at) => {
                    self.tv.place.cards[row].0 = at;
                    return;
                }
                _ if key == "right" => return,
                _ => key,
            }
        } else {
            key
        };
        match direction {
            "left" if at == 0 || has_lines => self.tv_open_menu(),
            "left" | "right" => {
                self.tv.place.cards[row] = slide((at, first), key, len(row), self.tv_edit_fitting());
                // The next part of the images is asked for again after an error.
                self.forget_part(false);
            }
            "up" => match (0..row).rev().find(|row| len(*row) > 0) {
                Some(above) => {
                    self.tv.place.row = above;
                    if has_lines {
                        self.tv.place.cards[above].0 = len(above) - 1;
                    }
                }
                // A key that is held stops at the first entry.
                None if repeats == 0 => self.tv.place.spot = Spot::Chips,
                None => {}
            },
            "down" => {
                if let Some(below) = (row + 1..lists.len()).find(|row| len(*row) > 0) {
                    self.tv.place.row = below;
                    if has_lines {
                        self.tv.place.cards[below].0 = 0;
                    }
                }
            }
            "enter" => self.tv_press_entry(cx),
            _ => {}
        }
    }

    fn tv_press_edit(&mut self, press: Press, window: &mut Window, cx: &mut Context<Self>) {
        match press {
            Press::Field(n) => self.tv_ask_field(n, window, cx),
            Press::Kind(kind) => {
                let edits = &mut self.content.admin_edits;
                edits.insert("Type".into(), format!("{:?}", KINDS[kind].0).into());
                edits.remove("Provider");
                self.tv.place.cards.clear();
                self.tv_search_edit(cx);
                // The kind that was open can be gone now, and then the buttons after it move.
                let presses = self.tv_edit_presses();
                if let Some(at) = presses.iter().position(|press| *press == Press::Kind(kind)) {
                    self.tv_select_chip(at);
                }
            }
            Press::Language => self.tv_open_list(Kind::Page(Ask::Language), cx),
            Press::Provider => self.tv_open_list(Kind::Page(Ask::Provider), cx),
            Press::Again => self.tv_search_edit(cx),
        }
    }

    /// A click of a mouse on an entry.
    pub(super) fn tv_click_edit(&mut self, row: usize, at: usize, cx: &mut Context<Self>) {
        self.tv.place.spot = Spot::Cards;
        self.tv.place.row = row;
        self.tv.place.cards.resize(2, (0, 0));
        self.tv.place.cards[row].0 = at;
        self.tv_press_entry(cx);
    }

    /// Takes what a provider has, or asks what to do with what is on the server.
    fn tv_press_entry(&mut self, cx: &mut Context<Self>) {
        let Some((source, at)) = self.tv_entry() else { return };
        if self.loading && !matches!(self.page, Page::Identify(_)) {
            // A question would be about another entry as soon as the new list is here.
            self.notice = t!("The server is still busy. Try again in a moment.").into();
            return;
        }
        if source == Source::Server {
            let is_one = self.tv_owned().len() < 2;
            let ask = match self.page {
                Page::Images(_) if KINDS[self.tv_image_kind()].0 == ImageKind::Backdrop && !is_one => Ask::Backdrop,
                Page::Subtitles(_) if file_of(self.tv_owned()[at]).is_none() => {
                    self.notice = t!("These subtitles are a part of the video. They cannot be deleted.").into();
                    return;
                }
                Page::Subtitles(_) if !self.policy.is_administrator => {
                    self.notice = t!("Only an administrator can delete subtitles.").into();
                    return;
                }
                _ => Ask::Delete,
            };
            return self.tv_open_list(Kind::Page(ask), cx);
        }
        if matches!(self.page, Page::Identify(_)) {
            return self.tv_open_list(Kind::Page(Ask::Result), cx);
        }
        self.tv_take_entry(at, cx);
    }

    /// The server gets an image, subtitles or lyrics that a provider has.
    pub(crate) fn tv_take_entry(&mut self, at: usize, cx: &mut Context<Self>) {
        let id = self.tv_edit_id();
        let Some(found) = self.tv_found().get(at) else { return };
        let own = |key: &str| text(found, key).to_owned();
        let (kind, url, found) = (own("Type"), own("Url"), own("Id"));
        let (starts, ends) = match self.page {
            Page::Images(_) => {
                self.take_image(&id, kind, url, cx);
                (t!("The server gets the image."), t!("The image is in use now."))
            }
            Page::Subtitles(_) => {
                self.take_subtitles(&id, &found, cx);
                (
                    t!("The server gets the subtitles."),
                    t!("The server has the subtitles now."),
                )
            }
            _ => {
                self.take_lyrics(&id, &found, cx);
                (t!("The server gets the lyrics."), t!("The server has the lyrics now."))
            }
        };
        self.tell(starts);
        self.tv_say_when_saved(ends);
        self.tv_note_move();
    }

    /// What to say when the server has saved the next change.
    pub(crate) fn tv_say_when_saved(&mut self, text: &'static str) {
        self.tv.saved = Some((text, None));
    }

    /// The small copy of a picture of a provider, once it is made.
    pub(crate) fn tv_small_picture(&self, url: &str) -> Option<Arc<RenderImage>> {
        self.tv.small.pictures.get(url).cloned().flatten()
    }

    /// Says that the server has done what the user wanted, and selects the entry at its new place.
    pub(crate) fn tv_saved(&mut self) {
        if let Some((text, at)) = self.tv.saved.take() {
            self.tell(text);
            if let (Some(at), Some(card)) = (at, self.tv.place.cards.first_mut()) {
                card.0 = at;
            }
        }
    }

    /// Asks for another name, year or number. The keyboard opens at once.
    fn tv_ask_field(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        let fields = self.tv_edit_fields();
        let value = typed(self.content.admin_edits.get(&fields[n].0));
        let field = cx.new(|cx| InputState::new(window, cx).default_value(value));
        self.tv.name = Some(field.clone());
        self.tv_open_list(Kind::Page(Ask::Field(n)), cx);
        self.tv_type(&field, window, cx);
    }

    /// Searches for what is in the field.
    pub(super) fn tv_take_field(&mut self, n: usize, window: &mut Window, cx: &mut Context<Self>) {
        let (fields, field) = (self.tv_edit_fields(), self.tv.name.take());
        self.focus.focus(window, cx);
        self.tv.list = None;
        if let (Some((key, _)), Some(field)) = (fields.get(n), field) {
            let value = field.read(cx).value().trim().to_owned();
            self.content.admin_edits.insert(key.clone(), value.into());
            self.tv_search_edit(cx);
        }
    }

    pub(super) fn tv_ask_title(&self, ask: Ask) -> String {
        let number = self.tv_entry().map_or(0, |(_, at)| at + 1);
        match (ask, &self.page) {
            (Ask::Field(_), _) => t!("Identify").into(),
            (Ask::Language, _) => t!("Language").into(),
            (Ask::Provider, _) => t!("Provider").into(),
            (Ask::Result, _) => t!("Is it this one?").into(),
            (Ask::Backdrop, _) => {
                let count = self.tv_owned().len();
                t!("Backdrop %{number} of %{count}", number = number, count = count)
            }
            (Ask::Delete, Page::Images(_)) => t!("Delete this image?").into(),
            (Ask::Delete, Page::Subtitles(_)) => t!("Delete these subtitles?").into(),
            (Ask::Delete, _) => t!("Delete these lyrics?").into(),
        }
    }

    /// What stands above the lines of a list: a name in bold letters, and a text.
    pub(super) fn tv_ask_text(&self, ask: Ask) -> (String, String) {
        let Some((source, at)) = self.tv_entry().filter(|_| !matches!(ask, Ask::Field(_))) else {
            let fields = self.tv_edit_fields();
            let label = |n: usize| match fields.get(n) {
                Some((key, name)) if key.starts_with("id-") => t!("%{provider} ID", provider = name),
                field => field.map(|(_, name)| name.clone()).unwrap_or_default(),
            };
            let label = if let Ask::Field(n) = ask {
                label(n)
            } else {
                String::new()
            };
            return (String::new(), label);
        };
        match (ask, &self.page) {
            (Ask::Result, _) => {
                let result = &self.tv_found()[at];
                let text = match self.tv_edit_kind() {
                    "Movie" => t!("The server takes the texts of this one for the film."),
                    "Series" => t!("The server takes the texts of this one for the show."),
                    _ => t!("The server takes the texts of this one for the title."),
                };
                (self::text(result, "Name").to_owned(), text.into())
            }
            (Ask::Delete, Page::Subtitles(_)) if source == Source::Server => {
                let stream = self.tv_owned()[at];
                let file = file_name(file_of(stream).unwrap_or_default());
                let name = own_subtitles(stream, self.tv_edit_kind(), true).name;
                (name, t!("The server deletes the file %{name}.", name = file))
            }
            (Ask::Delete, Page::Lyrics(_)) => {
                let lines = list(&self.content.server_data["Lyrics"]["Lyrics"]).iter();
                let words: Vec<_> = lines.map(|line| self::text(line, "Text")).collect();
                (String::new(), words.join("\n"))
            }
            _ => Default::default(),
        }
    }

    /// What follows the name there: the year of the selected result.
    pub(super) fn tv_ask_year(&self, ask: Ask) -> Option<String> {
        let (_, at) = self.tv_entry().filter(|_| ask == Ask::Result)?;
        let year = self.tv_found()[at]["ProductionYear"].as_i64()?;
        Some(format!(", {year}"))
    }

    pub(super) fn tv_ask_lines(&self, ask: Ask) -> Vec<Line> {
        let edits = &self.content.admin_edits;
        let close = |app: &mut Self, _: &mut Window, _: &mut Context<Self>| app.tv.list = None;
        // Asks the providers again with another value for one of the buttons.
        let choice = |name: &str, is_set: bool, key: &'static str, value: Value| {
            Line::choice(name, is_set, move |app, _, cx| {
                app.content.admin_edits.insert(key.into(), value.clone());
                app.tv_search_edit(cx);
            })
        };
        match ask {
            Ask::Field(n) => {
                let field = Line::new(t!("Name"), |app, window, cx| {
                    if let Some(field) = app.tv.name.clone() {
                        app.tv_type(&field, window, cx);
                    }
                });
                let search = Line {
                    icon: Some(IconName::Search),
                    ..Line::new(t!("Search"), move |app, window, cx| app.tv_take_field(n, window, cx))
                };
                vec![field, search]
            }
            Ask::Language if matches!(self.page, Page::Images(_)) => {
                let is_all = edits.get("AllLanguages") == Some(&Value::Bool(true));
                let names = [(t!("My language"), false), (t!("All languages"), true)];
                let lines = names.map(|(name, all)| choice(name, all == is_all, "AllLanguages", all.into()));
                lines.into()
            }
            Ask::Language => {
                let code = typed(edits.get("Language"));
                let languages = subtitles::languages(&self.content.server_data["Cultures"]);
                let line = |(own, name): (&str, &str)| choice(name, own == code, "Language", own.into());
                languages.map(line).collect()
            }
            Ask::Provider => {
                let provider = typed(edits.get("Provider"));
                let all = choice(t!("All providers"), provider.is_empty(), "Provider", "".into());
                let providers = self.tv_image_providers().into_iter();
                let providers = providers.map(|name| choice(name, name == provider, "Provider", name.into()));
                [all].into_iter().chain(providers).collect()
            }
            Ask::Result => {
                let has_images = edits.get("Images") != Some(&Value::Bool(false));
                let images = Line {
                    switch: Some(has_images),
                    ..Line::new(t!("Replace the images too"), move |app, _, _| {
                        app.content.admin_edits.insert("Images".into(), (!has_images).into());
                    })
                };
                let take = Line {
                    icon: Some(IconName::Check),
                    is_apart: true,
                    ..Line::new(t!("Use this one"), move |app, _, cx| app.tv_take_result(has_images, cx))
                };
                let back = Line {
                    icon: Some(IconName::ArrowLeft),
                    ..Line::new(t!("Back to the results"), close)
                };
                vec![images, take, back]
            }
            Ask::Backdrop => {
                let (at, count) = (self.tv_entry().map_or(0, |(_, at)| at), self.tv_owned().len());
                let move_to = |name: &str, icon, to: usize| Line {
                    icon: Some(icon),
                    ..Line::new(name, move |app, _, cx| {
                        app.tv.list = None;
                        if !app.loading {
                            let id = app.tv_edit_id();
                            app.move_backdrop(&id, at as u64, to as u64, cx);
                            app.tv.saved = Some(("", Some(to)));
                        }
                    })
                };
                let left = (at > 0).then(|| move_to(t!("Move left"), IconName::ArrowLeft, at - 1));
                let right = (at + 1 < count).then(|| move_to(t!("Move right"), IconName::ArrowRight, at + 1));
                let delete = Line {
                    icon: Some(IconName::Trash),
                    is_apart: true,
                    ..Line::new(t!("Delete"), |app, _, cx| {
                        app.tv_open_list(Kind::Page(Ask::Delete), cx);
                    })
                };
                left.into_iter().chain(right).chain([delete]).collect()
            }
            Ask::Delete => {
                let is_image = matches!(self.page, Page::Images(_));
                let keep = if is_image { t!("Keep it") } else { t!("Keep them") };
                let delete = Line::new(t!("Delete"), |app, _, cx| {
                    app.tv.list = None;
                    app.tv_delete_entry(cx);
                });
                vec![Line::new(keep, close), delete]
            }
        }
    }

    /// Gives the title the texts of the selected result, and goes back to it.
    fn tv_take_result(&mut self, images: bool, cx: &mut Context<Self>) {
        self.tv.list = None;
        let Some((_, at)) = self.tv_entry() else { return };
        let (id, result) = (self.tv_edit_id(), self.tv_found()[at].clone());
        let name = text(&self.content.server_data["Item"], "Name").to_owned();
        self.back(cx);
        self.apply_identity(id, &name, result, images, cx);
        self.tv_note_move();
    }

    fn tv_delete_entry(&mut self, cx: &mut Context<Self>) {
        if let Some((Source::Server, at)) = self.tv_entry().filter(|_| !self.loading) {
            self.tv_delete_own(at, cx);
        }
    }

    /// Deletes something that the title has.
    pub(crate) fn tv_delete_own(&mut self, at: usize, cx: &mut Context<Self>) {
        let id = self.tv_edit_id();
        let Some(&own) = self.tv_owned().get(at) else { return };
        match self.page {
            Page::Images(_) => {
                let image = image_path(text(own, "ImageType"), own["ImageIndex"].as_u64());
                self.delete_image(&id, &image, cx);
            }
            Page::Subtitles(_) => {
                let file = file_of(own).unwrap_or_default().to_owned();
                self.delete_subtitles(&id, file, cx);
            }
            _ => self.delete_lyrics(&id, cx),
        }
        self.tv.saved = Some((t!("Deleted"), None));
        self.tv_note_move();
    }

    pub(super) fn tv_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        self.tv_fit_edit();
        let (screen, bottom) = self.tv.screen;
        let data = &self.content.server_data;
        let name = text(&data["Item"], "Name").to_owned();
        let (title, about) = match self.page {
            Page::Identify(_) => (t!("Identify"), t!("Which one is it?").to_owned()),
            Page::Images(_) => (t!("Images"), name),
            Page::Subtitles(_) => (t!("Subtitles"), name),
            _ => (t!("Lyrics"), name),
        };
        let page = div().size_full().child(self.tv_edit_head(title, about));
        if data.is_null() {
            let text = if self.tv.has_failed {
                t(NOT_LOADED)
            } else {
                t!("Loading")
            };
            return page.child(self.tv_edit_note(text, LINES.start));
        }
        let presses = self.tv_edit_presses().into_iter();
        let buttons: Vec<_> = presses.map(|press| self.tv_edit_label(press)).collect();
        let shown_buttons: Vec<_> = buttons.iter().map(|label| (&label.name, label.is_on)).collect();
        let selected = self.tv.place.chip.unwrap_or(0).min(buttons.len().saturating_sub(1));
        let selected = self.tv_selects(Spot::Chips).then_some(selected);
        let size = (screen - RIGHT + RING, 60. + 2. * RING);
        let row = self.tv_part(("chips", 0), key((&shown_buttons, selected)), size, cx, || {
            move |app, _, cx| app.tv_draw_edit_buttons(&buttons, selected, cx)
        });
        let row = div().absolute().left(u(RIGHT - RING)).top(u(BUTTONS - RING)).child(row);

        let lists = self.tv_edit_lists();
        let has_lines = self.tv_has_lines();
        let cards = self.tv_edit_cards();
        let heights = lists.iter().map(|(_, len)| match has_lines {
            true => (*len).max(1) as f32 * HEIGHT,
            false => cards.shape.height(cards.width),
        });
        let places = match self.page {
            Page::Identify(_) => RESULTS,
            Page::Images(_) => IMAGES,
            _ => LINES,
        };
        let blocks = blocks(&places, &heights.collect::<Vec<_>>());
        let place = &self.tv.place;
        let is_here = self.tv_selects(Spot::Cards);
        let end = blocks
            .get(place.row)
            .filter(|_| place.spot == Spot::Cards)
            .map(|block| {
                let (at, _) = place.cards[place.row];
                block.top
                    + if has_lines {
                        (at + 1) as f32 * HEIGHT
                    } else {
                        cards.height()
                    }
            });
        // The text below a card may come closer to the end.
        let shift = shift(end.unwrap_or(0.) - if has_lines { 0. } else { 20. }, bottom);
        let up = CLIP + shift;
        let mut parts: Vec<AnyElement> = Vec::new();
        let mut near = Vec::new();
        let width = f32::from(u(cards.width).to_pixels(window.rem_size())) * window.scale_factor();
        let width = (width / 20.).ceil() as u32 * 20;
        for (row, ((source, len), block)) in lists.iter().zip(blocks).enumerate() {
            let title = self.tv_edit_heading(*source, *len);
            if let Some(title) = title {
                parts.push(self.tv_edit_title(title, block.title - up).into_any_element());
            }
            if *len == 0 {
                let note = self.tv_edit_state(*source);
                let top = if matches!(self.page, Page::Identify(_)) {
                    block.title
                } else {
                    block.top
                };
                parts.push(self.tv_edit_note(note, top - up).into_any_element());
                continue;
            }
            let (at, first) = self.tv.place.cards[row];
            let is_row = is_here && self.tv.place.row == row;
            if has_lines {
                let lines = shown(block, *len, shift, bottom);
                let slots = (bottom / HEIGHT) as usize + 2;
                for n in lines {
                    let line = self.tv_edit_line((row, n), n % slots, is_row && n == at, cx);
                    let top = block.top + n as f32 * HEIGHT - up;
                    let line = div().absolute().left(u(RIGHT - INSET)).top(u(top)).child(line);
                    parts.push(line.into_any_element());
                }
                continue;
            }
            let fitting = self.tv_edit_fitting();
            let first = first.max((at + 1).saturating_sub(fitting));
            let mut shown = self.tv_edit_pictures(*source, first..first + 2 * fitting + 1, width);
            if *source == Source::Providers {
                near = shown.iter().filter_map(|card| card.url.clone()).collect();
                for card in &mut shown {
                    let small = card.url.as_ref().and_then(|url| self.tv.small.pictures.get(url));
                    card.small = Some(small.cloned().flatten());
                }
            }
            shown.truncate(fitting + 1);
            let seat = Seat::Entry { row, first };
            let selected = is_row.then(|| at - first);
            let row = self.tv_plain_cards((row, seat), shown, selected, cards, cx);
            let row = div().absolute().left(u(RIGHT)).top(u(block.top - up)).child(row);
            parts.push(row.into_any_element());
        }
        self.tv_shrink(near, width, cx);
        if let (Page::Identify(_), Some((_, at))) = (&self.page, self.tv_entry()) {
            let top = RESULTS.start + RESULTS.first + cards.shape.height(cards.width) + ABOUT;
            parts.push(
                self.tv_edit_about(&self.tv_found()[at], top - up, bottom - up)
                    .into_any_element(),
            );
        }
        let lists = div()
            .absolute()
            .left_0()
            .right_0()
            .top(u(CLIP))
            .bottom_0()
            .overflow_hidden();
        page.child(row).child(lists.children(parts))
    }

    /// Makes the pictures of the providers small that are on the screen or right of it, and forgets the others.
    pub(crate) fn tv_shrink(&mut self, near: Vec<String>, width: u32, cx: &mut Context<Self>) {
        let known = self.tv.ahead.iter().map(|(_, url)| &**url);
        if !known.eq(near.iter().map(String::as_str)) {
            // The large ones are still on the disk. The ones with a tag are from the server and have the right size.
            self.images.retain(|url, _| url.contains("tag=") || near.contains(url));
            for (_, picture) in self.tv.small.pictures.extract_if(|url, _| !near.contains(url)) {
                if let Some(picture) = picture {
                    cx.drop_image(picture, None);
                }
            }
            self.tv.ahead = near.iter().map(|url| (1., url.as_str().into())).collect();
        }
        if self.tv.small.task.is_some() {
            return;
        }
        let next = near.into_iter().find_map(|url| {
            let is_new = !self.tv.small.pictures.contains_key(&url);
            let image = self.images.get(&url).filter(|_| is_new)?.clone()?;
            Some((url, image))
        });
        let Some((url, image)) = next else { return };
        let picture = cx.background_spawn(async move { shrunk(&image.bytes, width) });
        self.tv.small.task = Some(cx.spawn(async move |this, cx| {
            let picture = picture.await;
            let _ = this.update(cx, |app, cx| {
                app.tv.small.task = None;
                app.tv.small.pictures.insert(url, picture);
                cx.notify();
            });
        }));
    }

    /// Frees the pictures of the providers when the page is gone.
    pub(crate) fn tv_free_small(&mut self, cx: &mut Context<Self>) {
        for picture in std::mem::take(&mut self.tv.small).pictures.into_values().flatten() {
            cx.drop_image(picture, None);
        }
    }

    /// The name of the page, and what it is about.
    fn tv_edit_head(&self, name: &'static str, about: String) -> Div {
        let paint = &self.tv.paint;
        let name = div()
            .flex_none()
            .text_size(u(48.))
            .line_height(u(66.))
            .font_weight(FontWeight::BOLD)
            .child(name);
        let name = self
            .styles
            .look(name, "skinHeader > headerTop > headerLeft > <h3 pageTitle");
        let about = div()
            .min_w_0()
            .truncate()
            .text_size(u(28.))
            .line_height(u(38.))
            // On one line with the name.
            .mb(u(6.))
            .text_color(paint.dim(0.55))
            .child(about);
        let head = div().absolute().left(u(RIGHT)).top(u(48.)).right(u(self.tv_head_end()));
        head.flex().items_end().gap(u(26.)).child(name).child(about)
    }

    fn tv_draw_edit_buttons(&self, buttons: &[Label], selected: Option<usize>, cx: &mut Context<Self>) -> AnyElement {
        let has_kinds = matches!(self.page, Page::Images(_));
        let row = buttons.iter().enumerate().map(|(n, label)| {
            let look = if label.is_on { OPEN_TAB } else { TAB };
            let press = label.press;
            let is_first_tool = has_kinds && press == Press::Language;
            self.tv_chip(label.icon, &label.name, look, label.is_on, selected == Some(n))
                .when(is_first_tool, |d| d.ml(u(34.)))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |app, _, window, cx| {
                        app.tv.place.spot = Spot::Chips;
                        app.tv_select_chip(n);
                        app.tv_press_edit(press, window, cx);
                        cx.notify();
                    }),
                )
        });
        div()
            .id("tv-edit-buttons")
            .size_full()
            .p(u(RING))
            .overflow_x_scroll()
            .track_scroll(&self.tv.chips)
            .flex()
            .gap(u(14.))
            .children(row)
            .into_any_element()
    }

    /// The title of a list. The results have none until they are here.
    fn tv_edit_heading(&self, source: Source, len: usize) -> Option<String> {
        Some(match (source, &self.page) {
            (_, Page::Identify(_)) if len == 0 => return None,
            (_, Page::Identify(_)) => plural!("%{count} result", "%{count} results", count = len),
            (Source::Providers, Page::Images(_)) => t!("From the providers").into(),
            (Source::Server, Page::Images(_)) => t!("In use").into(),
            (Source::Providers, _) => t!("Found").into(),
            (Source::Server, _) => t!("On the server").into(),
        })
    }

    /// What a list without entries says.
    fn tv_edit_state(&self, source: Source) -> &'static str {
        let data = &self.content.server_data;
        let has_answer = ["Found", "RemoteImages"]
            .iter()
            .any(|key| data.get(key).is_some_and(|found| !found.is_null()));
        match (source, &self.page) {
            (Source::Server, Page::Images(_)) => t!("No images"),
            (Source::Server, Page::Subtitles(_)) => t!("No subtitles"),
            (Source::Server, _) => t!("No lyrics"),
            _ if self.tv.part.is_some() => t!("Searching"),
            _ if !has_answer => t(NOT_LOADED),
            (_, Page::Identify(_)) => t!("No results"),
            (_, Page::Images(_)) => t!("No images found"),
            (_, Page::Subtitles(_)) => t!("No subtitles found"),
            _ => t!("No lyrics found"),
        }
    }

    /// What the list of the providers says while it is empty.
    pub(crate) fn tv_found_state(&self) -> &'static str {
        self.tv_edit_state(Source::Providers)
    }

    fn tv_edit_title(&self, title: String, top: f32) -> Div {
        const LOOK: &str = "homeSectionsContainer > verticalSection > sectionTitleContainer sectionTitleContainer-cards > <h2 sectionTitle sectionTitle-cards";
        let title = div()
            .absolute()
            .left(u(RIGHT))
            .right(u(RIGHT))
            .top(u(top))
            .truncate()
            .text_size(u(32.))
            .line_height(u(44.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(title);
        marked(self.styles.look(title, LOOK))
    }

    fn tv_edit_note(&self, text: &'static str, top: f32) -> Div {
        div()
            .absolute()
            .left(u(RIGHT))
            .top(u(top))
            .text_size(u(28.))
            .line_height(u(42.))
            .text_color(self.tv.paint.dim(0.6))
            .child(text)
    }

    /// A line with subtitles or lyrics. Every line on the screen has a slot of its own, so that a step draws two.
    fn tv_edit_line(
        &self,
        (row, n): (usize, usize),
        slot: usize,
        is_selected: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_found = self.tv_edit_lists()[row].0 == Source::Providers;
        let entry = match (&self.page, is_found) {
            (Page::Subtitles(_), true) => found_subtitles(&self.tv_found()[n]),
            (Page::Subtitles(_), false) => {
                own_subtitles(self.tv_owned()[n], self.tv_edit_kind(), self.policy.is_administrator)
            }
            (_, true) => found_lyrics(&self.tv_found()[n]),
            _ => own_lyrics(self.tv_owned()[n]),
        };
        let name = if row == 0 { "edit" } else { "edit-below" };
        let width = WIDTH.min(self.tv.screen.0 - 2. * (RIGHT - INSET));
        let key = key((&entry, is_selected, n));
        self.tv_part((name, slot), key, (width, HEIGHT), cx, || {
            move |app, _, cx| {
                let paint = &app.tv.paint;
                let soft = if is_selected {
                    paint.on_fill.opacity(0.75)
                } else {
                    paint.dim(0.6)
                };
                let small = |size: f32| {
                    let text = div().text_size(u(size)).line_height(u(34.)).text_color(soft);
                    text.font_weight(FontWeight::NORMAL)
                };
                let names = div()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().child(entry.name.clone()))
                    .child(small(25.).truncate().child(entry.about.clone()));
                let line = div()
                    .size_full()
                    .px(u(INSET))
                    .gap(u(30.))
                    .flex()
                    .items_center()
                    .text_size(u(30.))
                    .line_height(u(40.));
                let press = cx.listener(move |app, _, _, cx| {
                    app.tv_click_edit(row, n, cx);
                    cx.notify();
                });
                app.tv_list_item(line, is_selected)
                    .on_mouse_down(MouseButton::Left, press)
                    .child(names)
                    .child(small(27.).flex_none().child(entry.value.clone()))
                    .into_any_element()
            }
        })
    }

    /// The images or results at these places.
    fn tv_edit_pictures(&self, source: Source, range: Range<usize>, width: u32) -> Vec<Plain> {
        let (id, kind) = (self.tv_edit_id(), KINDS[self.tv_image_kind()].0);
        let is_result = matches!(self.page, Page::Identify(_));
        if source == Source::Server {
            let images = self.tv_owned().into_iter().skip(range.start).take(range.len());
            let image = |image: &Value| Plain {
                url: self.own_image(&id, kind, image, width),
                small: None,
                lines: [size_of(image), String::new()],
            };
            return images.map(image).collect();
        }
        let found = self.tv_found().iter().skip(range.start).take(range.len());
        let picture = |found: &Value| {
            let own = |key: &str| text(found, key).to_owned();
            if is_result {
                let year = found["ProductionYear"].as_i64().map(|year| year.to_string());
                return Plain {
                    url: Some(own("ImageUrl")).filter(|url| !url.is_empty()),
                    small: None,
                    lines: [own("Name"), year.unwrap_or_default()],
                };
            }
            Plain {
                url: images::preview(found),
                small: None,
                lines: [size_of(found), joined([own("ProviderName"), own("Language")])],
            }
        };
        found.map(picture).collect()
    }

    /// The text about the selected result.
    fn tv_edit_about(&self, result: &Value, top: f32, bottom: f32) -> Div {
        const LINE: f32 = 42.;
        /// From the name to the text.
        const HEAD: f32 = 112.;
        let paint = &self.tv.paint;
        let line = || div().truncate().text_size(u(28.));
        let name = line().text_size(u(34.)).line_height(u(46.));
        let name = name
            .font_weight(FontWeight::SEMIBOLD)
            .child(text(result, "Name").to_owned());
        let year = result["ProductionYear"].as_i64().map(|year| year.to_string());
        let provider = Some(text(result, "SearchProviderName").to_owned());
        let facts = [year, provider].into_iter().flatten().map(|fact| div().child(fact));
        let facts = line().mt(u(10.)).line_height(u(40.)).flex().gap(u(28.)).children(facts);
        let lines = ((bottom - top - HEAD - BELOW) / LINE).max(0.) as usize;
        let plot = (lines > 0).then(|| {
            let text = text(result, "Overview")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            let plot = div()
                .mt(u(16.))
                .text_size(u(28.))
                .line_height(u(LINE))
                .line_clamp(lines);
            plot.text_ellipsis().text_color(paint.dim(0.8)).child(text)
        });
        div()
            .absolute()
            .left(u(RIGHT))
            .top(u(top))
            .w(u(1500.))
            .child(name)
            .child(facts.text_color(paint.dim(0.85)))
            .children(plot)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ABOUT, Block, CLIP, Entry, HEIGHT, IMAGES, ImageKind, KINDS, LINES, RESULTS, Shape, blocks, file_name,
        found_lyrics, found_subtitles, is_usable, kind_name, kinds, own_lyrics, own_subtitles, shape, shift, shown,
        shrunk, size_of, typed,
    };
    use crate::browse::Page;
    use serde_json::json;

    fn entry(name: &str, about: &str, value: &str) -> Entry {
        Entry {
            name: name.into(),
            about: about.into(),
            value: value.into(),
        }
    }

    #[test]
    fn the_lists_have_the_places_of_the_drawing() {
        let places = |blocks: Vec<Block>| blocks.iter().map(|block| (block.title, block.top)).collect::<Vec<_>>();
        assert_eq!(places(blocks(&IMAGES, &[336., 336.])), [(236., 296.), (740., 804.)]);
        assert_eq!(
            places(blocks(&LINES, &[4. * HEIGHT, 3. * HEIGHT])),
            [(236., 290.), (740., 794.)]
        );
        let results = blocks(&RESULTS, &[336.])[0];
        assert_eq!((results.title, results.top), (246., 310.));
        assert_eq!(results.top + results.height + ABOUT, 760.);
    }

    #[test]
    fn the_selected_line_is_on_the_screen() {
        const SCREEN: f32 = 1271.;
        let block = blocks(&LINES, &[1000. * HEIGHT])[0];
        for at in [0, 1, 7, 8, 500, 999] {
            let top = block.top + at as f32 * HEIGHT;
            let up = shift(top + HEIGHT, SCREEN);
            assert!(top - up >= CLIP && top + HEIGHT - up <= SCREEN, "{at}");
            let lines = shown(block, 1000, up, SCREEN);
            assert!(lines.contains(&at) && lines.len() <= 12, "{at} {lines:?}");
        }
        // The page stays as long as the line is on the first screen.
        assert_eq!(shift(block.top + 8. * HEIGHT, SCREEN), 0.);
        assert!(shift(block.top + 10. * HEIGHT, SCREEN) > 0.);
        // The second list is far below.
        let block = blocks(&LINES, &[1000. * HEIGHT, HEIGHT])[1];
        assert!(shown(block, 1, 0., SCREEN).is_empty());
    }

    #[test]
    fn a_page_has_only_kinds_of_images_that_can_be_there() {
        let names = |images: serde_json::Value, providers: serde_json::Value, title: &str| {
            let kinds = kinds(images.as_array().unwrap(), providers.as_array().unwrap(), 0);
            kinds.into_iter().map(|kind| kind_name(kind, title)).collect::<Vec<_>>()
        };
        let providers = json!([
            {"Name": "A", "SupportedImages": ["Primary", "Backdrop", "Logo"]},
            {"Name": "B", "SupportedImages": ["Disc", "Banner"]},
        ]);
        let film = ["Poster", "Backdrop", "Logo", "Banner", "Disc"];
        assert_eq!(names(json!([]), providers, "Movie"), film);
        // An image that is there can be deleted without a provider.
        assert_eq!(
            names(json!([{"ImageType": "Thumb"}]), json!([]), "MusicAlbum"),
            ["Cover", "Thumb"]
        );
        assert_eq!(names(json!([]), json!([]), "Person"), ["Primary"]);
        // The last image of a kind can be deleted while the kind is open.
        assert_eq!(kinds(&[], &[], 5), [0, 5]);
    }

    #[test]
    fn an_image_has_the_shape_of_its_kind() {
        assert_eq!(shape(ImageKind::Primary, "Movie"), Shape::Poster);
        assert_eq!(shape(ImageKind::Primary, "MusicAlbum"), Shape::Square);
        assert_eq!(shape(ImageKind::Primary, "Episode"), Shape::Wide);
        let shapes = KINDS[1..].iter().map(|(kind, _)| shape(*kind, "Movie"));
        let expected = [
            Shape::Wide,
            Shape::Wide,
            Shape::Wide,
            Shape::Wide,
            Shape::Wide,
            Shape::Square,
            Shape::Poster,
            Shape::Poster,
            Shape::Wide,
        ];
        assert_eq!(shapes.collect::<Vec<_>>(), expected);
        assert_eq!(size_of(&json!({"Width": 2000, "Height": 3000})), "2000 x 3000");
        assert_eq!(size_of(&json!({"Width": 0, "Height": 0})), "Unknown size");
    }

    #[test]
    fn a_large_picture_gets_the_size_of_its_card() {
        let red = ::image::RgbaImage::from_pixel(200, 300, ::image::Rgba([255, 0, 0, 255]));
        let mut file = std::io::Cursor::new(Vec::new());
        red.write_to(&mut file, ::image::ImageFormat::Png).unwrap();
        let size = |width: u32| {
            let picture = shrunk(file.get_ref(), width).unwrap();
            // The renderer has blue first.
            assert_eq!(picture.as_bytes(0).unwrap()[..4], [0, 0, 255, 255]);
            let size = picture.size(0);
            (size.width.0, size.height.0)
        };
        assert_eq!((size(20), size(400)), ((20, 30), (200, 300)));
        assert!(shrunk(b"no picture", 20).is_none());
    }

    #[test]
    fn found_subtitles_say_what_they_are_good_for() {
        let found = json!({"Id": "1", "Name": "Film.2019.BluRay", "ProviderName": "OpenSubtitles", "Format": "srt",
            "DownloadCount": 18204, "IsHashMatch": true, "Forced": false});
        let expected = entry("Film.2019.BluRay", "OpenSubtitles, fits this file", "18,204 downloads");
        assert_eq!(found_subtitles(&found), expected);
        let found = json!({"ProviderName": "OpenSubtitles", "Format": "ass", "DownloadCount": 1, "Forced": true,
            "HearingImpaired": true, "AiTranslated": true, "MachineTranslated": true});
        let about = "OpenSubtitles, ASS, forced, for the hearing impaired, translated by AI, translated by a machine";
        assert_eq!(found_subtitles(&found), entry("Unknown", about, "1 download"));
    }

    #[test]
    fn only_subtitles_in_a_file_can_be_deleted() {
        let inside = json!({"Type": "Subtitle", "Codec": "subrip", "DisplayTitle": "English - Default - SUBRIP",
            "LocalizedDefault": "Default", "IsDefault": true, "IsExternal": false, "Path": "/films/film.mkv"});
        let expected = entry("English", "SUBRIP, standard, in the film", "");
        assert_eq!(own_subtitles(&inside, "Movie", true), expected);
        let file = json!({"Type": "Subtitle", "Codec": "subrip", "DisplayTitle": "German - SUBRIP - External",
            "LocalizedExternal": "External", "IsExternal": true, "Path": "C:\\Films\\film.de.srt"});
        let expected = entry("German", "SRT, a file next to the film", "Delete");
        assert_eq!(own_subtitles(&file, "Movie", true), expected);
        // Not for a user who is no administrator.
        assert_eq!(
            own_subtitles(&file, "Episode", false),
            entry("German", "SRT, a file next to the episode", "")
        );
        assert_eq!(
            (file_name("C:\\Films\\film.de.srt"), file_name("/films/a.srt")),
            ("film.de.srt", "a.srt")
        );
    }

    #[test]
    fn lyrics_start_with_their_first_words() {
        let lines = json!([{"Text": "One", "Start": 5}, {"Text": ""}, {"Text": "Two"}]);
        let found = json!({"Id": "a", "ProviderName": "LrcLib", "Lyrics": {"Lyrics": lines}});
        assert_eq!(
            found_lyrics(&found),
            entry("One / Two", "LrcLib, synced with the song", "")
        );
        assert_eq!(
            found_lyrics(&json!({})),
            entry("Unknown", "not synced with the song", "")
        );
        let mut own = json!({"Lyrics": lines});
        assert_eq!(own_lyrics(&own), entry("One / Two", "Synced", "Delete"));
        own["OldInUse"] = true.into();
        assert!(own_lyrics(&own).about.starts_with("The old lyrics are still in use."));
    }

    #[test]
    fn an_answer_without_an_address_or_a_number_is_left_out() {
        let page = Page::Images("a".into());
        assert!(
            is_usable(&page, &json!({"Url": "http://example.com/a.jpg"})) && !is_usable(&page, &json!({"Url": ""}))
        );
        let page = Page::Subtitles("a".into());
        assert!(is_usable(&page, &json!({"Id": "a"})) && !is_usable(&page, &json!({"Name": "a"})));
        assert!(is_usable(&Page::Identify("a".into()), &json!({"Name": "a"})));
        // The year comes as a number and goes back as a text.
        assert_eq!(
            [typed(Some(&json!(2019))), typed(Some(&json!("2020"))), typed(None)],
            ["2019", "2020", ""]
        );
    }
}
