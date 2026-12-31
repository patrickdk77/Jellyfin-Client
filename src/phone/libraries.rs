//! All libraries of the server, favorites, playlists and the pages of plugins.

use super::{
    PhonePage, Screen,
    frame::{Lead, Line},
    parts::{End, Entry, Look, words},
};
use crate::{
    Desktop, browse,
    browse::Page,
    look::Part,
    tv::{self, Shape},
};
use gpui_kit::{assets::IconName, component::Icon, prelude::*, *};
use jfc_core::api::Item;
use jfc_text::t;
use std::sync::atomic::Ordering;

/// The height of a line with a picture and its picture, in dp.
const LINE: f32 = 76.;
const PICTURE: [f32; 2] = [112., 63.];
/// The lines without a picture, and the ones that stand next to those with one.
const ENTRY: f32 = 60.;
pub(super) const BESIDE: f32 = 72.;
/// The width that two columns need.
const TWO: f32 = 600.;

/// The page of a library of `Desktop::libraries`.
pub(super) fn page_of((id, name, kind): &(String, String, String)) -> Page {
    let options = browse::LibraryOptions {
        kind: kind.clone(),
        ..Default::default()
    };
    Page::Library(id.clone(), name.clone(), options)
}

impl Screen {
    /// Whether the lines of a page stand in two columns.
    pub(super) fn has_columns(&self) -> bool {
        self.page().size.width >= self.dp(TWO)
    }
}

impl Desktop {
    /// The libraries of the page. Live TV has a place of its own, and there is a line for the playlists.
    fn phone_libraries_shown(&self, item: &Item) -> bool {
        match item.collection_type.as_deref() {
            Some("livetv") => !self.phone_has_live(),
            Some("playlists") => false,
            _ => true,
        }
    }

    pub(super) fn phone_libraries(&mut self, screen: &Screen, window: &Window, cx: &mut Context<Self>) -> PhonePage {
        let look = self.phone_look();
        let side = |side: f32| screen.dp(side);
        let views: &[Item] = self.content.rows.first().map_or(&[], |(_, views)| views);
        let views = views.iter().enumerate();
        let views = views.filter(|(_, item)| self.phone_libraries_shown(item));
        let lines: Vec<_> = views
            .map(|(n, item)| self.phone_library(n, item, &look, screen, window, cx))
            .collect();
        let mut others = vec![
            Entry::new(IconName::Heart, t!("Favorites"), |app, _, cx| {
                app.go(Page::Favorites, cx)
            }),
            Entry::new(IconName::ListMusic, t!("Playlists"), |app, _, cx| {
                app.go(Page::Playlists, cx)
            }),
        ];
        if self.has_downloads_page() {
            others.push(Entry::new(IconName::Download, t!("Downloads"), |app, _, cx| {
                app.go(Page::Downloads(None), cx)
            }));
        }
        others.extend(self.plugins.pages().map(|(name, route)| {
            let page = Page::Custom(route.to_owned());
            let entry = Entry::new(IconName::Puzzle, name.to_owned(), move |app, _, cx| {
                app.go(page.clone(), cx)
            });
            entry.second(t!("Page of a plugin"))
        }));
        let has_columns = screen.has_columns();
        let height = if has_columns { BESIDE } else { ENTRY };
        let others = others.into_iter().enumerate();
        let others = others.map(|(n, entry)| {
            let entry = entry.end(if has_columns { End::Nothing } else { End::Arrow });
            let line = self.phone_entry(screen, ("entry", n), entry, [height, 16.], cx);
            line.into_any_element()
        });
        let others: Vec<_> = others.collect();
        let rule = (!lines.is_empty() && !has_columns).then(|| self.phone_rule(screen, look.rule()));
        let view = div()
            .id(("libraries", self.generation.load(Ordering::Relaxed)))
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .pt(screen.room())
            .pb(screen.end());
        let view = if has_columns {
            let margin = side(screen.margin() - 16.);
            let columns = div().px(margin).grid().grid_cols(2).gap_y(side(6.));
            view.child(columns.children(lines).children(others))
        } else {
            view.children(lines).children(rule).children(others)
        };
        PhonePage {
            line: Some(Line {
                lead: Lead::Nothing,
                ..Line::new(t!("Libraries"))
            }),
            content: view.into_any_element(),
        }
    }

    /// A library with its picture.
    fn phone_library(
        &self,
        n: usize,
        item: &Item,
        look: &Look,
        screen: &Screen,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let side = |side: f32| screen.dp(side);
        let picture = PICTURE.map(side);
        let image = self.phone_art(item, Shape::Wide, picture[0], 0., window);
        let sign = tv::library_icon(item.collection_type.as_deref().unwrap_or_default());
        let picture = self.phone_frame_of(image, sign, picture, look, screen);
        let page = page_of(&(
            item.id.clone(),
            item.name.clone(),
            item.collection_type.clone().unwrap_or_default(),
        ));
        let name = words(side(16.), 1.35).font_weight(FontWeight::SEMIBOLD);
        let has_columns = screen.has_columns();
        let arrow = (!has_columns).then(|| {
            let arrow = Icon::new(IconName::ChevronRight).size(side(20.));
            div().flex_none().opacity(0.55).child(arrow)
        });
        div()
            .id(("library", n))
            .role(Role::Button)
            .aria_label(item.name.clone())
            .flex_none()
            .h(side(if has_columns { BESIDE } else { LINE }))
            .px(side(16.))
            .flex()
            .items_center()
            .gap(side(14.))
            .cursor_pointer()
            .child(picture)
            .child(
                self.phone_card_words(name, Part::LibraryText, look)
                    .flex_1()
                    .min_w_0()
                    .child(item.name.clone()),
            )
            .children(arrow)
            .on_click(cx.listener(move |app, _, _, cx| app.go(page.clone(), cx)))
            .into_any_element()
    }
}
