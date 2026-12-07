// (C) 2025 - Enzo Lombardi

//! `ListViewer` - base trait and state for scrollable list view implementations.
// List Viewer - Base trait and state for scrollable list views
//
// Matches Borland: TListViewer (lstviewr.h, tlistvie.cc)
//
// This module provides the foundational infrastructure for list-based views:
// - ListViewerState: Shared state (focused item, scroll position, range)
// - ListViewer trait: Common behavior with default implementations
//
// Architecture: Hybrid trait + helper struct approach
// - Trait provides polymorphism and default implementations
// - Helper struct shares state/logic across implementations
//
// Borland inheritance:
//   TView → TListViewer → TListBox
//
// Rust composition:
//   View trait + ListViewer trait → ListBox (embeds ListViewerState)

/// State management for list viewer components
///
/// Matches Borland: `TListViewer` fields
///
/// This struct holds the common state for all list-based views.
/// Components embed this and expose it via the `ListViewer` trait.
#[derive(Clone, Debug)]
pub struct ListViewerState {
    /// First visible item (top of viewport)
    /// Matches Borland: `TListViewer::topItem`
    pub top_item: usize,

    /// Currently focused item (receives keyboard input)
    /// Matches Borland: `TListViewer::focused`
    pub focused: Option<usize>,

    /// Total number of items in the list
    /// Matches Borland: `TListViewer::range`
    pub range: usize,

    /// Number of columns for multi-column lists
    /// Matches Borland: `TListViewer::numCols`
    pub num_cols: u16,

    /// Whether space bar selects items
    /// Matches Borland: `TListViewer::handleSpace`
    pub handle_space: bool,
}

impl ListViewerState {
    /// Create a new list viewer state
    pub fn new() -> Self {
        Self {
            top_item: 0,
            focused: None,
            range: 0,
            num_cols: 1,
            handle_space: true,
        }
    }

    /// Create with specific item count
    pub fn with_range(range: usize) -> Self {
        Self {
            top_item: 0,
            focused: (range > 0).then_some(0),
            range,
            num_cols: 1,
            handle_space: true,
        }
    }

    /// Set the total number of items
    ///
    /// Matches Borland: `TListViewer::setRange()`
    pub fn set_range(&mut self, range: usize) {
        self.range = range;

        // Adjust focused item if out of range
        if let Some(focused) = self.focused {
            if focused >= range {
                self.focused = (range > 0).then(|| range - 1);
            }
        } else if range > 0 {
            self.focused = Some(0);
        }

        // Adjust top_item if out of range
        if self.top_item >= range && range > 0 {
            self.top_item = range - 1;
        }
    }

    /// Focus a specific item
    ///
    /// Matches Borland: `TListViewer::focusItem()`
    pub fn focus_item(&mut self, item: usize, visible_rows: usize) {
        if item >= self.range {
            return;
        }

        self.focused = Some(item);

        // Scroll if needed to make item visible
        if item < self.top_item {
            // Item is above viewport - scroll up
            self.top_item = item;
        } else if item >= self.top_item + visible_rows {
            // Item is below viewport - scroll down
            self.top_item = item - visible_rows + 1;
        }
    }

    /// Focus item and center it in viewport
    ///
    /// Matches Borland: `TListViewer::focusItemCentered()`
    pub fn focus_item_centered(&mut self, item: usize, visible_rows: usize) {
        if item >= self.range {
            return;
        }

        self.focused = Some(item);

        // Center the item in viewport
        if visible_rows > 0 {
            let half_rows = visible_rows / 2;
            if item >= half_rows {
                self.top_item = item - half_rows;
            } else {
                self.top_item = 0;
            }

            // Don't scroll past end
            let max_top = self.range.saturating_sub(visible_rows);
            if self.top_item > max_top {
                self.top_item = max_top;
            }
        }
    }

    /// Move focus to next item
    pub fn focus_next(&mut self, visible_rows: usize) {
        if let Some(focused) = self.focused {
            if focused + 1 < self.range {
                self.focus_item(focused + 1, visible_rows);
            }
        } else if self.range > 0 {
            self.focus_item(0, visible_rows);
        }
    }

    /// Move focus to previous item
    pub fn focus_prev(&mut self, visible_rows: usize) {
        if let Some(focused) = self.focused {
            if focused > 0 {
                self.focus_item(focused - 1, visible_rows);
            }
        } else if self.range > 0 {
            self.focus_item(0, visible_rows);
        }
    }

    /// Move focus down one page
    pub fn focus_page_down(&mut self, visible_rows: usize) {
        if let Some(focused) = self.focused {
            let new_focused = (focused + visible_rows).min(self.range.saturating_sub(1));
            self.focus_item(new_focused, visible_rows);
        } else if self.range > 0 {
            self.focus_item(0, visible_rows);
        }
    }

    /// Move focus up one page
    pub fn focus_page_up(&mut self, visible_rows: usize) {
        if let Some(focused) = self.focused {
            let new_focused = focused.saturating_sub(visible_rows);
            self.focus_item(new_focused, visible_rows);
        } else if self.range > 0 {
            self.focus_item(0, visible_rows);
        }
    }

    /// Move focus to first item
    pub fn focus_first(&mut self, visible_rows: usize) {
        if self.range > 0 {
            self.focus_item(0, visible_rows);
        }
    }

    /// Move focus to last item
    pub fn focus_last(&mut self, visible_rows: usize) {
        if self.range > 0 {
            self.focus_item(self.range - 1, visible_rows);
        }
    }
}

impl Default for ListViewerState {
    fn default() -> Self { Self::new() }
}
