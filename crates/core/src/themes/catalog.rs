use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

pub const PREFIX: &str = "catalog:";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Variant {
    pub name: String,
    pub urls: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogTheme {
    pub id: String,
    pub name: String,
    pub author: String,
    pub description: String,
    pub homepage: String,
    pub repository: String,
    pub license: Option<String>,
    pub note: Option<String>,
    pub previews: Vec<String>,
    pub outdated: bool,
    pub variants: Vec<Variant>,
    pub addons: Vec<Variant>,
}

impl CatalogTheme {
    pub fn source(&self, variant: &Variant) -> String {
        format!("{PREFIX}{}/{}", self.id, variant.name)
    }
}

pub fn themes() -> &'static [CatalogTheme] {
    static THEMES: LazyLock<Vec<CatalogTheme>> = LazyLock::new(|| {
        serde_json::from_str(include_str!("../../catalog/themes.json")).expect("catalog/themes.json is valid")
    });
    &THEMES
}

pub fn find(source: &str) -> Option<(&'static CatalogTheme, &'static Variant)> {
    let (id, name) = source.strip_prefix(PREFIX)?.split_once('/')?;
    let theme = themes().iter().find(|theme| theme.id == id)?;
    let variant = theme
        .variants
        .iter()
        .chain(&theme.addons)
        .find(|variant| variant.name == name)?;
    Some((theme, variant))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::themes::normalize_link;

    #[test]
    fn every_entry_can_be_found_again() {
        assert_eq!(themes().len(), 22);
        assert_eq!(themes().iter().filter(|theme| theme.outdated).count(), 6);
        let mut sources = BTreeSet::new();
        for theme in themes() {
            for variant in theme.variants.iter().chain(&theme.addons) {
                let source = theme.source(variant);
                assert_eq!(find(&source), Some((theme, variant)), "{source}");
                assert!(!variant.urls.is_empty() && sources.insert(source));
                assert!(variant.urls.iter().all(|url| normalize_link(url).is_some()));
            }
        }
        assert!(find("catalog:none/x").is_none());
    }

    #[test]
    #[ignore = "network"]
    fn every_url_serves_css() {
        let agent = crate::themes::agent();
        let urls: BTreeSet<_> = themes()
            .iter()
            .flat_map(|theme| theme.variants.iter().chain(&theme.addons))
            .flat_map(|variant| variant.urls.iter().filter_map(|url| normalize_link(url)))
            .collect();
        let mut broken = Vec::new();
        for url in &urls {
            match crate::themes::fetch_css(&agent, url) {
                Ok(sheet) if sheet.css.contains(['{', '@']) => {}
                Ok(_) => broken.push(format!("{url}: no CSS in the answer")),
                Err(error) => broken.push(format!("{url}: {error}")),
            }
        }
        println!(
            "{} urls checked, {} broken\n{}",
            urls.len(),
            broken.len(),
            broken.join("\n")
        );
        assert!(broken.is_empty());
    }
}
