//! Reads the source of the app: every text for the user has to be translatable, and `locales/en.json` has to have it.
use proc_macro2::{Delimiter, Spacing, Span, TokenStream, TokenTree};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

/// How texts start that are names for the code, the server or the system, or that only a developer reads.
const NOT_FOR_USERS: &[&str] = &[
    " (",
    "-----BEGIN",
    "404 Not Found",
    "405 Method Not Allowed",
    "502 Bad Gateway",
    "A player command failed",
    "Another dialog is open",
    "Create key",
    "Example Series",
    "Ghost Hunt",
    "Harbor Street",
    "Host is not allowed",
    "Jellyfin Client",
    "Kasafin",
    "Latest ",
    "Low Tide",
    "More from ",
    "Not Rated",
    "Noto Serif",
    "Play library",
    "Plugins cannot use the player property",
    "Refresh guide",
    "Scan libraries",
    "Schedules Direct",
    "Segoe ",
    "Shuffle library",
    "Sign in to use the library",
    "Unsupported request",
    "bytes ",
    "entry {n}",
    "gamepad ",
    "html ",
    "living room",
    "media ",
    "new password",
    "pkexec",
    "plugins cannot use sign-in requests",
    "same password",
    "this season",
    "title {name}",
    "{other} is not supported",
];
/// The CSS engine has no texts, and those of the plugin engine are for the authors of plugins, except for a few.
const NOT_READ: &[&str] = &["crates/css/", "crates/plugins/", "crates/secret/", "crates/text/"];
/// Macros with texts for a log or a developer, or for no human at all.
const QUIET: &[&str] = &[
    "assert",
    "assert_eq",
    "assert_ne",
    "cfg",
    "concat",
    "debug",
    "debug_assert",
    "env",
    "eprintln",
    "error",
    "include_bytes",
    "include_str",
    "info",
    "jni_sig",
    "jni_str",
    "log",
    "matches",
    "panic",
    "part",
    "trace",
    "unreachable",
    "w",
    "warn",
];
/// What these get is on the screen, so even one word is a text.
const SHOWN: &[&str] = &[
    "about",
    "accessibility_label",
    "button",
    "child",
    "children",
    "control",
    "entry",
    "fact",
    "field",
    "label",
    "list",
    "media_selector",
    "new",
    "note",
    "notice",
    "placeholder",
    "press",
    "reader_control",
    "secret",
    "selector_line",
    "small",
    "stepper",
    "switch",
    "title",
    "tooltip",
];

/// What these get is the name of a value.
const KEYS: &[&str] = &["contains_key", "get", "get_mut", "remove"];

#[derive(Default)]
struct Found {
    /// The keys of `en.json` with their texts.
    texts: BTreeMap<String, String>,
    /// The texts that are translated later, so the same words elsewhere are only a name.
    names: BTreeSet<String>,
    /// Texts without a translation, and where they are.
    others: Vec<(String, String)>,
    /// Places where a translation is a key, and texts that get other values than they name.
    wrong: Vec<String>,
}

/// What stands around a literal.
#[derive(Clone, Copy, Default)]
struct Place<'a> {
    /// The function that it goes to.
    call: &'a str,
    /// It is an index, or next to a text that can be translated.
    is_name: bool,
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn sources(folder: &Path, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap();
        if path.is_dir() && name != "tests" {
            sources(&path, files);
        } else if name.ends_with(".rs") && name != "tests.rs" {
            files.push(path);
        }
    }
}

fn text(token: &TokenTree) -> Option<String> {
    let TokenTree::Literal(literal) = token else {
        return None;
    };
    syn::parse_str::<syn::LitStr>(&literal.to_string())
        .ok()
        .map(|text| text.value())
}

fn is_mark(token: Option<&TokenTree>, mark: char) -> bool {
    matches!(token, Some(TokenTree::Punct(punct)) if punct.as_char() == mark)
}

fn word(token: Option<&TokenTree>) -> String {
    match token {
        Some(TokenTree::Ident(word)) => word.to_string(),
        _ => String::new(),
    }
}

/// Every literal in it.
fn all_texts(stream: TokenStream, texts: &mut Vec<String>) {
    for token in stream {
        texts.extend(text(&token));
        if let TokenTree::Group(group) = token {
            all_texts(group.stream(), texts);
        }
    }
}

/// Words of a language, and not a path, a selector or the name of a field.
fn is_sentence(text: &str) -> bool {
    let mut plain = String::new();
    let mut depth = 0;
    for letter in text.chars() {
        depth += i32::from(letter == '{');
        if depth == 0 {
            plain.push(letter);
        }
        depth -= i32::from(letter == '}');
    }
    let is_code = |letter: char| "<>=/\\;#_@&[]".contains(letter);
    let is_word = |word: &str| word.chars().filter(|letter| letter.is_lowercase()).count() > 1;
    plain.contains(char::is_whitespace)
        && plain.split_whitespace().any(is_word)
        && !plain.contains(is_code)
        && !plain.split_whitespace().any(has_hump)
}

/// "SyncPlay" is a name.
fn has_hump(word: &str) -> bool {
    word.chars().skip(1).any(char::is_uppercase) && word.chars().any(char::is_lowercase)
}

fn is_word(text: &str) -> bool {
    let mut letters = text.chars();
    let is_big = letters.next().is_some_and(char::is_uppercase) && letters.next().is_some_and(char::is_lowercase);
    is_big && !has_hump(text) && !text.contains('/')
}

/// Whether the code only compares it.
fn is_compared(tokens: &[TokenTree], at: usize) -> bool {
    let before = |n: usize| at.checked_sub(n).and_then(|at| tokens.get(at));
    let is_equal = is_mark(before(1), '=') && (is_mark(before(2), '=') || is_mark(before(2), '!'));
    let next = [tokens.get(at + 1), tokens.get(at + 2)];
    let is_pattern = is_mark(next[0], '|') || is_mark(before(1), '|') || word(next[0]) == "if";
    let is_arm = is_mark(next[0], '=') && (is_mark(next[1], '>') || is_mark(next[1], '='));
    is_equal || is_pattern || is_arm || is_mark(next[0], '!') && is_mark(next[1], '=')
}

/// The names of the values that a macro gets.
fn given(parts: &[TokenTree]) -> BTreeSet<String> {
    let names = parts.windows(4).filter(|part| {
        let is_name = is_mark(part.first(), ',') && is_mark(part.get(2), '=');
        is_name && !is_mark(part.get(3), '=')
    });
    names
        .map(|part| word(part.get(1)))
        .filter(|name| name != "context")
        .collect()
}

fn check_values(texts: &[&str], parts: &[TokenTree], at: &str, found: &mut Found) {
    let given = given(parts);
    let needed: BTreeSet<_> = texts.iter().flat_map(|text| values(text)).map(str::to_owned).collect();
    // A plural can do without the number.
    let is_known = |name: &String| needed.contains(name) || (texts.len() > 1 && name == "count");
    if !needed.is_subset(&given) || !given.iter().all(is_known) {
        found.wrong.push(format!("{at}: {:?} gets {given:?}", texts[0]));
    }
}

/// How many tokens a `t!()` has here.
fn translated(tokens: &[TokenTree]) -> Option<usize> {
    let is_translated = ["t", "plural"].contains(&word(tokens.first()).as_str()) && is_mark(tokens.get(1), '!');
    is_translated.then_some(3)
}

/// The keys of a `json!` are for the server, and its values can be for the user.
fn read_json(stream: TokenStream, file: &str, found: &mut Found) {
    let tokens: Vec<_> = stream.into_iter().collect();
    let mut at = 0;
    while at < tokens.len() {
        if let Some(size) = translated(&tokens[at..]) {
            let after = at + size;
            if is_mark(tokens.get(after), ':') {
                let line = tokens[at].span().start().line;
                found.wrong.push(format!("{file}:{line}: a key of json! is translated"));
            }
            read(
                tokens[at..after].iter().cloned().collect(),
                Place::default(),
                file,
                found,
            );
            at = after;
            continue;
        }
        if let TokenTree::Group(group) = &tokens[at] {
            read_json(group.stream(), file, found);
        }
        at += 1;
    }
}

/// Whether some entries of a list are translated and some are words, like names of fields.
fn is_mixed(tokens: &[TokenTree]) -> bool {
    let entries: Vec<_> = tokens.split(|token| is_mark(Some(token), ',')).collect();
    let is_name = |entry: &&[TokenTree]| match entry {
        [name] => text(name).is_some_and(|name| name.chars().all(char::is_alphanumeric) && !name.is_empty()),
        _ => false,
    };
    let is_text = |entry: &&[TokenTree]| translated(entry) == Some(entry.len());
    entries.iter().any(is_name) && entries.iter().any(is_text)
}

fn read(stream: TokenStream, place: Place, file: &str, found: &mut Found) {
    let tokens: Vec<_> = stream.into_iter().collect();
    let has_translated = tokens
        .windows(2)
        .any(|pair| ["t", "texts", "plural"].contains(&word(pair.first()).as_str()) && is_mark(pair.get(1), '!'));
    let mut skips = false;
    for (at, token) in tokens.iter().enumerate() {
        let before = |n: usize| at.checked_sub(n).and_then(|at| tokens.get(at));
        let at_line = |span: Span| format!("{file}:{}", span.start().line);
        match token {
            TokenTree::Punct(punct) if punct.as_char() == ';' && punct.spacing() == Spacing::Alone => skips = false,
            TokenTree::Group(group) => {
                let inside = group.stream();
                if is_mark(before(1), '#') || is_mark(before(1), '!') && is_mark(before(2), '#') {
                    skips |= ["cfg(test)", "test"].contains(&inside.to_string().replace(' ', "").as_str());
                    // thiserror makes the text of an error from it.
                    if word(inside.clone().into_iter().next().as_ref()) == "error" {
                        read(inside, Place::default(), file, found);
                    }
                    continue;
                }
                if skips {
                    skips = group.delimiter() != Delimiter::Brace;
                    continue;
                }
                let name = word(before(1));
                let own = word(before(2));
                match (own.as_str(), is_mark(before(1), '!')) {
                    ("texts", true) => {
                        let mut names = Vec::new();
                        all_texts(inside, &mut names);
                        for name in names {
                            found.texts.insert(name.clone(), name.clone());
                            found.names.insert(name);
                        }
                        continue;
                    }
                    ("t", true) => {
                        let parts: Vec<_> = inside.into_iter().collect();
                        let english = text(&parts[0]).expect("a text");
                        let context = (word(parts.get(2)) == "context").then(|| text(&parts[4]).expect("a context"));
                        check_values(&[&english], &parts, &at_line(group.span()), found);
                        let key = context.map_or(english.clone(), |context| format!("{english}_{context}"));
                        found.texts.insert(key, english);
                        read(parts.into_iter().skip(1).collect(), Place::default(), file, found);
                        continue;
                    }
                    ("plural", true) => {
                        let parts: Vec<_> = inside.into_iter().collect();
                        let [one, other] = [0, 2].map(|n| text(&parts[n]).expect("a text"));
                        check_values(&[&other, &one], &parts, &at_line(group.span()), found);
                        found.texts.insert(format!("{other}_one"), one);
                        found.texts.insert(format!("{other}_other"), other);
                        read(parts.into_iter().skip(3).collect(), Place::default(), file, found);
                        continue;
                    }
                    ("json", true) => {
                        read_json(inside, file, found);
                        continue;
                    }
                    (own, true) if QUIET.contains(&own) => continue,
                    _ => {}
                }
                let is_call = group.delimiter() == Delimiter::Parenthesis && !name.is_empty();
                let is_index = group.delimiter() == Delimiter::Bracket
                    && (!name.is_empty() && name != "in" || matches!(before(1), Some(TokenTree::Group(_))));
                let is_block = group.delimiter() == Delimiter::Brace;
                let entries: Vec<_> = inside.clone().into_iter().collect();
                let is_key = is_index || (is_call && KEYS.contains(&name.as_str()));
                let is_key = is_key && translated(&entries) == Some(entries.len());
                // A button has one text. A second one would be its id, or the command that it sends.
                let values = entries.split(|token| is_mark(Some(token), ','));
                let has_two = name == "button" && values.filter(|value| translated(value).is_some()).count() > 1;
                if is_key || has_two {
                    found
                        .wrong
                        .push(format!("{}: the key is translated", at_line(group.span())));
                }
                if group.delimiter() == Delimiter::Bracket && is_mixed(&entries) {
                    let line = at_line(group.span());
                    found.wrong.push(format!("{line}: a list has words and translations"));
                }
                let call = if is_call { name.as_str() } else { place.call };
                let place = Place {
                    call: if is_mark(before(1), '|') { "" } else { call },
                    is_name: is_index || (place.is_name && !is_call && !is_block),
                };
                if name != "expect" {
                    read(inside, place, file, found);
                }
            }
            _ => {
                let Some(text) = text(token).filter(|_| !skips) else {
                    continue;
                };
                let is_list = place.is_name || (has_translated && place.call.is_empty());
                let is_shown = SHOWN.contains(&place.call) || word(before(3)) == "notice";
                if !is_list && !is_compared(&tokens, at) && (is_sentence(&text) || is_shown && is_word(&text)) {
                    found.others.push((at_line(token.span()), text));
                }
            }
        }
    }
}

fn found() -> Found {
    let root = root();
    let mut files = Vec::new();
    sources(&root.join("src"), &mut files);
    sources(&root.join("crates"), &mut files);
    files.sort();
    let mut found = Found::default();
    for file in files {
        let name = file.strip_prefix(&root).unwrap().to_str().unwrap().replace('\\', "/");
        let stream: TokenStream = fs::read_to_string(&file).unwrap().parse().unwrap();
        let mut own = Found::default();
        read(stream, Place::default(), &name, &mut own);
        found.texts.extend(own.texts);
        found.names.extend(own.names);
        found.wrong.extend(own.wrong);
        if !NOT_READ.iter().any(|folder| name.starts_with(folder)) {
            found.others.extend(own.others);
        }
    }
    found
}

#[test]
fn every_text_can_be_translated() {
    let found = found();
    let others = found.others.into_iter();
    let others: Vec<_> = others
        .filter(|(_, text)| !found.names.contains(text) && !NOT_FOR_USERS.iter().any(|name| text.starts_with(name)))
        .map(|(place, text)| format!("{place}: {text:?}"))
        .collect();
    assert!(
        others.is_empty(),
        "these need t!(), plural!() or texts!(), see docs/translations.md:\n{}",
        others.join("\n")
    );
}

#[test]
fn texts_get_their_values_and_are_no_keys() {
    let wrong = found().wrong;
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_translated_key_and_a_wrong_value_are_found() {
    let wrong = |code: &str| {
        let mut found = Found::default();
        read(code.parse().unwrap(), Place::default(), "file", &mut found);
        found.wrong.len()
    };
    for code in [
        r#"device[t!("Client")]"#,
        r#"device.get(t!("Client"))"#,
        r#"["DeviceName", t!("Client"), "UserName"].iter()"#,
        r#"button(t!("Play on"), IconName::Cast, t!("Play on"))"#,
        r#"json!({ t!("When"): now, "Position": 1 })"#,
        r#"json!({ "Data": { t!("When"): now } })"#,
        r#"t!("Go to %{name}", nme = x)"#,
        r#"t!("Go to %{name}")"#,
        r#"t!("Go home", name = x)"#,
        r#"plural!("%{count} song", "%{count} songs in %{album}", count = n)"#,
    ] {
        assert_eq!(wrong(code), 1, "{code}");
    }
    for code in [
        r#"device["Client"]"#,
        r#"names[n].child(t!("Client"))"#,
        r#"[t!("Client"), t!("Device")]"#,
        r#"button("Play on", IconName::Cast, t!("Play on"))"#,
        r#"button(t!("Rescan"), "plugins-scan")"#,
        r#"json!({ "When": now, "Text": t!("When") })"#,
        r#"t!("Go to %{name}", name = if x == y { 1 } else { 2 })"#,
        r#"t!("Original", context = "quality")"#,
        r#"plural!("One song", "%{count} songs", count = n)"#,
        r#"plural!("Delete item?", "Delete items?", count = n)"#,
    ] {
        assert_eq!(wrong(code), 0, "{code}");
    }
}

/// The keys that are not in the code as a text.
const OTHERS: [(&str, &str); 3] = [
    ("Decimal point", "."),
    ("Name of this language", "English"),
    ("Thousands separator", ","),
];
/// The keys of gpui-component start with it. It has some languages itself.
const COMPONENT: &str = "gpui_component.";

type Texts = BTreeMap<String, String>;

fn locales() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("locales")
}

/// The files as Weblate writes them: sorted, with 4 spaces.
fn write(texts: &Texts) -> String {
    use serde_json::{Serializer, ser::PrettyFormatter};
    let mut json = Vec::new();
    let mut writer = Serializer::with_formatter(&mut json, PrettyFormatter::with_indent(b"    "));
    serde::Serialize::serialize(texts, &mut writer).unwrap();
    String::from_utf8(json).unwrap() + "\n"
}

fn read_locale(path: &Path) -> Texts {
    let json = fs::read_to_string(path).unwrap().replace("\r\n", "\n");
    let texts: Texts = serde_json::from_str(&json).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    assert!(json == write(&texts), "{} is not sorted", path.display());
    texts
}

/// `NEW_TEXTS=1 cargo test -p jfc-text` writes the texts of the code into `en.json`.
#[test]
fn english_has_the_texts_of_the_code() {
    let path = locales().join("en.json");
    let mut texts = found().texts;
    texts.extend(OTHERS.map(|(key, text)| (key.to_owned(), text.to_owned())));
    let old: Texts = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    texts.extend(old.into_iter().filter(|(key, _)| key.starts_with(COMPONENT)));
    if std::env::var_os("NEW_TEXTS").is_some() {
        fs::write(&path, write(&texts)).unwrap();
    }
    let known = read_locale(&path);
    let missing: Vec<_> = texts.iter().filter(|text| known.get(text.0) != Some(text.1)).collect();
    let unused: Vec<_> = known.keys().filter(|key| !texts.contains_key(*key)).collect();
    assert!(
        missing.is_empty() && unused.is_empty(),
        "NEW_TEXTS=1 cargo test -p jfc-text writes en.json again\nmissing: {missing:#?}\nnot used any more: {unused:#?}"
    );
}

/// The names between "%{" and "}".
fn values(text: &str) -> BTreeSet<&str> {
    let parts = text.split("%{").skip(1);
    parts
        .filter_map(|part| part.split_once('}'))
        .map(|(name, _)| name)
        .collect()
}

/// The form of a plural in the end of a key, and the key without it.
fn form(key: &str) -> Option<(&str, &str)> {
    let (text, form) = key.rsplit_once('_')?;
    let forms = ["zero", "one", "two", "few", "many", "other"];
    forms.contains(&form).then_some((text, form))
}

/// The problems of a translation.
fn problems(english: &Texts, language: &str, texts: &Texts) -> Vec<String> {
    let rules = icu_plurals::PluralRules::try_new_cardinal(language.parse::<icu_locale_core::Locale>().unwrap().into());
    let rules = rules.unwrap();
    let needed: BTreeSet<_> = (0..1000_u32)
        .map(|count| format!("{:?}", rules.category_for(count)).to_lowercase())
        .collect();
    let mut problems = Vec::new();
    for (key, text) in texts {
        let plural = form(key).filter(|(base, _)| english.contains_key(&format!("{base}_other")));
        let source = plural.map_or(key.clone(), |(base, _)| format!("{base}_other"));
        let Some(source) = english.get(&source) else {
            problems.push(format!("{language}: {key:?} is not in en.json"));
            continue;
        };
        if text.is_empty() {
            problems.push(format!("{language}: {key:?} is empty"));
        }
        if values(source) != values(text) {
            problems.push(format!("{language}: {key:?} has other values in {text:?}"));
        }
        // Months and days are one text each.
        let names = |text: &str| text.split(", ").count();
        let is_list = names(source) > 6 && source.split(", ").all(|name| !name.contains(' '));
        if is_list && names(source) != names(text) {
            problems.push(format!("{language}: {key:?} has another number of names"));
        }
        for form in needed.iter().filter(|_| plural.is_some()) {
            let other = format!("{}_{form}", plural.unwrap().0);
            if !texts.contains_key(&other) {
                problems.push(format!("{language}: {other:?} is missing"));
            }
        }
    }
    problems
}

#[test]
fn translations_fit_the_english_texts() {
    let english = read_locale(&locales().join("en.json"));
    let mut wrong = Vec::new();
    for entry in fs::read_dir(locales()).unwrap() {
        let path = entry.unwrap().path();
        let language = path.file_stem().unwrap().to_str().unwrap();
        wrong.extend(problems(&english, language, &read_locale(&path)));
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The settings of Android offer these languages for the app. It knows Chinese by its script.
#[test]
fn android_offers_every_language() {
    let config = root().join("android/src/main/res/xml/locales_config.xml");
    let config = fs::read_to_string(config).unwrap();
    let offered = config.split("android:name=\"").skip(1);
    let offered = offered.map(|part| part.split('"').next().unwrap());
    let offered: BTreeSet<_> = offered
        .map(|tag| tag.replace("zh-Hans", "zh-CN").replace("zh-Hant", "zh-TW"))
        .collect();
    let files = fs::read_dir(locales()).unwrap();
    let files: BTreeSet<_> = files
        .map(|file| file.unwrap().path().file_stem().unwrap().to_str().unwrap().to_owned())
        .collect();
    assert_eq!(offered, files);
}

#[test]
fn a_translation_that_does_not_fit_is_found() {
    let texts = |texts: &[(&str, &str)]| -> Texts {
        let texts = texts.iter().map(|(key, text)| ((*key).to_owned(), (*text).to_owned()));
        texts.collect()
    };
    let english = texts(&[
        ("%{count} songs_one", "%{count} song"),
        ("%{count} songs_other", "%{count} songs"),
        ("Go to %{name}", "Go to %{name}"),
    ]);
    let count = |language: &str, own: &[(&str, &str)]| problems(&english, language, &texts(own)).len();
    assert_eq!(count("de", &[("Go to %{name}", "Zu %{name}")]), 0);
    assert_eq!(count("de", &[("Go to %{name}", "Zu %{titel}")]), 1);
    assert_eq!(count("de", &[("Go to %{name}", "")]), 2);
    assert_eq!(count("de", &[("Go away", "Weg")]), 1);
    let forms = |names: &[&str]| -> Vec<(String, &str)> {
        names
            .iter()
            .map(|name| (format!("%{{count}} songs_{name}"), "%{count}"))
            .collect()
    };
    let count = |language: &str, names: &[&str]| {
        let own: Texts = forms(names)
            .into_iter()
            .map(|(key, text)| (key, text.to_owned()))
            .collect();
        problems(&english, language, &own).len()
    };
    assert_eq!(count("ja", &["other"]), 0);
    assert_eq!(count("de", &["one", "other"]), 0);
    assert_eq!(count("pl", &["one", "few", "many"]), 0);
    assert_eq!(count("pl", &["one", "other"]), 4);
}
