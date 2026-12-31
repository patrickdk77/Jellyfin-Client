//! The lines of the settings and of the page to sign in.
use super::{
    list::{Action, Line, Painted, with_own},
    *,
};
use crate::settings::{Choice, Setting};
use gpui_kit::component::input::{Input, Textarea};
use std::rc::Rc;

/// Makes the lines for the side.
type Lines = dyn Fn(&Desktop) -> Vec<Line>;
/// Draws a line, which may be selected, in this width.
type Draw = dyn Fn(&Desktop, bool, f32) -> Div;

/// What a line of a page does.
pub(super) enum What {
    /// These cannot be selected.
    Title,
    Fact,
    Note {
        is_error: bool,
    },
    Face,
    Press(Rc<Action>),
    /// Opens these lines at the side.
    List(Rc<Lines>),
    /// Opens the keyboard. The button of the keyboard that goes on runs the action.
    Field(Entity<InputState>, Rc<Action>),
    /// The same for a password.
    Secret(Entity<InputState>, Rc<Action>),
    Editor,
    /// Draws itself.
    Own(Own),
}

pub(super) struct Own {
    pub(super) height: f32,
    /// Changes with everything that the line shows.
    pub(super) key: u64,
    pub(super) draw: Rc<Draw>,
    /// A line without this cannot be selected.
    pub(super) run: Option<Rc<Action>>,
}

pub(super) struct Entry {
    /// Finds the line again when the page has others.
    pub(super) id: String,
    pub(super) name: String,
    /// Stands below the name while the line is selected.
    pub(super) about: String,
    pub(super) value: String,
    pub(super) what: What,
}

impl Entry {
    pub(super) fn new(name: &str, what: What) -> Self {
        Self {
            id: name.to_owned(),
            name: name.to_owned(),
            about: String::new(),
            value: String::new(),
            what,
        }
    }

    pub(super) fn title(name: &str) -> Self {
        Self {
            id: format!("title {name}"),
            ..Self::new(name, What::Title)
        }
    }

    pub(super) fn fact(name: &str, value: String) -> Self {
        Self::new(name, What::Fact).value(value)
    }

    pub(super) fn note(text: &str, is_error: bool) -> Self {
        Self::new(text, What::Note { is_error })
    }

    pub(super) fn press(name: &str, run: impl Fn(&mut Desktop, &mut Window, &mut Context<Desktop>) + 'static) -> Self {
        Self::new(name, What::Press(Rc::new(run)))
    }

    pub(super) fn list(name: &str, lines: impl Fn(&Desktop) -> Vec<Line> + 'static) -> Self {
        Self::new(name, What::List(Rc::new(lines)))
    }

    pub(super) fn field(
        name: &str,
        state: &Entity<InputState>,
        done: impl Fn(&mut Desktop, &mut Window, &mut Context<Desktop>) + 'static,
    ) -> Self {
        Self::new(name, What::Field(state.clone(), Rc::new(done)))
    }

    pub(super) fn secret(
        name: &str,
        state: &Entity<InputState>,
        done: impl Fn(&mut Desktop, &mut Window, &mut Context<Desktop>) + 'static,
    ) -> Self {
        Self::new(name, What::Secret(state.clone(), Rc::new(done)))
    }

    /// Its text, and whether nobody may read it.
    pub(super) fn typed(&self) -> Option<(&Entity<InputState>, &Rc<Action>, bool)> {
        match &self.what {
            What::Field(field, done) => Some((field, done, false)),
            What::Secret(field, done) => Some((field, done, true)),
            _ => None,
        }
    }

    pub(super) fn about(self, about: impl Into<String>) -> Self {
        Self {
            about: about.into(),
            ..self
        }
    }

    pub(super) fn value(self, value: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            ..self
        }
    }

    pub(super) fn switch(
        name: &str,
        is_on: bool,
        run: impl Fn(&mut Desktop, &mut Window, &mut Context<Desktop>) + 'static,
    ) -> Self {
        Self::press(name, run).value(if is_on { t!("On") } else { t!("Off") })
    }

    pub(super) fn can_select(&self) -> bool {
        matches!(
            self.what,
            What::Press(_)
                | What::List(_)
                | What::Field(..)
                | What::Secret(..)
                | What::Editor
                | What::Own(Own { run: Some(_), .. })
        )
    }

    /// How many lines the sentence below the name takes. Next to the small pages of a theme there is less room.
    fn about_lines(&self, width: f32) -> usize {
        if width >= NEXT_TO_PAGES {
            return if letters(&self.about) > ABOUT_LETTERS { 2 } else { 1 };
        }
        let value = letters(&self.value) as f32 * 15. + 32.;
        let room = (width - 2. * INSET - value).max(150.);
        letters(&self.about).div_ceil((room / 13.) as usize).clamp(1, 5)
    }

    fn note_lines(&self, width: f32) -> usize {
        if width >= NEXT_TO_PAGES {
            return letters(&self.name).div_ceil(NOTE_LETTERS).min(3);
        }
        letters(&self.name)
            .div_ceil(((width - 2. * INSET) / 13.) as usize)
            .min(6)
    }

    fn height(&self, is_selected: bool, width: f32) -> f32 {
        match &self.what {
            What::Title => 84.,
            What::Fact => 64.,
            What::Note { .. } => 24. + NOTE_LINE * self.note_lines(width) as f32,
            What::Face => 176.,
            What::Editor => 400.,
            What::Own(own) => own.height,
            _ if is_selected && !self.about.is_empty() => match self.about_lines(width) {
                1 => 112.,
                lines => 70. + 33. * lines as f32,
            },
            _ => LINE,
        }
    }
}

impl From<Setting> for Entry {
    fn from(setting: Setting) -> Self {
        let other = setting.other();
        // It has no name if somebody has edited the file.
        let value = setting.value.unwrap_or_else(|| t(CUSTOM).into());
        let entry = match other {
            Some(change) => Self::press(t(setting.name), move |app, _, _| app.change_setting(&*change)),
            None => {
                let choices = setting.choices;
                Self::list(t(setting.name), move |_| {
                    let line = |choice: Choice| {
                        let change = choice.change;
                        Line::choice(&choice.name, choice.is_on, move |app, _, _| {
                            app.change_setting(&*change)
                        })
                    };
                    with_own(choices().into_iter().map(line).collect(), t(CUSTOM))
                })
            }
        };
        entry.about(setting.about).value(value)
    }
}

/// The name of a value that is not in the list.
pub(crate) const CUSTOM: &str = texts!("Custom");
/// How far the text of a line is inside.
pub(super) const INSET: f32 = 32.;
const LINE: f32 = 88.;
/// The text below a name has no more letters than this in one line.
const ABOUT_LETTERS: usize = 78;
/// The lines are not as wide as this if the small pages of a theme are next to them.
const NEXT_TO_PAGES: f32 = 700.;
const NOTE_LETTERS: usize = 92;
const NOTE_LINE: f32 = 38.;
/// The part of the screen above the keyboard of a TV.
const ABOVE_KEYBOARD: f32 = 0.52;

/// What the theme makes of a line that is not selected. The lines have no lines between them here.
pub(super) fn plain_line(line: Div, paint: &Paint) -> Div {
    resting(Part::SettingLine.at(look::Place::Library), line.rounded(u(16.)), paint).border_0()
}

/// The space around a line, so that two lines with a ground of the theme do not touch each other.
pub(super) fn line_gap() -> f32 {
    let has_ground = Part::SettingLine.at(look::Place::Library).told().is_some();
    if has_ground { 4. } else { 0. }
}

/// What stands in a field, or the example for an empty one.
fn typed_text(
    (field, _, is_secret): (&Entity<InputState>, &Rc<Action>, bool),
    example: &str,
    cx: &App,
) -> (SharedString, bool) {
    let text = field.read(cx).value();
    if text.is_empty() {
        (example.to_owned().into(), true)
    } else if is_secret {
        ("\u{2022}".repeat(text.chars().count()).into(), false)
    } else {
        (text, false)
    }
}

/// The lines that are complete in this height. The selected one is in the middle, if there are more.
pub(super) fn shown(heights: &[f32], at: usize, height: f32) -> Range<usize> {
    let mut start = at;
    let mut above = heights.get(at).map_or(0., |own| own / 2.);
    while start > 0 && above + heights[start - 1] <= height / 2. {
        start -= 1;
        above += heights[start];
    }
    let (mut end, mut used) = (start, 0.);
    while end < heights.len() && (used + heights[end] <= height || end <= at) {
        used += heights[end];
        end += 1;
    }
    while end == heights.len() && start > 0 && used + heights[start - 1] <= height {
        start -= 1;
        used += heights[start];
    }
    start..end
}

/// The line that has to be in the middle. No key leads to the picture or text above the first line that can be selected,
/// so all of it is shown from the start if that line fits, too.
fn middle(heights: &[f32], first: Option<usize>, at: usize, height: f32) -> usize {
    let is_first = first.is_none_or(|first| at <= first);
    if is_first && heights.iter().take(at + 1).sum::<f32>() <= height {
        0
    } else {
        at
    }
}

/// What a line shows.
#[derive(Hash)]
struct Drawn {
    name: SharedString,
    about: SharedString,
    value: SharedString,
    /// The value says what belongs into an empty field.
    is_hint: bool,
    is_selected: bool,
    /// How many lines the sentence or the note has at most.
    lines: usize,
}

impl Desktop {
    /// Selects the line with this name.
    pub(super) fn tv_select_set(&mut self, id: &str) {
        self.tv.place.line_id = id.to_owned();
    }

    /// Keeps the selection on its line when there are others now.
    pub(super) fn tv_keep_set(&mut self, lines: &[Entry]) {
        let place = &mut self.tv.place;
        let at = place.line;
        let same = find(lines, at, |line| line.id == place.line_id && line.can_select());
        let near = || {
            let after = (at..lines.len()).find(|n| lines[*n].can_select());
            let before = || (0..at.min(lines.len())).rev().find(|n| lines[*n].can_select());
            after.or_else(before)
        };
        if same.is_none() && place.spot == Spot::Lines {
            self.tv.moved_at = Some(Instant::now());
        }
        match same.or_else(near) {
            Some(at) => {
                place.line = at;
                place.line_id.clone_from(&lines[at].id);
            }
            None if place.spot == Spot::Lines => {
                place.line = 0;
                place.spot = Spot::Groups;
            }
            None => place.line = 0,
        }
    }

    pub(super) fn tv_press_set(&mut self, line: &Entry, window: &mut Window, cx: &mut Context<Self>) {
        match &line.what {
            What::Press(run) | What::Own(Own { run: Some(run), .. }) => run(self, window, cx),
            What::List(_) => self.tv_open_list(Kind::Choice, cx),
            What::Field(field, _) | What::Secret(field, _) => self.tv_type(field, window, cx),
            What::Editor => Focusable::focus_handle(self.styles.editor().read(cx), cx).focus(window, cx),
            _ => {}
        }
    }

    /// Opens the keyboard for a field, behind the text that is in it.
    pub(super) fn tv_type(&mut self, field: &Entity<InputState>, window: &mut Window, cx: &mut Context<Self>) {
        field.update(cx, |field, cx| {
            let end = field.value().len();
            field.set_selected_range(end..end, cx);
        });
        Focusable::focus_handle(field.read(cx), cx).focus(window, cx);
    }

    /// The button of the keyboard that goes on. False if it belongs to the text.
    pub(crate) fn tv_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.client.is_none() {
            return self.tv_typed_sign_in(window, cx);
        }
        match self.tv.list.as_ref().map(|list| list.kind) {
            Some(Kind::Name(_)) => {
                self.tv_create(window, cx);
                return true;
            }
            Some(Kind::Page(edit::Ask::Field(_))) if self.tv.is_late("enter") => return true,
            Some(Kind::Page(edit::Ask::Field(field))) => {
                self.tv_take_field(field, window, cx);
                return true;
            }
            _ => {}
        }
        match self.tv_form() {
            Some(Form::Search) => self.tv_typed_search(window, cx),
            Some(Form::Settings) => {
                let lines = self.tv_settings_lines(cx);
                let line = lines.get(self.tv.place.line);
                let Some((_, done, _)) = line.and_then(Entry::typed) else {
                    return false;
                };
                self.focus.focus(window, cx);
                done(self, window, cx);
                true
            }
            _ => false,
        }
    }

    /// A field has the keyboard.
    pub(super) fn tv_is_typing(&self, window: &Window, cx: &App) -> bool {
        window.focused(cx).is_some_and(|focused| focused != self.focus)
    }

    /// Where the lines end. The keyboard covers the lower half of the screen.
    pub(super) fn tv_end(&self, window: &Window, cx: &App) -> f32 {
        let bottom = self.tv.screen.1;
        if self.tv_is_typing(window, cx) {
            bottom * ABOVE_KEYBOARD
        } else {
            bottom - 54.
        }
    }

    /// Draws the lines that fit between two heights, in a column with this left edge and width.
    pub(super) fn tv_draw_entries(
        &self,
        lines: &[Entry],
        selected: Option<usize>,
        ((left, width), (top, end)): ((f32, f32), (f32, f32)),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let heights = lines
            .iter()
            .enumerate()
            .map(|(n, line)| line.height(selected == Some(n), width));
        let heights: Vec<_> = heights.collect();
        let first = lines.iter().position(Entry::can_select);
        let at = middle(&heights, first, selected.unwrap_or(0), end - top);
        let shown = shown(&heights, at, end - top);
        let is_more = shown.end < lines.len();
        let mut y = top;
        let mut parts = Vec::new();
        let mut plain = Vec::new();
        for (slot, n) in shown.enumerate() {
            let (line, height) = (&lines[n], heights[n]);
            let gap = if line.can_select() { line_gap() } else { 0. };
            let (start, height) = (y + gap, height - 2. * gap);
            y += heights[n];
            if let Some(line) = self.tv_plain(line, selected == Some(n), window, cx) {
                plain.push((n, (start - top, height, line)));
                continue;
            }
            let part = match &line.what {
                What::Editor => self.tv_draw_editor(selected == Some(n), height),
                What::Face => self.tv_draw_person(),
                What::Own(own) => {
                    let is_selected = selected == Some(n);
                    let key = key((n, own.key, is_selected, width.to_bits(), height.to_bits()));
                    let draw = own.draw.clone();
                    self.tv_part(("line", slot), key, (width, height), cx, || {
                        move |app, _, cx| {
                            let press = cx.listener(move |app, _, window, cx| {
                                app.tv_click_entry(n, window, cx);
                                cx.notify();
                            });
                            let line = draw(app, is_selected, width).size_full();
                            line.on_mouse_down(MouseButton::Left, press).into_any_element()
                        }
                    })
                }
                _ => self.tv_entry_part((slot, n), line, selected == Some(n), (width, height), window, cx),
            };
            parts.push(
                div()
                    .absolute()
                    .left(u(left))
                    .top(u(start))
                    .w(u(width))
                    .h(u(height))
                    .child(part)
                    .into_any_element(),
            );
        }
        parts.extend(is_more.then(|| self.tv_draw_more((left, width), end).into_any_element()));
        parts.push(self.tv_draw_plain(plain, ((left, width), (top, y)), cx));
        parts
    }

    /// What a line shows that is not selected and has only a name and a value.
    fn tv_plain(&self, line: &Entry, is_selected: bool, window: &Window, cx: &App) -> Option<Painted> {
        if is_selected || !line.can_select() || matches!(line.what, What::Editor | What::Own(_)) {
            return None;
        }
        let (value, is_hint) = match line.typed() {
            Some((field, ..)) if Focusable::focus_handle(field.read(cx), cx).is_focused(window) => return None,
            Some(typed) => typed_text(typed, &line.value, cx),
            None => (line.value.clone().into(), false),
        };
        Some(Painted {
            name: line.name.clone().into(),
            value,
            is_hint,
        })
    }

    /// Draws all the lines that are not selected as one part.
    fn tv_draw_plain(
        &self,
        lines: Vec<(usize, (f32, f32, Painted))>,
        ((left, width), (top, end)): ((f32, f32), (f32, f32)),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let content = lines
            .iter()
            .map(|(n, (y, height, line))| (n, y.to_bits(), height.to_bits(), line));
        let key = key((content.collect::<Vec<_>>(), width.to_bits()));
        let part = self.tv_part(("plain", 0), key, (width, end - top), cx, || {
            let places: Rc<[_]> = lines.iter().map(|(n, (y, height, _))| (*n, *y..*y + *height)).collect();
            let lines: Rc<[_]> = lines.into_iter().map(|(_, line)| line).collect();
            move |app, _, cx| {
                let mut frame = Style::default();
                frame.refine(plain_line(div(), &app.tv.paint).style());
                let places = places.clone();
                let press = cx.listener(move |app, event: &MouseDownEvent, window, cx| {
                    let y = (event.position.y - app.tv.bounds.get().top()) / window.rem_size() * 32. - top;
                    if let Some((n, _)) = places.iter().find(|(_, place)| place.contains(&y)) {
                        app.tv_click_entry(*n, window, cx);
                        cx.notify();
                    }
                });
                let lines = list::painted(lines.clone(), INSET, frame, app.tv.paint);
                div()
                    .size_full()
                    .on_mouse_down(MouseButton::Left, press)
                    .child(lines)
                    .into_any_element()
            }
        });
        let place = div().absolute().left(u(left)).top(u(top));
        place.child(part).into_any_element()
    }

    /// Stands below lines that go on further down.
    pub(super) fn tv_draw_more(&self, (left, width): (f32, f32), top: f32) -> Div {
        let more = Icon::new(IconName::ChevronDown).size(u(34.));
        let more = div().text_color(self.tv.paint.dim(0.45)).child(more);
        let place = div().absolute().left(u(left)).top(u(top + 4.)).w(u(width));
        place.flex().justify_center().child(more)
    }

    pub(super) fn tv_entry_part(
        &self,
        (slot, n): (usize, usize),
        line: &Entry,
        is_selected: bool,
        size: (f32, f32),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut drawn = Drawn {
            name: line.name.clone().into(),
            about: line.about.clone().into(),
            value: line.value.clone().into(),
            is_hint: false,
            is_selected,
            lines: match line.what {
                What::Note { .. } => line.note_lines(size.0).max(3),
                _ => line.about_lines(size.0).max(2),
            },
        };
        let kind = std::mem::discriminant(&line.what);
        let mut typed = None;
        if let Some((state, done, is_secret)) = line.typed() {
            let field = state.read(cx);
            (drawn.value, drawn.is_hint) = typed_text((state, done, is_secret), &line.value, cx);
            if Focusable::focus_handle(field, cx).is_focused(window) {
                // The field draws its text and the cursor itself.
                drawn.value = SharedString::default();
                typed = Some(state.clone());
            }
        }
        let is_error = matches!(line.what, What::Note { is_error: true });
        let key = key((
            kind,
            n,
            &drawn,
            is_error,
            typed.is_some(),
            size.1.to_bits(),
            size.0.to_bits(),
        ));
        let draw = match line.what {
            What::Title => Self::tv_draw_title,
            What::Fact => Self::tv_draw_fact,
            What::Note { is_error: false } => Self::tv_draw_note,
            What::Note { is_error: true } => Self::tv_draw_error,
            _ => Self::tv_draw_entry,
        };
        self.tv_part(("line", slot), key, size, cx, || {
            move |app, _, cx| {
                let line = draw(app, &drawn, typed.as_ref()).size_full();
                let press = cx.listener(move |app, _, window, cx| {
                    app.tv_click_entry(n, window, cx);
                    cx.notify();
                });
                line.on_mouse_down(MouseButton::Left, press).into_any_element()
            }
        })
    }

    fn tv_draw_title(&self, line: &Drawn, _: Option<&Entity<InputState>>) -> Div {
        let title = div()
            .truncate()
            .text_size(u(32.))
            .line_height(u(44.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(Part::FormHeading.words(line.name.clone()));
        let title = marked(Part::FormHeading.on(title));
        let place = div().px(u(INSET)).pb(u(10.)).flex().flex_col().justify_end();
        place.child(title)
    }

    fn tv_draw_fact(&self, line: &Drawn, _: Option<&Entity<InputState>>) -> Div {
        let name = div().w(u(240.)).flex_none().text_color(self.tv.paint.dim(0.62));
        div()
            .px(u(INSET))
            .gap(u(40.))
            .flex()
            .items_center()
            .text_size(u(28.))
            .line_height(u(38.))
            .child(name.child(line.name.clone()))
            .child(div().flex_1().min_w_0().truncate().child(line.value.clone()))
    }

    fn tv_draw_note(&self, line: &Drawn, _: Option<&Entity<InputState>>) -> Div {
        let note = div().px(u(INSET)).pt(u(8.)).text_size(u(26.)).line_height(u(NOTE_LINE));
        let text = div().line_clamp(line.lines).text_ellipsis().child(line.name.clone());
        note.text_color(self.tv.paint.dim(0.72)).child(text)
    }

    fn tv_draw_error(&self, line: &Drawn, field: Option<&Entity<InputState>>) -> Div {
        self.tv_draw_note(line, field).text_color(self.tv.paint.error())
    }

    fn tv_draw_entry(&self, line: &Drawn, field: Option<&Entity<InputState>>) -> Div {
        let (paint, is_selected) = (&self.tv.paint, line.is_selected);
        let soft = |selected: f32, other: f32| {
            if is_selected {
                paint.soft(selected)
            } else {
                paint.dim(other)
            }
        };
        let row = div()
            .rounded(u(16.))
            .px(u(INSET))
            .gap(u(32.))
            .flex()
            .items_center()
            .text_size(u(30.))
            .line_height(u(41.));
        let row = plain_line(row, paint);
        let about = (is_selected && !line.about.is_empty()).then(|| {
            div()
                .mt(u(4.))
                .max_w(u(1000.))
                .line_clamp(line.lines)
                .text_ellipsis()
                .text_size(u(24.))
                .line_height(u(33.))
                .font_weight(FontWeight::NORMAL)
                .text_color(soft(0.75, 0.6))
                .child(line.about.clone())
        });
        let name = div().truncate().child(line.name.clone());
        let names = div().flex_1().min_w_0().child(name).children(about);
        let value = div().text_size(u(28.)).font_weight(FontWeight::MEDIUM);
        let value = match field {
            Some(field) => {
                let field = Input::new(field).appearance(false).px_0().h(u(60.)).text_size(u(28.));
                let field = field.line_height(u(41.)).text_color(paint.on_fill).text_right();
                value.w(relative(0.45)).flex_none().child(field)
            }
            None => value
                .max_w(relative(0.55))
                .flex_none()
                .truncate()
                .text_color(soft(
                    if line.is_hint { 0.5 } else { 0.8 },
                    if line.is_hint { 0.4 } else { 0.62 },
                ))
                .child(line.value.clone()),
        };
        button(row, paint, is_selected).child(names).child(value)
    }

    fn tv_draw_editor(&self, is_selected: bool, height: f32) -> AnyElement {
        let paint = &self.tv.paint;
        let editor = Textarea::new(self.styles.editor())
            .appearance(false)
            .h_full()
            .text_size(u(24.));
        let editor = editor.line_height(u(33.)).text_color(paint.ink);
        let frame = div()
            .h(u(height - 24.))
            .rounded(u(16.))
            .p(u(20.))
            .bg(paint.dim(0.08))
            .border(u(4.));
        let color = if is_selected { paint.fill } else { paint.dim(0.) };
        frame
            .border_color(color)
            .overflow_hidden()
            .child(editor)
            .into_any_element()
    }

    /// Who is signed in.
    fn tv_draw_person(&self) -> AnyElement {
        let settings = self.store.get();
        let Some(server) = settings.active() else {
            return div().into_any_element();
        };
        let line = |text: &str, size: f32, height: f32| {
            div()
                .truncate()
                .text_size(u(size))
                .line_height(u(height))
                .child(text.to_owned())
        };
        let names = div()
            .flex_1()
            .min_w_0()
            .child(line(&server.user_name, 40., 54.).font_weight(FontWeight::SEMIBOLD))
            .child(line(&server.name, 28., 38.).text_color(self.tv.paint.dim(0.8)))
            .child(line(&server.address, 24., 33.).text_color(self.tv.paint.dim(0.5)));
        let face = self.tv_face(&server.user_name, 120.);
        let row = div().h(u(152.)).px(u(INSET)).gap(u(32.)).flex().items_center();
        row.child(face).child(names).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{middle, shown};

    #[test]
    fn what_is_above_the_first_line_is_shown() {
        // Who is signed in, a sentence, a title and three lines.
        let lines = [320., 62., 84., 112., 88., 88.];
        let first_line = |at: usize, height: f32| shown(&lines, middle(&lines, Some(3), at, height), height).start;
        assert_eq!(first_line(3, 600.), 0);
        assert_eq!(first_line(4, 600.), 1);
        // The first line does not fit below them.
        assert_eq!(first_line(3, 500.), 1);
        // Without a selection the lines start with the first one.
        assert_eq!(first_line(0, 300.), 0);
    }

    #[test]
    fn only_whole_lines_are_shown() {
        let lines = [84., 88., 88., 88., 88., 88., 88., 88.];
        // All of them fit.
        assert_eq!(shown(&lines, 5, 700.), 0..8);
        // The title above the first line stays, the selection comes to the middle, and the end has no hole.
        assert_eq!(shown(&lines, 1, 400.), 0..4);
        assert_eq!(shown(&lines, 4, 400.), 3..7);
        assert_eq!(shown(&lines, 7, 400.), 4..8);
        // The selected line is there even if nothing fits.
        assert_eq!(shown(&lines, 3, 50.), 3..4);
        assert_eq!(shown(&[], 0, 400.), 0..0);
    }
}
