//! The per-frame hit-test table (design D7): every clickable region drawn this frame, with what
//! it is. Mouse events are resolved against the last frame.

use ratatui::layout::Rect;

use crate::keymap::Action;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hit {
    /// A row of a column; `col` is the index in the drill-down chain.
    Row {
        col: usize,
        row: usize,
    },
    /// A footer hint: clicking it performs the action.
    Footer(Action),
    /// The "checked … ago" label: clicking it refreshes.
    Age,
    MenuItem(usize),
    /// A confirmation button (`true` is yes).
    Confirm(bool),
}

#[derive(Debug, Default, Clone)]
pub struct HitMap {
    items: Vec<(Rect, Hit)>,
    columns: Vec<(Rect, usize)>,
    /// The chain index of the first drawn column.
    pub start: usize,
}

fn contains(r: &Rect, x: u16, y: u16) -> bool {
    x >= r.x && x < r.x.saturating_add(r.width) && y >= r.y && y < r.y.saturating_add(r.height)
}

impl HitMap {
    pub fn clear(&mut self) {
        self.items.clear();
        self.columns.clear();
    }

    pub fn add(&mut self, r: Rect, h: Hit) {
        self.items.push((r, h));
    }

    pub fn add_column(&mut self, r: Rect, chain: usize) {
        self.columns.push((r, chain));
    }

    /// What is at a cell: later (overlaid) regions win.
    pub fn at(&self, x: u16, y: u16) -> Option<Hit> {
        self.items
            .iter()
            .rev()
            .find(|(r, _)| contains(r, x, y))
            .map(|(_, h)| h.clone())
    }

    /// The chain index of the column under a cell.
    pub fn column_at(&self, x: u16, y: u16) -> Option<usize> {
        self.columns
            .iter()
            .find(|(r, _)| contains(r, x, y))
            .map(|(_, c)| *c)
    }

    pub fn regions(&self) -> &[(Rect, Hit)] {
        &self.items
    }

    /// The center of the first region with this hit (tests click there).
    pub fn find(&self, h: &Hit) -> Option<(u16, u16)> {
        self.items
            .iter()
            .find(|(_, x)| x == h)
            .map(|(r, _)| (r.x + r.width / 2, r.y + r.height / 2))
    }
}
