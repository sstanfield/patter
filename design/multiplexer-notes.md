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

## Not to do now

No code for any of this until patter is Steve's daily driver on both
platforms; then plan it properly (PLAN-style), starting from 1 and 2.
