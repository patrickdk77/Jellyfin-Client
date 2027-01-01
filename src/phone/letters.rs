//! The letters at the right edge of a library. For a finger the whole column is one slider.

use super::{
    Screen,
    parts::{Look, words},
};
use crate::{
    Desktop,
    look::{self, Part},
    tv::LETTERS,
};
use gpui_kit::{prelude::*, *};
use std::{sync::atomic::Ordering, time::Duration};

/// How wide the column is, and what stays free below it, in dp.
const WIDTH: f32 = 30.;
const BELOW: f32 = 8.;
/// The large letter beside the finger, and how far it is from the edge, in dp.
const BUBBLE: f32 = 64.;
/// The list goes to a letter when the finger stays on it so long. The server is asked for every one of them.
const RESTS: Duration = Duration::from_millis(90);
const FILL: u32 = 0x007da9;

/// The finger on the letters.
pub(super) struct Slide {
    /// The page that it belongs to, by its number.
    page: usize,
    /// Where the column was when the finger came. The page moves below it, and the letters stay until it goes.
    top: Pixels,
    height: Pixels,
    finger: Pixels,
    letter: usize,
    /// The list has not gone to the letter yet.
    goes: Option<Task<()>>,
}

/// The letter at a place in the column.
fn letter_at(y: Pixels, top: Pixels, height: Pixels) -> usize {
    let part = (y - top) / height.max(px(1.));
    let count = LETTERS.len();
    (part * count as f32).floor().clamp(0., count as f32 - 1.) as usize
}

/// The place closest to `y` between these two. In a very low window the lower one can be above the upper one.
fn between(y: Pixels, [least, most]: [Pixels; 2]) -> Pixels {
    y.min(most).max(least)
}

impl Desktop {
    /// The column that starts at `top` of the page, and the large letter while a finger is on it.
    pub(super) fn phone_letters(
        &self,
        top: Pixels,
        look: &Look,
        screen: &Screen,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let side = |side: f32| screen.dp(side);
        let below = side(BELOW).max(screen.end() - side(16.));
        let height = (screen.page().size.height - below - top).max(side(100.));
        let slide = self.phone.slide.as_ref();
        let (top, height) = slide.map_or((top, height), |slide| (slide.top, slide.height));
        let step = height / LETTERS.len() as f32;
        // At the start of the page no line has gone up yet.
        let here = self.lines.letter.or_else(|| self.tv_letter_at(0));
        let open = slide.map(|slide| slide.letter).or_else(|| LETTERS.find(here?));
        let size = side(11.).min(step * 0.86);
        let open_ink = if look::now().is_plain() {
            look.ink
        } else {
            look.bright()
        };
        let letters = LETTERS.chars().enumerate().map(|(n, letter)| {
            let is_open = open == Some(n);
            let weight = if is_open { FontWeight::BOLD } else { FontWeight::MEDIUM };
            div()
                .id(("letter", n))
                .role(Role::Button)
                .aria_label(letter.to_string())
                .h(step)
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .text_size(size)
                .line_height(step)
                .font_weight(weight)
                .text_color(if is_open { open_ink } else { look.low() })
                .cursor_pointer()
                .child(letter.to_string())
                .on_click(cx.listener(move |app, _, _, cx| app.go_to_letter(Some(letter), cx)))
        });
        let column = div()
            .id("letters")
            .absolute()
            .top(top)
            .right_0()
            .w(side(WIDTH))
            .h(height)
            // The letters stand a little closer to the edge than the middle.
            .pl(side(4.))
            .children(letters)
            .child(self.phone_letters_touch(cx));
        let bubble = slide.map(|slide| {
            let middle = slide.top + step * (slide.letter as f32 + 0.5);
            let round = side(BUBBLE / 2.);
            let ends = [
                screen.safe.top + side(8.),
                screen.page().size.height - side(BUBBLE + 8.),
            ];
            let bubble = div()
                .absolute()
                .right(side(BUBBLE))
                .top(between(middle - round, ends))
                .size(side(BUBBLE))
                .rounded(round)
                .rounded_br(side(4.))
                .flex()
                .items_center()
                .justify_center()
                .bg(rgb(FILL))
                .text_color(white());
            let bubble = Part::LetterOn
                .font(bubble)
                .bg(look::accent(FILL))
                .text_color(look::on_accent(0xffffff));
            let letter = LETTERS.chars().nth(slide.letter).unwrap_or('#');
            let letter = words(side(30.), 1.2)
                .font_weight(FontWeight::BOLD)
                .child(letter.to_string());
            bubble.child(letter).into_any_element()
        });
        [column.into_any_element()].into_iter().chain(bubble).collect()
    }

    /// Takes the finger on the column, so that gpui makes no click and no scroll of it.
    fn phone_letters_touch(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let app = cx.weak_entity();
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hitbox: Hitbox, window, _| {
                let (other, letters) = (app.clone(), hitbox.clone());
                window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                    let is_start = event.phase == TouchPhase::Started;
                    if !phase.bubble() || (is_start && !hitbox.is_hovered_at(event.position, window)) {
                        return;
                    }
                    let is_taken = app.update(cx, |app, cx| {
                        app.phone_slide_letters(event.phase, event.position.y, hitbox.bounds, cx)
                    });
                    if is_taken.unwrap_or(false) {
                        cx.stop_propagation();
                        if is_start {
                            window.prevent_default();
                        }
                    }
                });
                // A finger that stops a page on the move comes as a scroll from its start to its end.
                window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                    let ScrollDelta::Pixels(delta) = event.delta else {
                        return;
                    };
                    let is_start = event.touch_phase == TouchPhase::Started;
                    if !phase.capture() || (is_start && !letters.is_hovered_at(event.position, window)) {
                        return;
                    }
                    let is_taken = other.update(cx, |app, cx| {
                        let last = app.phone.slide.as_ref().map(|slide| slide.finger);
                        let y = last.filter(|_| !is_start).unwrap_or(event.position.y) + delta.y;
                        app.phone_slide_letters(event.touch_phase, y, letters.bounds, cx)
                    });
                    if is_taken.unwrap_or(false) {
                        cx.stop_propagation();
                        if event.touch_phase == TouchPhase::Ended {
                            window.stop_touch_momentum();
                        }
                    }
                });
            },
        )
        .absolute()
        .inset_0()
    }

    /// Follows the finger on the letters. True if it is one.
    fn phone_slide_letters(
        &mut self,
        phase: TouchPhase,
        y: Pixels,
        column: Bounds<Pixels>,
        cx: &mut Context<Self>,
    ) -> bool {
        if phase == TouchPhase::Started {
            let (top, height) = (column.top(), column.size.height);
            self.phone.slide = Some(Slide {
                page: self.generation.load(Ordering::Relaxed),
                top,
                height,
                finger: y,
                letter: letter_at(y, top, height),
                goes: Some(Self::phone_rests_on_letter(cx)),
            });
            cx.notify();
            return true;
        }
        let Some(slide) = &mut self.phone.slide else {
            return false;
        };
        slide.finger = y;
        let letter = letter_at(y, slide.top, slide.height);
        if letter != slide.letter && phase != TouchPhase::Cancelled {
            slide.letter = letter;
            slide.goes = Some(Self::phone_rests_on_letter(cx));
        }
        if phase != TouchPhase::Moved {
            if phase == TouchPhase::Ended {
                self.phone_go_to_slide(cx);
            }
            self.phone.slide = None;
        }
        cx.notify();
        true
    }

    fn phone_rests_on_letter(cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(RESTS).await;
            let _ = this.update(cx, |app, cx| app.phone_go_to_slide(cx));
        })
    }

    /// Forgets the finger when another page has come under it.
    pub(super) fn phone_follow_slide(&mut self) {
        let page = self.generation.load(Ordering::Relaxed);
        self.phone.slide.take_if(|slide| slide.page != page);
    }

    /// Goes to the letter under the finger, unless the list is there already.
    fn phone_go_to_slide(&mut self, cx: &mut Context<Self>) {
        let slide = self.phone.slide.as_mut();
        let letter = slide.and_then(|slide| {
            drop(slide.goes.take()?);
            LETTERS.chars().nth(slide.letter)
        });
        if letter.is_some() {
            self.go_to_letter(letter, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{LETTERS, between, letter_at};
    use gpui_kit::px;

    #[test]
    fn a_very_low_window_has_a_place_for_the_large_letter() {
        let at = |y: f32, most: f32| between(px(y), [px(8.), px(most)]);
        assert_eq!(
            [at(-20., 600.), at(300., 600.), at(700., 600.)],
            [px(8.), px(300.), px(600.)]
        );
        // `clamp` ends the app when the ends are the wrong way round.
        assert_eq!([at(-20., 0.), at(300., 0.)], [px(8.); 2]);
    }

    #[test]
    fn a_finger_finds_every_letter_and_keeps_the_last_one_beyond_the_end() {
        let at = |y: f32| letter_at(px(y), px(128.), px(270.));
        for n in 0..LETTERS.len() {
            assert_eq!(at(128. + n as f32 * 10. + 5.), n);
        }
        assert_eq!([at(0.), at(127.), at(398.), at(700.)], [0, 0, 26, 26]);
        // A column without a height does not end the app.
        assert_eq!(letter_at(px(5.), px(0.), px(0.)), 26);
    }
}
