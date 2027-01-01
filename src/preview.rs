//! What the small pages show that stand for a theme: which themes, and titles of the user's own Home. Every form of the
//! device draws them itself, with `Styles::trial` and `look::with`.
use super::*;
use jfc_core::themes::catalog::{self, CatalogTheme};
use styles::after_click;

/// The name of the entry for the look that the app has without a theme, the first one of every list of themes.
/// `Styles::is_kasafin` says whether it is on, `Styles::choose_none` turns it on.
pub(super) const KASAFIN: &str = "kasafin";

/// The width and the height of a small phone, in pixels of the web page.
pub(super) const PHONE: (f32, f32) = (360., 640.);

/// A title of the user's own Home.
#[derive(Clone, Default)]
pub(super) struct Shown {
    pub name: String,
    pub line: String,
    /// Only if it is loaded.
    pub picture: Option<Arc<Image>>,
    pub url: Option<String>,
    /// How much of it is watched, from 0 to 1.
    pub progress: f32,
}

/// What the small pages show. Without a Home it is empty, and they have plain shapes.
#[derive(Clone, Default)]
pub(super) struct Sample {
    pub libraries: Vec<Shown>,
    /// What the user has started, with wide pictures.
    pub wide: Vec<Shown>,
    /// Other titles, with upright pictures.
    pub posters: Vec<Shown>,
    pub film: Shown,
    /// The wide picture behind the film.
    pub backdrop: Option<Arc<Image>>,
    /// The one that belongs there, as long as another one stands for it.
    pub backdrop_url: Option<String>,
    /// Its year and its length.
    pub facts: Vec<String>,
    /// Its age rating.
    pub rating: Option<String>,
    pub plot: String,
    pub genres: String,
}

/// How many titles of a row the small pages have room for.
const SHOWN: usize = 7;

/// Whether the cards of these titles are upright, unlike the ones of music and photos.
fn is_upright(item: &Item) -> bool {
    matches!(item.kind.as_str(), "Movie" | "Series" | "Season" | "Episode" | "Book")
}

/// Whether two addresses are the same picture in two sizes.
fn is_same_picture(one: &str, other: &str) -> bool {
    one.split('?').next() == other.split('?').next()
}

impl Desktop {
    /// A picture that Home has loaded. A phone loads it in the size of its cards, which stands behind the `?`.
    fn sample_picture(&self, url: &str) -> Option<Arc<Image>> {
        let own = self.images.get(url).cloned().flatten();
        if own.is_some() || !phone::is_phone() {
            return own;
        }
        let same = self.images.iter().filter(|(other, _)| is_same_picture(other, url));
        same.filter_map(|(_, image)| image.clone()).next()
    }

    /// Asks for the few pictures of the small pages that Home has not loaded, because nobody has seen them there. Call it in
    /// every frame that shows the small pages.
    pub(super) fn load_sample(&mut self) {
        let mut sample = std::mem::take(&mut self.sample);
        let rows = [&mut sample.libraries, &mut sample.wide, &mut sample.posters];
        let titles = rows.into_iter().flat_map(|row| row.iter_mut().take(SHOWN));
        for title in titles.chain([&mut sample.film]).filter(|title| title.picture.is_none()) {
            title.picture = title.url.clone().and_then(|url| self.artwork(url));
        }
        if let Some(image) = sample.backdrop_url.clone().and_then(|url| self.artwork(url)) {
            (sample.backdrop, sample.backdrop_url) = (Some(image), None);
        }
        self.sample = sample;
    }

    /// Remembers what Home shows when another page opens.
    pub(super) fn keep_sample(&mut self) {
        if self.page != Page::Home || self.content.rows.is_empty() || self.content.is_from_disk {
            return;
        }
        let shown = |item: &Item, wide: bool| {
            let url = self.picture_url(item, wide);
            Shown {
                name: browse::card_name(item),
                line: item.production_year.map(|year| year.to_string()).unwrap_or_default(),
                picture: if is_tv() {
                    self.tv_known_picture(item, wide)
                } else {
                    url.as_ref().and_then(|url| self.sample_picture(url))
                },
                url,
                progress: item.user_data.played_percentage.unwrap_or_default() as f32 / 100.,
            }
        };
        let rows = &self.content.rows;
        let is_wide = |name: &str| matches!(name, "Continue Watching" | "Next Up");
        let list = |wide: bool| {
            let rows = rows.iter().skip(1).filter(move |(name, _)| is_wide(name) == wide);
            let items = rows
                .flat_map(|(_, items)| items)
                .filter(move |item| wide || is_upright(item));
            let mut names = std::collections::HashSet::new();
            let items = items.filter(move |item| names.insert(browse::card_name(item)));
            items.map(move |item| shown(item, wide)).take(12).collect::<Vec<_>>()
        };
        let all = || rows.iter().skip(1).flat_map(|(_, items)| items);
        let picture = |item: &Item, wide: bool| shown(item, wide).picture;
        let has_backdrop = |item: &&Item| picture(item, true).is_some();
        // Rather a film whose pictures are there than the first one.
        let films = || all().filter(|item| matches!(item.kind.as_str(), "Movie" | "Series"));
        let film = films().max_by_key(|item| {
            let pictures = [picture(item, false).is_some(), picture(item, true).is_some()];
            (pictures, item.kind == "Movie", item.overview.is_some())
        });
        let mut wide = list(true);
        let mut posters = list(false);
        wide.sort_by_key(|title| title.picture.is_none());
        posters.sort_by_key(|title| title.picture.is_none());
        self.sample = Sample {
            libraries: rows[0].1.iter().map(|item| shown(item, true)).take(6).collect(),
            backdrop: film
                .and_then(|item| picture(item, true))
                .or_else(|| wide.first()?.picture.clone()),
            backdrop_url: film
                .filter(|item| !has_backdrop(item))
                .and_then(|item| self.picture_url(item, true)),
            wide,
            posters,
            film: film.map(|item| shown(item, false)).unwrap_or_default(),
            facts: film
                .into_iter()
                .flat_map(|item| {
                    [
                        item.production_year.map(|year| year.to_string()),
                        item.duration().map(tv::length),
                    ]
                })
                .flatten()
                .collect(),
            rating: film.and_then(|item| item.official_rating.clone()),
            plot: film.and_then(|item| item.overview.clone()).unwrap_or_default(),
            genres: film.map(|item| item.genres.join(", ")).unwrap_or_default(),
        };
    }
}

/// The themes that the small pages show for a theme of the list, or for the files of the user: what a click on the choice
/// that the pointer or the remote is on would turn on. Without one it is the theme as it is on, or its first variant.
pub(super) fn shown_themes(enabled: &[String], theme: Option<&CatalogTheme>, pointed: Option<&str>) -> Vec<String> {
    let of_theme = |source: &str| catalog::find(source).map(|(theme, _)| theme) == theme;
    let is_on = theme.is_none() || enabled.iter().any(|source| of_theme(source));
    let first = || theme.and_then(|theme| theme.variants.first().map(|variant| theme.source(variant)));
    let choice = pointed.filter(|source| of_theme(source)).map(str::to_owned);
    let choice = choice.or_else(|| first().filter(|_| !is_on));
    choice.map_or_else(|| enabled.to_vec(), |source| after_click(enabled, &source))
}

#[cfg(test)]
mod tests {
    use super::{CatalogTheme, catalog, is_same_picture, shown_themes};

    fn theme(id: &str) -> &'static CatalogTheme {
        catalog::themes().iter().find(|theme| theme.id == id).unwrap()
    }

    #[test]
    fn a_picture_is_the_same_in_every_size() {
        let picture =
            |id: &str, width: u32| format!("http://example.com/Items/{id}/Images/Primary?maxWidth={width}&tag=a");
        assert!(is_same_picture(&picture("1", 200), &picture("1", 640)));
        assert!(!is_same_picture(&picture("1", 200), &picture("2", 200)));
    }

    #[test]
    fn the_small_pages_show_what_a_click_does() {
        let [netflin, jelly] = ["netflin", "jellythemes"].map(theme);
        let [main, addon] = [&netflin.variants[0], &netflin.addons[0]].map(|v| netflin.source(v));
        let [obsidian, void] = ["Obsidian", "Void"].map(|name| format!("catalog:jellythemes/{name}"));
        let on = vec![main.clone(), addon.clone(), "own.css".to_owned()];
        let shown = |enabled: &[String], theme, pointed| shown_themes(enabled, theme, pointed);
        // It is on, with its addition.
        assert_eq!(shown(&on, Some(netflin), None), on);
        // Another theme is on: this one shows its first variant, and the file of the user stays on.
        assert_eq!(shown(&on, Some(jelly), None), [&obsidian, "own.css"]);
        assert_eq!(shown(&on, Some(jelly), Some(&void)), [&void, "own.css"]);
        // A choice of a theme whose page is closed already does not matter.
        assert_eq!(shown(&on, Some(jelly), Some(&main)), [&obsidian, "own.css"]);
        // An addition brings its theme, and another click takes only the addition away.
        assert_eq!(shown(&[], Some(netflin), Some(&addon)), on[..2]);
        assert_eq!(shown(&on, Some(netflin), Some(&addon)), [&main, "own.css"]);
        // It can be on alone, from a version before.
        assert_eq!(shown(&on[1..2], Some(netflin), None), on[1..2]);
        // The files of the user.
        assert_eq!(shown(&on, None, None), on);
        assert_eq!(shown(&on, None, Some("own.css")), on[..2]);
        assert_eq!(shown(&on[..1], None, Some("own.css")), [&main, "own.css"]);
    }
}
