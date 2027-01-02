//! Which holidays a movie or a show is about, and when they are. The screensaver shows such a title only around that time.

use jfc_core::api::Item;
use jfc_text::{t, texts};
use jiff::{
    ToSpan,
    civil::{Date, Weekday, date},
};

enum Day {
    Fixed(i8, i8),
    /// The n-th weekday of a month. The last one is -1.
    Nth(i8, i8, Weekday),
    /// Days after Easter Sunday.
    Easter(i32),
    /// Days after the first new moon that comes at this day or later.
    Moon(i8, i8, i32),
    /// It comes every twelve moons, so its day goes through the whole year.
    EndOfRamadan,
}

/// The words that name a holiday, and its day. A name that has another one in it comes before that one. `docs/translations.md` says how the words are written.
const HOLIDAYS: [(&str, Day); 23] = [
    (texts!("chinese new year*, lunar new year*"), Day::Moon(1, 21, 0)),
    (texts!("new year's*, happy new year"), Day::Fixed(1, 1)),
    (texts!("groundhog day*"), Day::Fixed(2, 2)),
    (
        texts!("valentine's day*, valentine's eve*, valentine's night*, valentine's weekend*, be my valentine"),
        Day::Fixed(2, 14),
    ),
    (texts!("mardi gras"), Day::Easter(-47)),
    (
        texts!("st patrick's day*, saint patrick's day*, st paddy's day*"),
        Day::Fixed(3, 17),
    ),
    (texts!("april fool*"), Day::Fixed(4, 1)),
    (texts!("passover*"), Day::Moon(3, 11, 15)),
    (texts!("easter"), Day::Easter(0)),
    (texts!("ramadan*, eid al fitr"), Day::EndOfRamadan),
    (texts!("mother's day*"), Day::Nth(5, 2, Weekday::Sunday)),
    (texts!("memorial day*"), Day::Nth(5, -1, Weekday::Monday)),
    (texts!("father's day*"), Day::Nth(6, 3, Weekday::Sunday)),
    (texts!("juneteenth*"), Day::Fixed(6, 19)),
    (
        texts!("independence day*, fourth of july*, 4th of july*, july 4th*"),
        Day::Fixed(7, 4),
    ),
    (texts!("labor day*, labour day*"), Day::Nth(9, 1, Weekday::Monday)),
    (
        texts!("halloween*, hallowe'en*, trick or treat*, all hallows eve*"),
        Day::Fixed(10, 31),
    ),
    (texts!("dia de los muertos, dia de muertos"), Day::Fixed(11, 2)),
    (texts!("diwali*, deepavali*"), Day::Moon(10, 18, 0)),
    (texts!("thanksgiving*"), Day::Nth(11, 4, Weekday::Thursday)),
    (texts!("hanukkah*, chanukah*, hanukah*"), Day::Moon(12, 2, -4)),
    (texts!("kwanzaa*"), Day::Fixed(12, 26)),
    (
        texts!("christmas*, xmas*, yuletide*, santa claus*, father christmas*, kris kringle*, holiday season*"),
        Day::Fixed(12, 25),
    ),
];

/// What has the name of a holiday in it and is something else. The last three are people in films with James Bond and in
/// The Expendables.
const OTHERS: &str = texts!(
    "christmas island*, easter island*, easter rising*, valentine's day massacre*, born on the fourth of july, christmas jones, barney christmas*, lee christmas*"
);

/// From one new moon to the next one, in days.
const MOON: f64 = 29.530588861;

/// The first new moon that comes at this day or later. It can be a day off, because the moon is not always as fast.
fn new_moon(from: Date) -> Date {
    // One was on this day in the evening.
    const FIRST: Date = date(2000, 1, 6);
    const TIME: f64 = 0.76;
    let days = f64::from((from - FIRST).get_days());
    let moons = ((days - TIME) / MOON).ceil();
    FIRST + ((moons * MOON + TIME).floor() as i32).days()
}

/// Easter Sunday of the western churches, by the rule of Gauss as Meeus writes it.
fn easter(year: i16) -> Date {
    let year = i32::from(year);
    let (a, b, c) = (year % 19, year / 100, year % 100);
    let moon = (19 * a + b - b / 4 - (b - (b + 8) / 25 + 1) / 3 + 15) % 30;
    let week = (32 + 2 * (b % 4) + 2 * (c / 4) - moon - c % 4) % 7;
    let day = moon + week - 7 * ((a + 11 * moon + 22 * week) / 451) + 114;
    date(year as i16, (day / 31) as i8, (day % 31 + 1) as i8)
}

impl Day {
    /// The next one from this day on.
    fn next(&self, from: Date) -> Date {
        let of = |year: i16| match *self {
            Self::Fixed(month, day) => date(year, month, day),
            Self::Nth(month, nth, weekday) => date(year, month, 1).nth_weekday_of_month(nth, weekday).unwrap(),
            Self::Easter(days) => easter(year) + days.days(),
            Self::Moon(month, day, days) => new_moon(date(year, month, day)) + days.days(),
            Self::EndOfRamadan => {
                const ONE: Date = date(2026, 3, 20);
                let year = 12. * MOON;
                let years = (f64::from((from - ONE).get_days()) / year).ceil();
                ONE + ((years * year).round() as i32).days()
            }
        };
        let days = (from.year()..).map(of);
        days.into_iter().find(|day| *day >= from).unwrap()
    }

    /// Whether it comes within a month, or was not more than a week ago.
    fn is_close(&self, today: Date) -> bool {
        self.next(today - 7.days()) - 1.month() <= today
    }
}

/// Small letters without accents, and one space around each word. "Valentine's" is one word, and "d'Halloween" are two.
fn plain(text: &str) -> String {
    let mut plain = String::from(" ");
    let text = jfc_text::sort_key(text).replace('\u{2019}', "'").replace("'s", "s");
    for letter in text.chars() {
        match letter {
            '\u{300}'..='\u{36f}' => {}
            // The last two belong to the Japanese letter before them.
            letter if letter.is_alphanumeric() || matches!(letter, '\u{3099}' | '\u{309a}') => plain.push(letter),
            _ if plain.ends_with(' ') => {}
            _ => plain.push(' '),
        }
    }
    plain.truncate(plain.trim_end().len());
    plain + " "
}

/// The words of a list as `plain` writes them, in English and in the language of the app.
fn words(list: &'static str) -> impl Iterator<Item = String> {
    let lists = [list].into_iter().chain(Some(t(list)).filter(|own| *own != list));
    let words = lists.flat_map(|list| list.split(','));
    words.filter(|word| !word.trim().is_empty()).map(|word| {
        let text = plain(word);
        // Chinese, Japanese and Korean have no space around a word.
        if text.trim() >= "\u{1100}" {
            text.trim().to_owned()
        } else if word.trim().ends_with('*') {
            text.trim_end().to_owned()
        } else {
            text
        }
    })
}

/// Whether the title names a holiday, and none of those that it names is close.
pub(super) fn is_out_of_season(item: &Item, today: Date) -> bool {
    let texts = [Some(&item.name), item.original_title.as_ref(), item.overview.as_ref()];
    let texts: Vec<_> = texts.into_iter().flatten().map(String::as_str).collect();
    let mut text = plain(&texts.join(". "));
    // What was found is taken out, because "Nouvel an chinois" has another holiday in its name.
    let mut has = |list| {
        let found: Vec<_> = words(list).filter(|word| text.contains(word)).collect();
        for word in &found {
            text = text.replace(word, " ");
        }
        !found.is_empty()
    };
    has(OTHERS);
    let named: Vec<_> = HOLIDAYS.iter().filter(|(list, _)| has(list)).collect();
    !named.is_empty() && !named.iter().any(|(_, day)| day.is_close(today))
}

#[cfg(test)]
mod tests {
    use super::{Date, HOLIDAYS, Item, date, is_out_of_season};
    use serde_json::json;

    fn title(name: &str, overview: &str) -> Item {
        serde_json::from_value(json!({"Name": name, "Overview": overview})).unwrap()
    }

    /// The day of the holiday with this word.
    fn day(word: &str, from: Date) -> Date {
        let row = HOLIDAYS.iter().find(|(words, _)| words.contains(word));
        row.unwrap().1.next(from)
    }

    #[test]
    fn a_title_comes_a_month_before_its_holiday_and_stays_a_week() {
        let shown = |item: &Item, days: [Date; 4]| days.map(|day| !is_out_of_season(item, day));
        let only_then = [false, true, true, false];
        let christmas = [
            date(2026, 11, 24),
            date(2026, 11, 25),
            date(2027, 1, 1),
            date(2027, 1, 2),
        ];
        assert_eq!(shown(&title("A Christmas Carol", ""), christmas), only_then);
        assert_eq!(
            shown(&title("Home", "He is alone on Christmas Eve."), christmas),
            only_then
        );
        let halloween = [
            date(2026, 9, 29),
            date(2026, 9, 30),
            date(2026, 11, 7),
            date(2026, 11, 8),
        ];
        assert_eq!(shown(&title("HALLOWEEN II", ""), halloween), only_then);
        let new_year = [
            date(2026, 11, 30),
            date(2026, 12, 1),
            date(2027, 1, 8),
            date(2027, 1, 9),
        ];
        assert_eq!(
            shown(&title("", "Four friends on New Year\u{2019}s Eve."), new_year),
            only_then
        );
        let moon = [date(2027, 1, 5), date(2027, 1, 7), date(2027, 2, 12), date(2027, 2, 15)];
        assert_eq!(shown(&title("", "The Chinese New Year's parade."), moon), only_then);
        // A title without a holiday is always there, and one with two of them around both.
        assert_eq!(shown(&title("Harbor Street", "Two sisters."), christmas), [true; 4]);
        let both = title(
            "The Night Before Christmas",
            "The king of Halloween finds another town.",
        );
        let days = [
            date(2026, 7, 1),
            date(2026, 10, 15),
            date(2026, 12, 15),
            date(2027, 2, 1),
        ];
        assert_eq!(shown(&both, days), only_then);
    }

    #[test]
    fn only_the_name_of_a_holiday_counts() {
        // No holiday is close to this day but the end of the summer.
        let today = date(2026, 8, 20);
        for text in [
            "A town in the eastern hills.",
            "A rescue on Easter Island.",
            "Easter Island's statues.",
            "After the St. Valentine's Day Massacre.",
            "The knife of Lee Christmas.",
            "Valentine's brother and Valentine.",
            "Her new year at school.",
            "A carnival comes to town.",
            "The day of the dead and the living.",
        ] {
            assert!(!is_out_of_season(&title("", text), today), "{text}");
        }
        for text in [
            "An Easter egg hunt.",
            "On Valentines Day",
            "D\u{ed}a de los Muertos",
            "La nuit d\u{2019}Halloween",
            "On Hallowe'en",
            "St. Patrick's Day parade",
            "Happy New Year!",
            "Trick-or-treating",
        ] {
            assert!(is_out_of_season(&title("", text), today), "{text}");
        }
    }

    #[test]
    fn holidays_that_move_are_found() {
        let easter = [(2026, 4, 5), (2027, 3, 28), (2030, 4, 21), (2038, 4, 25)];
        for (year, month, of) in easter {
            assert_eq!(day("easter", date(year, 1, 1)), date(year, month, of));
        }
        assert_eq!(day("mardi gras", date(2027, 1, 1)), date(2027, 2, 9));
        assert_eq!(day("thanksgiving", date(2026, 11, 27)), date(2027, 11, 25));
        assert_eq!(day("memorial", date(2027, 1, 1)), date(2027, 5, 31));
        // These follow the moon. The calendars have them on these days.
        for (word, from, real) in [
            ("lunar", date(2027, 1, 1), date(2027, 2, 6)),
            ("lunar", date(2033, 1, 1), date(2033, 1, 31)),
            ("passover", date(2027, 1, 1), date(2027, 4, 22)),
            ("passover", date(2032, 1, 1), date(2032, 3, 27)),
            ("hanukkah", date(2026, 1, 1), date(2026, 12, 5)),
            ("hanukkah", date(2027, 1, 1), date(2027, 12, 25)),
            ("ramadan", date(2026, 3, 27), date(2027, 3, 9)),
            ("ramadan", date(2033, 6, 1), date(2033, 12, 23)),
            ("diwali", date(2027, 1, 1), date(2027, 10, 29)),
            ("diwali", date(2028, 1, 1), date(2028, 10, 17)),
            ("diwali", date(2031, 1, 1), date(2031, 11, 14)),
        ] {
            let off = (day(word, from) - real).get_days();
            assert!(off.abs() <= 2, "{word} {real}: {off} days");
        }
    }
}
