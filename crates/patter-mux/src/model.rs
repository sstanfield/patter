//! The model (the plan's section 5): sessions, their windows, each
//! window's layout of panes, which pane and window are current. Ids only:
//! no programs, terminals or sockets here, so it is tested alone; the
//! server keeps the panes themselves and applies the sizes this gives.
//!
//! As in tmux, a session has one current window, shown by every client
//! attached to it, and the session's size is that of the client last
//! active in it (S-4): a smaller client sees the top-left part.

use std::collections::BTreeMap;

use crate::layout::{Dir, Layout, Placed, Rect, Split};
use crate::pane::PaneId;

/// A session's id, never reused within a server.
pub type SessionId = u32;
/// A window's id, never reused within a server.
pub type WindowId = u32;

/// Where the status row is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum StatusPos {
    /// The last row.
    #[default]
    Bottom,
    /// The first row.
    Top,
    /// None.
    Off,
}

/// Windows are numbered from this (so `1` is the first key's window).
pub const FIRST_INDEX: u32 = 1;

/// A window: a layout of panes.
#[derive(Clone, Debug)]
pub struct Window {
    /// Its id.
    pub id: WindowId,
    /// Its number in the session (shown, and how windows are chosen).
    pub index: u32,
    /// The name given to it (`None`: the active pane's program names it).
    pub name: Option<String>,
    /// Its panes.
    pub layout: Layout,
    /// The pane keys go to.
    pub active: PaneId,
    /// The pane active before (`last_pane`).
    pub last: Option<PaneId>,
    /// The active pane fills the window.
    pub zoomed: bool,
}

/// A session: windows, one of them current.
#[derive(Clone, Debug)]
pub struct Session {
    /// Its name.
    pub name: String,
    /// Its windows, by index.
    pub windows: Vec<Window>,
    /// The current window.
    pub current: WindowId,
    /// The window current before (`last_window`).
    pub last_window: Option<WindowId>,
    /// The size of the terminal it is drawn for (status row included).
    pub size: (u16, u16),
}

impl Session {
    /// The current window.
    pub fn window(&self) -> &Window {
        self.windows.iter().find(|w| w.id == self.current).unwrap_or(&self.windows[0])
    }

    fn window_mut(&mut self) -> &mut Window {
        let cur = self.current;
        let i = self.windows.iter().position(|w| w.id == cur).unwrap_or(0);
        &mut self.windows[i]
    }
}

/// What removing a pane removed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Removed {
    /// The pane only.
    Pane(SessionId),
    /// Its window too (it was the only pane).
    Window(SessionId),
    /// Its session too (it was the last pane).
    Session(SessionId),
}

/// Every session.
#[derive(Clone, Debug, Default)]
pub struct Model {
    /// The sessions.
    pub sessions: BTreeMap<SessionId, Session>,
    /// Where the status row is.
    pub status: StatusPos,
    /// After a window closes, the others are numbered again from
    /// [`FIRST_INDEX`] (`renumber_windows`).
    pub renumber: bool,
    next_session: SessionId,
    next_window: WindowId,
}

impl Model {
    /// Nothing yet.
    pub fn new(status: StatusPos) -> Model {
        Model { status, ..Model::default() }
    }

    /// The rectangle windows are laid out in, for a terminal of `size`.
    pub fn area_for(&self, size: (u16, u16)) -> Rect {
        let (w, h) = size;
        match self.status {
            _ if h < 2 => Rect { x: 0, y: 0, w, h },
            StatusPos::Off => Rect { x: 0, y: 0, w, h },
            StatusPos::Bottom => Rect { x: 0, y: 0, w, h: h - 1 },
            StatusPos::Top => Rect { x: 0, y: 1, w, h: h - 1 },
        }
    }

    /// The row the status is drawn on in a terminal `rows` high.
    pub fn status_row(&self, rows: u16) -> Option<u16> {
        match self.status {
            _ if rows < 2 => None,
            StatusPos::Off => None,
            StatusPos::Bottom => Some(rows - 1),
            StatusPos::Top => Some(0),
        }
    }

    /// A session's window area.
    pub fn area(&self, sid: SessionId) -> Rect {
        self.sessions.get(&sid).map_or_else(Rect::default, |s| self.area_for(s.size))
    }

    /// The id the next session will have (ids are never reused).
    pub fn next_session_id(&self) -> SessionId {
        self.next_session
    }

    /// A new session of one window of one pane; the window's size is what
    /// [`Model::area_for`] gives for `size`.
    pub fn add_session(&mut self, name: String, size: (u16, u16), pane: PaneId) -> SessionId {
        let sid = self.next_session;
        self.next_session += 1;
        let w = self.new_window(FIRST_INDEX, pane);
        let current = w.id;
        self.sessions.insert(sid, Session { name, windows: vec![w], current, last_window: None, size });
        sid
    }

    fn new_window(&mut self, index: u32, pane: PaneId) -> Window {
        let id = self.next_window;
        self.next_window += 1;
        Window { id, index, name: None, layout: Layout::new(pane), active: pane, last: None, zoomed: false }
    }

    /// The current window and the one `by` places from it (-1: before, 1:
    /// after) change places and numbers; the current window stays current.
    /// False if there is no window there.
    pub fn swap_window(&mut self, sid: SessionId, by: isize) -> bool {
        let Some(s) = self.sessions.get_mut(&sid) else { return false };
        let Some(i) = s.windows.iter().position(|w| w.id == s.current) else { return false };
        let Some(j) = i.checked_add_signed(by).filter(|j| *j < s.windows.len()) else { return false };
        let (a, b) = (s.windows[i].index, s.windows[j].index);
        s.windows[i].index = b;
        s.windows[j].index = a;
        s.windows.swap(i, j);
        true
    }

    /// A new window of one pane, at the lowest free number; it becomes
    /// current.
    pub fn add_window(&mut self, sid: SessionId, pane: PaneId) -> Option<WindowId> {
        let index = {
            let s = self.sessions.get(&sid)?;
            (FIRST_INDEX..).find(|i| !s.windows.iter().any(|w| w.index == *i))?
        };
        let w = self.new_window(index, pane);
        let id = w.id;
        let s = self.sessions.get_mut(&sid)?;
        let at = s.windows.partition_point(|x| x.index < index);
        s.windows.insert(at, w);
        s.last_window = Some(s.current);
        s.current = id;
        Some(id)
    }

    /// The session and window `pane` is in.
    pub fn find_pane(&self, pane: PaneId) -> Option<(SessionId, WindowId)> {
        self.sessions
            .iter()
            .find_map(|(sid, s)| s.windows.iter().find(|w| w.layout.panes().contains(&pane)).map(|w| (*sid, w.id)))
    }

    /// The session's current window and its active pane.
    pub fn active(&self, sid: SessionId) -> Option<PaneId> {
        self.sessions.get(&sid).map(|s| s.window().active)
    }

    /// The current window laid out: when zoomed, the active pane alone.
    pub fn placed(&self, sid: SessionId) -> Placed {
        let Some(s) = self.sessions.get(&sid) else { return Placed::default() };
        let area = self.area_for(s.size);
        let w = s.window();
        if w.zoomed { Placed { panes: vec![(w.active, area)], dividers: Vec::new() } } else { w.layout.layout(area) }
    }

    /// The size every pane of the session should have. A zoomed window's
    /// other panes keep theirs (they are not listed).
    pub fn sizes(&self, sid: SessionId) -> Vec<(PaneId, (u16, u16))> {
        let Some(s) = self.sessions.get(&sid) else { return Vec::new() };
        let area = self.area_for(s.size);
        let mut v = Vec::new();
        for w in &s.windows {
            if w.zoomed {
                v.push((w.active, (area.w, area.h)));
            } else {
                v.extend(w.layout.layout(area).panes.into_iter().map(|(p, r)| (p, (r.w, r.h))));
            }
        }
        v
    }

    /// The size a new pane splitting `pane` would have, if it is big
    /// enough to split.
    pub fn split_size(&self, pane: PaneId, split: Split) -> Option<(u16, u16)> {
        let (sid, wid) = self.find_pane(pane)?;
        let s = &self.sessions[&sid];
        let area = self.area_for(s.size);
        let w = s.windows.iter().find(|w| w.id == wid)?;
        if !w.layout.can_split(area, pane, split) {
            return None;
        }
        let mut l = w.layout.clone();
        l.split(pane, split, PaneId::MAX);
        l.layout(area).rect(PaneId::MAX).map(|r| (r.w, r.h))
    }

    /// Splits `pane`; `new` becomes the active pane. Unzooms.
    pub fn split(&mut self, pane: PaneId, split: Split, new: PaneId) -> bool {
        let Some((sid, wid)) = self.find_pane(pane) else { return false };
        let Some(w) = self.sessions.get_mut(&sid).and_then(|s| s.windows.iter_mut().find(|w| w.id == wid)) else {
            return false;
        };
        if !w.layout.split(pane, split, new) {
            return false;
        }
        w.zoomed = false;
        w.last = Some(w.active);
        w.active = new;
        true
    }

    /// Removes a pane (its program ended or it was closed), and its window
    /// and session if it was their last.
    pub fn remove_pane(&mut self, pane: PaneId) -> Option<Removed> {
        let (sid, wid) = self.find_pane(pane)?;
        let area = self.area(sid);
        let s = self.sessions.get_mut(&sid)?;
        let wi = s.windows.iter().position(|w| w.id == wid)?;
        let w = &mut s.windows[wi];
        if w.layout.panes().len() > 1 {
            let before = w.layout.layout(area);
            let corner = before.rect(pane).map(|r| (r.x, r.y));
            w.layout.remove(pane);
            w.zoomed = false;
            if w.last == Some(pane) {
                w.last = None;
            }
            if w.active == pane {
                // The last active pane, else the one that took its place.
                let after = w.layout.layout(area);
                w.active = w
                    .last
                    .take()
                    .or_else(|| corner.and_then(|(x, y)| after.pane_at(x, y)))
                    .unwrap_or_else(|| w.layout.panes()[0]);
            }
            return Some(Removed::Pane(sid));
        }
        s.windows.remove(wi);
        if s.windows.is_empty() {
            self.sessions.remove(&sid);
            return Some(Removed::Session(sid));
        }
        if self.renumber {
            for (n, w) in s.windows.iter_mut().enumerate() {
                w.index = FIRST_INDEX + n as u32;
            }
        }
        if s.last_window == Some(wid) {
            s.last_window = None;
        }
        if s.current == wid {
            // The last window, else the next one, else the one before.
            let next = s
                .last_window
                .take()
                .filter(|l| s.windows.iter().any(|w| w.id == *l))
                .unwrap_or_else(|| s.windows[wi.min(s.windows.len() - 1)].id);
            s.current = next;
        }
        Some(Removed::Window(sid))
    }

    /// Removes a session; its panes, to close.
    pub fn remove_session(&mut self, sid: SessionId) -> Vec<PaneId> {
        self.sessions.remove(&sid).map_or_else(Vec::new, |s| s.windows.iter().flat_map(|w| w.layout.panes()).collect())
    }

    /// The panes of the session's current window.
    pub fn window_panes(&self, sid: SessionId) -> Vec<PaneId> {
        self.sessions.get(&sid).map_or_else(Vec::new, |s| s.window().layout.panes())
    }

    fn set_active(&mut self, sid: SessionId, pane: PaneId) -> bool {
        let Some(s) = self.sessions.get_mut(&sid) else { return false };
        let w = s.window_mut();
        if w.active == pane || !w.layout.panes().contains(&pane) {
            return false;
        }
        w.zoomed = false;
        w.last = Some(w.active);
        w.active = pane;
        true
    }

    /// Makes `pane` active, and its window current.
    pub fn focus_pane(&mut self, pane: PaneId) -> bool {
        let Some((sid, wid)) = self.find_pane(pane) else { return false };
        let changed = self.select_window_id(sid, wid);
        self.set_active(sid, pane) || changed
    }

    /// The pane next to the active one in `dir` becomes active.
    pub fn focus(&mut self, sid: SessionId, dir: Dir) -> bool {
        let Some(s) = self.sessions.get(&sid) else { return false };
        let w = s.window();
        let placed = w.layout.layout(self.area_for(s.size));
        match placed.neighbour(w.active, dir) {
            Some(p) => self.set_active(sid, p),
            None => false,
        }
    }

    /// The next pane in order (or the one before), round.
    pub fn cycle_pane(&mut self, sid: SessionId, forward: bool) -> bool {
        let Some(s) = self.sessions.get(&sid) else { return false };
        let w = s.window();
        let panes = w.layout.panes();
        let i = panes.iter().position(|p| *p == w.active).unwrap_or(0);
        let n = panes.len();
        let next = panes[if forward { (i + 1) % n } else { (i + n - 1) % n }];
        self.set_active(sid, next)
    }

    /// The pane active before becomes active again.
    pub fn last_pane(&mut self, sid: SessionId) -> bool {
        let Some(last) = self.sessions.get(&sid).and_then(|s| s.window().last) else { return false };
        self.set_active(sid, last)
    }

    fn select_window_id(&mut self, sid: SessionId, wid: WindowId) -> bool {
        let Some(s) = self.sessions.get_mut(&sid) else { return false };
        if s.current == wid || !s.windows.iter().any(|w| w.id == wid) {
            return false;
        }
        s.last_window = Some(s.current);
        s.current = wid;
        true
    }

    /// The window numbered `index` becomes current.
    pub fn select_window(&mut self, sid: SessionId, index: u32) -> bool {
        let Some(wid) = self.sessions.get(&sid).and_then(|s| s.windows.iter().find(|w| w.index == index)).map(|w| w.id)
        else {
            return false;
        };
        self.select_window_id(sid, wid)
    }

    /// The next window (or the one before), round.
    pub fn cycle_window(&mut self, sid: SessionId, forward: bool) -> bool {
        let Some(s) = self.sessions.get(&sid) else { return false };
        let n = s.windows.len();
        let i = s.windows.iter().position(|w| w.id == s.current).unwrap_or(0);
        let wid = s.windows[if forward { (i + 1) % n } else { (i + n - 1) % n }].id;
        self.select_window_id(sid, wid)
    }

    /// The window current before becomes current again.
    pub fn last_window(&mut self, sid: SessionId) -> bool {
        let Some(l) = self.sessions.get(&sid).and_then(|s| s.last_window) else { return false };
        self.select_window_id(sid, l)
    }

    /// Zooms the active pane, or unzooms. Nothing with one pane.
    pub fn toggle_zoom(&mut self, sid: SessionId) -> bool {
        let Some(s) = self.sessions.get_mut(&sid) else { return false };
        let w = s.window_mut();
        if w.layout.panes().len() < 2 {
            return false;
        }
        w.zoomed = !w.zoomed;
        true
    }

    /// Moves the active pane's edge that faces `dir` by `n` cells.
    pub fn resize(&mut self, sid: SessionId, dir: Dir, n: u16) -> bool {
        let area = self.area(sid);
        let Some(s) = self.sessions.get_mut(&sid) else { return false };
        let w = s.window_mut();
        w.zoomed = false;
        let active = w.active;
        w.layout.resize(area, active, dir, n)
    }

    /// Puts a divider of the current window (by its path; `area` its
    /// split's rectangle) on cell `pos`.
    pub fn place_divider(&mut self, sid: SessionId, path: &[bool], area: Rect, pos: u16) {
        if let Some(s) = self.sessions.get_mut(&sid) {
            s.window_mut().layout.place_divider(path, area, pos);
        }
    }

    /// The size of the terminal the session is drawn for.
    pub fn set_size(&mut self, sid: SessionId, size: (u16, u16)) -> bool {
        let Some(s) = self.sessions.get_mut(&sid) else { return false };
        let changed = s.size != size;
        s.size = size;
        changed
    }

    /// Names the window `pane` is in (`""`: named by its program again).
    pub fn rename_window(&mut self, pane: PaneId, name: &str) -> bool {
        let Some((sid, wid)) = self.find_pane(pane) else { return false };
        let Some(w) = self.sessions.get_mut(&sid).and_then(|s| s.windows.iter_mut().find(|w| w.id == wid)) else {
            return false;
        };
        w.name = (!name.is_empty()).then(|| name.to_string());
        true
    }

    /// The panes of the window `pane` is in.
    pub fn panes_beside(&self, pane: PaneId) -> Vec<PaneId> {
        let Some((sid, wid)) = self.find_pane(pane) else { return Vec::new() };
        self.sessions[&sid].windows.iter().find(|w| w.id == wid).map_or_else(Vec::new, |w| w.layout.panes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: u16, y: u16, w: u16, h: u16) -> Rect {
        Rect { x, y, w, h }
    }

    #[test]
    fn splits_focus_and_close() {
        let mut m = Model::new(StatusPos::Bottom);
        let s = m.add_session("0".into(), (81, 25), 1);
        assert_eq!(m.area(s), rect(0, 0, 81, 24));
        assert_eq!(m.status_row(25), Some(24));
        assert_eq!(m.split_size(1, Split::Right), Some((40, 24)));
        assert!(m.split(1, Split::Right, 2));
        assert_eq!(m.active(s), Some(2));
        assert_eq!(m.sizes(s), vec![(1, (40, 24)), (2, (40, 24))]);
        assert!(m.split(2, Split::Down, 3));
        assert_eq!(
            m.placed(s).panes,
            vec![(1, rect(0, 0, 40, 24)), (2, rect(41, 0, 40, 12)), (3, rect(41, 13, 40, 11))]
        );
        assert!(m.focus(s, Dir::Left));
        assert_eq!(m.active(s), Some(1));
        assert!(!m.focus(s, Dir::Left), "nothing there");
        assert!(m.last_pane(s));
        assert_eq!(m.active(s), Some(3));
        assert!(m.cycle_pane(s, true));
        assert_eq!(m.active(s), Some(1));
        assert!(m.cycle_pane(s, false));
        assert_eq!(m.active(s), Some(3));

        // Zoomed: the active pane alone, at the whole size; the others keep
        // theirs.
        assert!(m.toggle_zoom(s));
        assert_eq!(m.placed(s).panes, vec![(3, rect(0, 0, 81, 24))]);
        assert_eq!(m.sizes(s), vec![(3, (81, 24))]);
        // Focusing another pane unzooms.
        assert!(m.focus(s, Dir::Up));
        assert!(!m.sessions[&s].window().zoomed);

        // The active pane closes: the one active before takes over.
        assert_eq!(m.active(s), Some(2));
        assert_eq!(m.remove_pane(2), Some(Removed::Pane(s)));
        assert_eq!(m.active(s), Some(3));
        assert_eq!(m.placed(s).rect(3), Some(rect(41, 0, 40, 24)));
        // Without a previous pane: the one now where it was.
        assert!(m.split(1, Split::Down, 4));
        m.sessions.get_mut(&s).unwrap().windows[0].last = None;
        assert_eq!(m.remove_pane(4), Some(Removed::Pane(s)));
        assert_eq!(m.active(s), Some(1));
        assert_eq!(m.remove_pane(1), Some(Removed::Pane(s)));
        assert_eq!(m.remove_pane(3), Some(Removed::Session(s)));
        assert!(m.sessions.is_empty());
    }

    /// tmux's `swap-window -t -1` / `+1`, and `renumber-windows on`.
    #[test]
    fn swapping_and_renumbering_windows() {
        let mut m = Model::new(StatusPos::Bottom);
        let s = m.add_session("0".into(), (80, 24), 1);
        let w1 = m.sessions[&s].current;
        let w2 = m.add_window(s, 2).unwrap();
        let w3 = m.add_window(s, 3).unwrap();
        let order = |m: &Model| m.sessions[&s].windows.iter().map(|w| (w.index, w.id)).collect::<Vec<_>>();
        // The current window (3) moves left: it is 2 now, still current.
        assert!(m.swap_window(s, -1));
        assert_eq!(order(&m), vec![(1, w1), (2, w3), (3, w2)]);
        assert_eq!(m.sessions[&s].current, w3);
        assert!(m.swap_window(s, -1));
        assert_eq!(order(&m), vec![(1, w3), (2, w1), (3, w2)]);
        assert!(!m.swap_window(s, -1), "nothing before the first");
        assert!(m.swap_window(s, 1));
        assert_eq!(order(&m), vec![(1, w1), (2, w3), (3, w2)]);

        // Without renumbering a gap stays; with it, 1, 2 ...
        assert_eq!(m.remove_pane(3), Some(Removed::Window(s)));
        assert_eq!(order(&m), vec![(1, w1), (3, w2)]);
        let w4 = m.add_window(s, 4).unwrap();
        assert_eq!(order(&m), vec![(1, w1), (2, w4), (3, w2)]);
        m.renumber = true;
        assert_eq!(m.remove_pane(1), Some(Removed::Window(s)));
        assert_eq!(order(&m), vec![(1, w4), (2, w2)]);
    }

    #[test]
    fn windows() {
        let mut m = Model::new(StatusPos::Top);
        let s = m.add_session("work".into(), (80, 24), 1);
        assert_eq!(m.area(s), rect(0, 1, 80, 23));
        assert_eq!(m.status_row(24), Some(0));
        let w1 = m.sessions[&s].current;
        let w2 = m.add_window(s, 2).unwrap();
        let w3 = m.add_window(s, 3).unwrap();
        let idx = |m: &Model| m.sessions[&s].windows.iter().map(|w| w.index).collect::<Vec<_>>();
        assert_eq!(idx(&m), vec![1, 2, 3]);
        assert_eq!(m.sessions[&s].current, w3);
        assert!(m.last_window(s));
        assert_eq!(m.sessions[&s].current, w2);
        assert!(m.select_window(s, 1));
        assert_eq!(m.sessions[&s].current, w1);
        assert!(!m.select_window(s, 9));
        assert!(m.cycle_window(s, false));
        assert_eq!(m.sessions[&s].current, w3);
        assert!(m.cycle_window(s, true));
        assert_eq!(m.sessions[&s].current, w1);
        // Window 2 goes: its number is free for the next.
        assert_eq!(m.remove_pane(2), Some(Removed::Window(s)));
        assert_eq!(m.sessions[&s].current, w1, "not the current window");
        m.add_window(s, 4).unwrap();
        assert_eq!(idx(&m), vec![1, 2, 3]);
        // The current window goes: the last one becomes current.
        assert_eq!(m.remove_pane(4), Some(Removed::Window(s)));
        assert_eq!(m.sessions[&s].current, w1);
        // No last window: the next one.
        assert_eq!(m.remove_pane(1), Some(Removed::Window(s)));
        assert_eq!(m.sessions[&s].current, w3);
        assert!(!m.focus_pane(3), "already the active pane");
        assert!(m.rename_window(3, "logs"));
        assert_eq!(m.panes_beside(3), vec![3]);
        assert_eq!(m.sessions[&s].window().name.as_deref(), Some("logs"));
        assert_eq!(m.remove_session(s), vec![3]);
    }

    #[test]
    fn the_session_takes_its_client_size() {
        let mut m = Model::new(StatusPos::Bottom);
        let s = m.add_session("0".into(), (80, 24), 1);
        m.split(1, Split::Right, 2);
        assert!(m.set_size(s, (40, 10)));
        assert_eq!(m.sizes(s), vec![(1, (20, 9)), (2, (19, 9))]);
        assert!(!m.set_size(s, (40, 10)));
        assert!(m.set_size(s, (80, 24)));
        assert_eq!(m.sizes(s), vec![(1, (40, 23)), (2, (39, 23))]);
        // Too small to split.
        m.set_size(s, (8, 3));
        assert_eq!(m.split_size(2, Split::Right), None);
        assert_eq!(m.split_size(2, Split::Down), None);
        m.set_size(s, (80, 24));
        assert!(m.resize(s, Dir::Left, 10));
        assert_eq!(m.sizes(s), vec![(1, (30, 23)), (2, (49, 23))]);
        // Off: no status row.
        let mut m = Model::new(StatusPos::Off);
        let s = m.add_session("0".into(), (80, 24), 1);
        assert_eq!(m.sizes(s), vec![(1, (80, 24))]);
        assert_eq!(m.status_row(24), None);
    }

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

    /// Review, exploratory: random commands, sizes and closes; the model
    /// stays whole.
    #[test]
    fn explore_random_models() {
        fn check(m: &Model) {
            for (sid, s) in &m.sessions {
                assert!(!s.windows.is_empty());
                assert!(s.windows.iter().any(|w| w.id == s.current), "current");
                if let Some(l) = s.last_window {
                    assert!(s.windows.iter().any(|w| w.id == l), "last window is gone");
                    assert_ne!(l, s.current, "last window is the current one");
                }
                let idx: Vec<u32> = s.windows.iter().map(|w| w.index).collect();
                assert!(idx.windows(2).all(|p| p[0] < p[1]), "{idx:?}");
                assert!(idx[0] >= FIRST_INDEX);
                for w in &s.windows {
                    let panes = w.layout.panes();
                    assert!(panes.contains(&w.active), "active");
                    if let Some(l) = w.last {
                        assert!(panes.contains(&l), "last pane is gone");
                        assert_ne!(l, w.active);
                    }
                    assert!(!w.zoomed || panes.len() > 1, "zoomed alone");
                }
                // What is shown and what is sized.
                let placed = m.placed(*sid);
                let active = m.active(*sid).unwrap();
                assert!(placed.rect(active).is_some(), "the active pane is shown");
                let sizes = m.sizes(*sid);
                let mut ids: Vec<PaneId> = sizes.iter().map(|(p, _)| *p).collect();
                ids.sort_unstable();
                ids.dedup();
                assert_eq!(ids.len(), sizes.len());
                for (p, r) in &placed.panes {
                    assert_eq!(sizes.iter().find(|(q, _)| q == p).map(|(_, s)| *s), Some((r.w, r.h)));
                }
            }
        }
        let mut rng = Rng(0x2545_f491_4f6c_dd1d);
        for round in 0..400 {
            let status = [StatusPos::Bottom, StatusPos::Top, StatusPos::Off][round % 3];
            let mut m = Model::new(status);
            m.renumber = round % 2 == 0;
            let mut next: PaneId = 0;
            let mut live: Vec<PaneId> = Vec::new();
            for _ in 0..200 {
                if m.sessions.is_empty() || rng.below(40) == 0 {
                    let s = m.add_session(format!("{next}"), (rng.below(120) as u16, rng.below(40) as u16), next);
                    assert!(m.sessions.contains_key(&s));
                    live.push(next);
                    next += 1;
                }
                let sids: Vec<SessionId> = m.sessions.keys().copied().collect();
                let sid = sids[rng.below(sids.len() as u64) as usize];
                let pane = live[rng.below(live.len() as u64) as usize];
                let dir = [Dir::Left, Dir::Right, Dir::Up, Dir::Down][rng.below(4) as usize];
                match rng.below(22) {
                    0..=2 => {
                        let s = if rng.below(2) == 0 { Split::Right } else { Split::Down };
                        if m.split_size(pane, s).is_some() {
                            assert!(m.split(pane, s, next));
                            live.push(next);
                            next += 1;
                        }
                    }
                    3 | 4 => {
                        assert!(m.remove_pane(pane).is_some());
                        live.retain(|p| *p != pane);
                        assert!(m.find_pane(pane).is_none());
                    }
                    5 => {
                        m.add_window(sid, next).unwrap();
                        live.push(next);
                        next += 1;
                    }
                    6 => {
                        m.focus(sid, dir);
                    }
                    7 => {
                        m.focus_pane(pane);
                    }
                    8 => {
                        m.cycle_pane(sid, rng.below(2) == 0);
                    }
                    9 => {
                        m.last_pane(sid);
                    }
                    10 => {
                        m.select_window(sid, rng.below(6) as u32);
                    }
                    11 => {
                        m.cycle_window(sid, rng.below(2) == 0);
                    }
                    12 => {
                        m.last_window(sid);
                    }
                    13 => {
                        m.toggle_zoom(sid);
                    }
                    14 => {
                        m.resize(sid, dir, [1u16, 5, 65535][rng.below(3) as usize]);
                    }
                    15 => {
                        m.set_size(sid, (rng.below(6) as u16, rng.below(4) as u16));
                    }
                    16 => {
                        m.set_size(sid, (rng.below(200) as u16, rng.below(60) as u16));
                    }
                    17 => {
                        m.swap_window(sid, if rng.below(2) == 0 { -1 } else { 1 });
                    }
                    18 => {
                        let placed = m.placed(sid);
                        if let Some(d) = placed.dividers.get(rng.below(placed.dividers.len() as u64) as usize) {
                            m.place_divider(sid, &d.path, d.area, rng.below(200) as u16);
                        }
                    }
                    19 => {
                        m.rename_window(pane, if rng.below(2) == 0 { "" } else { "name" });
                    }
                    20 if rng.below(8) == 0 => {
                        for p in m.remove_session(sid) {
                            live.retain(|q| *q != p);
                        }
                    }
                    _ => {
                        let _ =
                            (m.window_panes(sid), m.panes_beside(pane), m.area(sid), m.status_row(rng.below(4) as u16));
                    }
                }
                check(&m);
                let mut all: Vec<PaneId> =
                    m.sessions.values().flat_map(|s| s.windows.iter().flat_map(|w| w.layout.panes())).collect();
                all.sort_unstable();
                let mut l = live.clone();
                l.sort_unstable();
                assert_eq!(all, l, "panes lost or kept");
                if live.is_empty() {
                    assert!(m.sessions.is_empty());
                }
            }
        }
    }
}
