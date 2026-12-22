use std::{
    collections::BTreeMap,
    sync::{
        Arc, LazyLock,
        atomic::{AtomicU64, Ordering},
    },
};

use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;

use crate::{
    animation::Keyframes,
    element::{
        Atom, BLOOM_WORDS, ElementInfo, Node, SiblingInfo, attribute_atom, class_atom, fact, id_atom, mix, tag_atom,
    },
    media::{Env, Query},
    parse::{Declaration, DeclaredValue, FontFace, Import, Sheet, Stylesheet, Substitution, Wide, parse_longhands},
    property::{CURRENT, INHERITED, Longhands, Prop, PropSet, Property},
    selector::{AttributeSource, AttributeTest, Combinator, Complex, Compound, Nth, Part, PseudoElement, Simple},
    style::{ComputedStyle, Content, LineStyle, Overflow, Sides, Variables},
    value::Context,
    walker::{StyleCache, Walker},
};

const ANY: Atom = 0;
const MAX_VARIABLE_DEPTH: usize = 64;

pub(crate) static INITIAL: LazyLock<ComputedStyle> = LazyLock::new(ComputedStyle::default);

#[derive(Debug)]
struct Entry {
    selector: Complex,
    ancestors: SmallVec<[u16; 4]>,
    declarations: Arc<[Declaration]>,
    base_url: Option<Arc<str>>,
    media: Option<u32>,
    base_origin: bool,
    important: bool,
    custom: bool,
}

#[derive(Debug, Default)]
struct Buckets {
    atoms: FxHashMap<Atom, Vec<u32>>,
    universal: Vec<u32>,
}

#[derive(Debug, Default)]
struct Interest {
    facts: u16,
    nth: Vec<Nth>,
    has: Vec<u32>,
    tests: Vec<AttributeTest>,
    previous: bool,
    preceding: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Signature {
    pub key: u64,
    pub facts: u16,
    pub nth: Arc<[Nth]>,
    pub has: Arc<[u32]>,
    pub previous: bool,
    pub preceding: bool,
}

#[derive(Debug, Default)]
struct Observer {
    interests: FxHashMap<Atom, Interest>,
    frequency: FxHashMap<Atom, u32>,
    has: Vec<Simple>,
    has_index: FxHashMap<usize, u32>,
    visited: FxHashSet<(usize, Atom)>,
}

impl Observer {
    fn complex(&mut self, complex: &Complex, outer: &[Atom]) {
        for (index, compound) in complex.compounds.iter().enumerate() {
            let outer = if index == 0 { outer } else { &[ANY] };
            let anchors = self.compound(compound, outer);
            let previous = matches!(complex.combinators.get(index), Some(Combinator::Next));
            let preceding = matches!(complex.combinators.get(index), Some(Combinator::Later));
            if previous || preceding {
                for anchor in anchors {
                    let interest = self.interests.entry(anchor).or_default();
                    interest.previous |= previous;
                    interest.preceding |= preceding;
                }
            }
        }
    }

    fn compound(&mut self, compound: &Compound, outer: &[Atom]) -> SmallVec<[Atom; 2]> {
        let anchors = Complex::compound_buckets(compound, &self.frequency)
            .or_else(|| {
                compound.iter().find_map(|simple| match simple {
                    Simple::Attribute(test) => match test.source {
                        AttributeSource::Named(name) => Some(SmallVec::from_slice(&[name])),
                        _ => None,
                    },
                    _ => None,
                })
            })
            .unwrap_or_else(|| SmallVec::from_slice(outer));
        for simple in compound {
            match simple {
                Simple::Atom(atom) => {
                    self.interests.entry(*atom).or_default();
                }
                Simple::Is(branches) | Simple::Not(branches) => {
                    let pointer = branches.as_ptr() as usize;
                    let new = anchors
                        .iter()
                        .fold(false, |new, anchor| self.visited.insert((pointer, *anchor)) | new);
                    if new {
                        for branch in &**branches {
                            self.complex(branch, &anchors);
                        }
                    }
                }
                Simple::Has(branches) => {
                    let pointer = branches.as_ptr() as usize;
                    let next = self.has.len() as u32;
                    let id = *self.has_index.entry(pointer).or_insert(next);
                    if id == next {
                        self.has.push(simple.clone());
                        for branch in &**branches {
                            self.complex(branch, &[ANY]);
                        }
                    }
                    for anchor in &anchors {
                        let has = &mut self.interests.entry(*anchor).or_default().has;
                        if !has.contains(&id) {
                            has.push(id);
                        }
                    }
                }
                Simple::Fact(facts) => {
                    for anchor in &anchors {
                        self.interests.entry(*anchor).or_default().facts |= facts;
                    }
                }
                Simple::Nth(formula) => {
                    for anchor in &anchors {
                        let nth = &mut self.interests.entry(*anchor).or_default().nth;
                        if !nth.contains(formula) {
                            nth.push(*formula);
                        }
                    }
                }
                Simple::Attribute(test) => {
                    for anchor in &anchors {
                        let tests = &mut self.interests.entry(*anchor).or_default().tests;
                        if !tests.contains(test) {
                            tests.push((**test).clone());
                        }
                    }
                }
                Simple::Root | Simple::Scope | Simple::Never => {}
            }
        }
        anchors
    }
}

#[derive(Debug)]
pub struct Engine {
    pub(crate) id: u64,
    entries: Vec<Entry>,
    rules: usize,
    parts: [Buckets; 3],
    media: Vec<(Option<u32>, Query)>,
    interests: FxHashMap<Atom, Interest>,
    has: Vec<Simple>,
    observed: FxHashSet<Atom>,
    exact: FxHashSet<Atom>,
    fonts: Vec<FontFace>,
    imports: Vec<Import>,
    keyframes: Vec<Keyframes>,
}

impl Engine {
    pub fn compile(sheets: &[Sheet<'_>]) -> Self {
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);
        let mut parsed = Stylesheet::default();
        for sheet in sheets {
            parsed.add(sheet);
        }
        let mut entries = Vec::new();
        let mut rules = 0;
        for rule in &parsed.rules {
            rules += usize::from(rule.selectors.iter().any(|selector| selector.part != Part::Inert));
            let important = rule.declarations.iter().any(|declaration| declaration.important);
            let custom = rule.declarations.iter().any(|declaration| declaration.props.is_empty());
            for selector in rule.selectors.iter().filter(|selector| selector.part != Part::Inert) {
                let mut ancestors = SmallVec::new();
                selector.ancestor_bits(&mut ancestors);
                ancestors.sort_unstable();
                ancestors.dedup();
                entries.push(Entry {
                    selector: selector.clone(),
                    ancestors,
                    declarations: rule.declarations.clone(),
                    base_url: rule.base_url.clone(),
                    media: rule.media,
                    base_origin: rule.base_origin,
                    important,
                    custom,
                });
            }
        }
        entries.sort_by_key(|entry| (!entry.base_origin, entry.selector.specificity));
        let mut observer = Observer::default();
        for simple in entries
            .iter()
            .flat_map(|entry| entry.selector.compounds.iter().flatten())
        {
            if let Simple::Atom(atom) = simple {
                *observer.frequency.entry(*atom).or_default() += 1;
            }
        }
        let mut parts = [Buckets::default(), Buckets::default(), Buckets::default()];
        for (index, entry) in entries.iter().enumerate() {
            observer.complex(&entry.selector, &[ANY]);
            let part = &mut parts[match entry.selector.part {
                Part::Pseudo(PseudoElement::Before) => 1,
                Part::Pseudo(PseudoElement::After) => 2,
                _ => 0,
            }];
            match entry.selector.buckets(&observer.frequency) {
                Some(atoms) => {
                    for atom in atoms {
                        part.atoms.entry(atom).or_default().push(index as u32);
                    }
                }
                None => part.universal.push(index as u32),
            }
        }
        let exact: FxHashSet<Atom> = parsed.attributes.iter().map(|name| attribute_atom(name)).collect();
        let mut observed = exact.clone();
        for test in observer.interests.values().flat_map(|interest| &interest.tests) {
            if let AttributeSource::Named(name) = test.source {
                observed.insert(name);
            }
        }
        Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            entries,
            rules,
            parts,
            media: parsed.media,
            interests: observer.interests,
            has: observer.has,
            observed,
            exact,
            fonts: parsed.fonts,
            imports: parsed.imports,
            keyframes: parsed.keyframes,
        }
    }

    pub fn fonts(&self) -> &[FontFace] {
        &self.fonts
    }

    pub fn imports(&self) -> &[Import] {
        &self.imports
    }

    pub fn keyframes(&self, name: &str, env: &Env) -> Option<&Keyframes> {
        let active = |mut media: Option<u32>| {
            while let Some(index) = media {
                let (parent, query) = &self.media[index as usize];
                if query.evaluate(env) != Some(true) {
                    return false;
                }
                media = *parent;
            }
            true
        };
        self.keyframes
            .iter()
            .filter(|keyframes| &*keyframes.name == name && active(keyframes.media))
            .max_by_key(|keyframes| !keyframes.base_origin)
    }

    pub fn rule_count(&self) -> usize {
        self.rules
    }

    pub fn selector_count(&self) -> usize {
        self.entries.len()
    }

    pub fn root_variables(&self, env: &Env) -> BTreeMap<String, String> {
        let mut cache = StyleCache::default();
        let mut walker = Walker::new(self, env, &mut cache);
        let html = ElementInfo {
            tag: "html",
            ..ElementInfo::default()
        };
        walker
            .enter(&html, SiblingInfo::ONLY)
            .variables()
            .into_iter()
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .collect()
    }

    pub fn uses_hover_on(&self, element: &ElementInfo<'_>) -> bool {
        let hovers = |atom: Atom| {
            self.interests
                .get(&atom)
                .is_some_and(|interest| interest.facts & fact::HOVER != 0)
        };
        hovers(ANY)
            || hovers(tag_atom(element.tag))
            || !element.id.is_empty() && hovers(id_atom(element.id))
            || element.classes.iter().any(|class| hovers(class_atom(class)))
            || element.attributes.iter().any(|(name, _)| hovers(attribute_atom(name)))
    }

    pub(crate) fn active_media(&self, env: &Env) -> Vec<bool> {
        let mut active: Vec<bool> = Vec::with_capacity(self.media.len());
        for (parent, query) in &self.media {
            let enabled = parent.is_none_or(|parent| active[parent as usize]);
            active.push(enabled && query.evaluate(env) == Some(true));
        }
        active
    }

    pub(crate) fn has_matches(&self, id: u32, node: Node<'_>) -> bool {
        self.has[id as usize].matches(node)
    }

    pub(crate) fn observes(&self, attribute: Atom) -> bool {
        self.observed.contains(&attribute)
    }

    pub(crate) fn signature(&self, node: Node<'_>) -> Signature {
        let mut signature = Signature::default();
        let (mut nth, mut has) = (Vec::new(), Vec::new());
        let attributes = node.attributes().map(|(name, _)| name);
        let anchors = std::iter::once(ANY)
            .chain(node.atoms().iter().copied())
            .chain(attributes);
        for atom in anchors {
            let Some(interest) = self.interests.get(&atom) else {
                continue;
            };
            signature.key = signature.key.wrapping_add(mix(atom, 1));
            signature.facts |= interest.facts;
            signature.previous |= interest.previous;
            signature.preceding |= interest.preceding;
            for formula in &interest.nth {
                if !nth.contains(formula) {
                    nth.push(*formula);
                }
            }
            has.extend(&interest.has);
            let mut matched = 0;
            for test in &interest.tests {
                matched = mix(matched, u64::from(test.matches(node)) + 1);
            }
            signature.key = signature.key.wrapping_add(mix(atom, matched));
        }
        for (name, value) in node.attributes().filter(|(name, _)| self.exact.contains(name)) {
            signature.key = signature.key.wrapping_add(mix(name, class_atom(value)));
        }
        has.sort_unstable();
        has.dedup();
        signature.nth = nth.into();
        signature.has = has.into();
        signature
    }

    pub(crate) fn compute(&self, input: ComputeInput<'_>, memo: &mut Memo) -> Option<ComputedStyle> {
        let ComputeInput {
            env,
            active,
            node,
            parent,
            part,
            root_font_size,
        } = input;
        let buckets = &self.parts[match part {
            None => 0,
            Some(PseudoElement::Before) => 1,
            Some(PseudoElement::After) => 2,
        }];
        let bloom: &[u64; BLOOM_WORDS] = &node.element().bloom;
        let mut matched: Vec<u32> = Vec::new();
        let lists = node.atoms().iter().filter_map(|atom| buckets.atoms.get(atom));
        for index in lists.chain([&buckets.universal]).flatten() {
            let entry = &self.entries[*index as usize];
            if entry.media.is_none_or(|media| active[media as usize])
                && entry
                    .ancestors
                    .iter()
                    .all(|bit| bloom[usize::from(bit >> 6)] >> (bit & 63) & 1 == 1)
                && entry.selector.matches(node)
            {
                matched.push(*index);
            }
        }
        if matched.is_empty() && part.is_some() {
            return None;
        }
        matched.sort_unstable();
        matched.dedup();

        let mut style = INITIAL.clone();
        if let Some(parent) = parent {
            for prop in INHERITED.iter() {
                prop.copy(parent, &mut style);
            }
            style.variables = parent.variables.clone();
        }
        let ordered = || {
            let important = matched
                .iter()
                .rev()
                .filter(|index| self.entries[**index as usize].important);
            important
                .map(|index| (*index, true))
                .chain(matched.iter().rev().map(|index| (*index, false)))
                .flat_map(|(index, important)| {
                    let entry = &self.entries[index as usize];
                    let declarations = entry.declarations.iter().rev();
                    declarations
                        .filter(move |declaration| declaration.important == important)
                        .map(move |declaration| (entry, declaration))
                })
        };

        if matched.iter().any(|index| self.entries[*index as usize].custom) {
            let mut scope = VariableScope {
                raw: FxHashMap::default(),
                values: FxHashMap::default(),
                parent: parent.map(|parent| &*parent.variables),
                visiting: Vec::new(),
                cycle: None,
            };
            for (_, declaration) in ordered() {
                match &declaration.value {
                    DeclaredValue::Custom(name, _) | DeclaredValue::CustomWide(name, _) => {
                        scope.raw.entry(name).or_insert(&declaration.value);
                    }
                    _ => {}
                }
            }
            let names: Vec<&str> = scope.raw.keys().copied().collect();
            for name in names {
                scope.resolve(name);
            }
            style.variables = Arc::new(Variables {
                values: scope.values,
                parent: parent.map(|parent| parent.variables.clone()),
            });
        }

        let mut seen = PropSet::EMPTY;
        let mut reverted = PropSet::EMPTY;
        let mut parsed: Vec<(Arc<Longhands>, PropSet, &Entry)> = Vec::new();
        let mut wide: Vec<(PropSet, Wide)> = Vec::new();
        let mut deferred;
        for (entry, declaration) in ordered() {
            let mut open = declaration.props - seen;
            if !entry.base_origin {
                open = open - reverted;
            }
            if open.is_empty() {
                continue;
            }
            let longhands = match &declaration.value {
                DeclaredValue::Custom(..) | DeclaredValue::CustomWide(..) => continue,
                DeclaredValue::Wide(Wide::Revert) => {
                    if entry.base_origin {
                        seen |= open;
                    } else {
                        reverted |= open;
                    }
                    continue;
                }
                DeclaredValue::Wide(keyword) => {
                    seen |= open;
                    wide.push((open, *keyword));
                    continue;
                }
                DeclaredValue::Longhands(longhands) => longhands,
                DeclaredValue::Deferred(property, text) => {
                    let mut substitution = Substitution::default();
                    let mut lookup = |name: &str| style.variables.get(name).cloned();
                    seen |= open;
                    if !substitution.run(text, 0, &mut lookup) {
                        continue;
                    }
                    let text = substitution.text.trim();
                    let keyword = match text.to_ascii_lowercase().as_str() {
                        "inherit" => Some(Wide::Inherit),
                        "initial" => Some(Wide::Initial),
                        "unset" | "revert" | "revert-layer" => Some(Wide::Unset),
                        _ => None,
                    };
                    if let Some(keyword) = keyword {
                        wide.push((open, keyword));
                        continue;
                    }
                    let Some(longhands) = memo.parse(*property, declaration.props, text) else {
                        continue;
                    };
                    deferred = longhands;
                    &deferred
                }
            };
            seen |= open;
            parsed.push((longhands.clone(), open, entry));
        }

        let mut context = Context {
            width: env.width,
            height: env.height,
            font_size: parent.map_or(env.root_font_size, |parent| parent.font_size),
            root_font_size: root_font_size.unwrap_or(env.root_font_size),
            parent_weight: parent.map_or(400.0, |parent| parent.font_weight),
            color: parent.map_or(INITIAL.color, |parent| parent.color),
            element: Some(node),
            base_url: None,
        };
        if parent.is_none() {
            style.font_size = env.root_font_size;
        }
        const FONT_SIZE: PropSet = PropSet::of(&[Prop::FontSize]);
        const COLOR: PropSet = PropSet::of(&[Prop::Color]);
        for phase in [FONT_SIZE, COLOR, seen - (FONT_SIZE | COLOR)] {
            for (props, keyword) in &wide {
                for prop in (*props & phase).iter() {
                    let source = match keyword {
                        Wide::Initial => &*INITIAL,
                        Wide::Inherit => parent.unwrap_or(&INITIAL),
                        Wide::Unset | Wide::Revert => continue,
                    };
                    if *keyword == Wide::Initial && CURRENT.contains(prop) {
                        continue;
                    }
                    prop.copy(source, &mut style);
                }
            }
            for (longhands, props, entry) in &parsed {
                if (*props & phase).is_empty() {
                    continue;
                }
                context.base_url = entry.base_url.as_deref();
                let wanted = *props & phase;
                let mut done = PropSet::EMPTY;
                for longhand in longhands.iter() {
                    let prop = longhand.prop();
                    if wanted.contains(prop) {
                        longhand.apply(&mut style, &context);
                        done |= PropSet::of(&[prop]);
                    }
                }
                for prop in (wanted - done - CURRENT).iter() {
                    prop.copy(&INITIAL, &mut style);
                }
            }
            if phase == FONT_SIZE {
                context.font_size = style.font_size;
                if parent.is_none() {
                    context.root_font_size = style.font_size;
                }
            } else if phase == COLOR {
                context.color = style.color;
                style.border_color = Sides::all(style.color);
                style.outline_color = style.color;
                style.text_decoration_color = style.color;
            }
        }

        style.root_font_size = context.root_font_size;
        for (width, line) in [
            (&mut style.border_width.top, style.border_style.top),
            (&mut style.border_width.right, style.border_style.right),
            (&mut style.border_width.bottom, style.border_style.bottom),
            (&mut style.border_width.left, style.border_style.left),
            (&mut style.outline_width, style.outline_style),
        ] {
            *width = if line == LineStyle::None { 0.0 } else { width.max(0.0) };
        }
        let scrolls = |overflow| !matches!(overflow, Overflow::Visible | Overflow::Clip);
        if scrolls(style.overflow_x) && style.overflow_y == Overflow::Visible {
            style.overflow_y = Overflow::Auto;
        } else if scrolls(style.overflow_y) && style.overflow_x == Overflow::Visible {
            style.overflow_x = Overflow::Auto;
        }
        if part.is_some() && matches!(style.content, Content::Normal | Content::None) {
            return None;
        }
        Some(style)
    }
}

pub(crate) struct ComputeInput<'a> {
    pub env: &'a Env,
    pub active: &'a [bool],
    pub node: Node<'a>,
    pub parent: Option<&'a ComputedStyle>,
    pub part: Option<PseudoElement>,
    pub root_font_size: Option<f32>,
}

#[derive(Debug, Default)]
pub(crate) struct Memo(FxHashMap<(u128, Box<str>), Option<Arc<Longhands>>>);

impl Memo {
    fn parse(&mut self, property: Property, props: PropSet, text: &str) -> Option<Arc<Longhands>> {
        if self.0.len() > 1 << 14 {
            self.0.clear();
        }
        self.0
            .entry((props.bits(), text.into()))
            .or_insert_with(|| parse_longhands(property, text))
            .clone()
    }
}

struct VariableScope<'a> {
    raw: FxHashMap<&'a str, &'a DeclaredValue>,
    values: FxHashMap<Arc<str>, Option<Arc<str>>>,
    parent: Option<&'a Variables>,
    visiting: Vec<&'a str>,
    cycle: Option<usize>,
}

impl VariableScope<'_> {
    fn resolve(&mut self, name: &str) -> Option<Arc<str>> {
        if let Some(value) = self.values.get(name) {
            return value.clone();
        }
        let inherited = |scope: &Self| scope.parent.and_then(|parent| parent.get(name)).cloned();
        let Some((&key, &declared)) = self.raw.get_key_value(name) else {
            return inherited(self);
        };
        if let Some(position) = self.visiting.iter().position(|visiting| *visiting == name) {
            self.cycle = Some(self.cycle.map_or(position, |cycle| cycle.min(position)));
            return None;
        }
        if self.visiting.len() > MAX_VARIABLE_DEPTH {
            return None;
        }
        let depth = self.visiting.len();
        self.visiting.push(key);
        let (name, mut value) = match declared {
            DeclaredValue::Custom(name, text) => {
                let lower = |needle: &[u8]| {
                    text.as_bytes()
                        .windows(4)
                        .any(|window| window.eq_ignore_ascii_case(needle))
                };
                let value = if lower(b"var(") || lower(b"env(") {
                    let mut substitution = Substitution::default();
                    substitution
                        .run(text, 0, &mut |name| self.resolve(name))
                        .then(|| substitution.text.trim().into())
                } else {
                    Some(text.clone())
                };
                (name, value)
            }
            DeclaredValue::CustomWide(name, wide) => {
                (name, if *wide == Wide::Initial { None } else { inherited(self) })
            }
            _ => return None,
        };
        self.visiting.pop();
        if let Some(cycle) = self.cycle.filter(|cycle| *cycle <= depth) {
            value = None;
            if cycle == depth {
                self.cycle = None;
            }
        }
        self.values.insert(name.clone(), value.clone());
        value
    }
}
