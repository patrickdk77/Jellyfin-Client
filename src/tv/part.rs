use super::*;
use std::hash::{DefaultHasher, Hash, Hasher};

type Draw = Box<dyn Fn(&mut Desktop, &mut Window, &mut Context<Desktop>) -> AnyElement>;

/// The parts by their place on the screen, with the key of what they show.
pub(super) type Parts = HashMap<(&'static str, usize), (u64, Entity<Part>)>;

/// A part of the page that is drawn again only when something in it has changed. A key press moves the selection and
/// leaves the rest as it is, which saves most of the time on a slow processor.
pub(super) struct Part {
    app: WeakEntity<Desktop>,
    draw: Draw,
}

impl Render for Part {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let part = self.app.update(cx, |app, cx| (self.draw)(app, window, cx));
        part.unwrap_or_else(|_| div().into_any_element())
    }
}

pub(super) fn key(content: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    content.hash(&mut hasher);
    hasher.finish()
}

impl Desktop {
    /// Draws a part with a fixed size. `name` is its place on the screen, and `key` stands for everything that it
    /// shows, without the colors.
    pub(super) fn tv_part<D>(
        &self,
        name: (&'static str, usize),
        key: u64,
        size: (f32, f32),
        cx: &mut Context<Self>,
        draw: impl FnOnce() -> D,
    ) -> AnyElement
    where
        D: Fn(&mut Self, &mut Window, &mut Context<Self>) -> AnyElement + 'static,
    {
        let key = key ^ self.tv.look;
        let mut parts = self.tv.parts.borrow_mut();
        let known = parts.get(&name).filter(|(known, _)| *known == key);
        let part = match known {
            Some((_, part)) => part.clone(),
            // A view that changes while the page is drawn would show its old content once more, so it is a new one.
            None => {
                let (app, draw) = (cx.weak_entity(), Box::new(draw()));
                let part = cx.new(|_| Part { app, draw });
                parts.insert(name, (key, part.clone()));
                part
            }
        };
        let style = StyleRefinement::default().w(u(size.0)).h(u(size.1)).flex_none();
        part.cached(style).into_any_element()
    }
}
