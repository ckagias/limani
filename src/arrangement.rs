//! Which things a panel shows and in what order, as Edit Controls and Edit Widgets arrange
//! them. The settings file keeps their names, comma-separated.

/// Something that can be arranged.
pub trait Item: Copy + PartialEq + 'static {
    /// Every one there is, in the order they're offered for adding.
    const ALL: &'static [Self];
    /// Its name in the settings file.
    fn key(self) -> &'static str;
}

/// The items shown, in order; there are never more than `N`, which is how many there are.
#[derive(Clone, Copy, Debug)]
pub struct Arrangement<T: Item, const N: usize> {
    /// The first `len` are the ones shown; the rest are never looked at.
    items: [T; N],
    len: usize,
}

impl<T: Item, const N: usize> PartialEq for Arrangement<T, N> {
    fn eq(&self, other: &Self) -> bool {
        self.shown() == other.shown()
    }
}

impl<T: Item, const N: usize> Arrangement<T, N> {
    pub fn of(items: &[T]) -> Self {
        let mut arrangement = Self {
            items: [T::ALL[0]; N],
            len: 0,
        };
        for &item in items {
            arrangement.add(item);
        }
        arrangement
    }

    pub fn shown(&self) -> &[T] {
        &self.items[..self.len]
    }

    /// The ones that can be added.
    pub fn hidden(&self) -> Vec<T> {
        T::ALL
            .iter()
            .copied()
            .filter(|item| !self.shown().contains(item))
            .collect()
    }

    /// Puts `item` at the end, unless it's shown already.
    pub fn add(&mut self, item: T) {
        if !self.shown().contains(&item) && self.len < N {
            self.items[self.len] = item;
            self.len += 1;
        }
    }

    pub fn remove(&mut self, item: T) {
        if let Some(at) = self.shown().iter().position(|&i| i == item) {
            self.items.copy_within(at + 1..self.len, at);
            self.len -= 1;
        }
    }

    /// Moves `item` to where `to` is: after it when it came from before it, and before it
    /// when it came from after.
    pub fn move_to(&mut self, item: T, to: T) {
        let at = |wanted| self.shown().iter().position(|&other| other == wanted);
        let (Some(from), Some(to)) = (at(item), at(to)) else {
            return;
        };
        if from < to {
            self.items[from..=to].rotate_left(1);
        } else {
            self.items[to..=from].rotate_right(1);
        }
    }

    pub fn move_to_end(&mut self, item: T) {
        if self.shown().contains(&item) {
            self.remove(item);
            self.add(item);
        }
    }

    /// Swaps one item for another in the same place.
    pub fn replace(&mut self, old: T, new: T) {
        if !self.shown().contains(&new)
            && let Some(at) = self.shown().iter().position(|&i| i == old)
        {
            self.items[at] = new;
        }
    }

    /// As the settings file has it.
    pub fn to_text(self) -> String {
        let names: Vec<&str> = self.shown().iter().map(|i| i.key()).collect();
        names.join(", ")
    }

    /// Reads `to_text`'s names, passing over unknown and repeated ones.
    pub fn parse(text: &str) -> Self {
        let items: Vec<T> = text
            .split(',')
            .filter_map(|name| T::ALL.iter().copied().find(|i| i.key() == name.trim()))
            .collect();
        Self::of(&items)
    }
}
