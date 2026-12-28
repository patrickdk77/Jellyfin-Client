use super::*;

fn known() -> Vec<Cow<'static, str>> {
    ["cs", "de", "en", "nb", "pt-BR", "zh-CN", "zh-TW"]
        .map(Cow::from)
        .into()
}

#[test]
fn a_device_gets_the_closest_language() {
    let known = known();
    let is_known = |language: &str| _rust_i18n_available_locales().iter().any(|known| known == language);
    assert!(known.iter().all(|language| is_known(language)));
    for (tag, language) in [
        ("de", "de"),
        ("de-AT", "de"),
        ("de_CH", "de"),
        ("en-GB", "en"),
        ("C", "en"),
        ("POSIX", "en"),
        ("pt-BR", "pt-BR"),
        ("pt-PT", "pt-BR"),
        ("pt", "pt-BR"),
        ("no", "nb"),
        ("nb-NO", "nb"),
        ("nn-NO", "nb"),
        ("zh", "zh-CN"),
        ("zh-CN", "zh-CN"),
        ("zh-SG", "zh-CN"),
        ("zh-Hans-HK", "zh-CN"),
        ("zh-Hans-CN", "zh-CN"),
        ("zh-TW", "zh-TW"),
        ("zh-HK", "zh-TW"),
        ("zh-MO", "zh-TW"),
        ("zh-Hant-US", "zh-TW"),
    ] {
        assert_eq!(closest(&known, tag).as_deref(), Some(language), "{tag}");
    }
    for tag in ["sl-SI", "", "decade"] {
        assert_eq!(closest(&known, tag), None, "{tag}");
    }
}

#[test]
fn a_locale_without_a_language_is_english() {
    let is_plain = |set: &[(&str, &str)]| {
        let value = |name: &str| {
            set.iter()
                .find(|(other, _)| *other == name)
                .map(|(_, value)| (*value).to_owned())
        };
        super::is_plain(value)
    };
    for set in [
        &[("LC_ALL", "C"), ("LANG", "de_DE.UTF-8")][..],
        &[("LC_ALL", ""), ("LC_MESSAGES", "POSIX"), ("LANG", "de_DE.UTF-8")],
        &[("LANG", "C.UTF-8")],
    ] {
        assert!(is_plain(set), "{set:?}");
    }
    for set in [
        &[][..],
        &[("LC_ALL", "de_DE.UTF-8"), ("LANG", "C")],
        &[("LC_MESSAGES", "en_US.UTF-8"), ("LANG", "C")],
        &[("LANG", "ca_ES")],
    ] {
        assert!(!is_plain(set), "{set:?}");
    }
}

#[test]
fn accents_do_not_change_the_order() {
    let mut names = [
        "\u{c1}rabe",
        "Vietnamita",
        "Checo",
        "Alem\u{e1}n",
        "\u{10c}e\u{161}tina",
        "D\u{e1}nsko",
    ];
    names.sort_by_key(|name| sort_key(name));
    let order = [
        "Alem\u{e1}n",
        "\u{c1}rabe",
        "Checo",
        "\u{10c}e\u{161}tina",
        "D\u{e1}nsko",
        "Vietnamita",
    ];
    assert_eq!(names, order);
}

#[test]
fn every_language_has_a_name() {
    let languages = languages();
    assert_eq!(languages.len(), _rust_i18n_available_locales().len());
    assert!(languages.contains(&("de".into(), "Deutsch")));
}

#[test]
fn a_plural_follows_the_rules_of_the_language() {
    let songs = |language: &str, count: &str| counted_in(language, "%{count} day", "%{count} days", count);
    assert_eq!(songs("en", "1"), "%{count} day");
    for count in ["0", "2", "11", "1.5"] {
        assert_eq!(songs("en", count), "%{count} days", "{count}");
    }
    assert_eq!(songs("xx", "1"), "%{count} day");
}

/// The language belongs to the whole process, so only this test changes it.
#[test]
fn texts_and_numbers_follow_the_language() {
    let device = |languages: &[&str]| languages.iter().map(|tag| (*tag).to_owned()).collect::<Vec<_>>();
    assert_eq!(t!("Cancel"), "Cancel");
    assert!(!set_language("", device(&["en-US", "de-DE"])));
    assert_eq!(
        [decimal(1.25), grouped(1234567), percent(45)],
        ["1.25", "1,234,567", "45%"]
    );

    assert!(set_language("", device(&["sl-SI", "de-AT", "en-US"])));
    assert_eq!(language(), "de");
    assert!(!set_language("de", device(&["en-US"])));
    assert_eq!([t!("Cancel"), t("Cancel"), &known_text()], ["Abbrechen"; 3]);
    assert_eq!(t!("Ends at %{time}", time = "20:42"), "Endet um 20:42");
    assert_eq!(t!("Not a text of the app"), "Not a text of the app");
    assert_eq!(number(7.0, 1), "7,0");
    assert_eq!([decimal(1.25), grouped(1234567)], ["1,25", "1.234.567"]);
    assert_eq!(percent(45), "45\u{a0}%");

    // A language that is not there any more counts as none.
    assert!(set_language("tlh", device(&["sl-SI"])));
    assert_eq!(language(), "en");
    assert_eq!(plural!("%{count} day", "%{count} days", count = 1), "1 day");
}

fn known_text() -> String {
    super::known(&String::from("Cancel"))
}
