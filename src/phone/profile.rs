//! The profile on a phone: the picture, the code of another device, and the password.

use super::{
    Screen,
    choices::Line,
    parts::{Kind, Look, words},
    settings::Part,
};
use crate::{Desktop, InputEvent, InputState};
use gpui_kit::{prelude::*, *};
use jfc_text::t;

/// The picture of the user, in dp.
const FACE: f32 = 84.;

/// The field for the code of another device. The button of the keyboard does the same as the one below it.
struct Code {
    field: Entity<InputState>,
    _done: Subscription,
}

/// The three fields for the password, and what the button of the keyboard does in them.
struct Passwords {
    fields: [Entity<InputState>; 3],
    _next: [Subscription; 3],
}

impl Desktop {
    pub(super) fn phone_profile_parts(
        &mut self,
        look: &Look,
        screen: &Screen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let side = |side: f32| screen.dp(side);
        let change = if self.saving_profile {
            t!("Saving...")
        } else {
            t!("Change picture")
        };
        let change = div()
            .id("avatar-upload")
            .role(Role::Button)
            .aria_label(change)
            .h(side(48.))
            .px(side(14.))
            .flex()
            .items_center()
            .cursor_pointer()
            .child(
                words(side(14.), 1.35)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(look.bright())
                    .child(change),
            )
            .on_click(cx.listener(|app, _, _, cx| app.change_avatar(cx)));
        let picture = div().pt(side(8.)).pb(side(8.)).flex().flex_col().items_center();
        let picture = picture.child(self.phone_face(side(FACE))).child(change);
        let app = cx.weak_entity();
        let code = window.use_keyed_state("phone-code", cx, |window, cx| {
            let field = cx.new(|cx| {
                let field = InputState::new(window, cx).placeholder("123456");
                field.input_action(TextInputAction::Done)
            });
            let done = cx.subscribe_in(&field, window, move |_, field, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    let _ = app.update(cx, |app, cx| app.approve_device(field, window, cx));
                }
            });
            Code { field, _done: done }
        });
        let code = code.read(cx).field.clone();
        let cross = self.phone_empty_button(screen, &code, cx);
        let name = t!("Code that Quick Connect shows on your own device");
        let field = self.phone_field((&name.into(), &code), cross, look, screen, window, cx);
        let approve = self.phone_wide_button(screen, "authorize", t!("Approve device"), None, Kind::Main);
        let approve = approve.on_click(cx.listener(move |app, _, window, cx| {
            app.approve_device(&code, window, cx);
        }));
        let warning = div()
            .pt(side(8.))
            .pb(side(8.))
            .text_size(side(13.))
            .line_height(side(17.55))
            .text_color(look.low())
            .child(t!("Never enter a code that somebody has sent you."));
        // The keyboard of a phone on its side leaves no room for the button below the field.
        let form = if screen.is_low() {
            let line = div().flex().items_end().gap(side(10.)).child(field.flex_1());
            line.child(approve.flex_none().mb(side(1.)))
        } else {
            div().child(field).child(approve.w_full().mt(side(12.)))
        };
        let form = div().px(side(16.)).child(form).child(warning);
        let password = Line::open(t!("Change password"), |app, _, cx| {
            app.phone_open_part(Part::Password, cx)
        });
        vec![
            picture.into_any_element(),
            self.phone_group_title(t!("Sign in another device"), look, screen)
                .into_any_element(),
            form.into_any_element(),
            self.phone_rule(screen, look.rule()).into_any_element(),
            self.phone_set_line("password", password, look, screen, cx),
        ]
    }

    pub(super) fn phone_password_parts(
        &self,
        look: &Look,
        screen: &Screen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let side = |side: f32| screen.dp(side);
        let app = cx.weak_entity();
        let state = window.use_keyed_state("phone-passwords", cx, |window, cx| {
            let fields = [TextInputAction::Next, TextInputAction::Next, TextInputAction::Done]
                .map(|action| cx.new(|cx| InputState::new(window, cx).masked(true).input_action(action)));
            let next = std::array::from_fn(|n| {
                let app = app.clone();
                cx.subscribe_in(
                    &fields[n],
                    window,
                    move |state: &mut Passwords, _, event: &InputEvent, window, cx| {
                        if !matches!(event, InputEvent::PressEnter { .. }) {
                            return;
                        }
                        match state.fields.get(n + 1) {
                            Some(next) => next.read(cx).focus_handle(cx).focus(window, cx),
                            None => {
                                let fields = state.fields.clone();
                                let _ = app.update(cx, |app, cx| app.change_password(&fields, window, cx));
                            }
                        }
                    },
                )
            });
            Passwords { fields, _next: next }
        });
        let fields = state.read(cx).fields.clone();
        let names = [
            (t!("Current password"), "eye-old"),
            (t!("New password"), "eye-new"),
            (t!("New password again"), "eye-again"),
        ];
        let lines = names.into_iter().zip(&fields).map(|((name, id), field)| {
            let eye = self.phone_eye_button(screen, id, field, window, cx);
            self.phone_field((&name.into(), field), Some(eye), look, screen, window, cx)
        });
        let lines: Vec<_> = lines.collect();
        let name = if self.saving_profile {
            t!("Saving...")
        } else {
            t!("Update password")
        };
        let button = self.phone_wide_button(screen, "change-password", name, None, Kind::Main);
        let button = button.w_full().on_click(cx.listener(move |app, _, window, cx| {
            app.change_password(&fields, window, cx);
        }));
        let form = div().px(side(16.)).pt(side(8.)).flex().flex_col().gap(side(14.));
        vec![form.children(lines).child(button).into_any_element()]
    }
}
