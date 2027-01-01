//! What the forms and the lists for administrators are made of: their lines, the fields for text, the button that stays
//! in view, and the sheets that they open. The texts of a form stay as long as its page is open.

use super::{
    PhonePage, Screen,
    dialog::Parts,
    frame::{Line, Sheet},
    parts::{DANGER, Entry, FILL, Kind, Look, Run, field_colors, pill, press, sheet_ink, words},
    server::{Shape, values_of},
    sheet::{End, phone_handle, phone_head},
};
use crate::{
    Desktop, InputEvent, InputState,
    browse::{Content, Page},
    look,
    tv::admin::rows_of,
};
use gpui_kit::{
    assets::IconName,
    component::{
        Icon,
        input::{Input, Textarea, TextareaState},
    },
    prelude::*,
    *,
};
use jfc_text::t;
use serde_json::{Map, Value};
use std::{rc::Rc, sync::atomic::Ordering};

/// The least height of a line with the space above and below its words, and the width of a value, in dp.
const LINE: f32 = 56.;
const AROUND: f32 = 11.;
const VALUE: f32 = 150.;
/// A field with one line, the name above it, and a line of a field with several ones.
const FIELD: f32 = 50.;
const NAME: f32 = 24.;
const TEXT: f32 = 22.;
/// A line of a list, and one of a sheet.
const ROW: f32 = 68.;
const PICK: f32 = 50.;
/// The letters of the name of a row, the height of the words below it, and the space above and below them.
const TITLE: f32 = 16.;
const BELOW: f32 = 17.6;
const EDGE: f32 = 8.;
/// A form is not wider than this. On a tablet a name would be far from its switch.
const WIDEST: f32 = 720.;

pub(super) type Act = Rc<Run>;

pub(super) fn act(run: impl Fn(&mut Desktop, &mut Window, &mut Context<Desktop>) + 'static) -> Act {
    Rc::new(run)
}

/// A field for text, with one line or with several ones.
#[derive(Clone)]
pub(super) enum Field {
    Line(Entity<InputState>),
    Lines(Entity<TextareaState>),
}

impl Field {
    pub(super) fn text(&self, cx: &App) -> String {
        match self {
            Self::Line(input) => input.read(cx).value().to_string(),
            Self::Lines(input) => input.read(cx).value().to_string(),
        }
    }

    fn id(&self) -> EntityId {
        match self {
            Self::Line(input) => input.entity_id(),
            Self::Lines(input) => input.entity_id(),
        }
    }

    fn focus(&self, cx: &App) -> FocusHandle {
        match self {
            Self::Line(input) => input.read(cx).focus_handle(cx),
            Self::Lines(input) => input.read(cx).focus_handle(cx),
        }
    }
}

/// How a field starts.
#[derive(Default)]
pub(super) struct Start {
    pub(super) text: String,
    /// What stands in an empty field.
    pub(super) hint: SharedString,
    pub(super) is_long: bool,
    pub(super) is_secret: bool,
    /// How the text becomes a value again.
    pub(super) shape: Option<Shape>,
}

struct Kept {
    key: String,
    field: Field,
    shape: Option<Shape>,
    initial: String,
    /// What was in the field when the form was sent.
    sent: Option<String>,
    /// The server has answered since then: whether the field has something that the answer does not know.
    renewed: Option<bool>,
}

impl Kept {
    /// Whether the user has typed something that the server does not get.
    fn is_typed(&self, cx: &App) -> bool {
        let known = self.sent.as_ref().unwrap_or(&self.initial);
        self.renewed.unwrap_or_else(|| self.field.text(cx) != *known)
    }
}

/// The texts of the open form.
#[derive(Default)]
pub(super) struct Form {
    /// The page, and the user whose rights are open.
    of: Option<(Page, Option<usize>)>,
    fields: Vec<Kept>,
    /// The switches and lists as the form has begun with them.
    start: Map<String, Value>,
    /// The same when the form was sent. What the user changes from then on is still there after the answer.
    sent: Option<Map<String, Value>>,
    /// It has a button that saves.
    saves: bool,
    /// Everything that a search can use is there.
    pub(super) has_more: bool,
    /// The field that the page was scrolled for, and the height of the keyboard then.
    in_view: Option<(EntityId, Pixels)>,
}

/// What stands at the right end of a line of a form.
pub(super) enum Right {
    Nothing,
    Value(SharedString),
    Switch(bool),
    Arrow,
}

/// A line of a form.
pub(super) struct FormLine {
    name: SharedString,
    /// What it does, in a sentence.
    about: SharedString,
    right: Right,
    run: Option<Act>,
}

impl FormLine {
    pub(super) fn new(name: impl Into<SharedString>, right: Right, run: Option<Act>) -> Self {
        Self {
            name: name.into(),
            about: SharedString::default(),
            right,
            run,
        }
    }

    pub(super) fn about(self, about: impl Into<SharedString>) -> Self {
        Self {
            about: about.into(),
            ..self
        }
    }

    pub(super) fn switch(name: impl Into<SharedString>, is_on: bool, run: Act) -> Self {
        Self::new(name, Right::Switch(is_on), Some(run))
    }

    pub(super) fn value(name: impl Into<SharedString>, value: impl Into<SharedString>, run: Act) -> Self {
        Self::new(name, Right::Value(value.into()), Some(run))
    }
}

/// A line of a list.
#[derive(Default)]
pub(super) struct Row {
    pub(super) lead: Option<AnyElement>,
    pub(super) name: SharedString,
    pub(super) second: SharedString,
    /// More words, which can need two lines.
    pub(super) third: SharedString,
    pub(super) percent: Option<f32>,
    pub(super) is_dim: bool,
    pub(super) open: Option<Act>,
    /// Buttons at the right end.
    pub(super) end: Vec<AnyElement>,
}

/// The button that stays in view below a form.
pub(super) struct Save {
    pub(super) name: SharedString,
    pub(super) kind: Kind,
    pub(super) run: Act,
}

/// A line of a sheet.
pub(super) enum Part {
    Note(SharedString),
    /// A name with a value that nobody can change here.
    Fact(SharedString, SharedString),
    /// It closes the sheet.
    Do(Entry),
    /// One of the values. It closes the sheet, or goes back to the one before.
    Pick(SharedString, bool, Act),
    /// It opens another sheet.
    Open(SharedString, SharedString, Act),
    Switch(SharedString, bool, Act),
}

pub(super) struct Listed {
    pub(super) name: SharedString,
    pub(super) parts: Vec<Part>,
}

type Make = dyn Fn(&Desktop) -> Option<Listed>;
type Take = dyn Fn(&mut Desktop, Vec<String>, &mut Window, &mut Context<Desktop>);

/// A sheet with lines. They are made again for every frame, and the sheet closes when what it is about is gone.
pub(super) struct Lines {
    pub(super) back: Option<Paper>,
    pub(super) make: Box<Make>,
    pub(super) foot: Option<(SharedString, Act)>,
}

/// A question before something that nobody can take back.
pub(super) struct Asked {
    /// The question, what happens, the answer that changes nothing, and the other one.
    pub(super) words: [String; 4],
    pub(super) run: Act,
}

/// A sheet with fields for text.
pub(super) struct Typed {
    pub(super) name: SharedString,
    pub(super) fields: Vec<(SharedString, Entity<InputState>)>,
    /// What else can be chosen there.
    pub(super) make: Option<Box<Make>>,
    pub(super) button: SharedString,
    pub(super) take: Box<Take>,
}

/// A sheet of the administration or of a form.
#[derive(Clone)]
pub(super) enum Paper {
    Lines(Rc<Lines>),
    Asked(Rc<Asked>),
    Typed(Rc<Typed>),
    /// What the providers of the server have for the title of the page.
    Found,
}

impl Paper {
    pub(super) fn has_field(&self) -> bool {
        matches!(self, Self::Typed(_))
    }

    pub(super) fn kind(&self) -> usize {
        match self {
            Self::Lines(_) => 201,
            Self::Asked(_) => 202,
            Self::Typed(_) => 203,
            Self::Found => 204,
        }
    }
}

/// How far a page has to scroll so that a field is in view. `field` and `view` are the upper and the lower end. The name
/// above the field, which starts `name` higher, is more important than its lower end.
fn way_to(field: [Pixels; 2], view: [Pixels; 2], name: Pixels) -> Pixels {
    let down = field[1] - view[1];
    down.max(px(0.)).min(field[0] - name - view[0])
}

/// How high a row is that has these words below its name, each on one line.
pub(super) fn row_height(below: [bool; 2]) -> f32 {
    let below = below.into_iter().filter(|has| *has).count() as f32;
    (TITLE * 1.35 + below * BELOW + 2. * EDGE).max(ROW)
}

/// How many lines a field for a long text shows.
fn height_of(text: &str) -> f32 {
    (text.lines().count() as f32).clamp(3., 7.)
}

/// The switches and lists that are not the same as in `known`, with the values that they have now. `values` is what the
/// server had then.
fn turned(known: &Map<String, Value>, edits: &Map<String, Value>, values: &Value) -> Vec<(String, Value)> {
    let mut keys: Vec<_> = known.keys().chain(edits.keys()).collect();
    keys.sort_unstable();
    keys.dedup();
    let keys = keys.into_iter().filter(|key| known.get(*key) != edits.get(*key));
    let turned = keys.map(|key| (key.clone(), edits.get(key).unwrap_or(&values[key]).clone()));
    turned.collect()
}

impl Desktop {
    fn phone_form_key(&self) -> (Page, Option<usize>) {
        (self.page.clone(), self.content.admin_user)
    }

    /// Forgets the texts when their page is gone.
    pub(super) fn phone_follow_form(&mut self) {
        let key = self.phone_form_key();
        if self.phone.form.of.as_ref().is_some_and(|of| *of != key) {
            self.phone.form = Form::default();
        }
        // Another device can open another page.
        if matches!(self.phone.sheet, Some(Sheet::Paper(_))) && self.phone.paper_of.as_ref() != Some(&key) {
            self.phone.sheet = None;
        }
        if let Some(Sheet::Paper(Paper::Lines(lines))) = &self.phone.sheet
            && (lines.make)(self).is_none()
        {
            self.phone.sheet = None;
        }
        if self.phone.sheet.is_none() && matches!(self.page, Page::Metadata(_)) {
            self.phone_drop_people();
        }
        if self.page != Page::Admin("Users") {
            self.phone.list_at = None;
        }
    }

    /// What to say after an order. Nobody hears it after an error or on another page.
    pub(crate) fn phone_done(&mut self, is_done: bool) -> Option<&'static str> {
        self.phone.said.take().filter(|_| is_done)
    }

    /// The answer of the server is new, so the form starts again. What it does not know yet stays. `old` is what was
    /// there before.
    pub(crate) fn phone_new_form(&mut self, mut old: Content, cx: &App) {
        let mut form = std::mem::take(&mut self.phone.form);
        if self.page == Page::Admin("Backups") {
            // What a new one has is chosen in a sheet over the list.
            self.content.admin_edits = old.admin_edits;
            return;
        }
        if !form.saves || form.of != Some((self.page.clone(), old.admin_user)) {
            return;
        }
        if let Some(n) = old.admin_user {
            // The user can have another place in the list now.
            let id = &old.server_data[n]["Id"];
            let place = rows_of(&self.content.server_data)
                .iter()
                .position(|user| user["Id"] == *id);
            if place.is_none() {
                return;
            }
            self.content.admin_user = place;
        }
        for kept in &mut form.fields {
            kept.renewed = Some(kept.is_typed(cx));
            kept.sent = None;
        }
        let known = form.sent.take().unwrap_or(form.start);
        form.start = self.content.admin_edits.clone();
        form.of = Some(self.phone_form_key());
        self.phone.form = form;
        let edits = std::mem::take(&mut old.admin_edits);
        for (key, value) in turned(&known, &edits, values_of(&self.page, &old)) {
            self.phone_set_value(&key, value);
        }
    }

    /// Whether the form has something that the server does not know and does not get at the moment.
    pub(crate) fn phone_form_is_changed(&self, cx: &App) -> bool {
        let form = &self.phone.form;
        let is_open = form.saves && form.of.as_ref() == Some(&self.phone_form_key());
        let known = form.sent.as_ref().unwrap_or(&form.start);
        is_open && (*known != self.content.admin_edits || form.fields.iter().any(|kept| kept.is_typed(cx)))
    }

    /// The server gets the form the way it is now. After an error nothing of it was sent.
    pub(crate) fn phone_sends_form(&mut self, is_sent: bool, cx: &App) {
        let form = &mut self.phone.form;
        form.sent = is_sent.then(|| self.content.admin_edits.clone());
        for kept in &mut form.fields {
            kept.sent = is_sent.then(|| kept.field.text(cx));
        }
    }

    /// Whether there is something to save. If not, the user hears it.
    pub(super) fn phone_has_changes(&mut self, cx: &App) -> bool {
        let is_changed = self.phone_form_is_changed(cx);
        if !is_changed {
            self.tell(t!("No changes to save"));
        }
        is_changed
    }

    /// Asks before something that leaves a form with changes. Says whether it did.
    pub(crate) fn phone_asks_to_leave(&mut self, run: Act, cx: &mut Context<Self>) -> bool {
        if !self.phone_form_is_changed(cx) {
            return false;
        }
        let words = [
            t!("Leave without saving?"),
            t!("What you have changed here is lost."),
            t!("Stay here"),
            t!("Leave"),
        ];
        let run = act(move |app, window, cx| {
            app.phone.form = Form::default();
            app.content.admin_edits.clear();
            run(app, window, cx);
        });
        self.phone_ask(words.map(str::to_owned), run, cx);
        true
    }

    /// Asks before another page opens in the place of a form with changes. Says whether it did.
    pub(crate) fn phone_asks_before(&mut self, page: &Page, cx: &mut Context<Self>) -> bool {
        let page = page.clone();
        self.client.is_some() && self.phone_asks_to_leave(act(move |app, _, cx| app.go(page.clone(), cx)), cx)
    }

    /// Goes from the rights of a user to the list. Says whether they were open.
    pub(crate) fn phone_leaves_user(&mut self, cx: &mut Context<Self>) -> bool {
        let was_open = self.content.admin_user.take().is_some();
        if was_open {
            self.content.admin_edits.clear();
            cx.notify();
        }
        was_open
    }

    /// Leaves the list of the users in the place of one of them, because another page opens.
    pub(crate) fn phone_closes_user(&mut self, cx: &mut Context<Self>) {
        if self.phone_leaves_user(cx)
            && let Some(at) = self.phone.list_at.take()
        {
            self.scroll.set_offset(point(px(0.), at));
        }
    }

    /// Starts the form of the page, or goes on with it.
    pub(super) fn phone_start_form(&mut self, saves: bool) {
        let key = self.phone_form_key();
        if self.phone.form.of.as_ref() != Some(&key) {
            self.phone.form = Form {
                of: Some(key),
                start: self.content.admin_edits.clone(),
                ..Default::default()
            };
        }
        self.phone.form.saves = saves;
    }

    /// A field of the form. It is made when the form needs it for the first time.
    pub(super) fn phone_field_of(
        &mut self,
        key: &str,
        start: impl FnOnce() -> Start,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Field {
        let old = self.phone.form.fields.iter().position(|kept| kept.key == key);
        if let Some(kept) = old.map(|n| &self.phone.form.fields[n])
            && kept.renewed.is_none()
        {
            return kept.field.clone();
        }
        let Start {
            text,
            hint,
            is_long,
            is_secret,
            shape,
        } = start();
        let field = if is_long {
            Field::Lines(cx.new(|cx| TextareaState::new(window, cx).default_value(text)))
        } else {
            Field::Line(Self::phone_line_field(text, hint, is_secret, window, cx))
        };
        let mut kept = Kept {
            key: key.to_owned(),
            // The field can have another form of the same text, like another end of a line.
            initial: field.text(cx),
            field,
            shape,
            sent: None,
            renewed: None,
        };
        if let Some(old) = old.map(|n| self.phone.form.fields.swap_remove(n)) {
            // The keyboard stays with a field that is the same.
            if old.renewed == Some(true) {
                (kept.field, kept.shape) = (old.field, old.shape);
            } else if old.field.text(cx) == kept.initial {
                kept.field = old.field;
            }
        }
        let field = kept.field.clone();
        self.phone.form.fields.push(kept);
        field
    }

    /// A field with one line, whose Enter closes the keyboard.
    pub(super) fn phone_line_field(
        text: String,
        hint: SharedString,
        is_secret: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        let field = cx.new(|cx| {
            let field = InputState::new(window, cx).input_action(TextInputAction::Done);
            field.masked(is_secret).placeholder(hint).default_value(text)
        });
        cx.subscribe_in(&field, window, |app, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                app.focus.focus(window, cx);
            }
        })
        .detach();
        field
    }

    /// The text of a field, with the one that it had at the start.
    pub(super) fn phone_text_of(&self, key: &str, cx: &App) -> Option<(String, String)> {
        let kept = self.phone.form.fields.iter().find(|kept| kept.key == key)?;
        Some((kept.initial.clone(), kept.field.text(cx)))
    }

    /// How the text of a field becomes a value.
    pub(super) fn phone_shape_of(&self, key: &str, value: &Value) -> Shape {
        let kept = self.phone.form.fields.iter().find(|kept| kept.key == key);
        kept.and_then(|kept| kept.shape)
            .unwrap_or_else(|| Shape::of(key, value))
    }

    /// Whether the form had this value from the start.
    pub(super) fn phone_began_with(&self, key: &str) -> bool {
        self.phone.form.start.contains_key(key)
    }

    pub(super) fn phone_open_paper(&mut self, paper: Paper, cx: &mut Context<Self>) {
        self.phone.paper_of = Some(self.phone_form_key());
        self.phone_open_sheet(Sheet::Paper(paper), cx);
    }

    /// Opens a list. `make` returns `None` when what it is about is gone.
    pub(super) fn phone_open_lines(
        &mut self,
        make: impl Fn(&Self) -> Option<Listed> + 'static,
        cx: &mut Context<Self>,
    ) {
        let lines = Lines {
            back: None,
            make: Box::new(make),
            foot: None,
        };
        self.phone_open_paper(Paper::Lines(Rc::new(lines)), cx);
    }

    /// Lets a list of values begin at the one that is on.
    pub(super) fn phone_place_paper(&mut self) {
        let Some(Sheet::Paper(Paper::Lines(lines))) = &self.phone.sheet else {
            return;
        };
        let parts = (lines.make)(self).map(|listed| listed.parts).unwrap_or_default();
        if let Some(at) = parts.iter().position(|part| matches!(part, Part::Pick(_, true, _))) {
            self.phone.list.scroll_to_top_of_item(at.saturating_sub(2));
        }
    }

    /// Asks before something that nobody can take back.
    pub(super) fn phone_ask(&mut self, words: [String; 4], run: Act, cx: &mut Context<Self>) {
        self.phone_open_paper(Paper::Asked(Rc::new(Asked { words, run })), cx);
    }

    /// Does something on the server, and says `done` when it has worked.
    pub(super) fn phone_order(
        &mut self,
        done: &'static str,
        cx: &mut Context<Self>,
        run: impl FnOnce(&mut Self, &mut Context<Self>),
    ) {
        run(self, cx);
        self.phone.said = self.loading.then_some(done);
        if self.loading {
            self.phone_sends_form(true, cx);
        }
    }

    /// A line with its sentence, and with its value or its switch at the right end.
    pub(super) fn phone_form_line(
        &self,
        id: impl Into<ElementId>,
        line: FormLine,
        look: &Look,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let side = |side: f32| screen.dp(side);
        let FormLine {
            name,
            about,
            right,
            run,
        } = line;
        let (label, toggled) = match &right {
            Right::Value(value) => (format!("{name}, {value}").into(), None),
            Right::Switch(is_on) => (name.clone(), Some(*is_on)),
            _ => (name.clone(), None),
        };
        let right = match right {
            Right::Nothing => None,
            Right::Value(value) => {
                let value = div().max_w(side(VALUE)).text_right().line_clamp(2).child(value);
                let value = value.text_size(side(14.)).line_height(side(19.));
                Some(value.text_ellipsis().text_color(look.bright()))
            }
            Right::Switch(is_on) => Some(self.phone_set_switch(is_on, look, screen)),
            Right::Arrow => {
                let arrow = Icon::new(IconName::ChevronRight).size(side(20.));
                Some(div().opacity(0.55).child(arrow))
            }
        };
        let words = div()
            .flex_1()
            .min_w_0()
            .child(div().text_size(side(16.)).line_height(side(20.8)).child(name))
            .children((!about.is_empty()).then(|| {
                let about = div().mt(side(2.)).child(about);
                let about = about.text_size(side(13.)).line_height(side(17.6));
                about.text_color(look.low())
            }));
        let line = div()
            .id(id)
            .aria_label(label)
            .flex_none()
            .min_h(side(LINE))
            .px(side(16.))
            .py(side(AROUND))
            .flex()
            .items_center()
            .gap(side(14.))
            .child(words)
            .children(right.map(|right| right.flex_none()));
        let line = match toggled {
            Some(is_on) => line.role(Role::Switch).aria_toggled(is_on.into()),
            None => line.role(Role::Button),
        };
        let Some(run) = run else {
            return line.into_any_element();
        };
        let line = line.cursor_pointer().on_click(cx.listener(move |app, _, window, cx| {
            run(app, window, cx);
            cx.notify();
        }));
        line.into_any_element()
    }

    /// The heading of a group, with a button at its right end if it has one.
    pub(super) fn phone_form_title(
        &self,
        name: impl Into<SharedString>,
        button: Option<AnyElement>,
        look: &Look,
        screen: &Screen,
    ) -> AnyElement {
        let side = |side: f32| screen.dp(side);
        let name = words(side(13.), 1.35)
            .font_weight(FontWeight::MEDIUM)
            .child(name.into());
        let name = name.flex_1().min_w_0().text_color(look.low());
        let title = div().flex_none().pl(side(16.)).flex().items_center().child(name);
        let title = match button {
            Some(button) => title.pt(side(4.)).pr(side(4.)).child(button),
            None => title.pt(side(14.)).pb(side(4.)).pr(side(16.)),
        };
        title.into_any_element()
    }

    /// A sentence between the lines.
    pub(super) fn phone_form_note(&self, text: impl Into<SharedString>, look: &Look, screen: &Screen) -> AnyElement {
        let side = |side: f32| screen.dp(side);
        let note = div().flex_none().px(side(16.)).py(side(10.)).child(text.into());
        let note = note.text_size(side(14.)).line_height(side(20.));
        note.text_color(look.soft(0.72)).into_any_element()
    }

    /// A field with its name above it and a sentence below it.
    pub(super) fn phone_form_field(
        &self,
        [name, about]: [SharedString; 2],
        field: &Field,
        look: &Look,
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let side = |side: f32| screen.dp(side);
        let is_open = field.focus(cx).is_focused(window);
        let (line, color) = if is_open {
            (2., look.sign())
        } else {
            (1., look.ink.opacity(0.28))
        };
        let (ground, ink) = field_colors(look::Part::Field, 0.05, look);
        let (input, height) = match field {
            Field::Line(input) => {
                let input = Input::new(input).appearance(false).text_color(ink);
                (input.aria_label(name.clone()).into_any_element(), side(FIELD))
            }
            Field::Lines(input) => {
                let height = side(TEXT * height_of(&input.read(cx).value()) + 20.);
                let input = Textarea::new(input).appearance(false).text_color(ink);
                let input = input.h(height - side(4.)).aria_label(name.clone());
                (input.into_any_element(), height)
            }
        };
        let is_long = matches!(field, Field::Lines(_));
        let touched = field.clone();
        let input = div()
            .id(name.clone())
            .relative()
            .h(height)
            .px(side(6. - line))
            .flex()
            .when(!is_long, |d| d.items_center())
            .rounded(side(10.))
            .map(|d| look::Part::Field.at(look::Place::Home).round(d))
            .border(side(line))
            .border_color(color)
            .bg(ground)
            .text_size(side(16.))
            .child(div().flex_1().min_w_0().child(input))
            .when(is_open, |d| d.child(self.phone_keeps_field(field.id(), cx)))
            .on_click(move |_, window, cx| touched.focus(cx).focus(window, cx));
        let name = words(side(13.), 1.35).text_color(look.soft(0.72)).child(name);
        let about = (!about.is_empty()).then(|| {
            let about = div().mt(side(4.)).child(about).text_color(look.low());
            about.text_size(side(13.)).line_height(side(17.6))
        });
        div()
            .flex_none()
            .px(side(16.))
            .py(side(6.))
            .child(name.h(side(NAME)))
            .child(input)
            .children(about)
            .into_any_element()
    }

    /// Scrolls the page when the keyboard opens over the field that this lies in.
    fn phone_keeps_field(&self, id: EntityId, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let app = cx.weak_entity();
        let measure = canvas(
            move |field: Bounds<Pixels>, window, cx| {
                let _ = app.update(cx, |app, _| app.phone_show_field(id, field, window));
            },
            |_, _, _, _| (),
        );
        measure.absolute().inset_0()
    }

    fn phone_show_field(&mut self, id: EntityId, field: Bounds<Pixels>, window: &mut Window) {
        let screen = self.phone_screen(window);
        let now = Some((id, screen.keyboard));
        // The user can scroll on afterwards.
        if std::mem::replace(&mut self.phone.form.in_view, now) == now || screen.keyboard == px(0.) {
            return;
        }
        let view = self.scroll.bounds();
        let way = way_to(
            [field.top(), field.bottom()],
            [view.top() + screen.room(), view.bottom()],
            screen.dp(NAME),
        );
        if way != px(0.) {
            let offset = self.scroll.offset();
            self.scroll.set_offset(point(offset.x, offset.y - way));
            window.request_animation_frame();
        }
    }

    /// Small buttons next to each other, like the parts of "Server plugins".
    pub(super) fn phone_form_tabs(
        &self,
        tabs: impl IntoIterator<Item = (SharedString, bool, Act)>,
        look: &Look,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let side = |side: f32| screen.dp(side);
        let tabs = tabs.into_iter().map(|(name, is_on, run)| {
            let chip = words(side(13.), 1.35)
                .font_weight(FontWeight::MEDIUM)
                .child(name.clone());
            let chip = chip
                .h(side(36.))
                .line_height(side(36.))
                .px(side(14.))
                .rounded(side(18.));
            let chip = if is_on {
                chip.bg(look.ink).text_color(look.paper)
            } else {
                chip.bg(look.ink.opacity(0.1))
            };
            let chip = pill(chip, is_on, look);
            div()
                .id(name.clone())
                .role(Role::Tab)
                .aria_label(name)
                .aria_selected(is_on)
                .min_w(side(48.))
                .h(side(48.))
                .flex()
                .items_center()
                .cursor_pointer()
                .child(chip)
                .on_click(cx.listener(move |app, _, window, cx| {
                    run(app, window, cx);
                    cx.notify();
                }))
        });
        let row = div().flex_none().px(side(16.)).flex().flex_wrap().gap_x(side(8.));
        row.children(tabs).into_any_element()
    }

    /// The three dots at the end of a line.
    pub(super) fn phone_row_dots(&self, name: &str, run: Act, screen: &Screen, cx: &mut Context<Self>) -> AnyElement {
        self.phone_row_button(
            "dots",
            IconName::EllipsisVertical,
            t!("More, %{title}", title = name),
            run,
            screen,
            cx,
        )
    }

    pub(super) fn phone_row_button(
        &self,
        id: &'static str,
        icon: IconName,
        label: impl Into<SharedString>,
        run: Act,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let button = self.phone_button(screen, id, Icon::new(icon), 20.);
        let button = button.role(Role::Button).aria_label(label.into());
        let button = button.on_click(cx.listener(move |app, _, window, cx| {
            run(app, window, cx);
            cx.notify();
        }));
        button.into_any_element()
    }

    /// A line of a list. A tap on its words opens it, and it has its buttons at the right end.
    pub(super) fn phone_row(
        &self,
        id: impl Into<ElementId>,
        row: Row,
        look: &Look,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let side = |side: f32| screen.dp(side);
        let Row {
            lead,
            name,
            second,
            third,
            percent,
            is_dim,
            open,
            end,
        } = row;
        let label = [&name, &second].into_iter().filter(|text| !text.is_empty());
        let label = label.map(|text| text.to_string()).collect::<Vec<_>>().join(", ");
        let low = |text: SharedString| {
            let text = div().text_size(side(13.)).line_height(side(BELOW)).child(text);
            text.text_color(look.low())
        };
        let bar = percent.map(|percent| {
            let full = div().h_full().w(relative(percent / 100.)).bg(look.accent);
            let bar = div().mt(side(5.)).h(side(3.)).rounded_full().overflow_hidden();
            bar.bg(look.ink.opacity(0.35)).child(full)
        });
        let names = div()
            .flex_1()
            .min_w_0()
            .child(words(side(TITLE), 1.35).font_weight(FontWeight::MEDIUM).child(name))
            .children((!second.is_empty()).then(|| low(second).truncate()))
            .children((!third.is_empty()).then(|| low(third).line_clamp(2).text_ellipsis()))
            .children(bar);
        let has_end = !end.is_empty();
        let part = div()
            .id("open")
            .flex_1()
            .min_w_0()
            .min_h(side(ROW))
            .py(side(EDGE))
            .pl(side(16.))
            .when(!has_end, |d| d.pr(side(16.)))
            .flex()
            .items_center()
            .gap(side(16.))
            .children(lead)
            .child(names);
        let part = match open {
            Some(run) => {
                let part = part.role(Role::Button).aria_label(label).cursor_pointer();
                part.on_click(cx.listener(move |app, _, window, cx| {
                    run(app, window, cx);
                    cx.notify();
                }))
            }
            None => part,
        };
        let row = div().id(id).flex_none().min_w_0().flex().items_center().child(part);
        let row = row.when(has_end, |d| d.pr(side(4.))).when(is_dim, |d| d.opacity(0.55));
        row.children(end).into_any_element()
    }

    /// A page with lines. The button of a form stays in view below them. On a phone on its side it is in the line at the
    /// top.
    pub(super) fn phone_form_page(
        &mut self,
        mut line: Line,
        parts: Vec<AnyElement>,
        save: Option<Save>,
        look: &Look,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> PhonePage {
        let side = |side: f32| screen.dp(side);
        // A phone on its side has less height than width to give away.
        let is_flat = !screen.is_upright() && !screen.is_tablet();
        let is_busy = self.loading;
        let is_saving = is_busy && self.phone.said.is_some();
        let save = save.map(|save| {
            let Save { name, kind, run } = save;
            let run = cx.listener(move |app: &mut Self, _: &ClickEvent, window, cx| {
                if !app.loading {
                    run(app, window, cx);
                    cx.notify();
                }
            });
            let name = if is_saving { t!("Saving...").into() } else { name };
            if is_flat {
                let pill = words(side(14.), 1.35).h(side(36.)).line_height(side(36.)).px(side(16.));
                let pill = pill
                    .rounded(side(18.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(white());
                let pill = match kind {
                    Kind::Danger => pill.bg(rgb(DANGER)),
                    _ => {
                        let pill = pill.bg(look::accent(FILL)).text_color(look::on_accent(0xffffff));
                        press(look::Part::Submit, pill, look.paper)
                    }
                };
                let button = div().id("save").role(Role::Button).aria_label(name.clone());
                let button = button
                    .flex_none()
                    .h(side(48.))
                    .pl(side(4.))
                    .flex()
                    .items_center()
                    .cursor_pointer();
                let button = button
                    .when(is_busy, |d| d.opacity(0.6))
                    .child(pill.child(name))
                    .on_click(run);
                line.buttons.push(button.into_any_element());
                self.phone.line_stays = true;
                return None;
            }
            let button = self.phone_wide_button(screen, "save", name, None, kind).w_full();
            let button = button
                .max_w(side(WIDEST - 32.))
                .when(is_busy, |d| d.opacity(0.6))
                .on_click(run);
            let foot = div().flex_none().px(side(16.)).pt(side(10.)).flex().justify_center();
            let below = if screen.has_rail() {
                screen.end() - side(6.)
            } else {
                side(10.)
            };
            self.phone.foot = side(48.) + below;
            Some(foot.pb(below).child(button))
        });
        let save = save.flatten();
        let end = if save.is_some() { side(8.) } else { screen.end() };
        let view = div()
            .id(("form", self.generation.load(Ordering::Relaxed)))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .pt(screen.room())
            .pb(end)
            .text_color(look.ink)
            .child(div().w_full().max_w(side(WIDEST)).mx_auto().children(parts));
        PhonePage {
            line: Some(line),
            content: div()
                .size_full()
                .flex()
                .flex_col()
                .child(view)
                .children(save)
                .into_any_element(),
        }
    }

    /// A page without a button below its lines.
    pub(super) fn phone_lines_page(
        &self,
        line: Line,
        parts: Vec<AnyElement>,
        look: &Look,
        screen: &Screen,
    ) -> PhonePage {
        let view = div()
            .id(("list", self.generation.load(Ordering::Relaxed)))
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .pt(screen.room())
            .pb(screen.end())
            .text_color(look.ink)
            .children(parts);
        PhonePage {
            line: Some(line),
            content: view.into_any_element(),
        }
    }

    /// The lines of a sheet, or the words in their place.
    pub(super) fn phone_paper_parts(
        &self,
        parts: Vec<Part>,
        back: Option<&Paper>,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let side = |side: f32| screen.dp(side);
        let look = self.phone_look();
        let line = |(n, part): (usize, Part), cx: &mut Context<Self>| match part {
            Part::Note(text) => self.phone_note(text, screen),
            Part::Fact(name, value) => {
                let name = look.weaken(div().flex_none().w(side(132.)), 0.6).child(name);
                let value = div().flex_1().min_w_0().child(value);
                let line = div().flex_none().px(side(16.)).py(side(6.)).flex();
                let line = line.text_size(side(14.)).line_height(side(19.));
                line.child(name).child(value).into_any_element()
            }
            Part::Do(entry) => {
                let run = entry.run.clone();
                let run = act(move |app, window, cx| {
                    app.phone.sheet = None;
                    run(app, window, cx);
                });
                let entry = Entry { run, ..entry };
                self.phone_entry(screen, ("do", n), entry, [PICK, 15.], cx)
                    .into_any_element()
            }
            Part::Pick(name, is_on, run) => {
                let end = if is_on { End::Check } else { End::Nothing };
                let line = self.phone_line(screen, ("pick", n), None, [name.clone(), SharedString::default()], end);
                let back = back.cloned();
                let line = line
                    .role(Role::Button)
                    .aria_label(name)
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.phone.sheet = back.clone().map(Sheet::Paper);
                        app.phone.drawn = 0;
                        run(app, window, cx);
                        cx.notify();
                    }));
                line.into_any_element()
            }
            Part::Open(name, value, run) => {
                let label = format!("{name}, {value}");
                let line = self.phone_line(screen, ("open", n), None, [name, value], End::Arrow);
                let line =
                    line.role(Role::Button)
                        .aria_label(label)
                        .on_click(cx.listener(move |app, _, window, cx| {
                            run(app, window, cx);
                            cx.notify();
                        }));
                line.into_any_element()
            }
            Part::Switch(name, is_on, run) => {
                let words = [name.clone(), SharedString::default()];
                let line = self.phone_line(screen, ("switch", n), None, words, End::Switch(is_on));
                let line = line.role(Role::Switch).aria_label(name).aria_toggled(is_on.into());
                let line = line.on_click(cx.listener(move |app, _, window, cx| {
                    run(app, window, cx);
                    cx.notify();
                }));
                line.into_any_element()
            }
        };
        parts.into_iter().enumerate().map(|part| line(part, cx)).collect()
    }

    /// Whether the open sheet is a menu, see `look::in_menu`.
    pub(super) fn phone_has_menu(&self) -> bool {
        match self.phone_own_sheet() {
            Some(Sheet::Paper(Paper::Lines(lines))) => {
                let is_line = |part: &Part| matches!(part, Part::Do(_) | Part::Pick(..));
                (lines.make)(self).is_some_and(|listed| listed.parts.iter().all(is_line))
            }
            sheet => sheet.is_some_and(Sheet::has_only_lines),
        }
    }

    /// The part of the app that a sheet of a form shows.
    pub(super) fn phone_paper(
        &self,
        paper: &Paper,
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Parts> {
        match paper {
            Paper::Lines(lines) => {
                let Listed { name, parts } = (lines.make)(self)?;
                let back = lines
                    .back
                    .clone()
                    .map(|back| self.phone_back_to(Sheet::Paper(back), screen, cx));
                let head = phone_head(screen, name, back, Vec::new());
                Some((head, self.phone_paper_parts(parts, lines.back.as_ref(), screen, cx)))
            }
            Paper::Asked(asked) => {
                let run = asked.run.clone();
                let agree = move |app: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                    app.phone.sheet = None;
                    run(app, window, cx);
                };
                Some(self.phone_question_of(asked.words.clone(), (screen, window), agree, cx))
            }
            Paper::Typed(typed) => {
                let side = |side: f32| screen.dp(side);
                let look = self.phone_look();
                let label = |name: &SharedString| look.weaken(words(side(13.), 1.35), 0.72).child(name.clone());
                let mut fields = typed.fields.iter();
                let open = fields.position(|(_, field)| field.read(cx).focus_handle(cx).is_focused(window));
                let done = screen.is_low().then(|| {
                    let done = self.phone_button(screen, "take", Icon::new(IconName::Check), 24.);
                    let done = done.role(Role::Button).aria_label(typed.button.clone());
                    done.on_click(self.phone_takes(typed, cx))
                });
                let done = match (open.map(|n| &typed.fields[n]), done) {
                    (Some((name, field)), Some(done)) => {
                        // The keyboard leaves room for one line only. The others are there again without it.
                        let field = self.phone_input(screen, name.clone(), field).id(name.clone());
                        let line = div().flex_none().pl(side(16.)).pr(side(4.)).flex().items_center();
                        let line = line
                            .child(label(name).flex_none().max_w(side(110.)))
                            .child(field.ml(side(12.)).flex_1().min_w_0())
                            .child(done);
                        let head = div().flex_none().child(phone_handle(screen));
                        return Some((head, vec![line.into_any_element()]));
                    }
                    (_, done) => done,
                };
                let head = phone_head(screen, typed.name.clone(), None, done.into_iter().collect());
                let fields = typed.fields.iter().enumerate().map(|(n, (name, field))| {
                    let color = if open == Some(n) {
                        self.phone_bright()
                    } else {
                        sheet_ink().opacity(0.28)
                    };
                    let field = self
                        .phone_input(screen, name.clone(), field)
                        .id(name.clone())
                        .border_color(color);
                    let field = div()
                        .flex_none()
                        .px(side(16.))
                        .pb(side(10.))
                        .child(label(name).pb(side(6.)))
                        .child(field);
                    field.into_any_element()
                });
                let mut lines: Vec<_> = fields.collect();
                if let Some(listed) = typed.make.as_ref().and_then(|make| make(self)) {
                    lines.extend(self.phone_paper_parts(listed.parts, Some(paper), screen, cx));
                }
                Some((head, lines))
            }
            Paper::Found => Some(self.phone_found(screen, cx)),
        }
    }

    /// What the button of a sheet with fields does.
    fn phone_takes(
        &self,
        typed: &Rc<Typed>,
        cx: &mut Context<Self>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let typed = typed.clone();
        cx.listener(move |app, _, window, cx| {
            let texts = typed.fields.iter().map(|(_, field)| field.read(cx).value().to_string());
            let texts = texts.collect();
            (typed.take)(app, texts, window, cx);
            if app.phone.sheet.is_some() && app.phone_screen(window).is_low() {
                // Something is missing. The message and the other fields need the room of the keyboard.
                app.focus.focus(window, cx);
            }
            cx.notify();
        })
    }

    /// The buttons below the lines of a sheet.
    pub(super) fn phone_paper_foot(&self, paper: &Paper, screen: &Screen, cx: &mut Context<Self>) -> Option<Div> {
        let side = |side: f32| screen.dp(side);
        let foot = div().flex_none().px(side(16.)).pt(side(10.)).pb(side(4.));
        match paper {
            Paper::Lines(lines) => {
                let (name, run) = lines.foot.clone()?;
                let button = self.phone_wide_button(screen, "take", name, None, Kind::Main);
                let button = button.on_click(cx.listener(move |app, _, window, cx| {
                    app.phone.sheet = None;
                    run(app, window, cx);
                    cx.notify();
                }));
                Some(foot.child(button))
            }
            Paper::Typed(typed) if !screen.is_low() => {
                let button = self.phone_wide_button(screen, "take", typed.button.clone(), None, Kind::Main);
                Some(foot.child(button.on_click(self.phone_takes(typed, cx))))
            }
            _ => None,
        }
    }

    /// Opens a sheet with fields for text, and the keyboard for the first one.
    pub(super) fn phone_open_typed(&mut self, typed: Typed, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((_, field)) = typed.fields.first() {
            field.read(cx).focus_handle(cx).focus(window, cx);
        }
        self.phone_open_paper(Paper::Typed(Rc::new(typed)), cx);
    }

    /// Closes the keyboard and the sheet with the fields.
    pub(super) fn phone_close_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.phone.sheet = None;
        self.focus.focus(window, cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{height_of, turned, way_to};
    use gpui_kit::px;
    use serde_json::{Value, json};

    #[test]
    fn what_changes_after_the_form_was_sent_is_still_there() {
        let server = json!({"Hidden": false, "Remote": true, "Limit": 5});
        let turned = |sent: Value, now: Value| {
            let [sent, now] = [sent, now].map(|edits| edits.as_object().cloned().unwrap());
            Value::from(
                turned(&sent, &now, &server)
                    .into_iter()
                    .collect::<serde_json::Map<_, _>>(),
            )
        };
        // One was sent, and the other one is new.
        assert_eq!(
            turned(json!({"Hidden": true}), json!({"Hidden": true, "Remote": false})),
            json!({"Remote": false})
        );
        // It was turned back while the server got it, so it is not what the server has now.
        assert_eq!(turned(json!({"Hidden": true}), json!({})), json!({"Hidden": false}));
        assert_eq!(turned(json!({"Limit": 7}), json!({"Limit": 8})), json!({"Limit": 8}));
        assert_eq!(turned(json!({"Hidden": true}), json!({"Hidden": true})), json!({}));
    }

    #[test]
    fn a_field_with_its_name_is_above_the_keyboard() {
        let way = |top: f32, view: [f32; 2]| way_to([top, top + 50.].map(px), view.map(px), px(24.));
        assert_eq!(way(200., [80., 400.]), px(0.));
        // The keyboard covers a part of it, or all of it.
        assert_eq!(way(370., [80., 400.]), px(20.));
        assert_eq!(way(600., [80., 400.]), px(250.));
        // Where there is no room for both, the name stays.
        assert_eq!(way(300., [0., 60.]), px(276.));
        // It was scrolled away at the upper end.
        assert_eq!(way(60., [80., 400.]), px(-44.));
    }

    #[test]
    fn a_long_text_has_room_and_leaves_some() {
        assert_eq!(
            [height_of(""), height_of("a\nb\nc\nd"), height_of(&"a\n".repeat(90))],
            [3., 4., 7.]
        );
    }
}
