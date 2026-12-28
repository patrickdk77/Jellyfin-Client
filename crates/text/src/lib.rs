//! The texts of the app in the language of the user. The English text is the key in `locales`.
use fixed_decimal::Decimal;
use icu_locale_core::Locale;
use icu_plurals::{PluralCategory, PluralRules};
use std::borrow::Cow;

pub use rust_i18n;

rust_i18n::i18n!("locales");

/// `t!("Play")` is a `&'static str`. `t!("%{count} min left", count = 5)` is a `String`. A `context` tells apart texts
/// that are the same in English only: `t!("Play", context = "noun")`.
#[macro_export]
macro_rules! t {
    ($text:literal $(,)?) => {
        $crate::t($text)
    };
    ($text:literal, context = $context:literal $(,)?) => {
        $crate::t_in(concat!($text, "_", $context), $text)
    };
    ($text:literal, $($name:ident = $value:expr),+ $(,)?) => {
        $crate::fill($crate::t($text), &[$(stringify!($name)),+], vec![$($value.to_string()),+])
    };
}

/// A text with a `count` that decides its form: `plural!("%{count} song", "%{count} songs", count = songs)`.
#[macro_export]
macro_rules! plural {
    ($one:literal, $other:literal, count = $count:expr $(, $name:ident = $value:expr)* $(,)?) => {{
        let count = $count.to_string();
        let text = $crate::counted($one, $other, &count);
        $crate::fill(text, &["count" $(, stringify!($name))*], vec![count $(, $value.to_string())*])
    }};
}

/// English texts that `t` translates later, where the app shows them. They stay as they are here, because the app
/// uses them as names too, or because a constant cannot depend on the language.
#[macro_export]
macro_rules! texts {
    ($($texts:tt)*) => {
        $($texts)*
    };
}

fn translation(language: &str, key: &str) -> Option<&'static str> {
    match _rust_i18n_try_translate(language, key)? {
        Cow::Borrowed(text) if !text.is_empty() => Some(text),
        _ => None,
    }
}

/// The translation, or the English text if there is none.
pub fn t(text: &'static str) -> &'static str {
    t_in(text, text)
}

/// The same for one of `texts` that got here as a name.
pub fn known(text: &str) -> String {
    translation(&rust_i18n::locale(), text).unwrap_or(text).to_owned()
}

#[doc(hidden)]
pub fn t_in(key: &str, text: &'static str) -> &'static str {
    translation(&rust_i18n::locale(), key).unwrap_or(text)
}

#[doc(hidden)]
pub fn fill(text: &str, names: &[&str], values: Vec<String>) -> String {
    rust_i18n::replace_patterns(text, names, &values)
}

#[doc(hidden)]
pub fn counted(one: &'static str, other: &'static str, count: &str) -> &'static str {
    counted_in(&rust_i18n::locale(), one, other, count)
}

fn counted_in(language: &str, one: &'static str, other: &'static str, count: &str) -> &'static str {
    let form = |language: &str| {
        let rules = PluralRules::try_new_cardinal(language.parse::<Locale>().ok()?.into()).ok()?;
        Some(rules.category_for(&count.parse::<Decimal>().ok()?))
    };
    let name = match form(language) {
        Some(PluralCategory::Zero) => "zero",
        Some(PluralCategory::One) => "one",
        Some(PluralCategory::Two) => "two",
        Some(PluralCategory::Few) => "few",
        Some(PluralCategory::Many) => "many",
        Some(PluralCategory::Other) | None => "other",
    };
    // "other" is also for fractions, and "many" is there where "other" is for nothing else.
    let forms = [name, "other", "many"].into_iter();
    let form_of = |name| translation(language, &format!("{other}_{name}"));
    forms.filter_map(form_of).next().unwrap_or(match form("en") {
        Some(PluralCategory::One) => one,
        _ => other,
    })
}

/// A number with this many digits after the point.
pub fn number(value: f64, digits: usize) -> String {
    decimal(format!("{value:.digits$}"))
}

/// A number with a comma in it where the language has one instead of the point.
pub fn decimal(number: impl ToString) -> String {
    number.to_string().replace('.', t_in("Decimal point", "."))
}

/// "1,234"
pub fn grouped(number: usize) -> String {
    let mut text = number.to_string();
    for index in (1..=text.len().saturating_sub(3)).rev().step_by(3) {
        text.insert_str(index, t_in("Thousands separator", ","));
    }
    text
}

pub fn percent(number: impl ToString) -> String {
    t!("%{number}%", number = number)
}

/// How much room a text needs, in letters. One of Chinese, Japanese or Korean needs the room of two.
pub fn letters(text: &str) -> usize {
    unicode_width::UnicodeWidthStr::width(text)
}

/// The texts that gpui-component does not have in every language. Their keys start with `gpui_component`.
pub fn component_texts() -> &'static dyn rust_i18n::Backend {
    _rust_i18n_backend()
}

/// The languages that the app has, each with its own name.
pub fn languages() -> Vec<(String, &'static str)> {
    let languages = _rust_i18n_available_locales().into_iter();
    let mut languages: Vec<_> = languages
        .filter_map(|language| {
            translation(&language, "Name of this language").map(|name| (language.into_owned(), name))
        })
        .collect();
    languages.sort_by_key(|(_, name)| sort_key(name));
    languages
}

/// A list that is sorted by it has the order of the alphabet. A letter with an accent comes after the one without.
pub fn sort_key(name: &str) -> String {
    let letters = icu_normalizer::DecomposingNormalizerBorrowed::new_nfd();
    letters.normalize(&name.to_lowercase()).into_owned()
}

/// The language that the app shows now.
pub fn language() -> String {
    rust_i18n::locale().to_string()
}

/// Shows the texts in `wanted`, or in the language of the device if that is empty or not there any more. `device` has
/// the languages of the device, the best one first. Returns whether the language is another one now.
pub fn set_language(wanted: &str, device: impl IntoIterator<Item = String>) -> bool {
    let known = _rust_i18n_available_locales();
    let new = known.iter().find(|known| *known == wanted).cloned();
    let new = new.or_else(|| device.into_iter().find_map(|tag| closest(&known, &tag)));
    let new = new.unwrap_or("en".into());
    let is_new = *rust_i18n::locale() != *new;
    if is_new {
        rust_i18n::set_locale(&new);
    }
    is_new
}

/// The languages that the system asks for, the best one first.
pub fn device_languages() -> impl Iterator<Item = String> {
    let is_plain = cfg!(target_os = "linux") && is_plain(|name| std::env::var(name).ok());
    let plain = is_plain.then(|| "en".to_owned());
    plain.into_iter().chain(sys_locale::get_locales())
}

/// Whether the locale is the one without a language. `LANGUAGE` means nothing to gettext then, but `sys_locale` reads
/// it first.
fn is_plain(variable: impl Fn(&str) -> Option<String>) -> bool {
    let locales = ["LC_ALL", "LC_MESSAGES", "LANG"].into_iter().filter_map(variable);
    let locale = locales.into_iter().find(|locale| !locale.is_empty());
    locale.is_some_and(|locale| matches!(locale.split('.').next(), Some("C" | "POSIX")))
}

/// The language of `known` that a reader of `tag` understands best.
fn closest(known: &[Cow<'static, str>], tag: &str) -> Option<Cow<'static, str>> {
    let tag = tag.to_lowercase().replace('_', "-");
    let parts: Vec<_> = tag.split('-').collect();
    let has = |names: &[&str]| parts.iter().any(|part| names.contains(part));
    let tag = match parts[0] {
        "c" | "posix" => "en",
        "no" | "nn" => "nb",
        "zh" if has(&["hant"]) || !has(&["hans"]) && has(&["tw", "hk", "mo"]) => "zh-tw",
        "zh" => "zh-cn",
        _ => &tag,
    };
    let language = |tag: &str| tag.split('-').next().map(str::to_lowercase);
    let exact = known.iter().find(|known| known.eq_ignore_ascii_case(tag));
    exact
        .or_else(|| known.iter().find(|known| language(known) == language(tag)))
        .cloned()
}

#[cfg(test)]
mod tests;
