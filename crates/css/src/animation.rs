use std::sync::Arc;

use crate::{
    cascade::INITIAL,
    color::Rgba,
    media::Env,
    parse::{Declaration, DeclaredValue, Substitution, Wide, parse_longhands},
    property::{Prop, PropSet},
    style::{
        Align, BackgroundRepeat, BackgroundSize, ClipPath, ComputedStyle, Content, Corners, FilterFunction, GridLine,
        Image, Length, LineHeight, Point, Shadow, ShapeRadius, Sides, TextDecoration, Timing, Track, TransformFunction,
        Visibility,
    },
    value::Context,
};

pub(crate) trait Blend: Clone {
    fn blend(&self, _to: &Self, _t: f32) -> Option<Self> {
        None
    }

    fn neutral(&self) -> Option<Self> {
        None
    }

    fn animate(&self, to: &Self, t: f32) -> Self {
        self.blend(to, t)
            .unwrap_or_else(|| if t < 0.5 { self.clone() } else { to.clone() })
    }
}

macro_rules! discrete {
    ($($name:ty),+ $(,)?) => {
        $(impl Blend for $name {})+
    };
}

discrete!(
    Align,
    Arc<str>,
    Arc<[Arc<str>]>,
    BackgroundRepeat,
    Content,
    GridLine,
    Image,
    TextDecoration,
    Timing,
    Track,
    u32,
);

impl Blend for f32 {
    fn blend(&self, to: &Self, t: f32) -> Option<Self> {
        let value = self + (to - self) * t;
        value.is_finite().then_some(value)
    }
}

impl Blend for i32 {
    fn blend(&self, to: &Self, t: f32) -> Option<Self> {
        Some((*self as f32).blend(&(*to as f32), t)?.round() as i32)
    }
}

impl Blend for (f32, f32) {
    fn blend(&self, to: &Self, t: f32) -> Option<Self> {
        Some((self.0.blend(&to.0, t)?, self.1.blend(&to.1, t)?))
    }
}

impl<T: Blend> Blend for Option<T> {
    fn blend(&self, to: &Self, t: f32) -> Option<Self> {
        Some(Some(self.as_ref()?.blend(to.as_ref()?, t)?))
    }
}

impl<T: Blend> Blend for Vec<T> {
    fn blend(&self, to: &Self, t: f32) -> Option<Self> {
        (0..self.len().max(to.len()))
            .map(|index| match (self.get(index), to.get(index)) {
                (Some(from), Some(to)) => from.blend(to, t),
                (Some(from), None) => from.blend(&from.neutral()?, t),
                (None, Some(to)) => to.neutral()?.blend(to, t),
                (None, None) => None,
            })
            .collect()
    }
}

impl Blend for Rgba {
    fn blend(&self, to: &Self, t: f32) -> Option<Self> {
        let a = self.a.blend(&to.a, t)?.clamp(0.0, 1.0);
        if a == 0.0 {
            return Some(Self::TRANSPARENT);
        }
        let channel = |from: f32, end: f32| Some(((from * self.a).blend(&(end * to.a), t)? / a).clamp(0.0, 1.0));
        Some(Self::new(
            channel(self.r, to.r)?,
            channel(self.g, to.g)?,
            channel(self.b, to.b)?,
            a,
        ))
    }
}

impl Blend for Length {
    fn blend(&self, to: &Self, t: f32) -> Option<Self> {
        let parts = |length: &Self| match *length {
            Self::Px(px) => Some((0.0, px)),
            Self::Percent(percent) => Some((percent, 0.0)),
            Self::Calc { percent, px } => Some((percent, px)),
            _ => None,
        };
        Some(match parts(self)?.blend(&parts(to)?, t)? {
            (0.0, px) => Self::Px(px),
            (percent, 0.0) => Self::Percent(percent),
            (percent, px) => Self::Calc { percent, px },
        })
    }

    fn neutral(&self) -> Option<Self> {
        Some(Self::ZERO)
    }
}

impl Blend for LineHeight {
    fn blend(&self, to: &Self, t: f32) -> Option<Self> {
        match (self, to) {
            (Self::Number(from), Self::Number(to)) => from.blend(to, t).map(Self::Number),
            (Self::Px(from), Self::Px(to)) => from.blend(to, t).map(Self::Px),
            _ => None,
        }
    }
}

impl Blend for Point {
    fn blend(&self, to: &Self, t: f32) -> Option<Self> {
        Some(Self {
            x: self.x.blend(&to.x, t)?,
            y: self.y.blend(&to.y, t)?,
        })
    }
}

impl Blend for BackgroundSize {
    fn blend(&self, to: &Self, t: f32) -> Option<Self> {
        match (self, to) {
            (Self::Size(width, height), Self::Size(to_width, to_height)) => {
                Some(Self::Size(width.animate(to_width, t), height.animate(to_height, t)))
            }
            _ => None,
        }
    }
}

impl Blend for Shadow {
    fn blend(&self, to: &Self, t: f32) -> Option<Self> {
        if self.inset != to.inset {
            return None;
        }
        Some(Self {
            x: self.x.blend(&to.x, t)?,
            y: self.y.blend(&to.y, t)?,
            blur: self.blur.blend(&to.blur, t)?.max(0.0),
            spread: self.spread.blend(&to.spread, t)?,
            color: self.color.blend(&to.color, t)?,
            inset: self.inset,
        })
    }

    fn neutral(&self) -> Option<Self> {
        Some(Self {
            x: 0.0,
            y: 0.0,
            blur: 0.0,
            spread: 0.0,
            color: Rgba::TRANSPARENT,
            inset: self.inset,
        })
    }
}

impl Blend for TransformFunction {
    fn blend(&self, to: &Self, t: f32) -> Option<Self> {
        Some(match (self, to) {
            (Self::Translate(x, y), Self::Translate(to_x, to_y)) => {
                Self::Translate(x.blend(to_x, t)?, y.blend(to_y, t)?)
            }
            (Self::Scale(x, y), Self::Scale(to_x, to_y)) => Self::Scale(x.blend(to_x, t)?, y.blend(to_y, t)?),
            (Self::Rotate(from), Self::Rotate(to)) => Self::Rotate(from.blend(to, t)?),
            (Self::Skew(x, y), Self::Skew(to_x, to_y)) => Self::Skew(x.blend(to_x, t)?, y.blend(to_y, t)?),
            (Self::Matrix(from), Self::Matrix(to)) => {
                Self::Matrix(std::array::from_fn(|index| from[index].animate(&to[index], t)))
            }
            _ => return None,
        })
    }

    fn neutral(&self) -> Option<Self> {
        Some(match self {
            Self::Translate(..) => Self::Translate(Length::ZERO, Length::ZERO),
            Self::Scale(..) => Self::Scale(1.0, 1.0),
            Self::Rotate(_) => Self::Rotate(0.0),
            Self::Skew(..) => Self::Skew(0.0, 0.0),
            Self::Matrix(_) => Self::Matrix([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]),
        })
    }
}

impl Blend for FilterFunction {
    fn blend(&self, to: &Self, t: f32) -> Option<Self> {
        let blended = match (self, to) {
            (Self::Blur(from), Self::Blur(to)) => Self::Blur(from.blend(to, t)?),
            (Self::Brightness(from), Self::Brightness(to)) => Self::Brightness(from.blend(to, t)?),
            (Self::Saturate(from), Self::Saturate(to)) => Self::Saturate(from.blend(to, t)?),
            (Self::Contrast(from), Self::Contrast(to)) => Self::Contrast(from.blend(to, t)?),
            (Self::Grayscale(from), Self::Grayscale(to)) => Self::Grayscale(from.blend(to, t)?),
            (Self::Sepia(from), Self::Sepia(to)) => Self::Sepia(from.blend(to, t)?),
            (Self::Invert(from), Self::Invert(to)) => Self::Invert(from.blend(to, t)?),
            (Self::HueRotate(from), Self::HueRotate(to)) => Self::HueRotate(from.blend(to, t)?),
            (Self::Opacity(from), Self::Opacity(to)) => Self::Opacity(from.blend(to, t)?),
            (Self::DropShadow(from), Self::DropShadow(to)) => Self::DropShadow(from.blend(to, t)?),
            _ => return None,
        };
        Some(blended.clamped())
    }

    fn neutral(&self) -> Option<Self> {
        Some(match self {
            Self::Blur(_) => Self::Blur(0.0),
            Self::Brightness(_) => Self::Brightness(1.0),
            Self::Saturate(_) => Self::Saturate(1.0),
            Self::Contrast(_) => Self::Contrast(1.0),
            Self::Grayscale(_) => Self::Grayscale(0.0),
            Self::Sepia(_) => Self::Sepia(0.0),
            Self::Invert(_) => Self::Invert(0.0),
            Self::HueRotate(_) => Self::HueRotate(0.0),
            Self::Opacity(_) => Self::Opacity(1.0),
            Self::DropShadow(shadow) => Self::DropShadow(shadow.neutral()?),
        })
    }
}

impl Blend for ShapeRadius {
    fn blend(&self, to: &Self, t: f32) -> Option<Self> {
        match (self, to) {
            (Self::Length(from), Self::Length(to)) => from.blend(to, t).map(Self::Length),
            _ => (self == to).then_some(*self),
        }
    }
}

impl Blend for ClipPath {
    fn blend(&self, to: &Self, t: f32) -> Option<Self> {
        Some(match (self, to) {
            (
                Self::Inset { sides, radius },
                Self::Inset {
                    sides: to_sides,
                    radius: to_radius,
                },
            ) => Self::Inset {
                sides: Sides {
                    top: sides.top.blend(&to_sides.top, t)?,
                    right: sides.right.blend(&to_sides.right, t)?,
                    bottom: sides.bottom.blend(&to_sides.bottom, t)?,
                    left: sides.left.blend(&to_sides.left, t)?,
                },
                radius: Corners {
                    top_left: radius.top_left.blend(&to_radius.top_left, t)?,
                    top_right: radius.top_right.blend(&to_radius.top_right, t)?,
                    bottom_right: radius.bottom_right.blend(&to_radius.bottom_right, t)?,
                    bottom_left: radius.bottom_left.blend(&to_radius.bottom_left, t)?,
                },
            },
            (
                Self::Circle { radius, center },
                Self::Circle {
                    radius: to_radius,
                    center: to_center,
                },
            ) => Self::Circle {
                radius: radius.blend(to_radius, t)?,
                center: center.blend(to_center, t)?,
            },
            (
                Self::Ellipse { x, y, center },
                Self::Ellipse {
                    x: to_x,
                    y: to_y,
                    center: to_center,
                },
            ) => Self::Ellipse {
                x: x.blend(to_x, t)?,
                y: y.blend(to_y, t)?,
                center: center.blend(to_center, t)?,
            },
            (
                Self::Polygon { even_odd, points },
                Self::Polygon {
                    even_odd: to_even_odd,
                    points: to_points,
                },
            ) if even_odd == to_even_odd && points.len() == to_points.len() => Self::Polygon {
                even_odd: *even_odd,
                points: points.blend(to_points, t)?,
            },
            _ => return None,
        })
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Keyframe {
    pub offset: f32,
    pub declarations: Vec<Declaration>,
}

#[derive(Clone, Debug)]
pub struct Keyframes {
    pub name: Arc<str>,
    pub(crate) frames: Vec<Keyframe>,
    pub(crate) base_url: Option<Arc<str>>,
    pub(crate) media: Option<u32>,
    pub(crate) base_origin: bool,
}

impl Keyframes {
    pub fn offsets(&self) -> impl Iterator<Item = f32> {
        self.frames.iter().map(|frame| frame.offset)
    }

    pub fn sample(&self, progress: f32, timing: Timing, base: &ComputedStyle, env: &Env) -> ComputedStyle {
        const TIMING: PropSet = PropSet::of(&[Prop::AnimationTiming]);
        const FIXED: PropSet = PropSet::of(&[
            Prop::AnimationName,
            Prop::AnimationDuration,
            Prop::AnimationDelay,
            Prop::AnimationTiming,
            Prop::AnimationIterationCount,
            Prop::AnimationDirection,
            Prop::AnimationFillMode,
            Prop::AnimationPlayState,
        ]);
        let progress = progress.clamp(0.0, 1.0);
        let frames: Vec<(f32, PropSet, ComputedStyle)> = self
            .frames
            .iter()
            .map(|frame| {
                let (props, style) = self.resolve(frame, base, env);
                (frame.offset, props, style)
            })
            .collect();
        let animated = frames.iter().fold(PropSet::EMPTY, |all, (_, props, _)| all | *props) - FIXED;
        let mut out = base.clone();
        for prop in animated.iter() {
            let mut keyed = frames.iter().filter(|(_, props, _)| props.contains(prop));
            let after = keyed.clone().find(|(offset, ..)| *offset > progress);
            let before = keyed.rfind(|(offset, ..)| *offset <= progress);
            let (start, from) = before.map_or((0.0, base), |(offset, _, style)| (*offset, style));
            let (end, to) = match after {
                Some((offset, _, style)) => (*offset, style),
                None if start < 1.0 => (1.0, base),
                None => (1.0, from),
            };
            let easing = before
                .filter(|(_, props, _)| !(*props & TIMING).is_empty())
                .and_then(|(_, _, style)| style.effects.animation_timing.first())
                .map_or(timing, |timing| *timing);
            let t = if end > start {
                easing.ease((progress - start) / (end - start))
            } else {
                0.0
            };
            if prop == Prop::Visibility {
                out.visibility = match (from.visibility, to.visibility) {
                    (start, _) if t <= 0.0 => start,
                    (_, end) if t >= 1.0 => end,
                    (Visibility::Visible, _) | (_, Visibility::Visible) => Visibility::Visible,
                    (start, end) => start.animate(&end, t),
                };
            } else {
                prop.animate(from, to, t, &mut out);
            }
        }
        out.opacity = out.opacity.clamp(0.0, 1.0);
        out
    }

    fn resolve(&self, frame: &Keyframe, base: &ComputedStyle, env: &Env) -> (PropSet, ComputedStyle) {
        let mut style = base.clone();
        let mut all = PropSet::EMPTY;
        let mut parsed = Vec::new();
        for declaration in &frame.declarations {
            let longhands = match &declaration.value {
                DeclaredValue::Longhands(longhands) => longhands.clone(),
                DeclaredValue::Wide(Wide::Initial) => Arc::default(),
                DeclaredValue::Deferred(property, text) => {
                    let mut substitution = Substitution::default();
                    let mut lookup = |name: &str| base.variables.get(name).cloned();
                    if !substitution.run(text, 0, &mut lookup) {
                        continue;
                    }
                    let Some(longhands) = parse_longhands(*property, substitution.text.trim()) else {
                        continue;
                    };
                    longhands
                }
                _ => continue,
            };
            all |= declaration.props;
            parsed.push((longhands, declaration.props));
        }
        const FONT_SIZE: PropSet = PropSet::of(&[Prop::FontSize]);
        const COLOR: PropSet = PropSet::of(&[Prop::Color]);
        let mut context = Context {
            width: env.width,
            height: env.height,
            font_size: base.font_size,
            root_font_size: base.root_font_size,
            parent_weight: base.font_weight,
            color: base.color,
            element: None,
            base_url: self.base_url.as_deref(),
        };
        let mut initial = INITIAL.clone();
        for phase in [FONT_SIZE, COLOR, all - (FONT_SIZE | COLOR)] {
            for (longhands, props) in &parsed {
                let wanted = *props & phase;
                for prop in wanted.iter() {
                    prop.copy(&initial, &mut style);
                }
                for longhand in longhands.iter().filter(|longhand| wanted.contains(longhand.prop())) {
                    longhand.apply(&mut style, &context);
                }
            }
            context.font_size = style.font_size;
            context.color = style.color;
            initial.border_color = Sides::all(style.color);
            initial.outline_color = style.color;
            initial.text_decoration_color = style.color;
        }
        (all, style)
    }
}
