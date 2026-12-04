//! Where a screen's rows keep their cells (D-127): chunks written front to
//! back, as output comes, each row holding the cells it was written to
//! rather than the screen's width.
//!
//! - The row output streams into is at the head of the newest chunk and
//!   grows in place: a character costs a few comparisons and a store
//!   (`grow_in_place`). A row scrolling off copies nothing: it stays where
//!   it is, and a new row (holding no cells) starts at the head.
//! - A row written again further than it holds, away from the head (the
//!   cursor went back to it, or it was reused), moves to the head with
//!   room for the whole width, so it does not move again. A new row moves
//!   for nothing.
//! - A chunk counts the rows with cells in it and is free when none is
//!   left: the next chunk to start takes its place. The scrollback drops
//!   its oldest rows, so chunks come free in the order they were written.
//!   Screen rows left in old chunks are moved on when a chunk starts
//!   (`Screen::unpin`), so a status line does not hold an old chunk.
//! - A chunk also counts its dead cells (`dead`: written before, no row's
//!   now; growth at the head leaves it alone, so the count costs nothing
//!   per character). While the chunks hold more than twice what their rows
//!   need (and four chunks more), one that is old (not the newest two) and
//!   less than half used has its
//!   rows moved to the head when a chunk starts, and so comes free
//!   ([`sparse`](Cells::sparse), `Screen::unpin`): rows moved and cut back
//!   leave dead cells behind them, and without this one row of the
//!   scrollback kept a whole chunk of them alive (the review of
//!   2026-12-04: 2.6 GB for a terminal's scrollback from 26 MB of output).
//!   The chunk holding the oldest row of the scrollback is left alone: it
//!   is the one the scrollback is dropping, row by row, and moving its
//!   last rows would only copy what is about to go.
//! - Cells past a row's length are empty (`Cell::DEFAULT`) without being
//!   stored. A row's cells from its length to its capacity are its own but
//!   hold anything: they are made empty when the row grows into them.
//! - A chunk's cells past where it is written are empty, made so a block
//!   at a time ahead of the writing (a chunk's memory is touched as it
//!   fills, not when it is made). Printing into them stores only the
//!   character. A chunk used again keeps its cells and makes them empty
//!   again ahead of the writing (a `memset`; copying them from an empty
//!   block cost `ls` 5% on Linux).
//!
//! The chunks are a slab: a row names its chunk by its place in a `Vec`
//! (one bounds check to find its cells, as a row's own `Vec` was).
//! Nothing here allocates in steady state: a free chunk's buffer is kept
//! for the next (one of them: the others are given back).

use alloc::vec::Vec;

use crate::cell::Cell;
use crate::row::Line;

/// Cells in a chunk, at least (256 KiB): some 300 lines of 50 characters.
const CHUNK: usize = 16 * 1024;

/// Cells made empty at a time ahead of the writing.
const BLOCK: usize = 1024;

/// Cells made empty ahead of the writing at a time: about a row. (A block
/// at a time filled the processor's store buffer with stores to memory
/// not in its caches, an old chunk's, and everything waited on them: `ls`
/// 6% slower on Linux. A row at a time drains while the next is parsed,
/// as a reused row's reset did.)
const AHEAD: usize = 64;

/// What a chunk's new memory is made from: a copy (`Vec::resize` wrote
/// the cells one by one, a quarter of the time of `cat`).
static EMPTY: [Cell; BLOCK] = [Cell::DEFAULT; BLOCK];

/// Makes `cells` empty.
#[inline]
fn clear(cells: &mut [Cell]) {
    if cells.len() <= 4 {
        cells.fill(Cell::DEFAULT);
    } else {
        for part in cells.chunks_mut(BLOCK) {
            part.copy_from_slice(&EMPTY[..part.len()]);
        }
    }
}

#[derive(Clone, Debug, Default)]
struct Chunk {
    /// Its capacity is the chunk's size, its length how far its memory has
    /// been used.
    cells: Vec<Cell>,
    /// How far it is written: rows' cells are before it.
    top: usize,
    /// How far it is ready: `cells[top..clean]` are all `Cell::DEFAULT`;
    /// those after hold anything (left from an earlier use).
    clean: usize,
    /// Rows with cells here; none: the chunk is free.
    live: u32,
    /// Cells before `top` that no row has room for (freed away from the
    /// head): `top - dead` is what the rows' `cap`s add up to.
    dead: u32,
    /// The generation it started in (`Cells::generation`).
    born: u32,
}

impl Chunk {
    /// Makes the cells up to `end` (at most the capacity) ready.
    #[inline]
    fn ready(&mut self, end: usize) {
        if end > self.clean {
            self.extend(end);
        }
    }

    #[cold]
    fn extend(&mut self, end: usize) {
        let n = end.max(self.clean + AHEAD).min(self.cells.capacity());
        let used = n.min(self.cells.len());
        if used > self.clean {
            for part in self.cells[self.clean..used].chunks_mut(BLOCK) {
                part.copy_from_slice(&EMPTY[..part.len()]);
            }
        }
        while self.cells.len() < n {
            let k = (n - self.cells.len()).min(BLOCK);
            self.cells.extend_from_slice(&EMPTY[..k]);
        }
        self.clean = n;
    }

    /// Free: written again from the start, its cells made ready again.
    fn empty(&mut self) {
        (self.top, self.clean, self.dead) = (0, 0, 0);
    }

    /// Room left after `top`.
    #[inline]
    fn room(&self) -> usize {
        self.cells.capacity() - self.top
    }
}

/// The cells of one screen's rows (see the module's documentation).
#[derive(Clone, Debug)]
pub(crate) struct Cells {
    /// The slab; `chunks[head]` is the newest, written to.
    chunks: Vec<Chunk>,
    head: usize,
    /// Chunks started so far.
    generation: u32,
    /// Cells in a screenful: a chunk holds two (so the screen's rows are in
    /// the newest two chunks while output streams).
    screen: usize,
}

impl Cells {
    pub(crate) fn new(screen: usize) -> Cells {
        Cells { chunks: Vec::new(), head: 0, generation: 0, screen }
    }

    /// The screen changed size.
    pub(crate) fn set_screen(&mut self, screen: usize) {
        self.screen = screen;
    }

    /// Chunks started so far: changes when one starts.
    #[inline]
    pub(crate) fn generation(&self) -> u32 {
        self.generation
    }

    /// The cells `l` holds.
    #[inline]
    pub(crate) fn get(&self, l: &Line) -> &[Cell] {
        if l.len == 0 {
            return &[];
        }
        let at = l.at as usize;
        &self.chunks[l.chunk as usize].cells[at..at + l.len as usize]
    }

    /// The cells `l` holds, to change.
    #[inline]
    pub(crate) fn get_mut(&mut self, l: &Line) -> &mut [Cell] {
        if l.len == 0 {
            return &mut [];
        }
        let at = l.at as usize;
        &mut self.chunks[l.chunk as usize].cells[at..at + l.len as usize]
    }

    /// True if the row's cells end where the newest chunk is written to: it
    /// can grow and shrink in place.
    #[inline]
    fn at_head(&self, chunk: u32, at: u32, cap: u32) -> bool {
        cap > 0
            && chunk as usize == self.head
            && self.chunks.get(self.head).is_some_and(|c| c.top == at as usize + cap as usize)
    }

    /// True if `l`'s cells are in the newest two chunks.
    #[inline]
    pub(crate) fn is_recent(&self, l: &Line) -> bool {
        self.generation.wrapping_sub(self.chunks[l.chunk as usize].born) <= 1
    }

    /// The usual growth, made for being called on every character: `l`,
    /// at the head and holding all it has room for, or new (holding no
    /// cells), takes `end` cells at the head where they are ready: its
    /// where they start ([`head_cells`](Self::head_cells)). None if it is
    /// not that case (then [`grow`](Self::grow)).
    #[inline(always)]
    pub(crate) fn grow_in_place(&mut self, l: &mut Line, end: usize) -> Option<usize> {
        let head = self.head;
        let c = self.chunks.get_mut(head)?;
        let at = if l.cap == 0 {
            // New: starts at the head.
            if c.top + end > c.clean {
                if c.top + end > c.cells.capacity() {
                    return None;
                }
                c.extend(c.top + end);
            }
            (l.chunk, l.at) = (head as u32, c.top as u32);
            c.live += 1;
            c.top
        } else {
            // Its cells end where the chunk is written to (so it has no room
            // past them either).
            let at = l.at as usize;
            if l.chunk as usize != head || at + l.len as usize != c.top || at + end > c.cells.capacity() {
                return None;
            }
            c.ready(at + end);
            at
        };
        c.top = at + end;
        (l.len, l.cap) = (end as u32, end as u32);
        Some(at)
    }

    /// The cells from `at` to `end` of the newest chunk: a row's, after
    /// [`grow_in_place`](Self::grow_in_place).
    #[inline(always)]
    pub(crate) fn head_cells(&mut self, at: usize, end: usize) -> &mut [Cell] {
        &mut self.chunks[self.head].cells[at..at + end]
    }

    /// Makes `l` hold `end` cells, more than it does; the new ones empty.
    /// `cols` is the screen's width.
    pub(crate) fn grow(&mut self, l: &mut Line, end: usize, cols: usize) {
        let (at, len, cap) = (l.at as usize, l.len as usize, l.cap as usize);
        if end <= cap {
            clear(&mut self.chunks[l.chunk as usize].cells[at + len..at + end]);
            l.len = end as u32;
            return;
        }
        if self.at_head(l.chunk, l.at, l.cap) && at + end <= self.chunks[self.head].cells.capacity() {
            let c = &mut self.chunks[self.head];
            c.ready(at + end);
            clear(&mut c.cells[at + len..at + cap]);
            c.top = at + end;
            (l.len, l.cap) = (end as u32, end as u32);
            return;
        }
        // Moved to the head: a new row as it is (it grows in place from
        // there); a row that had cells, with room for the whole width (it
        // is written out of order, or reused: it should not move again).
        let cap = if cap == 0 { end } else { cols.max(end) };
        self.move_to_head(l, cap);
        l.len = end as u32;
    }

    /// Moves `l`'s cells to the head, with room for `cap` (at least its
    /// length); the room after its cells is empty.
    fn move_to_head(&mut self, l: &mut Line, cap: usize) {
        let (chunk, at) = self.reserve(cap);
        let len = l.len as usize;
        if len > 0 {
            let (src, dst, from, to) = (l.chunk as usize, chunk as usize, l.at as usize, at as usize);
            if src == dst {
                self.chunks[dst].cells.copy_within(from..from + len, to);
            } else {
                let mut cells = core::mem::take(&mut self.chunks[dst].cells);
                cells[to..to + len].copy_from_slice(&self.chunks[src].cells[from..from + len]);
                self.chunks[dst].cells = cells;
            }
        }
        self.free(l.chunk, l.at, l.cap);
        (l.chunk, l.at, l.cap) = (chunk, at, cap as u32);
    }

    /// Moves `l` to the head holding only its cells (it is in an old chunk
    /// that it alone keeps); an empty row gives its cells back.
    pub(crate) fn relocate(&mut self, l: &mut Line) {
        if l.len == 0 {
            self.release(l);
        } else {
            let len = l.len as usize;
            self.move_to_head(l, len);
        }
    }

    /// Makes `l` hold `end` cells, fewer than it does. At the head the rest
    /// is given back, unless that is all of it: an emptied row (erased,
    /// reset) keeps its room for what is written next. (Giving it all back
    /// let erasing a screen release one row after another as each became
    /// the head, until the chunk was empty and had to be made ready again
    /// on every redraw.)
    pub(crate) fn shrink(&mut self, l: &mut Line, end: usize) {
        if end > 0 && self.at_head(l.chunk, l.at, l.cap) {
            let c = &mut self.chunks[self.head];
            let new_top = l.at as usize + end;
            clear(&mut c.cells[new_top..c.top]);
            c.top = new_top;
            l.cap = end as u32;
        }
        l.len = end as u32;
    }

    /// Gives back `l`'s cells: it holds none after.
    pub(crate) fn release(&mut self, l: &mut Line) {
        self.free(l.chunk, l.at, l.cap);
        (l.len, l.cap) = (0, 0);
    }

    fn free(&mut self, chunk: u32, at: u32, cap: u32) {
        if cap == 0 {
            return;
        }
        let i = chunk as usize;
        let newest = i == self.head;
        let c = &mut self.chunks[i];
        c.live -= 1;
        if c.live == 0 {
            // Free. The newest is written again from its start; another
            // keeps its buffer if no other free chunk does, for the next.
            c.empty();
            if !newest && self.chunks.iter().enumerate().any(|(j, o)| j != i && o.live == 0 && o.cells.capacity() > 0) {
                self.chunks[i].cells = Vec::new();
            }
            return;
        }
        // At the head: its cells are the chunk's to write again.
        let at = at as usize;
        if newest && c.top == at + cap as usize {
            clear(&mut c.cells[at..c.top]);
            c.top = at;
        } else {
            c.dead += cap;
        }
    }

    /// Room for `cap` cells at the head, empty, counted as one row's:
    /// its chunk and place.
    fn reserve(&mut self, cap: usize) -> (u32, u32) {
        if !self.chunks.get(self.head).is_some_and(|c| c.room() >= cap) {
            self.start(cap);
        }
        let c = &mut self.chunks[self.head];
        let at = c.top;
        c.ready(at + cap);
        c.top = at + cap;
        c.live += 1;
        (self.head as u32, at as u32)
    }

    /// A new newest chunk, with room for at least `cap` cells: a free one
    /// if there is one, its buffer reused if it is big enough.
    #[cold]
    fn start(&mut self, cap: usize) {
        let first = self.chunks.is_empty();
        let screen = 2 * self.screen.max(64);
        let size = if first { screen } else { CHUNK.max(screen) }.max(cap);
        self.generation = self.generation.wrapping_add(1);
        let free = (0..self.chunks.len())
            .filter(|&i| self.chunks[i].live == 0)
            .max_by_key(|&i| self.chunks[i].cells.capacity());
        let i = match free {
            Some(i) => i,
            None => {
                self.chunks.push(Chunk::default());
                self.chunks.len() - 1
            }
        };
        let c = &mut self.chunks[i];
        if c.cells.capacity() < size {
            c.cells = Vec::with_capacity(size);
        }
        c.empty();
        (c.top, c.born) = (0, self.generation);
        self.head = i;
    }

    /// The chunks whose rows should move to the head, by index: old (not
    /// the newest two), holding rows, less than half used, and not
    /// `keep` (the chunk of the scrollback's oldest row). Empty if none.
    /// Only while the chunks in use hold more than twice what their rows
    /// have room for, and four chunks more: output as it comes (a redraw
    /// moves rows and leaves some dead cells) never pays for moving rows.
    pub(crate) fn sparse(&self, keep: Option<u32>) -> Vec<bool> {
        let (held, used) = self
            .chunks
            .iter()
            .filter(|c| c.live > 0)
            .fold((0, 0), |(h, u), c| (h + c.cells.capacity(), u + c.top - c.dead as usize));
        if held <= 2 * used + 4 * CHUNK {
            return Vec::new();
        }
        let now = self.generation;
        let sparse = |(i, c): (usize, &Chunk)| {
            c.live > 0
                && now.wrapping_sub(c.born) > 1
                && Some(i as u32) != keep
                && (c.top - c.dead as usize) * 2 < c.cells.capacity()
        };
        if !self.chunks.iter().enumerate().any(sparse) {
            return Vec::new();
        }
        self.chunks.iter().enumerate().map(sparse).collect()
    }

    /// Checks that the chunks' counts match the rows given (every row of
    /// the screen), that no two rows share a cell, and that what is past
    /// the written part is empty. For tests.
    pub(crate) fn check<'a>(&self, lines: impl Iterator<Item = &'a Line>) -> Result<(), alloc::string::String> {
        use alloc::format;
        let mut live = alloc::vec![0u32; self.chunks.len()];
        let mut used = alloc::vec![0u32; self.chunks.len()];
        let mut spans: Vec<(usize, usize, usize)> = Vec::new();
        for (k, l) in lines.enumerate() {
            if l.len > l.cap {
                return Err(format!("row {k}: {} cells in room for {}", l.len, l.cap));
            }
            if l.cap == 0 {
                continue;
            }
            let i = l.chunk as usize;
            let Some(c) = self.chunks.get(i) else { return Err(format!("row {k}: no chunk {i}")) };
            if l.at as usize + l.cap as usize > c.top {
                return Err(format!("row {k}: cells {}+{} past the chunk's {}", l.at, l.cap, c.top));
            }
            live[i] += 1;
            used[i] += l.cap;
            spans.push((i, l.at as usize, (l.at + l.cap) as usize));
        }
        let free = self.chunks.iter().filter(|c| c.live == 0 && c.cells.capacity() > 0).count();
        for (i, c) in self.chunks.iter().enumerate() {
            if c.live != live[i] {
                return Err(format!("chunk {i}: counts {} rows, holds {}", c.live, live[i]));
            }
            if c.top - c.dead as usize != used[i] as usize {
                return Err(format!("chunk {i}: {} cells written, {} dead, its rows have {}", c.top, c.dead, used[i]));
            }
            if c.top > c.clean || c.clean > c.cells.len() || c.cells[c.top..c.clean].iter().any(|x| *x != Cell::DEFAULT)
            {
                return Err(format!("chunk {i}: not empty from {} to {}", c.top, c.clean));
            }
        }
        if free > 2 {
            return Err(format!("{free} free chunks keep their buffers"));
        }
        spans.sort_unstable();
        for w in spans.windows(2) {
            if w[0].0 == w[1].0 && w[0].2 > w[1].1 {
                return Err(format!("rows share cells: {:?} and {:?}", w[0], w[1]));
            }
        }
        Ok(())
    }

    /// Chunks in use (holding rows, or the newest), the cells all chunks
    /// have room for, and the rows holding cells (for tests and
    /// measurements).
    pub(crate) fn usage(&self) -> (usize, usize, usize) {
        let used = self.chunks.iter().enumerate().filter(|&(i, c)| c.live > 0 || i == self.head).count();
        let rows = self.chunks.iter().map(|c| c.live as usize).sum();
        (used, self.chunks.iter().map(|c| c.cells.capacity()).sum(), rows)
    }
}
