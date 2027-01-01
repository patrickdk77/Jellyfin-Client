//! The sheet with the sorting and the filters of a library, and the one behind its dots.

use super::{
    Screen,
    card::can_choose,
    dialog::Parts,
    frame::Sheet,
    parts::{Entry, Kind, sheet_ink},
    sheet::{End, phone_head, shown},
};
use crate::{
    Desktop,
    browse::{self, LibraryOptions, Page},
    look,
    media::{FilterOptions, filter_choices},
    tv,
};
use gpui_kit::{assets::IconName, component::Icon, prelude::*, *};
use jfc_text::{t, texts};

/// The height of a line, in dp.
const LINE: f32 = 48.;
const ENTRY: f32 = 52.;

/// A filter that is on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Filter {
    /// One of `browse::FILTERS`.
    Show,
    /// One of `browse::FACETS`.
    Facet(usize),
}

/// The name of what one of `browse::FACETS` is set to. Some values only have a name in the list of the server. That one
/// can have thousands, and the page asks in every frame.
fn facet_name(facet: usize, options: &LibraryOptions, facets: Option<&FilterNames>) -> String {
    let value = &options.facets[facet];
    let of_server = facets.and_then(|facets| facets.get(facet)).into_iter().flatten();
    let own = filter_choices(facet, &Default::default(), options.item_kind());
    let mut names = of_server.chain(&own);
    let name = names.find(|(other, _)| other == value);
    name.map_or(value, |(_, name)| name).clone()
}

type FilterNames = <FilterOptions as std::ops::Deref>::Target;

/// The filters that are on, each with its name. What has opened the list is a part of its title.
pub(super) fn active(options: &LibraryOptions, facets: Option<&FilterNames>) -> Vec<(Filter, String)> {
    let show = (options.filter > 0).then(|| (Filter::Show, t(browse::FILTERS[options.filter].0).to_owned()));
    let set = (0..options.facets.len()).filter(|facet| !options.facets[*facet].is_empty());
    let set = set.filter(|facet| options.opened != Some(*facet));
    let set = set.map(|facet| (Filter::Facet(facet), facet_name(facet, options, facets)));
    show.into_iter().chain(set).collect()
}

impl Desktop {
    /// Changes the sorting or a filter. The page behind the sheet follows.
    pub(super) fn phone_change_view(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut LibraryOptions)) {
        self.change_view(cx, change);
        self.phone_load_filters(cx);
    }

    /// Asks what the library can be filtered by while the list is open. An answer for the page before does not count.
    fn phone_load_filters(&mut self, cx: &mut Context<Self>) {
        let is_open = matches!(self.phone.sheet, Some(Sheet::Filter | Sheet::Facet(_)));
        if is_open && self.tv.facets.is_none() {
            self.load_filters(cx, |app, facets| app.tv.facets = Some(facets));
        }
    }

    pub(super) fn phone_open_filters(&mut self, cx: &mut Context<Self>) {
        self.phone.library.filters_at = px(0.);
        self.phone_open_sheet(Sheet::Filter, cx);
        self.phone_load_filters(cx);
    }

    /// Lets a list begin where it was, or at the value that is set.
    pub(super) fn phone_show_filter(&mut self, screen: &Screen) {
        let line = match (&self.phone.sheet, &self.page) {
            (Some(Sheet::Filter), _) => self.phone.library.filters_at,
            (Some(Sheet::Facet(facet)), Page::Library(_, _, options)) => {
                let facet = *facet;
                let facets = self.tv.facets.as_deref();
                let choices = facets.map(|facets| filter_choices(facet, facets, options.item_kind()));
                let mut choices = choices.into_iter().flatten();
                let at = choices.position(|(value, _)| value == options.facets[facet]);
                // Two lines above it show that the list goes on there.
                screen.dp(LINE) * -(at.unwrap_or(0).saturating_sub(2) as f32)
            }
            _ => return,
        };
        self.phone.list.set_offset(point(px(0.), line));
    }

    /// A button that is only words.
    pub(super) fn phone_text_button(
        &self,
        screen: &Screen,
        id: &'static str,
        name: &'static str,
        color: Hsla,
    ) -> Stateful<Div> {
        let side = |side: f32| screen.dp(side);
        div()
            .id(id)
            .role(Role::Button)
            .aria_label(name)
            .flex_none()
            .h(side(48.))
            .min_w(side(48.))
            .px(side(12.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .text_size(side(14.))
            .line_height(side(19.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(color)
            .child(name)
    }

    /// Choices next to each other, below the name of what they are for.
    fn phone_choices_line(&self, name: &'static str, pills: Vec<AnyElement>, screen: &Screen) -> AnyElement {
        let side = |side: f32| screen.dp(side);
        let name = self
            .phone_look()
            .weaken(div(), 0.6)
            .text_size(side(13.))
            .line_height(side(18.))
            .mb(side(2.))
            .child(name);
        let line = div().flex_none().px(side(16.)).pt(side(8.)).child(name);
        line.child(div().flex().flex_wrap().gap_x(side(8.)).children(pills))
            .into_any_element()
    }

    /// One sheet for the sorting and the filters.
    pub(super) fn phone_filters(&self, screen: &Screen, cx: &mut Context<Self>) -> Option<Parts> {
        let Page::Library(_, _, options) = &self.page else {
            return None;
        };
        // The accent of a theme can let the ground through.
        let color = self.phone_bright().alpha(1.);
        let clear = tv::is_filtered(options).then(|| self.phone_clear(color, screen, cx));
        let head = phone_head(screen, t!("Sort and filter").into(), None, clear.into_iter().collect());
        let colors = |is_on: bool| {
            if is_on {
                [white(), black().opacity(0.93)]
            } else {
                [white().opacity(0.1), white()]
            }
        };
        let sorts = browse::SORTS.iter().enumerate().map(|(n, (name, _))| {
            let (is_on, is_down) = (options.sort == n, options.descending);
            let sign = match is_down {
                true => IconName::ArrowDown,
                false => IconName::ArrowUp,
            };
            let direction = if is_down { t!("Descending") } else { t!("Ascending") };
            let label = if is_on {
                format!("{}, {direction}", t(name))
            } else {
                t(name).to_owned()
            };
            self.phone_filter_pill(
                screen,
                ("sort", n),
                t(name),
                is_on.then_some(sign),
                (Some(is_on), colors(is_on)),
            )
            .aria_label(label)
            .aria_selected(is_on)
            .on_click(cx.listener(move |app, _, _, cx| {
                app.phone_change_view(cx, |options| {
                    if options.sort == n {
                        options.descending = !options.descending;
                    } else {
                        options.sort = n;
                    }
                });
            }))
            .into_any_element()
        });
        let sorts = self.phone_choices_line(t!("Sort by"), sorts.collect(), screen);
        let filters = browse::FILTERS.iter().enumerate().map(|(n, (name, _))| {
            let is_on = options.filter == n;
            self.phone_filter_pill(screen, ("show", n), t(name), None, (Some(is_on), colors(is_on)))
                .aria_selected(is_on)
                .on_click(cx.listener(move |app, _, _, cx| {
                    if !is_on {
                        app.phone_change_view(cx, |options| options.filter = n);
                    }
                }))
                .into_any_element()
        });
        let filters = self.phone_choices_line(t!("Show"), filters.collect(), screen);
        let mut lines = vec![sorts, filters, div().flex_none().h(screen.dp(8.)).into_any_element()];
        let Some(facets) = self.tv.facets.as_deref() else {
            lines.push(self.phone_no_choices(screen));
            return Some((head, lines));
        };
        let facets = browse::FACETS.iter().enumerate().filter_map(|(n, (name, _))| {
            // The first choice only switches it off.
            let has_choices = filter_choices(n, facets, options.item_kind()).len() > 1;
            let value = if options.facets[n].is_empty() {
                String::new()
            } else {
                facet_name(n, options, Some(facets))
            };
            let line = has_choices.then(|| {
                let label = if value.is_empty() {
                    t(name).to_owned()
                } else {
                    format!("{}, {value}", t(name))
                };
                let words = [t(name).into(), value.into()];
                self.phone_line(screen, ("facet", n), None, words, End::Arrow)
                    .aria_label(label)
            })?;
            let line = line.role(Role::Button).on_click(cx.listener(move |app, _, _, cx| {
                app.phone.library.filters_at = app.phone.list.offset().y;
                app.phone_open_sheet(Sheet::Facet(n), cx);
            }));
            Some(line.into_any_element())
        });
        lines.extend(facets);
        Some((head, lines))
    }

    /// Stands in the place of the filters that only the server knows.
    fn phone_no_choices(&self, screen: &Screen) -> AnyElement {
        let text = if self.tv.facets_failed {
            t!("This could not be loaded")
        } else {
            t!("Loading...")
        };
        self.phone_note(text, screen)
    }

    /// Everything that one of the filters can be set to. There can be hundreds, so only the ones in view are there.
    pub(super) fn phone_facet(&self, facet: usize, screen: &Screen, cx: &mut Context<Self>) -> Option<Parts> {
        let Page::Library(_, _, options) = &self.page else {
            return None;
        };
        let back = self.phone_back_to(Sheet::Filter, screen, cx);
        let head = phone_head(screen, t(browse::FACETS[facet].0).into(), Some(back), Vec::new());
        let Some(facets) = self.tv.facets.as_deref() else {
            return Some((head, vec![self.phone_no_choices(screen)]));
        };
        let choices = filter_choices(facet, facets, options.item_kind());
        let (line, list) = (screen.dp(LINE), &self.phone.list);
        let height = list.bounds().size.height.max(screen.size.height / 2.);
        let range = shown(-list.offset().y, height, line, choices.len());
        let room = |count: usize| div().flex_none().h(line * count as f32).into_any_element();
        let mut lines = vec![room(range.start)];
        for n in range.clone() {
            let (value, name) = choices[n].clone();
            let end = if options.facets[facet] == value {
                End::Check
            } else {
                End::Nothing
            };
            let name = SharedString::from(name);
            let words = [name.clone(), SharedString::default()];
            let line = self.phone_line(screen, ("choice", n), None, words, end);
            let line = line.h(screen.dp(LINE)).overflow_hidden();
            let line = line.role(Role::Button).aria_label(name);
            let line = line.on_click(cx.listener(move |app, _, _, cx| {
                let value = value.clone();
                app.phone_open_sheet(Sheet::Filter, cx);
                app.phone_change_view(cx, |options| options.facets[facet] = value);
            }));
            lines.push(line.into_any_element());
        }
        lines.push(room(choices.len() - range.end));
        Some((head, lines))
    }

    /// The button below the filters, which closes them.
    pub(super) fn phone_filter_foot(&self, screen: &Screen, cx: &mut Context<Self>) -> Option<Div> {
        if !matches!(self.phone.sheet, Some(Sheet::Filter)) || !matches!(self.page, Page::Library(..)) {
            return None;
        }
        let side = |side: f32| screen.dp(side);
        let button = self.phone_wide_button(screen, "show", self.phone_show_words(), None, Kind::Main);
        let button = button.w_full().on_click(cx.listener(|app, _, _, cx| {
            app.phone.sheet = None;
            cx.notify();
        }));
        Some(div().flex_none().px(side(16.)).pt(side(10.)).pb(side(6.)).child(button))
    }

    /// What can be done with the whole library.
    pub(super) fn phone_library_menu(&self, screen: &Screen, cx: &mut Context<Self>) -> Option<Parts> {
        let Page::Library(_, name, options) = &self.page else {
            return None;
        };
        let side = |side: f32| screen.dp(side);
        let head = phone_head(screen, name.clone().into(), None, Vec::new());
        let items = self.content.rows.first().map_or(&[][..], |(_, items)| items);
        let play = (!items.is_empty() && !self.is_away()).then(|| {
            Entry::new(IconName::Play, t!("Play all"), |app: &mut Self, window, cx| {
                app.phone.sheet = None;
                let first = app.content.rows.first().and_then(|(_, items)| items.first());
                if let Some(first) = first.cloned() {
                    app.media_action("Play library", vec![first], false, window, cx);
                }
            })
        });
        let choose = items.iter().any(can_choose).then(|| {
            Entry::new(IconName::SquareCheck, t!("Select"), |app: &mut Self, _, _| {
                app.phone.sheet = None;
                app.phone.is_choosing = true;
            })
        });
        let entries = play.into_iter().chain(choose).enumerate();
        let entries = entries.map(|(n, entry)| {
            self.phone_entry(screen, ("library", n), entry, [ENTRY, 15.], cx)
                .into_any_element()
        });
        let mut lines: Vec<_> = entries.collect();
        // Songs have lines without descriptions, and covers only if the user wants them.
        let are_songs = options.tab() == "Songs";
        let is_list = if are_songs { !options.covers } else { options.list };
        let views = [
            (texts!("Grid"), IconName::Grid3x3, false),
            (texts!("List"), IconName::List, true),
        ];
        let [ground, words] = match look::now().is_plain() {
            true => [white(), black().opacity(0.93)],
            false => self.phone_look().chosen(),
        };
        let views = views.map(|(name, icon, list)| {
            let is_on = is_list == list;
            div()
                .id(name)
                .role(Role::RadioButton)
                .aria_label(t(name))
                .aria_selected(is_on)
                .h(side(LINE))
                .px(side(16.))
                .rounded_full()
                .flex()
                .items_center()
                .gap(side(6.))
                .cursor_pointer()
                .when(is_on, |d| d.bg(ground).text_color(words))
                .when(is_on, |d| d.font_weight(FontWeight::SEMIBOLD))
                .child(Icon::new(icon).size(side(16.)))
                .child(t(name))
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.phone_change_view(cx, |options| {
                        if are_songs {
                            options.covers = !list;
                        } else {
                            options.list = list;
                        }
                    });
                }))
        });
        let view = div()
            .flex_none()
            .h(side(56.))
            .px(side(16.))
            .flex()
            .items_center()
            .gap(side(16.))
            .text_size(side(15.))
            .line_height(side(20.))
            .child(
                div()
                    .opacity(0.8)
                    .child(Icon::new(IconName::LayoutGrid).size(side(22.))),
            )
            .child(div().flex_1().min_w_0().truncate().child(t!("View", context = "noun")))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .rounded_full()
                    .bg(sheet_ink().opacity(0.1))
                    .children(views),
            );
        lines.push(view.into_any_element());
        Some((head, lines))
    }
}

#[cfg(test)]
mod tests {
    use super::{Filter, active};
    use crate::browse::{FACETS, FILTERS, LibraryOptions};

    fn options(change: impl FnOnce(&mut LibraryOptions)) -> LibraryOptions {
        let mut options = LibraryOptions {
            kind: "movies".into(),
            ..Default::default()
        };
        change(&mut options);
        options
    }

    #[test]
    fn every_filter_that_is_on_can_be_taken_off() {
        assert!(active(&options(|_| ()), None).is_empty());
        for (n, (name, _)) in FILTERS.iter().enumerate().skip(1) {
            let set = options(|options| options.filter = n);
            assert_eq!(active(&set, None), [(Filter::Show, (*name).to_owned())]);
        }
        for n in 0..FACETS.len() {
            let set = options(|options| options.facets[n] = "Drama".into());
            assert_eq!(active(&set, None), [(Filter::Facet(n), "Drama".to_owned())]);
        }
        // What has opened the list stands in its title.
        let opened = options(|options| {
            options.facets[0] = "Drama".into();
            options.facets[8] = "is4K=true".into();
            options.opened = Some(0);
        });
        assert_eq!(active(&opened, None), [(Filter::Facet(8), "4K".to_owned())]);
    }

    #[test]
    fn a_filter_has_the_name_from_the_server() {
        let set = options(|options| options.facets[5] = "eng".into());
        let mut facets: [Vec<(String, String)>; 7] = Default::default();
        facets[5].push(("eng".into(), "English".into()));
        assert_eq!(active(&set, Some(&facets)), [(Filter::Facet(5), "English".to_owned())]);
        assert_eq!(active(&set, None), [(Filter::Facet(5), "eng".to_owned())]);
        // The names of these do not come from the server.
        let set = options(|options| options.facets[8] = "is4K=true".into());
        assert_eq!(active(&set, Some(&facets)), [(Filter::Facet(8), "4K".to_owned())]);
    }
}
