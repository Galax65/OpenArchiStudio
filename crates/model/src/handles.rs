//! What `handles` has for the crates below `openarchistudio-drawing`, which holds the rest of it.

/// What a drag from it changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    /// A wall's start, moved over the level at its height.
    Start,
    /// A wall's end.
    End,
    /// A column's place in plan.
    Place,
    /// Its top, up or down.
    Top,
    /// Its base, up or down.
    Base,
    /// A scope box's side over edge `k` of its outline, pushed in or pulled out square to itself; a shell's start (0) or end (1).
    Face(usize),
}

impl Handle {
    /// Whether a drag moves it up and down, rather than over a level.
    pub fn vertical(self) -> bool {
        matches!(self, Handle::Top | Handle::Base)
    }
}
