//! Fields for text. The one that somebody types into, and the button below it, stay above the keyboard.

use super::{
    Screen,
    parts::{Look, field_colors, words},
};
use crate::{
    Desktop, InputState,
    look::{Part, Place},
};
use gpui_kit::{
    assets::IconName,
    component::{Icon, input::Input},
    prelude::*,
    *,
};
use jfc_text::t;

/// The height of a field, and of the line with its name above it, in dp.
const FIELD: f32 = 50.;
const NAME: f32 = 24.;
/// What has to be above the keyboard too: the button that belongs to a field.
const BELOW: f32 = 74.;

/// The field that the page was scrolled for, and the height of the keyboard then.
pub(super) type Kept = (EntityId, Pixels);

/// How far a page has to scroll, so that a field and the button `below` it are in view. `field` and `view` are the upper
/// and the lower end. The name above the field, which starts `name` higher, is more important than the button.
fn way_to(field: [Pixels; 2], view: [Pixels; 2], name: Pixels, below: Pixels) -> Pixels {
    let down = field[1] + below - view[1];
    down.max(px(0.)).min(field[0] - name - view[0])
}

impl Desktop {
    /// Whether somebody types into this field.
    pub(super) fn phone_types_in(input: &Entity<InputState>, window: &Window, cx: &App) -> bool {
        input.read(cx).focus_handle(cx).is_focused(window)
    }

    /// A field with its name above it. `end` is a button at its right end.
    pub(super) fn phone_field(
        &self,
        (name, input): (&SharedString, &Entity<InputState>),
        end: Option<Stateful<Div>>,
        look: &Look,
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let field = self.phone_bare_field((name, input), end, look, screen, window, cx);
        let name = words(screen.dp(13.), 1.35)
            .text_color(look.soft(0.72))
            .map(|d| self.phone_card_words(d, Part::FieldName, look))
            .child(name.clone());
        // A sentence can need more than one line.
        let name = name.when(!screen.is_low(), |d| d.whitespace_normal().line_clamp(3));
        let name = name.min_h(screen.dp(NAME)).pb(screen.dp(6.));
        div().min_w_0().child(name).child(field)
    }

    /// The same without the name, which only a screen reader says.
    pub(super) fn phone_bare_field(
        &self,
        (name, input): (&SharedString, &Entity<InputState>),
        end: Option<Stateful<Div>>,
        look: &Look,
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let side = |side: f32| screen.dp(side);
        let is_open = Self::phone_types_in(input, window, cx);
        let (line, color) = if is_open {
            (2., look.sign())
        } else {
            (1., look.ink.opacity(0.28))
        };
        let (ground, ink) = field_colors(Part::Field, 0.05, look);
        let focus = input.clone();
        let text = Input::new(input)
            .appearance(false)
            .text_color(ink)
            .aria_label(name.clone());
        div()
            .id(name.clone())
            .relative()
            .h(side(FIELD))
            .pl(side(12. - line))
            .pr(side(2.))
            .flex()
            .items_center()
            .rounded(side(10.))
            .map(|d| Part::Field.at(Place::Home).round(d))
            .border(side(line))
            .border_color(color)
            .bg(ground)
            .text_color(ink)
            .text_size(side(16.))
            .child(div().flex_1().min_w_0().child(text))
            .children(end)
            .when(is_open, |d| d.child(self.phone_keeps_in_view(input.entity_id(), cx)))
            .on_click(move |_, window, cx| focus.read(cx).focus_handle(cx).focus(window, cx))
    }

    /// The cross that empties a field.
    pub(super) fn phone_empty_button(
        &self,
        screen: &Screen,
        input: &Entity<InputState>,
        cx: &App,
    ) -> Option<Stateful<Div>> {
        if input.read(cx).value().is_empty() {
            return None;
        }
        let input = input.clone();
        let cross = self.phone_button(screen, "empty", Icon::new(IconName::Close), 20.);
        let cross = cross.role(Role::Button).aria_label(t!("Clear"));
        Some(cross.on_click(move |_, window, cx| {
            cx.stop_propagation();
            input.update(cx, |input, cx| input.set_value("", window, cx));
            input.read(cx).focus_handle(cx).focus(window, cx);
        }))
    }

    /// The eye that shows what stands in the field for a password.
    pub(super) fn phone_eye_button(
        &self,
        screen: &Screen,
        id: &'static str,
        input: &Entity<InputState>,
        window: &Window,
        cx: &App,
    ) -> Stateful<Div> {
        if Self::phone_types_in(input, window, cx) {
            self.phone.secret.set(Some(input.entity_id()));
        }
        let is_hidden = input.read(cx).presentation().is_masked();
        let (icon, name) = if is_hidden {
            (IconName::Eye, t!("Show password"))
        } else {
            (IconName::EyeOff, t!("Hide password"))
        };
        let input = input.clone();
        let eye = self.phone_button(screen, id, Icon::new(icon), 21.);
        let eye = eye.role(Role::Button).aria_label(name);
        eye.on_click(move |_, window, cx| {
            cx.stop_propagation();
            input.update(cx, |input, cx| input.set_masked(!is_hidden, window, cx));
        })
    }

    /// Scrolls the page when the keyboard opens over the field that this lies in.
    fn phone_keeps_in_view(&self, id: EntityId, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let app = cx.weak_entity();
        let measure = canvas(
            move |field: Bounds<Pixels>, window, cx| {
                let _ = app.update(cx, |app, _| app.phone_scroll_to(id, field, window));
            },
            |_, _, _, _| (),
        );
        measure.absolute().inset_0()
    }

    fn phone_scroll_to(&mut self, id: EntityId, field: Bounds<Pixels>, window: &mut Window) {
        // A sheet stands above the keyboard anyway, and the page below it stays where it is.
        if self.phone_sheet_kind() != 0 {
            return;
        }
        let screen = self.phone_screen(window);
        let kept = Some((id, screen.keyboard));
        // The user can scroll on afterwards.
        if std::mem::replace(&mut self.phone.raised, kept) == kept || screen.keyboard == px(0.) {
            return;
        }
        let view = self.scroll.bounds();
        let way = way_to(
            [field.top(), field.bottom()],
            [view.top(), view.bottom()],
            screen.dp(NAME),
            screen.dp(BELOW),
        );
        if way != px(0.) {
            let offset = self.scroll.offset();
            self.scroll.set_offset(point(offset.x, offset.y - way));
            window.request_animation_frame();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::way_to;
    use gpui_kit::px;

    #[test]
    fn a_field_with_its_name_and_its_button_is_above_the_keyboard() {
        let way = |top: f32, view: [f32; 2]| way_to([top, top + 50.].map(px), view.map(px), px(24.), px(74.));
        // Everything is in view.
        assert_eq!(way(200., [80., 400.]), px(0.));
        // The keyboard covers the button, or all of it.
        assert_eq!(way(300., [80., 400.]), px(24.));
        assert_eq!(way(600., [80., 400.]), px(324.));
        // On a phone on its side there is no room for the button, but the name stays.
        assert_eq!(way(300., [0., 120.]), px(276.));
        // It was scrolled away at the upper end.
        assert_eq!(way(60., [80., 400.]), px(-44.));
    }
}
