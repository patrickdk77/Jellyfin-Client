use std::{fmt::Debug, sync::Arc};

use cssparser::{ParseError, Parser, Token, match_ignore_ascii_case};

use crate::{
    animation::Blend,
    color::{Color, ColorValue, Rgba},
    element::{Atom, Node, attribute_atom},
    style::{
        Align, BackgroundRepeat, BackgroundSize, ClipPath, ColorStop, Content, Corners, FilterFunction, GradientAngle,
        GridLine, Image, Length, LineHeight, Point, RadialSize, Repeat, RepeatCount, Shadow, ShapeRadius, Sides,
        TextDecoration, Timing, Track, TrackBreadth, TrackSize, TransformFunction,
    },
    url,
};

const MAX_DEPTH: usize = 32;

pub(crate) type Result<'i, T> = std::result::Result<T, ParseError<'i, ()>>;

pub(crate) fn invalid<'i>(input: &Parser<'i, '_>) -> ParseError<'i, ()> {
    input.new_custom_error(())
}

pub(crate) struct Context<'a> {
    pub width: f32,
    pub height: f32,
    pub font_size: f32,
    pub root_font_size: f32,
    pub parent_weight: f32,
    pub color: Rgba,
    pub element: Option<Node<'a>>,
    pub base_url: Option<&'a str>,
}

impl Context<'_> {
    pub const PROBE: Context<'static> = Context {
        width: 1000.0,
        height: 1000.0,
        font_size: 16.0,
        root_font_size: 16.0,
        parent_weight: 400.0,
        color: Rgba::BLACK,
        element: None,
        base_url: None,
    };
}

pub(crate) trait Value {
    type Specified: Clone + Debug;
    type Computed;

    fn parse<'i>(input: &mut Parser<'i, '_>) -> Result<'i, Self::Specified>;
    fn compute(value: &Self::Specified, context: &Context<'_>) -> Self::Computed;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unit {
    Px,
    Em,
    Rem,
    Vw,
    Vh,
    Vmin,
    Vmax,
    Degrees,
    Seconds,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Number,
    Length,
    Angle,
    Time,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Amount {
    pub value: f32,
    pub percent: f32,
    pub kind: Kind,
}

impl Amount {
    fn is_length(&self) -> bool {
        self.kind == Kind::Length || self.kind == Kind::Number && self.value == 0.0
    }

    pub fn is_pixels(&self) -> bool {
        self.is_length() && self.percent == 0.0
    }

    fn is_ratio(&self) -> bool {
        self.kind == Kind::Number || self.kind == Kind::Length && self.value == 0.0
    }

    pub fn is_number(&self) -> bool {
        self.kind == Kind::Number
    }

    fn is_angle(&self) -> bool {
        self.kind == Kind::Angle || self.kind == Kind::Number && self.value == 0.0
    }

    fn is_time(&self) -> bool {
        self.kind == Kind::Time
    }

    fn length(self) -> Length {
        if self.percent == 0.0 {
            Length::Px(self.value)
        } else if self.value == 0.0 {
            Length::Percent(self.percent)
        } else {
            Length::Calc {
                percent: self.percent,
                px: self.value,
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Math {
    Min,
    Max,
    Clamp,
    Abs,
    Sign,
    Round,
    RoundUp,
    RoundDown,
    Mod,
    Rem,
    Sin,
    Cos,
    Tan,
    Sqrt,
    Pow,
}

#[derive(Clone, Debug)]
pub(crate) enum Calc {
    Fixed(Amount),
    Dimension(f32, Unit),
    Sum(Vec<Calc>),
    Product(Vec<Calc>),
    Invert(Box<Calc>),
    Function(Math, Vec<Calc>),
}

impl Calc {
    pub fn number(value: f32) -> Self {
        Self::Fixed(Amount {
            value,
            percent: 0.0,
            kind: Kind::Number,
        })
    }

    pub fn parse<'i>(input: &mut Parser<'i, '_>, variables: &[(&str, f32)]) -> Result<'i, Self> {
        Self::term(input, variables, 0, false)
    }

    fn term<'i>(input: &mut Parser<'i, '_>, variables: &[(&str, f32)], depth: usize, nested: bool) -> Result<'i, Self> {
        if depth > MAX_DEPTH {
            return Err(invalid(input));
        }
        match input.next()?.clone() {
            Token::Number { value, .. } => Ok(Self::number(value)),
            Token::Percentage { unit_value, .. } => Ok(Self::Fixed(Amount {
                value: 0.0,
                percent: unit_value * 100.0,
                kind: Kind::Length,
            })),
            Token::Dimension { value, unit, .. } => {
                let (scale, unit) = match_ignore_ascii_case! { &unit,
                    "px" => (1.0, Unit::Px),
                    "em" => (1.0, Unit::Em),
                    "rem" => (1.0, Unit::Rem),
                    "ch" | "ex" => (0.5, Unit::Em),
                    "lh" => (1.2, Unit::Em),
                    "vw" | "dvw" | "svw" | "lvw" | "cqw" | "cqi" => (1.0, Unit::Vw),
                    "vh" | "dvh" | "svh" | "lvh" | "cqh" | "cqb" => (1.0, Unit::Vh),
                    "vmin" | "dvmin" | "svmin" | "lvmin" | "cqmin" => (1.0, Unit::Vmin),
                    "vmax" | "dvmax" | "svmax" | "lvmax" | "cqmax" => (1.0, Unit::Vmax),
                    "pt" => (96.0 / 72.0, Unit::Px),
                    "pc" => (16.0, Unit::Px),
                    "in" => (96.0, Unit::Px),
                    "cm" => (96.0 / 2.54, Unit::Px),
                    "mm" => (96.0 / 25.4, Unit::Px),
                    "deg" => (1.0, Unit::Degrees),
                    "rad" => (180.0 / std::f32::consts::PI, Unit::Degrees),
                    "grad" => (0.9, Unit::Degrees),
                    "turn" => (360.0, Unit::Degrees),
                    "s" => (1.0, Unit::Seconds),
                    "ms" => (0.001, Unit::Seconds),
                    _ => return Err(invalid(input)),
                };
                Ok(Self::Dimension(value * scale, unit))
            }
            Token::Ident(name) => {
                if let Some((_, value)) = variables
                    .iter()
                    .find(|(variable, _)| name.eq_ignore_ascii_case(variable))
                {
                    return Ok(Self::number(*value));
                }
                match_ignore_ascii_case! { &name,
                    "pi" if nested => Ok(Self::number(std::f32::consts::PI)),
                    "e" if nested => Ok(Self::number(std::f32::consts::E)),
                    "infinity" if nested => Ok(Self::number(f32::MAX)),
                    "-infinity" if nested => Ok(Self::number(f32::MIN)),
                    _ => Err(invalid(input)),
                }
            }
            Token::ParenthesisBlock if nested => {
                input.parse_nested_block(|input| Self::sum(input, variables, depth + 1))
            }
            Token::Function(name) => {
                let mut math = match_ignore_ascii_case! { &name,
                    "calc" | "-webkit-calc" | "-moz-calc" => {
                        return input.parse_nested_block(|input| Self::sum(input, variables, depth + 1));
                    },
                    "min" => Math::Min,
                    "max" => Math::Max,
                    "clamp" => Math::Clamp,
                    "abs" => Math::Abs,
                    "sign" => Math::Sign,
                    "round" => Math::Round,
                    "mod" => Math::Mod,
                    "rem" => Math::Rem,
                    "sin" => Math::Sin,
                    "cos" => Math::Cos,
                    "tan" => Math::Tan,
                    "sqrt" => Math::Sqrt,
                    "pow" => Math::Pow,
                    _ => return Err(invalid(input)),
                };
                input.parse_nested_block(|input| {
                    if matches!(math, Math::Round)
                        && let Ok(strategy) = input.try_parse(|input| input.expect_ident_cloned())
                    {
                        input.expect_comma()?;
                        math = match_ignore_ascii_case! { &strategy,
                            "up" => Math::RoundUp,
                            "down" | "to-zero" => Math::RoundDown,
                            _ => Math::Round,
                        };
                    }
                    let mut arguments = input.parse_comma_separated(|input| Self::sum(input, variables, depth + 1))?;
                    let count = match math {
                        Math::Min | Math::Max => arguments.len(),
                        Math::Clamp => 3,
                        Math::Round | Math::RoundUp | Math::RoundDown => {
                            if arguments.len() == 1 {
                                arguments.push(Self::number(1.0));
                            }
                            2
                        }
                        Math::Mod | Math::Rem | Math::Pow => 2,
                        _ => 1,
                    };
                    if arguments.len() != count {
                        return Err(invalid(input));
                    }
                    Ok(Self::Function(math, arguments))
                })
            }
            _ => Err(invalid(input)),
        }
    }

    fn sum<'i>(input: &mut Parser<'i, '_>, variables: &[(&str, f32)], depth: usize) -> Result<'i, Self> {
        let mut terms = vec![Self::product(input, variables, depth)?];
        while !input.is_exhausted() {
            let state = input.state();
            match input.next()? {
                Token::Delim('+') => terms.push(Self::product(input, variables, depth)?),
                Token::Delim('-') => {
                    let term = Self::product(input, variables, depth)?;
                    terms.push(Self::Product(vec![Self::number(-1.0), term]));
                }
                _ => {
                    input.reset(&state);
                    break;
                }
            }
        }
        Ok(if terms.len() == 1 {
            terms.remove(0)
        } else {
            Self::Sum(terms)
        })
    }

    fn product<'i>(input: &mut Parser<'i, '_>, variables: &[(&str, f32)], depth: usize) -> Result<'i, Self> {
        let mut factors = vec![Self::term(input, variables, depth, true)?];
        while !input.is_exhausted() {
            let state = input.state();
            match input.next()? {
                Token::Delim('*') => factors.push(Self::term(input, variables, depth, true)?),
                Token::Delim('/') => {
                    factors.push(Self::Invert(Box::new(Self::term(input, variables, depth, true)?)));
                }
                _ => {
                    input.reset(&state);
                    break;
                }
            }
        }
        Ok(if factors.len() == 1 {
            factors.remove(0)
        } else {
            Self::Product(factors)
        })
    }

    pub fn evaluate(&self, context: &Context<'_>) -> Option<Amount> {
        let amount = match self {
            Self::Fixed(amount) => *amount,
            Self::Dimension(value, unit) => {
                let (scale, kind) = match unit {
                    Unit::Px => (1.0, Kind::Length),
                    Unit::Em => (context.font_size, Kind::Length),
                    Unit::Rem => (context.root_font_size, Kind::Length),
                    Unit::Vw => (context.width / 100.0, Kind::Length),
                    Unit::Vh => (context.height / 100.0, Kind::Length),
                    Unit::Vmin => (context.width.min(context.height) / 100.0, Kind::Length),
                    Unit::Vmax => (context.width.max(context.height) / 100.0, Kind::Length),
                    Unit::Degrees => (1.0, Kind::Angle),
                    Unit::Seconds => (1.0, Kind::Time),
                };
                Amount {
                    value: value * scale,
                    percent: 0.0,
                    kind,
                }
            }
            Self::Sum(terms) => {
                let mut total = terms.first()?.evaluate(context)?;
                for term in &terms[1..] {
                    let term = term.evaluate(context)?;
                    if term.kind != total.kind {
                        if total.is_number() && total.value == 0.0 {
                            total.kind = term.kind;
                        } else if !term.is_number() || term.value != 0.0 {
                            return None;
                        }
                    }
                    total.value += term.value;
                    total.percent += term.percent;
                }
                total
            }
            Self::Product(factors) => {
                let mut total = factors.first()?.evaluate(context)?;
                for factor in &factors[1..] {
                    let factor = factor.evaluate(context)?;
                    let (scale, amount) = if factor.is_number() {
                        (factor.value, total)
                    } else if total.is_number() {
                        (total.value, factor)
                    } else {
                        return None;
                    };
                    total = Amount {
                        value: amount.value * scale,
                        percent: amount.percent * scale,
                        kind: amount.kind,
                    };
                }
                total
            }
            Self::Invert(value) => {
                let amount = value.evaluate(context)?;
                if !amount.is_number() || amount.value == 0.0 {
                    return None;
                }
                Amount {
                    value: 1.0 / amount.value,
                    ..amount
                }
            }
            Self::Function(math, arguments) => {
                let arguments: Vec<Amount> = arguments
                    .iter()
                    .map(|argument| argument.evaluate(context))
                    .collect::<Option<_>>()?;
                let first = *arguments.first()?;
                let kind = arguments
                    .iter()
                    .map(|amount| amount.kind)
                    .find(|kind| *kind != Kind::Number);
                let kind = kind.unwrap_or(Kind::Number);
                if arguments
                    .iter()
                    .any(|amount| amount.kind != kind && !(amount.is_number() && amount.value == 0.0))
                    && !matches!(math, Math::Round | Math::RoundUp | Math::RoundDown)
                {
                    return None;
                }
                let size = |amount: &Amount| amount.value + amount.percent * context.width / 100.0;
                let smaller = |a: Amount, b: Amount| if size(&b) < size(&a) { b } else { a };
                let larger = |a: Amount, b: Amount| if size(&b) > size(&a) { b } else { a };
                let value = match math {
                    Math::Min | Math::Max | Math::Clamp => {
                        let amount = match math {
                            Math::Min => arguments.into_iter().reduce(smaller)?,
                            Math::Max => arguments.into_iter().reduce(larger)?,
                            _ => larger(first, smaller(arguments[1], arguments[2])),
                        };
                        return Some(Amount { kind, ..amount });
                    }
                    Math::Abs => {
                        return Some(if size(&first) < 0.0 {
                            Amount {
                                value: -first.value,
                                percent: -first.percent,
                                kind,
                            }
                        } else {
                            first
                        });
                    }
                    Math::Round | Math::RoundUp | Math::RoundDown | Math::Mod | Math::Rem => {
                        let (value, step) = (first.value, arguments[1].value);
                        if step == 0.0 || first.percent != 0.0 {
                            return None;
                        }
                        let value = match math {
                            Math::Round => (value / step).round() * step,
                            Math::RoundUp => (value / step).ceil() * step,
                            Math::RoundDown => (value / step).floor() * step,
                            Math::Mod => value.rem_euclid(step),
                            _ => value % step,
                        };
                        return Some(Amount {
                            value,
                            percent: 0.0,
                            kind,
                        });
                    }
                    Math::Sign => size(&first).signum(),
                    Math::Sin | Math::Cos | Math::Tan => {
                        let radians = if kind == Kind::Angle {
                            first.value.to_radians()
                        } else {
                            first.value
                        };
                        match math {
                            Math::Sin => radians.sin(),
                            Math::Cos => radians.cos(),
                            _ => radians.tan(),
                        }
                    }
                    Math::Sqrt => first.value.sqrt(),
                    Math::Pow => first.value.powf(arguments[1].value),
                };
                Amount {
                    value,
                    percent: 0.0,
                    kind: Kind::Number,
                }
            }
        };
        (amount.value.is_finite() && amount.percent.is_finite()).then_some(amount)
    }

    fn value(&self, context: &Context<'_>) -> f32 {
        self.evaluate(context).map_or(0.0, |amount| amount.value)
    }

    fn ratio(&self, context: &Context<'_>) -> f32 {
        self.evaluate(context)
            .map_or(0.0, |amount| amount.value + amount.percent / 100.0)
    }

    fn length(&self, context: &Context<'_>) -> Length {
        self.evaluate(context).map_or(Length::ZERO, Amount::length)
    }
}

fn amount<'i>(input: &mut Parser<'i, '_>, accept: fn(&Amount) -> bool) -> Result<'i, Calc> {
    let calc = Calc::parse(input, &[])?;
    match calc.evaluate(&Context::PROBE) {
        Some(amount) if accept(&amount) => Ok(calc),
        _ => Err(invalid(input)),
    }
}

pub(crate) fn keyword<'i>(input: &mut Parser<'i, '_>, names: &[&str]) -> bool {
    input
        .try_parse(|input| {
            let name = input.expect_ident()?;
            if names.iter().any(|expected| name.eq_ignore_ascii_case(expected)) {
                Ok(())
            } else {
                Err::<(), ParseError<'i, ()>>(input.new_custom_error(()))
            }
        })
        .is_ok()
}

macro_rules! numeric {
    ($($name:ident: $accept:ident, $method:ident -> $output:ty $(, [$($text:literal => $keyword:expr),+])?;)+) => {$(
        pub(crate) struct $name;

        impl Value for $name {
            type Specified = Calc;
            type Computed = $output;

            fn parse<'i>(input: &mut Parser<'i, '_>) -> Result<'i, Calc> {
                $($(if keyword(input, &[$text]) {
                    return Ok($keyword);
                })+)?
                amount(input, Amount::$accept)
            }

            fn compute(value: &Calc, context: &Context<'_>) -> $output {
                value.$method(context)
            }
        }
    )+};
}

numeric! {
    Extent: is_length, length -> Length, ["normal" => Calc::number(0.0)];
    Pixels: is_pixels, value -> f32, ["normal" => Calc::number(0.0)];
    LineWidth: is_pixels, value -> f32, [
        "thin" => Calc::Dimension(1.0, Unit::Px),
        "medium" => Calc::Dimension(3.0, Unit::Px),
        "thick" => Calc::Dimension(5.0, Unit::Px)
    ];
    Number: is_number, value -> f32;
    Angle: is_angle, value -> f32, ["none" => Calc::number(0.0)];
    Time: is_time, value -> f32;
}

pub(crate) struct Radius;

impl Value for Radius {
    type Specified = Calc;
    type Computed = Length;

    fn parse<'i>(input: &mut Parser<'i, '_>) -> Result<'i, Calc> {
        let radius = Extent::parse(input)?;
        let _ = input.try_parse(Extent::parse);
        Ok(radius)
    }

    fn compute(value: &Calc, context: &Context<'_>) -> Length {
        value.length(context)
    }
}

pub(crate) struct Opacity;

impl Value for Opacity {
    type Specified = Calc;
    type Computed = f32;

    fn parse<'i>(input: &mut Parser<'i, '_>) -> Result<'i, Calc> {
        amount(input, Amount::is_ratio)
    }

    fn compute(value: &Calc, context: &Context<'_>) -> f32 {
        value.ratio(context).clamp(0.0, 1.0)
    }
}

pub(crate) struct Integer;

impl Value for Integer {
    type Specified = Calc;
    type Computed = i32;

    fn parse<'i>(input: &mut Parser<'i, '_>) -> Result<'i, Calc> {
        amount(input, Amount::is_number)
    }

    fn compute(value: &Calc, context: &Context<'_>) -> i32 {
        value.value(context).round() as i32
    }
}

pub(crate) struct ZIndex;

impl Value for ZIndex {
    type Specified = Option<Calc>;
    type Computed = Option<i32>;

    fn parse<'i>(input: &mut Parser<'i, '_>) -> Result<'i, Option<Calc>> {
        if keyword(input, &["auto"]) {
            return Ok(None);
        }
        Integer::parse(input).map(Some)
    }

    fn compute(value: &Option<Calc>, context: &Context<'_>) -> Option<i32> {
        value.as_ref().map(|value| Integer::compute(value, context))
    }
}

pub(crate) struct LineClamp;

impl Value for LineClamp {
    type Specified = Option<Calc>;
    type Computed = Option<u32>;

    fn parse<'i>(input: &mut Parser<'i, '_>) -> Result<'i, Option<Calc>> {
        if keyword(input, &["none", "auto"]) {
            return Ok(None);
        }
        Integer::parse(input).map(Some)
    }

    fn compute(value: &Option<Calc>, context: &Context<'_>) -> Option<u32> {
        let lines = Integer::compute(value.as_ref()?, context);
        u32::try_from(lines).ok().filter(|lines| *lines > 0)
    }
}

pub(crate) struct AspectRatio;

impl Value for AspectRatio {
    type Specified = Option<(Calc, Calc)>;
    type Computed = Option<f32>;

    fn parse<'i>(input: &mut Parser<'i, '_>) -> Result<'i, Self::Specified> {
        let auto = keyword(input, &["auto"]);
        if auto && input.is_exhausted() {
            return Ok(None);
        }
        let width = Number::parse(input)?;
        let height = if input.try_parse(|input| input.expect_delim('/')).is_ok() {
            Number::parse(input)?
        } else {
            Calc::number(1.0)
        };
        let _ = keyword(input, &["auto"]);
        Ok(Some((width, height)))
    }

    fn compute(value: &Self::Specified, context: &Context<'_>) -> Option<f32> {
        let (width, height) = value.as_ref()?;
        let ratio = width.value(context) / height.value(context);
        (ratio.is_finite() && ratio > 0.0).then_some(ratio)
    }
}

#[derive(Clone, Debug)]
pub(crate) enum SpecifiedSize {
    Keyword(Length),
    Length(Calc),
}

pub(crate) struct Size;

impl Value for Size {
    type Specified = SpecifiedSize;
    type Computed = Length;

    fn parse<'i>(input: &mut Parser<'i, '_>) -> Result<'i, SpecifiedSize> {
        let Ok(name) = input.try_parse(|input| input.expect_ident_cloned()) else {
            if input
                .try_parse(|input| input.expect_function_matching("fit-content"))
                .is_ok()
            {
                input.parse_nested_block(Extent::parse)?;
                return Ok(SpecifiedSize::Keyword(Length::FitContent));
            }
            return Extent::parse(input).map(SpecifiedSize::Length);
        };
        Ok(SpecifiedSize::Keyword(match_ignore_ascii_case! { &name,
            "auto" | "none" | "content" => Length::Auto,
            "min-content" | "-webkit-min-content" => Length::MinContent,
            "max-content" | "-webkit-max-content" | "intrinsic" => Length::MaxContent,
            "fit-content" | "-webkit-fit-content" => Length::FitContent,
            "-webkit-fill-available" | "stretch" => Length::Percent(100.0),
            _ => return Err(invalid(input)),
        }))
    }

    fn compute(value: &SpecifiedSize, context: &Context<'_>) -> Length {
        match value {
            SpecifiedSize::Keyword(length) => *length,
            SpecifiedSize::Length(calc) => calc.length(context),
        }
    }
}

impl Value for Align {
    type Specified = Self;
    type Computed = Self;

    fn parse<'i>(input: &mut Parser<'i, '_>) -> Result<'i, Self> {
        let _ = keyword(input, &["safe", "unsafe", "first", "last", "legacy"]);
        let name = input.expect_ident_cloned()?;
        Ok(match_ignore_ascii_case! { &name,
            "normal" => Self::Normal,
            "auto" => Self::Auto,
            "start" | "self-start" | "left" => Self::Start,
            "end" | "self-end" | "right" => Self::End,
            "flex-start" => Self::FlexStart,
            "flex-end" => Self::FlexEnd,
            "center" => Self::Center,
            "baseline" => Self::Baseline,
            "stretch" => Self::Stretch,
            "space-between" => Self::SpaceBetween,
            "space-around" => Self::SpaceAround,
            "space-evenly" => Self::SpaceEvenly,
            _ => return Err(invalid(input)),
        })
    }

    fn compute(value: &Self, _: &Context<'_>) -> Self {
        *value
    }
}

impl Value for GridLine {
    type Specified = Self;
    type Computed = Self;

    fn parse<'i>(input: &mut Parser<'i, '_>) -> Result<'i, Self> {
        if keyword(input, &["auto"]) {
            return Ok(Self::Auto);
        }
        if keyword(input, &["span"]) {
            let count = input.expect_integer()?;
            return u32::try_from(count)
                .ok()
                .filter(|count| *count > 0)
                .map(Self::Span)
                .ok_or_else(|| invalid(input));
        }
        match input.expect_integer()? {
            0 => Err(invalid(input)),
            line => Ok(Self::Line(line)),
        }
    }

    fn compute(value: &Self, _: &Context<'_>) -> Self {
        *value
    }
}

#[derive(Clone, Debug)]
pub(crate) enum SpecifiedBreadth {
    Size(SpecifiedSize),
    Fr(f32),
}

impl SpecifiedBreadth {
    fn parse<'i>(input: &mut Parser<'i, '_>) -> Result<'i, Self> {
        let fraction = input.try_parse(|input| match input.next()? {
            Token::Dimension { value, unit, .. } if unit.eq_ignore_ascii_case("fr") => Ok(Self::Fr(*value)),
            _ => Err(invalid(input)),
        });
        fraction.or_else(|_| Size::parse(input).map(Self::Size))
    }

    fn compute(&self, context: &Context<'_>) -> TrackBreadth {
        match self {
            Self::Size(size) => TrackBreadth::Length(Size::compute(size, context)),
            Self::Fr(fraction) => TrackBreadth::Fr(*fraction),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) enum SpecifiedTrack {
    Breadth(SpecifiedBreadth),
    MinMax(SpecifiedBreadth, SpecifiedBreadth),
    FitContent(Calc),
    Repeat(RepeatCount, Vec<SpecifiedTrack>),
}

impl SpecifiedTrack {
    fn list<'i>(input: &mut Parser<'i, '_>, repeat: bool) -> Result<'i, Vec<Self>> {
        let mut tracks = Vec::new();
        while !input.is_exhausted() {
            let state = input.state();
            if input.try_parse(|input| input.expect_delim('/')).is_ok() {
                input.reset(&state);
                break;
            }
            if input.try_parse(|input| input.expect_square_bracket_block()).is_ok() {
                input.parse_nested_block(|input| {
                    while input.next().is_ok() {}
                    Ok::<_, ParseError<'i, ()>>(())
                })?;
                continue;
            }
            let Ok(Token::Function(name)) = input.next().cloned() else {
                input.reset(&state);
                tracks.push(Self::Breadth(SpecifiedBreadth::parse(input)?));
                continue;
            };
            tracks.push(match_ignore_ascii_case! { &name,
                "minmax" => input.parse_nested_block(|input| {
                    let min = SpecifiedBreadth::parse(input)?;
                    input.expect_comma()?;
                    Ok(Self::MinMax(min, SpecifiedBreadth::parse(input)?))
                })?,
                "fit-content" => Self::FitContent(input.parse_nested_block(Extent::parse)?),
                "repeat" if repeat => input.parse_nested_block(|input| {
                    let count = if keyword(input, &["auto-fill"]) {
                        RepeatCount::AutoFill
                    } else if keyword(input, &["auto-fit"]) {
                        RepeatCount::AutoFit
                    } else {
                        let count = Integer::parse(input)?.value(&Context::PROBE);
                        RepeatCount::Times(count.clamp(1.0, 1000.0) as u32)
                    };
                    input.expect_comma()?;
                    Ok(Self::Repeat(count, Self::list(input, false)?))
                })?,
                _ => {
                    input.reset(&state);
                    Self::Breadth(SpecifiedBreadth::parse(input)?)
                }
            });
        }
        if tracks.is_empty() {
            return Err(invalid(input));
        }
        Ok(tracks)
    }

    fn compute(&self, context: &Context<'_>) -> Track {
        Track::Size(match self {
            Self::Breadth(breadth) => TrackSize::Breadth(breadth.compute(context)),
            Self::MinMax(min, max) => TrackSize::MinMax(min.compute(context), max.compute(context)),
            Self::FitContent(limit) => TrackSize::FitContent(limit.length(context)),
            Self::Repeat(count, tracks) => {
                let sizes = tracks.iter().filter_map(|track| match track.compute(context) {
                    Track::Size(size) => Some(size),
                    Track::Repeat(..) => None,
                });
                return Track::Repeat(*count, sizes.collect());
            }
        })
    }
}

pub(crate) struct Tracks;

impl Value for Tracks {
    type Specified = Vec<SpecifiedTrack>;
    type Computed = Vec<Track>;

    fn parse<'i>(input: &mut Parser<'i, '_>) -> Result<'i, Self::Specified> {
        if keyword(input, &["none"]) {
            return Ok(Vec::new());
        }
        SpecifiedTrack::list(input, true)
    }

    fn compute(value: &Self::Specified, context: &Context<'_>) -> Vec<Track> {
        value.iter().map(|track| track.compute(context)).collect()
    }
}

pub(crate) struct List<T>(std::marker::PhantomData<T>);

impl<T: Value> Value for List<T> {
    type Specified = Vec<T::Specified>;
    type Computed = Vec<T::Computed>;

    fn parse<'i>(input: &mut Parser<'i, '_>) -> Result<'i, Self::Specified> {
        input.parse_comma_separated(T::parse)
    }

    fn compute(value: &Self::Specified, context: &Context<'_>) -> Self::Computed {
        value.iter().map(|item| T::compute(item, context)).collect()
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Axis {
    base: f32,
    offset: Option<Calc>,
}

impl Axis {
    pub const CENTER: Self = Self {
        base: 50.0,
        offset: None,
    };
    pub const START: Self = Self {
        base: 0.0,
        offset: None,
    };

    fn compute(&self, context: &Context<'_>) -> Length {
        let offset = self.offset.as_ref().and_then(|offset| offset.evaluate(context));
        let mut total = Amount {
            value: 0.0,
            percent: self.base,
            kind: Kind::Length,
        };
        if let Some(offset) = offset {
            let sign = if self.base == 100.0 { -1.0 } else { 1.0 };
            total.value = offset.value * sign;
            total.percent += offset.percent * sign;
        }
        total.length()
    }

    fn edge<'i>(input: &mut Parser<'i, '_>, start: &str, end: &str) -> Result<'i, Self> {
        let name = input.expect_ident_cloned()?;
        let base = if name.eq_ignore_ascii_case(start) {
            0.0
        } else if name.eq_ignore_ascii_case(end) {
            100.0
        } else if name.eq_ignore_ascii_case("center") {
            50.0
        } else {
            return Err(invalid(input));
        };
        Ok(Self { base, offset: None })
    }

    fn parse<'i>(input: &mut Parser<'i, '_>, start: &str, end: &str) -> Result<'i, Self> {
        let Ok(mut axis) = input.try_parse(|input| Self::edge(input, start, end)) else {
            return Ok(Self {
                base: 0.0,
                offset: Some(Extent::parse(input)?),
            });
        };
        if axis.base != 50.0 {
            axis.offset = input.try_parse(|input| amount(input, Amount::is_length)).ok();
        }
        Ok(axis)
    }

    pub fn pair<'i>(input: &mut Parser<'i, '_>) -> Result<'i, (Self, Self)> {
        let centered = input.try_parse(|input| {
            input.expect_ident_matching("center")?;
            let x = Self::edge(input, "left", "right")?;
            if x.base == 50.0 {
                return Err(invalid(input));
            }
            Ok(x)
        });
        if let Ok(x) = centered {
            return Ok((x, Self::CENTER));
        }
        let swapped = input.try_parse(|input| {
            let y = Self::edge(input, "top", "bottom")?;
            if y.base == 50.0 {
                return Err(invalid(input));
            }
            let offset = input.try_parse(|input| amount(input, Amount::is_length)).ok();
            let x = input
                .try_parse(|input| Self::parse(input, "left", "right"))
                .unwrap_or(Self::CENTER);
            Ok((x, Self { offset, ..y }))
        });
        if let Ok(pair) = swapped {
            return Ok(pair);
        }
        let two_values = input.try_parse(|input| {
            let mut x = Self::edge(input, "left", "right")?;
            let state = input.state();
            if x.base != 50.0
                && let Ok(offset) = input.try_parse(|input| amount(input, Amount::is_length))
            {
                if let Ok(y) = input.try_parse(|input| Self::edge(input, "top", "bottom")) {
                    x.offset = Some(offset);
                    let offset = input.try_parse(|input| amount(input, Amount::is_length)).ok();
                    return Ok((x, Self { offset, ..y }));
                }
                input.reset(&state);
            }
            let y = input
                .try_parse(|input| Self::parse(input, "top", "bottom"))
                .unwrap_or(Self::CENTER);
            Ok::<_, ParseError<'i, ()>>((x, y))
        });
        if let Ok(pair) = two_values {
            return Ok(pair);
        }
        let x = Self::parse(input, "left", "right")?;
        let y = input
            .try_parse(|input| Self::parse(input, "top", "bottom"))
            .unwrap_or(Self::CENTER);
        Ok((x, y))
    }
}

macro_rules! axes {
    ($($name:ident $start:literal $end:literal;)+) => {$(
        pub(crate) struct $name;

        impl Value for $name {
            type Specified = Axis;
            type Computed = Length;

            fn parse<'i>(input: &mut Parser<'i, '_>) -> Result<'i, Axis> {
                Axis::parse(input, $start, $end)
            }

            fn compute(value: &Axis, context: &Context<'_>) -> Length {
                value.compute(context)
            }
        }
    )+};
}

axes! {
    HorizontalAxis "left" "right";
    VerticalAxis "top" "bottom";
}

pub(crate) struct PositionValue;

impl Value for PositionValue {
    type Specified = (Axis, Axis);
    type Computed = Point;

    fn parse<'i>(input: &mut Parser<'i, '_>) -> Result<'i, Self::Specified> {
        let pair = Axis::pair(input)?;
        let _ = input.try_parse(Pixels::parse);
        Ok(pair)
    }

    fn compute((x, y): &Self::Specified, context: &Context<'_>) -> Point {
        Point {
            x: x.compute(context),
            y: y.compute(context),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Gradient {
    shape: Shape,
    stops: Vec<(Option<Color>, Option<Calc>)>,
    repeating: bool,
}

#[derive(Clone, Debug)]
enum Shape {
    Linear(Calc),
    Corner {
        right: bool,
        bottom: bool,
    },
    Radial {
        circle: bool,
        size: Extents,
        center: (Axis, Axis),
    },
    Conic {
        from: Calc,
        center: (Axis, Axis),
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GradientKind {
    Linear,
    Radial,
    Conic,
}

#[derive(Clone, Debug)]
enum Extents {
    Keyword(RadialSize),
    Explicit(Calc, Calc),
}

impl Gradient {
    fn direction<'i>(input: &mut Parser<'i, '_>, legacy: bool) -> Result<'i, Shape> {
        if let Ok(angle) = input.try_parse(|input| amount(input, Amount::is_angle)) {
            return Ok(Shape::Linear(if legacy {
                Calc::Sum(vec![
                    Calc::Dimension(90.0, Unit::Degrees),
                    Calc::Product(vec![Calc::number(-1.0), angle]),
                ])
            } else {
                angle
            }));
        }
        if !legacy {
            input.expect_ident_matching("to")?;
        }
        let (mut horizontal, mut vertical) = (None, None);
        while !input.is_exhausted() {
            let Ok(name) = input.try_parse(|input| input.expect_ident_cloned()) else {
                break;
            };
            match_ignore_ascii_case! { &name,
                "left" => horizontal = Some(legacy),
                "right" => horizontal = Some(!legacy),
                "top" => vertical = Some(legacy),
                "bottom" => vertical = Some(!legacy),
                _ => return Err(invalid(input)),
            }
        }
        let degrees = match (horizontal, vertical) {
            (Some(right), Some(bottom)) => return Ok(Shape::Corner { right, bottom }),
            (Some(true), None) => 90.0,
            (Some(false), None) => 270.0,
            (None, Some(true)) => 180.0,
            (None, Some(false)) => 0.0,
            (None, None) => return Err(invalid(input)),
        };
        Ok(Shape::Linear(Calc::Dimension(degrees, Unit::Degrees)))
    }

    fn radial<'i>(input: &mut Parser<'i, '_>) -> Result<'i, Shape> {
        let start = input.position();
        let mut circle = None;
        let mut size = None;
        loop {
            if keyword(input, &["circle"]) {
                circle = Some(true);
            } else if keyword(input, &["ellipse"]) {
                circle = Some(false);
            } else if keyword(input, &["closest-side", "contain"]) {
                size = Some(Extents::Keyword(RadialSize::ClosestSide));
            } else if keyword(input, &["closest-corner"]) {
                size = Some(Extents::Keyword(RadialSize::ClosestCorner));
            } else if keyword(input, &["farthest-side"]) {
                size = Some(Extents::Keyword(RadialSize::FarthestSide));
            } else if keyword(input, &["farthest-corner", "cover"]) {
                size = Some(Extents::Keyword(RadialSize::FarthestCorner));
            } else if size.is_none()
                && let Ok(width) = input.try_parse(|input| amount(input, Amount::is_length))
            {
                let height = input.try_parse(|input| amount(input, Amount::is_length)).ok();
                circle.get_or_insert(height.is_none());
                size = Some(Extents::Explicit(width.clone(), height.unwrap_or(width)));
            } else {
                break;
            }
        }
        let center = if keyword(input, &["at"]) {
            Axis::pair(input)?
        } else {
            (Axis::CENTER, Axis::CENTER)
        };
        if input.position() == start {
            return Err(invalid(input));
        }
        Ok(Shape::Radial {
            circle: circle.unwrap_or(false),
            size: size.unwrap_or(Extents::Keyword(RadialSize::FarthestCorner)),
            center,
        })
    }

    fn parse<'i>(input: &mut Parser<'i, '_>, kind: GradientKind, repeating: bool, legacy: bool) -> Result<'i, Self> {
        let header = input.try_parse(|input| {
            let shape = match kind {
                GradientKind::Linear => Self::direction(input, legacy)?,
                GradientKind::Radial => Self::radial(input)?,
                GradientKind::Conic => {
                    let start = input.position();
                    let from = if keyword(input, &["from"]) {
                        amount(input, Amount::is_angle)?
                    } else {
                        Calc::number(0.0)
                    };
                    let center = if keyword(input, &["at"]) {
                        Axis::pair(input)?
                    } else {
                        (Axis::CENTER, Axis::CENTER)
                    };
                    if input.position() == start {
                        return Err(invalid(input));
                    }
                    Shape::Conic { from, center }
                }
            };
            input.expect_comma()?;
            Ok::<_, ParseError<'i, ()>>(shape)
        });
        let shape = header.unwrap_or_else(|_| match kind {
            GradientKind::Linear => Shape::Linear(Calc::Dimension(180.0, Unit::Degrees)),
            GradientKind::Radial => Shape::Radial {
                circle: false,
                size: Extents::Keyword(RadialSize::FarthestCorner),
                center: (Axis::CENTER, Axis::CENTER),
            },
            GradientKind::Conic => Shape::Conic {
                from: Calc::number(0.0),
                center: (Axis::CENTER, Axis::CENTER),
            },
        });
        let accept: fn(&Amount) -> bool = if kind == GradientKind::Conic {
            |amount| amount.is_angle() || amount.kind == Kind::Length && amount.value == 0.0
        } else {
            Amount::is_length
        };
        let mut stops: Vec<(Option<Color>, Option<Calc>)> = Vec::new();
        input.parse_comma_separated(|input| {
            let hint = input.try_parse(|input| {
                let position = amount(input, accept)?;
                input.expect_exhausted()?;
                Ok::<_, ParseError<'i, ()>>(position)
            });
            if let Ok(position) = hint {
                if !matches!(stops.last(), Some((Some(_), _))) {
                    return Err(invalid(input));
                }
                stops.push((None, Some(position)));
                return Ok(());
            }
            let before = input.try_parse(|input| amount(input, accept)).ok();
            let color = ColorValue::parse(input)?;
            let position = before.or_else(|| input.try_parse(|input| amount(input, accept)).ok());
            stops.push((Some(color.clone()), position));
            if let Ok(end) = input.try_parse(|input| amount(input, accept)) {
                stops.push((Some(color), Some(end)));
            }
            Ok::<_, ParseError<'i, ()>>(())
        })?;
        if !matches!(stops.last(), Some((Some(_), _))) {
            return Err(invalid(input));
        }
        Ok(Self {
            shape,
            stops,
            repeating,
        })
    }

    fn compute(&self, context: &Context<'_>) -> Image {
        let conic = matches!(self.shape, Shape::Conic { .. });
        let color = |index: usize| {
            let color = self.stops.get(index)?.0.as_ref()?;
            Some(color.resolve(context.color))
        };
        let stops = self.stops.iter().enumerate().filter_map(|(index, (_, position))| {
            Some(ColorStop {
                color: color(index).or_else(|| color(index - 1)?.blend(&color(index + 1)?, 0.5))?,
                position: position.as_ref().map(|position| match position.evaluate(context) {
                    Some(amount) if conic => Length::Percent(amount.percent + amount.value / 3.6),
                    amount => amount.map_or(Length::ZERO, Amount::length),
                }),
            })
        });
        let stops = stops.collect();
        let repeating = self.repeating;
        let angle = match &self.shape {
            Shape::Linear(angle) => GradientAngle::Degrees(angle.value(context)),
            Shape::Corner { right, bottom } => GradientAngle::Corner {
                right: *right,
                bottom: *bottom,
            },
            Shape::Radial { circle, size, center } => {
                return Image::RadialGradient {
                    circle: *circle,
                    size: match size {
                        Extents::Keyword(size) => *size,
                        Extents::Explicit(x, y) => RadialSize::Explicit(x.length(context), y.length(context)),
                    },
                    center: PositionValue::compute(center, context),
                    stops,
                    repeating,
                };
            }
            Shape::Conic { from, center } => {
                return Image::ConicGradient {
                    from: from.value(context),
                    center: PositionValue::compute(center, context),
                    stops,
                    repeating,
                };
            }
        };
        Image::LinearGradient {
            angle,
            stops,
            repeating,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) enum SpecifiedImage {
    None,
    Url(Arc<str>),
    Gradient(Box<Gradient>),
}

pub(crate) struct ImageValue;

impl Value for ImageValue {
    type Specified = SpecifiedImage;
    type Computed = Image;

    fn parse<'i>(input: &mut Parser<'i, '_>) -> Result<'i, SpecifiedImage> {
        if keyword(input, &["none"]) {
            return Ok(SpecifiedImage::None);
        }
        if let Ok(url) = input.try_parse(|input| input.expect_url()) {
            return Ok(SpecifiedImage::Url(Arc::from(&*url)));
        }
        let name = input.expect_function()?.to_ascii_lowercase();
        let (name, legacy) = match name.strip_prefix("-webkit-") {
            Some(name) => (name, true),
            None => (name.as_str(), false),
        };
        if name == "image-set" {
            return input.parse_nested_block(|input| {
                let url = input.expect_url_or_string()?;
                while input.next().is_ok() {}
                Ok(SpecifiedImage::Url(Arc::from(&*url)))
            });
        }
        let (repeating, name) = match name.strip_prefix("repeating-") {
            Some(name) => (true, name),
            None => (false, name),
        };
        let kind = match name {
            "linear-gradient" => GradientKind::Linear,
            "radial-gradient" => GradientKind::Radial,
            "conic-gradient" if !legacy => GradientKind::Conic,
            _ => return Err(invalid(input)),
        };
        let gradient = input.parse_nested_block(|input| Gradient::parse(input, kind, repeating, legacy))?;
        Ok(SpecifiedImage::Gradient(Box::new(gradient)))
    }

    fn compute(value: &SpecifiedImage, context: &Context<'_>) -> Image {
        match value {
            SpecifiedImage::None => Image::None,
            SpecifiedImage::Url(url) => Image::Url(url::resolve(context.base_url, url)),
            SpecifiedImage::Gradient(gradient) => gradient.compute(context),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) enum SpecifiedBackgroundSize {
    Cover,
    Contain,
    Size(SpecifiedSize, SpecifiedSize),
}

pub(crate) struct BackgroundSizeValue;

impl Value for BackgroundSizeValue {
    type Specified = SpecifiedBackgroundSize;
    type Computed = BackgroundSize;

    fn parse<'i>(input: &mut Parser<'i, '_>) -> Result<'i, Self::Specified> {
        if keyword(input, &["cover"]) {
            return Ok(SpecifiedBackgroundSize::Cover);
        }
        if keyword(input, &["contain"]) {
            return Ok(SpecifiedBackgroundSize::Contain);
        }
        let width = Size::parse(input)?;
        let height = input
            .try_parse(Size::parse)
            .unwrap_or(SpecifiedSize::Keyword(Length::Auto));
        Ok(SpecifiedBackgroundSize::Size(width, height))
    }

    fn compute(value: &Self::Specified, context: &Context<'_>) -> BackgroundSize {
        match value {
            SpecifiedBackgroundSize::Cover => BackgroundSize::Cover,
            SpecifiedBackgroundSize::Contain => BackgroundSize::Contain,
            SpecifiedBackgroundSize::Size(width, height) => {
                BackgroundSize::Size(Size::compute(width, context), Size::compute(height, context))
            }
        }
    }
}

impl Value for BackgroundRepeat {
    type Specified = Self;
    type Computed = Self;

    fn parse<'i>(input: &mut Parser<'i, '_>) -> Result<'i, Self> {
        if keyword(input, &["repeat-x"]) {
            return Ok(Self {
                x: Repeat::Repeat,
                y: Repeat::NoRepeat,
            });
        }
        if keyword(input, &["repeat-y"]) {
            return Ok(Self {
                x: Repeat::NoRepeat,
                y: Repeat::Repeat,
            });
        }
        let single = |input: &mut Parser<'i, '_>| {
            let name = input.expect_ident_cloned()?;
            Ok(match_ignore_ascii_case! { &name,
                "repeat" => Repeat::Repeat,
                "no-repeat" => Repeat::NoRepeat,
                "space" => Repeat::Space,
                "round" => Repeat::Round,
                _ => return Err(invalid(input)),
            })
        };
        let x = single(input)?;
        let y = input.try_parse(single).unwrap_or(x);
        Ok(Self { x, y })
    }

    fn compute(value: &Self, _: &Context<'_>) -> Self {
        *value
    }
}

#[derive(Clone, Debug)]
pub(crate) struct SpecifiedShadow {
    lengths: Vec<Calc>,
    color: Color,
    inset: bool,
}

impl SpecifiedShadow {
    fn parse<'i>(input: &mut Parser<'i, '_>) -> Result<'i, Self> {
        let mut shadow = Self {
            lengths: Vec::new(),
            color: Color::Current,
            inset: false,
        };
        while !input.is_exhausted() {
            if keyword(input, &["inset"]) {
                shadow.inset = true;
            } else if let Ok(length) = input.try_parse(|input| amount(input, Amount::is_pixels)) {
                shadow.lengths.push(length);
            } else {
                shadow.color = ColorValue::parse(input)?;
            }
        }
        if !(2..=4).contains(&shadow.lengths.len()) {
            return Err(invalid(input));
        }
        Ok(shadow)
    }

    fn compute(&self, context: &Context<'_>) -> Shadow {
        let length = |index: usize| self.lengths.get(index).map_or(0.0, |length| length.value(context));
        Shadow {
            x: length(0),
            y: length(1),
            blur: length(2).max(0.0),
            spread: length(3),
            color: self.color.resolve(context.color),
            inset: self.inset,
        }
    }
}

pub(crate) struct Shadows;

impl Value for Shadows {
    type Specified = Vec<SpecifiedShadow>;
    type Computed = Vec<Shadow>;

    fn parse<'i>(input: &mut Parser<'i, '_>) -> Result<'i, Self::Specified> {
        if keyword(input, &["none"]) {
            return Ok(Vec::new());
        }
        input.parse_comma_separated(SpecifiedShadow::parse)
    }

    fn compute(value: &Self::Specified, context: &Context<'_>) -> Vec<Shadow> {
        value.iter().map(|shadow| shadow.compute(context)).collect()
    }
}

pub(crate) struct FontFamily;

impl Value for FontFamily {
    type Specified = Arc<[Arc<str>]>;
    type Computed = Arc<[Arc<str>]>;

    fn parse<'i>(input: &mut Parser<'i, '_>) -> Result<'i, Self::Specified> {
        let families = input.parse_comma_separated(|input| {
            if let Ok(name) = input.try_parse(|input| input.expect_string_cloned()) {
                return Ok(Arc::from(&*name));
            }
            let mut name = input.expect_ident()?.to_string();
            while let Ok(word) = input.try_parse(|input| input.expect_ident_cloned()) {
                name.push(' ');
                name.push_str(&word);
            }
            Ok::<Arc<str>, ParseError<'i, ()>>(Arc::from(name))
        })?;
        Ok(families.into())
    }

    fn compute(value: &Self::Specified, _: &Context<'_>) -> Self::Computed {
        value.clone()
    }
}

pub(crate) struct FontSize;

impl Value for FontSize {
    type Specified = Calc;
    type Computed = f32;

    fn parse<'i>(input: &mut Parser<'i, '_>) -> Result<'i, Calc> {
        let Ok(name) = input.try_parse(|input| input.expect_ident_cloned()) else {
            return amount(input, Amount::is_length);
        };
        let pixels = match_ignore_ascii_case! { &name,
            "xx-small" => 9.0,
            "x-small" => 10.0,
            "small" => 13.0,
            "medium" => 16.0,
            "large" => 18.0,
            "x-large" => 24.0,
            "xx-large" => 32.0,
            "xxx-large" => 48.0,
            "smaller" => return Ok(Calc::Dimension(1.0 / 1.2, Unit::Em)),
            "larger" => return Ok(Calc::Dimension(1.2, Unit::Em)),
            _ => return Err(invalid(input)),
        };
        Ok(Calc::Dimension(pixels, Unit::Px))
    }

    fn compute(value: &Calc, context: &Context<'_>) -> f32 {
        let size = value.length(context).resolve(context.font_size);
        size.unwrap_or(context.font_size).max(0.0)
    }
}

#[derive(Clone, Debug)]
pub(crate) enum SpecifiedWeight {
    Number(Calc),
    Bolder,
    Lighter,
}

pub(crate) struct FontWeight;

impl Value for FontWeight {
    type Specified = SpecifiedWeight;
    type Computed = f32;

    fn parse<'i>(input: &mut Parser<'i, '_>) -> Result<'i, SpecifiedWeight> {
        let Ok(name) = input.try_parse(|input| input.expect_ident_cloned()) else {
            return Number::parse(input).map(SpecifiedWeight::Number);
        };
        Ok(match_ignore_ascii_case! { &name,
            "normal" => SpecifiedWeight::Number(Calc::number(400.0)),
            "bold" => SpecifiedWeight::Number(Calc::number(700.0)),
            "bolder" => SpecifiedWeight::Bolder,
            "lighter" => SpecifiedWeight::Lighter,
            _ => return Err(invalid(input)),
        })
    }

    fn compute(value: &SpecifiedWeight, context: &Context<'_>) -> f32 {
        match value {
            SpecifiedWeight::Number(weight) => weight.value(context).clamp(1.0, 1000.0),
            SpecifiedWeight::Bolder => match context.parent_weight {
                ..350.0 => 400.0,
                350.0..550.0 => 700.0,
                weight => weight.max(900.0),
            },
            SpecifiedWeight::Lighter => match context.parent_weight {
                ..100.0 => context.parent_weight,
                100.0..550.0 => 100.0,
                550.0..750.0 => 400.0,
                _ => 700.0,
            },
        }
    }
}

pub(crate) struct LineHeightValue;

impl Value for LineHeightValue {
    type Specified = Option<Calc>;
    type Computed = LineHeight;

    fn parse<'i>(input: &mut Parser<'i, '_>) -> Result<'i, Option<Calc>> {
        if keyword(input, &["normal"]) {
            return Ok(None);
        }
        amount(input, |amount| matches!(amount.kind, Kind::Number | Kind::Length)).map(Some)
    }

    fn compute(value: &Option<Calc>, context: &Context<'_>) -> LineHeight {
        match value.as_ref().and_then(|value| value.evaluate(context)) {
            None => LineHeight::Normal,
            Some(amount) if amount.is_number() => LineHeight::Number(amount.value),
            Some(amount) => LineHeight::Px(amount.value + amount.percent * context.font_size / 100.0),
        }
    }
}

impl Value for TextDecoration {
    type Specified = Self;
    type Computed = Self;

    fn parse<'i>(input: &mut Parser<'i, '_>) -> Result<'i, Self> {
        let mut lines = Self::default();
        if keyword(input, &["none"]) {
            return Ok(lines);
        }
        loop {
            if keyword(input, &["underline"]) {
                lines.underline = true;
            } else if keyword(input, &["overline"]) {
                lines.overline = true;
            } else if keyword(input, &["line-through"]) {
                lines.line_through = true;
            } else {
                break;
            }
        }
        if lines == Self::default() {
            return Err(invalid(input));
        }
        Ok(lines)
    }

    fn compute(value: &Self, _: &Context<'_>) -> Self {
        *value
    }
}

#[derive(Clone, Debug)]
pub(crate) enum TransformStep {
    Translate(Calc, Calc),
    Scale(Calc, Calc),
    Rotate(Calc),
    Skew(Calc, Calc),
    Matrix(Vec<Calc>),
}

pub(crate) struct TransformValue;

impl Value for TransformValue {
    type Specified = Vec<TransformStep>;
    type Computed = Vec<TransformFunction>;

    fn parse<'i>(input: &mut Parser<'i, '_>) -> Result<'i, Self::Specified> {
        let mut steps = Vec::new();
        if keyword(input, &["none"]) {
            return Ok(steps);
        }
        let zero = || Calc::number(0.0);
        let one = || Calc::number(1.0);
        while !input.is_exhausted() {
            let name = input.expect_function()?.clone();
            let length = |input: &mut Parser<'i, '_>| amount(input, Amount::is_length);
            let factor = |input: &mut Parser<'i, '_>| amount(input, Amount::is_ratio);
            let step = input.parse_nested_block(|input| {
                let rest = |input: &mut Parser<'i, '_>| {
                    while input.next().is_ok() {}
                };
                let angle = |input: &mut Parser<'i, '_>| amount(input, Amount::is_angle);
                let second = |input: &mut Parser<'i, '_>, accept: fn(&Amount) -> bool| {
                    if input.try_parse(|input| input.expect_comma()).is_err() {
                        return Ok(None);
                    }
                    amount(input, accept).map(Some)
                };
                Ok(Some(match_ignore_ascii_case! { &name,
                    "translate" | "translate3d" => {
                        let x = length(input)?;
                        let y = second(input, Amount::is_length)?.unwrap_or_else(zero);
                        rest(input);
                        TransformStep::Translate(x, y)
                    },
                    "translatex" => TransformStep::Translate(length(input)?, zero()),
                    "translatey" => TransformStep::Translate(zero(), length(input)?),
                    "scale" | "scale3d" => {
                        let x = factor(input)?;
                        let y = second(input, Amount::is_ratio)?.unwrap_or_else(|| x.clone());
                        rest(input);
                        TransformStep::Scale(x, y)
                    },
                    "scalex" => TransformStep::Scale(factor(input)?, one()),
                    "scaley" => TransformStep::Scale(one(), factor(input)?),
                    "rotate" | "rotatez" => TransformStep::Rotate(angle(input)?),
                    "skew" => {
                        let x = angle(input)?;
                        TransformStep::Skew(x, second(input, Amount::is_angle)?.unwrap_or_else(zero))
                    },
                    "skewx" => TransformStep::Skew(angle(input)?, zero()),
                    "skewy" => TransformStep::Skew(zero(), angle(input)?),
                    "matrix" => {
                        let values = input.parse_comma_separated(Number::parse)?;
                        if values.len() != 6 {
                            return Err(invalid(input));
                        }
                        TransformStep::Matrix(values)
                    },
                    "translatez" | "scalez" => {
                        rest(input);
                        return Ok(None);
                    },
                    _ => return Err(invalid(input)),
                }))
            })?;
            steps.extend(step);
        }
        Ok(steps)
    }

    fn compute(value: &Self::Specified, context: &Context<'_>) -> Self::Computed {
        let steps = value.iter().map(|step| match step {
            TransformStep::Translate(x, y) => TransformFunction::Translate(x.length(context), y.length(context)),
            TransformStep::Scale(x, y) => TransformFunction::Scale(x.ratio(context), y.ratio(context)),
            TransformStep::Rotate(angle) => TransformFunction::Rotate(angle.value(context)),
            TransformStep::Skew(x, y) => TransformFunction::Skew(x.value(context), y.value(context)),
            TransformStep::Matrix(values) => {
                TransformFunction::Matrix(std::array::from_fn(|index| values[index].value(context)))
            }
        });
        steps.collect()
    }
}

pub(crate) struct Translate;

impl Value for Translate {
    type Specified = (Calc, Calc);
    type Computed = Point;

    fn parse<'i>(input: &mut Parser<'i, '_>) -> Result<'i, Self::Specified> {
        if keyword(input, &["none"]) {
            return Ok((Calc::number(0.0), Calc::number(0.0)));
        }
        let x = amount(input, Amount::is_length)?;
        let y = input
            .try_parse(|input| amount(input, Amount::is_length))
            .unwrap_or(Calc::number(0.0));
        let _ = input.try_parse(Pixels::parse);
        Ok((x, y))
    }

    fn compute((x, y): &Self::Specified, context: &Context<'_>) -> Point {
        Point {
            x: x.length(context),
            y: y.length(context),
        }
    }
}

pub(crate) struct Scale;

impl Value for Scale {
    type Specified = (Calc, Calc);
    type Computed = (f32, f32);

    fn parse<'i>(input: &mut Parser<'i, '_>) -> Result<'i, Self::Specified> {
        if keyword(input, &["none"]) {
            return Ok((Calc::number(1.0), Calc::number(1.0)));
        }
        let x = amount(input, Amount::is_ratio)?;
        let y = input
            .try_parse(|input| amount(input, Amount::is_ratio))
            .unwrap_or_else(|_| x.clone());
        let _ = input.try_parse(Opacity::parse);
        Ok((x, y))
    }

    fn compute((x, y): &Self::Specified, context: &Context<'_>) -> (f32, f32) {
        (x.ratio(context), y.ratio(context))
    }
}

pub(crate) struct TransitionProperty;

impl Value for TransitionProperty {
    type Specified = Arc<str>;
    type Computed = Arc<str>;

    fn parse<'i>(input: &mut Parser<'i, '_>) -> Result<'i, Arc<str>> {
        let name = input.expect_ident()?.to_ascii_lowercase();
        Ok(Arc::from(name.strip_prefix("-webkit-").unwrap_or(&name)))
    }

    fn compute(value: &Arc<str>, _: &Context<'_>) -> Arc<str> {
        value.clone()
    }
}

impl Value for Timing {
    type Specified = Self;
    type Computed = Self;

    fn parse<'i>(input: &mut Parser<'i, '_>) -> Result<'i, Self> {
        if let Ok(name) = input.try_parse(|input| input.expect_ident_cloned()) {
            return Ok(match_ignore_ascii_case! { &name,
                "linear" => Self::Linear,
                "ease" => Self::EASE,
                "ease-in" => Self::CubicBezier(0.42, 0.0, 1.0, 1.0),
                "ease-out" => Self::CubicBezier(0.0, 0.0, 0.58, 1.0),
                "ease-in-out" => Self::CubicBezier(0.42, 0.0, 0.58, 1.0),
                "step-start" => Self::Steps { count: 1, start: true },
                "step-end" => Self::Steps { count: 1, start: false },
                _ => return Err(invalid(input)),
            });
        }
        let name = input.expect_function()?.clone();
        input.parse_nested_block(|input| {
            match_ignore_ascii_case! { &name,
                "cubic-bezier" => {
                    let points = input.parse_comma_separated(Number::parse)?;
                    let [a, b, c, d] = &points[..] else {
                        return Err(invalid(input));
                    };
                    let [a, b, c, d] = [a, b, c, d].map(|point| point.value(&Context::PROBE));
                    Ok(Self::CubicBezier(a.clamp(0.0, 1.0), b, c.clamp(0.0, 1.0), d))
                },
                "steps" => {
                    let count = input.expect_integer()?.max(1) as u32;
                    let start = input.try_parse(|input| input.expect_comma()).is_ok() && {
                        let start = keyword(input, &["start", "jump-start"]);
                        if !start && !keyword(input, &["end", "jump-end"]) {
                            return Err(invalid(input));
                        }
                        start
                    };
                    Ok(Self::Steps { count, start })
                },
                _ => Err(invalid(input)),
            }
        })
    }

    fn compute(value: &Self, _: &Context<'_>) -> Self {
        *value
    }
}

#[derive(Clone, Debug)]
pub(crate) enum ContentPart {
    Text(Arc<str>),
    Attribute(Atom),
    Url(Arc<str>),
}

#[derive(Clone, Debug)]
pub(crate) enum SpecifiedContent {
    Normal,
    None,
    Parts(Vec<ContentPart>),
}

pub(crate) struct ContentValue;

impl Value for ContentValue {
    type Specified = SpecifiedContent;
    type Computed = Content;

    fn parse<'i>(input: &mut Parser<'i, '_>) -> Result<'i, SpecifiedContent> {
        if keyword(input, &["normal"]) {
            return Ok(SpecifiedContent::Normal);
        }
        if keyword(input, &["none"]) {
            return Ok(SpecifiedContent::None);
        }
        let mut parts = Vec::new();
        while !input.is_exhausted() {
            match input.next()?.clone() {
                Token::QuotedString(text) => parts.push(ContentPart::Text(Arc::from(&*text))),
                Token::UnquotedUrl(url) => parts.push(ContentPart::Url(Arc::from(&*url))),
                Token::Delim('/') if !parts.is_empty() => while input.next().is_ok() {},
                Token::Ident(name) => match_ignore_ascii_case! { &name,
                    "open-quote" => parts.push(ContentPart::Text(Arc::from("\u{201c}"))),
                    "close-quote" => parts.push(ContentPart::Text(Arc::from("\u{201d}"))),
                    "no-open-quote" | "no-close-quote" => {},
                    _ => return Err(invalid(input)),
                },
                Token::Function(name) => parts.push(input.parse_nested_block(|input| {
                    let part = match_ignore_ascii_case! { &name,
                        "url" => ContentPart::Url(Arc::from(&**input.expect_string()?)),
                        "attr" => ContentPart::Attribute(attribute_atom(input.expect_ident()?)),
                        "counter" | "counters" => ContentPart::Text(Arc::from("")),
                        _ => return Err(invalid(input)),
                    };
                    while input.next().is_ok() {}
                    Ok(part)
                })?),
                _ => return Err(invalid(input)),
            }
        }
        if parts.is_empty() {
            return Err(invalid(input));
        }
        Ok(SpecifiedContent::Parts(parts))
    }

    fn compute(value: &SpecifiedContent, context: &Context<'_>) -> Content {
        let parts = match value {
            SpecifiedContent::Normal => return Content::Normal,
            SpecifiedContent::None => return Content::None,
            SpecifiedContent::Parts(parts) => parts,
        };
        let mut text = String::new();
        for part in parts {
            match part {
                ContentPart::Text(part) => text.push_str(part),
                ContentPart::Attribute(name) => {
                    text.push_str(
                        context
                            .element
                            .and_then(|element| element.attribute(*name))
                            .unwrap_or_default(),
                    );
                }
                ContentPart::Url(url) => return Content::Image(url::resolve(context.base_url, url)),
            }
        }
        Content::Text(text.into())
    }
}

type BuildFilter = fn(f32) -> FilterFunction;

#[derive(Clone, Debug)]
pub(crate) enum FilterStep {
    Amount(BuildFilter, Calc),
    Shadow(SpecifiedShadow),
}

pub(crate) struct FilterValue;

impl Value for FilterValue {
    type Specified = Vec<FilterStep>;
    type Computed = Vec<FilterFunction>;

    fn parse<'i>(input: &mut Parser<'i, '_>) -> Result<'i, Self::Specified> {
        let mut steps = Vec::new();
        if keyword(input, &["none"]) {
            return Ok(steps);
        }
        while !input.is_exhausted() {
            let name = input.expect_function()?.clone();
            steps.push(input.parse_nested_block(|input| {
                let (build, accept, default): (BuildFilter, fn(&Amount) -> bool, f32) = match_ignore_ascii_case! { &name,
                    "blur" => (FilterFunction::Blur, Amount::is_pixels, 0.0),
                    "hue-rotate" => (FilterFunction::HueRotate, Amount::is_angle, 0.0),
                    "brightness" => (FilterFunction::Brightness, Amount::is_ratio, 1.0),
                    "saturate" => (FilterFunction::Saturate, Amount::is_ratio, 1.0),
                    "contrast" => (FilterFunction::Contrast, Amount::is_ratio, 1.0),
                    "grayscale" => (FilterFunction::Grayscale, Amount::is_ratio, 1.0),
                    "sepia" => (FilterFunction::Sepia, Amount::is_ratio, 1.0),
                    "invert" => (FilterFunction::Invert, Amount::is_ratio, 1.0),
                    "opacity" => (FilterFunction::Opacity, Amount::is_ratio, 1.0),
                    "drop-shadow" => {
                        let shadow = SpecifiedShadow::parse(input)?;
                        if shadow.inset || shadow.lengths.len() > 3 {
                            return Err(invalid(input));
                        }
                        return Ok(FilterStep::Shadow(shadow));
                    },
                    _ => return Err(invalid(input)),
                };
                if input.is_exhausted() {
                    return Ok(FilterStep::Amount(build, Calc::number(default)));
                }
                Ok(FilterStep::Amount(build, amount(input, accept)?))
            })?);
        }
        if steps.is_empty() {
            return Err(invalid(input));
        }
        Ok(steps)
    }

    fn compute(value: &Self::Specified, context: &Context<'_>) -> Self::Computed {
        let steps = value.iter().map(|step| match step {
            FilterStep::Amount(build, amount) => build(amount.ratio(context)).clamped(),
            FilterStep::Shadow(shadow) => FilterFunction::DropShadow(shadow.compute(context)),
        });
        steps.collect()
    }
}

#[derive(Clone, Debug)]
pub(crate) enum SpecifiedRadius {
    Keyword(ShapeRadius),
    Length(Calc),
}

impl SpecifiedRadius {
    fn parse<'i>(input: &mut Parser<'i, '_>) -> Result<'i, Self> {
        if keyword(input, &["closest-side"]) {
            return Ok(Self::Keyword(ShapeRadius::ClosestSide));
        }
        if keyword(input, &["farthest-side"]) {
            return Ok(Self::Keyword(ShapeRadius::FarthestSide));
        }
        amount(input, Amount::is_length).map(Self::Length)
    }

    fn compute(&self, context: &Context<'_>) -> ShapeRadius {
        match self {
            Self::Keyword(radius) => *radius,
            Self::Length(radius) => ShapeRadius::Length(radius.length(context)),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) enum SpecifiedClip {
    None,
    Inset(Vec<Calc>, Vec<Calc>),
    Round(Vec<SpecifiedRadius>, Box<(Axis, Axis)>),
    Polygon(bool, Vec<(Calc, Calc)>),
}

pub(crate) struct ClipPathValue;

impl Value for ClipPathValue {
    type Specified = SpecifiedClip;
    type Computed = ClipPath;

    fn parse<'i>(input: &mut Parser<'i, '_>) -> Result<'i, SpecifiedClip> {
        if keyword(input, &["none"]) {
            return Ok(SpecifiedClip::None);
        }
        let name = input.expect_function()?.clone();
        input.parse_nested_block(|input| {
            let lengths = |input: &mut Parser<'i, '_>| {
                let mut lengths = Vec::new();
                while let Ok(length) = input.try_parse(|input| amount(input, Amount::is_length)) {
                    lengths.push(length);
                }
                if !(1..=4).contains(&lengths.len()) {
                    return Err(invalid(input));
                }
                Ok(lengths)
            };
            Ok(match_ignore_ascii_case! { &name,
                "inset" => {
                    let sides = lengths(input)?;
                    let mut radii = Vec::new();
                    if keyword(input, &["round"]) {
                        radii = lengths(input)?;
                        if input.try_parse(|input| input.expect_delim('/')).is_ok() {
                            lengths(input)?;
                        }
                    }
                    SpecifiedClip::Inset(sides, radii)
                },
                "circle" | "ellipse" => {
                    let count = if name.eq_ignore_ascii_case("circle") { 1 } else { 2 };
                    let mut radii = vec![SpecifiedRadius::Keyword(ShapeRadius::ClosestSide); count];
                    if let Ok(first) = input.try_parse(SpecifiedRadius::parse) {
                        radii[0] = first;
                        for radius in &mut radii[1..] {
                            *radius = SpecifiedRadius::parse(input)?;
                        }
                    }
                    let center = if keyword(input, &["at"]) {
                        Axis::pair(input)?
                    } else {
                        (Axis::CENTER, Axis::CENTER)
                    };
                    SpecifiedClip::Round(radii, Box::new(center))
                },
                "polygon" => {
                    let even_odd = keyword(input, &["evenodd"]);
                    if even_odd || keyword(input, &["nonzero"]) {
                        input.expect_comma()?;
                    }
                    let points = input.parse_comma_separated(|input| {
                        Ok::<_, ParseError<'i, ()>>((
                            amount(input, Amount::is_length)?,
                            amount(input, Amount::is_length)?,
                        ))
                    })?;
                    SpecifiedClip::Polygon(even_odd, points)
                },
                _ => return Err(invalid(input)),
            })
        })
    }

    fn compute(value: &SpecifiedClip, context: &Context<'_>) -> ClipPath {
        let four = |values: &[Calc]| {
            let last = values.len().saturating_sub(1);
            let sources = match last {
                0 => [0, 0, 0, 0],
                1 => [0, 1, 0, 1],
                2 => [0, 1, 2, 1],
                _ => [0, 1, 2, 3],
            };
            sources.map(|index: usize| values.get(index).map_or(Length::ZERO, |value| value.length(context)))
        };
        match value {
            SpecifiedClip::None => ClipPath::None,
            SpecifiedClip::Inset(sides, radii) => {
                let [top, right, bottom, left] = four(sides);
                let [top_left, top_right, bottom_right, bottom_left] = four(radii);
                ClipPath::Inset {
                    sides: Sides {
                        top,
                        right,
                        bottom,
                        left,
                    },
                    radius: Corners {
                        top_left,
                        top_right,
                        bottom_right,
                        bottom_left,
                    },
                }
            }
            SpecifiedClip::Round(radii, center) => {
                let center = PositionValue::compute(center, context);
                match &radii[..] {
                    [x, y] => ClipPath::Ellipse {
                        x: x.compute(context),
                        y: y.compute(context),
                        center,
                    },
                    radii => ClipPath::Circle {
                        radius: radii[0].compute(context),
                        center,
                    },
                }
            }
            SpecifiedClip::Polygon(even_odd, points) => ClipPath::Polygon {
                even_odd: *even_odd,
                points: points
                    .iter()
                    .map(|(x, y)| Point {
                        x: x.length(context),
                        y: y.length(context),
                    })
                    .collect(),
            },
        }
    }
}

pub(crate) struct AnimationName;

impl Value for AnimationName {
    type Specified = Arc<str>;
    type Computed = Arc<str>;

    fn parse<'i>(input: &mut Parser<'i, '_>) -> Result<'i, Arc<str>> {
        if keyword(input, &["none"]) {
            return Ok("none".into());
        }
        Ok(Arc::from(&**input.expect_ident_or_string()?))
    }

    fn compute(value: &Arc<str>, _: &Context<'_>) -> Arc<str> {
        value.clone()
    }
}

pub(crate) struct Iterations;

impl Value for Iterations {
    type Specified = Option<Calc>;
    type Computed = f32;

    fn parse<'i>(input: &mut Parser<'i, '_>) -> Result<'i, Option<Calc>> {
        if keyword(input, &["infinite"]) {
            return Ok(None);
        }
        Number::parse(input).map(Some)
    }

    fn compute(value: &Option<Calc>, context: &Context<'_>) -> f32 {
        value
            .as_ref()
            .map_or(f32::INFINITY, |count| count.value(context).max(0.0))
    }
}
