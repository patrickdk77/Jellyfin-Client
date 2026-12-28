use serde::{Deserialize, Serialize};

use crate::api::Item;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

impl Repeat {
    pub fn server_name(self) -> &'static str {
        match self {
            Self::Off => "RepeatNone",
            Self::All => "RepeatAll",
            Self::One => "RepeatOne",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub id: u64,
    pub item: Item,
}

#[derive(Clone, Debug, Default)]
pub struct Queue {
    entries: Vec<Entry>,
    order: Vec<u64>,
    current: Option<u64>,
    shuffled: bool,
    pub repeat: Repeat,
    next_id: u64,
}

impl Queue {
    fn make(&mut self, items: Vec<Item>) -> Vec<Entry> {
        items
            .into_iter()
            .map(|item| {
                self.next_id += 1;
                Entry { id: self.next_id, item }
            })
            .collect()
    }

    fn place(&self) -> Option<usize> {
        let current = self.current?;
        self.order.iter().position(|id| *id == current)
    }

    pub fn set(&mut self, items: Vec<Item>, start: usize) {
        self.entries = self.make(items);
        self.order = self.entries.iter().map(|entry| entry.id).collect();
        self.current = self.order.get(start).or(self.order.first()).copied();
        if self.shuffled {
            self.shuffle(true);
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
        self.current = None;
    }

    pub fn play_next(&mut self, items: Vec<Item>) {
        self.insert(items, true);
    }

    pub fn append(&mut self, items: Vec<Item>) {
        self.insert(items, false);
    }

    /// What was before the current item, in the order of the queue.
    pub fn before(&self) -> impl Iterator<Item = &Entry> {
        let before = self.order.iter().take(self.place().unwrap_or_default());
        before.filter_map(|id| self.entries.iter().find(|entry| entry.id == *id))
    }

    pub fn has_item(&self, id: &str) -> bool {
        self.entries.iter().any(|entry| entry.item.id == id)
    }

    /// The id of what was added last, also in a shuffled queue.
    pub fn last_item(&self) -> Option<&String> {
        self.entries.last().map(|entry| &entry.item.id)
    }

    /// Puts an item right before the current one.
    pub fn insert_before(&mut self, item: Item) {
        let made = self.make(vec![item]);
        let at = self.place().unwrap_or_default();
        let entry_at = self.entries.iter().position(|entry| Some(entry.id) == self.current);
        let entry_at = entry_at.unwrap_or_default();
        self.order.splice(at..at, made.iter().map(|entry| entry.id));
        self.entries.splice(entry_at..entry_at, made);
        self.current = self.current.or(self.order.first().copied());
    }

    fn insert(&mut self, items: Vec<Item>, after_current: bool) {
        let made = self.make(items);
        let ids: Vec<_> = made.iter().map(|entry| entry.id).collect();
        let entry_at = self.entries.iter().position(|entry| Some(entry.id) == self.current);
        let entry_at = entry_at
            .filter(|_| after_current)
            .map_or(self.entries.len(), |at| at + 1);
        let order_at = self
            .place()
            .filter(|_| after_current)
            .map_or(self.order.len(), |at| at + 1);
        self.entries.splice(entry_at..entry_at, made);
        self.order.splice(order_at..order_at, ids);
        self.current = self.current.or(self.order.first().copied());
    }

    pub fn remove(&mut self, id: u64) {
        if self.current == Some(id) {
            let at = self.place().unwrap_or_default();
            self.current = self
                .order
                .get(at + 1)
                .or(at.checked_sub(1).and_then(|at| self.order.get(at)))
                .copied();
        }
        self.entries.retain(|entry| entry.id != id);
        self.order.retain(|other| *other != id);
    }

    pub fn move_to(&mut self, id: u64, index: usize) {
        let Some(from) = self.order.iter().position(|other| *other == id) else {
            return;
        };
        self.order.remove(from);
        self.order.insert(index.min(self.order.len()), id);
        if !self.shuffled {
            self.entries
                .sort_by_key(|entry| self.order.iter().position(|id| *id == entry.id));
        }
    }

    pub fn shuffle(&mut self, on: bool) {
        self.shuffled = on;
        self.order = self.entries.iter().map(|entry| entry.id).collect();
        if !on {
            return;
        }
        shuffle_items(&mut self.order);
        if let Some(at) = self.place() {
            self.order.swap(0, at);
        }
    }

    pub fn is_shuffled(&self) -> bool {
        self.shuffled
    }

    pub fn current(&self) -> Option<&Entry> {
        self.entries.iter().find(|entry| Some(entry.id) == self.current)
    }

    pub fn update(&mut self, id: u64, item: Item) {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) {
            entry.item = item;
        }
    }

    pub fn entries(&self) -> Vec<&Entry> {
        self.order
            .iter()
            .filter_map(|id| self.entries.iter().find(|entry| entry.id == *id))
            .collect()
    }

    pub fn jump(&mut self, id: u64) -> Option<&Entry> {
        self.order.contains(&id).then(|| self.current = Some(id))?;
        self.current()
    }

    fn step(&self, forward: bool) -> Option<u64> {
        let at = self.place()?;
        let next = if forward { at + 1 } else { at.wrapping_sub(1) };
        self.order.get(next).copied().or_else(|| {
            let wrapped = if forward { self.order.first() } else { self.order.last() };
            wrapped.copied().filter(|_| self.repeat == Repeat::All)
        })
    }

    pub fn peek_next(&self) -> Option<&Entry> {
        let next = self.step(true)?;
        self.entries.iter().find(|entry| entry.id == next)
    }

    pub fn has_previous(&self) -> bool {
        self.step(false).is_some()
    }

    pub fn go_next(&mut self) -> Option<&Entry> {
        self.jump(self.step(true)?)
    }

    pub fn go_previous(&mut self) -> Option<&Entry> {
        self.jump(self.step(false)?)
    }

    /// What `finished` goes to.
    pub fn peek_finished(&self) -> Option<&Entry> {
        if self.repeat == Repeat::One {
            self.current()
        } else {
            self.peek_next()
        }
    }

    pub fn finished(&mut self) -> Option<&Entry> {
        if self.repeat == Repeat::One {
            self.current()
        } else {
            self.go_next()
        }
    }
}

pub fn shuffle_items<T>(items: &mut [T]) {
    for last in (1..items.len()).rev() {
        let random = getrandom::u64().unwrap_or_default();
        items.swap(last, (random % (last as u64 + 1)) as usize);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::ItemData;

    fn items(names: &str) -> Vec<Item> {
        names
            .chars()
            .map(|name| {
                let data = ItemData {
                    id: name.to_string(),
                    ..Default::default()
                };
                Item {
                    data,
                    ..Default::default()
                }
            })
            .collect()
    }

    fn queue(names: &str, start: usize) -> Queue {
        let mut queue = Queue::default();
        queue.set(items(names), start);
        queue
    }

    fn names(queue: &Queue) -> String {
        queue.entries().iter().map(|entry| entry.item.id.as_str()).collect()
    }

    fn name(entry: Option<&Entry>) -> &str {
        entry.map_or("none", |entry| entry.item.id.as_str())
    }

    #[test]
    fn next_and_previous_stop_at_the_ends() {
        let mut q = queue("abc", 1);
        assert_eq!(name(q.go_next()), "c");
        assert!(q.go_next().is_none());
        assert_eq!(name(q.current()), "c");
        assert_eq!(name(q.go_previous()), "b");
        assert_eq!(name(q.go_previous()), "a");
        assert!(q.go_previous().is_none() && !q.has_previous());
        assert_eq!(name(queue("ab", 9).current()), "a");
        assert!(queue("", 0).go_next().is_none());
    }

    #[test]
    fn repeat_modes() {
        let mut q = queue("ab", 1);
        q.repeat = Repeat::All;
        assert_eq!(name(q.finished()), "a");
        assert_eq!(name(q.go_previous()), "b");
        q.repeat = Repeat::One;
        assert_eq!(name(q.finished()), "b");
        assert!(q.go_next().is_none());
    }

    #[test]
    fn shuffle_keeps_the_current_item_and_can_be_undone() {
        let all = "abcdefghijklmnop";
        let mut q = queue(all, 3);
        q.shuffle(true);
        assert_eq!(name(q.current()), "d");
        assert!(names(&q).starts_with('d') && names(&q) != all);
        let mut seen: Vec<_> = names(&q).chars().collect();
        seen.sort_unstable();
        assert_eq!(seen.into_iter().collect::<String>(), all);
        q.shuffle(false);
        assert_eq!((names(&q).as_str(), name(q.go_next())), (all, "e"));
    }

    #[test]
    fn items_are_added_removed_and_moved() {
        let mut q = queue("abc", 0);
        q.play_next(items("xy"));
        q.append(items("z"));
        assert_eq!(names(&q), "axybcz");
        let ids: Vec<_> = q.entries().iter().map(|entry| entry.id).collect();
        q.remove(ids[0]);
        assert_eq!((names(&q).as_str(), name(q.current())), ("xybcz", "x"));
        q.move_to(ids[5], 0);
        assert_eq!(names(&q), "zxybc");
        q.move_to(ids[5], 99);
        assert_eq!(names(&q), "xybcz");
        q.jump(ids[5]);
        q.remove(ids[5]);
        assert_eq!(name(q.current()), "c");
        assert_eq!(name(q.peek_next()), "none");
        q.insert_before(items("w").remove(0));
        assert_eq!((names(&q).as_str(), name(q.current())), ("xybwc", "c"));
        assert_eq!(q.before().count(), 4);
        assert!(q.has_item("w") && !q.has_item("a"));
    }
}
