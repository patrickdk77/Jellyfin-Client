use std::collections::BTreeMap;

use cssparser::{ParseError, Parser, ParserInput, Token};
use jfc_text::t;
use serde::Serialize;

const MAX_PARAMETERS: usize = 16;
const MAX_CHOICES: usize = 16;
const MAX_DEPTH: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ParameterKind {
    Color,
    Number,
    Select,
    Switch,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Parameter {
    pub name: String,
    pub label: String,
    pub kind: ParameterKind,
    pub default: String,
    pub range: Option<(f64, f64)>,
    pub choices: Vec<String>,
}

impl Parameter {
    pub fn accepts(&self, value: &str) -> bool {
        match self.kind {
            ParameterKind::Color => {
                value.len() == 7
                    && value
                        .strip_prefix('#')
                        .is_some_and(|hex| hex.bytes().all(|b| b.is_ascii_hexdigit()))
            }
            ParameterKind::Switch => matches!(value, "0" | "1"),
            ParameterKind::Select => self.choices.iter().any(|choice| choice == value),
            ParameterKind::Number => self
                .range
                .zip(value.parse::<f64>().ok())
                .is_some_and(|((min, max), number)| number.is_finite() && (min..=max).contains(&number)),
        }
    }

    fn parse(line: &str) -> Option<Self> {
        let mut words = line.split_whitespace();
        let name = words.next()?;
        if name.len() > 64
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        {
            return None;
        }
        let kind = match words.next()? {
            "color" => ParameterKind::Color,
            "number" => ParameterKind::Number,
            "select" => ParameterKind::Select,
            "switch" => ParameterKind::Switch,
            _ => return None,
        };
        let raw = words.next()?;
        let mut parameter = Self {
            name: name.to_owned(),
            label: String::new(),
            kind,
            default: raw.to_owned(),
            range: None,
            choices: Vec::new(),
        };
        match kind {
            ParameterKind::Color => {}
            ParameterKind::Number => {
                let (min, max) = words.next()?.split_once("..")?;
                parameter.range = Some((min.parse().ok()?, max.parse().ok()?));
            }
            ParameterKind::Select => {
                let safe = |choice: &&str| {
                    !choice.is_empty()
                        && choice
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'%'))
                };
                parameter.choices = raw
                    .split('|')
                    .filter(safe)
                    .take(MAX_CHOICES)
                    .map(str::to_owned)
                    .collect();
                parameter.default = parameter.choices.first()?.clone();
            }
            ParameterKind::Switch => {
                parameter.default = match raw {
                    "on" | "1" | "true" => "1",
                    "off" | "0" | "false" => "0",
                    _ => return None,
                }
                .to_owned();
            }
        }
        parameter.label = words.collect::<Vec<_>>().join(" ");
        if parameter.label.is_empty() {
            parameter.label = name.to_owned();
        }
        parameter.accepts(&parameter.default).then_some(parameter)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ThemeInfo {
    pub source: String,
    pub name: String,
    pub author: String,
    pub description: String,
    pub version: String,
    pub website: String,
    pub parameters: Vec<Parameter>,
}

pub fn theme_info(source: &str, css: &str) -> ThemeInfo {
    let mut info = ThemeInfo {
        source: source.to_owned(),
        ..Default::default()
    };
    let header = css
        .trim_start_matches(['\u{feff}', ' ', '\t', '\r', '\n'])
        .strip_prefix("/*")
        .and_then(|rest| rest.split_once("*/"))
        .map_or("", |(header, _)| header);
    for line in header.lines() {
        let Some(line) = line.trim_start_matches([' ', '\t', '*']).strip_prefix('@') else {
            continue;
        };
        let (key, value) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let value = value.trim();
        let field = match key {
            "name" => &mut info.name,
            "author" => &mut info.author,
            "description" => &mut info.description,
            "version" => &mut info.version,
            "website" | "source" | "homepage" => &mut info.website,
            "param" => {
                if info.parameters.len() < MAX_PARAMETERS
                    && let Some(parameter) = Parameter::parse(value)
                    && info.parameters.iter().all(|known| known.name != parameter.name)
                {
                    info.parameters.push(parameter);
                }
                continue;
            }
            _ => continue,
        };
        if field.is_empty() {
            *field = value.to_owned();
        }
    }
    if info.name.is_empty() {
        let file = source
            .split(['?', '#'])
            .next()
            .unwrap_or_default()
            .rsplit('/')
            .next()
            .unwrap_or_default();
        info.name = file.strip_suffix(".css").unwrap_or(file).to_owned();
    }
    if info.author.is_empty() {
        info.author = t!("Unknown").to_owned();
    }
    info
}

pub(super) fn apply(css: &str, parameters: &[Parameter], chosen: Option<&BTreeMap<String, String>>) -> String {
    if parameters.is_empty() || !css.contains("--param-") {
        return css.to_owned();
    }
    let mut edits = Vec::new();
    let mut input = ParserInput::new(css);
    scan(&mut Parser::new(&mut input), 0, &mut |name, start, end| {
        if let Some(parameter) = parameters.iter().find(|parameter| parameter.name == name) {
            let value = chosen
                .and_then(|chosen| chosen.get(name))
                .filter(|value| parameter.accepts(value));
            edits.push((start, end, value.unwrap_or(&parameter.default).clone()));
        }
    });
    let mut result = String::with_capacity(css.len());
    let mut at = 0;
    for (start, end, value) in edits {
        result.push_str(&css[at..start]);
        result.push_str(&value);
        at = end;
    }
    result.push_str(&css[at..]);
    result
}

fn scan<'i>(input: &mut Parser<'i, '_>, depth: usize, found: &mut impl FnMut(&str, usize, usize)) {
    loop {
        input.skip_whitespace();
        let start = input.position().byte_index();
        let Ok(token) = input.next().cloned() else { return };
        let nested = matches!(
            token,
            Token::Function(_) | Token::ParenthesisBlock | Token::SquareBracketBlock | Token::CurlyBracketBlock
        );
        if !nested || depth >= MAX_DEPTH {
            continue;
        }
        let is_var = matches!(&token, Token::Function(name) if name.eq_ignore_ascii_case("var"));
        let mut parameter = None;
        let _ = input.parse_nested_block(|block| -> Result<(), ParseError<'i, ()>> {
            if is_var {
                let name = block.try_parse(|block| block.expect_ident_cloned());
                parameter = name
                    .ok()
                    .and_then(|name| name.strip_prefix("--param-").map(str::to_owned));
            }
            if parameter.is_none() {
                scan(block, depth + 1, found);
            }
            while block.next().is_ok() {}
            Ok(())
        });
        if let Some(name) = parameter {
            found(&name, start, input.position().byte_index());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CSS: &str = "/**\n * @name Test\n * @param size number 2 1..4 Size\n * @param mood select calm|wild Mood\n * @param glow color #ff0000 Glow\n * @param enabled switch on Enabled\n * @param bad number 9 1..4 Bad\n * @param evil select a;}|ok Evil\n */\n#x {opacity: var(--param-enabled);color:var(--param-glow, var(--y))}";

    #[test]
    fn header_is_read() {
        let info = theme_info("folder/file.css", CSS);
        assert_eq!((info.name.as_str(), info.author.as_str()), ("Test", "Unknown"));
        let names: Vec<_> = info.parameters.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["size", "mood", "glow", "enabled", "evil"]);
        for (parameter, bad) in info.parameters.iter().zip(["5", "bad", "red", "true", "a;}"]) {
            assert!(
                !parameter.accepts(bad) && parameter.accepts(&parameter.default),
                "{bad}"
            );
        }
        assert_eq!(
            theme_info("https://x.example/a/My.css?v=1", "a{}/* @name no */").name,
            "My"
        );
    }

    #[test]
    fn chosen_values_are_filled_in() {
        let info = theme_info("t.css", CSS);
        let body = |css: String| css.split_once("*/\n").unwrap().1.to_owned();
        assert_eq!(
            body(apply(CSS, &info.parameters, None)),
            "#x {opacity: 1;color:#ff0000}"
        );
        let chosen = [("enabled", "0"), ("glow", "red;} body{")]
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .into();
        assert_eq!(
            body(apply(CSS, &info.parameters, Some(&chosen))),
            "#x {opacity: 0;color:#ff0000}"
        );
        let nested =
            "a{width:calc(var(--param-size)*1px);b:\"var(--param-size)\";c:var(--param-other,var(--param-size))}";
        assert_eq!(
            apply(nested, &info.parameters, None),
            "a{width:calc(2*1px);b:\"var(--param-size)\";c:var(--param-other,var(--param-size))}"
        );
    }

    #[test]
    fn deep_nesting_does_not_overflow() {
        let css = format!("a{{b:{}var(--param-size)", "(".repeat(100_000));
        let info = theme_info("t.css", CSS);
        assert_eq!(apply(&css, &info.parameters, None), css);
    }
}
