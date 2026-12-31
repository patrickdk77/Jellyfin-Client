//! What a theme paints behind something: a color and any number of gradients and pictures on it. gpui draws a gradient of
//! two colors by itself, everything else becomes one SVG that is drawn into a picture once.

use super::color::{over, with_alpha};
use base64::Engine;
use jfc_css::{
    self as css, BackgroundClip, BackgroundRepeat, BackgroundSize, ColorStop, FilterFunction, Image, Length, Point,
    RadialSize, Repeat, Rgba, Sides,
};
use std::{fmt::Write, sync::Arc};

#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub image: Image,
    pub size: BackgroundSize,
    pub position: Point,
    pub repeat: BackgroundRepeat,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ground {
    pub color: Rgba,
    /// From the front to the back, as in a style sheet.
    pub layers: Vec<Layer>,
}

/// A picture that a theme loads.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub kind: &'static str,
    pub bytes: Arc<[u8]>,
    /// Its own size in pixels.
    pub size: (f32, f32),
}

/// With more layers or more colors in one of them a part only has its color. They are worked out for many points of every
/// part while the window waits.
const MOST_LAYERS: usize = 16;
const MOST_COLORS: usize = 64;

/// Where a gradient has which color, from 0 to 1.
type Stops = Vec<(f32, Rgba)>;

impl Ground {
    pub fn of(style: &css::ComputedStyle) -> Self {
        let is_short = |image: &Image| match image {
            Image::LinearGradient { stops, .. }
            | Image::RadialGradient { stops, .. }
            | Image::ConicGradient { stops, .. } => stops.len() <= MOST_COLORS,
            _ => true,
        };
        let is_simple = style.background_layers().count() <= MOST_LAYERS && style.background_image.iter().all(is_short);
        let layers = style
            .background_layers()
            .filter(|layer| is_simple && layer.clip != BackgroundClip::Text);
        let has_words_in_it = style.background_clip.contains(&BackgroundClip::Text);
        Self {
            color: if has_words_in_it {
                Rgba::TRANSPARENT
            } else {
                style.background_color
            },
            layers: layers
                .map(|layer| Layer {
                    image: layer.image.clone(),
                    size: layer.size,
                    position: layer.position,
                    repeat: layer.repeat,
                })
                .collect(),
        }
    }

    pub fn solid(color: Rgba) -> Self {
        Self {
            color,
            layers: Vec::new(),
        }
    }

    pub fn is_clear(&self) -> bool {
        self.color.a == 0. && self.layers.is_empty()
    }

    /// The addresses of the pictures in it.
    pub fn links(&self) -> impl Iterator<Item = &Arc<str>> {
        self.layers.iter().filter_map(|layer| match &layer.image {
            Image::Url(link) => Some(link),
            _ => None,
        })
    }

    /// Whether it only has wide gradients, which look the same if they are drawn small and stretched.
    fn is_smooth(&self) -> bool {
        self.layers.iter().all(|layer| {
            let stops = match &layer.image {
                Image::LinearGradient {
                    stops,
                    repeating: false,
                    ..
                }
                | Image::RadialGradient {
                    stops,
                    repeating: false,
                    ..
                } => stops,
                Image::None => return true,
                _ => return false,
            };
            let places = positions(stops, 1000.);
            let is_whole = !matches!(layer.size, BackgroundSize::Size(w, h) if w != Length::Auto || h != Length::Auto);
            is_whole
                && places
                    .windows(2)
                    .all(|pair| pair[1].0 - pair[0].0 > 0.05 || pair[0].1 == pair[1].1)
        })
    }

    /// The gradient, if it is all there is and gpui can draw it: its angle and its two colors with their places.
    pub fn plain_gradient(&self) -> Option<(f32, [(f32, Rgba); 2])> {
        let [layer] = self.layers.as_slice() else { return None };
        let Image::LinearGradient {
            angle,
            stops,
            repeating: false,
        } = &layer.image
        else {
            return None;
        };
        if self.color.a > 0. || layer.size != BackgroundSize::Size(Length::Auto, Length::Auto) {
            return None;
        }
        let stops = positions(stops, 100.);
        let [first, last] = stops.as_slice() else { return None };
        Some((angle.degrees(1., 1.), [*first, *last]))
    }

    /// The color at a point of a box, over what is `below`. Pictures do not count, nobody knows them here.
    pub fn at(&self, x: f32, y: f32, width: f32, height: f32, below: Rgba) -> Rgba {
        let color = over(self.color, below);
        self.layers
            .iter()
            .rev()
            .fold(color, |color, layer| over(layer.at(x, y, width, height), color))
    }

    /// The color that the whole box has at a distance.
    pub fn middle(&self, width: f32, height: f32, below: Rgba) -> Rgba {
        if self.layers.is_empty() {
            return over(self.color, below);
        }
        let mut sum = Rgba::TRANSPARENT;
        for (x, y) in spots() {
            let color = self.at(x * width, y * height, width, height, below);
            sum = Rgba::new(sum.r + color.r, sum.g + color.g, sum.b + color.b, sum.a + color.a);
        }
        let count = spots().count() as f32;
        Rgba::new(sum.r / count, sum.g / count, sum.b / count, sum.a / count)
    }
}

/// Points all over a box, as parts of its width and its height.
pub fn spots() -> impl Iterator<Item = (f32, f32)> {
    (0..63).map(|n| ((n % 9) as f32 / 8.8 + 0.045, (n / 9) as f32 / 6.6 + 0.045))
}

/// Gives every color a place.
fn positions(stops: &[ColorStop], length: f32) -> Stops {
    let mut places: Vec<Option<f32>> = stops
        .iter()
        .map(|stop| {
            stop.position
                .and_then(|place| place.resolve(length))
                .map(|place| place / length.max(0.001))
        })
        .collect();
    let (Some(first), Some(last)) = (places.first().copied(), places.last().copied()) else {
        return Vec::new();
    };
    places[0] = Some(first.unwrap_or(0.));
    let end = places.len() - 1;
    places[end] = Some(last.unwrap_or(1.));
    let mut before: f32 = f32::MIN;
    for place in places.iter_mut().flatten() {
        *place = place.max(before);
        before = *place;
    }
    let mut at = 0;
    while at < places.len() {
        let next = (at + 1..places.len()).find(|n| places[*n].is_some());
        if let (Some(next), Some(from)) = (next, places[at]) {
            let to = places[next].unwrap_or(from);
            for (n, place) in places.iter_mut().enumerate().take(next).skip(at + 1) {
                *place = Some(from + (to - from) * (n - at) as f32 / (next - at) as f32);
            }
            at = next;
        } else {
            break;
        }
    }
    stops
        .iter()
        .zip(places)
        .map(|(stop, place)| (place.unwrap_or(1.), stop.color))
        .collect()
}

/// A browser weighs every color by its opacity on the way to the next one.
fn between(from: Rgba, to: Rgba, share: f32) -> Rgba {
    let a = from.a + (to.a - from.a) * share;
    if a <= 0. {
        return with_alpha(if share < 0.5 { from } else { to }, 0.);
    }
    let channel = |from_: f32, to_: f32| (from_ * from.a * (1. - share) + to_ * to.a * share) / a;
    Rgba::new(channel(from.r, to.r), channel(from.g, to.g), channel(from.b, to.b), a)
}

fn color_at(stops: &Stops, at: f32, repeating: bool) -> Rgba {
    let (Some(first), Some(last)) = (stops.first(), stops.last()) else {
        return Rgba::TRANSPARENT;
    };
    let length = last.0 - first.0;
    let at = if repeating && length > 0. {
        first.0 + (at - first.0).rem_euclid(length)
    } else {
        at
    };
    if at <= first.0 {
        return first.1;
    }
    for pair in stops.windows(2) {
        if at < pair[1].0 {
            return between(
                pair[0].1,
                pair[1].1,
                (at - pair[0].0) / (pair[1].0 - pair[0].0).max(0.0001),
            );
        }
    }
    last.1
}

/// The start and the end of a linear gradient.
fn line(degrees: f32, width: f32, height: f32) -> ((f32, f32), (f32, f32), f32) {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let length = (width * sin).abs() + (height * cos).abs();
    let (x, y) = (sin * length / 2., -cos * length / 2.);
    let (cx, cy) = (width / 2., height / 2.);
    ((cx - x, cy - y), (cx + x, cy + y), length)
}

/// The middle and the two radii of a radial gradient.
fn ellipse(circle: bool, size: RadialSize, center: Point, width: f32, height: f32) -> (f32, f32, f32, f32) {
    let (cx, cy) = (
        center.x.resolve(width).unwrap_or(0.),
        center.y.resolve(height).unwrap_or(0.),
    );
    let (left, right, top, bottom) = (cx.abs(), (width - cx).abs(), cy.abs(), (height - cy).abs());
    let (near, far) = ((left.min(right), top.min(bottom)), (left.max(right), top.max(bottom)));
    let root = std::f32::consts::SQRT_2;
    let (rx, ry) = match (size, circle) {
        (RadialSize::ClosestSide, true) => (near.0.min(near.1), near.0.min(near.1)),
        (RadialSize::FarthestSide, true) => (far.0.max(far.1), far.0.max(far.1)),
        (RadialSize::ClosestCorner, true) => (near.0.hypot(near.1), near.0.hypot(near.1)),
        (RadialSize::FarthestCorner, true) => (far.0.hypot(far.1), far.0.hypot(far.1)),
        (RadialSize::ClosestSide, false) => near,
        (RadialSize::FarthestSide, false) => far,
        (RadialSize::ClosestCorner, false) => (near.0 * root, near.1 * root),
        (RadialSize::FarthestCorner, false) => (far.0 * root, far.1 * root),
        (RadialSize::Explicit(x, y), _) => (x.resolve(width).unwrap_or(0.), y.resolve(height).unwrap_or(0.)),
    };
    (cx, cy, rx.max(0.01), ry.max(0.01))
}

impl Layer {
    /// The size and the first place of one tile. `own` is the size of a picture.
    fn tile(&self, width: f32, height: f32, own: Option<(f32, f32)>) -> (f32, f32, f32, f32) {
        let ratio = own.map(|(w, h)| w / h.max(0.01));
        let (w, h) = match self.size {
            BackgroundSize::Cover | BackgroundSize::Contain => match ratio {
                Some(ratio) if (width / height.max(0.01) > ratio) == (self.size == BackgroundSize::Cover) => {
                    (width, width / ratio)
                }
                Some(ratio) => (height * ratio, height),
                None => (width, height),
            },
            BackgroundSize::Size(w, h) => match (w.resolve(width), h.resolve(height), own) {
                (Some(w), Some(h), _) => (w, h),
                (Some(w), None, _) => (w, ratio.map_or(height, |ratio| w / ratio)),
                (None, Some(h), _) => (ratio.map_or(width, |ratio| h * ratio), h),
                (None, None, Some(own)) => own,
                (None, None, None) => (width, height),
            },
        };
        let x = self.position.x.resolve(width - w).unwrap_or(0.);
        let y = self.position.y.resolve(height - h).unwrap_or(0.);
        (x, y, w, h)
    }

    fn at(&self, x: f32, y: f32, width: f32, height: f32) -> Rgba {
        let (left, top, w, h) = self.tile(width, height, None);
        if w <= 0. || h <= 0. {
            return Rgba::TRANSPARENT;
        }
        let (mut x, mut y) = (x - left, y - top);
        for (at, size, repeat) in [(&mut x, w, self.repeat.x), (&mut y, h, self.repeat.y)] {
            if repeat != Repeat::NoRepeat {
                *at = at.rem_euclid(size);
            } else if !(0. ..=size).contains(&*at) {
                return Rgba::TRANSPARENT;
            }
        }
        match &self.image {
            Image::LinearGradient {
                angle,
                stops,
                repeating,
            } => {
                let ((x1, y1), (x2, y2), length) = line(angle.degrees(w, h), w, h);
                let length = length.max(0.01);
                let share = ((x - x1) * (x2 - x1) + (y - y1) * (y2 - y1)) / (length * length);
                color_at(&positions(stops, length), share, *repeating)
            }
            Image::RadialGradient {
                circle,
                size,
                center,
                stops,
                repeating,
            } => {
                let (cx, cy, rx, ry) = ellipse(*circle, *size, *center, w, h);
                color_at(&positions(stops, rx), ((x - cx) / rx).hypot((y - cy) / ry), *repeating)
            }
            Image::ConicGradient {
                from,
                center,
                stops,
                repeating,
            } => {
                let (cx, cy) = (center.x.resolve(w).unwrap_or(0.), center.y.resolve(h).unwrap_or(0.));
                let angle = (x - cx).atan2(cy - y).to_degrees() - from;
                color_at(&positions(stops, 360.), angle.rem_euclid(360.) / 360., *repeating)
            }
            Image::None | Image::Url(_) => Rgba::TRANSPARENT,
        }
    }
}

/// An element that covers the page or a piece of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Plate {
    pub ground: Ground,
    pub opacity: f32,
    /// How far its picture is blurred.
    pub blur: f32,
    /// How far it is from the edges of the window.
    pub inset: Sides<Length>,
    pub size: (Length, Length),
}

impl Plate {
    /// One color for the whole page.
    pub fn solid(color: Rgba) -> Self {
        Self {
            ground: Ground::solid(color),
            opacity: 1.,
            blur: 0.,
            inset: Sides::all(Length::ZERO),
            size: Default::default(),
        }
    }

    pub fn new(ground: Ground, style: &css::ComputedStyle, is_placed: bool) -> Self {
        let blur = style.effects.filter.iter().map(|filter| match filter {
            FilterFunction::Blur(radius) => *radius,
            _ => 0.,
        });
        let faint = style.effects.filter.iter().map(|filter| match filter {
            FilterFunction::Opacity(opacity) => *opacity,
            _ => 1.,
        });
        let is_placed = is_placed && matches!(style.position, css::Position::Absolute | css::Position::Fixed);
        Self {
            ground,
            opacity: style.opacity * faint.product::<f32>(),
            blur: blur.sum(),
            inset: if is_placed {
                style.inset
            } else {
                Sides::all(Length::ZERO)
            },
            size: if is_placed {
                (style.width, style.height)
            } else {
                (Length::Auto, Length::Auto)
            },
        }
    }

    /// Its place in a window of this size.
    pub fn bounds(&self, width: f32, height: f32) -> (f32, f32, f32, f32) {
        let span = |from: Length, to: Length, size: Length, whole: f32| {
            let (from, to) = (from.resolve(whole), to.resolve(whole));
            match (from, to, size.resolve(whole)) {
                (Some(from), _, Some(size)) => (from, size),
                (None, Some(to), Some(size)) => (whole - to - size, size),
                (None, None, Some(size)) => (0., size),
                (from, to, None) => (from.unwrap_or(0.), whole - from.unwrap_or(0.) - to.unwrap_or(0.)),
            }
        };
        let (x, w) = span(self.inset.left, self.inset.right, self.size.0, width);
        let (y, h) = span(self.inset.top, self.inset.bottom, self.size.1, height);
        (x, y, w.max(0.), h.max(0.))
    }

    /// Its color at a point of the window.
    pub fn at(&self, x: f32, y: f32, width: f32, height: f32) -> Rgba {
        let (left, top, w, h) = self.bounds(width, height);
        if x < left || y < top || x > left + w || y > top + h {
            return Rgba::TRANSPARENT;
        }
        let color = self.ground.at(x - left, y - top, w, h, Rgba::TRANSPARENT);
        with_alpha(color, color.a * self.opacity)
    }
}

/// How much smaller a pile of plates can be drawn and still look the same.
pub fn detail(plates: &[Plate]) -> f32 {
    let whole = (Length::Auto, Length::Auto);
    let is_smooth = |plate: &Plate| plate.ground.is_smooth() && plate.blur == 0. && plate.size == whole;
    if plates.iter().all(is_smooth) { 0.25 } else { 1. }
}

/// The color of a pile of plates at a point.
pub fn at(plates: &[Plate], x: f32, y: f32, width: f32, height: f32, below: Rgba) -> Rgba {
    plates
        .iter()
        .fold(below, |color, plate| over(plate.at(x, y, width, height), color))
}

fn paint(color: Rgba) -> String {
    let [r, g, b] = [color.r, color.g, color.b].map(|channel| (channel.clamp(0., 1.) * 255.).round() as u8);
    format!("rgb({r},{g},{b})")
}

/// The stops of an SVG, which knows no weight by opacity: where that would show it gets some more colors.
fn write_stops(out: &mut String, stops: &Stops, first: f32, length: f32) {
    let mut stop = |place: f32, color: Rgba| {
        let offset = if length > 0. { (place - first) / length } else { 0. };
        let _ = write!(
            out,
            r#"<stop offset="{:.5}" stop-color="{}" stop-opacity="{:.4}"/>"#,
            offset.clamp(0., 1.),
            paint(color),
            color.a
        );
    };
    for (n, &(place, color)) in stops.iter().enumerate() {
        stop(place, color);
        let Some(&(next, to)) = stops.get(n + 1) else { continue };
        let is_even = color.a == to.a || with_alpha(color, 0.) == with_alpha(to, 0.);
        if next > place && !is_even {
            let count = if color.a == 0. || to.a == 0. { 2 } else { 8 };
            for step in 0..=count {
                let share = (step as f32 / count as f32).clamp(0.001, 0.999);
                stop(place + (next - place) * share, between(color, to, share));
            }
        }
    }
}

/// Writes gradients, tiles and pictures into one SVG.
struct Drawing<'a> {
    defs: String,
    body: String,
    count: usize,
    picture: &'a dyn Fn(&str) -> Option<Picture>,
}

impl Drawing<'_> {
    fn id(&mut self) -> usize {
        self.count += 1;
        self.count
    }

    fn rect(&mut self, (x, y, w, h): (f32, f32, f32, f32), fill: &str, opacity: f32) {
        let _ = write!(
            self.body,
            r#"<rect x="{x:.2}" y="{y:.2}" width="{w:.2}" height="{h:.2}" fill="{fill}" fill-opacity="{opacity:.4}"/>"#
        );
    }

    /// The gradient of a tile that starts at `x` and `y`, as the name of its fill.
    fn gradient(&mut self, image: &Image, x: f32, y: f32, w: f32, h: f32) -> Option<String> {
        let id = self.id();
        let mut stops_ = String::new();
        let head = match image {
            Image::LinearGradient {
                angle,
                stops,
                repeating,
            } => {
                let (from, to, length) = line(angle.degrees(w, h), w, h);
                let stops = positions(stops, length);
                let (first, last) = if *repeating {
                    (stops.first()?.0, stops.last()?.0)
                } else {
                    ends(&stops)
                };
                write_stops(&mut stops_, &stops, first, last - first);
                let along = |share: f32| {
                    (
                        x + from.0 + (to.0 - from.0) * share,
                        y + from.1 + (to.1 - from.1) * share,
                    )
                };
                let ((x1, y1), (x2, y2)) = (along(first), along(last));
                let spread = if *repeating { "repeat" } else { "pad" };
                format!(
                    r#"linearGradient id="g{id}" gradientUnits="userSpaceOnUse" x1="{x1:.3}" y1="{y1:.3}" x2="{x2:.3}" y2="{y2:.3}" spreadMethod="{spread}""#
                )
            }
            Image::RadialGradient {
                circle,
                size,
                center,
                stops,
                repeating,
            } => {
                let (cx, cy, rx, ry) = ellipse(*circle, *size, *center, w, h);
                let stops = positions(stops, rx);
                let last = stops.last()?.0.max(0.0001);
                write_stops(&mut stops_, &stops, 0., last);
                let spread = if *repeating { "repeat" } else { "pad" };
                format!(
                    r#"radialGradient id="g{id}" gradientUnits="userSpaceOnUse" cx="0" cy="0" r="1" gradientTransform="translate({:.3} {:.3}) scale({:.3} {:.3})" spreadMethod="{spread}""#,
                    x + cx,
                    y + cy,
                    rx * last,
                    ry * last
                )
            }
            _ => return None,
        };
        let kind = head.split(' ').next()?;
        let _ = write!(self.defs, "<{head}>{stops_}</{kind}>");
        Some(format!("url(#g{id})"))
    }

    /// One tile of a layer at its place.
    fn tile(&mut self, layer: &Layer, picture: Option<&Picture>, (x, y, w, h): (f32, f32, f32, f32)) {
        match (&layer.image, picture) {
            (Image::Url(_), Some(picture)) => {
                let bytes = base64::engine::general_purpose::STANDARD.encode(&picture.bytes);
                let _ = write!(
                    self.body,
                    r#"<image x="{x:.2}" y="{y:.2}" width="{w:.2}" height="{h:.2}" preserveAspectRatio="none" href="data:{};base64,{bytes}"/>"#,
                    picture.kind
                );
            }
            (
                Image::ConicGradient {
                    from, center, stops, ..
                },
                _,
            ) => {
                let (cx, cy) = (
                    x + center.x.resolve(w).unwrap_or(0.),
                    y + center.y.resolve(h).unwrap_or(0.),
                );
                let stops = positions(stops, 360.);
                let far = w.hypot(h);
                let clip = self.id();
                let _ = write!(
                    self.defs,
                    r#"<clipPath id="c{clip}"><rect x="{x:.2}" y="{y:.2}" width="{w:.2}" height="{h:.2}"/></clipPath>"#
                );
                let _ = write!(self.body, r#"<g clip-path="url(#c{clip})">"#);
                const PARTS: usize = 120;
                for n in 0..PARTS {
                    let color = color_at(&stops, (n as f32 + 0.5) / PARTS as f32, false);
                    let point = |n: f32| {
                        let (sin, cos) = (from + n * 360. / PARTS as f32).to_radians().sin_cos();
                        (cx + sin * far, cy - cos * far)
                    };
                    let ((x1, y1), (x2, y2)) = (point(n as f32), point(n as f32 + 1.1));
                    let _ = write!(
                        self.body,
                        r#"<path d="M{cx:.2} {cy:.2}L{x1:.2} {y1:.2}L{x2:.2} {y2:.2}Z" fill="{}" fill-opacity="{:.4}"/>"#,
                        paint(color),
                        color.a
                    );
                }
                self.body.push_str("</g>");
            }
            _ => {
                if let Some(fill) = self.gradient(&layer.image, x, y, w, h) {
                    self.rect((x, y, w, h), &fill, 1.);
                }
            }
        }
    }

    fn layer(&mut self, layer: &Layer, (x, y, w, h): (f32, f32, f32, f32)) {
        let picture = match &layer.image {
            Image::Url(link) => match (self.picture)(link) {
                Some(picture) => Some(picture),
                None => return,
            },
            _ => None,
        };
        let (left, top, tw, th) = layer.tile(w, h, picture.as_ref().map(|picture| picture.size));
        if tw <= 0.01 || th <= 0.01 {
            return;
        }
        let count = |from: f32, size: f32, whole: f32, repeat: Repeat| {
            if repeat == Repeat::NoRepeat {
                (0, 1)
            } else {
                ((-from / size).floor() as i32, ((whole - from) / size).ceil() as i32)
            }
        };
        let across = count(left, tw, w, layer.repeat.x);
        let down = count(top, th, h, layer.repeat.y);
        let tiles = (across.1 - across.0).max(0) as i64 * (down.1 - down.0).max(0) as i64;
        let clip = self.id();
        let _ = write!(
            self.defs,
            r#"<clipPath id="c{clip}"><rect x="{x:.2}" y="{y:.2}" width="{w:.2}" height="{h:.2}"/></clipPath>"#
        );
        let _ = write!(self.body, r#"<g clip-path="url(#c{clip})">"#);
        if tiles <= 4 {
            for row in down.0..down.1 {
                for column in across.0..across.1 {
                    let place = (x + left + column as f32 * tw, y + top + row as f32 * th, tw, th);
                    self.tile(layer, picture.as_ref(), place);
                }
            }
        } else {
            let body = std::mem::take(&mut self.body);
            self.tile(layer, picture.as_ref(), (0., 0., tw, th));
            let tile = std::mem::replace(&mut self.body, body);
            let id = self.id();
            let _ = write!(
                self.defs,
                r#"<pattern id="p{id}" patternUnits="userSpaceOnUse" x="{:.3}" y="{:.3}" width="{tw:.3}" height="{th:.3}">{tile}</pattern>"#,
                x + left,
                y + top
            );
            let span = |from: f32, size: f32, whole: f32, repeat: Repeat| {
                if repeat == Repeat::NoRepeat {
                    (from, size)
                } else {
                    (0., whole)
                }
            };
            let (dx, dw) = span(left, tw, w, layer.repeat.x);
            let (dy, dh) = span(top, th, h, layer.repeat.y);
            self.rect((x + dx, y + dy, dw, dh), &format!("url(#p{id})"), 1.);
        }
        self.body.push_str("</g>");
    }

    fn plate(&mut self, plate: &Plate, width: f32, height: f32) {
        let bounds = plate.bounds(width, height);
        let is_soft = plate.opacity < 1. || plate.blur > 0.;
        if is_soft {
            let mut filter = String::new();
            if plate.blur > 0. {
                let id = self.id();
                let _ = write!(
                    self.defs,
                    r#"<filter id="f{id}" x="-20%" y="-20%" width="140%" height="140%"><feGaussianBlur stdDeviation="{:.2}"/></filter>"#,
                    plate.blur
                );
                filter = format!(r#" filter="url(#f{id})""#);
            }
            let _ = write!(self.body, r#"<g opacity="{:.4}"{filter}>"#, plate.opacity);
        }
        if plate.ground.color.a > 0. {
            self.rect(bounds, &paint(plate.ground.color), plate.ground.color.a);
        }
        for layer in plate.ground.layers.iter().rev() {
            self.layer(layer, bounds);
        }
        if is_soft {
            self.body.push_str("</g>");
        }
    }
}

/// The part of a gradient in which its color changes, at least all of it.
fn ends(stops: &Stops) -> (f32, f32) {
    let first = stops.first().map_or(0., |stop| stop.0);
    let last = stops.last().map_or(1., |stop| stop.0);
    (first, last.max(first + 0.0001))
}

/// All plates as one SVG of this size.
pub fn svg(plates: &[Plate], width: f32, height: f32, picture: &dyn Fn(&str) -> Option<Picture>) -> String {
    let mut drawing = Drawing {
        defs: String::new(),
        body: String::new(),
        count: 0,
        picture,
    };
    for plate in plates {
        drawing.plate(plate, width, height);
    }
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width:.2}" height="{height:.2}" viewBox="0 0 {width:.2} {height:.2}"><defs>{}</defs>{}</svg>"#,
        drawing.defs, drawing.body
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::look::color::hex;

    fn styled(css: &str) -> Arc<css::ComputedStyle> {
        let css = format!("div {{ {css} }}");
        let engine = css::Engine::compile(&[css::Sheet {
            css: &css,
            ..Default::default()
        }]);
        let env = css::Env::default();
        let mut cache = css::StyleCache::default();
        let mut walker = css::Walker::new(&engine, &env, &mut cache);
        let info = css::ElementInfo {
            tag: "div",
            ..Default::default()
        };
        walker.enter(&info, css::SiblingInfo::ONLY)
    }

    fn plates(css: &str) -> [Plate; 1] {
        let style = styled(css);
        [Plate::new(Ground::of(&style), &style, false)]
    }

    fn drawn(css: &str) -> String {
        let picture = |link: &str| {
            link.ends_with("x.png").then(|| Picture {
                kind: "image/png",
                bytes: Arc::from([1_u8, 2, 3].as_slice()),
                size: (10., 10.),
            })
        };
        svg(&plates(css), 200., 100., &picture)
    }

    #[test]
    fn every_layer_is_drawn() {
        let svg = drawn(
            "background: radial-gradient(circle at 20% 10%, #ff000080, transparent 60%),
             repeating-linear-gradient(45deg, #ffffff10 0 2px, transparent 2px 8px),
             url(https://example.com/x.png) no-repeat right bottom / 50px, #102030",
        );
        assert!(
            svg.contains("radialGradient") && svg.contains("linearGradient"),
            "{svg}"
        );
        assert!(svg.contains("spreadMethod=\"repeat\""), "{svg}");
        assert!(svg.contains("data:image/png;base64,AQID"), "{svg}");
        assert!(svg.contains("rgb(16,32,48)"), "{svg}");
        // A picture that is not there yet leaves the rest as it is.
        let svg = drawn("background: url(https://example.com/y.png), #102030");
        assert!(!svg.contains("<image") && svg.contains("rgb(16,32,48)"), "{svg}");
    }

    #[test]
    fn a_part_with_too_much_on_it_only_has_its_color() {
        let layers = |css: &str| Ground::of(&styled(&format!("background: {css}, #102030"))).layers.len();
        let gradient = |colors: usize| format!("radial-gradient({})", vec!["#ff0000"; colors].join(", "));
        assert_eq!(layers(&gradient(MOST_COLORS)), 1);
        assert_eq!(layers(&gradient(MOST_COLORS + 1)), 0);
        assert_eq!(layers(&vec![gradient(2); MOST_LAYERS].join(", ")), MOST_LAYERS);
        assert_eq!(layers(&vec![gradient(2); MOST_LAYERS + 1].join(", ")), 0);
        let css = format!("background: {}, #102030", gradient(MOST_COLORS + 1));
        assert_eq!(Ground::of(&styled(&css)).color, hex(0x102030ff));
    }

    #[test]
    fn a_plain_gradient_needs_no_picture() {
        let ground = Ground::of(&styled("background: linear-gradient(90deg, #000000, #ffffff)"));
        let (angle, [from, to]) = ground.plain_gradient().unwrap();
        assert_eq!((angle, from.1, to.1), (90., Rgba::BLACK, hex(0xffffffff)));
        let three = Ground::of(&styled("background: linear-gradient(90deg, #000000, #ff0000, #ffffff)"));
        assert!(three.plain_gradient().is_none());
    }

    #[test]
    fn the_color_at_a_place_goes_over_all_layers() {
        let page = plates("background: linear-gradient(180deg, #000000, #ffffff)");
        let below = hex(0x102030ff);
        let [top, middle, end] = [1., 50., 99.].map(|y| at(&page, 100., y, 200., 100., below).r);
        assert!(
            top < 0.02 && (middle - 0.5).abs() < 0.02 && end > 0.98,
            "{top} {middle} {end}"
        );
        let clear = plates("background: linear-gradient(180deg, transparent, transparent)");
        let through = at(&clear, 100., 50., 200., 100., below);
        assert!((through.b - below.b).abs() < 0.01);
    }
}
