# pitter: plan for a multiplexer built on patter's crates

*Written 2026-12-02 and rewritten the same day after Steve chose the shape:
**a generic server only** (what tmux is), with patter's interface built into
pitter itself, and one private mode by which a terminal hands its shortcuts
to the program inside it (D-84, D-85 in `design/decisions.md`). The first
draft's native client, where patter mirrored the server's terminals, is
dropped; section 1 says why. P0 to P7 are implemented (2026-12-02; what
changed on the way: D-87 to D-92; the measurements are "P7
measurements" in the decisions), and then came D-93 (colors, themes,
Steve's tmux settings), D-94 (copy mode with vi's keys), D-128 (one thread
a pane) and D-129 (the menu, Help and About, drawn in cells). Where the
build departed from this text, a note in parentheses says so. Section 3 is the
check of the current code; section 14 lists the decisions, all made (D-86). "pitter" is the working name; milestones are P0 to
P7 so they are not confused with patter's M0 to M9.*

---

## 0. Goals and non-goals

**Goals**

1. Sessions that outlive their terminal: programs keep running in a server;
   detach, attach again later or from elsewhere (screen, tmux).
2. Several panes in a window (splits) and several windows in a session.
3. **Works in any terminal**, and through ssh, with nothing but escape
   sequences: `pitter attach` draws the session as tmux does.
4. **patter's interface in every terminal.** Selecting with the mouse,
   copy, paste, search, scrollback, prompt jumps and links behave in a
   pitter pane as they do in a patter window, because pitter runs the same
   code (`patter-vt`'s selection, search and links; the key and mouse
   policies moved out of patter's binary crate).
5. **Seamless in patter.** With patter as the terminal the same chords do
   the same things (Cmd+C, Cmd+F, Shift+PageUp, ...), with no leader key:
   patter passes its per-session shortcuts to pitter (section 9). Any other
   terminal can implement that mode and get the same.
6. **Nests.** A pitter in a pane of a pitter (a local one, then ssh and a
   remote one) works with the same keys and the same mouse (section 9.3).
7. Patter's rules stay: no new runtime dependencies, `unsafe` only where it
   is today, every user-visible behaviour with a snapshot test, and no
   measurable cost to patter (the M8 numbers hold).

**Non-goals (v1)**

- A native client (patter drawing a session's panes itself), and splits or
  tabs in patter without pitter. `PLAN.md`'s non-goal "tabs, splits" stands:
  patter stays one window, one terminal.
- Sessions surviving a reboot or a server crash (programs die with the
  server; a panic in one pane's core ends that pane only, as in patter).
- Network transport of our own. Remote means ssh.
- Sharing a session between users. One user, checked by the socket.
- Windows (as patter).
- A scripting language, plugins, floating panes, layout presets.
- Keyboard-driven copy mode (S-7: later; patter has none either). (Built
  for pitter since: D-94, leader `[`. patter still has none.)

---

## 1. The shape

```
   any terminal (patter, xterm, kitty, ssh from anywhere)
 ┌───────────────────────────┐
 │ pitter attach  (tty pump) │   one per attached terminal
 └────────────┬──────────────┘
              │ the terminal's bytes, both ways; its size
              ▼
 ┌────────────────────────────────────────────────────────────┐
 │ pitter server (one per user, a daemon, no window, no fonts)│
 │  sessions → windows → layout (cells) → panes               │
 │  pane = patter_vt::Terminal + patter_pty::Pty + I/O threads│
 │  per client: input decoder, bindings, VT renderer          │
 └────────────────────────────────────────────────────────────┘
```

- **The client is a pump**, as tmux's is: it puts its tty in raw mode and
  passes bytes and size changes. The server decodes its input and draws
  the layout for it. All the thinking is in the server, so the client is
  about 200 lines and cannot get out of step with it.
- **The server is a terminal emulator many times over**: each pane is a
  `patter_vt::Terminal`, and everything a user does to a pane (select,
  search, scroll) is done there, on that terminal, by the code patter uses.
- **The interface to the outer terminal is the escape-sequence language**
  and nothing else. There is no second protocol between pitter and patter.

**Why no native client** (the first draft had one: patter kept a mirror of
each pane's terminal, fed the program's bytes, and drew panes itself):

- Selection, copy and search had to be built in pitter anyway, for every
  other terminal. The native client was a second way to the same features,
  in patter only.
- It needed patter's application cut in two (window and pane), a
  multi-pane frame builder, a serialization of all terminal state kept
  canonical for ever, an in-band protocol for ssh with its own security
  question, and server and client running the identical core.
- It was not faster: every byte parsed twice, two scrollbacks. Drawing
  through escape sequences parses once and sends only changed rows.

What is given up: in patter, pitter's search prompt and messages are drawn
in cells, not patter's popups; and patter has no splits without pitter.

---

## 2. What you get where

| | Any terminal | patter (or a terminal with the kitty protocol and the mode of section 9) |
|---|---|---|
| Sessions, splits, windows, status row | yes | yes |
| Drawing | what the outer terminal can show; widths may disagree (section 7) | exact: same core, same Unicode tables |
| Select with the mouse | pitter's selection in a pane: patter's gestures and word rules | the same (half-cell edges through pixel mouse reports were planned and are not done: pitter asks for cell reports only, D-90) |
| Copy | on a chord the terminal reports, or the leader; OSC 52 to the terminal (it must allow it) | Cmd+C / Ctrl+Shift+C, passed to pitter; OSC 52 (patter's default allows it) |
| Paste | the terminal's bracketed paste, checked again for the pane (D-79) | Cmd+V in patter, the same path |
| Scrollback, search, prompt jumps | the pane's; by wheel, leader and reported chords | the pane's; patter's own chords |
| Links | OSC 8 passed out, also for addresses pitter detects; the terminal opens them | patter's hover line and policy (D-78, D-81), per pane |
| Mux commands (split, next pane, ...) | the leader; direct chords with the kitty protocol | direct chords; the leader works too |
| Input methods | at the focused pane's cursor | the same |
| Over ssh | yes | yes, the same |

---

## 3. The check: is the current code abstracted correctly?

Short answer: **for this shape, yes, except that some of what pitter must
share sits in patter's binary crate, and the core cannot yet read what it
writes.** Read for this: `app.rs`, `app/ui.rs`, `io.rs`, `keys.rs`,
`mouse.rs`, `config.rs`, `main.rs`, `patter-render`'s `lib.rs` and
`builder.rs`, the public surface of `patter-vt`, `patter-pty` and
`patter-platform`.

This section is the code as it was before P0. The files it names have
since moved: `io.rs`, `keys.rs`, `mouse.rs` and `terminfo.rs` to
`patter-session`, `Chord` and the key types to `patter-keys`; line
numbers are those of that day.

### 3.1 What fits as it is

- **`patter-vt`**: no I/O, no globals, `Terminal: Send`, everything through
  `advance(bytes, &mut dyn Host)` and read-only views. A pane is a
  `Terminal`. `Host` already reports what a multiplexer must pass on
  (title, cwd, bell, clipboard, palette, cursor style, mouse mode).
- **Input encoding** (`input.rs`) takes the pane's `Modes`: re-encoding a
  key or a mouse event for the focused pane is a function call.
- **Selection, search, links** live in the core and take a `&Terminal`;
  selections anchor by `RowId`. pitter's copy and search reuse them whole.
- **Rows are cheap to diff**: `(RowId, seq)` tells a renderer what
  changed, which is what drawing with escape sequences needs.
- **User commands act on the terminal** (`clear_scrollback`, `reset`,
  `resize`, `set_options`), never through the parser (trap 14).
- **`patter-pty`**: one child per `Pty`, any number of them; the session
  ends at the child's exit (D-80), which is what reaping panes needs.
- **The I/O threads** (`io.rs`): `spawn_reader` takes any `Read` and
  `Writer::spawn` any `Write` (`io.rs:254`, `io.rs:199`), with the bounded
  queue, the reply limit and the panic containment a server wants too.
  (Since D-128 one call, `io::start(&pty, shared, wake)`, with one I/O
  thread for every terminal of the process.)
- **`TermOptions::version`** (D-82): the embedder says who it is.
- **patter as the outer terminal** already has what pitter will ask for:
  mouse modes 1000 to 1003 with 1006 and 1016, focus reports, bracketed
  paste, synchronized output (2026), the kitty keyboard protocol, OSC 8,
  OSC 52 stores by default, DECRQM.

### 3.2 What must change

**A. Keys, bindings and policy cannot be used without a window system.**
`Chord` (`config.rs:372`) is made of `patter_platform::{KeyCode, Mods}`,
and `patter-platform` links miniquad and AppKit: a server on a headless
host cannot depend on it. `Keyboard` (`keys.rs`), the press policy and
click counter (`mouse.rs`), the terminfo entry (`terminfo.rs`), the
configuration parser and the I/O threads are pure or nearly so, and all in
the binary crate. `FrameWaker` and `Timers` take `patter_platform::Waker`,
which is only an `Arc<dyn Fn>`. These move to library crates (P0); nothing
is restructured.

**B. The core encodes input but cannot decode it.** pitter receives keys,
mouse reports, pastes, focus events and replies as bytes and must turn
them back into events: `input::decode`, the inverse of the encoders.

**C. The mouse gestures are in `app.rs`.** The press policy is a pure
function, but what a drag, a release, the wheel and a click at the edge do
(extend the selection, scroll while dragging, the wheel's remainder) is
written into `Term`'s event handling, in pixels. pitter needs the same
state machine fed with cells: it is extracted when pitter needs it (P5),
not before.

**D. `patter-pty` has the child's side of a terminal, not the user's.** The
client needs raw mode on its own tty, its size and SIGWINCH; the server
needs to detach from its terminal and to check who connected. All are
syscalls, so they belong in the one crate where `unsafe` is allowed. The
child's environment says `TERM_PROGRAM=patter` unless overridden, and
`TMUX` and `STY` are already stripped; pitter's own variable joins them.

**E. Smaller ones.**

- `Terminal::take_damage` (`term.rs:430`) compares with its previous call:
  one consumer per terminal. Several clients drawing one pane compare
  `(RowId, seq)` themselves, as the frame builder already does.
- `display_offset` is in the `Terminal`: clients share a pane's scroll
  position, which is what one expects of a shared pane.
- Seams 6 (one logical-line builder) and 7 (search keyed by rows) of the
  notes are done with P5, their second user; patter gets them too.
- The core has no bit for the mode of section 9, and patter no notion of
  which of its actions belong to the session and which to the window.

### 3.3 What the check found that this shape does not need

For the record, since the first draft planned them: `Term` being window
and session in one (59 fields, `app.rs:117`), the frame builder taking one
terminal with backgrounds addressed in cells, a serialization of the whole
`Terminal`, and `advance` handing the byte stream over. They stay as they
are. `design/multiplexer-notes.md` keeps them as seams, should patter ever
want panes of its own.

---

## 4. Workspace after the work

| Path | What | New? |
|---|---|---|
| `crates/patter-keys` | `KeyCode`, `Mods`, `MouseButton`, `Chord` (parse, label), `shifted`, binding tables generic over the action, sequences of chords (a leader). No dependencies. `patter-platform` re-exports the types | new (P0) |
| `crates/patter-session` | What a terminal session needs besides a window, shared by patter and pitter: the I/O threads and host state (`io.rs`), `Keyboard`, the press policy and click counter, the configuration file parser (not patter's settings), the terminfo entry; from P5 the mouse gestures. Depends on `patter-vt`, `patter-pty`, `patter-keys` | new (P0), moved out of `crates/patter` |
| `crates/patter-vt` | plus `input::decode`, the pass-through mode's bit, the shared logical-line builder | extended (P1, P5, P6) |
| `crates/patter-pty` | plus the raw mode guard, the terminal's size, SIGWINCH, a session of its own for the server, peer credentials (all in `lib.rs`; no `tty` or `daemon` modules as first written) | extended (P3) |
| `crates/patter-render-vt` | The VT renderer: cells to escape sequences for an outer terminal, by its capabilities, as a diff. Depends on `patter-vt` only. `#![forbid(unsafe_code)]` | new (P2) |
| `crates/patter-mux` | The model (sessions, windows, layout, commands) as a pure state machine, the pane, the gestures' and prompts' drawing, the protocol codec, the server. `#![forbid(unsafe_code)]` | new (P3) |
| `crates/pitter` | The binary: server, client, commands (`new`, `attach`, `ls`, `kill`, `split-right`, ...). No GUI or font crates | new (P3) |
| `crates/patter` | uses the two shared crates; the pass-through mode and Shift for the program (P6) | changed (P0, P6) |

`pitter` is its own binary because a remote host must not need AppKit, X11
or fonts to run it. patter does not link `patter-mux`.

---

## 5. The model

- **Session** (named) → **windows** (numbered from 1; the session has a
  current one, shown by every client, as in tmux: D-89) → a **layout** tree whose leaves are **panes**. A pane is a
  `Terminal`, a `Pty`, their threads, and what the user has going on it
  (selection, search, scroll position). Ids are never reused within a
  server.
- **The layout is in cells.** A split divides a rectangle of cells in two
  with a divider one cell wide or high between them; a status row takes one
  row at the bottom (or top, or none). Each split keeps where its divider
  is as a fraction of its rectangle, so the proportions hold when the
  window's size changes (D-89; first written as cell counts). A zoomed pane fills the
  window; the tree is kept.
- **The window's size** is that of the client last active in it (tmux's
  `latest`); a smaller client sees the top-left part, a larger one dots
  where the window ends (`compose::draw_outside`).
- **Commands** are one enum (`split_right`, `split_down`, `close_pane`,
  `focus_left`..., `next_pane`, `new_window`, `select_window n`, `zoom`,
  `resize_left` / `right` / `up` / `down`, `rename_window`,
  `rename_session`, `detach`, `kill_session`, and the pane
  actions patter has: `copy`, `find`, `select_all`, the scroll actions,
  the prompt jumps, `clear_scrollback`, `reset`) with one text form, used
  by key bindings and the command line (`pitter split-right`). The model
  is a state machine: `handle(event) -> effects`, with no sockets or PTYs
  in it, so it is unit tested alone (layout arithmetic by property: the
  rectangles tile the area, nothing is smaller than 2×1, a resize and its
  inverse restore).
- **A pane's environment**: `TERM=patter` when the entry is installed on
  that host (`pitter --install-terminfo`), else `xterm-256color`: the
  emulator the program talks to is `patter-vt` whatever the outer terminal
  is. `PITTER` (socket, the server's process id, session, pane) as tmux
  has `TMUX`.
- **Threads**: per pane what patter has (reader, parser, writer; a macOS
  PTY needs the two-thread reader); one thread owns the model and takes
  every event from one queue; per client a reader and a writer with a
  bounded queue. A poll loop instead of threads per pane (seam 9) only if
  P7's measurements ask for it. (They did not: D-92. Steve asked for fewer
  threads later: since D-128 a pane has its parser thread only, its
  reading, writing and exit watching shared with every other pane.)
- **Lifetime**: the server starts with the first session and exits with the
  last; a session ends when its last pane's child has exited.

---

## 6. The protocol

A Unix stream socket, `$XDG_RUNTIME_DIR/pitter/<name>` (else
`/tmp/pitter-<uid>/<name>`); the directory is created 0700 and its owner and
mode are checked before use; the peer's uid is checked on accept. Frames
are `u32` length, `u8` type, payload, little-endian, at most 16 MiB, encoded
and decoded by hand (no serde).

- **Attached client.** `Hello` (protocol version, `TERM`, `COLORTERM`, the
  size, the session wanted), answered by `Welcome` or `Refuse(reason)`.
  Then client to server: `Input(bytes)`, `Resize`, `Detach`. Server to
  client: `Output(bytes)`, `Exit(reason)`. Nothing else.
- **A command** (`pitter split-right`, `pitter ls`): `Hello`,
  `Command(words)` (a `Vec<String>`, the command line's arguments),
  answered by `Reply(status, text)`.

**Versions.** A server may be weeks older than the client that attaches.
Unknown frame types are skipped and fields are only ever appended, so minor
differences work; a major difference is refused with a message that says
what to do. Since the client only pumps bytes, there is little to differ.

**A slow client never slows a program.** A client's output queue is
bounded; past the bound the server draws nothing new for it until its
socket drains, then draws what changed (D-88: frames are diffs from what
was sent, so skipping them is safe).

---

## 7. Drawing into any terminal

**The VT renderer** (`patter-render-vt`) takes, per client, the rows to
show (each screen row is a sequence of pane segments, dividers and the
status row) and writes escape sequences to reach that from what the client
shows now.

- **Diff by cell** (D-87; the first draft diffed pane segments by
  `(RowId, seq, view offset, overlay)`): the server composes what a
  client sees into a `Frame` of cells, and the renderer rewrites the cells
  that differ from the last frame it sent, with the SGR state tracked so
  only differences are sent. Overlays are what pitter draws over a pane's
  cells: the selection, search matches, the prompt of a search.
- **Pacing**: a small change (the echo of a key) is written at once; under
  a flood, at most one frame per refresh interval. Whole frames are wrapped
  in mode 2026 where the terminal has it.
- **Capabilities** (`Caps`): colors (truecolor, 256, 16), underline styles
  and colors, overline, hyperlinks, synchronized output, the kitty keyboard
  protocol, OSC 52, pixel mouse, cursor styles, the pass-through mode. From
  `TERM` and `COLORTERM` first, then from queries at attach (DA, XTVERSION,
  DECRQM, the kitty flag query). What the terminal lacks is degraded
  (nearest color, plain underline), never sent blind. (As built: `Caps`
  holds the color depth, underline styles and colors, overline,
  hyperlinks, synchronized output and whether the terminal's widths are
  patter's; it comes from `TERM` and `COLORTERM`, and the one query at
  attach is XTVERSION, D-93. The keyboard protocol, OSC 52 and the
  pass-through mode are sent without asking: a terminal that lacks them
  ignores them.)
- **Width disagreements**: the outer terminal may measure a cluster or an
  ambiguous character differently from `patter-vt`. After any cell that is
  not plain single-width text the cursor is addressed explicitly, so a
  disagreement costs one misdrawn cell and never shifts a row. Skipped
  when the outer terminal is patter with the same Unicode version.
- **Links**: a cell's OSC 8 link is written as OSC 8; an address pitter
  detects in a pane (with the core's `links`, across wrapped rows) is
  written as OSC 8 too, so the outer terminal's hover and click work per
  pane and it never has to guess across a divider.
- **What is passed through** for the focused pane: title, bell, cursor
  shape and visibility, OSC 52 stores, OSC 7. Focus events, bracketed
  paste, the mouse and (where supported) the kitty protocol and the
  pass-through mode are switched on in the outer terminal for pitter's own
  use and re-encoded per pane.

---

## 8. pitter as a terminal: input and patter's interface

**Input** goes through `patter_vt::input::decode`: bytes to `Key`, `Mouse`,
`Paste`, `Focus` or a reply to one of our queries, incrementally (a
sequence may be split across reads). A lone ESC is told from the start of
a sequence by a short timeout, or not at all where the kitty protocol is
on. The server looks a key up in the bindings (direct chords and the
leader's sequences) and otherwise hands it to the focused pane's
`Keyboard`, which encodes it with that pane's modes: the code patter uses.

**The mouse** belongs to the pane under the pointer:

- A click focuses the pane; a drag on a divider resizes; the wheel does
  what patter's does (to the program if it asked, as arrows on the
  alternate screen, else the pane's scrollback).
- If the pane's program asked for the mouse it gets it, re-encoded for its
  modes, unless Shift is held: Shift takes the mouse back, as in patter
  (section 9.2 says how Shift reaches pitter).
- Otherwise patter's press policy decides: drag selects cells, double
  click words, triple click lines, Alt a block, Shift extends, a drag past
  the pane's edge scrolls. This is the gesture code extracted from
  `app.rs` (3.2 C), fed with cells, and with half cells where the outer
  terminal reports pixels (mode 1016). (The half cells are not done:
  pitter asks for cell reports only, D-90.)

**The pane actions** are patter's, by the same names:

- `copy`: the selection's text (the core's copy, wrapped rows joined) as
  an OSC 52 store to the client that asked. Also on release if
  `copy_on_select` is set.
- `paste` is not pitter's: the outer terminal pastes, bracketed, and
  pitter passes the text through `encode_paste` for the focused pane.
- `find`: a prompt in the status row; matches are overlays; next and
  previous as in patter's bar; the same matching (`patter-vt`'s `search`).
- The scroll actions, `select_all`, `previous_prompt`, `next_prompt`,
  `clear_scrollback`, `reset`: on the focused pane's terminal.

There is no context menu in v1 (the right button goes to the program if it
asked, else does nothing); the commands above are all reachable by key.

---

## 9. Seamless in patter: the pass-through mode

### 9.1 The mode (D-85)

A DEC private mode, set by the program in the terminal: *"send me the
chords you would use on this session yourself."* No terminal has a
standard for this. kitty and WezTerm have the program set a variable that
the user's configuration tests (`map --when-focus-on var:...`); Ghostty
has binding prefixes (`unconsumed:`, `performable:`). A mode needs no
configuration by the user and can be asked for.

- **The bit is in the core** (`patter-vt`, in `Modes`), with DECRQM
  answering from state; **the policy is the embedder's**. So patter honours
  it for its window and pitter for each of its panes, with the same code.
- **While it is set**, a chord bound to a *session action* is not acted on
  by the terminal: it is sent to the program in the kitty protocol's
  `CSI u` form with all its modifiers, whatever keyboard flags are in
  force (`ctrl+shift+c` in the old encoding would be an interrupt).
- **Cmd reaches the program only while it is set.** Today patter never
  sends Cmd (Super) to the child, bound or not, and the core's encoders
  refuse it (`input.rs`). With the mode set, a Cmd chord that is not a
  window action is sent like any other, so `cmd+d` can split. Without it
  nothing changes: an editor using the kitty protocol sees no Cmd.
- **Session actions** in patter: `copy`, `find`, `select_all`, the six
  scroll actions, `previous_prompt`, `next_prompt`. **Window actions**,
  never passed: `paste` and `paste_primary` (the terminal reads the
  clipboard and sends a bracketed paste; a program never gets a way to
  read it through this), `new_window`, the font sizes, `reload_config`,
  `help`, `about`, and what the system's menu takes on macOS (Cmd+Q,
  Cmd+H, Cmd+Opt+H, Cmd+M).
- **Copy is passed only if the terminal has nothing to copy**: with a
  selection of its own, it copies it.
- **It ends** with a reset (RIS, the menu's Reset) and with the child's
  exit; a client that is killed leaves it set, like mouse reporting.
- **A setting** (`key_passthrough = false`; the default is `true`) turns
  it off; DECRQM then says
  permanently reset and pitter falls back to the leader.
- **The number** is fixed when it is implemented, checked against the
  modes other terminals use (there is no registry) and at most 65535 (the
  parser's parameters are `u16`).

Chords patter does not bind and that carry no Cmd (the `ctrl+shift` mux
chords of section 10) need no mode: with the kitty protocol on they reach
the program already.

### 9.2 Shift and the mouse

In patter Shift takes the mouse back from a program. Under pitter that
would give patter's own selection, across panes and dividers. pitter asks
for Shift itself with xterm's XTSHIFTESCAPE (`CSI > 1 s`), which patter
gains: Shift+drag then reaches pitter, which applies the same rule one
level down (Shift takes the mouse back from the pane's program). Reset
ends it (S-6).

### 9.3 Nested pitters

Local pitter L in patter, then ssh in one of its panes and a remote pitter
R. R sees L's pane as its terminal: a `patter-vt` terminal that has the
kitty protocol, the mouse, and the mode. R sets the mode on it as it would
on patter.

- **Session actions go to the innermost, by themselves.** Cmd+F: patter
  passes it to L; L's focused pane has the mode set, so L passes it to R;
  R searches its focused pane. Copy, scrolling and the prompt jumps
  likewise, at any depth.
- **The mouse is hierarchical by nature.** L gives a pointer event to the
  pane under it; if that is R's, R gets it and does the same.
- **Copy, paste, links travel the chain**: R's OSC 52 store reaches L's
  pane, L passes it to its client, patter stores it (each level's `osc52`
  setting applies). A paste goes down through each level's `encode_paste`.
  R's OSC 8 links come out of patter, which opens them locally under D-78.
- **Mux chords cannot go to both.** Split, next pane, select window mean
  something at each level, and one chord can mean one of them. The rule
  (S-5): while the focused pane's program has the mode set, L passes its
  own mux chords inward as well, so the keys act on what the user is
  working in; one chord, `toggle_inner`, which L always keeps, switches
  that pane between "keys to the inner" and "keys to L", and L's status
  row shows which. A click on another of L's panes leaves the nested one
  in any case. In terminals without direct chords the leader does the
  same as in tmux: typed twice, it goes inward.
- **Different versions on the two hosts work**: the interface between them
  is escape sequences.

Later, if wanted: an inner pitter that cannot act on a chord (focus right
at its right edge) hands it back, so focus moves out of the nest. It needs
a sequence from the program to its terminal, accepted only for the chord
just passed; not in v1.

---

## 10. Keys and configuration

- **One binding syntax, one set of action names** (`patter-keys`).
  `pitter.conf` has the format of `patter.conf` (same parser): the leader,
  the status row, the shell, scrollback, `osc52`, `copy_on_select`,
  `[keybindings]` (and since: `mouse`, `word_separators`, `escape_time`,
  `term`, `terminal_colors`, `renumber_windows`, `include`, `[colors]`;
  D-89, D-93). The actions both programs know have one name and the
  same default chords, so a chord patter passes means in pitter what it
  means in patter. Someone who rebinds one rebinds it in both files (S-8).
- **The leader** is for terminals that cannot report a chord
  (`ctrl+shift+d` is `ctrl+d` without the kitty protocol; Cmd never
  arrives). Bindings may be sequences (`"ctrl+a d" = "detach"`); the
  default leader is S-2. Every command has a leader binding; the leader
  stays on in patter too.
- **Default direct chords** (S-3): on every platform `ctrl+shift+d` split
  right, `ctrl+shift+e` split down, `ctrl+shift+w` close pane,
  `ctrl+shift+t` new window, `ctrl+shift+]` and `[` next and previous
  pane, `ctrl+shift+enter` zoom, `ctrl+shift+o` toggle inner; and, on
  every system (a pitter on Linux is reached from patter on a Mac over
  ssh: D-91), `cmd+d`, `cmd+shift+d`, `cmd+w`, `cmd+t`, `cmd+]`, `cmd+[`,
  `cmd+shift+enter`, `cmd+1`..`9`, and patter's own `cmd+c`, `cmd+a`,
  `cmd+f`, `cmd+up` / `down`, `cmd+shift+up` / `down` (these need the
  mode of section 9: Cmd reaches a program only through it). None is bound in patter today, and
  patter must keep it so (a test holds the two default tables against
  each other).
- **Reload**: SIGUSR1 and a `reload_config` command, as patter.

---

## 11. Security

Following the third review's rules (D-78 to D-80):

1. **The socket is the user's only**: directory 0700, owner and mode
   verified, peer uid checked, no TCP.
2. **A pane's program cannot command the multiplexer.** There are no escape
   sequences that split, send keys or read other panes. Commands come from
   the client's keys or over the socket. The pass-through mode only makes
   pitter *send* a pane more keys.
3. **Replies are built from state** (trap 14, seam 10): the server answers a
   pane's queries from its terminal; a reply decoded from the outer
   terminal is only ever used as the answer to a query pitter itself sent.
4. **What reaches a shell is checked where it enters**: every paste goes
   through `encode_paste` with the target pane's modes, also when the outer
   terminal already bracketed it. Text inside a bracketed paste is never
   read as keys, and pitter always asks the outer terminal to bracket.
5. **What reaches the system is the outer terminal's business**: pitter
   opens nothing; it passes links on as OSC 8 and patter applies D-78.
6. **The pass-through mode can be set by anything that reaches the
   screen** (a file shown with `cat`), so it must be harmless then: it
   diverts keys and nothing else, never the paste, never the chords that
   close, reset or open a window; the worst case is shortcuts that do
   nothing until a reset, as with mouse reporting left on.
7. **Clipboard reads** by a pane's program follow pitter's `osc52` setting
   (default: stores only, as patter) and then the outer terminal's.
8. **Bounds everywhere a peer can make us allocate**: frame size, the
   queue per client, the number of panes.

---

## 12. Testing

The house rules apply: a failing test before each fix, expected screens
written by hand.

- **Model**: unit and property tests on the state machine alone.
- **Decoder**: `decode(encode(event, modes)) == event` for every key,
  modifier, mouse event and mode combination the encoders have; bytes fed
  whole, split and one at a time agree.
- **VT renderer**: `patter-vt` is the reference outer terminal. Render any
  layout into a fresh `Terminal` of the client's size and compare cell for
  cell with the expected composition; a sequence of diffs must equal one
  full draw; the corpus replayed inside a pane. Per capability set.
- **Gestures**: the selection and search tests of `patter-vt`, driven
  through a client's input bytes, give the text patter gives.
- **The mode**: patter's key tests with it set and unset; a chord through
  two nested servers reaches the innermost pane's action.
- **End to end, headless**: the shim runs `pitter` with a private socket
  directory and real children (vim, less): detach, attach at another size,
  kill the client, exit the shell with a job left behind; a pitter inside
  a pitter.
- **Performance**: the M8 measurements again after P0 (no change allowed);
  throughput through a pane; key-to-screen delay added by the server;
  bytes per frame from the VT renderer.
- **By hand**: a `try-me.md` section per milestone from P3.

---

## 13. Milestones

Each ends with the commands in `CLAUDE.md` passing and its acceptance met
before the next starts. Line counts are rough, tests not included.

### P0: the shared pieces leave the binary crate (~200 new, ~1,500 moved)

`patter-keys`; `patter-platform` and `config.rs` use it. `patter-session`:
the I/O threads, `Keyboard`, the press policy, the configuration parser and
terminfo move. Code moves between crates and nothing else: `Term` stays
whole. **Acceptance:** every golden image, snapshot and unit test
unchanged; the M8 numbers within noise.

### P1: the core reads what it writes (~500)

`input::decode`. **Acceptance:** the properties of section 12; the fuzzers
run on it; the `no_std` build and the core's throughput unchanged.

### P2: the VT renderer (~900)

`patter-render-vt`: capabilities, the segment diff, overlays, cursor,
pacing hooks. **Acceptance:** the oracle tests for at least three
capability sets (patter, a 256-color xterm, a 16-color terminal); the
corpus through it.

### P3: one pane that outlives its terminal (~1,500)

`patter-pty`'s tty and daemon helpers; `patter-mux` with one window and one
pane; the protocol; `pitter new`, `attach`, `ls`, `kill`, detach. Title,
bell, cursor, focus, paste, OSC 52 and the kitty protocol pass through.
**Acceptance:** vim under pitter under the shim: detach, attach at another
size, same screen as vim alone at that size; the client killed with
SIGKILL leaves the session; `sleep 300 & exit` ends it (D-80); no
descriptor leaks into children; vttest's cursor and screen tests through
pitter recorded.

### P4: layout and commands (~1,500)

Splits, windows, the status row, zoom, every command from the command line
and from bindings (leader and direct), the mouse (focus, dividers, wheel),
several clients, `pitter.conf` and reload. **Acceptance:** scripted
scenarios under the shim with hand-written screens; two clients of
different sizes; usable daily as a plain multiplexer in any terminal.

### P5: patter's interface in a pane (~1,400)

The gestures out of `app.rs` into `patter-session` (patter uses them
unchanged in behaviour); selection, copy by OSC 52, the search prompt,
select all, prompt jumps, clear and reset; detected addresses as OSC 8;
seams 6 and 7 (one logical-line builder, search keyed by rows).
**Acceptance:** the gesture tests of section 12; patter's goldens and
tests unchanged, and the mouse items of `try-me.md` M5 again by hand.

### P6: seamless in patter, and nesting (~500)

The mode's bit in the core and Cmd in its key encoder; session and window
actions told apart in patter, the pass-through and the setting (the
manual's "Cmd never reaches the program" gains its exception);
XTSHIFTESCAPE; pitter sets both
on its terminal and honours both for its panes; `toggle_inner`.
**Acceptance:** the mode's tests; by hand in patter: every chord of
`try-me.md` that acts on the session does the same in a pane of a split,
and in a pane of a pitter inside a pitter over ssh.

### P7: polish (~500)

`pitter.1`, a manual chapter, the escape-sequence table (the mode,
XTSHIFTESCAPE), packaging (pitter inside `Patter.app` and next to the
desktop entry), measurements and whatever they ask for (the poll loop of
seam 9). (They asked for one fix, keys waiting out the frame interval,
and no poll loop: D-92.)

### Later (not scheduled)

Restarting the server without losing programs; keyboard copy mode (built
for pitter: D-94); a context menu drawn in cells (built: D-129, with a
Help and About; `overlay.rs`, `help.rs`); a chord handed back by an inner pitter
(9.3); saving and restoring sessions; sending input to several panes;
scroll-region optimisation in the VT renderer.

---

## 14. Decisions

**Made by Steve (2026-12-02), in `design/decisions.md`:** D-84, pitter is
a generic server with one kind of client and patter's interface built in;
no native client. D-85, the pass-through is a DEC private mode in-band,
not a side channel.

**Also made (2026-12-02, D-86):** Steve accepted every recommendation
below. Nothing is open.

| | Question | Decided |
|---|---|---|
| S-1 | Names | `pitter` for the binary; crates `patter-keys`, `patter-session`, `patter-render-vt`, `patter-mux`; in this repository, one workspace, one version line per binary |
| S-2 | The leader key | `ctrl+a`, rebindable |
| S-3 | The default direct chords | Those of section 10 |
| S-4 | Several clients on one window: whose size? | The last active client's |
| S-5 | Nested pitters: who gets the mux chords while the focus is in the inner one? | The inner one, with `toggle_inner` to give them to the outer (9.3); a setting for the other way round (the setting is not built: D-91) |
| S-6 | Shift+drag under pitter | pitter's selection in the pane, through XTSHIFTESCAPE, which patter gains: Shift means what it means in patter alone |
| S-7 | Keyboard copy mode (select without the mouse) | Later, and then for patter too, from the same code. (Built for pitter: D-94, `patter-mux`'s `copy.rs`; patter still has none) |
| S-8 | Bindings of the shared actions | Each program's own file, with the same defaults |
| S-9 | What programs in a pane are told | `TERM=patter`, `TERM_PROGRAM=pitter`, XTVERSION `pitter(version)` (built as `pitter <version>`, patter's form: D-88) |
| S-10 | Order of P5 and P6 | As written: gestures (P5), then the mode and nesting (P6) |

---

## 15. Risks

- **Two moves touch code still being checked by hand** (`try-me.md` M4 to
  M9 are open): P0 moves files between crates, and P5 extracts the mouse
  gestures from `app.rs`. Both change no behaviour and are covered by
  tests; P5 is the one to re-check by hand (the M5 mouse items).
- **Outer terminals differ.** Widths, missing capabilities, the lone ESC,
  OSC 52 refused or cut short. The oracle tests cover what `patter-vt`
  does as the outer terminal; real ones (Terminal.app, xterm, kitty, the
  Linux console) need a checklist.
- **Two layers, each with a selection and a scrollback.** The outer
  terminal's own are still there (its search sees one screen). In patter
  the mode and Shift hand the gestures to pitter; elsewhere the user must
  know which layer a gesture reaches, as with tmux.
- **The mode is ours alone** until another terminal takes it up; the
  leader and the kitty protocol are what works everywhere else.
- **The Linux half is still read-only from here** (no Linux machine in
  these sessions): daemonizing, peer credentials and SIGWINCH are exactly
  the kind of code that differs. Each gets a test Steve can run there.
  (Since then there is a Linux machine with X11 to run the tests on;
  what still wants a person there is in `try-me.md`.)
