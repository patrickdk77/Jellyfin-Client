use std::{
    collections::BTreeMap,
    ops::{Deref, DerefMut},
    sync::Arc,
};

use cssparser::Parser;
use rustc_hash::FxHashMap;

use crate::{
    animation::Blend,
    color::Rgba,
    value::{Context, Result, Value, invalid},
};

macro_rules! keywords {
    ($($name:ident { $first:ident = $($first_text:literal)|+, $($variant:ident = $($text:literal)|+),+ $(,)? })+) => {$(
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub enum $name {
            #[default]
            $first,
            $($variant),+
        }

        impl Value for $name {
            type Specified = Self;
            type Computed = Self;

            fn parse<'i>(input: &mut Parser<'i, '_>) -> Result<'i, Self> {
                match input.expect_ident()?.to_ascii_lowercase().as_str() {
                    $($first_text)|+ => Ok(Self::$first),
                    $($($text)|+ => Ok(Self::$variant),)+
                    _ => Err(invalid(input)),
                }
            }

            fn compute(value: &Self, _: &Context<'_>) -> Self {
                *value
            }
        }

        impl Blend for $name {}
    )+};
}

keywords! {
    Display {
        Inline = "inline" | "ruby",
        None = "none",
        Block = "block" | "flow-root" | "list-item" | "table" | "table-row" | "table-cell" | "table-row-group"
            | "table-header-group" | "table-footer-group" | "table-caption" | "-webkit-box",
        InlineBlock = "inline-block" | "inline-table" | "-webkit-inline-box",
        Flex = "flex" | "-webkit-flex",
        InlineFlex = "inline-flex" | "-webkit-inline-flex",
        Grid = "grid",
        InlineGrid = "inline-grid",
        Contents = "contents",
    }
    Position {
        Static = "static",
        Relative = "relative",
        Absolute = "absolute",
        Fixed = "fixed",
        Sticky = "sticky" | "-webkit-sticky",
    }
    FlexDirection {
        Row = "row",
        RowReverse = "row-reverse",
        Column = "column",
        ColumnReverse = "column-reverse",
    }
    FlexWrap {
        NoWrap = "nowrap",
        Wrap = "wrap",
        WrapReverse = "wrap-reverse",
    }
    GridAutoFlow {
        Row = "row",
        Column = "column",
        Dense = "dense",
    }
    Overflow {
        Visible = "visible",
        Hidden = "hidden",
        Clip = "clip",
        Scroll = "scroll",
        Auto = "auto" | "overlay",
    }
    BoxSizing {
        ContentBox = "content-box",
        BorderBox = "border-box",
    }
    BackgroundClip {
        BorderBox = "border-box",
        PaddingBox = "padding-box",
        ContentBox = "content-box",
        Text = "text",
    }
    LineStyle {
        None = "none" | "hidden",
        Solid = "solid" | "auto" | "groove" | "ridge" | "inset" | "outset",
        Dashed = "dashed",
        Dotted = "dotted",
        Double = "double",
    }
    FontStyle {
        Normal = "normal",
        Italic = "italic",
        Oblique = "oblique",
    }
    TextAlign {
        Left = "left" | "start" | "-webkit-left" | "-webkit-auto",
        Right = "right" | "end" | "-webkit-right",
        Center = "center" | "-webkit-center",
        Justify = "justify",
    }
    TextTransform {
        None = "none",
        Uppercase = "uppercase",
        Lowercase = "lowercase",
        Capitalize = "capitalize",
    }
    TextOverflow {
        Clip = "clip",
        Ellipsis = "ellipsis",
    }
    WhiteSpace {
        Normal = "normal" | "wrap",
        NoWrap = "nowrap",
        Pre = "pre",
        PreWrap = "pre-wrap" | "break-spaces",
        PreLine = "pre-line",
    }
    ObjectFit {
        Fill = "fill",
        Contain = "contain",
        Cover = "cover",
        None = "none",
        ScaleDown = "scale-down",
    }
    PointerEvents {
        Auto = "auto" | "all" | "visible" | "painted" | "fill" | "stroke" | "visiblepainted",
        None = "none",
    }
    Visibility {
        Visible = "visible",
        Hidden = "hidden",
        Collapse = "collapse",
    }
    Cursor {
        Auto = "auto",
        Default = "default" | "context-menu",
        None = "none",
        Pointer = "pointer" | "hand",
        Text = "text" | "vertical-text",
        Crosshair = "crosshair" | "cell",
        Move = "move" | "all-scroll",
        Grab = "grab" | "-webkit-grab",
        Grabbing = "grabbing" | "-webkit-grabbing",
        NotAllowed = "not-allowed" | "no-drop",
        Wait = "wait",
        Progress = "progress",
        Help = "help",
        Copy = "copy" | "alias",
        ColResize = "col-resize" | "ew-resize" | "e-resize" | "w-resize",
        RowResize = "row-resize" | "ns-resize" | "n-resize" | "s-resize",
        NeswResize = "nesw-resize" | "ne-resize" | "sw-resize",
        NwseResize = "nwse-resize" | "nw-resize" | "se-resize",
        ZoomIn = "zoom-in",
        ZoomOut = "zoom-out",
    }
    BlendMode {
        Normal = "normal",
        Multiply = "multiply",
        Screen = "screen",
        Overlay = "overlay",
        Darken = "darken",
        Lighten = "lighten",
        ColorDodge = "color-dodge",
        ColorBurn = "color-burn",
        HardLight = "hard-light",
        SoftLight = "soft-light",
        Difference = "difference",
        Exclusion = "exclusion",
        Hue = "hue",
        Saturation = "saturation",
        Color = "color",
        Luminosity = "luminosity",
        PlusLighter = "plus-lighter",
    }
    MaskComposite {
        Add = "add" | "source-over",
        Subtract = "subtract" | "source-out",
        Intersect = "intersect" | "source-in",
        Exclude = "exclude" | "xor",
    }
    AnimationDirection {
        Normal = "normal",
        Reverse = "reverse",
        Alternate = "alternate",
        AlternateReverse = "alternate-reverse",
    }
    AnimationFill {
        None = "none",
        Forwards = "forwards",
        Backwards = "backwards",
        Both = "both",
    }
    AnimationPlayState {
        Running = "running",
        Paused = "paused",
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Length {
    #[default]
    Auto,
    Px(f32),
    Percent(f32),
    Calc {
        percent: f32,
        px: f32,
    },
    MinContent,
    MaxContent,
    FitContent,
}

impl Length {
    pub const ZERO: Self = Self::Px(0.0);

    pub fn resolve(self, basis: f32) -> Option<f32> {
        match self {
            Self::Px(px) => Some(px),
            Self::Percent(percent) => Some(basis * percent / 100.0),
            Self::Calc { percent, px } => Some(basis * percent / 100.0 + px),
            Self::Auto | Self::MinContent | Self::MaxContent | Self::FitContent => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sides<T> {
    pub top: T,
    pub right: T,
    pub bottom: T,
    pub left: T,
}

impl<T: Copy> Sides<T> {
    pub const fn all(value: T) -> Self {
        Self {
            top: value,
            right: value,
            bottom: value,
            left: value,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Corners<T> {
    pub top_left: T,
    pub top_right: T,
    pub bottom_right: T,
    pub bottom_left: T,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: Length,
    pub y: Length,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    Normal,
    Auto,
    Start,
    End,
    FlexStart,
    FlexEnd,
    Center,
    Baseline,
    Stretch,
    SpaceBetween,
    SpaceAround,
    SpaceEvenly,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GridLine {
    #[default]
    Auto,
    Line(i32),
    Span(u32),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GridPlacement {
    pub start: GridLine,
    pub end: GridLine,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TrackBreadth {
    Length(Length),
    Fr(f32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TrackSize {
    Breadth(TrackBreadth),
    MinMax(TrackBreadth, TrackBreadth),
    FitContent(Length),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RepeatCount {
    Times(u32),
    AutoFill,
    AutoFit,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Track {
    Size(TrackSize),
    Repeat(RepeatCount, Vec<TrackSize>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColorStop {
    pub color: Rgba,
    pub position: Option<Length>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RadialSize {
    ClosestSide,
    ClosestCorner,
    FarthestSide,
    FarthestCorner,
    Explicit(Length, Length),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Image {
    #[default]
    None,
    Url(Arc<str>),
    LinearGradient {
        angle: GradientAngle,
        stops: Vec<ColorStop>,
        repeating: bool,
    },
    RadialGradient {
        circle: bool,
        size: RadialSize,
        center: Point,
        stops: Vec<ColorStop>,
        repeating: bool,
    },
    ConicGradient {
        from: f32,
        center: Point,
        stops: Vec<ColorStop>,
        repeating: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GradientAngle {
    Degrees(f32),
    Corner { right: bool, bottom: bool },
}

impl GradientAngle {
    pub fn degrees(self, width: f32, height: f32) -> f32 {
        match self {
            Self::Degrees(degrees) => degrees,
            Self::Corner { right, bottom } => {
                let angle = height.atan2(width).to_degrees();
                match (right, bottom) {
                    (true, false) => angle,
                    (true, true) => 180.0 - angle,
                    (false, true) => 180.0 + angle,
                    (false, false) => 360.0 - angle,
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BackgroundSize {
    Cover,
    Contain,
    Size(Length, Length),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Repeat {
    #[default]
    Repeat,
    NoRepeat,
    Space,
    Round,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BackgroundRepeat {
    pub x: Repeat,
    pub y: Repeat,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BackgroundLayer<'a> {
    pub image: &'a Image,
    pub size: BackgroundSize,
    pub position: Point,
    pub repeat: BackgroundRepeat,
    pub clip: BackgroundClip,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaskLayer<'a> {
    pub image: &'a Image,
    pub size: BackgroundSize,
    pub position: Point,
    pub repeat: BackgroundRepeat,
    pub clip: BackgroundClip,
    pub composite: MaskComposite,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    pub x: f32,
    pub y: f32,
    pub blur: f32,
    pub spread: f32,
    pub color: Rgba,
    pub inset: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum LineHeight {
    #[default]
    Normal,
    Number(f32),
    Px(f32),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextDecoration {
    pub underline: bool,
    pub overline: bool,
    pub line_through: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TransformFunction {
    Translate(Length, Length),
    Scale(f32, f32),
    Rotate(f32),
    Skew(f32, f32),
    Matrix([f32; 6]),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Timing {
    Linear,
    CubicBezier(f32, f32, f32, f32),
    Steps { count: u32, start: bool },
}

impl Timing {
    pub const EASE: Self = Self::CubicBezier(0.25, 0.1, 0.25, 1.0);

    pub fn ease(self, t: f32) -> f32 {
        match self {
            Self::Linear => t,
            Self::Steps { count, start } => {
                let count = count as f32;
                (((t * count).floor() + f32::from(u8::from(start))) / count).clamp(0.0, 1.0)
            }
            Self::CubicBezier(..) if t <= 0.0 => 0.0,
            Self::CubicBezier(..) if t >= 1.0 => 1.0,
            Self::CubicBezier(x1, y1, x2, y2) => {
                let curve = |a: f32, b: f32, s: f32| {
                    let rest = 1.0 - s;
                    3.0 * rest * rest * s * a + 3.0 * rest * s * s * b + s * s * s
                };
                let (mut low, mut high) = (0.0, 1.0);
                for _ in 0..20 {
                    let middle = (low + high) / 2.0;
                    if curve(x1, x2, middle) < t {
                        low = middle;
                    } else {
                        high = middle;
                    }
                }
                curve(y1, y2, (low + high) / 2.0)
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Transition {
    pub property: Arc<str>,
    pub duration: f32,
    pub delay: f32,
    pub timing: Timing,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Content {
    #[default]
    Normal,
    None,
    Text(Arc<str>),
    Image(Arc<str>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FilterFunction {
    Blur(f32),
    Brightness(f32),
    Saturate(f32),
    Contrast(f32),
    Grayscale(f32),
    Sepia(f32),
    Invert(f32),
    HueRotate(f32),
    Opacity(f32),
    DropShadow(Shadow),
}

impl FilterFunction {
    pub(crate) fn clamped(self) -> Self {
        match self {
            Self::Blur(value) => Self::Blur(value.max(0.0)),
            Self::Brightness(value) => Self::Brightness(value.max(0.0)),
            Self::Saturate(value) => Self::Saturate(value.max(0.0)),
            Self::Contrast(value) => Self::Contrast(value.max(0.0)),
            Self::Grayscale(value) => Self::Grayscale(value.clamp(0.0, 1.0)),
            Self::Sepia(value) => Self::Sepia(value.clamp(0.0, 1.0)),
            Self::Invert(value) => Self::Invert(value.clamp(0.0, 1.0)),
            Self::Opacity(value) => Self::Opacity(value.clamp(0.0, 1.0)),
            Self::HueRotate(_) | Self::DropShadow(_) => self,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ShapeRadius {
    ClosestSide,
    FarthestSide,
    Length(Length),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum ClipPath {
    #[default]
    None,
    Inset {
        sides: Sides<Length>,
        radius: Corners<Length>,
    },
    Circle {
        radius: ShapeRadius,
        center: Point,
    },
    Ellipse {
        x: ShapeRadius,
        y: ShapeRadius,
        center: Point,
    },
    Polygon {
        even_odd: bool,
        points: Vec<Point>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Animation {
    pub name: Arc<str>,
    pub duration: f32,
    pub delay: f32,
    pub timing: Timing,
    pub iterations: f32,
    pub direction: AnimationDirection,
    pub fill: AnimationFill,
    pub play_state: AnimationPlayState,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Effects {
    pub filter: Vec<FilterFunction>,
    pub backdrop_filter: Vec<FilterFunction>,
    pub mix_blend_mode: BlendMode,
    pub clip_path: ClipPath,
    pub mask_image: Vec<Image>,
    pub mask_size: Vec<BackgroundSize>,
    pub mask_position_x: Vec<Length>,
    pub mask_position_y: Vec<Length>,
    pub mask_repeat: Vec<BackgroundRepeat>,
    pub mask_clip: Vec<BackgroundClip>,
    pub mask_composite: Vec<MaskComposite>,
    pub animation_name: Vec<Arc<str>>,
    pub animation_duration: Vec<f32>,
    pub animation_delay: Vec<f32>,
    pub animation_timing: Vec<Timing>,
    pub animation_iterations: Vec<f32>,
    pub animation_direction: Vec<AnimationDirection>,
    pub animation_fill: Vec<AnimationFill>,
    pub animation_play_state: Vec<AnimationPlayState>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shared<T>(Arc<T>);

impl<T> Deref for Shared<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T: Clone> DerefMut for Shared<T> {
    fn deref_mut(&mut self) -> &mut T {
        Arc::make_mut(&mut self.0)
    }
}

#[derive(Debug, Default)]
pub(crate) struct Variables {
    pub values: FxHashMap<Arc<str>, Option<Arc<str>>>,
    pub parent: Option<Arc<Variables>>,
}

impl Variables {
    pub fn get(&self, name: &str) -> Option<&Arc<str>> {
        let mut scope = self;
        loop {
            if let Some(value) = scope.values.get(name) {
                return value.as_ref();
            }
            scope = scope.parent.as_deref()?;
        }
    }
}

#[derive(Clone, Debug)]
pub struct ComputedStyle {
    pub display: Display,
    pub position: Position,
    pub inset: Sides<Length>,
    pub width: Length,
    pub height: Length,
    pub min_width: Length,
    pub min_height: Length,
    pub max_width: Length,
    pub max_height: Length,
    pub aspect_ratio: Option<f32>,
    pub margin: Sides<Length>,
    pub padding: Sides<Length>,
    pub box_sizing: BoxSizing,
    pub overflow_x: Overflow,
    pub overflow_y: Overflow,
    pub z_index: Option<i32>,
    pub flex_direction: FlexDirection,
    pub flex_wrap: FlexWrap,
    pub flex_grow: f32,
    pub flex_shrink: f32,
    pub flex_basis: Length,
    pub order: i32,
    pub align_items: Align,
    pub align_content: Align,
    pub align_self: Align,
    pub justify_items: Align,
    pub justify_content: Align,
    pub justify_self: Align,
    pub row_gap: Length,
    pub column_gap: Length,
    pub grid_template_columns: Vec<Track>,
    pub grid_template_rows: Vec<Track>,
    pub grid_auto_flow: GridAutoFlow,
    pub grid_column: GridPlacement,
    pub grid_row: GridPlacement,
    pub background_color: Rgba,
    pub background_image: Vec<Image>,
    pub background_size: Vec<BackgroundSize>,
    pub background_position_x: Vec<Length>,
    pub background_position_y: Vec<Length>,
    pub background_repeat: Vec<BackgroundRepeat>,
    pub background_clip: Vec<BackgroundClip>,
    pub border_width: Sides<f32>,
    pub border_color: Sides<Rgba>,
    pub border_style: Sides<LineStyle>,
    pub border_radius: Corners<Length>,
    pub outline_width: f32,
    pub outline_style: LineStyle,
    pub outline_color: Rgba,
    pub outline_offset: f32,
    pub box_shadow: Vec<Shadow>,
    pub opacity: f32,
    pub effects: Shared<Effects>,
    pub visibility: Visibility,
    pub pointer_events: PointerEvents,
    pub cursor: Cursor,
    pub color: Rgba,
    pub font_family: Arc<[Arc<str>]>,
    pub font_size: f32,
    pub font_weight: f32,
    pub font_style: FontStyle,
    pub line_height: LineHeight,
    pub letter_spacing: f32,
    pub text_align: TextAlign,
    pub text_transform: TextTransform,
    pub text_decoration: TextDecoration,
    pub text_decoration_color: Rgba,
    pub text_overflow: TextOverflow,
    pub text_shadow: Vec<Shadow>,
    pub white_space: WhiteSpace,
    pub line_clamp: Option<u32>,
    pub object_fit: ObjectFit,
    pub object_position: Point,
    pub transform: Vec<TransformFunction>,
    pub transform_origin: Point,
    pub translate: Point,
    pub scale: (f32, f32),
    pub rotate: f32,
    pub transition_property: Vec<Arc<str>>,
    pub transition_duration: Vec<f32>,
    pub transition_delay: Vec<f32>,
    pub transition_timing: Vec<Timing>,
    pub content: Content,
    pub(crate) root_font_size: f32,
    pub(crate) variables: Arc<Variables>,
}

impl Default for ComputedStyle {
    fn default() -> Self {
        let zero = Point {
            x: Length::ZERO,
            y: Length::ZERO,
        };
        let center = Point {
            x: Length::Percent(50.0),
            y: Length::Percent(50.0),
        };
        Self {
            display: Display::Inline,
            position: Position::Static,
            inset: Sides::all(Length::Auto),
            width: Length::Auto,
            height: Length::Auto,
            min_width: Length::Auto,
            min_height: Length::Auto,
            max_width: Length::Auto,
            max_height: Length::Auto,
            aspect_ratio: None,
            margin: Sides::all(Length::ZERO),
            padding: Sides::all(Length::ZERO),
            box_sizing: BoxSizing::ContentBox,
            overflow_x: Overflow::Visible,
            overflow_y: Overflow::Visible,
            z_index: None,
            flex_direction: FlexDirection::Row,
            flex_wrap: FlexWrap::NoWrap,
            flex_grow: 0.0,
            flex_shrink: 1.0,
            flex_basis: Length::Auto,
            order: 0,
            align_items: Align::Normal,
            align_content: Align::Normal,
            align_self: Align::Auto,
            justify_items: Align::Normal,
            justify_content: Align::Normal,
            justify_self: Align::Auto,
            row_gap: Length::ZERO,
            column_gap: Length::ZERO,
            grid_template_columns: Vec::new(),
            grid_template_rows: Vec::new(),
            grid_auto_flow: GridAutoFlow::Row,
            grid_column: GridPlacement::default(),
            grid_row: GridPlacement::default(),
            background_color: Rgba::TRANSPARENT,
            background_image: Vec::new(),
            background_size: Vec::new(),
            background_position_x: Vec::new(),
            background_position_y: Vec::new(),
            background_repeat: Vec::new(),
            background_clip: Vec::new(),
            border_width: Sides::all(3.0),
            border_color: Sides::all(Rgba::BLACK),
            border_style: Sides::all(LineStyle::None),
            border_radius: Corners {
                top_left: Length::ZERO,
                top_right: Length::ZERO,
                bottom_right: Length::ZERO,
                bottom_left: Length::ZERO,
            },
            outline_width: 3.0,
            outline_style: LineStyle::None,
            outline_color: Rgba::BLACK,
            outline_offset: 0.0,
            box_shadow: Vec::new(),
            opacity: 1.0,
            effects: Shared::default(),
            visibility: Visibility::Visible,
            pointer_events: PointerEvents::Auto,
            cursor: Cursor::Auto,
            color: Rgba::BLACK,
            font_family: Arc::new([]),
            font_size: 16.0,
            font_weight: 400.0,
            font_style: FontStyle::Normal,
            line_height: LineHeight::Normal,
            letter_spacing: 0.0,
            text_align: TextAlign::Left,
            text_transform: TextTransform::None,
            text_decoration: TextDecoration::default(),
            text_decoration_color: Rgba::BLACK,
            text_overflow: TextOverflow::Clip,
            text_shadow: Vec::new(),
            white_space: WhiteSpace::Normal,
            line_clamp: None,
            object_fit: ObjectFit::Fill,
            object_position: center,
            transform: Vec::new(),
            transform_origin: center,
            translate: zero,
            scale: (1.0, 1.0),
            rotate: 0.0,
            transition_property: Vec::new(),
            transition_duration: Vec::new(),
            transition_delay: Vec::new(),
            transition_timing: Vec::new(),
            content: Content::Normal,
            root_font_size: 16.0,
            variables: Arc::default(),
        }
    }
}

fn cycle<T: Copy>(values: &[T], index: usize, default: T) -> T {
    match values.len() {
        0 => default,
        length => values[index % length],
    }
}

impl ComputedStyle {
    pub fn var(&self, name: &str) -> Option<&str> {
        self.variables.get(name).map(|value| &**value)
    }

    pub fn variables(&self) -> BTreeMap<&str, &str> {
        let mut scopes = vec![&*self.variables];
        while let Some(parent) = scopes.last().and_then(|scope| scope.parent.as_deref()) {
            scopes.push(parent);
        }
        let mut all = BTreeMap::new();
        for (name, value) in scopes.iter().rev().flat_map(|scope| &scope.values) {
            match value {
                Some(value) => all.insert(&**name, &**value),
                None => all.remove(&**name),
            };
        }
        all
    }

    pub fn background_layers(&self) -> impl Iterator<Item = BackgroundLayer<'_>> {
        self.background_image
            .iter()
            .enumerate()
            .filter(|(_, image)| **image != Image::None)
            .map(|(index, image)| BackgroundLayer {
                image,
                size: cycle(
                    &self.background_size,
                    index,
                    BackgroundSize::Size(Length::Auto, Length::Auto),
                ),
                position: Point {
                    x: cycle(&self.background_position_x, index, Length::ZERO),
                    y: cycle(&self.background_position_y, index, Length::ZERO),
                },
                repeat: cycle(&self.background_repeat, index, BackgroundRepeat::default()),
                clip: cycle(&self.background_clip, index, BackgroundClip::BorderBox),
            })
    }

    pub fn mask_layers(&self) -> impl Iterator<Item = MaskLayer<'_>> {
        let effects = &*self.effects;
        effects
            .mask_image
            .iter()
            .enumerate()
            .filter(|(_, image)| **image != Image::None)
            .map(|(index, image)| MaskLayer {
                image,
                size: cycle(
                    &effects.mask_size,
                    index,
                    BackgroundSize::Size(Length::Auto, Length::Auto),
                ),
                position: Point {
                    x: cycle(&effects.mask_position_x, index, Length::ZERO),
                    y: cycle(&effects.mask_position_y, index, Length::ZERO),
                },
                repeat: cycle(&effects.mask_repeat, index, BackgroundRepeat::default()),
                clip: cycle(&effects.mask_clip, index, BackgroundClip::BorderBox),
                composite: cycle(&effects.mask_composite, index, MaskComposite::Add),
            })
    }

    pub fn animations(&self) -> impl Iterator<Item = Animation> {
        let effects = &*self.effects;
        effects
            .animation_name
            .iter()
            .enumerate()
            .filter(|(_, name)| &***name != "none")
            .map(|(index, name)| Animation {
                name: name.clone(),
                duration: cycle(&effects.animation_duration, index, 0.0),
                delay: cycle(&effects.animation_delay, index, 0.0),
                timing: cycle(&effects.animation_timing, index, Timing::EASE),
                iterations: cycle(&effects.animation_iterations, index, 1.0),
                direction: cycle(&effects.animation_direction, index, AnimationDirection::Normal),
                fill: cycle(&effects.animation_fill, index, AnimationFill::None),
                play_state: cycle(&effects.animation_play_state, index, AnimationPlayState::Running),
            })
    }

    pub fn transitions(&self) -> Vec<Transition> {
        let all = [Arc::from("all")];
        let properties = if self.transition_property.is_empty() {
            &all[..]
        } else {
            &self.transition_property
        };
        properties
            .iter()
            .enumerate()
            .map(|(index, property)| Transition {
                property: property.clone(),
                duration: cycle(&self.transition_duration, index, 0.0),
                delay: cycle(&self.transition_delay, index, 0.0),
                timing: cycle(&self.transition_timing, index, Timing::EASE),
            })
            .filter(|transition| &*transition.property != "none" && transition.duration + transition.delay > 0.0)
            .collect()
    }
}
