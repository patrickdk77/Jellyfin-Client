//! The titles of a library as a list, with their descriptions.
use super::{
    card::{Seat, Shape, caption},
    home::plot,
    *,
};
use crate::photos::date_taken;

/// From the picture to the text.
pub(super) const GAP: f32 = 40.;
/// Longer lines are hard to read.
pub(super) const WIDTH: f32 = 1400.;
/// From one picture to the next.
pub(super) const BELOW: f32 = 36.;

/// How wide the picture is.
pub(super) fn picture(shape: Shape) -> f32 {
    match shape {
        Shape::Poster => 112.,
        Shape::Wide => 288.,
        Shape::Square => 160.,
    }
}

impl Desktop {
    /// The name of a title, the line that is below it on a card, and the first lines of its description. `slot` is the
    /// place on the screen.
    pub(super) fn tv_detail(
        &self,
        slot: usize,
        at: usize,
        is_selected: bool,
        shape: Shape,
        size: (f32, f32),
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        const LINES: usize = 2;
        let item = self.tv_item(at)?;
        let [name, note] = if item.kind == "Photo" {
            let time = date_taken(item, &self.settings.ui.date_format, clock_format());
            [item.name.clone(), time.unwrap_or_default()]
        } else {
            caption(item, self.settings.ui.episode_format.as_ref(), false)
        };
        // More than there is room for, by the usual width of a letter.
        let letters = (size.0 * 0.08) as usize * (LINES + 1);
        let text: String = plot(item).chars().take(letters).collect();
        let key = key((&name, &note, &text, is_selected, at));
        Some(self.tv_part(("detail", slot), key, size, cx, || {
            move |app, _, cx| {
                let (paint, finish) = (&app.tv.paint, &app.tv.finish[shape as usize]);
                let mut title = div()
                    .truncate()
                    .text_size(u(32.))
                    .line_height(u(44.))
                    .text_color(paint.ink)
                    .child(name.clone());
                title.text_style().refine(&finish.title);
                let mut note = div()
                    .truncate()
                    .text_size(u(26.))
                    .line_height(u(36.))
                    .text_color(paint.dim(if is_selected { 0.85 } else { 0.6 }))
                    .child(note.clone());
                note.text_style().refine(&finish.detail);
                let plot = div()
                    // Room for letters that reach over to the left, like j.
                    .ml(u(-6.))
                    .pl(u(6.))
                    .mt(u(8.))
                    .text_size(u(26.))
                    .line_height(u(38.))
                    .text_color(paint.dim(if is_selected { 0.85 } else { 0.7 }))
                    .line_clamp(LINES)
                    .text_ellipsis()
                    .child(text.clone());
                div()
                    .size_full()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |app, _, window, cx| {
                            app.tv_press_card(Seat::Grid { first: at }, 0, window, cx);
                            cx.notify();
                        }),
                    )
                    .child(title.when(is_selected, |d| d.font_weight(FontWeight::SEMIBOLD)))
                    .child(note)
                    .children((!text.is_empty()).then_some(plot))
                    .into_any_element()
            }
        }))
    }
}
