//! The pages that change a title: identify, images, subtitles and lyrics. The searches and what they find are the ones
//! of `src/tv/edit.rs`, and the orders are in `images.rs`, `subtitles.rs`, `lyrics.rs` and `manage.rs`.

use super::{
    PhonePage, Screen,
    dialog::Parts,
    form::{Lines, Listed, Paper, Part, Row, Save, Start, act},
    frame::{Line, Sheet},
    parts::{Entry, Kind, Look, words},
    sheet::{phone_head, shown},
};
use crate::{
    Desktop,
    browse::Page,
    images::{self, KINDS},
    subtitles,
    tv::{
        Shape,
        edit::{self, file_name, file_of, found_lyrics, found_subtitles, kind_name, own_subtitles, size_of, typed},
    },
};
use gpui_kit::{assets::IconName, component::Icon, prelude::*, *};
use jfc_text::{plural, t};
use serde_json::Value;
use std::rc::Rc;

/// The least width of a picture, and the space below it for its size and its dots, in dp.
const PICTURE: f32 = 140.;
const BELOW: f32 = 48.;
/// The space beside the pictures, in dp. The lines of these pages have the same.
const MARGIN: f32 = 16.;
/// The poster of a result, in dp.
const POSTER: [f32; 2] = [48., 72.];
/// More pictures are asked for when less than this many rows are left.
const LEFT: usize = 3;

/// How many pictures stand next to each other, and how wide they are, in dp.
fn columns(width: f32, margin: f32, gap: f32) -> (usize, f32) {
    let room = width - 2. * margin;
    let count = (((room + gap) / (PICTURE + gap)) as usize).max(2);
    (count, (room - gap * (count - 1) as f32) / count as f32)
}

/// All kinds of images. The providers have only some of them, and a file can be of every kind.
fn all_kinds(title: &str) -> Vec<(Value, String)> {
    let kinds = KINDS.iter().enumerate();
    let kinds = kinds.map(|(n, (kind, _))| (Value::from(format!("{kind:?}")), kind_name(n, title).to_owned()));
    kinds.collect()
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

impl Desktop {
    /// The page for one of these pages, with what the page of the title says when it is not here.
    pub(super) fn phone_edit(&mut self, screen: &Screen, window: &mut Window, cx: &mut Context<Self>) -> PhonePage {
        let look = &self.phone_look();
        let data = &self.content.server_data;
        let name = text(&data["Item"], "Name").to_owned();
        let title = match self.page {
            Page::Identify(_) => t!("Identify"),
            Page::Images(_) => t!("Images"),
            Page::Subtitles(_) => t!("Subtitles"),
            _ => t!("Lyrics"),
        };
        let mut line = Line {
            second: name.into(),
            ..Line::new(title)
        };
        if data.is_null() {
            let parts = self.phone_not_here(look, screen, cx);
            return self.phone_lines_page(line, parts, look, screen);
        }
        if matches!(self.page, Page::Identify(_)) {
            return self.phone_identify(line, look, screen, window, cx);
        }
        if matches!(self.page, Page::Lyrics(_)) && !self.tv_owned().is_empty() {
            let delete = act(|app, _, cx| app.phone_ask_delete(0, cx));
            let delete = self.phone_row_button("delete", IconName::Trash, t!("Delete lyrics"), delete, screen, cx);
            line.buttons.push(delete);
        }
        let (name, find) = match self.page {
            Page::Images(_) => (t!("Add image"), act(|app, _, cx| app.phone_open_found(cx))),
            Page::Subtitles(_) => (t!("Add subtitles"), act(|app, _, cx| app.phone_open_found(cx))),
            _ => (t!("Add lyrics"), act(|app, _, cx| app.phone_open_found(cx))),
        };
        line.buttons
            .push(self.phone_row_button("add", IconName::Plus, name, find, screen, cx));
        let parts = match self.page {
            Page::Images(_) => self.phone_images(look, screen, window, cx),
            Page::Subtitles(_) => self.phone_subtitles(look, screen, cx),
            _ => self.phone_lyrics_of(look, screen),
        };
        self.phone_lines_page(line, parts, look, screen)
    }

    /// How wide a picture has to be for a card, in steps so that a turn of the phone does not load all of them again.
    fn phone_pixels(width: Pixels, window: &Window) -> u32 {
        (f32::from(width) * window.scale_factor() / 80.).ceil() as u32 * 80
    }

    /// The pictures that the title has, below the names of their kinds.
    fn phone_images(&self, look: &Look, screen: &Screen, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let side = |side: f32| screen.dp(side);
        let data = &self.content.server_data;
        let id = self.tv_edit_id();
        let title = self.tv_edit_kind();
        let page = screen.page().size.width / screen.dp(1.);
        let (count, width) = columns(page, MARGIN, screen.gap());
        let pixels = Self::phone_pixels(side(width), window);
        let mut parts = Vec::new();
        for (n, (kind, _)) in KINDS.iter().enumerate() {
            let own = format!("{kind:?}");
            let images = list(&data["Images"])
                .iter()
                .filter(|image| image["ImageType"] == own.as_str());
            let images: Vec<_> = images.collect();
            if images.is_empty() {
                continue;
            }
            parts.push(self.phone_form_title(kind_name(n, title), None, look, screen));
            let shape = edit::shape(*kind, title);
            let many = images.len();
            let cards = images.into_iter().enumerate().map(|(at, image)| {
                let url = self.own_image(&id, *kind, image, pixels);
                let picture = self.phone_whole_picture(url, shape, width, look, screen);
                let name = match many {
                    1 => kind_name(n, title).to_owned(),
                    many => t!(
                        "%{name} %{number} of %{count}",
                        name = kind_name(n, title),
                        number = at + 1,
                        count = many
                    ),
                };
                let open = act(move |app, _, cx| app.phone_open_image(n, at, cx));
                let dots = self.phone_row_dots(&name, open.clone(), screen, cx);
                let below = div().h(side(BELOW)).pl(side(2.)).flex().items_center();
                let size = words(side(13.), 1.35)
                    .flex_1()
                    .min_w_0()
                    .text_color(look.low())
                    .child(size_of(image));
                div()
                    .id((SharedString::from(own.clone()), at))
                    .w(side(width))
                    .child(
                        div()
                            .id("open")
                            .role(Role::Button)
                            .aria_label(name)
                            .cursor_pointer()
                            .child(picture)
                            .on_click(cx.listener(move |app, _, window, cx| open(app, window, cx))),
                    )
                    .child(below.child(size).child(dots))
            });
            let grid = div().px(side(MARGIN)).grid().grid_cols(count as u16);
            parts.push(grid.gap_x(side(screen.gap())).children(cards).into_any_element());
        }
        if parts.is_empty() {
            parts.push(self.phone_form_note(t!("No images"), look, screen));
        }
        parts
    }

    /// A picture that is shown as a whole, on a ground of the shape that its kind has.
    fn phone_whole_picture(&self, url: Option<String>, shape: Shape, width: f32, look: &Look, screen: &Screen) -> Div {
        let picture = url.and_then(|url| self.artwork(url));
        let picture = picture.map(|picture| img(picture).size_full().object_fit(ObjectFit::Contain));
        self.phone_picture_ground(shape, width, look, screen).children(picture)
    }

    fn phone_picture_ground(&self, shape: Shape, width: f32, look: &Look, screen: &Screen) -> Div {
        let height = shape.height(width);
        let ground = div()
            .w(screen.dp(width))
            .h(screen.dp(height))
            .rounded(screen.dp(8.))
            .overflow_hidden();
        ground.bg(look.ink.opacity(0.08))
    }

    /// What can be done with an image of the title.
    fn phone_open_image(&mut self, kind: usize, at: usize, cx: &mut Context<Self>) {
        let make = move |app: &Self| {
            let own = format!("{:?}", KINDS[kind].0);
            let images = list(&app.content.server_data["Images"]).iter();
            let images: Vec<_> = images.filter(|image| image["ImageType"] == own.as_str()).collect();
            let image = images.get(at)?;
            let mut parts = vec![Part::Fact(t!("Size").into(), size_of(image).into())];
            let move_to = |name: &'static str, icon, to: usize| {
                Part::Do(Entry::new(icon, name, move |app: &mut Self, _, cx| {
                    if app.phone_is_free() {
                        let id = app.tv_edit_id();
                        app.move_backdrop(&id, at as u64, to as u64, cx);
                    }
                }))
            };
            if own == "Backdrop" {
                parts.extend((at > 0).then(|| move_to(t!("Move left"), IconName::ArrowLeft, at - 1)));
                let is_last = at + 1 >= images.len();
                parts.extend((!is_last).then(|| move_to(t!("Move right"), IconName::ArrowRight, at + 1)));
            }
            parts.push(Part::Do(Entry::new(
                IconName::Trash,
                t!("Delete"),
                move |app: &mut Self, _, cx| {
                    let before = app.tv_image_kind();
                    app.content
                        .admin_edits
                        .insert("Type".into(), format!("{:?}", KINDS[kind].0).into());
                    if before != kind && app.content.server_data.get("RemoteImages").is_some() {
                        // What was found is of another kind.
                        app.stop_loading();
                        app.next = None;
                        app.content.server_data["RemoteImages"] = Value::Null;
                        app.content.admin_edits.remove("Provider");
                    }
                    app.phone_ask_delete(at, cx);
                },
            )));
            Some(Listed {
                name: kind_name(kind, app.tv_edit_kind()).into(),
                parts,
            })
        };
        self.phone_open_lines(make, cx);
    }

    /// Asks before something of the title goes: one of the images of the open kind, subtitles, or the lyrics.
    fn phone_ask_delete(&mut self, at: usize, cx: &mut Context<Self>) {
        let [title, keep, text] = match self.page {
            Page::Images(_) => [t!("Delete this image?"), t!("Keep it"), ""],
            Page::Subtitles(_) => [t!("Delete these subtitles?"), t!("Keep them"), ""],
            _ => [
                t!("Delete these lyrics?"),
                t!("Keep them"),
                t!("The file on the server is deleted too."),
            ],
        };
        let owned = self.tv_owned();
        let file = owned.get(at).and_then(|own| file_of(own)).map(file_name);
        let text = match file {
            Some(file) => t!("The server deletes the file %{name}.", name = file),
            None => text.to_owned(),
        };
        let words = [title.to_owned(), text, keep.to_owned(), t!("Delete").to_owned()];
        let run = act(move |app, _, cx| {
            if app.phone_is_free() {
                app.tv_delete_own(at, cx);
            }
        });
        self.phone_ask(words, run, cx);
    }

    /// Whether nothing is on its way to the server. Another order would be lost.
    pub(crate) fn phone_is_free(&mut self) -> bool {
        if self.loading {
            self.notice = t!("The server is still busy. Try again in a moment.").into();
        }
        !self.loading
    }

    fn phone_subtitles(&self, look: &Look, screen: &Screen, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let kind = self.tv_edit_kind();
        let can_delete = self.policy.is_administrator;
        let rows = self.tv_owned().into_iter().enumerate().map(|(n, stream)| {
            let own = own_subtitles(stream, kind, can_delete);
            let has_delete = can_delete && file_of(stream).is_some();
            let delete = has_delete.then(|| {
                let run = act(move |app, _, cx| app.phone_ask_delete(n, cx));
                let name = t!("Delete %{title}", title = own.name);
                self.phone_row_button("delete", IconName::Trash, name, run, screen, cx)
            });
            let row = Row {
                name: own.name.into(),
                third: own.about.into(),
                end: delete.into_iter().collect(),
                ..Default::default()
            };
            self.phone_row(("subtitles", n), row, look, screen, cx)
        });
        let rows: Vec<_> = rows.collect();
        if rows.is_empty() {
            return vec![self.phone_form_note(t!("No subtitles"), look, screen)];
        }
        rows
    }

    /// The lyrics that the server has, with the times that they are synced to.
    fn phone_lyrics_of(&self, look: &Look, screen: &Screen) -> Vec<AnyElement> {
        let side = |side: f32| screen.dp(side);
        let own = &self.content.server_data["Lyrics"];
        let lines = list(&own["Lyrics"]);
        let mut parts = Vec::new();
        if own["OldInUse"] == true {
            let note = t!("The old lyrics are still in use. Delete them to use the new ones.");
            parts.push(self.phone_form_note(note, look, screen));
        }
        if lines.is_empty() {
            parts.push(self.phone_form_note(t!("No lyrics"), look, screen));
        }
        parts.extend(lines.iter().map(|line| {
            let time = line["Start"].as_i64().map(|start| {
                let time = crate::player::timestamp(start as f64 / 1e7);
                div().w(side(56.)).flex_none().text_color(look.low()).child(time)
            });
            let words = div().flex_1().min_w_0().child(text(line, "Text").to_owned());
            let line = div()
                .px(side(16.))
                .py(side(4.))
                .flex()
                .text_size(side(15.))
                .line_height(side(21.));
            line.min_h(side(29.)).children(time).child(words).into_any_element()
        }));
        parts
    }

    /// Opens what the providers have, and searches for it if nothing is here yet.
    fn phone_open_found(&mut self, cx: &mut Context<Self>) {
        let data = &self.content.server_data;
        let has_found = ["Found", "RemoteImages"]
            .iter()
            .any(|key| data.get(key).is_some_and(|found| !found.is_null()));
        if !has_found {
            self.tv_search_edit(cx);
        }
        self.phone_open_paper(Paper::Found, cx);
    }

    /// Asks the providers with another value for one of the choices.
    fn phone_search_with(&mut self, key: &'static str, value: Value, cx: &mut Context<Self>) {
        self.content.admin_edits.insert(key.into(), value);
        if key == "Type" {
            self.content.admin_edits.remove("Provider");
        }
        self.phone.list = ScrollHandle::new();
        self.tv_search_edit(cx);
    }

    /// A list over the open one, whose choice starts a new search.
    fn phone_open_search_picks(
        &mut self,
        name: &'static str,
        key: &'static str,
        picks: Vec<(Value, String)>,
        current: Value,
        cx: &mut Context<Self>,
    ) {
        let picks = picks.into_iter().map(|(value, name)| {
            let is_on = value == current;
            let choose = act(move |app: &mut Self, _, cx| {
                if !is_on {
                    app.phone_search_with(key, value.clone(), cx);
                }
            });
            (name, is_on, choose)
        });
        let picks = picks.collect();
        self.phone_open_picks(name, picks, cx);
    }

    /// The choices of the search for images or subtitles.
    fn phone_found_choices(&self) -> Vec<Part> {
        let edits = &self.content.admin_edits;
        match self.page {
            Page::Images(_) => {
                let title = self.tv_edit_kind();
                let open = self.tv_image_kind();
                let all = all_kinds(title);
                let now = Value::from(format!("{:?}", KINDS[open].0));
                let mut parts = vec![Part::Open(
                    t!("Type").into(),
                    kind_name(open, title).into(),
                    act(move |app, _, cx| {
                        app.phone_open_search_picks(t!("Type"), "Type", all.clone(), now.clone(), cx)
                    }),
                )];
                let providers: Vec<_> = self.tv_image_providers().into_iter().map(str::to_owned).collect();
                if providers.len() > 1 {
                    let now = typed(edits.get("Provider"));
                    let shown = if now.is_empty() {
                        t!("All providers").to_owned()
                    } else {
                        now.clone()
                    };
                    let open = act(move |app, _, cx| {
                        let all = (Value::from(""), t!("All providers").to_owned());
                        let others = providers.iter().map(|name| (Value::from(name.as_str()), name.clone()));
                        let picks = [all].into_iter().chain(others).collect();
                        app.phone_open_search_picks(t!("Provider"), "Provider", picks, now.as_str().into(), cx);
                    });
                    parts.push(Part::Open(t!("Provider").into(), shown.into(), open));
                }
                if !self.tv_image_providers().is_empty() {
                    let is_all = edits.get("AllLanguages") == Some(&Value::Bool(true));
                    let turn = act(move |app, _, cx| app.phone_search_with("AllLanguages", (!is_all).into(), cx));
                    parts.push(Part::Switch(t!("All languages").into(), is_all, turn));
                }
                parts
            }
            Page::Subtitles(_) => vec![self.phone_language_part()],
            _ => Vec::new(),
        }
    }

    /// The language of the subtitles that somebody searches or sends.
    fn phone_language_part(&self) -> Part {
        let code = typed(self.content.admin_edits.get("Language"));
        let cultures = &self.content.server_data["Cultures"];
        let name = subtitles::languages(cultures).find(|(own, _)| *own == code);
        let name = name.map_or_else(|| code.clone(), |(_, name)| name.to_owned());
        let open = act(move |app, _, cx| {
            let known = subtitles::languages(&app.content.server_data["Cultures"]);
            let picks = known.map(|(own, name)| (Value::from(own), name.to_owned())).collect();
            app.phone_open_search_picks(t!("Language"), "Language", picks, code.as_str().into(), cx);
        });
        Part::Open(t!("Language").into(), name.into(), open)
    }

    /// Sends a file of this device to the server. Subtitles have some more to say about it first.
    fn phone_upload(&mut self, cx: &mut Context<Self>) {
        let id = self.tv_edit_id();
        match self.page {
            Page::Images(_) => {
                let kind = format!("{:?}", KINDS[self.tv_image_kind()].0);
                self.phone.sheet = None;
                self.upload_image(&id, kind, cx);
            }
            Page::Lyrics(_) => {
                self.phone.sheet = None;
                self.upload_lyrics(&id, cx);
            }
            _ => {
                let make = |app: &Self| {
                    let edits = &app.content.admin_edits;
                    let marks = [
                        ("Forced", t!("Forced")),
                        ("HearingImpaired", t!("For the hearing impaired")),
                    ];
                    let marks = marks.map(|(key, name)| {
                        let is_on = edits.get(key) == Some(&Value::Bool(true));
                        let turn = act(move |app, _, _| {
                            app.content.admin_edits.insert(key.into(), (!is_on).into());
                        });
                        Part::Switch(name.into(), is_on, turn)
                    });
                    let note = Part::Note(t!("An SRT, VTT, ASS, SSA or SUB file.").into());
                    Some(Listed {
                        name: t!("Upload").into(),
                        parts: [app.phone_language_part()]
                            .into_iter()
                            .chain(marks)
                            .chain([note])
                            .collect(),
                    })
                };
                let choose = act(|app, _, cx| {
                    let (id, language) = (app.tv_edit_id(), typed(app.content.admin_edits.get("Language")));
                    app.upload_subtitles(&id, language, cx);
                });
                let lines = Lines {
                    back: Some(Paper::Found),
                    make: Box::new(make),
                    foot: Some((t!("Choose subtitles").into(), choose)),
                };
                self.phone_open_paper(Paper::Lines(Rc::new(lines)), cx);
            }
        }
    }

    /// The file that the user has picked is on its way to the server.
    pub(crate) fn phone_sends_file(&mut self) {
        let (starts, ends) = match self.page {
            Page::Images(_) => (t!("The server gets the image."), t!("The image is in use now.")),
            Page::Subtitles(_) => (
                t!("The server gets the subtitles."),
                t!("The server has the subtitles now."),
            ),
            _ => (t!("The server gets the lyrics."), t!("The server has the lyrics now.")),
        };
        self.tell(starts);
        self.tv_say_when_saved(ends);
    }

    /// Takes one of the entries that the providers have. The server loads it.
    fn phone_take_found(&mut self, at: usize, cx: &mut Context<Self>) {
        if self.phone_is_free() {
            self.phone.sheet = None;
            self.tv_take_entry(at, cx);
        }
    }

    /// The sheet with what the providers have.
    pub(super) fn phone_found(&self, screen: &Screen, cx: &mut Context<Self>) -> Parts {
        let name = match self.page {
            Page::Images(_) => t!("Add image"),
            Page::Subtitles(_) => t!("Add subtitles"),
            _ => t!("Add lyrics"),
        };
        let upload = self.phone_sheet_button("upload", t!("Upload"), IconName::FileUp, screen);
        let upload = upload.on_click(cx.listener(|app, _, _, cx| {
            if app.phone_is_free() {
                app.phone_upload(cx);
            }
            cx.notify();
        }));
        let head = phone_head(screen, name.into(), None, vec![upload]);
        let mut lines = self.phone_paper_parts(self.phone_found_choices(), None, screen, cx);
        let found = self.tv_found();
        if found.is_empty() {
            let has_none = matches!(self.page, Page::Images(_)) && self.tv_image_providers().is_empty();
            let state = if has_none {
                t!("No images found")
            } else {
                self.tv_found_state()
            };
            lines.push(self.phone_note(state, screen));
            return (head, lines);
        }
        if matches!(self.page, Page::Images(_)) {
            lines.extend(self.phone_found_images(screen, cx));
            return (head, lines);
        }
        let side = |side: f32| screen.dp(side);
        for (n, entry) in found.iter().enumerate() {
            let entry = match self.page {
                Page::Subtitles(_) => found_subtitles(entry),
                _ => found_lyrics(entry),
            };
            let about = [entry.about, entry.value].into_iter().filter(|text| !text.is_empty());
            let about = about.collect::<Vec<_>>().join(", ");
            let label = format!("{}, {about}", entry.name);
            let name = div()
                .font_weight(FontWeight::MEDIUM)
                .line_clamp(2)
                .text_ellipsis()
                .child(entry.name);
            let about = div()
                .text_size(side(13.))
                .line_height(side(17.6))
                .opacity(0.6)
                .child(about);
            let line = div()
                .id(("found", n))
                .role(Role::Button)
                .aria_label(label)
                .flex_none()
                .min_h(side(56.))
                .px(side(16.))
                .py(side(8.))
                .flex()
                .items_center()
                .gap(side(16.))
                .text_size(side(15.))
                .line_height(side(20.))
                .cursor_pointer()
                .child(div().flex_1().min_w_0().child(name).child(about))
                .child(
                    div()
                        .flex_none()
                        .opacity(0.8)
                        .child(Icon::new(IconName::Download).size(side(20.))),
                )
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.phone_take_found(n, cx);
                    cx.notify();
                }));
            lines.push(line.into_any_element());
        }
        (head, lines)
    }

    /// The pictures of the open sheet: how many stand next to each other, their width and height in dp, and the ones
    /// that are close to its part on the screen.
    fn phone_found_view(&self, screen: &Screen) -> (usize, [f32; 2], std::ops::Range<usize>) {
        let area = self.phone.list.bounds().size;
        let width = if area.width > px(0.) {
            area.width
        } else {
            screen.size.width
        };
        let (count, width) = columns(width / screen.dp(1.), MARGIN, 10.);
        let shape = edit::shape(KINDS[self.tv_image_kind()].0, self.tv_edit_kind());
        let height = shape.height(width) + BELOW;
        let rows = self.tv_found().len().div_ceil(count);
        let window = area.height.max(screen.size.height / 2.);
        let near = shown(-self.phone.list.offset().y, window, screen.dp(height), rows);
        (count, [width, height], near.start * count..near.end * count)
    }

    fn phone_found_images(&self, screen: &Screen, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let side = |side: f32| screen.dp(side);
        let look = &Look {
            ink: white(),
            ..self.phone_look()
        };
        let found = self.tv_found();
        let (count, [width, height], near) = self.phone_found_view(screen);
        let shape = edit::shape(KINDS[self.tv_image_kind()].0, self.tv_edit_kind());
        let rows = found.chunks(count).enumerate().map(|(row, images)| {
            let line = div().flex_none().h(side(height)).px(side(16.)).flex().gap(side(10.));
            if !near.contains(&(row * count)) {
                return line.into_any_element();
            }
            let cards = images.iter().enumerate().map(|(n, image)| {
                let at = row * count + n;
                let url = images::preview(image).unwrap_or_default();
                // The large one is only asked for. What is drawn is a small copy of it.
                let _ = self.artwork(url.clone());
                let picture = self.tv_small_picture(&url);
                let picture = picture.map(|picture| img(picture).size_full().object_fit(ObjectFit::Contain));
                let about = [text(image, "ProviderName"), text(image, "Language")];
                let about = about
                    .into_iter()
                    .filter(|text| !text.is_empty())
                    .collect::<Vec<_>>()
                    .join(", ");
                let size = size_of(image);
                div()
                    .id(("image", at))
                    .role(Role::Button)
                    .aria_label(format!("{size}, {about}"))
                    .w(side(width))
                    .cursor_pointer()
                    .child(self.phone_picture_ground(shape, width, look, screen).children(picture))
                    .child(words(side(13.), 1.35).mt(side(5.)).child(size))
                    .child(words(side(12.), 1.35).opacity(0.6).child(about))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.phone_take_found(at, cx);
                        cx.notify();
                    }))
            });
            line.children(cards).into_any_element()
        });
        let rows: Vec<_> = rows.collect();
        let more = self.next_images().map(|_| self.phone_note(t!("Loading..."), screen));
        let top = div().flex_none().h(side(8.)).into_any_element();
        [top].into_iter().chain(rows).chain(more).collect()
    }

    /// Makes the pictures of the providers small that are close, and loads more when the list comes to its end.
    pub(super) fn phone_follow_found(&mut self, window: &Window, cx: &mut Context<Self>) {
        let is_open = matches!(self.phone.sheet, Some(Sheet::Paper(Paper::Found)));
        if !is_open || !matches!(self.page, Page::Images(_)) || self.tv_found().is_empty() {
            return;
        }
        let screen = self.phone_screen(window);
        let (count, [width, _], near) = self.phone_found_view(&screen);
        let urls = self.tv_found().iter().skip(near.start).take(near.len());
        let urls: Vec<_> = urls.filter_map(images::preview).collect();
        self.tv_shrink(urls, Self::phone_pixels(screen.dp(width), window), cx);
        let Some(start) = self.next_images() else { return };
        if near.end + LEFT * count < self.tv_found().len() {
            return;
        }
        match self.take_next(start) {
            Some(part) => {
                self.tv_join_images(part, start);
                cx.notify();
            }
            None => self.load_part(cx),
        }
    }

    /// The search for another title: its name, its year and its numbers, and what was found below them.
    fn phone_identify(
        &mut self,
        line: Line,
        look: &Look,
        screen: &Screen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PhonePage {
        self.phone_start_form(false);
        let fields = self.tv_edit_fields();
        let mut parts = Vec::new();
        let is_open = self.phone.form.has_more;
        for (key, name) in &fields {
            let is_number = key.starts_with("id-");
            if is_number && !is_open {
                continue;
            }
            let start = || Start {
                text: typed(self.content.admin_edits.get(key)),
                ..Default::default()
            };
            let start = start();
            let field = self.phone_field_of(key, || start, window, cx);
            let name = if is_number {
                t!("%{provider} ID", provider = name)
            } else {
                name.clone()
            };
            let names = [name.into(), SharedString::default()];
            parts.push(self.phone_form_field(names, &field, look, screen, window, cx));
        }
        if !is_open && fields.iter().any(|(key, _)| key.starts_with("id-")) {
            let open = act(|app, _, _| app.phone.form.has_more = true);
            let line = super::form::FormLine::new(t!("Search with an ID"), super::form::Right::Arrow, Some(open));
            let line = line.about(t!("The number that a provider has for the title."));
            parts.push(self.phone_form_line("numbers", line, look, screen, cx));
        }
        let found = self.tv_found();
        if found.is_empty() {
            parts.push(self.phone_form_note(self.tv_found_state(), look, screen));
        } else {
            let count = plural!("%{count} result", "%{count} results", count = found.len());
            parts.push(self.phone_form_title(count, None, look, screen));
        }
        for (n, result) in found.iter().enumerate() {
            let own = |key: &str| text(result, key);
            let year = result["ProductionYear"].as_i64().map(|year| year.to_string());
            let about = [year.unwrap_or_default(), own("SearchProviderName").to_owned()].into_iter();
            let about = about.filter(|text| !text.is_empty()).collect::<Vec<_>>().join(", ");
            let url = Some(own("ImageUrl").to_owned()).filter(|url| !url.is_empty());
            let picture = url.and_then(|url| self.artwork(url));
            let picture = picture.map(|picture| img(picture).size_full().object_fit(ObjectFit::Cover));
            let poster = div().flex_none().w(screen.dp(POSTER[0])).h(screen.dp(POSTER[1]));
            let poster = poster
                .rounded(screen.dp(6.))
                .overflow_hidden()
                .bg(look.ink.opacity(0.08));
            let row = Row {
                lead: Some(poster.children(picture).into_any_element()),
                name: own("Name").to_owned().into(),
                second: about.into(),
                third: own("Overview").to_owned().into(),
                open: Some(act(move |app, _, cx| app.phone_open_result(n, cx))),
                ..Default::default()
            };
            parts.push(self.phone_row(("result", n), row, look, screen, cx));
        }
        let search = Save {
            name: t!("Search").into(),
            kind: Kind::Main,
            run: act(|app, window, cx| {
                for (key, _) in app.tv_edit_fields() {
                    if let Some((_, text)) = app.phone_text_of(&key, cx) {
                        app.content.admin_edits.insert(key, text.trim().into());
                    }
                }
                app.focus.focus(window, cx);
                app.tv_search_edit(cx);
            }),
        };
        self.phone_form_page(line, parts, Some(search), look, screen, cx)
    }

    /// Asks whether a result is the title, and whether its images come too.
    fn phone_open_result(&mut self, n: usize, cx: &mut Context<Self>) {
        let make = move |app: &Self| {
            let result = app.tv_found().get(n)?;
            let year = result["ProductionYear"].as_i64();
            let name = text(result, "Name");
            let name = year.map_or_else(|| name.to_owned(), |year| format!("{name}, {year}"));
            let note = match app.tv_edit_kind() {
                "Movie" => t!("The server takes the texts of this one for the film."),
                "Series" => t!("The server takes the texts of this one for the show."),
                _ => t!("The server takes the texts of this one for the title."),
            };
            let has_images = app.content.admin_edits.get("Images") != Some(&Value::Bool(false));
            let turn = act(move |app, _, _| {
                app.content.admin_edits.insert("Images".into(), (!has_images).into());
            });
            let images = Part::Switch(t!("Replace the images too").into(), has_images, turn);
            let about = text(result, "Overview");
            let about = (!about.is_empty()).then(|| Part::Note(about.to_owned().into()));
            Some(Listed {
                name: name.into(),
                parts: about.into_iter().chain([Part::Note(note.into()), images]).collect(),
            })
        };
        let take = act(move |app, _, cx| {
            let Some(result) = app.tv_found().get(n).cloned() else {
                return;
            };
            let images = app.content.admin_edits.get("Images") != Some(&Value::Bool(false));
            let (id, name) = (
                app.tv_edit_id(),
                text(&app.content.server_data["Item"], "Name").to_owned(),
            );
            app.back(cx);
            app.apply_identity(id, &name, result, images, cx);
        });
        let lines = Lines {
            back: None,
            make: Box::new(make),
            foot: Some((t!("Use this one").into(), take)),
        };
        self.phone_open_paper(Paper::Lines(Rc::new(lines)), cx);
    }
}

#[cfg(test)]
mod tests {
    use super::{all_kinds, columns};

    #[test]
    fn a_file_can_be_of_every_kind_of_image() {
        // No provider has a banner for a playlist.
        let kinds = all_kinds("Playlist");
        assert_eq!(kinds.len(), 10);
        for kind in ["Primary", "Banner", "Art", "Disc"] {
            assert!(kinds.iter().any(|(own, _)| own == kind), "{kind}");
        }
    }

    #[test]
    fn two_pictures_stand_next_to_each_other_on_a_phone() {
        assert_eq!(columns(360., 16., 10.), (2, 159.));
        // A sheet beside a page, a phone on its side, and a tablet.
        assert_eq!(columns(340., 16., 10.), (2, 149.));
        assert_eq!(columns(700., 16., 10.).0, 4);
        assert!(columns(1192., 24., 12.).0 >= 7);
        // Everything fits, also in a narrow window.
        for width in [288., 320., 411., 600., 800.] {
            let (count, own) = columns(width, 16., 10.);
            assert!(
                (own * count as f32 + 10. * (count - 1) as f32 + 32. - width).abs() < 0.01,
                "{width}"
            );
        }
    }
}
