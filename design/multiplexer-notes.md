# Notes for a companion multiplexer (working name: pitter)

*Started 2026-12-01 at Steve's request: not a plan, observations to keep in
mind while patter settles, so a multiplexer can share its code and its
interfaces. Add to it when a change touches these seams.*

*2026-12-02, later: P0 to P7 are built (`patter-keys`, `patter-session`,
`input::decode`, `patter-render-vt`, `patter-mux`, `pitter`; P4's
layout, model, commands and status row in `patter-mux`, D-89; P5's
gestures, kept search and row text, D-90: seams 6, 7 and 22 done; P6's
key pass-through, D-91: seam 21 done; P7 measured, D-92: seam 9's poll
loop not needed), and after them pitter's colors, themes and settings
(D-93) and its copy mode (D-94). Seams 3, 5, 15, 16 and 20 are done too,
each marked below.*

*2026-12-02: the plan now exists, `design/multiplexer-plan.md`. Steve chose
its shape the same day (D-84, D-85): pitter is a generic server that draws
into any terminal, with patter's interface built into it; patter does not
draw a session's panes itself. The plan's section 3 checked these seams
against the code; what it corrected or added is marked "(check)" below,
and "Which seams the plan uses" at the end says which of them pitter
builds on and which are only patter's own, should it ever want panes.*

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
   one session (terminal, PTY, parser thread, selection, search, links,
   prompt jumps). Splitting it into a `Pane` (everything per terminal) and
   a window owning panes would let patter itself grow splits or tabs, and
   is the same interface a multiplexer client needs. Worth doing before
   the app grows further.
2. **Frames into a region.** `FrameBuilder::build` lays one terminal out
   from the viewport's top-left (plus padding). Taking an origin and size
   (a sub-rectangle of the window) would let one frame hold several panes;
   the instance types already carry pixel positions, so it is a small
   change in the builder, none in the renderers.
   **(check)** Only glyphs and decorations carry pixels. `BgInstance` is
   in cells from the frame's one padding, its extend flags mean "to the
   viewport's edge", and a frame has one clear color. The renderers stay
   untouched only if panes are rectangles of the window's one cell grid
   (an origin in cells, dividers a cell wide): the plan's choice. Row
   caches must become per pane (`RowId`s are per terminal, each from 0),
   and the atlas-overflow retry must cover every pane of the frame.
3. **A cell-level output path.** A multiplexer that runs inside another
   terminal (tmux's shape) draws panes as escape sequences, not pixels: a
   "VT renderer" that diffs pane rows (`RowId`/`seq` make that cheap) and
   writes SGR and cursor moves to the outer terminal. It would live beside
   `patter-render`, consuming the same `Terminal` views. Keeping
   `patter-vt`'s row and cell API stable (`Row::text`, `Row::extra`,
   `Cell` attributes) is what makes this possible. *Done with P2:
   `crates/patter-render-vt` (D-87).*
4. **Snapshots and attach.** Detaching and reattaching (sessions that
   outlive their client) needs a pane's state sent to a new client: today
   only `debug::snapshot` (text) exists. A compact serialization of rows
   (cells, clusters, extras, wraps, marks) plus modes and cursor would serve
   both a multiplexer protocol and features like "save scrollback".
5. **Configuration and key bindings.** `Config`, `Action` and `Chord` live
   in the app crate; a multiplexer would want the same file format and
   binding syntax (with its own actions). Moving the parser (not the
   settings) into a small shared crate would keep them consistent. *Done
   with P0: `Chord` is `patter-keys`', the parser `patter-session`'s
   `conf.rs`; `Config` and `Action` stay patter's, and pitter has its
   own in `patter-mux`'s `command.rs`.*

6. **One logical-line builder.** Search, links, selection and copy each
   join wrapped rows into characters with their cells; three copies had
   drifted (links did not skip a wide character's padding until the
   after-M9 review). `search::push_row` is now shared by search and links;
   selection and copy should use it too, as one `patter-vt` API a
   multiplexer's copy mode would reuse. *Done with P5 (D-90):
   `search::row_chars` is the one loop; search, links and selection copy
   read cells through it.*
7. **Incremental search keyed by rows.** `find_all` rescans everything on
   each damaged frame and reports absolute line numbers, which shift once
   the scrollback is full. Keyed by `(RowId, seq)` and rescanning only
   changed rows, it would be cheaper and stable, and a pane could own it.
   *Done with P5 (D-90): `search::Search`, used by patter's search bar
   and pitter's find prompt.*
8. **Per-pane state now in the window.** Besides the terminal and PTY,
   these belong to a pane: the link hover, the context menu's link, prompt
   jumps, the search, and `Keyboard`'s set of keys whose press the program
   got (kitty releases). The policy in `Keyboard::kitty` (which keys type
   through text, Option as Alt) could move into `patter-vt` as a pure
   function, so a multiplexer re-encoding keys per pane uses the same.
9. **Threads per pane.** Each terminal had its reader (PTY to a bounded
   queue), parser and writer threads (`crates/patter-session/src/io.rs`);
   a multiplexer with many
   panes may want one poll loop for all PTYs instead (the queue and parser
   stay the same). *Done in D-128: one I/O thread polls every PTY, one
   thread watches every child's exit, a pane keeps its parser thread.* The reload signal wakes one window (`RELOAD_WAKER`);
   several windows or panes in one process need a list. Reload decisions
   (fonts changed, size, terminal options) could be one pure function in
   `config.rs` that both use.
   *Measured with P7 (D-92): four threads a pane (205 with 50 panes), no
   CPU while idle, about 0.4 MB a pane; the poll loop is not needed.
   Since D-127 a pane's rows hold only what was written: a pane after
   20,000 lines of output takes 4 MB instead of 18. Since D-128 a pane
   costs one thread: 57 with 50 panes, and a third less memory. Since
   D-130 the I/O thread waits on a kqueue or epoll and looks only at what
   is ready: fifty idle panes no longer slow a flood in another, and keys
   are written by the thread that sends them.*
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

15. **(check) Key types sit in the platform crate.** `Chord`, and with it
    the configuration, is made of `patter_platform::{KeyCode, Mods}`;
    `patter-platform` links miniquad and AppKit, which a server on a
    headless host cannot. The types move to a crate with no dependencies
    (the plan's `patter-keys`); `FrameWaker` and `Timers` likewise only
    need a closure, not `patter_platform::Waker`. *Done with P0:
    `patter-keys` has no dependencies, and `FrameWaker` and `Timers` are
    in `patter-session`'s `io.rs`.*
16. **(check) The core encodes input but cannot decode it.** A
    multiplexer drawing into another terminal receives keys, mouse
    reports, pastes and replies as bytes: `input::decode`, the inverse of
    the encoders (and testable against them). *Done with P1:
    `crates/patter-vt/src/input/decode.rs`.*
17. **(check) `advance` cannot hand the stream over.** It returns nothing
    and a DCS arrives whole, at most 4 KiB. An in-band protocol (a session
    attached through ssh) needs the embedder to take the bytes from an
    introducer on.
18. **(check) Damage has one consumer.** `Terminal::take_damage` compares
    with its previous call, and `display_offset` is in the terminal: fine
    for one window per terminal, not for several clients drawing one
    pane, which compare `(RowId, seq)` themselves as the frame builder
    does.
19. **(check) The parser thread always sends replies** (`io.rs`). A
    terminal that mirrors another (seam 4) must not: the original
    answered.
20. **(check) `patter-pty` has the child's side only.** Raw mode on the
    user's own tty, its size, SIGWINCH, leaving the terminal (a daemon)
    and the peer of a socket are syscalls a multiplexer needs; they go
    there, where `unsafe` is allowed. *Done with P3 (`RawMode`,
    `stdin_size`, `on_sigwinch`, `new_session`, `peer_uid` in
    `crates/patter-pty/src/lib.rs`).*

21. **(check) Cmd never reaches the program, and the terminal keeps its
    own shortcuts.** `Keyboard` acts on every bound chord, and the core's
    key encoders refuse Super. A program that is itself a terminal
    (pitter) needs both handed over: the plan's pass-through mode (D-85),
    a bit in the core's `Modes` with the policy in the embedder, which
    means the actions must be told apart as the session's (copy, find,
    scrolling, prompt jumps) or the window's (paste, fonts, new window).
    *Done with P6 (D-91): `Modes::key_passthrough` (mode 7288) and
    `shift_escape` (XTSHIFTESCAPE) in the core, `input::encode_passthrough`
    for the bytes, `Action::is_session` and `config::passes_through` in
    patter, `keys::passthrough` in `patter-session`; pitter honours both
    per pane and passes its own chords to a pitter inside.*
22. **(check) The mouse gestures are in `app.rs`**, in pixels: what a
    drag, a release, the wheel and a drag past the edge do. The press
    policy (`mouse.rs`) is already pure; the rest must be a state machine
    fed with cells for pitter to select as patter does.
    *Done with P5 (D-90): `patter_session::gestures`, used by patter (from
    pixels) and pitter (from cells).*

## Which seams the plan uses

- **Built on by pitter:** 3 (the VT renderer), 5 and 15 (bindings and key
  types out of the binary and platform crates), 6 and 7 (with the plan's
  P5), 8 (the key policy, shared; not the per-pane fields), 9 to 14, 16,
  18, 20, 21, 22.
- **Not needed since D-84** (patter does not draw panes): 1 and 2 (pane
  versus window, frames into a region), 4 (snapshots), 17 (handing the
  stream over), 19 (a terminal that mirrors another). They stay true of
  the code and are what local splits or "save scrollback" would start
  from.

## What comes first

All of the plan is built (P0 to P7, 2026-12-02). P0 only moved code
between crates; P5 was the first to touch what `try-me.md` checks by hand
(the mouse), and those items are asked for again there.
