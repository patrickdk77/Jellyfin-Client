//! The words of a subtitle that the app draws itself, and how each of them looks. mpv has them in `sub-text/ass`.

use gpui_kit::{FontStyle, FontWeight, HighlightStyle, Pixels, StrikethroughStyle, UnderlineStyle, rgb};
use std::ops::Range;

/// One or more lines of a subtitle.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Words {
    pub(super) text: String,
    /// The parts of the text that look different.
    parts: Vec<(Range<usize>, Look)>,
    /// Whether they belong to the top of the picture.
    pub(super) is_high: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Look {
    /// `None` is what the user has chosen for all subtitles.
    is_bold: Option<bool>,
    is_italic: bool,
    is_underlined: bool,
    is_struck: bool,
    color: Option<u32>,
}

impl Words {
    /// Reads what mpv shows at one time. Every line of the file comes as one line, with a place of its own.
    pub(super) fn read(ass: &str) -> Vec<Self> {
        let lines = ass.lines().map(line);
        lines.filter(|words| !words.text.is_empty()).collect()
    }

    fn push(&mut self, letter: char, look: Look) {
        let start = self.text.len();
        self.text.push(letter);
        let end = self.text.len();
        match self.parts.last_mut() {
            Some((part, other)) if part.end == start && *other == look => part.end = end,
            _ if look == Look::default() => {}
            _ => self.parts.push((start..end, look)),
        }
    }

    fn trim_end(&mut self) {
        let end = self.text.trim_end().len();
        self.text.truncate(end);
        self.parts.retain_mut(|(part, _)| {
            part.end = part.end.min(end);
            part.start < part.end
        });
    }

    /// Puts these words below the ones before.
    fn join(mut self, below: Self) -> Self {
        if !self.text.is_empty() {
            self.text.push('\n');
        }
        let start = self.text.len();
        self.text.push_str(&below.text);
        let parts = below.parts.into_iter();
        self.parts
            .extend(parts.map(|(part, look)| (part.start + start..part.end + start, look)));
        self
    }

    pub(super) fn joined(lines: impl IntoIterator<Item = Self>) -> Self {
        lines.into_iter().fold(Self::default(), Self::join)
    }

    /// The styles of the text. The outline is made of copies of it, and these have one color.
    pub(super) fn styles(&self, line: Pixels, is_outline: bool) -> Vec<(Range<usize>, HighlightStyle)> {
        let style = |look: &Look| HighlightStyle {
            color: look.color.filter(|_| !is_outline).map(|color| rgb(color).into()),
            font_weight: look.is_bold.map(|is_bold| match is_bold {
                true => FontWeight::BOLD,
                false => FontWeight::NORMAL,
            }),
            font_style: look.is_italic.then_some(FontStyle::Italic),
            underline: look.is_underlined.then(|| UnderlineStyle {
                thickness: line,
                ..Default::default()
            }),
            strikethrough: look.is_struck.then(|| StrikethroughStyle {
                thickness: line,
                ..Default::default()
            }),
            ..Default::default()
        };
        let parts = self.parts.iter();
        parts.map(|(part, look)| (part.clone(), style(look))).collect()
    }
}

fn line(ass: &str) -> Words {
    let mut words = Words::default();
    let mut look = Look::default();
    let mut place = None;
    let mut is_drawing = false;
    let mut rest = ass.chars();
    while let Some(letter) = rest.next() {
        let after = rest.as_str();
        // Without its end a brace is a letter.
        if let Some((block, after)) = after.split_once('}').filter(|_| letter == '{') {
            for (name, value) in tags(block) {
                let number = value.trim().parse::<u32>().ok();
                let is_on = number == Some(1);
                match name {
                    "b" => look.is_bold = number.filter(|n| *n < 2 || *n >= 100).map(|n| n == 1 || n >= 600),
                    "i" => look.is_italic = is_on,
                    "u" => look.is_underlined = is_on,
                    "s" => look.is_struck = is_on,
                    "c" | "1c" => look.color = color(value),
                    "an" => place = place.or(number),
                    "p" => is_drawing = number.is_some_and(|n| n > 0),
                    // It can have the name of a style behind it.
                    _ if name.starts_with('r') => look = Look::default(),
                    _ => {}
                }
            }
            rest = after.chars();
            continue;
        }
        let letter = match (letter, after.chars().next()) {
            // FFmpeg writes the braces and the backslash of a text like this.
            ('\\', Some(own @ ('{' | '}'))) => {
                rest.next();
                own
            }
            ('\\', Some('\u{2060}')) => {
                rest.next();
                '\\'
            }
            ('\\', Some('N' | 'n')) => {
                rest.next();
                '\n'
            }
            ('\\', Some('h')) => {
                rest.next();
                ' '
            }
            _ => letter,
        };
        let is_first = words.text.is_empty();
        if !is_drawing && !(is_first && letter == '\n') {
            words.push(letter, look);
        }
    }
    words.trim_end();
    words.is_high = place.is_some_and(|place| (7..=9).contains(&place));
    words
}

/// The names of the tags in a pair of braces with what is behind each. A tag in brackets belongs to the one before them.
fn tags(block: &str) -> impl Iterator<Item = (&str, &str)> {
    let mut depth = 0_u32;
    let tags = block.split(move |letter| {
        match letter {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ => {}
        }
        letter == '\\' && depth == 0
    });
    // Before the first one there is only a comment.
    tags.skip(1).map(|tag| {
        let digits = tag.len() - tag.trim_start_matches(|letter: char| letter.is_ascii_digit()).len();
        let name = tag[digits..].find(|letter: char| !letter.is_ascii_alphabetic());
        tag.split_at(name.map_or(tag.len(), |end| digits + end))
    })
}

/// `&HBBGGRR&`, with the blue first.
fn color(value: &str) -> Option<u32> {
    let digits = value.trim().trim_matches('&').trim_start_matches(['H', 'h']);
    let [_, blue, green, red] = u32::from_str_radix(digits, 16).ok()?.to_be_bytes();
    Some(u32::from_be_bytes([0, red, green, blue]))
}

#[cfg(test)]
mod tests {
    use super::{Look, Words};
    use gpui_kit::{FontStyle, FontWeight, px, rgb};

    /// The text with what looks different in square brackets: `[i:word]`.
    fn seen(ass: &str) -> Vec<String> {
        let lines = Words::read(ass).into_iter();
        lines.map(|words| shown(&words)).collect()
    }

    fn shown(words: &Words) -> String {
        let mut all = String::new();
        let mut end = 0;
        for (part, look) in &words.parts {
            let names = [
                (look.is_bold == Some(true), "b"),
                (look.is_bold == Some(false), "n"),
                (look.is_italic, "i"),
                (look.is_underlined, "u"),
                (look.is_struck, "s"),
            ];
            let names: String = names
                .iter()
                .filter(|(is_on, _)| *is_on)
                .map(|(_, name)| *name)
                .collect();
            let color = look.color.map(|color| format!("#{color:06x}")).unwrap_or_default();
            all += &words.text[end..part.start];
            all += &format!("[{names}{color}:{}]", &words.text[part.clone()]);
            end = part.end;
        }
        all + &words.text[end..]
    }

    #[test]
    fn words_keep_their_style() {
        assert_eq!(seen("Plain words"), ["Plain words"]);
        assert_eq!(seen(r"He said {\i1}never{\i0} again"), ["He said [i:never] again"]);
        assert_eq!(
            seen(r"{\b1}a{\b0} {\u1}b{\u0} {\s1}c{\s0}"),
            ["[b:a][n: ][nu:b][n: ][ns:c]"]
        );
        // Several tags in one pair of braces, and one after another.
        assert_eq!(seen(r"{\i1\b1}both{\b}, one{\i}, none"), ["[bi:both][i:, one], none"]);
        assert_eq!(seen(r"{\b700}a{\b400}b{\b5}c"), ["[b:a][n:b]c"]);
        assert_eq!(seen(r"{\i1}a{\r}b{\i1}c{\rSign}d"), ["[i:a]b[i:c]d"]);
        // The end of the style can be missing.
        assert_eq!(seen(r"{\i1}Thoughts\Nin two lines"), ["[i:Thoughts\nin two lines]"]);
    }

    #[test]
    fn colors_have_the_blue_first() {
        assert_eq!(
            seen(r"{\c&H0000FF&}red{\c} {\1c&Hff8000&}blue"),
            ["[#ff0000:red] [#0080ff:blue]"]
        );
        assert_eq!(
            seen(r"{\c&HFF&}red{\2c&H00FF00&}{\3c&HFFFFFF&} too"),
            ["[#ff0000:red too]"]
        );
    }

    #[test]
    fn a_tag_counts_only_with_its_whole_name() {
        let others = [
            r"{\iclip(0,0,100,100)}",
            r"{\bord3}",
            r"{\be1}",
            r"{\blur2}",
            r"{\shad1}",
            r"{\pbo1}",
            r"{\pos(10,20)}",
            r"{\k20}{\kf20}",
            r"{\fs30}{\fnArial}{\fscx120}",
            r"{\fad(200,200)}",
            r"{\alpha&H80&}{\clip(0,0,1,1)}",
            "{}",
            "{a comment}",
        ];
        for other in others {
            assert_eq!(seen(&format!("{{\\i1\\b1}}a{other}b")), ["[bi:ab]"], "{other}");
        }
        // What an animation does later is nothing for now.
        assert_eq!(seen(r"{\t(0,500,\i1\t(\b1)\c&HFF&)\u1}a"), ["[u:a]"]);
    }

    #[test]
    fn a_drawing_has_no_words() {
        assert_eq!(seen(r"{\p1}m 0 0 l 100 0 100 100{\p0}Sign"), ["Sign"]);
        assert_eq!(seen(r"{\an7\p2}m 0 0 l 100 0"), Vec::<String>::new());
    }

    #[test]
    fn braces_of_the_text_are_letters() {
        // FFmpeg makes this of `{a} \N` in a WebVTT file.
        assert_eq!(seen("\\{{}a\\} \\\u{2060}N"), ["{a} \\N"]);
        assert_eq!(seen("Look {here"), ["Look {here"]);
        // A SubRip file has them as they are, and mpv hides them.
        assert_eq!(seen("Look{note} here"), ["Look here"]);
    }

    #[test]
    fn breaks_and_spaces() {
        assert_eq!(seen(r"One\Ntwo\nthree\hfour"), ["One\ntwo\nthree four"]);
        assert_eq!(seen(r"C:\Users"), [r"C:\Users"]);
        assert_eq!(seen(r"{\i1}\NOne\N{\i0}  \N"), ["[i:One]"]);
    }

    #[test]
    fn every_line_has_its_own_place() {
        let lines = Words::read("{\\an8\\i1}Above{\\an2}\n{\\an1}\nBelow\n{\\i1}{\\i0}");
        let places: Vec<_> = lines.iter().map(|words| (shown(words), words.is_high)).collect();
        assert_eq!(places, [("[i:Above]".to_owned(), true), ("Below".to_owned(), false)]);
        assert!(Words::read("").is_empty() && Words::read("{\\i1}{\\i0}").is_empty());
    }

    #[test]
    fn lines_become_one_text() {
        let all = Words::joined(Words::read("{\\i1}\u{e9}ine\nTwo {\\b1}three"));
        assert_eq!(shown(&all), "[i:\u{e9}ine]\nTwo [b:three]");
        assert_eq!(Words::joined([]), Words::default());
    }

    #[test]
    fn the_outline_has_the_same_letters_in_one_color() {
        let words = Words {
            text: "abc".into(),
            parts: vec![(
                1..2,
                Look {
                    is_bold: Some(false),
                    is_italic: true,
                    is_underlined: true,
                    is_struck: true,
                    color: Some(0xff0000),
                },
            )],
            is_high: false,
        };
        let [own, outline] = [false, true].map(|is_outline| words.styles(px(2.), is_outline).remove(0));
        assert_eq!((own.0, own.1.color), (1..2, Some(rgb(0xff0000).into())));
        assert_eq!(outline.1.color, None);
        for style in [own.1, outline.1] {
            assert_eq!(style.font_weight, Some(FontWeight::NORMAL));
            assert_eq!(style.font_style, Some(FontStyle::Italic));
            assert_eq!(style.underline.map(|line| line.thickness), Some(px(2.)));
            assert_eq!(style.strikethrough.map(|line| line.thickness), Some(px(2.)));
        }
    }
}
