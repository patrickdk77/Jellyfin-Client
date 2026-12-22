use std::sync::Arc;

use cssparser::{Parser, ParserInput, Token};
use rustc_hash::FxHashMap;
use smallvec::SmallVec;

use crate::{
    element::{Atom, Node, attribute_atom, bloom_bit, class_atom, fact, id_atom, tag_atom},
    value::{Result, invalid},
};

const MAX_DEPTH: usize = 12;
const MAX_COMPOUNDS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Operator {
    Present,
    Equal,
    Word,
    Language,
    Prefix,
    Suffix,
    Contains,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum AttributeSource {
    Class,
    Id,
    Named(Atom),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct AttributeTest {
    pub source: AttributeSource,
    operator: Operator,
    value: Box<str>,
    ignore_case: bool,
}

impl AttributeTest {
    fn parse<'i>(input: &mut Parser<'i, '_>) -> Result<'i, Self> {
        let name = input.expect_ident()?.to_ascii_lowercase();
        let source = match name.as_str() {
            "class" => AttributeSource::Class,
            "id" => AttributeSource::Id,
            _ => AttributeSource::Named(attribute_atom(&name)),
        };
        if input.is_exhausted() {
            return Ok(Self {
                source,
                operator: Operator::Present,
                value: Box::default(),
                ignore_case: false,
            });
        }
        let operator = match input.next()? {
            Token::Delim('=') => Operator::Equal,
            Token::IncludeMatch => Operator::Word,
            Token::DashMatch => Operator::Language,
            Token::PrefixMatch => Operator::Prefix,
            Token::SuffixMatch => Operator::Suffix,
            Token::SubstringMatch => Operator::Contains,
            _ => return Err(invalid(input)),
        };
        let start = input.position();
        let value: Box<str> = match input.next()? {
            Token::Ident(text) | Token::QuotedString(text) => (&**text).into(),
            Token::Number { .. } | Token::Dimension { .. } => input.slice_from(start).trim().into(),
            _ => return Err(invalid(input)),
        };
        let mut ignore_case = false;
        if let Ok(flag) = input.try_parse(|input| input.expect_ident_cloned()) {
            ignore_case = flag.eq_ignore_ascii_case("i");
        }
        Ok(Self {
            source,
            operator,
            value,
            ignore_case,
        })
    }

    pub fn test(&self, actual: &str) -> bool {
        let compare = |actual: &str, expected: &str| match self.operator {
            Operator::Present => true,
            Operator::Equal => actual == expected,
            Operator::Word => actual.split_ascii_whitespace().any(|word| word == expected),
            Operator::Language => actual
                .strip_prefix(expected)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('-')),
            Operator::Prefix => !expected.is_empty() && actual.starts_with(expected),
            Operator::Suffix => !expected.is_empty() && actual.ends_with(expected),
            Operator::Contains => !expected.is_empty() && actual.contains(expected),
        };
        if self.ignore_case {
            compare(&actual.to_ascii_lowercase(), &self.value.to_ascii_lowercase())
        } else {
            compare(actual, &self.value)
        }
    }

    pub fn matches(&self, node: Node<'_>) -> bool {
        match self.source {
            AttributeSource::Class => node.class_text(),
            AttributeSource::Id => node.id_text(),
            AttributeSource::Named(name) => node.attribute(name),
        }
        .is_some_and(|actual| self.test(actual))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Nth {
    step: i32,
    offset: i32,
    reverse: bool,
    of_type: bool,
}

impl Nth {
    pub fn matches(self, node: Node<'_>) -> bool {
        let siblings = &node.element().siblings;
        let (index, count) = if self.of_type {
            (siblings.type_index, siblings.type_count)
        } else {
            (siblings.index, siblings.count)
        };
        let position = if self.reverse {
            count.saturating_sub(index)
        } else {
            index + 1
        } as i64;
        let distance = position - i64::from(self.offset);
        match i64::from(self.step) {
            0 => distance == 0,
            step => distance % step == 0 && distance / step >= 0,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) enum Simple {
    Atom(Atom),
    Attribute(Box<AttributeTest>),
    Fact(u16),
    Nth(Nth),
    Root,
    Scope,
    Never,
    Is(Arc<[Complex]>),
    Not(Arc<[Complex]>),
    Has(Arc<[Complex]>),
}

impl Simple {
    pub fn matches(&self, node: Node<'_>) -> bool {
        match self {
            Self::Atom(atom) => node.atoms().contains(atom),
            Self::Attribute(test) => test.matches(node),
            Self::Fact(fact) => node.element().facts & fact != 0,
            Self::Nth(nth) => nth.matches(node),
            Self::Root => node.element().parent.is_none(),
            Self::Scope => node.index == node.scope,
            Self::Never => false,
            Self::Is(branches) => branches.iter().any(|branch| branch.matches(node)),
            Self::Not(branches) => !branches.iter().any(|branch| branch.matches(node)),
            Self::Has(branches) => {
                let Some((outline, scope)) = &node.element().outline else {
                    return false;
                };
                let Some(host) = outline.tree.elements.get(*scope as usize) else {
                    return false;
                };
                let inside = scope + 1..host.end;
                branches.iter().any(|branch| {
                    let matches = |index: u32| {
                        let mut node = outline.tree.node(index);
                        node.scope = *scope;
                        branch.matches(node)
                    };
                    let Some(atoms) = branch.buckets(&FxHashMap::default()) else {
                        return inside.clone().any(matches);
                    };
                    atoms.iter().any(|atom| {
                        let nodes = outline.with_atom(*atom);
                        let start = nodes.partition_point(|index| *index < inside.start);
                        nodes[start..]
                            .iter()
                            .take_while(|index| **index < inside.end)
                            .any(|index| matches(*index))
                    })
                })
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Combinator {
    Descendant,
    Child,
    Next,
    Later,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PseudoElement {
    Before,
    After,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    Element,
    Pseudo(PseudoElement),
    Inert,
}

pub(crate) type Compound = SmallVec<[Simple; 2]>;

#[derive(Clone, Debug)]
pub(crate) struct Complex {
    pub compounds: Vec<Compound>,
    pub combinators: Vec<Combinator>,
    pub specificity: u32,
    pub part: Part,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Matched,
    RetryLater,
    RetryDescendant,
    Impossible,
}

impl Complex {
    pub fn matches(&self, node: Node<'_>) -> bool {
        self.step(0, node) == Outcome::Matched
    }

    fn step(&self, index: usize, node: Node<'_>) -> Outcome {
        if !self.compounds[index].iter().all(|simple| simple.matches(node)) {
            return Outcome::RetryLater;
        }
        let Some(combinator) = self.combinators.get(index) else {
            return Outcome::Matched;
        };
        let mut current = node;
        loop {
            let candidate = match combinator {
                Combinator::Descendant | Combinator::Child => current.parent(),
                Combinator::Later => current.previous(),
                Combinator::Next => current
                    .previous()
                    .filter(|previous| previous.element().siblings.index + 1 == current.element().siblings.index),
            };
            let Some(candidate) = candidate else {
                return if matches!(combinator, Combinator::Descendant | Combinator::Child) {
                    Outcome::Impossible
                } else {
                    Outcome::RetryDescendant
                };
            };
            let outcome = self.step(index + 1, candidate);
            match (outcome, combinator) {
                (Outcome::Matched | Outcome::Impossible, _)
                | (_, Combinator::Next)
                | (Outcome::RetryDescendant, Combinator::Later) => return outcome,
                (_, Combinator::Child) => return Outcome::RetryDescendant,
                _ => current = candidate,
            }
        }
    }

    pub fn ancestor_bits(&self, bits: &mut SmallVec<[u16; 4]>) {
        for (index, compound) in self.compounds.iter().enumerate() {
            let above = index > 0 && matches!(self.combinators[index - 1], Combinator::Descendant | Combinator::Child);
            for simple in compound {
                match simple {
                    Simple::Atom(atom) if above => bits.push(bloom_bit(*atom)),
                    Simple::Is(branches) if branches.len() == 1 => {
                        if above && let Some(subject) = branches[0].compounds.first() {
                            bits.extend(subject.iter().filter_map(|simple| match simple {
                                Simple::Atom(atom) => Some(bloom_bit(*atom)),
                                _ => None,
                            }));
                        }
                        branches[0].ancestor_bits(bits);
                    }
                    _ => {}
                }
            }
        }
    }

    pub fn buckets(&self, frequency: &FxHashMap<Atom, u32>) -> Option<SmallVec<[Atom; 2]>> {
        Self::compound_buckets(self.compounds.first()?, frequency)
    }

    pub fn compound_buckets(subject: &Compound, frequency: &FxHashMap<Atom, u32>) -> Option<SmallVec<[Atom; 2]>> {
        let atoms = subject.iter().filter_map(|simple| match simple {
            Simple::Atom(atom) => Some(*atom),
            _ => None,
        });
        if let Some(atom) = atoms.min_by_key(|atom| frequency.get(atom).copied().unwrap_or(0)) {
            return Some(SmallVec::from_slice(&[atom]));
        }
        subject.iter().find_map(|simple| {
            let Simple::Is(branches) = simple else {
                return None;
            };
            let mut atoms = SmallVec::new();
            for branch in &**branches {
                atoms.extend(branch.buckets(frequency)?);
            }
            Some(atoms)
        })
    }
}

#[derive(Clone, Debug)]
pub struct Selector {
    pub(crate) branches: Vec<Complex>,
}

impl Selector {
    pub fn parse(text: &str) -> Option<Self> {
        let mut input = ParserInput::new(text);
        let branches = Parser::new(&mut input)
            .parse_comma_separated(|input| SelectorParser::default().complex(input, false))
            .ok()?;
        branches
            .iter()
            .all(|branch| branch.part == Part::Element)
            .then_some(Self { branches })
    }
}

const ID: u32 = 1 << 20;
const CLASS: u32 = 1 << 10;
const TAG: u32 = 1;

fn add(a: u32, b: u32) -> u32 {
    [ID, CLASS, TAG]
        .into_iter()
        .map(|unit| ((a / unit % 1024) + (b / unit % 1024)).min(1023) * unit)
        .sum()
}

#[derive(Clone, Default)]
pub(crate) struct SelectorParser {
    pub parents: Option<Arc<[Complex]>>,
    pub depth: usize,
    pub in_has: bool,
}

struct Parsed {
    compound: Compound,
    specificity: u32,
    part: Part,
    nested: bool,
}

impl SelectorParser {
    pub fn complex<'i>(&self, input: &mut Parser<'i, '_>, relative: bool) -> Result<'i, Complex> {
        if self.depth > MAX_DEPTH {
            return Err(invalid(input));
        }
        input.skip_whitespace();
        let mut compounds: Vec<Compound> = Vec::new();
        let mut combinators = Vec::new();
        let mut specificity = 0;
        let mut nested = false;
        let leading = input.try_parse(Self::combinator).ok();
        if leading.is_some() && !relative && self.parents.is_none() {
            return Err(invalid(input));
        }
        if relative && matches!(leading, Some(Combinator::Next | Combinator::Later)) {
            return Err(invalid(input));
        }
        let part = loop {
            input.skip_whitespace();
            let parsed = self.compound(input)?;
            specificity = add(specificity, parsed.specificity);
            nested |= parsed.nested;
            compounds.push(parsed.compound);
            let spaced = input.try_parse(|input| input.expect_whitespace().map(|_| ())).is_ok();
            input.skip_whitespace();
            if input.is_exhausted() {
                break parsed.part;
            }
            if parsed.part != Part::Element || compounds.len() == MAX_COMPOUNDS {
                return Err(invalid(input));
            }
            combinators.push(match input.try_parse(Self::combinator) {
                Ok(combinator) => combinator,
                Err(_) if spaced => Combinator::Descendant,
                Err(error) => return Err(error),
            });
        };
        compounds.reverse();
        combinators.reverse();
        let anchor = if relative {
            Some((Simple::Scope, 0))
        } else {
            self.parents
                .as_ref()
                .filter(|_| leading.is_some() || !nested)
                .map(|parents| (Simple::Is(parents.clone()), Self::highest(parents)))
        };
        if let Some((anchor, weight)) = anchor {
            compounds.push(SmallVec::from_iter([anchor]));
            combinators.push(leading.unwrap_or(Combinator::Descendant));
            specificity = add(specificity, weight);
        }
        Ok(Complex {
            compounds,
            combinators,
            specificity,
            part,
        })
    }

    fn highest(branches: &[Complex]) -> u32 {
        branches.iter().map(|branch| branch.specificity).max().unwrap_or(0)
    }

    fn combinator<'i>(input: &mut Parser<'i, '_>) -> Result<'i, Combinator> {
        Ok(match input.next()? {
            Token::Delim('>') => Combinator::Child,
            Token::Delim('+') => Combinator::Next,
            Token::Delim('~') => Combinator::Later,
            _ => return Err(invalid(input)),
        })
    }

    fn compound<'i>(&self, input: &mut Parser<'i, '_>) -> Result<'i, Parsed> {
        let mut parsed = Parsed {
            compound: SmallVec::new(),
            specificity: 0,
            part: Part::Element,
            nested: false,
        };
        let start = input.position();
        loop {
            let state = input.state();
            let first = input.position() == start;
            let (simple, weight) = match input.next_including_whitespace().cloned() {
                Ok(Token::Ident(name)) if first => (Simple::Atom(tag_atom(&name)), TAG),
                Ok(Token::Delim('*')) if first => continue,
                Ok(Token::Delim('&')) => {
                    parsed.nested = true;
                    match &self.parents {
                        Some(parents) => (Simple::Is(parents.clone()), Self::highest(parents)),
                        None => (Simple::Root, 0),
                    }
                }
                Ok(Token::IDHash(name)) => (Simple::Atom(id_atom(&name)), ID),
                Ok(Token::Delim('.')) => match input.next_including_whitespace()? {
                    Token::Ident(name) => (Simple::Atom(class_atom(name)), CLASS),
                    _ => return Err(invalid(input)),
                },
                Ok(Token::SquareBracketBlock) => {
                    let test = input.parse_nested_block(AttributeTest::parse)?;
                    (Simple::Attribute(Box::new(test)), CLASS)
                }
                Ok(Token::Colon) => {
                    let mut element = input.try_parse(|input| input.expect_colon()).is_ok();
                    let (name, function) = match input.next_including_whitespace()?.clone() {
                        Token::Ident(name) => (name, false),
                        Token::Function(name) => (name, true),
                        _ => return Err(invalid(input)),
                    };
                    let name = name.to_ascii_lowercase();
                    element |= matches!(name.as_str(), "before" | "after" | "first-line" | "first-letter");
                    if element {
                        if function {
                            input.parse_nested_block(|input| {
                                while input.next().is_ok() {}
                                Ok::<_, cssparser::ParseError<'i, ()>>(())
                            })?;
                        }
                        parsed.part = match (name.as_str(), parsed.part) {
                            ("before", Part::Element) => Part::Pseudo(PseudoElement::Before),
                            ("after", Part::Element) => Part::Pseudo(PseudoElement::After),
                            _ => Part::Inert,
                        };
                        parsed.specificity = add(parsed.specificity, TAG);
                        continue;
                    }
                    if parsed.part != Part::Element {
                        parsed.part = Part::Inert;
                    }
                    let (simple, weight) = if function {
                        input.parse_nested_block(|input| self.function(&name, input, &mut parsed.nested))?
                    } else {
                        let nth = |reverse, of_type| {
                            Simple::Nth(Nth {
                                step: 0,
                                offset: 1,
                                reverse,
                                of_type,
                            })
                        };
                        let both = |of_type| {
                            Simple::Is(Arc::new([Complex {
                                compounds: vec![SmallVec::from_iter([nth(false, of_type), nth(true, of_type)])],
                                combinators: Vec::new(),
                                specificity: 0,
                                part: Part::Element,
                            }]))
                        };
                        let simple = match name.as_str() {
                            "hover" => Simple::Fact(fact::HOVER),
                            "focus" => Simple::Fact(fact::FOCUS),
                            "focus-within" => Simple::Fact(fact::FOCUS_WITHIN),
                            "focus-visible" => Simple::Fact(fact::FOCUS_VISIBLE),
                            "active" => Simple::Fact(fact::ACTIVE),
                            "checked" => Simple::Fact(fact::CHECKED),
                            "disabled" => Simple::Fact(fact::DISABLED),
                            "empty" => Simple::Fact(fact::EMPTY),
                            "enabled" => Simple::Not(Arc::new([Complex {
                                compounds: vec![SmallVec::from_iter([Simple::Fact(fact::DISABLED)])],
                                combinators: Vec::new(),
                                specificity: 0,
                                part: Part::Element,
                            }])),
                            "first-child" => nth(false, false),
                            "last-child" => nth(true, false),
                            "only-child" => both(false),
                            "first-of-type" => nth(false, true),
                            "last-of-type" => nth(true, true),
                            "only-of-type" => both(true),
                            "root" | "scope" => Simple::Root,
                            "link" | "any-link" | "-webkit-any-link" => Simple::Atom(tag_atom("a")),
                            "visited"
                            | "target"
                            | "target-current"
                            | "autofill"
                            | "-webkit-autofill"
                            | "invalid"
                            | "valid"
                            | "user-invalid"
                            | "user-valid"
                            | "in-range"
                            | "out-of-range"
                            | "required"
                            | "optional"
                            | "read-only"
                            | "read-write"
                            | "indeterminate"
                            | "default"
                            | "placeholder-shown"
                            | "fullscreen"
                            | "-webkit-full-screen"
                            | "modal"
                            | "open"
                            | "popover-open"
                            | "picture-in-picture"
                            | "playing"
                            | "paused"
                            | "host"
                            | "defined"
                            | "horizontal"
                            | "vertical"
                            | "-moz-focusring"
                            | "-moz-placeholder"
                            | "-ms-input-placeholder"
                            | "-moz-ui-invalid"
                            | "-moz-range-track"
                            | "-moz-range-thumb" => Simple::Never,
                            _ => return Err(invalid(input)),
                        };
                        (simple, CLASS)
                    };
                    (simple, weight)
                }
                _ => {
                    input.reset(&state);
                    break;
                }
            };
            parsed.specificity = add(parsed.specificity, weight);
            parsed.compound.push(simple);
        }
        if input.position() == start {
            return Err(invalid(input));
        }
        Ok(parsed)
    }

    fn function<'i>(&self, name: &str, input: &mut Parser<'i, '_>, nested: &mut bool) -> Result<'i, (Simple, u32)> {
        let inner = Self {
            depth: self.depth + 1,
            ..self.clone()
        };
        let plain = Self {
            parents: None,
            ..inner.clone()
        };
        match name {
            "nth-child" | "nth-last-child" | "nth-of-type" | "nth-last-of-type" => {
                let (step, offset) = cssparser::parse_nth(input)?;
                input.expect_exhausted()?;
                let nth = Nth {
                    step,
                    offset,
                    reverse: name.contains("last"),
                    of_type: name.ends_with("type"),
                };
                Ok((Simple::Nth(nth), CLASS))
            }
            "is" | "where" | "matches" | "-webkit-any" | "-moz-any" | "not" => {
                let uses_parent = {
                    let state = input.state();
                    let mut found = false;
                    while let Ok(token) = input.next() {
                        found |= matches!(token, Token::Delim('&'));
                    }
                    input.reset(&state);
                    found
                };
                let parser = if uses_parent { &inner } else { &plain };
                *nested |= uses_parent;
                let parse = |input: &mut Parser<'i, '_>| parser.complex(input, false);
                let mut branches = if name == "not" {
                    input.parse_comma_separated(parse)?
                } else {
                    input.parse_comma_separated_ignoring_errors(parse)
                };
                branches.retain(|branch| branch.part == Part::Element);
                if branches.is_empty() && name != "not" {
                    return Err(invalid(input));
                }
                let weight = if name == "where" { 0 } else { Self::highest(&branches) };
                let branches = branches.into();
                Ok((
                    if name == "not" {
                        Simple::Not(branches)
                    } else {
                        Simple::Is(branches)
                    },
                    weight,
                ))
            }
            "has" if !self.in_has => {
                let parser = Self { in_has: true, ..plain };
                let mut branches = input.parse_comma_separated(|input| parser.complex(input, true))?;
                branches.retain(|branch| branch.part == Part::Element);
                let weight = Self::highest(&branches);
                Ok((Simple::Has(branches.into()), weight))
            }
            "lang" => {
                input.parse_comma_separated(|input| input.expect_ident_or_string().map(|_| ()).map_err(Into::into))?;
                Ok((Simple::Never, CLASS))
            }
            "dir" => {
                let ltr = input.expect_ident()?.eq_ignore_ascii_case("ltr");
                let never = Complex {
                    compounds: vec![SmallVec::from_iter([Simple::Never])],
                    combinators: Vec::new(),
                    specificity: 0,
                    part: Part::Element,
                };
                let simple = if ltr {
                    Simple::Not(Arc::new([never]))
                } else {
                    Simple::Never
                };
                Ok((simple, CLASS))
            }
            "host" | "host-context" | "state" => {
                while input.next().is_ok() {}
                Ok((Simple::Never, CLASS))
            }
            _ => Err(invalid(input)),
        }
    }

    pub fn list<'i>(&self, input: &mut Parser<'i, '_>) -> Result<'i, (Vec<Complex>, Vec<String>)> {
        let mut dropped = Vec::new();
        let parsed = input.parse_comma_separated(|input| {
            let start = input.position();
            let result = self.complex(input, false);
            if result.is_err() {
                while input.next().is_ok() {}
                dropped.push(input.slice_from(start).trim().to_owned());
            }
            Ok::<_, cssparser::ParseError<'i, ()>>(result.ok())
        })?;
        Ok((parsed.into_iter().flatten().collect(), dropped))
    }
}
