use std::sync::Arc;

use rustc_hash::FxHashMap;

use crate::{
    cascade::{ComputeInput, Engine, Memo, Signature},
    element::{Atom, ElementInfo, Outline, SiblingInfo, Tree, class_atom, mix},
    media::Env,
    selector::{PseudoElement, Selector},
    style::ComputedStyle,
};

const MAX_STYLES: usize = 1 << 14;
const MAX_SIGNATURES: usize = 1 << 16;

type Styles = FxHashMap<u64, Option<Arc<ComputedStyle>>>;

#[derive(Debug, Default)]
pub struct StyleCache {
    engine: u64,
    env: Env,
    active: Vec<bool>,
    fresh: Styles,
    stale: Styles,
    signatures: FxHashMap<u64, Signature>,
    memo: Memo,
    outline: Option<Arc<Outline>>,
    has: FxHashMap<(u32, u32), bool>,
    tree: Tree,
}

impl StyleCache {
    fn style(
        &mut self,
        key: u64,
        compute: impl FnOnce(&Tree, &[bool], &mut Memo) -> Option<ComputedStyle>,
    ) -> Option<Arc<ComputedStyle>> {
        if let Some(style) = self.fresh.get(&key) {
            return style.clone();
        }
        let style = match self.stale.remove(&key) {
            Some(style) => style,
            None => compute(&self.tree, &self.active, &mut self.memo).map(Arc::new),
        };
        if self.fresh.len() >= MAX_STYLES {
            self.stale = std::mem::take(&mut self.fresh);
        }
        self.fresh.insert(key, style.clone());
        style
    }
}

struct Frame {
    node: u32,
    style: Arc<ComputedStyle>,
}

pub struct Walker<'a> {
    engine: &'a Engine,
    env: &'a Env,
    cache: &'a mut StyleCache,
    stack: Vec<Frame>,
}

impl<'a> Walker<'a> {
    pub fn new(engine: &'a Engine, env: &'a Env, cache: &'a mut StyleCache) -> Self {
        if cache.engine != engine.id || cache.env != *env {
            cache.fresh.clear();
            cache.stale.clear();
            cache.active = engine.active_media(env);
            if cache.engine != engine.id {
                cache.signatures.clear();
                cache.has.clear();
            }
            cache.engine = engine.id;
            cache.env = *env;
        }
        cache.tree.clear();
        Self {
            engine,
            env,
            cache,
            stack: Vec::new(),
        }
    }

    pub fn enter(&mut self, info: &ElementInfo<'_>, siblings: SiblingInfo) -> Arc<ComputedStyle> {
        let Self {
            engine,
            env,
            cache,
            stack,
        } = self;
        let parent = stack.last();
        if parent.is_none() {
            cache.tree.clear();
        }
        let index = cache.tree.push(parent.map(|frame| frame.node), info, siblings);
        let node = cache.tree.node(index);
        let element = node.element();

        let mut raw: Atom = node.atoms().iter().fold(0, |raw, atom| mix(raw, *atom));
        for (name, value) in node.attributes().filter(|(name, _)| engine.observes(*name)) {
            raw = mix(raw, mix(name, class_atom(value)));
        }
        if cache.signatures.len() > MAX_SIGNATURES {
            cache.signatures.clear();
        }
        let signature = cache.signatures.entry(raw).or_insert_with(|| engine.signature(node));

        let mut key = mix(signature.key, u64::from(element.facts & signature.facts));
        for formula in &*signature.nth {
            key = mix(key, u64::from(formula.matches(node)) + 1);
        }
        if let Some((outline, scope)) = element.outline.as_ref().filter(|_| !signature.has.is_empty()) {
            if !cache.outline.as_ref().is_some_and(|known| Arc::ptr_eq(known, outline)) {
                cache.outline = Some(outline.clone());
                cache.has.clear();
            }
            for id in &*signature.has {
                let has = &mut cache.has;
                let matches = *has
                    .entry((*scope, *id))
                    .or_insert_with(|| engine.has_matches(*id, node));
                key = mix(key, u64::from(matches) + 1);
            }
        }
        let mut chain = 1;
        if let Some(previous) = node.previous() {
            let previous = previous.element();
            chain = previous.next_chain;
            if signature.previous {
                key = mix(key, previous.key);
            }
            if signature.preceding {
                key = mix(key, chain);
            }
        }
        key = mix(
            parent.map_or(0, |parent| cache.tree.elements[parent.node as usize].key),
            key,
        );
        let previous_key = node.previous().map(|previous| previous.element().key);
        let element = &mut cache.tree.elements[index as usize];
        element.key = key;
        element.next_chain = if previous_key == Some(key) {
            chain
        } else {
            mix(chain, key)
        };

        let root_font_size = stack.first().map(|frame| frame.style.font_size);
        let style = cache.style(key, |tree, active, memo| {
            engine.compute(
                ComputeInput {
                    env,
                    active,
                    node: tree.node(index),
                    parent: parent.map(|frame| &*frame.style),
                    part: None,
                    root_font_size,
                },
                memo,
            )
        });
        let style = style.unwrap_or_default();
        stack.push(Frame {
            node: index,
            style: style.clone(),
        });
        style
    }

    pub fn pseudo(&mut self, part: PseudoElement) -> Option<Arc<ComputedStyle>> {
        let frame = self.stack.last()?;
        let salt = match part {
            PseudoElement::Before => 1,
            PseudoElement::After => 2,
        };
        let key = mix(self.cache.tree.elements[frame.node as usize].key, salt);
        let root_font_size = self.stack.first().map(|frame| frame.style.font_size);
        self.cache.style(key, |tree, active, memo| {
            self.engine.compute(
                ComputeInput {
                    env: self.env,
                    active,
                    node: tree.node(frame.node),
                    parent: Some(&frame.style),
                    part: Some(part),
                    root_font_size,
                },
                memo,
            )
        })
    }

    pub fn leave(&mut self) {
        if let Some(frame) = self.stack.pop() {
            self.cache.tree.drop_children(frame.node);
        }
    }

    pub fn matches(&self, selector: &Selector) -> bool {
        self.stack.last().is_some_and(|frame| {
            let node = self.cache.tree.node(frame.node);
            selector.branches.iter().any(|branch| branch.matches(node))
        })
    }
}
