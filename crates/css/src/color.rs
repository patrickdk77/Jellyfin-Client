use cssparser::{Parser, ParserInput, Token};

use crate::value::{Calc, Context, Kind, Result, Value, invalid};

const MAX_DEPTH: usize = 8;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Rgba {
    pub const TRANSPARENT: Self = Self::new(0.0, 0.0, 0.0, 0.0);
    pub const BLACK: Self = Self::new(0.0, 0.0, 0.0, 1.0);

    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    pub fn parse(text: &str) -> Option<Self> {
        let mut input = ParserInput::new(text);
        let color = Parser::new(&mut input).parse_entirely(ColorValue::parse).ok()?;
        Some(color.resolve(Self::BLACK))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Space {
    Srgb,
    Linear,
    Hsl,
    Hwb,
    Lab,
    Lch,
    Oklab,
    Oklch,
}

impl Space {
    fn from_name(name: &str) -> Option<Self> {
        Some(match name.to_ascii_lowercase().as_str() {
            "srgb" => Self::Srgb,
            "srgb-linear" => Self::Linear,
            "hsl" => Self::Hsl,
            "hwb" => Self::Hwb,
            "lab" => Self::Lab,
            "lch" => Self::Lch,
            "oklab" => Self::Oklab,
            "oklch" => Self::Oklch,
            _ => return None,
        })
    }

    fn encode(self, rgb: [f32; 3]) -> [f32; 3] {
        match self {
            Self::Srgb => rgb,
            Self::Linear => rgb.map(to_linear),
            Self::Hsl => {
                let [r, g, b] = rgb;
                let (max, min) = (r.max(g).max(b), r.min(g).min(b));
                let (delta, light) = (max - min, (max + min) / 2.0);
                if delta < 1e-6 {
                    return [0.0, 0.0, light * 100.0];
                }
                let hue = if max == r {
                    ((g - b) / delta).rem_euclid(6.0)
                } else if max == g {
                    (b - r) / delta + 2.0
                } else {
                    (r - g) / delta + 4.0
                };
                let saturation = delta / (1.0 - (2.0 * light - 1.0).abs()).max(1e-6);
                [hue * 60.0, saturation * 100.0, light * 100.0]
            }
            Self::Hwb => {
                let [r, g, b] = rgb;
                let hue = Self::Hsl.encode(rgb)[0];
                [hue, r.min(g).min(b) * 100.0, (1.0 - r.max(g).max(b)) * 100.0]
            }
            Self::Lab => {
                let [x, y, z] = multiply(
                    [
                        [0.436_074_7, 0.385_064_9, 0.143_080_4],
                        [0.222_504_5, 0.716_878_6, 0.060_616_9],
                        [0.013_932_2, 0.097_104_5, 0.714_173_3],
                    ],
                    rgb.map(to_linear),
                );
                let [x, y, z] = [x / 0.96422, y, z / 0.82521].map(|v| {
                    if v > 216.0 / 24389.0 {
                        v.cbrt()
                    } else {
                        (24389.0 / 27.0 * v + 16.0) / 116.0
                    }
                });
                [116.0 * y - 16.0, 500.0 * (x - y), 200.0 * (y - z)]
            }
            Self::Oklab => {
                let lms = multiply(
                    [
                        [0.412_221_46, 0.536_332_55, 0.051_445_995],
                        [0.211_903_5, 0.680_699_5, 0.107_396_96],
                        [0.088_302_46, 0.281_718_85, 0.629_978_7],
                    ],
                    rgb.map(to_linear),
                );
                multiply(
                    [
                        [0.210_454_26, 0.793_617_8, -0.004_072_047],
                        [1.977_998_5, -2.428_592_2, 0.450_593_7],
                        [0.025_904_037, 0.782_771_77, -0.808_675_77],
                    ],
                    lms.map(f32::cbrt),
                )
            }
            Self::Lch => polar(Self::Lab.encode(rgb)),
            Self::Oklch => polar(Self::Oklab.encode(rgb)),
        }
    }

    fn decode(self, [a, b, c]: [f32; 3]) -> [f32; 3] {
        match self {
            Self::Srgb => [a, b, c],
            Self::Linear => [a, b, c].map(from_linear),
            Self::Hsl => {
                let (s, l) = ((b / 100.0).clamp(0.0, 1.0), (c / 100.0).clamp(0.0, 1.0));
                [0.0, 8.0, 4.0].map(|n| {
                    let k = (n + a / 30.0).rem_euclid(12.0);
                    l - s * l.min(1.0 - l) * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
                })
            }
            Self::Hwb => {
                let (white, black) = (b / 100.0, c / 100.0);
                if white + black >= 1.0 {
                    return [white / (white + black); 3];
                }
                let pure = Self::Hsl.decode([a, 100.0, 50.0]);
                pure.map(|v| v * (1.0 - white - black) + white)
            }
            Self::Lab => {
                let y = (a + 16.0) / 116.0;
                let [x, y, z] = [b / 500.0 + y, y, y - c / 200.0].map(|v| {
                    if v.powi(3) > 216.0 / 24389.0 {
                        v.powi(3)
                    } else {
                        (116.0 * v - 16.0) * 27.0 / 24389.0
                    }
                });
                multiply(
                    [
                        [3.133_856, -1.616_866_7, -0.490_614_6],
                        [-0.978_768_4, 1.916_141_5, 0.033_454],
                        [0.071_945_3, -0.228_991_4, 1.405_242_7],
                    ],
                    [x * 0.96422, y, z * 0.82521],
                )
                .map(from_linear)
            }
            Self::Oklab => multiply(
                [
                    [4.076_741_7, -3.307_711_6, 0.230_969_94],
                    [-1.268_438, 2.609_757_4, -0.341_319_38],
                    [-0.004_196_086_3, -0.703_418_6, 1.707_614_7],
                ],
                [
                    (a + 0.396_337_78 * b + 0.215_803_76 * c).powi(3),
                    (a - 0.105_561_346 * b - 0.063_854_17 * c).powi(3),
                    (a - 0.089_484_18 * b - 1.291_485_5 * c).powi(3),
                ],
            )
            .map(from_linear),
            Self::Lch => Self::Lab.decode(cartesian([a, b, c])),
            Self::Oklch => Self::Oklab.decode(cartesian([a, b, c])),
        }
    }
}

fn to_linear(v: f32) -> f32 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn from_linear(v: f32) -> f32 {
    if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

fn multiply(matrix: [[f32; 3]; 3], [a, b, c]: [f32; 3]) -> [f32; 3] {
    matrix.map(|row| row[0] * a + row[1] * b + row[2] * c)
}

fn polar([l, a, b]: [f32; 3]) -> [f32; 3] {
    [l, a.hypot(b), b.atan2(a).to_degrees().rem_euclid(360.0)]
}

fn cartesian([l, c, h]: [f32; 3]) -> [f32; 3] {
    let (sin, cos) = h.to_radians().sin_cos();
    [l, c * cos, c * sin]
}

#[derive(Clone, Debug)]
pub(crate) struct Mix {
    space: Space,
    colors: [Color; 2],
    weights: [f32; 2],
}

#[derive(Clone, Debug)]
pub(crate) enum Color {
    Fixed(Rgba),
    Current,
    Mix(Box<Mix>),
}

impl Color {
    pub fn resolve(&self, current: Rgba) -> Rgba {
        let mix = match self {
            Self::Fixed(color) => return *color,
            Self::Current => return current,
            Self::Mix(mix) => mix,
        };
        let [left, right] = mix.weights;
        let [a, b] = [0, 1].map(|i| mix.colors[i].resolve(current));
        let sum = left + right;
        let total = a.a * left + b.a * right;
        if total <= 0.0 {
            return Rgba::TRANSPARENT;
        }
        let t = b.a * right / total;
        let [mut x, mut y] = [a, b].map(|color| mix.space.encode([color.r, color.g, color.b]));
        let hue = match mix.space {
            Space::Hsl | Space::Hwb => Some(0),
            Space::Lch | Space::Oklch => Some(2),
            _ => None,
        };
        if let Some(hue) = hue {
            let grey = |v: &[f32; 3]| match mix.space {
                Space::Hsl => v[1] < 0.01,
                Space::Hwb => v[1] + v[2] > 99.99,
                Space::Lch => v[1] < 0.02,
                _ => v[1] < 0.0002,
            };
            if grey(&x) || a.a == 0.0 {
                x[hue] = y[hue];
            }
            if grey(&y) || b.a == 0.0 {
                y[hue] = x[hue];
            }
            let mut delta = y[hue] - x[hue];
            if delta.abs() > 180.0 {
                delta -= 360.0 * delta.signum();
            }
            let angle = x[hue] + delta * right / sum;
            (x[hue], y[hue]) = (angle, angle);
        }
        let mixed = std::array::from_fn(|i| x[i] + (y[i] - x[i]) * t);
        let [r, g, b] = mix.space.decode(mixed).map(|v| v.clamp(0.0, 1.0));
        Rgba::new(r, g, b, (total / sum.max(1.0)).min(1.0))
    }
}

fn color<'i>(input: &mut Parser<'i, '_>, depth: usize) -> Result<'i, Color> {
    if depth > MAX_DEPTH {
        return Err(invalid(input));
    }
    match input.next()?.clone() {
        Token::Hash(hex) | Token::IDHash(hex) => {
            let digits: Option<Vec<f32>> = hex.chars().map(|c| c.to_digit(16).map(|v| v as f32)).collect();
            let digits = digits.ok_or_else(|| invalid(input))?;
            let channels: Vec<f32> = match digits.len() {
                3 | 4 => digits.iter().map(|digit| digit / 15.0).collect(),
                6 | 8 => digits
                    .chunks(2)
                    .map(|pair| (pair[0] * 16.0 + pair[1]) / 255.0)
                    .collect(),
                _ => return Err(invalid(input)),
            };
            let alpha = channels.get(3).copied().unwrap_or(1.0);
            Ok(Color::Fixed(Rgba::new(channels[0], channels[1], channels[2], alpha)))
        }
        Token::Ident(name) if name.eq_ignore_ascii_case("transparent") => Ok(Color::Fixed(Rgba::TRANSPARENT)),
        Token::Ident(name) if name.eq_ignore_ascii_case("currentcolor") => Ok(Color::Current),
        Token::Ident(name) => {
            let (r, g, b) =
                cssparser::color::parse_named_color(&name.to_ascii_lowercase()).map_err(|()| invalid(input))?;
            let [r, g, b] = [r, g, b].map(|v| f32::from(v) / 255.0);
            Ok(Color::Fixed(Rgba::new(r, g, b, 1.0)))
        }
        Token::Function(name) => {
            let name = name.to_ascii_lowercase();
            input.parse_nested_block(|input| {
                if name == "color-mix" {
                    input.expect_ident_matching("in")?;
                    let space = input.expect_ident_cloned()?;
                    let space = Space::from_name(&space).ok_or_else(|| invalid(input))?;
                    if input.try_parse(|input| input.expect_ident_matching("shorter")).is_ok() {
                        input.expect_ident_matching("hue")?;
                    }
                    let mut operand = || {
                        input.expect_comma()?;
                        let before = input.try_parse(|input| input.expect_percentage()).ok();
                        let color = color(input, depth + 1)?;
                        let weight = before.or_else(|| input.try_parse(|input| input.expect_percentage()).ok());
                        if weight.is_some_and(|weight| !(0.0..=1.0).contains(&weight)) {
                            return Err(invalid(input));
                        }
                        Ok((color, weight))
                    };
                    let (a, left) = operand()?;
                    let (b, right) = operand()?;
                    let left_weight = left.unwrap_or(1.0 - right.unwrap_or(0.5));
                    let right_weight = right.unwrap_or(1.0 - left_weight);
                    if left_weight + right_weight <= 0.0 {
                        return Err(invalid(input));
                    }
                    return Ok(Color::Mix(Box::new(Mix {
                        space,
                        colors: [a, b],
                        weights: [left_weight, right_weight],
                    })));
                }
                let (mut space, scale, names) = match &*name {
                    "rgb" | "rgba" => (Space::Srgb, [255.0; 3], ["r", "g", "b"]),
                    "hsl" | "hsla" => (Space::Hsl, [360.0, 100.0, 100.0], ["h", "s", "l"]),
                    "hwb" => (Space::Hwb, [360.0, 100.0, 100.0], ["h", "w", "b"]),
                    "lab" => (Space::Lab, [100.0, 125.0, 125.0], ["l", "a", "b"]),
                    "lch" => (Space::Lch, [100.0, 150.0, 360.0], ["l", "c", "h"]),
                    "oklab" => (Space::Oklab, [1.0, 0.4, 0.4], ["l", "a", "b"]),
                    "oklch" => (Space::Oklch, [1.0, 0.4, 360.0], ["l", "c", "h"]),
                    "color" => (Space::Srgb, [1.0; 3], ["r", "g", "b"]),
                    _ => return Err(invalid(input)),
                };
                let mut origin = None;
                if input.try_parse(|input| input.expect_ident_matching("from")).is_ok() {
                    let Color::Fixed(color) = color(input, depth + 1)? else {
                        return Err(invalid(input));
                    };
                    origin = Some(color);
                }
                if name == "color" {
                    let name = input.expect_ident_cloned()?;
                    space = Space::from_name(&name)
                        .filter(|space| matches!(space, Space::Srgb | Space::Linear))
                        .ok_or_else(|| invalid(input))?;
                }
                let unit = if matches!(&*name, "rgb" | "rgba") { 255.0 } else { 1.0 };
                let mut variables = Vec::new();
                if let Some(origin) = origin {
                    let channels = space.encode([origin.r, origin.g, origin.b]);
                    variables.extend(names.into_iter().zip(channels.map(|value| value * unit)));
                    variables.push(("alpha", origin.a));
                }
                let channel = |input: &mut Parser<'i, '_>, scale: f32| {
                    if input.try_parse(|input| input.expect_ident_matching("none")).is_ok() {
                        return Ok(0.0);
                    }
                    match Calc::parse(input, &variables)?.evaluate(&Context::PROBE) {
                        Some(amount) if matches!(amount.kind, Kind::Number | Kind::Angle) => Ok(amount.value),
                        Some(amount) if amount.kind == Kind::Length && amount.value == 0.0 => {
                            Ok(amount.percent * scale / 100.0)
                        }
                        _ => Err(invalid(input)),
                    }
                };
                let mut values = [0.0; 3];
                let mut commas = false;
                for (index, value) in values.iter_mut().enumerate() {
                    if index > 0 {
                        commas |= input.try_parse(|input| input.expect_comma()).is_ok();
                    }
                    *value = channel(input, scale[index])?;
                }
                let mut alpha = origin.map_or(1.0, |origin| origin.a);
                if !input.is_exhausted() {
                    if !commas || input.try_parse(|input| input.expect_comma()).is_err() {
                        input.expect_delim('/')?;
                    }
                    alpha = channel(input, 1.0)?;
                }
                let [r, g, b] = space
                    .decode(values.map(|value| value / unit))
                    .map(|v| v.clamp(0.0, 1.0));
                if !(r + g + b + alpha).is_finite() {
                    return Err(invalid(input));
                }
                Ok(Color::Fixed(Rgba::new(r, g, b, alpha.clamp(0.0, 1.0))))
            })
        }
        _ => Err(invalid(input)),
    }
}

pub(crate) struct ColorValue;

impl Value for ColorValue {
    type Specified = Color;
    type Computed = Rgba;

    fn parse<'i>(input: &mut Parser<'i, '_>) -> Result<'i, Color> {
        color(input, 0)
    }

    fn compute(value: &Color, context: &Context<'_>) -> Rgba {
        value.resolve(context.color)
    }
}
