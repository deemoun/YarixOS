//! Application-owned pages for a dynamic tab bar.
use alloc::vec;
use alloc::vec::Vec;

use crate::{Key, Modifiers};

/// A tab command requested by a keyboard shortcut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabAction {
    /// Open a new tab.
    New,
    /// Close the active tab.
    Close,
    /// Select the next tab.
    Next,
    /// Select the previous tab.
    Previous,
}

impl TabAction {
    /// Maps Ctrl+T, Ctrl+W, Ctrl+Tab and Ctrl+Shift+Tab to tab commands.
    pub fn shortcut(key: Key, mods: Modifiers) -> Option<Self> {
        if !mods.ctrl || mods.alt || mods.logo {
            return None;
        }
        match (key, mods.shift) {
            (Key::Char('t'), false) => Some(Self::New),
            (Key::Char('w'), false) => Some(Self::Close),
            (Key::Tab, false) => Some(Self::Next),
            (Key::Tab, true) => Some(Self::Previous),
            _ => None,
        }
    }
}

/// Keeps one or more pages, with a valid active index after every operation.
pub struct TabSet<T> {
    pages: Vec<T>,
    active: usize,
}

impl<T> TabSet<T> {
    /// Creates a tab set with the first page selected.
    pub fn new(first: T) -> Self {
        Self {
            pages: vec![first],
            active: 0,
        }
    }

    /// Returns all pages in tab order.
    pub fn pages(&self) -> &[T] {
        &self.pages
    }
    /// Returns the zero-based index of the active page.
    pub fn active(&self) -> usize {
        self.active
    }
    /// Returns a mutable reference to the active page.
    pub fn current_mut(&mut self) -> &mut T {
        &mut self.pages[self.active]
    }

    /// Inserts a page immediately after the active page and selects it.
    pub fn open(&mut self, page: T) {
        self.pages.insert(self.active + 1, page);
        self.active += 1;
    }

    /// Selects the page at the given index, ignoring out-of-range indices.
    pub fn select(&mut self, index: usize) {
        if index < self.pages.len() {
            self.active = index;
        }
    }

    /// Selects the next or previous page, wrapping at either end.
    pub fn cycle(&mut self, forward: bool) {
        let n = self.pages.len();
        self.active = (self.active + if forward { 1 } else { n - 1 }) % n;
    }

    /// Leaves the last page open. The app decides how to close its window.
    pub fn close(&mut self) -> Option<T> {
        if self.pages.len() == 1 {
            return None;
        }
        let removed = self.pages.remove(self.active);
        self.active = self.active.min(self.pages.len() - 1);
        Some(removed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn insert_cycle_and_close() {
        let mut tabs = TabSet::new("first");
        tabs.open("last");
        tabs.cycle(true);
        tabs.open("middle");
        assert_eq!(tabs.pages(), &["first", "middle", "last"]);
        assert_eq!(tabs.close(), Some("middle"));
        assert_eq!(tabs.close(), Some("last"));
        tabs.cycle(false);
        tabs.select(9);
        assert_eq!(tabs.active(), 0);
        assert_eq!(tabs.close(), None);
    }
}
