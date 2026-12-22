use std::ops::{BitAnd, BitOr, BitOrAssign, Sub};

use cssparser::{ParseError, Parser};
use smallvec::SmallVec;

use crate::{
    animation::Blend,
    color::ColorValue,
    style::{
        Align, AnimationDirection, AnimationFill, AnimationPlayState, BackgroundClip, BackgroundRepeat, BlendMode,
        BoxSizing, ComputedStyle, Cursor, Display, FlexDirection, FlexWrap, FontStyle, GridAutoFlow, GridLine, Length,
        LineStyle, MaskComposite, ObjectFit, Overflow, PointerEvents, Position, TextAlign, TextDecoration,
        TextOverflow, TextTransform, Timing, Visibility, WhiteSpace,
    },
    value::{
        Angle, AnimationName, AspectRatio, Axis, BackgroundSizeValue, Calc, ClipPathValue, ContentValue, Context,
        Extent, FilterValue, FontFamily, FontSize, FontWeight, HorizontalAxis, ImageValue, Integer, Iterations,
        LineClamp, LineHeightValue, LineWidth, List, Number, Opacity, Pixels, PositionValue, Radius, Result, Scale,
        Shadows, Size, SpecifiedBackgroundSize, SpecifiedImage, SpecifiedSize, Time, Tracks, TransformValue,
        TransitionProperty, Translate, Value, VerticalAxis, ZIndex, invalid, keyword,
    },
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PropSet(u128);

impl PropSet {
    pub const EMPTY: Self = Self(0);

    pub const fn of(props: &[Prop]) -> Self {
        let mut bits = 0;
        let mut index = 0;
        while index < props.len() {
            bits |= 1 << props[index] as u8;
            index += 1;
        }
        Self(bits)
    }

    pub fn contains(self, prop: Prop) -> bool {
        self.0 >> prop as u8 & 1 == 1
    }

    pub const fn bits(self) -> u128 {
        self.0
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn iter(self) -> impl Iterator<Item = Prop> {
        let mut bits = self.0;
        std::iter::from_fn(move || {
            let index = bits.trailing_zeros() as usize;
            bits &= bits.wrapping_sub(1);
            Prop::ALL.get(index).copied()
        })
    }
}

impl BitOr for PropSet {
    type Output = Self;

    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

impl BitOrAssign for PropSet {
    fn bitor_assign(&mut self, other: Self) {
        self.0 |= other.0;
    }
}

impl BitAnd for PropSet {
    type Output = Self;

    fn bitand(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }
}

impl Sub for PropSet {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }
}

macro_rules! longhands {
    ($($id:ident $name:literal $value:ty => $($field:ident).+;)+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        #[repr(u8)]
        pub(crate) enum Prop {
            $($id),+
        }

        #[derive(Clone, Debug)]
        pub(crate) enum Longhand {
            $($id(<$value as Value>::Specified)),+
        }

        impl Prop {
            const ALL: &[Self] = &[$(Self::$id),+];

            fn from_name(name: &str) -> Option<Self> {
                Some(match name {
                    $($name => Self::$id,)+
                    _ => return None,
                })
            }

            pub fn parse<'i>(self, input: &mut Parser<'i, '_>) -> Result<'i, Longhand> {
                match self {
                    $(Self::$id => <$value>::parse(input).map(Longhand::$id),)+
                }
            }

            pub fn copy(self, from: &ComputedStyle, to: &mut ComputedStyle) {
                match self {
                    $(Self::$id => to.$($field).+.clone_from(&from.$($field).+),)+
                }
            }

            pub fn animate(self, from: &ComputedStyle, to: &ComputedStyle, t: f32, out: &mut ComputedStyle) {
                match self {
                    $(Self::$id => out.$($field).+ = from.$($field).+.animate(&to.$($field).+, t),)+
                }
            }
        }

        impl Longhand {
            pub fn prop(&self) -> Prop {
                match self {
                    $(Self::$id(_) => Prop::$id,)+
                }
            }

            pub fn apply(&self, style: &mut ComputedStyle, context: &Context<'_>) {
                match self {
                    $(Self::$id(value) => style.$($field).+ = <$value>::compute(value, context),)+
                }
            }
        }
    };
}

longhands! {
    Color "color" ColorValue => color;
    FontFamily "font-family" FontFamily => font_family;
    FontSize "font-size" FontSize => font_size;
    FontWeight "font-weight" FontWeight => font_weight;
    FontStyle "font-style" FontStyle => font_style;
    LineHeight "line-height" LineHeightValue => line_height;
    LetterSpacing "letter-spacing" Pixels => letter_spacing;
    TextAlign "text-align" TextAlign => text_align;
    TextTransform "text-transform" TextTransform => text_transform;
    WhiteSpace "white-space" WhiteSpace => white_space;
    Visibility "visibility" Visibility => visibility;
    Cursor "cursor" Cursor => cursor;
    TextShadow "text-shadow" Shadows => text_shadow;
    PointerEvents "pointer-events" PointerEvents => pointer_events;
    Display "display" Display => display;
    Position "position" Position => position;
    Top "top" Size => inset.top;
    Right "right" Size => inset.right;
    Bottom "bottom" Size => inset.bottom;
    Left "left" Size => inset.left;
    Width "width" Size => width;
    Height "height" Size => height;
    MinWidth "min-width" Size => min_width;
    MinHeight "min-height" Size => min_height;
    MaxWidth "max-width" Size => max_width;
    MaxHeight "max-height" Size => max_height;
    AspectRatio "aspect-ratio" AspectRatio => aspect_ratio;
    MarginTop "margin-top" Size => margin.top;
    MarginRight "margin-right" Size => margin.right;
    MarginBottom "margin-bottom" Size => margin.bottom;
    MarginLeft "margin-left" Size => margin.left;
    PaddingTop "padding-top" Extent => padding.top;
    PaddingRight "padding-right" Extent => padding.right;
    PaddingBottom "padding-bottom" Extent => padding.bottom;
    PaddingLeft "padding-left" Extent => padding.left;
    BoxSizing "box-sizing" BoxSizing => box_sizing;
    OverflowX "overflow-x" Overflow => overflow_x;
    OverflowY "overflow-y" Overflow => overflow_y;
    ZIndex "z-index" ZIndex => z_index;
    FlexDirection "flex-direction" FlexDirection => flex_direction;
    FlexWrap "flex-wrap" FlexWrap => flex_wrap;
    FlexGrow "flex-grow" Number => flex_grow;
    FlexShrink "flex-shrink" Number => flex_shrink;
    FlexBasis "flex-basis" Size => flex_basis;
    Order "order" Integer => order;
    AlignItems "align-items" Align => align_items;
    AlignContent "align-content" Align => align_content;
    AlignSelf "align-self" Align => align_self;
    JustifyItems "justify-items" Align => justify_items;
    JustifyContent "justify-content" Align => justify_content;
    JustifySelf "justify-self" Align => justify_self;
    RowGap "row-gap" Extent => row_gap;
    ColumnGap "column-gap" Extent => column_gap;
    GridTemplateColumns "grid-template-columns" Tracks => grid_template_columns;
    GridTemplateRows "grid-template-rows" Tracks => grid_template_rows;
    GridAutoFlow "grid-auto-flow" GridAutoFlow => grid_auto_flow;
    GridColumnStart "grid-column-start" GridLine => grid_column.start;
    GridColumnEnd "grid-column-end" GridLine => grid_column.end;
    GridRowStart "grid-row-start" GridLine => grid_row.start;
    GridRowEnd "grid-row-end" GridLine => grid_row.end;
    BackgroundColor "background-color" ColorValue => background_color;
    BackgroundImage "background-image" List<ImageValue> => background_image;
    BackgroundSize "background-size" List<BackgroundSizeValue> => background_size;
    BackgroundPositionX "background-position-x" List<HorizontalAxis> => background_position_x;
    BackgroundPositionY "background-position-y" List<VerticalAxis> => background_position_y;
    BackgroundRepeat "background-repeat" List<BackgroundRepeat> => background_repeat;
    BackgroundClip "background-clip" List<BackgroundClip> => background_clip;
    BorderTopWidth "border-top-width" LineWidth => border_width.top;
    BorderRightWidth "border-right-width" LineWidth => border_width.right;
    BorderBottomWidth "border-bottom-width" LineWidth => border_width.bottom;
    BorderLeftWidth "border-left-width" LineWidth => border_width.left;
    BorderTopStyle "border-top-style" LineStyle => border_style.top;
    BorderRightStyle "border-right-style" LineStyle => border_style.right;
    BorderBottomStyle "border-bottom-style" LineStyle => border_style.bottom;
    BorderLeftStyle "border-left-style" LineStyle => border_style.left;
    BorderTopColor "border-top-color" ColorValue => border_color.top;
    BorderRightColor "border-right-color" ColorValue => border_color.right;
    BorderBottomColor "border-bottom-color" ColorValue => border_color.bottom;
    BorderLeftColor "border-left-color" ColorValue => border_color.left;
    BorderTopLeftRadius "border-top-left-radius" Radius => border_radius.top_left;
    BorderTopRightRadius "border-top-right-radius" Radius => border_radius.top_right;
    BorderBottomRightRadius "border-bottom-right-radius" Radius => border_radius.bottom_right;
    BorderBottomLeftRadius "border-bottom-left-radius" Radius => border_radius.bottom_left;
    OutlineWidth "outline-width" LineWidth => outline_width;
    OutlineStyle "outline-style" LineStyle => outline_style;
    OutlineColor "outline-color" ColorValue => outline_color;
    OutlineOffset "outline-offset" Pixels => outline_offset;
    BoxShadow "box-shadow" Shadows => box_shadow;
    Opacity "opacity" Opacity => opacity;
    Filter "filter" FilterValue => effects.filter;
    BackdropFilter "backdrop-filter" FilterValue => effects.backdrop_filter;
    MixBlendMode "mix-blend-mode" BlendMode => effects.mix_blend_mode;
    ClipPath "clip-path" ClipPathValue => effects.clip_path;
    MaskImage "mask-image" List<ImageValue> => effects.mask_image;
    MaskSize "mask-size" List<BackgroundSizeValue> => effects.mask_size;
    MaskPositionX "mask-position-x" List<HorizontalAxis> => effects.mask_position_x;
    MaskPositionY "mask-position-y" List<VerticalAxis> => effects.mask_position_y;
    MaskRepeat "mask-repeat" List<BackgroundRepeat> => effects.mask_repeat;
    MaskClip "mask-clip" List<BackgroundClip> => effects.mask_clip;
    MaskComposite "mask-composite" List<MaskComposite> => effects.mask_composite;
    AnimationName "animation-name" List<AnimationName> => effects.animation_name;
    AnimationDuration "animation-duration" List<Time> => effects.animation_duration;
    AnimationDelay "animation-delay" List<Time> => effects.animation_delay;
    AnimationTiming "animation-timing-function" List<Timing> => effects.animation_timing;
    AnimationIterationCount "animation-iteration-count" List<Iterations> => effects.animation_iterations;
    AnimationDirection "animation-direction" List<AnimationDirection> => effects.animation_direction;
    AnimationFillMode "animation-fill-mode" List<AnimationFill> => effects.animation_fill;
    AnimationPlayState "animation-play-state" List<AnimationPlayState> => effects.animation_play_state;
    TextDecorationLine "text-decoration-line" TextDecoration => text_decoration;
    TextDecorationColor "text-decoration-color" ColorValue => text_decoration_color;
    TextOverflow "text-overflow" TextOverflow => text_overflow;
    LineClamp "line-clamp" LineClamp => line_clamp;
    ObjectFit "object-fit" ObjectFit => object_fit;
    ObjectPosition "object-position" PositionValue => object_position;
    Transform "transform" TransformValue => transform;
    TransformOrigin "transform-origin" PositionValue => transform_origin;
    Translate "translate" Translate => translate;
    Scale "scale" Scale => scale;
    Rotate "rotate" Angle => rotate;
    TransitionProperty "transition-property" List<TransitionProperty> => transition_property;
    TransitionDuration "transition-duration" List<Time> => transition_duration;
    TransitionDelay "transition-delay" List<Time> => transition_delay;
    TransitionTiming "transition-timing-function" List<Timing> => transition_timing;
    Content "content" ContentValue => content;
}

pub(crate) const INHERITED: PropSet = PropSet::of(&[
    Prop::Color,
    Prop::FontFamily,
    Prop::FontSize,
    Prop::FontWeight,
    Prop::FontStyle,
    Prop::LineHeight,
    Prop::LetterSpacing,
    Prop::TextAlign,
    Prop::TextTransform,
    Prop::WhiteSpace,
    Prop::Visibility,
    Prop::Cursor,
    Prop::TextShadow,
    Prop::PointerEvents,
]);

pub(crate) const CURRENT: PropSet = PropSet::of(&[
    Prop::BorderTopColor,
    Prop::BorderRightColor,
    Prop::BorderBottomColor,
    Prop::BorderLeftColor,
    Prop::OutlineColor,
    Prop::TextDecorationColor,
]);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Syntax {
    Sides,
    Pair,
    AnyOrder,
    Edges,
    Radius,
    TextDecoration,
    Background,
    BackgroundPosition,
    Mask,
    MaskPosition,
    Animation,
    Transition,
    Font,
    Flex,
    GridArea,
    GridTemplate,
    All,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Property {
    Longhand(Prop),
    Shorthand(&'static Shorthand),
}

#[derive(Debug)]
pub(crate) struct Shorthand {
    name: &'static str,
    syntax: Syntax,
    props: &'static [Prop],
}

macro_rules! shorthands {
    ($($name:literal $syntax:ident [$($prop:ident)+];)+) => {
        const SHORTHANDS: &[Shorthand] = &[
            $(Shorthand { name: $name, syntax: Syntax::$syntax, props: &[$(Prop::$prop),+] },)+
            Shorthand { name: "all", syntax: Syntax::All, props: Prop::ALL },
        ];
    };
}

shorthands! {
    "margin" Sides [MarginTop MarginRight MarginBottom MarginLeft];
    "padding" Sides [PaddingTop PaddingRight PaddingBottom PaddingLeft];
    "inset" Sides [Top Right Bottom Left];
    "border-width" Sides [BorderTopWidth BorderRightWidth BorderBottomWidth BorderLeftWidth];
    "border-style" Sides [BorderTopStyle BorderRightStyle BorderBottomStyle BorderLeftStyle];
    "border-color" Sides [BorderTopColor BorderRightColor BorderBottomColor BorderLeftColor];
    "border-radius" Radius [BorderTopLeftRadius BorderTopRightRadius BorderBottomRightRadius BorderBottomLeftRadius];
    "margin-inline" Pair [MarginLeft MarginRight];
    "margin-block" Pair [MarginTop MarginBottom];
    "padding-inline" Pair [PaddingLeft PaddingRight];
    "padding-block" Pair [PaddingTop PaddingBottom];
    "inset-inline" Pair [Left Right];
    "inset-block" Pair [Top Bottom];
    "gap" Pair [RowGap ColumnGap];
    "overflow" Pair [OverflowX OverflowY];
    "place-items" Pair [AlignItems JustifyItems];
    "place-content" Pair [AlignContent JustifyContent];
    "place-self" Pair [AlignSelf JustifySelf];
    "border" Edges [
        BorderTopWidth BorderTopStyle BorderTopColor BorderRightWidth BorderRightStyle BorderRightColor
        BorderBottomWidth BorderBottomStyle BorderBottomColor BorderLeftWidth BorderLeftStyle BorderLeftColor
    ];
    "border-top" Edges [BorderTopWidth BorderTopStyle BorderTopColor];
    "border-right" Edges [BorderRightWidth BorderRightStyle BorderRightColor];
    "border-bottom" Edges [BorderBottomWidth BorderBottomStyle BorderBottomColor];
    "border-left" Edges [BorderLeftWidth BorderLeftStyle BorderLeftColor];
    "border-inline" Edges [
        BorderLeftWidth BorderLeftStyle BorderLeftColor BorderRightWidth BorderRightStyle BorderRightColor
    ];
    "border-block" Edges [
        BorderTopWidth BorderTopStyle BorderTopColor BorderBottomWidth BorderBottomStyle BorderBottomColor
    ];
    "outline" AnyOrder [OutlineStyle OutlineWidth OutlineColor];
    "flex-flow" AnyOrder [FlexDirection FlexWrap];
    "text-decoration" TextDecoration [TextDecorationLine TextDecorationColor];
    "background" Background [
        BackgroundColor BackgroundImage BackgroundSize BackgroundPositionX BackgroundPositionY BackgroundRepeat
        BackgroundClip
    ];
    "background-position" BackgroundPosition [BackgroundPositionX BackgroundPositionY];
    "mask" Mask [MaskImage MaskSize MaskPositionX MaskPositionY MaskRepeat MaskClip MaskComposite];
    "mask-position" MaskPosition [MaskPositionX MaskPositionY];
    "animation" Animation [
        AnimationName AnimationDuration AnimationDelay AnimationTiming AnimationIterationCount AnimationDirection
        AnimationFillMode AnimationPlayState
    ];
    "transition" Transition [TransitionProperty TransitionDuration TransitionDelay TransitionTiming];
    "font" Font [FontStyle FontWeight FontSize LineHeight FontFamily];
    "flex" Flex [FlexGrow FlexShrink FlexBasis];
    "grid-row" GridArea [GridRowStart GridRowEnd];
    "grid-column" GridArea [GridColumnStart GridColumnEnd];
    "grid-area" GridArea [GridRowStart GridColumnStart GridRowEnd GridColumnEnd];
    "grid-template" GridTemplate [GridTemplateRows GridTemplateColumns];
    "grid" GridTemplate [GridTemplateRows GridTemplateColumns];
}

pub(crate) type Longhands = SmallVec<[Longhand; 1]>;

impl Property {
    pub fn from_name(name: &str) -> Option<Self> {
        let exact = |name: &str| {
            Prop::from_name(name).map(Self::Longhand).or_else(|| {
                SHORTHANDS
                    .iter()
                    .find(|shorthand| shorthand.name == name)
                    .map(Self::Shorthand)
            })
        };
        if let Some(property) = exact(name) {
            return Some(property);
        }
        if let Some(plain) = name.strip_prefix("-webkit-").or_else(|| name.strip_prefix("-moz-")) {
            return exact(plain);
        }
        let alias = match name {
            "grid-gap" => "gap",
            "grid-row-gap" => "row-gap",
            "grid-column-gap" => "column-gap",
            "inline-size" => "width",
            "block-size" => "height",
            "min-inline-size" => "min-width",
            "min-block-size" => "min-height",
            "max-inline-size" => "max-width",
            "max-block-size" => "max-height",
            "inset-inline-start" => "left",
            "inset-inline-end" => "right",
            "inset-block-start" => "top",
            "inset-block-end" => "bottom",
            "border-start-start-radius" => "border-top-left-radius",
            "border-start-end-radius" => "border-top-right-radius",
            "border-end-start-radius" => "border-bottom-left-radius",
            "border-end-end-radius" => "border-bottom-right-radius",
            _ => {
                let (logical, physical) = [
                    ("-inline-start", "-left"),
                    ("-inline-end", "-right"),
                    ("-block-start", "-top"),
                    ("-block-end", "-bottom"),
                ]
                .into_iter()
                .find(|(logical, _)| name.contains(logical))?;
                return exact(&name.replacen(logical, physical, 1));
            }
        };
        exact(alias)
    }

    pub fn props(self) -> PropSet {
        match self {
            Self::Longhand(prop) => PropSet::of(&[prop]),
            Self::Shorthand(shorthand) => PropSet::of(shorthand.props),
        }
    }

    pub fn parse<'i>(self, input: &mut Parser<'i, '_>) -> Result<'i, Longhands> {
        let shorthand = match self {
            Self::Longhand(prop) => {
                let value = prop.parse(input)?;
                input.expect_exhausted()?;
                return Ok(SmallVec::from_iter([value]));
            }
            Self::Shorthand(shorthand) => shorthand,
        };
        let props = shorthand.props;
        let mut out = Longhands::new();
        match shorthand.syntax {
            Syntax::Sides | Syntax::Pair | Syntax::Radius => {
                let mut states: SmallVec<[_; 4]> = SmallVec::new();
                while !input.is_exhausted() && states.len() < props.len() {
                    if shorthand.syntax == Syntax::Radius && input.try_parse(|input| input.expect_delim('/')).is_ok() {
                        while input.next().is_ok() {}
                        break;
                    }
                    states.push(input.state());
                    if shorthand.syntax == Syntax::Radius {
                        Extent::parse(input)?;
                    } else {
                        props[0].parse(input)?;
                    }
                }
                if shorthand.syntax == Syntax::Radius && input.try_parse(|input| input.expect_delim('/')).is_ok() {
                    while input.next().is_ok() {}
                }
                input.expect_exhausted()?;
                let end = input.state();
                let last = states.len().checked_sub(1).ok_or_else(|| invalid(input))?;
                for (index, prop) in props.iter().enumerate() {
                    let source = match index {
                        _ if index <= last => index,
                        3 => last.min(1),
                        _ => 0,
                    };
                    input.reset(&states[source]);
                    out.push(match prop {
                        Prop::BorderTopLeftRadius => Longhand::BorderTopLeftRadius(Extent::parse(input)?),
                        Prop::BorderTopRightRadius => Longhand::BorderTopRightRadius(Extent::parse(input)?),
                        Prop::BorderBottomRightRadius => Longhand::BorderBottomRightRadius(Extent::parse(input)?),
                        Prop::BorderBottomLeftRadius => Longhand::BorderBottomLeftRadius(Extent::parse(input)?),
                        _ => prop.parse(input)?,
                    });
                }
                input.reset(&end);
            }
            Syntax::AnyOrder | Syntax::Edges | Syntax::TextDecoration => {
                let start = input.state();
                let edges = if shorthand.syntax == Syntax::Edges {
                    3
                } else {
                    props.len()
                };
                for group in props.chunks(edges) {
                    input.reset(&start);
                    let mut open: SmallVec<[Prop; 3]> = SmallVec::from_slice(group);
                    while !input.is_exhausted() {
                        let found = open.iter().enumerate().find_map(|(index, prop)| {
                            let value = input.try_parse(|input| prop.parse(input)).ok()?;
                            Some((index, value))
                        });
                        if let Some((index, value)) = found {
                            open.remove(index);
                            out.push(value);
                            continue;
                        }
                        let ignored = shorthand.syntax == Syntax::TextDecoration
                            && (keyword(
                                input,
                                &["solid", "double", "dotted", "dashed", "wavy", "auto", "from-font"],
                            ) || input.try_parse(Extent::parse).is_ok());
                        if !ignored {
                            return Err(invalid(input));
                        }
                    }
                }
                if out.is_empty() {
                    return Err(invalid(input));
                }
            }
            Syntax::Background | Syntax::Mask => {
                Self::layers(input, shorthand.syntax == Syntax::Mask, &mut out)?;
            }
            Syntax::BackgroundPosition => {
                let (x, y) = input.parse_comma_separated(Axis::pair)?.into_iter().unzip();
                out.push(Longhand::BackgroundPositionX(x));
                out.push(Longhand::BackgroundPositionY(y));
            }
            Syntax::MaskPosition => {
                let (x, y) = input.parse_comma_separated(Axis::pair)?.into_iter().unzip();
                out.push(Longhand::MaskPositionX(x));
                out.push(Longhand::MaskPositionY(y));
            }
            Syntax::Animation => {
                let (mut names, mut durations, mut delays, mut timings) = (vec![], vec![], vec![], vec![]);
                let (mut counts, mut directions, mut fills, mut states) = (vec![], vec![], vec![], vec![]);
                input.parse_comma_separated(|input| {
                    let (mut name, mut duration, mut delay, mut timing) = (None, None, None, None);
                    let (mut count, mut direction, mut fill, mut state) = (None, None, None, None);
                    if input.is_exhausted() {
                        return Err(invalid(input));
                    }
                    while !input.is_exhausted() {
                        if duration.is_none() && keyword(input, &["auto"]) {
                            duration = Some(Calc::number(0.0));
                        } else if delay.is_none()
                            && let Ok(value) = input.try_parse(Time::parse)
                        {
                            if duration.is_none() {
                                duration = Some(value);
                            } else {
                                delay = Some(value);
                            }
                        } else if timing.is_none()
                            && let Ok(value) = input.try_parse(Timing::parse)
                        {
                            timing = Some(value);
                        } else if count.is_none()
                            && let Ok(value) = input.try_parse(Iterations::parse)
                        {
                            count = Some(value);
                        } else if direction.is_none()
                            && let Ok(value) = input.try_parse(AnimationDirection::parse)
                        {
                            direction = Some(value);
                        } else if fill.is_none()
                            && let Ok(value) = input.try_parse(AnimationFill::parse)
                        {
                            fill = Some(value);
                        } else if state.is_none()
                            && let Ok(value) = input.try_parse(AnimationPlayState::parse)
                        {
                            state = Some(value);
                        } else if name.is_none() {
                            name = Some(AnimationName::parse(input)?);
                        } else {
                            return Err(invalid(input));
                        }
                    }
                    names.push(name.unwrap_or_else(|| "none".into()));
                    durations.push(duration.unwrap_or(Calc::number(0.0)));
                    delays.push(delay.unwrap_or(Calc::number(0.0)));
                    timings.push(timing.unwrap_or(Timing::EASE));
                    counts.push(count.unwrap_or(Some(Calc::number(1.0))));
                    directions.push(direction.unwrap_or_default());
                    fills.push(fill.unwrap_or_default());
                    states.push(state.unwrap_or_default());
                    Ok::<_, ParseError<'i, ()>>(())
                })?;
                out.push(Longhand::AnimationName(names));
                out.push(Longhand::AnimationDuration(durations));
                out.push(Longhand::AnimationDelay(delays));
                out.push(Longhand::AnimationTiming(timings));
                out.push(Longhand::AnimationIterationCount(counts));
                out.push(Longhand::AnimationDirection(directions));
                out.push(Longhand::AnimationFillMode(fills));
                out.push(Longhand::AnimationPlayState(states));
            }
            Syntax::Transition => {
                let (mut names, mut durations, mut delays, mut timings) = (vec![], vec![], vec![], vec![]);
                input.parse_comma_separated(|input| {
                    let (mut name, mut duration, mut delay, mut timing) = (None, None, None, None);
                    while !input.is_exhausted() {
                        if timing.is_none()
                            && let Ok(value) = input.try_parse(Timing::parse)
                        {
                            timing = Some(value);
                        } else if delay.is_none()
                            && let Ok(value) = input.try_parse(Time::parse)
                        {
                            if duration.is_none() {
                                duration = Some(value);
                            } else {
                                delay = Some(value);
                            }
                        } else if !keyword(input, &["allow-discrete", "normal"]) {
                            if name.is_some() {
                                return Err(invalid(input));
                            }
                            name = Some(TransitionProperty::parse(input)?);
                        }
                    }
                    names.push(name.unwrap_or_else(|| "all".into()));
                    durations.push(duration.unwrap_or(Calc::number(0.0)));
                    delays.push(delay.unwrap_or(Calc::number(0.0)));
                    timings.push(timing.unwrap_or(Timing::EASE));
                    Ok::<_, ParseError<'i, ()>>(())
                })?;
                out.push(Longhand::TransitionProperty(names));
                out.push(Longhand::TransitionDuration(durations));
                out.push(Longhand::TransitionDelay(delays));
                out.push(Longhand::TransitionTiming(timings));
            }
            Syntax::Font => {
                loop {
                    if keyword(input, &["normal", "small-caps", "condensed", "expanded"]) {
                        continue;
                    }
                    if let Ok(style) = input.try_parse(FontStyle::parse) {
                        out.push(Longhand::FontStyle(style));
                    } else if let Ok(weight) = input.try_parse(|input| {
                        let weight = FontWeight::parse(input)?;
                        if input.is_exhausted() {
                            return Err(invalid(input));
                        }
                        Ok(weight)
                    }) {
                        out.push(Longhand::FontWeight(weight));
                    } else {
                        break;
                    }
                }
                out.push(Longhand::FontSize(FontSize::parse(input)?));
                if input.try_parse(|input| input.expect_delim('/')).is_ok() {
                    out.push(Longhand::LineHeight(LineHeightValue::parse(input)?));
                }
                out.push(Longhand::FontFamily(FontFamily::parse(input)?));
            }
            Syntax::Flex => {
                let auto = SpecifiedSize::Keyword(Length::Auto);
                let (grow, shrink, basis) = if keyword(input, &["none"]) {
                    (Calc::number(0.0), Calc::number(0.0), auto)
                } else {
                    let mut basis = input
                        .try_parse(|input| {
                            let basis = Size::parse(input)?;
                            if matches!(&basis, SpecifiedSize::Length(calc) if calc.evaluate(&Context::PROBE).is_some_and(|amount| amount.is_number())) {
                                return Err(invalid(input));
                            }
                            Ok(basis)
                        })
                        .ok();
                    let grow = input.try_parse(Number::parse).ok();
                    let shrink = input.try_parse(Number::parse).ok();
                    if basis.is_none() && !input.is_exhausted() {
                        basis = Some(Size::parse(input)?);
                    }
                    let fallback = if grow.is_some() {
                        SpecifiedSize::Keyword(Length::Percent(0.0))
                    } else {
                        auto
                    };
                    (
                        grow.unwrap_or(Calc::number(1.0)),
                        shrink.unwrap_or(Calc::number(1.0)),
                        basis.unwrap_or(fallback),
                    )
                };
                out.push(Longhand::FlexGrow(grow));
                out.push(Longhand::FlexShrink(shrink));
                out.push(Longhand::FlexBasis(basis));
            }
            Syntax::GridArea => {
                for prop in props {
                    out.push(prop.parse(input)?);
                    if input.is_exhausted() {
                        break;
                    }
                    input.expect_delim('/')?;
                }
            }
            Syntax::GridTemplate => {
                let rows = Tracks::parse(input)?;
                if !input.is_exhausted() {
                    input.expect_delim('/')?;
                    out.push(Longhand::GridTemplateColumns(Tracks::parse(input)?));
                } else if !rows.is_empty() {
                    return Err(invalid(input));
                }
                out.push(Longhand::GridTemplateRows(rows));
            }
            Syntax::All => return Err(invalid(input)),
        }
        input.expect_exhausted()?;
        Ok(out)
    }

    fn layers<'i>(input: &mut Parser<'i, '_>, mask: bool, out: &mut Longhands) -> Result<'i, ()> {
        let mut color = None;
        let mut composites = vec![];
        let (mut images, mut sizes, mut repeats, mut clips) = (vec![], vec![], vec![], vec![]);
        let (mut xs, mut ys) = (vec![], vec![]);
        let mut plain = true;
        input.parse_comma_separated(|input| {
            if color.is_some() || input.is_exhausted() {
                return Err(invalid(input));
            }
            let (mut image, mut position, mut size, mut repeat, mut clip) = (None, None, None, None, None);
            let mut composite = None;
            while !input.is_exhausted() {
                if image.is_none()
                    && let Ok(value) = input.try_parse(ImageValue::parse)
                {
                    image = Some(value);
                } else if position.is_none()
                    && let Ok(value) = input.try_parse(Axis::pair)
                {
                    position = Some(value);
                    if input.try_parse(|input| input.expect_delim('/')).is_ok() {
                        size = Some(BackgroundSizeValue::parse(input)?);
                    }
                } else if repeat.is_none()
                    && let Ok(value) = input.try_parse(BackgroundRepeat::parse)
                {
                    repeat = Some(value);
                } else if let Ok(value) = input.try_parse(BackgroundClip::parse) {
                    clip = Some(value);
                } else if mask
                    && composite.is_none()
                    && let Ok(value) = input.try_parse(MaskComposite::parse)
                {
                    composite = Some(value);
                } else if !keyword(
                    input,
                    if mask {
                        &["alpha", "match-source"]
                    } else {
                        &["fixed", "scroll", "local"]
                    },
                ) {
                    if mask || color.is_some() {
                        return Err(invalid(input));
                    }
                    color = Some(ColorValue::parse(input)?);
                }
            }
            plain &= position.is_none() && repeat.is_none() && clip.is_none() && composite.is_none();
            plain &= matches!(image, None | Some(SpecifiedImage::None));
            images.push(image.unwrap_or(SpecifiedImage::None));
            let (x, y) = position.unwrap_or((Axis::START, Axis::START));
            xs.push(x);
            ys.push(y);
            let auto = SpecifiedSize::Keyword(Length::Auto);
            sizes.push(size.unwrap_or(SpecifiedBackgroundSize::Size(auto.clone(), auto)));
            repeats.push(repeat.unwrap_or_default());
            clips.push(clip.unwrap_or_default());
            composites.push(composite.unwrap_or_default());
            Ok::<_, ParseError<'i, ()>>(())
        })?;
        out.extend(color.map(Longhand::BackgroundColor));
        if plain {
            return Ok(());
        }
        if mask {
            out.push(Longhand::MaskImage(images));
            out.push(Longhand::MaskSize(sizes));
            out.push(Longhand::MaskPositionX(xs));
            out.push(Longhand::MaskPositionY(ys));
            out.push(Longhand::MaskRepeat(repeats));
            out.push(Longhand::MaskClip(clips));
            out.push(Longhand::MaskComposite(composites));
        } else {
            out.push(Longhand::BackgroundImage(images));
            out.push(Longhand::BackgroundSize(sizes));
            out.push(Longhand::BackgroundPositionX(xs));
            out.push(Longhand::BackgroundPositionY(ys));
            out.push(Longhand::BackgroundRepeat(repeats));
            out.push(Longhand::BackgroundClip(clips));
        }
        Ok(())
    }
}
