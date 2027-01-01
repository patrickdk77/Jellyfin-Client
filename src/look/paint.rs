//! What a theme says about each part. Only what differs from the web page without a theme counts, everything else stays as
//! the app has it.

use super::{
    color::with_alpha,
    ground::{Ground, Plate},
    parts::{Form, Node, Part, Place, Row, Touch, expand, nodes},
};
use jfc_css::{
    self as css, Corners, Display, Env, FilterFunction, Length, LineStyle, Rgba, Shadow, Sides, TextAlign,
    TextTransform, Visibility,
};
use std::{
    collections::HashMap,
    sync::{Arc, LazyLock},
};

/// The rules of the web page itself for these parts, on which every theme builds.
pub const WEB: &str = include_str!("web.css");

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Border {
    pub width: Sides<f32>,
    pub color: Sides<Rgba>,
}

/// What a theme sets for one part, in pixels of the web page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Paint {
    pub ink: Option<Rgba>,
    pub ground: Option<Ground>,
    pub border: Option<Border>,
    pub corners: Option<Corners<Length>>,
    pub shadow: Option<Vec<Shadow>>,
    pub blur: Option<Vec<FilterFunction>>,
    pub font: Option<Arc<[Arc<str>]>>,
    pub weight: Option<f32>,
    pub is_italic: Option<bool>,
    pub case: Option<TextTransform>,
    pub align: Option<TextAlign>,
    pub opacity: Option<f32>,
    pub margin: Option<Sides<f32>>,
    pub is_hidden: bool,
}

/// The styles along one path.
#[derive(Clone)]
pub struct Styled {
    /// Every element of the path with its ::before and ::after.
    pub trail: Vec<[Option<Arc<css::ComputedStyle>>; 3]>,
    /// The part itself.
    pub part: Arc<css::ComputedStyle>,
    /// Its text or its sign.
    pub leaf: Arc<css::ComputedStyle>,
    /// The color of a sign that the theme draws itself, as the shape of a picture.
    pub sign: Option<Rgba>,
}

impl Styled {
    fn is_hidden(&self) -> bool {
        self.trail.iter().any(|[own, ..]| {
            own.as_ref()
                .is_some_and(|style| style.display == Display::None || opacity(style) == 0.)
        }) || self.part.visibility != Visibility::Visible
    }
}

/// All parts that are on the same page. A rule can ask whether an element has another one in it.
struct Scene {
    outline: Arc<css::Outline>,
    /// The elements by the one around them and their own text in the path.
    nodes: HashMap<(usize, String), usize>,
}

/// Computes styles with one engine for one form of the device.
pub struct Painter<'a> {
    pub engine: &'a css::Engine,
    pub env: &'a Env,
    pub form: Form,
    cache: css::StyleCache,
    scenes: HashMap<(String, Place), Arc<Scene>>,
}

impl<'a> Painter<'a> {
    pub fn new(engine: &'a css::Engine, env: &'a Env, form: Form) -> Self {
        Self {
            engine,
            env,
            form,
            cache: Default::default(),
            scenes: Default::default(),
        }
    }

    /// The page of a path: the element in the body that no other page has.
    fn page_of(path: &str) -> &str {
        let mut steps = path.split_ascii_whitespace();
        let is_page = |step: &&str| step.contains("[data-role=page]") || step.contains(".dialog.");
        steps.find(is_page).unwrap_or_default()
    }

    fn scene(&mut self, path: &str, leaf: &str, place: Place) -> Arc<Scene> {
        let page = Self::page_of(path);
        let key = (
            if page.is_empty() {
                path.to_owned()
            } else {
                page.to_owned()
            },
            place,
        );
        if let Some(scene) = self.scenes.get(&key) {
            return scene.clone();
        }
        let mut scene = (css::Outline::default(), HashMap::new());
        // The page to sign in has no cards.
        let parts = Part::ALL
            .iter()
            .filter(|part| place != Place::SignIn || !part.has_places());
        let parts = parts.map(|part| part.row());
        let whole = |row: &Row| {
            let path = row.paths().next().unwrap_or_default();
            format!("{} {}", expand(path, self.form, place), row.leaf)
        };
        let header = |row: &Row| row.path.starts_with("{header}") || row.path.starts_with("{tabs}");
        let here = parts
            .filter(|row| header(row) || !page.is_empty())
            .map(|row| (header(row), whole(row)));
        let here = here.filter(|(is_header, path)| *is_header || Self::page_of(path) == page);
        let here: Vec<_> = here.map(|(_, path)| path).chain([format!("{path} {leaf}")]).collect();
        let root = scene
            .0
            .push(None, &self.root(Default::default()), css::SiblingInfo::ONLY);
        for path in &here {
            let mut around = root;
            for node in nodes(path) {
                let (outline, known) = &mut scene;
                let own = *known.entry((around, format!("{node:?}"))).or_insert_with(|| {
                    with_info(&node, Default::default(), None, |info, siblings| {
                        outline.push(Some(around), info, siblings)
                    })
                });
                if !node.has_next {
                    around = own;
                }
            }
        }
        let scene = Arc::new(Scene {
            outline: Arc::new(scene.0),
            nodes: scene.1,
        });
        self.scenes.insert(key, scene.clone());
        scene
    }

    fn root(&self, state: css::State) -> css::ElementInfo<'static> {
        let classes: &[&str] = match self.form {
            Form::Desktop => &["preload", "layout-desktop"],
            Form::Tv => &["preload", "layout-tv"],
            Form::Phone => &["preload", "layout-mobile"],
        };
        css::ElementInfo {
            tag: "html",
            classes,
            attributes: &[("dir", "ltr"), ("data-theme", "dark")],
            state,
            ..Default::default()
        }
    }

    pub fn styled(&mut self, part: Part, place: Place, touch: Touch) -> Styled {
        let row = part.row();
        let path = row.paths().next().unwrap_or_default();
        self.walk(path, row.leaf, place, touch)
    }

    /// What the theme sets for a part that `plain`, the web page alone, has another way.
    pub fn paint(&mut self, plain: &mut Self, part: Part, place: Place, touch: Touch) -> Paint {
        let row = part.row();
        let width = self.env.width;
        let mut paints = row.paths().enumerate().map(|(n, path)| {
            let leaf = if n == 0 { row.leaf } else { "" };
            Paint::new(
                &self.walk(path, leaf, place, touch),
                &plain.walk(path, leaf, place, touch),
                width,
            )
        });
        let first = paints.next().unwrap_or_default();
        paints.fold(first, |paint, other| Paint {
            ground: paint.ground.or(other.ground),
            border: paint.border.or(other.border),
            corners: paint.corners.or(other.corners),
            shadow: paint.shadow.or(other.shadow),
            blur: paint.blur.or(other.blur),
            ..paint
        })
    }

    pub fn walk(&mut self, path: &str, leaf: &str, place: Place, touch: Touch) -> Styled {
        let path = expand(path, self.form, place);
        let scene = self.scene(&path, leaf, place);
        let find = |around: usize, node: &Node<'_>| scene.nodes.get(&(around, format!("{node:?}"))).copied();
        let root = self.root(Default::default());
        let mut walker = css::Walker::new(self.engine, self.env, &mut self.cache);
        let is_on = touch != Touch::None && path.contains('*');
        // The pointer is on every element around the one it is on, the focus is only within them.
        let around = css::State {
            hover: is_on && touch == Touch::Hover,
            focus_within: is_on && touch == Touch::Selected,
            ..Default::default()
        };
        let on = css::State {
            hover: touch == Touch::Hover,
            focus: touch == Touch::Selected,
            focus_visible: touch == Touch::Selected,
            focus_within: touch == Touch::Selected,
            ..Default::default()
        };
        let mut place = 0;
        let root = css::ElementInfo {
            state: around,
            outline: Some((&scene.outline, place)),
            ..root
        };
        let mut part = walker.enter(&root, css::SiblingInfo::ONLY);
        let mut trail = vec![[Some(part.clone()), None, None]];
        let mut is_past = !path.contains('*');
        for node in nodes(&path) {
            let state = match (node.is_touched, is_past) {
                (true, _) if is_on => on,
                (_, false) if !node.has_next => around,
                _ => Default::default(),
            };
            is_past |= node.is_touched;
            let state = css::State {
                checked: node.is_checked,
                ..state
            };
            let own = find(place, &node);
            let outline = own.map(|own| (&scene.outline, own));
            part = with_info(&node, state, outline, |info, siblings| walker.enter(info, siblings));
            if node.has_next {
                walker.leave();
                continue;
            }
            place = own.unwrap_or(place);
            let before = walker.pseudo(css::PseudoElement::Before);
            trail.push([Some(part.clone()), before, walker.pseudo(css::PseudoElement::After)]);
        }
        let mut last = part.clone();
        for node in nodes(leaf) {
            let own = find(place, &node);
            let outline = own.map(|own| (&scene.outline, own));
            last = with_info(&node, Default::default(), outline, |info, siblings| {
                walker.enter(info, siblings)
            });
            place = own.unwrap_or(place);
        }
        let signs = [css::PseudoElement::Before, css::PseudoElement::After];
        let signs = signs
            .into_iter()
            .filter(|_| !leaf.is_empty())
            .filter_map(|side| walker.pseudo(side));
        let mut signs = signs.filter(|style| style.mask_layers().next().is_some() && style.background_color.a > 0.);
        let sign = signs.next().map(|style| style.background_color);
        Styled {
            trail,
            part,
            leaf: last,
            sign,
        }
    }
}

/// Hands a node of a path over the way the engine wants it.
fn with_info<T>(
    node: &Node<'_>,
    state: css::State,
    outline: Option<(&Arc<css::Outline>, usize)>,
    take: impl FnOnce(&css::ElementInfo<'_>, css::SiblingInfo) -> T,
) -> T {
    let classes: Vec<_> = node.classes.split('.').filter(|class| !class.is_empty()).collect();
    let attributes = node.attributes.split(['[', ']']);
    let attributes: Vec<_> = attributes.filter_map(|attribute| attribute.split_once('=')).collect();
    let info = css::ElementInfo {
        tag: node.tag,
        id: node.id,
        classes: &classes,
        attributes: &attributes,
        state,
        outline,
    };
    take(&info, css::SiblingInfo::new(node.at.0, node.at.1))
}

/// The rules of the web page alone.
pub fn web() -> &'static css::Engine {
    static ENGINE: LazyLock<css::Engine> = LazyLock::new(|| css::Engine::compile(&[web_sheet()]));
    &ENGINE
}

/// The first sheet of every theme.
pub fn web_sheet() -> css::Sheet<'static> {
    css::Sheet {
        css: WEB,
        ..Default::default()
    }
}

fn if_set<T: PartialEq>(own: T, plain: T) -> Option<T> {
    (own != plain).then_some(own)
}

/// How much an element covers. Many themes start at nothing and let an animation show it, which the app does not play.
fn opacity(style: &css::ComputedStyle) -> f32 {
    if style.opacity == 0. && style.animations().next().is_some() {
        1.
    } else {
        style.opacity
    }
}

/// The borders that can be seen. An outline is drawn at the same place.
fn border(style: &css::ComputedStyle) -> Border {
    let mut width = style.border_width;
    let mut color = style.border_color;
    if style.outline_style != LineStyle::None
        && style.outline_width > 0.
        && style.outline_color.a > 0.
        && [width.top, width.right, width.bottom, width.left] == [0.; 4]
    {
        width = Sides::all(style.outline_width);
        color = Sides::all(style.outline_color);
    }
    for (width, color) in [
        (&mut width.top, &mut color.top),
        (&mut width.right, &mut color.right),
        (&mut width.bottom, &mut color.bottom),
        (&mut width.left, &mut color.left),
    ] {
        // A browser draws whole pixels, and at least one.
        *width = if *width > 0. { width.floor().max(1.) } else { 0. };
        if *width == 0. || color.a == 0. {
            (*width, *color) = (0., Rgba::TRANSPARENT);
        }
    }
    Border { width, color }
}

fn margin(style: &css::ComputedStyle, width: f32) -> Sides<f32> {
    let side = |length: Length| length.resolve(width).unwrap_or(0.);
    Sides {
        top: side(style.margin.top),
        right: side(style.margin.right),
        bottom: side(style.margin.bottom),
        left: side(style.margin.left),
    }
}

/// The ::before or ::after that a theme lays over the whole part to give it a ground or a border.
fn cover(styled: &Styled) -> impl Iterator<Item = &Arc<css::ComputedStyle>> {
    let covers = |style: &&Arc<css::ComputedStyle>| {
        let is_near = |length: Length| length.resolve(100.).is_some_and(|far| (-4. ..=4.).contains(&far));
        let inset = style.inset;
        let is_whole = |length: Length| length.resolve(100.).is_some_and(|size| (96. ..=108.).contains(&size));
        let is_wide = is_near(inset.left) && (is_near(inset.right) || is_whole(style.width));
        let is_high = is_near(inset.top) && (is_near(inset.bottom) || is_whole(style.height));
        style.position == css::Position::Absolute
            && is_wide
            && is_high
            && style.display != Display::None
            && opacity(style) > 0.5
    };
    let last = styled.trail.last().into_iter().flatten().skip(1);
    last.flatten().filter(covers)
}

/// The border that some themes draw with gradients that are as thin as a line.
fn drawn_border(ground: &Ground, opacity: f32) -> Option<Border> {
    let mut border = Border::default();
    for layer in &ground.layers {
        let css::Image::LinearGradient { stops, .. } = &layer.image else {
            continue;
        };
        let color = stops.first()?.color;
        let css::BackgroundSize::Size(width, height) = layer.size else {
            continue;
        };
        let is_long = |length: Length| length.resolve(100.).is_some_and(|size| size > 60.);
        let is_thin = |length: Length| matches!(length, Length::Px(size) if size > 0. && size <= 3.);
        if stops.iter().any(|stop| stop.color.a == 0.) {
            continue;
        }
        let color = with_alpha(color, color.a * opacity);
        let is_at_end = |at: Length| at.resolve(100.).is_some_and(|at| at > 50.);
        let (width, height, x, y) = (width, height, layer.position.x, layer.position.y);
        let side = match () {
            () if is_long(width) && is_thin(height) && is_at_end(y) => {
                (&mut border.width.bottom, &mut border.color.bottom)
            }
            () if is_long(width) && is_thin(height) => (&mut border.width.top, &mut border.color.top),
            () if is_long(height) && is_thin(width) && is_at_end(x) => {
                (&mut border.width.right, &mut border.color.right)
            }
            () if is_long(height) && is_thin(width) => (&mut border.width.left, &mut border.color.left),
            () => continue,
        };
        (*side.0, *side.1) = (1., color);
    }
    (border != Border::default()).then_some(border)
}

impl Paint {
    /// What `own` has that `plain`, the web page without a theme, does not.
    pub fn new(own: &Styled, plain: &Styled, width: f32) -> Self {
        let (part, leaf) = (&*own.part, &*own.leaf);
        let mut paint = Self {
            // A theme that draws a sign itself hides the one of the web page, and says nothing about the words then.
            ink: own
                .sign
                .or(if_set(leaf.color, plain.leaf.color).filter(|ink| ink.a > 0.05)),
            ground: if_set(Ground::of(part), Ground::of(&plain.part)),
            border: if_set(border(part), border(&plain.part)),
            corners: if_set(part.border_radius, plain.part.border_radius),
            shadow: if_set(part.box_shadow.clone(), plain.part.box_shadow.clone()),
            blur: if_set(
                part.effects.backdrop_filter.clone(),
                plain.part.effects.backdrop_filter.clone(),
            ),
            font: if_set(leaf.font_family.clone(), plain.leaf.font_family.clone())
                .filter(|font| {
                    font.iter()
                        .all(|name| !name.contains("Icons") && !name.contains("Symbols"))
                })
                .or_else(|| if_set(part.font_family.clone(), plain.part.font_family.clone())),
            weight: if_set(leaf.font_weight, plain.leaf.font_weight),
            is_italic: if_set(
                leaf.font_style != css::FontStyle::Normal,
                plain.leaf.font_style != css::FontStyle::Normal,
            ),
            case: if_set(leaf.text_transform, plain.leaf.text_transform),
            align: if_set(leaf.text_align, plain.leaf.text_align),
            opacity: if_set(opacity(part), opacity(&plain.part)),
            margin: if_set(margin(part, width), margin(&plain.part, width)),
            is_hidden: own.is_hidden() && !plain.is_hidden(),
        };
        for cover in cover(own) {
            let ground = Ground::of(cover);
            let line = drawn_border(&ground, opacity(cover)).unwrap_or_else(|| border(cover));
            if line != Border::default() {
                paint.border.get_or_insert(line);
            } else if !ground.is_clear() && Ground::of(part).is_clear() {
                paint.ground.get_or_insert(ground);
            }
        }
        paint
    }
}

/// The space that a theme leaves between two cards of a page: at their side and below them.
pub fn space(own: &mut Painter<'_>, plain: &mut Painter<'_>, place: Place) -> Option<(f32, f32)> {
    let measure = |painter: &mut Painter<'_>| {
        // A part of the width is one of the card then, of which five or so are next to each other.
        let width = painter.env.width * 0.18;
        let styled = painter.styled(Part::CardBox, place, Touch::None);
        let count = styled.trail.len();
        let gap = |length: Length| length.resolve(width).unwrap_or(0.);
        let row = styled.trail[count - 3][0].as_ref();
        let mut space = row.map_or((0., 0.), |row| (gap(row.column_gap), gap(row.row_gap)));
        for style in styled.trail[count - 2..].iter().filter_map(|[own, ..]| own.as_ref()) {
            let margin = margin(style, width);
            space.0 += margin.left + margin.right + gap(style.padding.left) + gap(style.padding.right);
            space.1 += margin.top + margin.bottom + gap(style.padding.top) + gap(style.padding.bottom);
        }
        space
    };
    if_set(measure(own), measure(plain)).map(|(side, below)| (side.max(0.), below.max(0.)))
}

/// How far a header that floats over the page is from the sides and the top.
pub fn header_gap(own: &mut Painter<'_>) -> (f32, f32) {
    let width = own.env.width;
    let header = own.styled(Part::Header, Place::Home, Touch::None).part;
    let far = |length: Length, whole: f32| length.resolve(whole).unwrap_or(0.).max(0.);
    let has_corners = far(header.border_radius.top_left, 100.) > 0.;
    if !has_corners || border(&header) == Border::default() && Ground::of(&header).is_clear() {
        return (0., 0.);
    }
    let side = far(header.inset.left, width).max(far(header.margin.left, width));
    let widest = header.max_width.resolve(width).unwrap_or(width);
    (
        side.max((width - widest) / 2.),
        far(header.inset.top, 100.).max(far(header.margin.top, 100.)),
    )
}

/// Whether a ::before or ::after has a size of its own. Without one it is as large as its words, like a line that names
/// the theme.
fn fills(style: &css::ComputedStyle) -> bool {
    let is_set = |length: Length| length.resolve(100.).is_some();
    let has = |from: Length, to: Length, size: Length| is_set(size) || (is_set(from) && is_set(to));
    let inset = style.inset;
    has(inset.left, inset.right, style.width) && has(inset.top, inset.bottom, style.height)
}

/// Everything behind the parts of a page, from the back to the front.
pub fn page(own: &mut Painter<'_>, place: Place) -> Vec<Plate> {
    let trail = own.styled(Part::Page, place, Touch::None).trail;
    let behind = |own: &mut Painter<'_>, path: &str| own.walk(path, "", place, Touch::None).trail.pop();
    let backdrop = behind(own, "{body} div#reactRoot@0/4 div.backdropContainer@0/6");
    let container = behind(
        own,
        "{body} div#reactRoot@0/4 div.backdropContainer@0/6+div.backgroundContainer@1/6",
    );
    let mut plates = Vec::new();
    // `html` and `body` are behind everything, then come the two containers, then the page.
    let (first, rest) = trail.split_at(2);
    let all = first.iter().chain(&backdrop).chain(&container).chain(rest);
    for (order, styles) in all.enumerate() {
        // An element without a place of its own in the pile stays between the ones around it.
        for (kind, style) in styles.iter().enumerate() {
            let Some(style) = style else { continue };
            if style.display == Display::None || style.visibility != Visibility::Visible || opacity(style) == 0. {
                continue;
            }
            let ground = Ground::of(style);
            if ground.is_clear() || (kind > 0 && !fills(style)) {
                continue;
            }
            let level = if order < 2 && kind == 0 {
                i32::MIN
            } else {
                style.z_index.unwrap_or(0)
            };
            plates.push((level, Plate::new(ground, style, kind > 0)));
        }
    }
    plates.sort_by_key(|(level, _)| *level);
    plates.into_iter().map(|(_, plate)| plate).collect()
}
