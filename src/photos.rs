use super::*;
use gpui_kit::{
    assets::IconName,
    component::{Icon, tooltip::Tooltip},
};
use jfc_core::{
    api::{ImageKind, ImageOptions, ItemsPage, ItemsQuery},
    store::EpisodeArtwork,
};
use jiff::{Timestamp, Zoned, civil::Date, tz::TimeZone};

pub(super) enum Photo {
    Loading { _task: Task<()> },
    Ready(Arc<Image>),
    Failed,
}

pub(super) struct Photos {
    pub(super) items: Vec<Item>,
    pub(super) phone: phone::Viewer,
    pub(super) index: usize,
    pub(super) images: HashMap<String, Photo>,
    pub(super) zoom: f32,
    pub(super) pan: Point<Pixels>,
    drag: Option<Point<Pixels>>,
    swipe: Option<Pixels>,
    pub(super) controls: bool,
    hide: Task<()>,
    pub(super) slideshow: Option<(player::Awake, Task<()>)>,
    _rest: Task<()>,
    fullscreen: bool,
    pub(super) tv: tv::Viewer,
}

/// The albums that a list with photos starts with. `None` if there is no photo in it.
pub(super) fn albums_in(items: &[Item]) -> Option<usize> {
    let is_photo = |item: &Item| matches!(item.kind.as_str(), "Photo" | "PhotoAlbum");
    let albums = items.iter().take_while(|item| item.is_folder).count();
    items.iter().any(is_photo).then_some(albums)
}

/// A part of a library, with how many albums it starts with if there are photos in it. `None` if it has no photos and
/// has to come in the usual order.
pub(super) fn library(
    client: &Client,
    id: &str,
    options: &browse::LibraryOptions,
    start: usize,
) -> jfc_core::api::Result<Option<(Option<usize>, ItemsPage)>> {
    let query = options.query_with_albums(id, start, true);
    let page = client.page(options.path(), &query)?;
    let (albums, has_photos) = albums_of(client, &query, &page)?;
    // Without a folder both orders are the same.
    let fits = has_photos || albums == 0;
    Ok(fits.then_some((has_photos.then_some(albums), page)))
}

/// Whether there are photos in a library, of which `page` is the first part. All of them can come behind it, and the
/// kind of the library says only that it can have some.
pub(super) fn has_photos(client: &Client, query: &ItemsQuery, page: &ItemsPage) -> bool {
    let is_here = albums_in(&page.items).is_some();
    if is_here || page.items.len() >= page.total_record_count as usize {
        return is_here;
    }
    let query = ItemsQuery {
        types: ["Photo", "PhotoAlbum"].map(str::to_owned).into(),
        limit: Some(0),
        ..query.clone()
    };
    client.items(&query).is_ok_and(|page| page.total_record_count > 0)
}

/// How many folders come first in a library, of which `page` is a part, and whether there are photos in it.
fn albums_of(client: &Client, query: &ItemsQuery, page: &ItemsPage) -> jfc_core::api::Result<(usize, bool)> {
    let count = |types: &[&str], filter: Option<&str>, recursive: bool| {
        let mut query = ItemsQuery {
            types: types.iter().map(|kind| (*kind).to_owned()).collect(),
            recursive: recursive || query.recursive,
            start: 0,
            limit: Some(0),
            ..query.clone()
        };
        query.filters.extend(filter.map(str::to_owned));
        Ok(client.items(&query)?.total_record_count as usize)
    };
    let (start, len) = (query.start, page.items.len());
    if len == 0 {
        return Ok((0, false));
    }
    let total = (page.total_record_count as usize).max(start + len);
    let here = page.items.iter().take_while(|item| item.is_folder).count();
    let albums = if (start == 0 || here > 0) && (here < len || start + len == total) {
        start + here
    } else {
        count(&[], Some("IsFolder"), false)?
    };
    let has_photos = albums_in(&page.items).is_some()
        || count(&["Photo", "PhotoAlbum"], None, false)? > 0
        // Folders with a year can lie above the albums.
        || (albums == total && count(&["Photo"], None, true)? > 0);
    Ok((albums, has_photos))
}

/// Puts the size of the file into what the server knows about a photo. It has no field for that.
pub(super) fn with_size(client: &Client, mut item: Item) -> Item {
    if let Ok(Some(size)) = client.file_size(&item.id) {
        Arc::make_mut(&mut item.raw)["Size"] = size.into();
    }
    item
}

/// When a photo was taken. The camera does not say where, so the server takes the time for its own and sends it in UTC.
pub(super) fn taken(item: &Item) -> Option<Zoned> {
    taken_in(item, TimeZone::system())
}

fn taken_in(item: &Item, zone: TimeZone) -> Option<Zoned> {
    Some(taken_at(item)?.parse::<Timestamp>().ok()?.to_zoned(zone))
}

/// The time as the server sends it. A photo without one has the year 1.
fn taken_at(item: &Item) -> Option<&str> {
    let date = item.premiere_date.as_deref()?;
    (item.kind == "Photo" && !date.starts_with("0001")).then_some(date)
}

/// The format that the user has chosen, or one with the name of the month. The year alone says too little here.
fn day(date: Date, format: &str) -> String {
    let is_chosen = browse::DATE_FORMATS.contains(&format) && format != "%Y";
    language::date(date, if is_chosen { format } else { t!("%B %-d, %Y") })
}

/// "June 14, 2024, 7:52 PM"
pub(super) fn date_taken(item: &Item, format: &str, clock: &str) -> Option<String> {
    let time = taken(item)?;
    Some(t!(
        "%{date}, %{time}",
        date = day(time.date(), format),
        time = time.strftime(clock)
    ))
}

/// The days from the first photo to the last one.
pub(super) fn days_taken(items: &[Item], format: &str) -> Option<String> {
    // An album can have thousands, and the page asks with every key.
    let dates = || items.iter().filter_map(|item| Some((taken_at(item)?, item)));
    let day = |(_, item): (&str, &Item)| Some(taken(item)?.date());
    let first = day(dates().min_by_key(|(date, _)| *date)?)?;
    Some(days_between(
        first,
        day(dates().max_by_key(|(date, _)| *date)?)?,
        format,
    ))
}

fn days_between(first: Date, last: Date, format: &str) -> String {
    let is_chosen = browse::DATE_FORMATS.contains(&format) && format != "%Y";
    if first == last {
        day(first, format)
    } else if !is_chosen && (first.year(), first.month()) == (last.year(), last.month()) {
        language::date(first, &t!("%B %-d to %{day}, %Y", day = last.day()))
    } else {
        t!(
            "%{first} to %{last}",
            first = day(first, format),
            last = day(last, format)
        )
    }
}

/// "1/500 s"
fn exposure(seconds: f64) -> String {
    if seconds < 0.3 {
        t!("1/%{part} s", part = (1. / seconds).round())
    } else {
        t!("%{seconds} s", seconds = short(seconds))
    }
}

/// "f/5.6". A photo has the aperture as a number that grows by 1 when half of the light gets through.
fn aperture(value: f64) -> String {
    format!("f/{}", short((value / 2.).exp2()))
}

/// A number with a digit after the point only if it needs one.
fn short(value: f64) -> String {
    number(value, usize::from((value - value.round()).abs() >= 0.05))
}

/// Most makers are in the name of the camera already.
fn camera(maker: &str, model: &str) -> String {
    let brand = maker.split_whitespace().next().unwrap_or_default().to_lowercase();
    if brand.is_empty() || model.to_lowercase().starts_with(&brand) {
        model.to_owned()
    } else {
        format!("{maker} {model}").trim_end().to_owned()
    }
}

/// What the camera has written into the file of a photo, and what the server knows about the file.
pub(super) fn facts(item: &Item, format: &str, clock: &str) -> Vec<(&'static str, String)> {
    if item.kind != "Photo" {
        return Vec::new();
    }
    let raw = &item.raw;
    let text = |key: &str| raw[key].as_str().unwrap_or_default().trim_matches(['\0', ' ']);
    let value = |key: &str| raw[key].as_f64().filter(|value| *value > 0.);
    let join = |parts: [Option<String>; 3]| parts.into_iter().flatten().collect::<Vec<_>>().join(", ");
    let mut path = text("Path").rsplit(['/', '\\']);
    let file = path.next().filter(|name| !name.is_empty());
    let folder = item.album.as_deref().or_else(|| path.next()).unwrap_or_default();
    let size = item
        .width
        .zip(item.height)
        .map(|(width, height)| format!("{width} x {height}"));
    let bytes = value("Size").map(|bytes| match bytes / 1e6 {
        size if size < 0.95 => t!("%{size} kB", size = number((bytes / 1e3).ceil(), 0)),
        size => t!("%{size} MB", size = number(size, 1)),
    });
    let camera = Some(camera(text("CameraMake"), text("CameraModel"))).filter(|name| !name.is_empty());
    let facts = [
        (texts!("Name"), file.unwrap_or(&item.name).to_owned()),
        (texts!("Taken"), date_taken(item, format, clock).unwrap_or_default()),
        (texts!("Size"), join([size, bytes, None])),
        (
            texts!("Camera"),
            join([
                camera,
                value("FocalLength").map(|length| t!("%{length} mm", length = short(length))),
                None,
            ]),
        ),
        (
            texts!("Exposure"),
            join([
                value("ExposureTime").map(exposure),
                value("Aperture").map(aperture),
                value("IsoSpeedRating").map(|speed| format!("ISO {speed}")),
            ]),
        ),
        (texts!("Folder"), folder.to_owned()),
    ];
    facts.into_iter().filter(|(_, value)| !value.is_empty()).collect()
}

impl Photos {
    pub(super) fn current(&self) -> &Item {
        &self.items[self.index]
    }

    /// The place of the open photo and how many there are.
    pub(super) fn place(&self) -> (usize, usize) {
        (self.index, self.items.len())
    }

    pub(super) fn has_failed(&self) -> bool {
        matches!(self.images.get(&self.current().id), Some(Photo::Failed))
    }

    pub(super) fn stop_slideshow(&mut self) {
        self.slideshow = None;
    }

    pub(super) fn is_larger(&self) -> bool {
        self.zoom > 1.
    }

    /// What the keys of a remote do with a photo that is larger than the screen: OK doubles it until it is eight times
    /// as large, and the arrows move it by a third of the screen.
    pub(super) fn move_larger(&mut self, key: &str, view: Size<Pixels>) {
        let (x, y) = (view.width / 3., view.height / 3.);
        match key {
            "left" => self.pan.x += x,
            "right" => self.pan.x -= x,
            "up" => self.pan.y += y,
            "down" => self.pan.y -= y,
            "enter" if self.zoom < 8. => {
                let middle = point(view.width / 2., view.height / 2.);
                self.zoom_to(self.zoom * 2., middle, view);
            }
            _ => {
                self.zoom = 1.;
                self.pan = Point::default();
            }
        }
    }

    pub(super) fn zoom_to(&mut self, zoom: f32, at: Point<Pixels>, view: Size<Pixels>) {
        let zoom = zoom.clamp(1., 8.);
        let from = at - point(view.width / 2., view.height / 2.);
        self.pan = from - (from - self.pan) * (zoom / self.zoom);
        self.zoom = zoom;
    }
}

impl Desktop {
    pub(super) fn open_photos(
        &mut self,
        mut items: Vec<Item>,
        id: &str,
        playing: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(client) = self.client.clone() else { return };
        self.stop_opening();
        self.close_photos(cx);
        self.tv.close_list();
        if is_tv() {
            // The second press of two was not for the photo.
            self.tv_note_move();
        }
        self.focus.focus(window, cx);
        self.steer = false;
        let (shown, has_albums) = (items.len(), self.content.albums.is_some());
        items.retain(|item| item.kind == "Photo");
        let rest = match &self.page {
            Page::Library(parent, _, options) if !playing && self.content.total > shown => {
                let (parent, options) = (parent.clone(), options.clone());
                let task = cx.background_spawn(async move {
                    let mut items = Vec::new();
                    loop {
                        let page = client.page(
                            options.path(),
                            &options.query_with_albums(&parent, items.len(), has_albums),
                        )?;
                        let done = page.items.is_empty();
                        items.extend(page.items);
                        if done || items.len() >= page.total_record_count as usize {
                            items.retain(|item| item.kind == "Photo");
                            return jfc_core::api::Result::Ok(items);
                        }
                    }
                });
                cx.spawn(async move |this, cx| {
                    let result = task.await;
                    let _ = this.update(cx, |app, cx| {
                        let Some(photos) = &mut app.photos else { return };
                        match result {
                            Ok(items) => {
                                let id = &photos.items[photos.index].id;
                                if let Some(index) = items.iter().position(|item| item.id == *id) {
                                    photos.index = index;
                                    photos.items = items;
                                    app.load_photos(cx);
                                }
                            }
                            Err(e) => app.notice = e.to_string(),
                        }
                        cx.notify();
                    });
                })
            }
            _ => Task::ready(()),
        };
        self.photos = Some(Photos {
            index: items.iter().position(|item| item.id == id).unwrap_or_default(),
            items,
            phone: Default::default(),
            images: HashMap::new(),
            zoom: 1.,
            pan: Point::default(),
            drag: None,
            swipe: None,
            controls: true,
            hide: Task::ready(()),
            slideshow: None,
            _rest: rest,
            fullscreen: window.is_fullscreen(),
            tv: Default::default(),
        });
        self.load_photos(cx);
        self.show_photo_controls(cx);
        if playing {
            self.photo_key("space", window, cx);
        }
    }

    /// Whether a photo is open and no dialog lies over it.
    pub(super) fn photo_has_keys(&self) -> bool {
        self.photos.is_some() && self.media_dialog.is_none()
    }

    pub(super) fn close_photos(&mut self, cx: &mut Context<Self>) {
        if self.photos.is_some() {
            self.tv.close_list();
        }
        for photo in self
            .photos
            .take()
            .into_iter()
            .flat_map(|photos| photos.images.into_values())
        {
            if let Photo::Ready(image) = photo {
                image.remove_asset(cx);
            }
        }
    }

    /// Goes on with the next photo if the open one was deleted, and closes the viewer after the last one.
    pub(super) fn forget_photos(&mut self, ids: &[String], cx: &mut Context<Self>) {
        let Some(photos) = &mut self.photos else { return };
        let is_gone = |item: &Item| ids.contains(&item.id);
        let is_open_gone = is_gone(photos.current());
        let index = photos.index - photos.items[..photos.index].iter().filter(|item| is_gone(item)).count();
        photos.items.retain(|item| !is_gone(item));
        let count = photos.items.len();
        if count == 0 {
            self.close_photos(cx);
        } else if is_open_gone {
            self.turn_photo(index.min(count - 1), cx);
        } else {
            photos.index = index;
        }
    }

    pub(super) fn show_photo_controls(&mut self, cx: &mut Context<Self>) {
        let Some(photos) = &mut self.photos else { return };
        photos.controls = true;
        if is_tv() {
            return cx.notify();
        }
        if phone::is_phone() && photos.slideshow.is_none() {
            // A tap hides them.
            photos.hide = Task::ready(());
            return cx.notify();
        }
        photos.hide = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            let _ = this.update(cx, |app, cx| {
                if let Some(photos) = &mut app.photos {
                    photos.controls = false;
                    cx.notify();
                }
            });
        });
        cx.notify();
    }

    fn load_photos(&mut self, cx: &mut Context<Self>) {
        let Some(client) = &self.client else { return };
        let Some(photos) = &mut self.photos else { return };
        let count = photos.items.len();
        let near = [0, 1, count - 1].map(|step| &photos.items[(photos.index + step) % count]);
        photos.images.retain(|id, photo| {
            let keep = near.iter().any(|item| item.id == *id);
            if !keep && let Photo::Ready(image) = photo {
                image.clone().remove_asset(cx);
            }
            keep
        });
        for item in near {
            if photos.images.contains_key(&item.id) {
                continue;
            }
            let url = client.image_url(
                &item.id,
                ImageKind::Primary,
                &ImageOptions {
                    tag: item.image_tags.get("Primary").cloned(),
                    max_width: Some(3840),
                    max_height: Some(3840),
                    format: Some("Jpg".into()),
                    quality: Some(92),
                    ..Default::default()
                },
            );
            let (client, dir, id) = (client.clone(), self.cache_dir.clone(), item.id.clone());
            let task = cx.background_spawn(async move { cache::artwork(&dir, &client, &url.ok()?) });
            let task = cx.spawn(async move |this, cx| {
                let image = task.await;
                let _ = this.update(cx, |app, cx| {
                    if let Some(photos) = &mut app.photos {
                        photos.images.insert(id, image.map_or(Photo::Failed, Photo::Ready));
                        cx.notify();
                    }
                });
            });
            photos.images.insert(item.id.clone(), Photo::Loading { _task: task });
        }
    }

    pub(super) fn turn_photo(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(photos) = &mut self.photos else { return };
        photos.index = index % photos.items.len();
        photos.zoom = 1.;
        photos.pan = Point::default();
        photos.drag = None;
        photos.phone.turned();
        if let Some((_, timer)) = &mut photos.slideshow {
            *timer = Self::photo_timer(cx);
        }
        self.load_photos(cx);
        self.tv_follow_photo(cx);
        self.phone_ask_photo(cx);
        cx.notify();
    }

    fn photo_timer(cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(5)).await;
                let turned = this.update(cx, |app, cx| {
                    let Some(photos) = &app.photos else { return };
                    if !matches!(
                        photos.images.get(&photos.items[photos.index].id),
                        Some(Photo::Loading { .. })
                    ) {
                        app.turn_photo(photos.index + 1, cx);
                    }
                });
                if turned.is_err() {
                    break;
                }
            }
        })
    }

    pub(super) fn photo_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(photos) = &mut self.photos else { return };
        let (index, count) = (photos.index, photos.items.len());
        match key {
            "left" => self.turn_photo(index + count - 1, cx),
            "right" => self.turn_photo(index + 1, cx),
            "=" | "+" | "-" => {
                let view = window.viewport_size();
                let zoom = photos.zoom * if key == "-" { 0.8 } else { 1.25 };
                photos.zoom_to(zoom, point(view.width / 2., view.height / 2.), view);
            }
            "home" => self.turn_photo(0, cx),
            "end" => self.turn_photo(count - 1, cx),
            "space" if count > 1 => {
                photos.slideshow = match photos.slideshow {
                    Some(_) => None,
                    None => Some((player::stay_awake(true), Self::photo_timer(cx))),
                };
                let is_on = photos.slideshow.is_some();
                self.tv_follow_slideshow(is_on, cx);
            }
            "favorite" => {
                let item = &photos.items[index];
                let (id, value) = (item.id.clone(), !item.user_data.is_favorite);
                self.change_flag(id, true, value, cx);
            }
            "download" => {
                let item = photos.items[index].clone();
                self.media_action("Download", vec![item], false, window, cx);
            }
            "f" | "f11" => window.toggle_fullscreen(),
            "info" if is_tv() => self.tv_open_facts(cx),
            "escape" | "info" => {
                if window.is_fullscreen() != photos.fullscreen {
                    window.toggle_fullscreen();
                }
                let id = photos.items[index].id.clone();
                let shown = std::mem::take(&mut photos.items);
                self.close_photos(cx);
                self.tv_select_photo(&shown, index, window, cx);
                if key == "info" {
                    self.open(id, cx);
                }
            }
            _ => return,
        }
        cx.notify();
    }

    pub(super) fn photo_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if phone::is_phone() {
            return self.phone_viewer(window, cx);
        }
        let photos = self.photos.as_mut()?;
        let item = &photos.items[photos.index];
        let mut current = None;
        for (id, photo) in &photos.images {
            if let Photo::Ready(image) = photo {
                let image = image.clone().use_render_image(window, cx);
                if *id == item.id {
                    current = image;
                }
            }
        }
        let view = window.viewport_size();
        let mut larger = None;
        let picture = if let Some(image) = current {
            let size = image.size(0).map(|side| side.0 as f32);
            let fit = (f32::from(view.width) / size.width).min(f32::from(view.height) / size.height) * photos.zoom;
            let spare = point(
                ((px(size.width * fit) - view.width) / 2.).max(px(0.)),
                ((px(size.height * fit) - view.height) / 2.).max(px(0.)),
            );
            photos.pan.x = photos.pan.x.clamp(-spare.x, spare.x);
            photos.pan.y = photos.pan.y.clamp(-spare.y, spare.y);
            larger = tv::Enlarged::new(&image, view, photos.zoom, photos.pan).filter(|_| is_tv());
            Some(img(image))
        } else {
            let client = self.client.as_ref()?;
            [true, false]
                .into_iter()
                .filter_map(|wide| browse::artwork(client, item, wide, EpisodeArtwork::Still))
                .find_map(|url| self.images.get(&url)?.clone())
                // A tile has another size than a card.
                .or_else(|| self.images.iter().find(|(url, _)| url.contains(&item.id))?.1.clone())
                .map(img)
        };
        let failed = matches!(photos.images.get(&item.id), Some(Photo::Failed));
        let mut stage = div()
            .id("photo")
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .flex()
            .items_center()
            .justify_center()
            .bg(black())
            .text_color(white())
            .on_click(cx.listener(|app, event: &ClickEvent, window, cx| {
                if event.click_count() == 2
                    && let Some(photos) = &mut app.photos
                {
                    let zoom = if photos.zoom > 1. { 1. } else { 2.5 };
                    photos.zoom_to(zoom, event.position(), window.viewport_size());
                }
                app.show_photo_controls(cx);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|app, event: &MouseDownEvent, _, _| {
                    if let Some(photos) = &mut app.photos {
                        photos.drag = Some(event.position);
                    }
                }),
            )
            .on_mouse_move(cx.listener(|app, event: &MouseMoveEvent, _, cx| {
                if let Some(photos) = &mut app.photos {
                    photos.drag = photos.drag.filter(|_| event.pressed_button == Some(MouseButton::Left));
                    if let Some(from) = &mut photos.drag {
                        photos.pan += event.position - *from;
                        *from = event.position;
                    }
                }
                app.show_photo_controls(cx);
            }))
            .on_scroll(cx.listener(|app, event: &ScrollEvent, window, cx| {
                let Some(photos) = &mut app.photos else { return };
                match event.delta {
                    ScrollDelta::Lines(delta) => {
                        let zoom = photos.zoom * 1.08_f32.powf(delta.y.clamp(-3., 3.));
                        photos.zoom_to(zoom, event.position, window.viewport_size());
                    }
                    ScrollDelta::Pixels(delta) if photos.zoom > 1. => photos.pan += delta,
                    ScrollDelta::Pixels(delta) => {
                        if event.touch_phase == TouchPhase::Started {
                            photos.swipe = Some(px(0.));
                        }
                        if let Some(moved) = &mut photos.swipe {
                            *moved += delta.x;
                            let key = if *moved > px(0.) { "left" } else { "right" };
                            if moved.abs() > px(60.) {
                                photos.swipe = None;
                                app.photo_key(key, window, cx);
                            }
                        }
                    }
                }
                cx.notify();
            }))
            .on_pinch(cx.listener(|app, event: &PinchEvent, window, cx| {
                if let Some(photos) = &mut app.photos {
                    let zoom = photos.zoom * (1. + event.delta);
                    photos.zoom_to(zoom, event.position, window.viewport_size());
                    cx.notify();
                }
            }))
            .children(picture.map(|image| {
                image
                    .flex_shrink_0()
                    .relative()
                    .left(photos.pan.x)
                    .top(photos.pan.y)
                    .w(relative(photos.zoom))
                    .h(relative(photos.zoom))
                    .object_fit(ObjectFit::Contain)
            }))
            .when(failed, |d| {
                d.child(div().absolute().child(t!("Could not load this photo")))
            });
        if photos.controls && !is_tv() {
            let control = |key: &'static str, icon: IconName, label: &'static str| {
                div()
                    .id(key)
                    .size_10()
                    .flex_shrink_0()
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|d| d.bg(rgba(0xffffff30)))
                    .child(Icon::new(icon).size_5())
                    .tooltip(move |window, cx| Tooltip::new(label).build(window, cx))
                    .on_click(cx.listener(move |app, _, window, cx| {
                        cx.stop_propagation();
                        app.photo_key(key, window, cx);
                        app.show_photo_controls(cx);
                    }))
            };
            let many = photos.items.len() > 1;
            let favorite = item.user_data.is_favorite;
            stage = stage
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap_3()
                        .p_3()
                        .map(clear_top)
                        .bg(rgba(0x090b10cc))
                        .child(control("escape", IconName::ArrowLeft, t!("Back")))
                        .child(div().flex_1().min_w_0().truncate().text_lg().child(item.name.clone()))
                        .when(many, |d| {
                            let playing = photos.slideshow.is_some();
                            d.child(t!(
                                "%{number} of %{count}",
                                number = photos.index + 1,
                                count = photos.items.len()
                            ))
                            .child(control(
                                "space",
                                if playing { IconName::Pause } else { IconName::Play },
                                if playing {
                                    t!("Pause slideshow")
                                } else {
                                    t!("Play slideshow")
                                },
                            ))
                        })
                        .child(
                            control(
                                "favorite",
                                if favorite { IconName::StarFill } else { IconName::Star },
                                if favorite {
                                    t!("Remove from favorites")
                                } else {
                                    t!("Add to favorites")
                                },
                            )
                            .when(favorite, |d| d.text_color(rgb(0xffcf57))),
                        )
                        .when(can_download(), |d| {
                            d.child(control("download", IconName::Download, t!("Download")))
                        })
                        .child(control("info", IconName::Info, t!("Details")))
                        .when(!cfg!(mobile), |d| {
                            d.child(if window.is_fullscreen() {
                                control("f11", IconName::Minimize, t!("Exit fullscreen"))
                            } else {
                                control("f11", IconName::Maximize, t!("Fullscreen"))
                            })
                        }),
                )
                .when(many, |d| {
                    d.child(
                        control("left", IconName::ChevronLeft, t!("Previous"))
                            .absolute()
                            .left_3()
                            .bg(rgba(0x090b10cc)),
                    )
                    .child(
                        control("right", IconName::ChevronRight, t!("Next"))
                            .absolute()
                            .right_3()
                            .bg(rgba(0x090b10cc)),
                    )
                });
        }
        let viewer = div().absolute().inset_0().occlude().flex().flex_col().child(stage);
        if is_tv() {
            return Some(viewer.child(self.tv_photo(larger, window, cx)).into_any_element());
        }
        Some(
            viewer
                .children(self.media_bar(cx))
                .when(!self.notice.is_empty(), |d| {
                    d.child(
                        div()
                            .id("photo-notice")
                            .px_5()
                            .py_2()
                            .bg(panel(0x202124))
                            .child(self.notice.clone())
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.notice.clear();
                                cx.notify();
                            })),
                    )
                })
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{
        HashMap, Item, ItemsPage, Photos, Point, Task, TimeZone, albums_in, albums_of, aperture, camera, date_taken,
        days_between, exposure, facts, has_photos, point, px, size, taken_in, with_size,
    };
    use crate::browse::{LibraryOptions, tests::serve};
    use serde_json::json;

    fn item(value: serde_json::Value) -> Item {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn a_photo_tells_what_the_camera_has_written() {
        let photo = json!({
            "Type": "Photo", "Name": "IMG_2023", "Path": "/photos/Summer at the Coast/IMG_2023.jpg", "Size": 8_400_000,
            "Width": 6000, "Height": 4000, "CameraMake": "Example", "CameraModel": "Example X100", "FocalLength": 23,
            "ExposureTime": 0.002, "Aperture": 4.970_853, "IsoSpeedRating": 200, "PremiereDate": "2024-06-14T12:00:00Z"
        });
        let rows = |photo: &serde_json::Value| facts(&item(photo.clone()), "%Y-%m-%d", "at that time");
        let expected = [
            ("Name", "IMG_2023.jpg"),
            ("Taken", "2024-06-14, at that time"),
            ("Size", "6000 x 4000, 8.4 MB"),
            ("Camera", "Example X100, 23 mm"),
            ("Exposure", "1/500 s, f/5.6, ISO 200"),
            ("Folder", "Summer at the Coast"),
        ];
        assert_eq!(rows(&photo), expected.map(|(name, value)| (name, value.to_owned())));

        // Some cameras do not write the aperture in this form. A file from Windows has another kind of path.
        let mut part = photo;
        (part["Aperture"], part["Size"]) = (json!(null), json!(300_100));
        part["Path"] = json!("D:\\Photos\\Garden\\IMG_1.jpg");
        let names = |rows: Vec<(&'static str, String)>| rows.into_iter().map(|(_, value)| value).collect::<Vec<_>>();
        let values = names(rows(&part));
        assert_eq!(
            (values[0].as_str(), values[2].as_str()),
            ("IMG_1.jpg", "6000 x 4000, 301 kB")
        );
        assert_eq!((values[4].as_str(), values[5].as_str()), ("1/500 s, ISO 200", "Garden"));
        assert_eq!(
            names(rows(&json!({"Type": "Photo", "Name": "Scan", "FocalLength": 0}))),
            ["Scan"]
        );
        assert!(rows(&json!({"Type": "Movie", "Name": "Film", "Width": 1920, "Height": 1080})).is_empty());
    }

    #[test]
    fn cameras_and_times_are_short() {
        assert_eq!(camera("NIKON CORPORATION", "NIKON D90"), "NIKON D90");
        assert_eq!(camera("Example Imaging", "XB-7"), "Example Imaging XB-7");
        assert_eq!(
            (camera("Example", ""), camera("", "XB-7")),
            ("Example".into(), "XB-7".into())
        );
        assert_eq!(
            [0.0005, 0.016_666_7, 0.25, 0.5, 2., 30.].map(exposure),
            ["1/2000 s", "1/60 s", "1/4 s", "0.5 s", "2 s", "30 s"]
        );
        // As a camera writes f/1.4, f/1.78, f/2 and f/22.
        assert_eq!([0.97, 1.66, 2., 8.92].map(aperture), ["f/1.4", "f/1.8", "f/2", "f/22"]);
    }

    #[test]
    fn a_photo_has_the_time_of_its_camera() {
        let zone = TimeZone::fixed(jiff::tz::offset(-4));
        let photo = |date: &str| item(json!({"Type": "Photo", "PremiereDate": date}));
        // The clock of the camera showed 21:30, and the server is four hours behind UTC.
        let time = taken_in(&photo("2024-06-15T01:30:00.0000000Z"), zone.clone()).unwrap();
        assert_eq!(time.strftime("%Y-%m-%d %H:%M").to_string(), "2024-06-14 21:30");
        assert_eq!(taken_in(&photo("0001-01-01T00:00:00.0000000Z"), zone.clone()), None);
        let film = item(json!({"Type": "Movie", "PremiereDate": "2024-06-15T01:30:00Z"}));
        assert_eq!(taken_in(&film, zone), None);
        assert_eq!(date_taken(&film, "", "%H:%M"), None);
    }

    #[test]
    fn the_days_of_an_album_are_as_short_as_possible() {
        let day = jiff::civil::date;
        let between = |first, last, format| days_between(first, last, format);
        let (first, last) = (day(2024, 6, 14), day(2024, 6, 29));
        assert_eq!(between(first, last, ""), "June 14 to 29, 2024");
        assert_eq!(between(first, first, ""), "June 14, 2024");
        assert_eq!(between(first, day(2024, 7, 2), ""), "June 14, 2024 to July 2, 2024");
        assert_eq!(between(day(2023, 6, 14), last, "%Y"), "June 14, 2023 to June 29, 2024");
        assert_eq!(between(first, last, "%d/%m/%Y"), "14/06/2024 to 29/06/2024");
    }

    #[test]
    fn a_library_says_how_many_albums_it_starts_with() {
        let page = |kinds: &str, total: usize| {
            let kind = |letter: char| match letter {
                'a' => json!({"Type": "PhotoAlbum", "IsFolder": true}),
                'f' => json!({"Type": "Folder", "IsFolder": true}),
                'v' => json!({"Type": "Video"}),
                _ => json!({"Type": "Photo"}),
            };
            let items: Vec<_> = kinds.chars().map(kind).collect();
            serde_json::from_value::<ItemsPage>(json!({"Items": items, "TotalRecordCount": total})).unwrap()
        };
        // The server has 130 folders and as many photos as `photos` says for one level and for all of them.
        let ask = |start: usize, page: &ItemsPage, photos: [usize; 2]| {
            let (seen, asked) = flume::unbounded();
            let client = serve(move |line, _| {
                let count = match line {
                    line if line.contains("filters=IsFolder") => 130,
                    line if line.contains("recursive=true") => photos[1],
                    _ => photos[0],
                };
                let _ = seen.send(());
                ("200 OK", json!({"Items": [], "TotalRecordCount": count}).to_string())
            });
            let query = LibraryOptions::default().query_with_albums("photos", start, true);
            assert_eq!(query.sort_by, ["IsFolder", "SortName"]);
            let (albums, has_photos) = albums_of(&client, &query, page).unwrap();
            (has_photos.then_some(albums), asked.try_iter().count())
        };
        // The part says it itself.
        assert_eq!(ask(0, &page("aafpp", 300), [9, 9]), (Some(3), 0));
        assert_eq!(ask(0, &page("ppp", 3), [9, 9]), (Some(0), 0));
        assert_eq!(ask(100, &page("aap", 300), [9, 9]), (Some(102), 0));
        assert_eq!(ask(0, &page("aaa", 3), [9, 9]), (Some(3), 0));
        // The albums end before or after it.
        assert_eq!(ask(200, &page("ppp", 300), [9, 9]), (Some(130), 1));
        assert_eq!(ask(0, &page("aaa", 300), [9, 9]), (Some(130), 1));
        // A library with videos only keeps its form, and one with a folder for every year has photos below them.
        assert_eq!(ask(0, &page("fvv", 3), [0, 5]), (None, 1));
        assert_eq!(ask(0, &page("fvv", 200), [4, 5]), (Some(1), 1));
        assert_eq!(ask(0, &page("fff", 3), [0, 5]), (Some(3), 2));
        assert_eq!(ask(0, &page("fff", 3), [0, 0]), (None, 2));
        assert_eq!(ask(0, &page("", 0), [0, 0]), (None, 0));
        assert_eq!(albums_in(&page("fvv", 3).items), None);
    }

    #[test]
    fn a_library_knows_about_photos_that_come_later() {
        // How many the server has, and how often it is asked.
        let ask = |kinds: &[&str], total: usize, count: Option<usize>| {
            let (seen, asked) = flume::unbounded();
            let client = serve(move |line, _| {
                let _ = seen.send(line.to_owned());
                match count {
                    Some(count) => ("200 OK", json!({"Items": [], "TotalRecordCount": count}).to_string()),
                    None => ("500 Internal Server Error", String::new()),
                }
            });
            let items: Vec<_> = kinds.iter().map(|kind| json!({"Type": kind})).collect();
            let page = serde_json::from_value(json!({"Items": items, "TotalRecordCount": total})).unwrap();
            let query = LibraryOptions::default().query("films", 0);
            let has_photos = has_photos(&client, &query, &page);
            let asked: Vec<_> = asked.try_iter().collect();
            assert!(
                asked
                    .iter()
                    .all(|line| line.contains("Photo") && line.contains("limit=0"))
            );
            (has_photos, asked.len())
        };
        assert_eq!(ask(&["Video"; 100], 130, Some(30)), (true, 1));
        assert_eq!(ask(&["Video"; 100], 130, Some(0)), (false, 1));
        assert_eq!(ask(&["Video"; 100], 130, None), (false, 1));
        // The part says it itself.
        assert_eq!(ask(&["Video", "Photo"], 130, Some(30)), (true, 0));
        assert_eq!(ask(&["Video", "Video"], 2, Some(30)), (false, 0));
        assert_eq!(ask(&[], 0, Some(30)), (false, 0));
    }

    #[test]
    fn the_size_of_the_file_comes_from_the_file() {
        let client = serve(|line, _| match line {
            line if line.contains("/File") => ("200 OK", "x".repeat(1200)),
            _ => ("404 Not Found", String::new()),
        });
        let photo = with_size(&client, item(json!({"Id": "one", "Type": "Photo", "Name": "One"})));
        assert_eq!(facts(&photo, "", "")[1], ("Size", "2 kB".into()));
    }

    #[test]
    fn a_remote_makes_a_photo_larger_and_moves_it() {
        let photo = item(json!({"Id": "one", "Type": "Photo"}));
        let mut photos = Photos {
            items: vec![photo],
            index: 0,
            images: HashMap::new(),
            zoom: 1.,
            pan: Point::default(),
            drag: None,
            swipe: None,
            controls: true,
            hide: Task::ready(()),
            slideshow: None,
            _rest: Task::ready(()),
            fullscreen: false,
            phone: Default::default(),
            tv: Default::default(),
        };
        let view = size(px(1800.), px(900.));
        let mut press = |key: &str| {
            photos.move_larger(key, view);
            (photos.zoom, photos.pan)
        };
        assert_eq!(press("enter"), (2., Point::default()));
        // What is at the right side comes into the middle.
        assert_eq!(press("right"), (2., point(px(-600.), px(0.))));
        assert_eq!(press("up"), (2., point(px(-600.), px(300.))));
        // The middle of the screen stays where it is.
        assert_eq!(press("enter"), (4., point(px(-1200.), px(600.))));
        assert_eq!(press("enter").0, 8.);
        assert_eq!(press("enter"), (1., Point::default()));
        press("enter");
        assert_eq!(press("escape"), (1., Point::default()));
    }
}
