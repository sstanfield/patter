# Notes for a companion multiplexer (working name: pitter)

*Started 2026-12-01 at Steve's request: not a plan, observations to keep in
mind while patter settles, so a multiplexer can share its code and its
interfaces. Add to it when a change touches these seams.*

## What already fits

- **The core is a library.** `patter-vt` is `no_std`, has no I/O, and talks
  to the outside only through `Terminal::advance(bytes, &mut dyn Host)`
  (replies, title, clipboard, cwd, bell) and read-only views (rows,
  cursor, modes, damage by `(RowId, seq)`). A multiplexer pane is exactly
  a `Terminal` plus a PTY. Nothing in it assumes one terminal per process.
- **The PTY layer** (`patter-pty`) spawns and owns one child per `Pty`;
  several are fine. SIGUSR1 handling (`on_sigusr1`) is process-wide, which
  a multiplexer server would want anyway.
- **Input encoding** (`patter_vt::input`: legacy keys, the kitty protocol,
  mouse, paste, focus) works from a pane's `Modes`, so a multiplexer
  re-encodes keys for whichever pane has the focus.
- **The headless shim** (`examples/shim`) already runs programs on a
  terminal without a window: the shape of a multiplexer server's inner
  loop.

## Seams to keep or make (in patter's own interest too)

1. **Pane versus window in the app.** `crates/patter/src/app.rs`'s `Term`
   mixes the window (platform, renderer, fonts, popups, frame pacing) with
   one session (terminal, PTY, reader thread, selection, search, links,
   prompt jumps). Splitting it into a `Pane` (everything per terminal) and
   a window owning panes would let patter itself grow splits or tabs, and
   is the same interface a multiplexer client needs. Worth doing before
   the app grows further.
2. **Frames into a region.** `FrameBuilder::build` lays one terminal out
   from the viewport's top-left (plus padding). Taking an origin and size
   (a sub-rectangle of the window) would let one frame hold several panes;
   the instance types already carry pixel positions, so it is a small
   change in the builder, none in the renderers.
3. **A cell-level output path.** A multiplexer that runs inside another
   terminal (tmux's shape) draws panes as escape sequences, not pixels: a
   "VT renderer" that diffs pane rows (`RowId`/`seq` make that cheap) and
   writes SGR and cursor moves to the outer terminal. It would live beside
   `patter-render`, consuming the same `Terminal` views. Keeping
   `patter-vt`'s row and cell API stable (`Row::text`, `Row::extra`,
   `Cell` attributes) is what makes this possible.
4. **Snapshots and attach.** Detaching and reattaching (sessions that
   outlive their client) needs a pane's state sent to a new client: today
   only `debug::snapshot` (text) exists. A compact serialization of rows
   (cells, clusters, extras, wraps, marks) plus modes and cursor would serve
   both a multiplexer protocol and features like "save scrollback".
5. **Configuration and key bindings.** `Config`, `Action` and `Chord` live
   in the app crate; a multiplexer would want the same file format and
   binding syntax (with its own actions). Moving the parser (not the
   settings) into a small shared crate would keep them consistent.

6. **One logical-line builder.** Search, links, selection and copy each
   join wrapped rows into characters with their cells; three copies had
   drifted (links did not skip a wide character's padding until the
   after-M9 review). `search::push_row` is now shared by search and links;
   selection and copy should use it too, as one `patter-vt` API a
   multiplexer's copy mode would reuse.
7. **Incremental search keyed by rows.** `find_all` rescans everything on
   each damaged frame and reports absolute line numbers, which shift once
   the scrollback is full. Keyed by `(RowId, seq)` and rescanning only
   changed rows, it would be cheaper and stable, and a pane could own it.
8. **Per-pane state now in the window.** Besides the terminal and PTY,
   these belong to a pane: the link hover, the context menu's link, prompt
   jumps, the search, and `Keyboard`'s set of keys whose press the program
   got (kitty releases). The policy in `Keyboard::kitty` (which keys type
   through text, Option as Alt) could move into `patter-vt` as a pure
   function, so a multiplexer re-encoding keys per pane uses the same.
9. **Threads per pane.** Each terminal has its reader (PTY to a bounded
   queue), parser and writer threads (`io.rs`); a multiplexer with many
   panes may want one poll loop for all PTYs instead (the queue and parser
   stay the same). The reload signal wakes one window (`RELOAD_WAKER`);
   several windows or panes in one process need a list. Reload decisions
   (fonts changed, size, terminal options) could be one pure function in
   `config.rs` that both use.
10. **Replies through one gate.** Every reply to the program goes to
    `Host::write_to_pty`; building them through one function that refuses
    control bytes from the program's own input would make echo bugs like
    the XTGETTCAP one (after-M9 review) impossible, also for a multiplexer
    forwarding replies.

11. **The user's commands act on the terminal, not through the parser.**
    Clear Scrollback and Reset are `Terminal::clear_scrollback` and
    `Terminal::reset` (third review: bytes fed in from the main thread
    cut the program's own sequence). A multiplexer's commands on a pane
    (clear, reset, resize) go the same way.
12. **Policy on what leaves the terminal is in one place each.** What a
    link opens (`crates/patter/src/links.rs`, D-78) and what a paste
    sends (`patter_vt::input::encode_paste`, D-79) are pure functions; a
    multiplexer client uses the same ones, and the links module would
    move out of the app crate for it. The child's environment
    (`patter-pty`'s `STALE_VARS`) is where a multiplexer would set its
    own variable for panes.
13. **The end of a session** is the child's exit (D-80: readers end when
    the child has exited and nothing is left to read), not the terminal
    closing: what a multiplexer server needs to reap panes whose shell
    left a job behind.
14. **Who the terminal says it is comes from the embedder** (D-82):
    `TermOptions::version` is what XTVERSION and DA2 report, and the
    program sets `TERM_PROGRAM_VERSION`; the core and the PTY crate only
    have defaults. A multiplexer gives its own. The About window's state
    (`Term::about_state`) is per window today: its grid, program and
    scrollback rows are a pane's (seam 1).

## Not to do now

No code for any of this until patter is Steve's daily driver on both
platforms; then plan it properly (PLAN-style), starting from 1 and 2.
