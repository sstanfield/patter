//! A window's layout (the plan's section 5): a tree of splits whose leaves
//! are panes, laid out in cells. A split divides its rectangle in two with
//! a divider one cell wide (side by side) or high (one above the other).
//!
//! Each split keeps where its divider is as a fraction of its rectangle,
//! not in cells, so resizing a window and resizing it back restores every
//! pane, and a window resized several times does not drift.
//!
//! Pure: no terminals or programs here; the server applies what it says.

use crate::pane::PaneId;

/// A rectangle of cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Rect {
    /// Left column.
    pub x: u16,
    /// Top row.
    pub y: u16,
    /// Width in cells.
    pub w: u16,
    /// Height in cells.
    pub h: u16,
}

impl Rect {
    /// `(col, row)` is inside.
    pub fn contains(&self, col: u16, row: u16) -> bool {
        col >= self.x && col < self.x + self.w && row >= self.y && row < self.y + self.h
    }
}

/// How a split divides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Split {
    /// Side by side: the second pane to the right.
    Right,
    /// One above the other: the second pane below.
    Down,
}

/// A direction (focus, resizing).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    /// Left.
    Left,
    /// Right.
    Right,
    /// Up.
    Up,
    /// Down.
    Down,
}

/// The smallest pane a split leaves: 2 columns, 1 row.
pub const MIN_W: u16 = 2;
/// See [`MIN_W`].
pub const MIN_H: u16 = 1;

/// The fraction's denominator (where a divider is, in 1/65536ths).
const ONE: u32 = 1 << 16;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Node {
    Pane(PaneId),
    Split { split: Split, at: u32, a: Box<Node>, b: Box<Node> },
}

/// A divider between two parts of a split, as laid out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Divider {
    /// Its cells: one column (a `Right` split) or one row (`Down`).
    pub rect: Rect,
    /// The split it divides.
    pub split: Split,
    /// Which split: the path from the root (false: first part).
    pub path: Vec<bool>,
    /// The split's whole rectangle (to place the divider from a pointer).
    pub area: Rect,
}

/// The tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    root: Node,
}

/// Where the divider goes in `len` cells (one of them the divider), so
/// the parts keep their minimums (`min_a`, `min_b`) when they can.
fn part(at: u32, len: u16, min_a: u16, min_b: u16) -> u16 {
    if len == 0 {
        return 0;
    }
    let room = len - 1;
    let a = ((room as u64 * at as u64 + ONE as u64 / 2) / ONE as u64) as u16;
    if room >= min_a + min_b { a.clamp(min_a, room - min_b) } else { a.min(room) }
}

/// The smallest `(width, height)` a subtree keeps every pane at its
/// minimum in.
fn min_size(n: &Node) -> (u16, u16) {
    match n {
        Node::Pane(_) => (MIN_W, MIN_H),
        Node::Split { split, a, b, .. } => {
            let (a, b) = (min_size(a), min_size(b));
            match split {
                Split::Right => (a.0 + 1 + b.0, a.1.max(b.1)),
                Split::Down => (a.0.max(b.0), a.1 + 1 + b.1),
            }
        }
    }
}

/// The minimums of a split's two parts along its direction.
fn mins(split: Split, a: &Node, b: &Node) -> (u16, u16) {
    let (a, b) = (min_size(a), min_size(b));
    match split {
        Split::Right => (a.0, b.0),
        Split::Down => (a.1, b.1),
    }
}

impl Layout {
    /// One pane.
    pub fn new(pane: PaneId) -> Layout {
        Layout { root: Node::Pane(pane) }
    }

    /// The panes, in order (left to right, top to bottom in the tree).
    pub fn panes(&self) -> Vec<PaneId> {
        fn walk(n: &Node, out: &mut Vec<PaneId>) {
            match n {
                Node::Pane(p) => out.push(*p),
                Node::Split { a, b, .. } => {
                    walk(a, out);
                    walk(b, out);
                }
            }
        }
        let mut v = Vec::new();
        walk(&self.root, &mut v);
        v
    }

    /// Splits `pane`, `new` going right of or below it, half and half.
    /// False if `pane` is not here.
    pub fn split(&mut self, pane: PaneId, split: Split, new: PaneId) -> bool {
        fn walk(n: &mut Node, pane: PaneId, split: Split, new: PaneId) -> bool {
            match n {
                Node::Pane(p) if *p == pane => {
                    *n =
                        Node::Split { split, at: ONE / 2, a: Box::new(Node::Pane(pane)), b: Box::new(Node::Pane(new)) };
                    true
                }
                Node::Pane(_) => false,
                Node::Split { a, b, .. } => walk(a, pane, split, new) || walk(b, pane, split, new),
            }
        }
        walk(&mut self.root, pane, split, new)
    }

    /// Whether `pane`, laid out in `area`, is big enough to split.
    pub fn can_split(&self, area: Rect, pane: PaneId, split: Split) -> bool {
        self.layout(area).panes.iter().find(|(p, _)| *p == pane).is_some_and(|(_, r)| match split {
            Split::Right => r.w > 2 * MIN_W,
            Split::Down => r.h > 2 * MIN_H,
        })
    }

    /// Removes `pane`: its sibling takes the split's place. False if it is
    /// not here or is the only pane.
    pub fn remove(&mut self, pane: PaneId) -> bool {
        fn walk(n: &mut Node, pane: PaneId) -> bool {
            let Node::Split { a, b, .. } = n else { return false };
            if **a == Node::Pane(pane) {
                *n = std::mem::replace(&mut **b, Node::Pane(0));
                return true;
            }
            if **b == Node::Pane(pane) {
                *n = std::mem::replace(&mut **a, Node::Pane(0));
                return true;
            }
            walk(a, pane) || walk(b, pane)
        }
        walk(&mut self.root, pane)
    }

    /// The panes' rectangles and the dividers in `area`.
    pub fn layout(&self, area: Rect) -> Placed {
        fn walk(n: &Node, area: Rect, path: &mut Vec<bool>, out: &mut Placed) {
            match n {
                Node::Pane(p) => out.panes.push((*p, area)),
                Node::Split { split, at, a, b } => {
                    let (min_a, min_b) = mins(*split, a, b);
                    let (ra, rd, rb) = match split {
                        Split::Right => {
                            let wa = part(*at, area.w, min_a, min_b);
                            let wb = area.w.saturating_sub(wa + 1);
                            (
                                Rect { w: wa, ..area },
                                Rect { x: area.x + wa, w: 1.min(area.w), ..area },
                                Rect { x: area.x + wa + 1, w: wb, ..area },
                            )
                        }
                        Split::Down => {
                            let ha = part(*at, area.h, min_a, min_b);
                            let hb = area.h.saturating_sub(ha + 1);
                            (
                                Rect { h: ha, ..area },
                                Rect { y: area.y + ha, h: 1.min(area.h), ..area },
                                Rect { y: area.y + ha + 1, h: hb, ..area },
                            )
                        }
                    };
                    out.dividers.push(Divider { rect: rd, split: *split, path: path.clone(), area });
                    path.push(false);
                    walk(a, ra, path, out);
                    path.pop();
                    path.push(true);
                    walk(b, rb, path, out);
                    path.pop();
                }
            }
        }
        let mut out = Placed::default();
        walk(&self.root, area, &mut Vec::new(), &mut out);
        out
    }

    fn node_at(&mut self, path: &[bool]) -> Option<&mut Node> {
        let mut n = &mut self.root;
        for &second in path {
            let Node::Split { a, b, .. } = n else { return None };
            n = if second { b } else { a };
        }
        Some(n)
    }

    /// Puts the divider of the split at `path` (laid out in `area`, its
    /// whole rectangle) on cell `pos` (a column or a row from the window's
    /// edge), as far as the minimum sizes allow.
    pub fn place_divider(&mut self, path: &[bool], area: Rect, pos: u16) {
        let Some(Node::Split { split, at, a, b }) = self.node_at(path) else { return };
        let (min_a, min_b) = mins(*split, a, b);
        let (start, len) = match split {
            Split::Right => (area.x, area.w),
            Split::Down => (area.y, area.h),
        };
        if len < 2 {
            return;
        }
        let room = len - 1;
        let lo = min_a.min(room);
        let hi = room.saturating_sub(min_b).max(lo);
        let cells = pos.saturating_sub(start).clamp(lo, hi);
        *at = ((cells as u64 * ONE as u64 + room as u64 / 2) / room as u64) as u32;
        // Rounding back must land on the same cell.
        while part(*at, len, min_a, min_b) < cells && *at < ONE {
            *at += 1;
        }
        while part(*at, len, min_a, min_b) > cells && *at > 0 {
            *at -= 1;
        }
    }

    /// Moves the edge of `pane` that faces `dir` by `n` cells that way:
    /// the nearest split of the right kind with the pane on the matching
    /// side. False if there is none.
    pub fn resize(&mut self, area: Rect, pane: PaneId, dir: Dir, n: u16) -> bool {
        let placed = self.layout(area);
        let want = match dir {
            Dir::Left | Dir::Right => Split::Right,
            Dir::Up | Dir::Down => Split::Down,
        };
        let Some(path) = self.path_of(pane) else { return false };
        // The deepest split above the pane, of that kind, whose divider is
        // on the side the pane's edge moves: Right/Down moves the divider
        // after the pane (pane in the first part) or before it.
        for depth in (0..path.len()).rev() {
            let sp = &path[..depth];
            let Some(d) = placed.dividers.iter().find(|d| d.path == sp) else { continue };
            if d.split != want {
                continue;
            }
            // Both directions move the divider; a pane in the first part
            // grows Right/Down, one in the second grows Left/Up.
            let pos = match want {
                Split::Right => d.rect.x,
                Split::Down => d.rect.y,
            };
            let to = match dir {
                Dir::Right | Dir::Down => pos.saturating_add(n),
                Dir::Left | Dir::Up => pos.saturating_sub(n),
            };
            let area = d.area;
            let path = d.path.clone();
            self.place_divider(&path, area, to);
            return true;
        }
        false
    }

    fn path_of(&self, pane: PaneId) -> Option<Vec<bool>> {
        fn walk(n: &Node, pane: PaneId, path: &mut Vec<bool>) -> bool {
            match n {
                Node::Pane(p) => *p == pane,
                Node::Split { a, b, .. } => {
                    path.push(false);
                    if walk(a, pane, path) {
                        return true;
                    }
                    path.pop();
                    path.push(true);
                    if walk(b, pane, path) {
                        return true;
                    }
                    path.pop();
                    false
                }
            }
        }
        let mut p = Vec::new();
        walk(&self.root, pane, &mut p).then_some(p)
    }
}

/// A layout in a rectangle.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Placed {
    /// Each pane and its rectangle.
    pub panes: Vec<(PaneId, Rect)>,
    /// The dividers.
    pub dividers: Vec<Divider>,
}

impl Placed {
    /// The pane at a cell.
    pub fn pane_at(&self, col: u16, row: u16) -> Option<PaneId> {
        self.panes.iter().find(|(_, r)| r.contains(col, row)).map(|(p, _)| *p)
    }

    /// The divider at a cell (the innermost where dividers cross).
    pub fn divider_at(&self, col: u16, row: u16) -> Option<&Divider> {
        self.dividers.iter().rev().find(|d| d.rect.contains(col, row))
    }

    /// `pane`'s rectangle.
    pub fn rect(&self, pane: PaneId) -> Option<Rect> {
        self.panes.iter().find(|(p, _)| *p == pane).map(|(_, r)| *r)
    }

    /// The pane next to `from` in direction `dir`: of those whose edge
    /// touches `from`'s across the divider, the one overlapping the most
    /// (then the nearest to `from`'s top or left).
    pub fn neighbour(&self, from: PaneId, dir: Dir) -> Option<PaneId> {
        let r = self.rect(from)?;
        let overlap = |a0: u16, a1: u16, b0: u16, b1: u16| a1.min(b1) as i32 - a0.max(b0) as i32;
        self.panes
            .iter()
            .filter(|(p, _)| *p != from)
            .filter_map(|(p, o)| {
                let (touch, ov, dist) = match dir {
                    Dir::Right => (o.x == r.x + r.w + 1, overlap(r.y, r.y + r.h, o.y, o.y + o.h), o.y.abs_diff(r.y)),
                    Dir::Left => (o.x + o.w + 1 == r.x, overlap(r.y, r.y + r.h, o.y, o.y + o.h), o.y.abs_diff(r.y)),
                    Dir::Down => (o.y == r.y + r.h + 1, overlap(r.x, r.x + r.w, o.x, o.x + o.w), o.x.abs_diff(r.x)),
                    Dir::Up => (o.y + o.h + 1 == r.y, overlap(r.x, r.x + r.w, o.x, o.x + o.w), o.x.abs_diff(r.x)),
                };
                (touch && ov > 0).then_some((*p, ov, dist))
            })
            .max_by(|a, b| a.1.cmp(&b.1).then(b.2.cmp(&a.2)))
            .map(|(p, _, _)| p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: u64) -> u64 {
            self.next() % n.max(1)
        }
    }

    fn area(w: u16, h: u16) -> Rect {
        Rect { x: 0, y: 0, w, h }
    }

    /// Every cell of the area is one pane's or one divider's, exactly.
    fn check_tiles(l: &Layout, a: Rect) {
        let p = l.layout(a);
        let mut seen = vec![0u8; a.w as usize * a.h as usize];
        let mut mark = |r: &Rect| {
            for y in r.y..r.y + r.h {
                for x in r.x..r.x + r.w {
                    seen[y as usize * a.w as usize + x as usize] += 1;
                }
            }
        };
        for (_, r) in &p.panes {
            mark(r);
        }
        // Where dividers cross, the outer one's cells are the inner's too:
        // count each divider's cells not inside another divider's part.
        for d in &p.dividers {
            mark(&d.rect);
        }
        for (i, n) in seen.iter().enumerate() {
            assert_eq!(*n, 1, "cell {} {} covered {n} times in {a:?}: {p:#?}", i % a.w as usize, i / a.w as usize);
        }
    }

    #[test]
    fn a_split_halves_with_a_divider() {
        let mut l = Layout::new(1);
        assert!(l.split(1, Split::Right, 2));
        let p = l.layout(area(40, 10));
        assert_eq!(p.panes, vec![(1, Rect { x: 0, y: 0, w: 20, h: 10 }), (2, Rect { x: 21, y: 0, w: 19, h: 10 })]);
        assert_eq!(p.dividers[0].rect, Rect { x: 20, y: 0, w: 1, h: 10 });
        assert!(l.split(2, Split::Down, 3));
        let p = l.layout(area(40, 10));
        assert_eq!(p.rect(2), Some(Rect { x: 21, y: 0, w: 19, h: 5 }));
        assert_eq!(p.rect(3), Some(Rect { x: 21, y: 6, w: 19, h: 4 }));
        assert_eq!(p.neighbour(1, Dir::Right), Some(2));
        assert_eq!(p.neighbour(3, Dir::Up), Some(2));
        assert_eq!(p.neighbour(3, Dir::Left), Some(1));
        assert_eq!(p.neighbour(1, Dir::Left), None);
        assert_eq!(l.panes(), vec![1, 2, 3]);
        assert!(l.remove(2));
        assert_eq!(l.layout(area(40, 10)).rect(3), Some(Rect { x: 21, y: 0, w: 19, h: 10 }));
        assert!(!l.remove(9));
    }

    #[test]
    fn dividers_move_and_stay() {
        let mut l = Layout::new(1);
        l.split(1, Split::Right, 2);
        let a = area(40, 10);
        assert!(l.resize(a, 1, Dir::Right, 5));
        assert_eq!(l.layout(a).rect(1).unwrap().w, 25);
        assert!(l.resize(a, 2, Dir::Left, 10));
        assert_eq!(l.layout(a).rect(1).unwrap().w, 15);
        assert!(!l.resize(a, 1, Dir::Up, 1), "no split of that kind");
        // Not past the minimum.
        l.resize(a, 1, Dir::Left, 100);
        assert_eq!(l.layout(a).rect(1).unwrap().w, MIN_W);
        l.resize(a, 1, Dir::Right, 100);
        assert_eq!(l.layout(a).rect(2).unwrap().w, MIN_W);
        // A divider put on a cell is on that cell.
        for pos in 2..=37 {
            let d = l.layout(a).dividers[0].clone();
            l.place_divider(&d.path, d.area, pos);
            assert_eq!(l.layout(a).dividers[0].rect.x, pos);
        }
    }

    /// Random splits, removals and resizes on random areas: the panes and
    /// dividers tile the area; no pane is smaller than the minimum when a
    /// split was allowed; resizing the window and back restores it.
    #[test]
    fn random_layouts_tile_and_restore() {
        let mut rng = Rng(0x1234_5678_9abc_def1);
        for _ in 0..300 {
            let a = area(10 + rng.below(200) as u16, 3 + rng.below(60) as u16);
            let mut l = Layout::new(0);
            let mut next = 1;
            for _ in 0..rng.below(25) {
                let panes = l.panes();
                let p = panes[rng.below(panes.len() as u64) as usize];
                match rng.below(4) {
                    0 | 1 => {
                        let s = if rng.below(2) == 0 { Split::Right } else { Split::Down };
                        if l.can_split(a, p, s) {
                            l.split(p, s, next);
                            next += 1;
                        }
                    }
                    2 if panes.len() > 1 => {
                        l.remove(p);
                    }
                    _ => {
                        let d = [Dir::Left, Dir::Right, Dir::Up, Dir::Down][rng.below(4) as usize];
                        l.resize(a, p, d, rng.below(20) as u16);
                    }
                }
                check_tiles(&l, a);
                for (_, r) in l.layout(a).panes {
                    assert!(r.w >= MIN_W && r.h >= MIN_H, "{r:?} in {a:?}");
                }
            }
            let before = l.layout(a);
            let small = area(a.w / 2 + 1, a.h / 2 + 1);
            check_tiles(&l, small);
            let big = area(a.w * 2, a.h * 2);
            check_tiles(&l, big);
            assert_eq!(l.layout(a), before, "resized and back");
        }
    }
}
