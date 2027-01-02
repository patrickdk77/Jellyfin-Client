# Translations

The app takes the language of the device. "Language" under Display in the settings chooses another one. On Android 13 or later the settings of the system can do that for this app alone.

`crates/text/locales` has one JSON file for each language. `en.json` has all texts. A key is the English text, so a text without a translation shows in English.

## Translate

Change the value, never the key:

```json
"%{count} seasons_one": "%{count} Staffel",
"%{count} seasons_other": "%{count} Staffeln",
"Go to %{name}": "Zu %{name}",
```

- `%{name}` is a value that the app fills in. Keep it as it is. It can stand anywhere in the sentence.
- A text with a number has one line for each plural form of your language. `_one` and `_other` are enough for German. Polish needs `_one`, `_few` and `_many`. [The table of the Unicode project](https://www.unicode.org/cldr/charts/latest/supplemental/language_plural_rules.html) lists the forms of every language.
- `Original_quality` is "Original" as the quality of a video. The word behind the underscore only says what is meant. `All_letters` is the first button of the narrow bar with A to Z and has room for five letters.
- `%m/%d/%Y` and the other texts with a percent sign and a letter are dates. `%d` is the day, `%m` the month, `%Y` the year, `%B` the name of the month and `%a` the short name of the day. A minus, as in `%-d`, drops the leading zero.
- The names of the months are one text with commas between them. Write them the way they appear in a full date.
- `easter`, `mother's day*` and the other lists in small letters are words that the screensaver looks for in the title and the description of a movie. Nobody sees them. Write what the holiday is called in your language, with commas between the words. With a star the word may go on, so `christmas*` also finds "Christmastime". Accents and small or large letters make no difference, and the English words count in every language. Leave out a word that often means something else, like "natal" in "cidade natal". The list with `easter island` has what is not meant.
- Texts for buttons and settings may get 40 % longer than the English ones. Letters of Chinese, Japanese and Korean take twice the room.

The first translations come from [Jellyfin Web](https://github.com/jellyfin/jellyfin-web) 12.4, so the same thing has the same name in both. Dates, numbers and the names of languages come from [CLDR](https://cldr.unicode.org).

`cargo test -p jfc-text` takes a few seconds. It finds values that are missing or have another name, plural forms that are missing, and files that are not sorted.

## Add a language

1. Add `crates/text/locales/<language>.json` with the tag of the language, like `pt-BR`. `Name of this language` is the name in the list of the settings.
2. Add the tag to `android/src/main/res/xml/locales_config.xml`.

The app cannot show Arabic or Hebrew yet. Its lines and menus would start at the right, but the cards, buttons and lists of its pages keep their order from left to right. About 150 places in `src` name the left or the right side. They need the helpers of `gpui_kit::base::LogicalStyledExt`, which turn around with the language.

## Texts in the code

```rust
t!("Cancel")
t!("Go to %{name}", name = series)
t!("Original", context = "quality")
plural!("%{count} season", "%{count} seasons", count = seasons)
```

- `t!` returns a `&'static str`, or a `String` if the text has values.
- Write whole sentences. "Add to" and "playlist" in two pieces cannot be translated, because the other language may need another order or another ending.
- A constant cannot depend on the language, and the app finds some things by their English name. Write `texts!("Seasons")` there and `t(name)` where the user sees it. Never compare a translated text.
- `number`, `decimal`, `grouped` and `percent` write numbers, and `language::date` writes dates.
- What only a log or the author of a plugin reads stays in English. The names of settings in `settings.json` do too.

`cargo test -p jfc-text` finds most texts in the code that have no `t!`, `plural!` or `texts!` around them. It misses a single word that goes into a variable first, and a word that is a name in another place. So look at the page in another language too. The test also fails if `t!` gets other values than its text names, and if a translated text is the key of a JSON value.

`NEW_TEXTS=1 cargo test -p jfc-text` writes new texts into `en.json`.
