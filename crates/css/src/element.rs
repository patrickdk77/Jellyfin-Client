use std::{
    hash::{Hash, Hasher},
    ops::Range,
    sync::{Arc, OnceLock},
};

use rustc_hash::{FxHashMap, FxHasher};

pub(crate) type Atom = u64;

pub(crate) const BLOOM_WORDS: usize = 8;

pub(crate) mod fact {
    pub const HOVER: u16 = 1;
    pub const FOCUS: u16 = 1 << 1;
    pub const FOCUS_WITHIN: u16 = 1 << 2;
    pub const FOCUS_VISIBLE: u16 = 1 << 3;
    pub const ACTIVE: u16 = 1 << 4;
    pub const CHECKED: u16 = 1 << 5;
    pub const DISABLED: u16 = 1 << 6;
    pub const EMPTY: u16 = 1 << 7;
}

pub(crate) fn mix(a: u64, b: u64) -> u64 {
    let product = u128::from(a ^ 0xa076_1d64_78bd_642f) * u128::from(b ^ 0xe703_7ed1_a0b4_28db);
    (product as u64) ^ (product >> 64) as u64
}

fn atom(kind: u64, text: &str) -> Atom {
    let mut hasher = FxHasher::default();
    text.hash(&mut hasher);
    mix(hasher.finish(), kind)
}

pub(crate) fn tag_atom(name: &str) -> Atom {
    if name.bytes().any(|b| b.is_ascii_uppercase()) {
        atom(1, &name.to_ascii_lowercase())
    } else {
        atom(1, name)
    }
}

pub(crate) fn id_atom(name: &str) -> Atom {
    atom(2, name)
}

pub(crate) fn class_atom(name: &str) -> Atom {
    atom(3, name)
}

pub(crate) fn attribute_atom(name: &str) -> Atom {
    if name.bytes().any(|b| b.is_ascii_uppercase()) {
        atom(4, &name.to_ascii_lowercase())
    } else {
        atom(4, name)
    }
}

pub(crate) fn bloom_bit(atom: Atom) -> u16 {
    (atom >> 55) as u16
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct State {
    pub hover: bool,
    pub focus: bool,
    pub focus_within: bool,
    pub focus_visible: bool,
    pub active: bool,
    pub checked: bool,
    pub disabled: bool,
    pub empty: bool,
}

impl State {
    fn facts(self) -> u16 {
        [
            (self.hover, fact::HOVER),
            (self.focus, fact::FOCUS),
            (self.focus_within, fact::FOCUS_WITHIN),
            (self.focus_visible, fact::FOCUS_VISIBLE),
            (self.active, fact::ACTIVE),
            (self.checked, fact::CHECKED),
            (self.disabled, fact::DISABLED),
            (self.empty, fact::EMPTY),
        ]
        .into_iter()
        .filter(|(set, _)| *set)
        .fold(0, |facts, (_, bit)| facts | bit)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ElementInfo<'a> {
    pub tag: &'a str,
    pub id: &'a str,
    pub classes: &'a [&'a str],
    pub attributes: &'a [(&'a str, &'a str)],
    pub state: State,
    pub outline: Option<(&'a Arc<Outline>, usize)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SiblingInfo {
    pub index: usize,
    pub count: usize,
    pub type_index: usize,
    pub type_count: usize,
}

impl SiblingInfo {
    pub const ONLY: Self = Self::new(0, 1);

    pub const fn new(index: usize, count: usize) -> Self {
        Self {
            index,
            count,
            type_index: index,
            type_count: count,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Element {
    pub parent: Option<u32>,
    pub previous: Option<u32>,
    pub last_child: Option<u32>,
    pub facts: u16,
    pub siblings: SiblingInfo,
    pub outline: Option<(Arc<Outline>, u32)>,
    pub end: u32,
    pub bloom: [u64; BLOOM_WORDS],
    pub key: u64,
    pub next_chain: u64,
    atoms: Range<u32>,
    attributes: Range<u32>,
    class_text: Range<u32>,
    id_text: Range<u32>,
    text_end: u32,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Tree {
    pub elements: Vec<Element>,
    atoms: Vec<Atom>,
    attributes: Vec<(Atom, Range<u32>)>,
    text: String,
}

impl Tree {
    pub fn push(&mut self, parent: Option<u32>, info: &ElementInfo<'_>, siblings: SiblingInfo) -> u32 {
        let index = self.elements.len() as u32;
        let (atoms, attributes) = (self.atoms.len() as u32, self.attributes.len() as u32);
        self.atoms.push(tag_atom(info.tag));
        let id_start = self.text.len() as u32;
        if !info.id.is_empty() {
            self.atoms.push(id_atom(info.id));
            self.text.push_str(info.id);
        }
        let class_start = self.text.len() as u32;
        for (position, class) in info.classes.iter().enumerate() {
            if position > 0 {
                self.text.push(' ');
            }
            self.atoms.push(class_atom(class));
            self.text.push_str(class);
        }
        let class_end = self.text.len() as u32;
        for (name, value) in info.attributes {
            let start = self.text.len() as u32;
            self.text.push_str(value);
            self.attributes
                .push((attribute_atom(name), start..self.text.len() as u32));
        }
        let mut bloom = [0; BLOOM_WORDS];
        let mut previous = None;
        if let Some(parent) = parent {
            let parent = &mut self.elements[parent as usize];
            previous = parent.last_child.replace(index);
            bloom = parent.bloom;
            for atom in &self.atoms[parent.atoms.start as usize..parent.atoms.end as usize] {
                let bit = bloom_bit(*atom);
                bloom[usize::from(bit >> 6)] |= 1 << (bit & 63);
            }
        }
        previous = previous.filter(|previous| self.elements[*previous as usize].siblings.index < siblings.index);
        self.elements.push(Element {
            parent,
            previous,
            last_child: None,
            facts: info.state.facts(),
            siblings,
            outline: info.outline.map(|(outline, index)| (outline.clone(), index as u32)),
            end: index + 1,
            bloom,
            key: 0,
            next_chain: 0,
            atoms: atoms..self.atoms.len() as u32,
            attributes: attributes..self.attributes.len() as u32,
            class_text: class_start..class_end,
            id_text: id_start..class_start,
            text_end: self.text.len() as u32,
        });
        let mut ancestor = parent;
        while let Some(node) = ancestor {
            let element = &mut self.elements[node as usize];
            element.end = index + 1;
            ancestor = element.parent;
        }
        index
    }

    pub fn drop_children(&mut self, node: u32) {
        let element = &mut self.elements[node as usize];
        element.last_child = None;
        self.atoms.truncate(element.atoms.end as usize);
        self.attributes.truncate(element.attributes.end as usize);
        self.text.truncate(element.text_end as usize);
        self.elements.truncate(node as usize + 1);
    }

    pub fn clear(&mut self) {
        self.elements.clear();
        self.atoms.clear();
        self.attributes.clear();
        self.text.clear();
    }

    pub fn node(&self, index: u32) -> Node<'_> {
        Node {
            tree: self,
            index,
            scope: 0,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Node<'a> {
    tree: &'a Tree,
    pub index: u32,
    pub scope: u32,
}

impl<'a> Node<'a> {
    pub fn element(self) -> &'a Element {
        &self.tree.elements[self.index as usize]
    }

    pub fn atoms(self) -> &'a [Atom] {
        let range = &self.element().atoms;
        &self.tree.atoms[range.start as usize..range.end as usize]
    }

    pub fn parent(self) -> Option<Self> {
        self.element().parent.map(|index| Self { index, ..self })
    }

    pub fn previous(self) -> Option<Self> {
        self.element().previous.map(|index| Self { index, ..self })
    }

    fn slice(self, range: &Range<u32>) -> &'a str {
        &self.tree.text[range.start as usize..range.end as usize]
    }

    pub fn class_text(self) -> Option<&'a str> {
        Some(self.slice(&self.element().class_text)).filter(|text| !text.is_empty())
    }

    pub fn id_text(self) -> Option<&'a str> {
        Some(self.slice(&self.element().id_text)).filter(|text| !text.is_empty())
    }

    pub fn attributes(self) -> impl Iterator<Item = (Atom, &'a str)> {
        let range = &self.element().attributes;
        self.tree.attributes[range.start as usize..range.end as usize]
            .iter()
            .map(move |(name, value)| (*name, self.slice(value)))
    }

    pub fn attribute(self, name: Atom) -> Option<&'a str> {
        self.attributes()
            .find(|(candidate, _)| *candidate == name)
            .map(|(_, value)| value)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Outline {
    pub(crate) tree: Tree,
    index: OnceLock<FxHashMap<Atom, Vec<u32>>>,
}

impl Outline {
    pub fn push(&mut self, parent: Option<usize>, info: &ElementInfo<'_>, siblings: SiblingInfo) -> usize {
        self.index.take();
        self.tree.push(parent.map(|parent| parent as u32), info, siblings) as usize
    }

    pub(crate) fn with_atom(&self, atom: Atom) -> &[u32] {
        let index = self.index.get_or_init(|| {
            let mut index: FxHashMap<Atom, Vec<u32>> = FxHashMap::default();
            for node in 0..self.tree.elements.len() as u32 {
                for atom in self.tree.node(node).atoms() {
                    index.entry(*atom).or_default().push(node);
                }
            }
            index
        });
        index.get(&atom).map_or(&[], Vec::as_slice)
    }
}
