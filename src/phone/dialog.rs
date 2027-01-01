//! The sheets of the pages: lists, questions and forms. The dialogs of the desktop come as sheets too.

use super::{
    Screen,
    bars::Pulled,
    frame::{Cover, Sheet},
    parts::{End, Entry, Kind, Look, WORDS, words},
    sheet::phone_head,
};
use crate::{
    Desktop, InputEvent, InputState, Item, language,
    media::{Dialog, media_fields},
    remote,
    syncplay::Group,
    tv::{self, Question, Shape},
};
use gpui_kit::{assets::IconName, component::Icon, prelude::*, *};
use jfc_text::{plural, t};
use serde_json::Value;
use std::time::{Duration, Instant};

/// The height of the lines of a list, and of the ones with a second line, in dp.
const LINE: f32 = 52.;
const TALL: f32 = 64.;
/// The space at both sides of a question, between its answers and at both sides of their words, in dp.
const SIDE: f32 = 16.;
const GAP: f32 = 10.;
const PAD: f32 = 8.;
/// How light a dark page is behind a sheet.
const SHADE: f32 = 0.05;
/// How often the app asks for the groups while their list is open.
const ASK_AGAIN: Duration = Duration::from_secs(5);

/// What a sheet has: the part that stays, and the lines that scroll.
pub(super) type Parts = (Div, Vec<AnyElement>);

/// What the text of a question says besides its title.
fn explained(question: Question) -> Option<&'static str> {
    match question {
        Question::SignOut => Some(t!("You need the password or Quick Connect to come back.")),
        Question::SignOutWith | Question::Downloads => None,
        Question::Restart | Question::ShutDown => None,
        Question::Keys | Question::Plugin | Question::Recording { .. } => None,
    }
}

/// Whether the answers of a question fit next to each other. `sheet` and the `words` are widths in dp.
fn are_beside(sheet: f32, words: [f32; 2]) -> bool {
    let room = (sheet - 2. * SIDE - GAP) / 2. - 2. * PAD;
    words.into_iter().all(|words| words <= room)
}

/// What is left of a color that lets a dark page through when nothing is behind it.
fn solid_ground(color: Hsla) -> Hsla {
    Hsla {
        l: color.l * color.a + SHADE * (1. - color.a),
        a: 1.,
        ..color
    }
}

/// A sign for another device, by what it says about itself.
pub(super) fn device_icon(device: &Value) -> IconName {
    let text = |key: &str| device[key].as_str().unwrap_or_default().to_lowercase();
    let (name, client) = (text("DeviceName"), text("Client"));
    let has = |parts: &[&str]| parts.iter().any(|part| name.contains(part) || client.contains(part));
    if has(&["tv", "roku", "chromecast", "kodi", "living room"]) {
        IconName::Tv
    } else if has(&["phone", "android", "ios", "mobile", "tablet", "ipad"]) {
        IconName::Smartphone
    } else {
        IconName::Monitor
    }
}

/// "7 titles", or "34 songs" for a list of music.
fn length(list: &Item) -> Option<String> {
    let count = list.raw["ChildCount"].as_i64()?;
    Some(match list.media_type.as_str() {
        "Audio" => plural!("%{count} song", "%{count} songs", count = count),
        _ => plural!("%{count} title", "%{count} titles", count = count),
    })
}

/// The lines of "Media info", each with a value or as a title, and the same as text.
fn info(item: &Item) -> (Vec<(String, String)>, String) {
    let own = std::slice::from_ref(item.raw.as_ref());
    let sources = item.raw["MediaSources"]
        .as_array()
        .filter(|sources| !sources.is_empty());
    let sources = sources.map_or(own, Vec::as_slice);
    let mut lines = Vec::new();
    for source in sources {
        if let Some(name) = source["Name"].as_str().filter(|_| sources.len() > 1) {
            lines.push((name.to_owned(), String::new()));
        }
        let fields = media_fields(source).into_iter();
        lines.extend(fields.map(|(label, value)| (label.to_owned(), value)));
        let streams = source["MediaStreams"].as_array().filter(|streams| !streams.is_empty());
        let streams = streams.or_else(|| item.raw["MediaStreams"].as_array().filter(|_| sources.len() == 1));
        for stream in streams.into_iter().flatten() {
            let kind = stream["Type"].as_str();
            let kind = kind.map_or_else(|| t!("Stream").to_owned(), language::server_word);
            lines.push((kind, String::new()));
            let fields = media_fields(stream).into_iter();
            lines.extend(fields.map(|(label, value)| (label.to_owned(), value)));
        }
    }
    let text = lines.iter().map(|(label, value)| match value.is_empty() {
        true => format!("\n{label}"),
        false => format!("{label}: {value}"),
    });
    let text = text.collect::<Vec<_>>().join("\n");
    (lines, text.trim_start().to_owned())
}

impl Desktop {
    pub(super) fn phone_open_sheet(&mut self, sheet: Sheet, cx: &mut Context<Self>) {
        self.phone.sheet = Some(sheet);
        // The photo or the song that was over the page can be closed for it.
        self.phone.cover = self.phone_cover();
        // Another list starts at its first line.
        self.phone.drawn = 0;
        cx.notify();
    }

    /// The other devices that can play. The list is there at once, and they come when the server has answered.
    pub(super) fn phone_open_devices(&mut self, cx: &mut Context<Self>) {
        self.phone.devices = None;
        self.phone_open_sheet(Sheet::Devices, cx);
        self.run_task(
            cx,
            |client| Ok(remote::devices(&client)),
            |app, answer, _| {
                app.phone.devices = Some(answer.unwrap_or_else(|e| {
                    app.notice = e.to_string();
                    Vec::new()
                }));
            },
        );
    }

    pub(super) fn phone_open_groups(&mut self, cx: &mut Context<Self>) {
        self.phone.groups = None;
        self.phone.asked_groups = None;
        self.phone_open_sheet(Sheet::Groups, cx);
        self.phone_ask_groups(cx);
    }

    /// Asks for the groups again and again while their list is open.
    pub(super) fn phone_ask_groups(&mut self, cx: &mut Context<Self>) {
        let is_open = matches!(self.phone.sheet, Some(Sheet::Groups)) && self.group.is_none();
        let is_new = self.phone.asked_groups.is_none_or(|at| at.elapsed() >= ASK_AGAIN);
        let Some(client) = self.client.clone().filter(|_| is_open && is_new) else {
            return;
        };
        self.phone.asked_groups = Some(Instant::now());
        let account = self.cache_dir.clone();
        let task = cx.background_spawn(async move { client.request("GET", "SyncPlay/List", &[], None) });
        cx.spawn(async move |this, cx| {
            let answer = task.await;
            let _ = this.update(cx, |app, cx| {
                if !std::sync::Arc::ptr_eq(&account, &app.cache_dir) {
                    return;
                }
                match answer {
                    Ok(mut groups) => {
                        app.phone.groups = Some(groups.as_array_mut().map(std::mem::take).unwrap_or_default());
                    }
                    // The next try comes soon.
                    Err(_) if app.phone.groups.is_some() => {}
                    Err(e) => {
                        app.phone.groups = Some(Vec::new());
                        app.notice = e.to_string();
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Asks for the name of a new list or group. The keyboard opens at once.
    pub(super) fn phone_open_name(&mut self, sheet: Sheet, window: &mut Window, cx: &mut Context<Self>) {
        let field = cx.new(|cx| InputState::new(window, cx).input_action(TextInputAction::Done));
        cx.subscribe_in(&field, window, |app, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                app.phone_take_name(window, cx);
            }
        })
        .detach();
        field.read(cx).focus_handle(cx).focus(window, cx);
        self.phone.field = Some(field);
        self.phone_open_sheet(sheet, cx);
    }

    /// Makes the list or the group with the name in the field.
    fn phone_take_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = &self.phone.field else { return };
        let name = field.read(cx).value().trim().to_owned();
        if name.is_empty() {
            return;
        }
        match self.phone.sheet {
            Some(Sheet::NewList) => {
                self.phone.sheet = None;
                self.add_to_open_list(None, name, cx);
            }
            Some(Sheet::NewGroup) => {
                self.phone.sheet = None;
                if let Some(client) = self.client.clone() {
                    self.group = Some(Group::connect(client, name, None));
                }
            }
            Some(Sheet::NewPlaylist) => {
                self.phone.sheet = None;
                self.phone_make_playlist(name, cx);
            }
            _ => return,
        }
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// The arrow at the top of a sheet that leads to the one before.
    pub(super) fn phone_back_to(&self, sheet: Sheet, screen: &Screen, cx: &mut Context<Self>) -> Stateful<Div> {
        let back = self.phone_button(screen, "sheet-back", Icon::new(IconName::ArrowLeft), 24.);
        let back = back.role(Role::Button).aria_label(t!("Back"));
        back.on_click(cx.listener(move |app, _, window, cx| {
            app.focus.focus(window, cx);
            app.phone_open_sheet(sheet.clone(), cx);
        }))
    }

    pub(super) fn phone_sheet_button(
        &self,
        id: &'static str,
        name: &'static str,
        icon: IconName,
        screen: &Screen,
    ) -> Stateful<Div> {
        let button = self.phone_button(screen, id, Icon::new(icon), 24.);
        button.role(Role::Button).aria_label(name)
    }

    /// Words in the place of the lines, like "Loading...".
    pub(super) fn phone_note(&self, text: impl Into<SharedString>, screen: &Screen) -> AnyElement {
        let side = |side: f32| screen.dp(side);
        let note = div()
            .px(side(16.))
            .py(side(14.))
            .text_size(side(15.))
            .line_height(side(21.));
        note.opacity(0.72).child(text.into()).into_any_element()
    }

    /// What a page says that has nothing else, with a button below it.
    pub(super) fn phone_empty(&self, text: &'static str, button: Option<Stateful<Div>>, screen: &Screen) -> AnyElement {
        let side = |side: f32| screen.dp(side);
        let words = div()
            .px(side(screen.margin()))
            .pt(side(40.))
            .flex()
            .flex_col()
            .items_center()
            .gap(side(18.))
            .text_size(side(15.))
            .line_height(side(21.));
        let text = div().text_center().text_color(self.phone_look().low()).child(text);
        words.child(text).children(button).into_any_element()
    }

    fn phone_device_lines(&self, screen: &Screen, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let own = if screen.is_tablet() {
            t!("This tablet")
        } else {
            t!("This phone")
        };
        let current = self.target.as_ref().map(|target| target.id.as_str());
        let end = |is_on: bool| if is_on { End::Check } else { End::Nothing };
        let own = Entry::new(IconName::Smartphone, own, |app: &mut Self, _, _| {
            app.phone.sheet = None;
            app.target = None;
        });
        let mut entries = vec![own.second("Kasafin").end(end(current.is_none()))];
        for device in self.phone.devices.iter().flatten() {
            let text = |key: &str| device[key].as_str().filter(|text| !text.is_empty());
            let second = [text("Client"), text("UserName")].into_iter().flatten();
            let second = second.collect::<Vec<_>>().join(", ");
            let name = text("DeviceName").unwrap_or(t!("Unknown")).to_owned();
            let is_on = device["Id"].as_str() == current;
            let device = device.clone();
            let entry = Entry::new(device_icon(&device), name, move |app: &mut Self, _, cx| {
                app.phone.sheet = None;
                app.play_on(&device, cx);
            });
            entries.push(entry.second(second).end(end(is_on)));
        }
        let lines = entries.into_iter().enumerate().map(|(n, entry)| {
            self.phone_entry(screen, ("device", n), entry, [TALL, 15.], cx)
                .into_any_element()
        });
        let mut lines: Vec<_> = lines.collect();
        match &self.phone.devices {
            None => lines.push(self.phone_note(t!("Loading..."), screen)),
            Some(devices) if devices.is_empty() => lines.push(self.phone_note(t!("No other devices"), screen)),
            Some(_) => {}
        }
        lines
    }

    /// A group with its people and a button at its end.
    fn phone_group_line(
        &self,
        id: impl Into<ElementId>,
        [name, people, button]: [String; 3],
        screen: &Screen,
        run: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let side = |side: f32| screen.dp(side);
        let button = self
            .phone_wide_button(screen, id, button, None, Kind::Plain)
            .flex_none()
            .on_click(cx.listener(move |app, _, _, cx| {
                run(app, cx);
                cx.notify();
            }));
        let names = div()
            .flex_1()
            .min_w_0()
            .child(words(side(15.), 1.35).font_weight(FontWeight::MEDIUM).child(name))
            .children((!people.is_empty()).then(|| words(side(13.), 1.35).opacity(0.6).child(people)));
        div()
            .flex_none()
            .min_h(side(TALL))
            .px(side(16.))
            .flex()
            .items_center()
            .gap(side(16.))
            .child(
                div()
                    .flex_none()
                    .opacity(0.8)
                    .child(Icon::new(IconName::Users).size(side(24.))),
            )
            .child(names)
            .child(button)
            .into_any_element()
    }

    fn phone_groups(&self, screen: &Screen, cx: &mut Context<Self>) -> Parts {
        if let Some(group) = &self.group {
            let head = phone_head(screen, "SyncPlay".into(), None, Vec::new());
            let people = if group.joined {
                group.people("")
            } else {
                t!("Connecting...").into()
            };
            let line = self.phone_group_line(
                "leave-group",
                [group.name.clone(), people, t!("Leave").into()],
                screen,
                |app, cx| {
                    app.group = None;
                    app.phone_open_groups(cx);
                },
                cx,
            );
            return (head, vec![line]);
        }
        let can_create = self.policy.sync_play_access == "CreateAndJoinGroups";
        let new = can_create.then(|| {
            let new = self.phone_sheet_button("new-group", t!("New group"), IconName::Plus, screen);
            new.on_click(cx.listener(|app, _, window, cx| app.phone_open_name(Sheet::NewGroup, window, cx)))
        });
        let head = phone_head(screen, "SyncPlay".into(), None, new.into_iter().collect());
        let Some(groups) = &self.phone.groups else {
            return (head, vec![self.phone_note(t!("Loading..."), screen)]);
        };
        if groups.is_empty() {
            return (head, vec![self.phone_note(t!("No groups"), screen)]);
        }
        let lines = groups.iter().enumerate().filter_map(|(n, group)| {
            let id = group["GroupId"].as_str()?.to_owned();
            let name = group["GroupName"].as_str().unwrap_or(t!("Group")).to_owned();
            let people = group["Participants"].as_array().into_iter().flatten();
            let people = people.filter_map(Value::as_str).collect::<Vec<_>>().join(", ");
            let join = {
                let name = name.clone();
                move |app: &mut Self, _: &mut Context<Self>| {
                    app.phone.sheet = None;
                    if let Some(client) = app.client.clone() {
                        app.group = Some(Group::connect(client, name.clone(), Some(id.clone())));
                    }
                }
            };
            Some(self.phone_group_line(("join", n), [name, people, t!("Join").into()], screen, join, cx))
        });
        (head, lines.collect())
    }

    /// The name of something new, with the button that makes it. Above the keyboard of a phone on its side there is only
    /// room for one line.
    fn phone_name(
        &self,
        title: &'static str,
        make: &'static str,
        back: Stateful<Div>,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> Parts {
        let side = |side: f32| screen.dp(side);
        let is_low = screen.is_low();
        let make = if is_low { t!("Create") } else { make };
        let button = self.phone_wide_button(screen, "make", make, None, Kind::Main);
        let button = button.on_click(cx.listener(|app, _, window, cx| app.phone_take_name(window, cx)));
        let field = self.phone.field.as_ref();
        if is_low {
            let field = field.map(|field| self.phone_input(screen, title, field).flex_1().min_w_0());
            let line = div().flex().items_center().gap(side(8.)).pl(side(4.)).pr(side(16.));
            let line = line.child(back).children(field).child(button.flex_none());
            let head = div().flex_none().child(super::sheet::phone_handle(screen));
            return (head, vec![line.flex_none().into_any_element()]);
        }
        let head = phone_head(screen, title.into(), Some(back), Vec::new());
        let field = field.map(|field| {
            let label = words(side(13.), 1.35).opacity(0.72).child(t!("Name"));
            div()
                .flex()
                .flex_col()
                .gap(side(6.))
                .child(label)
                .child(self.phone_input(screen, t!("Name"), field))
        });
        let form = div().flex_none().px(side(16.)).pt(side(4.)).children(field);
        let form = form.child(div().mt(side(14.)).child(button.w_full()));
        (head, vec![form.into_any_element()])
    }

    /// The playlists or the collections that titles can go to.
    fn phone_lists(
        &self,
        kind: &'static str,
        lists: &[Item],
        look: &Look,
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Parts {
        let side = |side: f32| screen.dp(side);
        let (title, new) = match kind {
            "playlist" => (t!("Add to playlist"), t!("New playlist")),
            _ => (t!("Add to collection"), t!("New collection")),
        };
        let new = self.phone_sheet_button("new-list", new, IconName::Plus, screen);
        let new = new.on_click(cx.listener(|app, _, window, cx| app.phone_open_name(Sheet::NewList, window, cx)));
        let head = phone_head(screen, title.into(), None, vec![new]);
        if lists.is_empty() {
            return (
                head,
                vec![self.phone_note(t!("There is none yet. The + makes a new one."), screen)],
            );
        }
        let lines = lists.iter().enumerate().map(|(n, list)| {
            let image = self.phone_art(list, Shape::Square, side(48.), 0., window);
            let picture = self.phone_frame_of(image, tv::icon(list), Shape::Square, [side(48.); 2], look, screen);
            let name = words(side(15.), 1.35)
                .font_weight(FontWeight::MEDIUM)
                .child(list.name.clone());
            let count = length(list).map(|count| words(side(12.), 1.35).opacity(0.6).child(count));
            let id = list.id.clone();
            div()
                .id(("list", n))
                .role(Role::Button)
                .aria_label(list.name.clone())
                .flex_none()
                .h(side(TALL))
                .px(side(16.))
                .flex()
                .items_center()
                .gap(side(14.))
                .cursor_pointer()
                .child(picture)
                .child(div().flex_1().min_w_0().child(name).children(count))
                .on_click(cx.listener(move |app, _, _, cx| app.add_to_open_list(Some(id.clone()), String::new(), cx)))
                .into_any_element()
        });
        (head, lines.collect())
    }

    /// How wide the words of a button are, in the font of the theme.
    fn phone_button_words(&self, words: &str, screen: &Screen, window: &Window) -> f32 {
        let mut style = window.text_style();
        let page = self.styles.look(StyleRefinement::default(), "backgroundContainer");
        style.refine(&page.text);
        style.font_weight = FontWeight::SEMIBOLD;
        let run = style.to_run(words.len());
        let system = window.text_system();
        let line = system.shape_line(words.to_owned().into(), screen.dp(WORDS), &[run], None);
        line.width / screen.dp(1.)
    }

    /// A question with its two answers. The one that changes nothing comes first. They stand below each other if the
    /// words of one of them are too long.
    pub(super) fn phone_question_of(
        &self,
        [title, text, no, yes]: [String; 4],
        (screen, window): (&Screen, &Window),
        agree: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Parts {
        let side = |side: f32| screen.dp(side);
        let widths = [&no, &yes].map(|words| self.phone_button_words(words, screen, window));
        let is_beside = are_beside(screen.sheet_width() / side(1.), widths);
        let place = |button: Stateful<Div>| {
            let button = button.px(side(PAD));
            if is_beside {
                button.flex_1().min_w_0()
            } else {
                button.w_full()
            }
        };
        let no = self.phone_wide_button(screen, "close-media", no, None, Kind::Plain);
        let no = place(no)
            .relative()
            .child(self.tv_start_here(true))
            .on_click(cx.listener(|app, _, _, cx| {
                app.close_dialog();
                cx.notify();
            }));
        let yes = self.phone_wide_button(screen, "agree", yes, None, Kind::Danger);
        let yes = place(yes).on_click(cx.listener(move |app, _, window, cx| {
            agree(app, window, cx);
            cx.notify();
        }));
        let text = (!text.is_empty()).then(|| {
            let text = div()
                .mt(side(6.))
                .text_size(side(15.))
                .line_height(side(21.))
                .child(text);
            text.opacity(0.72)
        });
        let answers = div().mt(side(20.)).flex().gap(side(GAP));
        let answers = answers.when(!is_beside, |d| d.flex_col());
        let question = div()
            .flex_none()
            .px(side(SIDE))
            .pt(side(10.))
            .child(
                div()
                    .text_size(side(19.))
                    .line_height(side(25.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .children(text)
            .child(answers.child(no).child(yes));
        let head = div().flex_none().child(super::sheet::phone_handle(screen));
        (head, vec![question.into_any_element()])
    }

    fn phone_info(&self, item: &Item, screen: &Screen, cx: &mut Context<Self>) -> Parts {
        let side = |side: f32| screen.dp(side);
        let (lines, text) = info(item);
        let copy = self.phone_sheet_button("copy-info", t!("Copy"), IconName::Copy, screen);
        let copy = copy.on_click(cx.listener(move |app, _, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
            app.tell(t!("Copied"));
            cx.notify();
        }));
        let head = phone_head(screen, t!("Media info").into(), None, vec![copy]);
        let bright = self.phone_bright();
        let lines = lines.into_iter().map(|(label, value)| {
            let line = div()
                .flex_none()
                .px(side(16.))
                .text_size(side(14.))
                .line_height(side(19.));
            if value.is_empty() {
                let line = line.pt(side(10.)).pb(side(2.)).font_weight(FontWeight::SEMIBOLD);
                return line.text_color(bright).child(label).into_any_element();
            }
            let label = div().flex_none().w(side(132.)).opacity(0.6).child(label);
            let value = div().flex_1().min_w_0().child(value);
            line.py(side(4.)).flex().child(label).child(value).into_any_element()
        });
        (head, lines.collect())
    }

    /// The part of the app that a sheet shows now.
    fn phone_sheet_parts(&self, screen: &Screen, window: &mut Window, cx: &mut Context<Self>) -> Option<Parts> {
        let look = &self.phone_look();
        // A form that is not made for a phone yet has its own title and its own buttons.
        let plain = || {
            let panel = div()
                .id("dialog")
                .flex_none()
                .w_full()
                .px(screen.dp(16.))
                .pb(screen.dp(8.));
            panel.flex().flex_col().gap_3().text_size(screen.dp(15.))
        };
        let handle = || div().flex_none().child(super::sheet::phone_handle(screen));
        if let Some(panel) = self.plugins.dialog_panel(plain(), cx) {
            return Some((handle(), vec![panel.into_any_element()]));
        }
        match self.phone_own_sheet() {
            Some(Sheet::Menu(subject)) => return self.phone_menu(subject, false, look, screen, window, cx),
            Some(Sheet::Edit(subject)) => return self.phone_menu(subject, true, look, screen, window, cx),
            Some(Sheet::Devices) => {
                let head = phone_head(screen, t!("Play on").into(), None, Vec::new());
                return Some((head, self.phone_device_lines(screen, cx)));
            }
            Some(Sheet::Groups) => return Some(self.phone_groups(screen, cx)),
            Some(Sheet::NewGroup) => {
                let back = self.phone_back_to(Sheet::Groups, screen, cx);
                return Some(self.phone_name(t!("New group"), t!("Create"), back, screen, cx));
            }
            Some(Sheet::NewList) => {
                let back = self.phone_sheet_button("sheet-back", t!("Back"), IconName::ArrowLeft, screen);
                let back = back.on_click(cx.listener(|app, _, window, cx| {
                    app.focus.focus(window, cx);
                    app.phone_close_sheet();
                    cx.notify();
                }));
                let is_playlist = matches!(self.media_dialog, Some(Dialog::Lists("playlist", ..)));
                let title = if is_playlist {
                    t!("New playlist")
                } else {
                    t!("New collection")
                };
                return Some(self.phone_name(title, t!("Create and add"), back, screen, cx));
            }
            Some(Sheet::Chosen) => {
                let count = self.selected_items.len();
                let head = phone_head(screen, t!("%{count} selected", count = count).into(), None, Vec::new());
                let lines = self.phone_choice_entries().into_iter().enumerate();
                let lines = lines.map(|(n, entry)| {
                    self.phone_entry(screen, ("choice", n), entry, [LINE, 15.], cx)
                        .into_any_element()
                });
                return Some((head, lines.collect()));
            }
            Some(Sheet::Download(item)) => return self.phone_download_menu(item, look, screen, window, cx),
            Some(Sheet::Downloads) => return Some(self.phone_downloads_menu(screen, cx)),
            Some(Sheet::Keep(show)) => return Some(self.phone_keep_list(show, screen, cx)),
            Some(&Sheet::Wanted(list)) => return self.phone_wanted_list(list, screen, cx),
            Some(Sheet::Tracks(track, _)) => return self.phone_track_list(*track, screen, cx),
            Some(Sheet::Facts(topic, _)) => return self.phone_fact_lines(*topic, screen, cx),
            Some(Sheet::Filter) => return self.phone_filters(screen, cx),
            Some(&Sheet::Facet(facet)) => return self.phone_facet(facet, screen, cx),
            Some(Sheet::Library) => return self.phone_library_menu(screen, cx),
            Some(Sheet::NewPlaylist) => {
                let back = self.phone_sheet_button("sheet-back", t!("Back"), IconName::ArrowLeft, screen);
                let back = back.on_click(cx.listener(|app, _, window, cx| app.phone_dismiss(window, cx)));
                return Some(self.phone_name(t!("New playlist"), t!("Create"), back, screen, cx));
            }
            Some(Sheet::Wall) => return self.phone_wall_lines(screen, cx),
            Some(Sheet::Photo) => return self.phone_photo_facts(screen, cx),
            Some(Sheet::Contents) => return self.phone_book_contents(screen, cx),
            Some(Sheet::List(choices)) => return Some(self.phone_list_sheet(choices, screen, cx)),
            Some(Sheet::Text(ask)) => return Some(self.phone_text_sheet(ask, screen, window, cx)),
            Some(Sheet::Color(color)) => return Some(self.phone_color_sheet(color, screen, window, cx)),
            Some(Sheet::Live) => return Some(self.phone_live_menu(screen, cx)),
            Some(Sheet::Days) => return Some(self.phone_guide_days(screen, cx)),
            Some(Sheet::Kinds) => return Some(self.phone_guide_kinds(screen, cx)),
            Some(Sheet::Channel) => return self.phone_channel_menu(look, screen, window, cx),
            Some(Sheet::Day) => return self.phone_day(look, screen, window, cx),
            Some(&Sheet::Program { is_of_day }) => return self.phone_program(is_of_day, screen, cx),
            Some(Sheet::Paper(paper)) => return self.phone_paper(paper, screen, window, cx),
            None => {}
        }
        match self.media_dialog.as_ref()? {
            Dialog::Info(item) => Some(self.phone_info(item, screen, cx)),
            Dialog::Lists(kind, _, lists) => Some(self.phone_lists(kind, lists, look, screen, window, cx)),
            Dialog::Delete(items) => {
                let title = match items.as_slice() {
                    [item] => t!("Delete %{title}?", title = item.name),
                    items => plural!("Delete %{count} item?", "Delete %{count} items?", count = items.len()),
                };
                let has_files = items
                    .iter()
                    .any(|item| !matches!(item.kind.as_str(), "BoxSet" | "Playlist"));
                let text = if has_files {
                    t!("The files on the server are deleted too.")
                } else {
                    ""
                };
                let words = [title, text.into(), t!("Cancel").into(), t!("Delete").into()];
                Some(self.phone_question_of(words, (screen, window), |app, _, cx| app.delete_chosen(cx), cx))
            }
            Dialog::Download(wanted) => Some(self.phone_wanted(wanted, screen, cx)),
            Dialog::Refresh(refresh) => Some(self.phone_refresh_sheet(refresh, screen, cx)),
            // It has more than two answers.
            Dialog::Ask(Question::SignOutWith) => Some(self.phone_sign_out(screen, cx)),
            &Dialog::Ask(question) => {
                let [title, no, yes] = question.words();
                let text = match question {
                    Question::Recording { .. } => self.tv_timer_text(),
                    _ => explained(question).unwrap_or_default().to_owned(),
                };
                let agree = move |app: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                    app.media_dialog = None;
                    question.agree(app, window, cx);
                };
                let words = [title.to_owned(), text, no.to_owned(), yes.to_owned()];
                Some(self.phone_question_of(words, (screen, window), agree, cx))
            }
            Dialog::Queue(_) => None,
            _ => {
                let panel = self.media_panel(plain(), window, cx)?;
                Some((handle(), vec![panel.into_any_element()]))
            }
        }
    }

    /// The sheet that is open. A video that another device starts is over it until the next tick.
    fn phone_own_sheet(&self) -> Option<&Sheet> {
        self.phone.sheet.as_ref().filter(|_| self.phone_cover() != Cover::Video)
    }

    /// Whether the open sheet has a field for text.
    pub(super) fn phone_has_field(&self) -> bool {
        self.plugins.has_dialog()
            || matches!(
                self.phone.sheet,
                Some(Sheet::NewGroup | Sheet::NewList | Sheet::NewPlaylist | Sheet::Text(_) | Sheet::Color(_))
            )
            || matches!(&self.phone.sheet, Some(Sheet::Paper(paper)) if paper.has_field())
            || matches!(self.media_dialog, Some(Dialog::Identify(_)))
    }

    /// Tells two sheets apart, so that another one does not start where the one before was scrolled to.
    pub(super) fn phone_sheet_kind(&self) -> usize {
        let own = |sheet: &Sheet| match sheet {
            Sheet::Menu(_) => 1,
            Sheet::Edit(_) => 2,
            Sheet::Devices => 3,
            Sheet::Groups => 4,
            Sheet::NewGroup => 5,
            Sheet::NewList => 6,
            Sheet::Chosen => 7,
            Sheet::Download(_) => 31,
            Sheet::Downloads => 32,
            Sheet::Keep(_) => 33,
            Sheet::Wanted(list) => 34 + *list as usize,
            Sheet::Tracks(track, _) => 51 + *track as usize,
            Sheet::Facts(topic, _) => 61 + *topic as usize,
            Sheet::Filter => 41,
            Sheet::Library => 71,
            Sheet::NewPlaylist => 72,
            Sheet::Facet(facet) => 80 + *facet,
            Sheet::Wall => 73,
            Sheet::Photo => 74,
            Sheet::Contents => 75,
            Sheet::List(_) => 8,
            Sheet::Text(_) => 9,
            Sheet::Color(_) => 10,
            Sheet::Live => 111,
            Sheet::Days => 112,
            Sheet::Kinds => 113,
            Sheet::Channel => 114,
            Sheet::Day => 115,
            Sheet::Program { .. } => 116,
            Sheet::Paper(paper) => paper.kind(),
        };
        let dialog = |dialog: &Dialog| match dialog {
            Dialog::Info(_) => 11,
            Dialog::Filters(..) => 12,
            Dialog::Queue(_) => 13,
            Dialog::Devices(_) => 14,
            Dialog::Lists(..) => 15,
            Dialog::Delete(_) => 16,
            Dialog::Ask(_) => 17,
            Dialog::Refresh(_) => 18,
            Dialog::Identify(_) => 19,
            Dialog::Download(_) => 20,
        };
        if self.plugins.has_dialog() {
            return 21;
        }
        let own = self.phone_own_sheet().map(own);
        own.or_else(|| self.media_dialog.as_ref().map(dialog)).unwrap_or(0)
    }

    /// The page of the remote control and the open sheet, over the page.
    pub(crate) fn phone_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let screen = &self.phone_screen(window);
        let kind = self.phone_sheet_kind();
        if std::mem::replace(&mut self.phone.drawn, kind) != kind {
            self.phone.list = ScrollHandle::new();
            self.phone.drawer.reset();
            if matches!(self.phone.sheet, Some(Sheet::Contents)) {
                self.phone_show_chapter(screen);
            }
            self.phone_place_list();
            self.phone_show_track();
            self.phone_show_filter(screen);
            self.phone_show_pick();
        }
        let has_remote = self.phone.has_remote && !self.is_covered();
        let mut message = self.phone_message(screen, cx);
        let parts = self.phone_sheet_parts(screen, window, cx);
        let sheet = parts.map(|(head, lines)| {
            let head = head.children(message.take());
            let most = screen.size.height - screen.safe.top - screen.keyboard - screen.dp(24.);
            let panel = self.phone_panel(screen, &self.phone.drawer, &self.phone.list, most, head, lines);
            let panel = panel.children(self.phone_sheet_foot(screen, cx));
            let panel = panel.children(self.phone_filter_foot(screen, cx));
            // A theme can count on a blur behind it.
            let mut panel = panel;
            let ground = panel
                .style()
                .background
                .as_ref()
                .and_then(|fill| fill.color()?.as_solid());
            let panel = panel.when_some(ground, |d, ground| d.bg(solid_ground(ground)));
            let panel = panel.id("sheet").role(Role::Dialog).occlude().text_color(white());
            let panel = panel.child(self.phone_pull(Pulled::Sheet, cx));
            let beside = div()
                .id("beside")
                .absolute()
                .inset_0()
                .occlude()
                .bg(black().opacity(0.55));
            let beside = beside.on_click(cx.listener(|app, _, window, cx| app.phone_dismiss(window, cx)));
            div().absolute().inset_0().child(beside).child(panel)
        });
        let remote = has_remote
            .then(|| self.phone_remote(message, screen, window, cx))
            .flatten();
        if remote.is_none() && sheet.is_none() {
            return None;
        }
        let page = self.styles.look(StyleRefinement::default(), "backgroundContainer");
        let place = div()
            .absolute()
            .inset_0()
            .when_some(page.text.font_family, |d, font| d.font_family(font));
        Some(place.children(remote).children(sheet).into_any_element())
    }

    /// A message that is no error. It goes away by itself.
    pub(crate) fn tell(&mut self, text: impl Into<String>) {
        self.notice = text.into();
        self.phone.tell(self.notice.clone(), Instant::now());
    }
}

#[cfg(test)]
mod tests {
    use super::{IconName, Item, Question, are_beside, device_icon, explained, info, length};
    use crate::phone::Screen;
    use gpui_kit::{Edges, px, size};
    use serde_json::json;

    fn item(value: serde_json::Value) -> Item {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn a_device_has_the_sign_of_its_kind() {
        for (name, client, icon) in [
            ("Living Room", "Kasafin", IconName::Tv),
            ("Bedroom", "Jellyfin Android TV", IconName::Tv),
            ("Pixel", "Jellyfin Mobile", IconName::Smartphone),
            ("Desk", "Kasafin", IconName::Monitor),
        ] {
            let device = json!({"DeviceName": name, "Client": client});
            assert_eq!(device_icon(&device).path(), icon.path(), "{name}");
        }
    }

    #[test]
    fn a_list_says_how_long_it_is() {
        let list = |kind: &str, count: i64| length(&item(json!({"MediaType": kind, "ChildCount": count})));
        assert_eq!(list("Video", 7).as_deref(), Some("7 titles"));
        assert_eq!(list("Video", 1).as_deref(), Some("1 title"));
        assert_eq!(list("Audio", 34).as_deref(), Some("34 songs"));
        assert_eq!(length(&item(json!({"MediaType": "Video"}))), None);
    }

    #[test]
    fn media_info_has_every_stream_and_the_same_text() {
        let film = json!({
            "MediaSources": [{
                "Name": "4K", "Container": "mkv",
                "MediaStreams": [
                    {"Type": "Video", "Codec": "hevc"},
                    {"Type": "Audio", "Codec": "eac3", "Channels": 6},
                ],
            }],
        });
        let (lines, text) = info(&item(film));
        let titles: Vec<_> = lines
            .iter()
            .filter(|(_, value)| value.is_empty())
            .map(|(name, _)| name)
            .collect();
        // With one version its name says nothing.
        assert_eq!(titles, ["Video", "Audio"]);
        assert_eq!(
            text,
            "Container: mkv\n\nVideo\nCodec: HEVC\n\nAudio\nCodec: EAC3\nChannels: 6 ch"
        );
    }

    #[test]
    fn long_answers_stand_below_each_other() {
        let sheet = |width: f32, height: f32| {
            let screen = Screen::new(size(px(width), px(height)), Edges::default(), px(16.));
            screen.sheet_width() / screen.dp(1.)
        };
        assert_eq!(
            [sheet(360., 780.), sheet(780., 360.), sheet(800., 1280.)],
            [360., 340., 400.]
        );
        // "Keep the recording" and "Cancel recording", and the same in Polish and Japanese.
        assert!(are_beside(360., [127., 124.]));
        assert!(!are_beside(360., [127., 159.]) && !are_beside(360., [195., 100.]));
        // The words end where the round ends of the button start.
        assert!(are_beside(360., [143., 143.]) && !are_beside(360., [144., 143.]));
        assert!(are_beside(400., [159., 127.]) && !are_beside(340., [143., 100.]));
    }

    #[test]
    fn signing_out_says_what_it_takes_to_come_back() {
        assert!(explained(Question::SignOut).is_some_and(|text| text.contains("password")));
        assert!(explained(Question::Keys).is_none());
    }
}
