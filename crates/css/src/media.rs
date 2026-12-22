use cssparser::{ParseError, Parser, Token};

use crate::value::{Amount, AspectRatio, Calc, Context, Result, Value, invalid, keyword};

const MAX_DEPTH: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Env {
    pub width: f32,
    pub height: f32,
    pub dark: bool,
    pub reduced_motion: bool,
    pub root_font_size: f32,
}

impl Default for Env {
    fn default() -> Self {
        Self {
            width: 1280.0,
            height: 720.0,
            dark: true,
            reduced_motion: false,
            root_font_size: 16.0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Axis {
    Width,
    Height,
    Ratio,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Comparison {
    Less,
    LessEqual,
    Equal,
    GreaterEqual,
    Greater,
}

#[derive(Clone, Debug)]
pub(crate) enum Query {
    Constant(Option<bool>),
    Compare(Axis, Comparison, Calc),
    Portrait(bool),
    Dark(bool),
    ReducedMotion(bool),
    Not(Box<Query>),
    And(Vec<Query>),
    Or(Vec<Query>),
}

impl Query {
    pub fn parse_text(text: &str) -> Self {
        let mut input = cssparser::ParserInput::new(text);
        Self::list(&mut Parser::new(&mut input))
    }

    pub fn list(input: &mut Parser<'_, '_>) -> Self {
        if input.is_exhausted() {
            return Self::Constant(Some(true));
        }
        let queries = input.parse_comma_separated(|input| {
            let query = input.try_parse(|input| {
                let typed = input.try_parse(|input| {
                    let mut name = input.expect_ident_cloned()?;
                    let negated = name.eq_ignore_ascii_case("not");
                    if negated || name.eq_ignore_ascii_case("only") {
                        name = input.expect_ident_cloned()?;
                    }
                    let matches = match name.to_ascii_lowercase().as_str() {
                        "all" | "screen" => true,
                        "and" | "or" | "not" | "only" => return Err(invalid(input)),
                        _ => false,
                    };
                    Ok((matches, negated))
                });
                let query = if let Ok((matches, negated)) = typed {
                    let mut parts = vec![Self::Constant(Some(matches))];
                    while keyword(input, &["and"]) {
                        parts.push(if keyword(input, &["not"]) {
                            Self::Not(Box::new(Self::primary(input, 0)?))
                        } else {
                            Self::primary(input, 0)?
                        });
                    }
                    let all = Self::And(parts);
                    if negated { Self::Not(Box::new(all)) } else { all }
                } else {
                    Self::condition(input, 0)?
                };
                input.expect_exhausted()?;
                Ok::<_, ParseError<'_, ()>>(query)
            });
            while input.next().is_ok() {}
            Ok::<_, ParseError<'_, ()>>(query.unwrap_or(Self::Constant(Some(false))))
        });
        queries.map_or(Self::Constant(Some(false)), Self::Or)
    }

    fn condition<'i>(input: &mut Parser<'i, '_>, depth: usize) -> Result<'i, Self> {
        if depth > MAX_DEPTH {
            return Err(invalid(input));
        }
        if keyword(input, &["not"]) {
            return Ok(Self::Not(Box::new(Self::primary(input, depth)?)));
        }
        let mut parts = vec![Self::primary(input, depth)?];
        let any = keyword(input, &["or"]);
        if !any && !keyword(input, &["and"]) {
            return Ok(parts.remove(0));
        }
        loop {
            parts.push(Self::primary(input, depth)?);
            if !keyword(input, &[if any { "or" } else { "and" }]) {
                break;
            }
        }
        Ok(if any { Self::Or(parts) } else { Self::And(parts) })
    }

    fn primary<'i>(input: &mut Parser<'i, '_>, depth: usize) -> Result<'i, Self> {
        input.expect_parenthesis_block()?;
        input.parse_nested_block(|input| {
            if let Ok(feature) = input.try_parse(Self::feature) {
                return Ok(feature);
            }
            if let Ok(condition) = input.try_parse(|input| {
                let condition = Self::condition(input, depth + 1)?;
                input.expect_exhausted()?;
                Ok::<_, ParseError<'i, ()>>(condition)
            }) {
                return Ok(condition);
            }
            while input.next().is_ok() {}
            Ok(Self::Constant(None))
        })
    }

    fn axis(name: &str) -> Option<Axis> {
        Some(match name {
            "width" | "device-width" => Axis::Width,
            "height" | "device-height" => Axis::Height,
            "aspect-ratio" | "device-aspect-ratio" => Axis::Ratio,
            _ => return None,
        })
    }

    fn bound<'i>(input: &mut Parser<'i, '_>, axis: Axis) -> Result<'i, Calc> {
        if matches!(axis, Axis::Ratio) {
            let ratio = AspectRatio::parse(input)?;
            let ratio = AspectRatio::compute(&ratio, &Context::PROBE).ok_or_else(|| invalid(input))?;
            return Ok(Calc::number(ratio));
        }
        let calc = Calc::parse(input, &[])?;
        match calc.evaluate(&Context::PROBE) {
            Some(amount) if amount.is_pixels() => Ok(calc),
            _ => Err(invalid(input)),
        }
    }

    fn comparison<'i>(input: &mut Parser<'i, '_>) -> Result<'i, Comparison> {
        let first = input.next()?.clone();
        let equal = input
            .try_parse(|input| match input.next_including_whitespace()? {
                Token::Delim('=') => Ok(()),
                _ => Err::<(), ParseError<'i, ()>>(invalid(input)),
            })
            .is_ok();
        Ok(match (first, equal) {
            (Token::Delim('<'), false) => Comparison::Less,
            (Token::Delim('<'), true) => Comparison::LessEqual,
            (Token::Delim('='), false) => Comparison::Equal,
            (Token::Delim('>'), true) => Comparison::GreaterEqual,
            (Token::Delim('>'), false) => Comparison::Greater,
            _ => return Err(invalid(input)),
        })
    }

    fn feature<'i>(input: &mut Parser<'i, '_>) -> Result<'i, Self> {
        let ranged = input.try_parse(|input| {
            let name = input.expect_ident()?.to_ascii_lowercase();
            let axis = Self::axis(&name).ok_or_else(|| invalid(input))?;
            let comparison = Self::comparison(input)?;
            let query = Self::Compare(axis, comparison, Self::bound(input, axis)?);
            input.expect_exhausted()?;
            Ok::<_, ParseError<'i, ()>>(query)
        });
        if let Ok(query) = ranged {
            return Ok(query);
        }
        for axis in [Axis::Width, Axis::Ratio] {
            let reversed = input.try_parse(|input| {
                let low = Self::bound(input, axis)?;
                let left = Self::comparison(input)?;
                let name = input.expect_ident()?.to_ascii_lowercase();
                let named = Self::axis(&name).ok_or_else(|| invalid(input))?;
                if matches!(named, Axis::Ratio) != matches!(axis, Axis::Ratio) {
                    return Err(invalid(input));
                }
                let flipped = match left {
                    Comparison::Less => Comparison::Greater,
                    Comparison::LessEqual => Comparison::GreaterEqual,
                    Comparison::Equal => Comparison::Equal,
                    Comparison::GreaterEqual => Comparison::LessEqual,
                    Comparison::Greater => Comparison::Less,
                };
                let mut parts = vec![Self::Compare(named, flipped, low)];
                if !input.is_exhausted() {
                    let right = Self::comparison(input)?;
                    parts.push(Self::Compare(named, right, Self::bound(input, axis)?));
                }
                input.expect_exhausted()?;
                Ok(Self::And(parts))
            });
            if reversed.is_ok() {
                return reversed;
            }
        }
        let name = input.expect_ident()?.to_ascii_lowercase();
        if input.is_exhausted() {
            return Ok(match name.as_str() {
                "width"
                | "height"
                | "aspect-ratio"
                | "orientation"
                | "hover"
                | "any-hover"
                | "pointer"
                | "any-pointer"
                | "color"
                | "prefers-color-scheme" => Self::Constant(Some(true)),
                "prefers-reduced-motion" => Self::ReducedMotion(true),
                "monochrome" | "grid" => Self::Constant(Some(false)),
                _ => Self::Constant(None),
            });
        }
        input.expect_colon()?;
        let bare = name.strip_prefix("-webkit-").unwrap_or(&name);
        let (comparison, bare) = if let Some(bare) = bare.strip_prefix("min-") {
            (Comparison::GreaterEqual, bare)
        } else if let Some(bare) = bare.strip_prefix("max-") {
            (Comparison::LessEqual, bare)
        } else {
            (Comparison::Equal, bare)
        };
        if let Some(axis) = Self::axis(bare) {
            let query = Self::Compare(axis, comparison, Self::bound(input, axis)?);
            input.expect_exhausted()?;
            return Ok(query);
        }
        let value = input.expect_ident()?.to_ascii_lowercase();
        input.expect_exhausted()?;
        Ok(match (name.as_str(), value.as_str()) {
            ("orientation", "portrait" | "landscape") => Self::Portrait(value == "portrait"),
            ("prefers-color-scheme", "dark" | "light") => Self::Dark(value == "dark"),
            ("prefers-reduced-motion", "reduce" | "no-preference") => Self::ReducedMotion(value == "reduce"),
            ("hover" | "any-hover", "hover") | ("pointer" | "any-pointer", "fine") => Self::Constant(Some(true)),
            ("any-hover" | "hover" | "any-pointer" | "pointer", _) => Self::Constant(Some(false)),
            ("prefers-contrast" | "prefers-reduced-transparency" | "prefers-reduced-data", _) => {
                Self::Constant(Some(value == "no-preference"))
            }
            ("display-mode", _) => Self::Constant(Some(value == "browser")),
            ("forced-colors" | "inverted-colors", _) => Self::Constant(Some(value == "none")),
            _ => Self::Constant(None),
        })
    }

    pub fn evaluate(&self, env: &Env) -> Option<bool> {
        Some(match self {
            Self::Constant(value) => return *value,
            Self::Compare(axis, comparison, bound) => {
                let context = Context {
                    width: env.width,
                    height: env.height,
                    font_size: env.root_font_size,
                    root_font_size: env.root_font_size,
                    ..Context::PROBE
                };
                let Amount { value: bound, .. } = bound.evaluate(&context)?;
                let actual = match axis {
                    Axis::Width => env.width,
                    Axis::Height => env.height,
                    Axis::Ratio => env.width / env.height,
                };
                match comparison {
                    Comparison::Less => actual < bound,
                    Comparison::LessEqual => actual <= bound,
                    Comparison::Equal => (actual - bound).abs() < 0.001,
                    Comparison::GreaterEqual => actual >= bound,
                    Comparison::Greater => actual > bound,
                }
            }
            Self::Portrait(portrait) => (env.height >= env.width) == *portrait,
            Self::Dark(dark) => env.dark == *dark,
            Self::ReducedMotion(reduced) => env.reduced_motion == *reduced,
            Self::Not(query) => !query.evaluate(env)?,
            Self::And(parts) | Self::Or(parts) => {
                let decisive = matches!(self, Self::Or(_));
                let mut unknown = false;
                for part in parts {
                    match part.evaluate(env) {
                        Some(value) if value == decisive => return Some(decisive),
                        Some(_) => {}
                        None => unknown = true,
                    }
                }
                if unknown {
                    return None;
                }
                !decisive
            }
        })
    }
}
