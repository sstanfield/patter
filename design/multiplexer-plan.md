# pitter: plan for a multiplexer built on patter's crates

*Draft for Steve, written 2026-12-02. Nothing here is implemented. Section 3
is the check of the current code he asked for; section 13 lists the
decisions that are his, each with a recommendation. Once he has answered,
the accepted ones are copied into `design/decisions.md` (from D-84) and this
becomes the brief, read top to bottom like `PLAN.md`. "pitter" is the
working name from `design/multiplexer-notes.md`; milestones are P0 to P8 so
they are not confused with patter's M0 to M9.*

---

## 0. Goals and non-goals

**Goals**

1. Sessions that outlive their terminal: programs keep running in a server;
   detach, attach again later or from elsewhere (screen, tmux).
2. Several panes in a window (splits) and several windows in a session.
3. **Works in any terminal.** `pitter attach` in xterm, kitty, Terminal.app
   or over ssh draws the session with escape sequences, as tmux does.
4. **Seamless in patter.** Attached from patter, every pane is a native
   patter pane: patter's own selection, clipboard keys, mouse gestures,
   scrollback, search bar, links, prompt jumps, input methods and GPU
   drawing, with nothing to learn that differs from a plain patter window.
5. The same gestures, the same binding syntax and the same action names in
   both, because both run the same code (`patter-vt`'s selection, search and
   input encoding; the mouse and key policies moved out of the app crate).
6. Patter's rules stay: no new runtime dependencies, `unsafe` only where it
   is today, every user-visible behaviour with a snapshot or golden test,
   and no measurable cost to patter without a session (the M8 numbers hold).

**Non-goals (v1)**

- Sessions surviving a reboot or a server crash (programs die with the
  server; a panic in one pane's core ends that pane only, as in patter).
- Network transport of our own. Remote means ssh, either drawing in the
  terminal or the in-band protocol of P6.
- Sharing a session between users. One user, checked by the socket.
- Windows (as patter).
- A scripting language, plugins, floating panes, layout presets.
- Keyboard-driven copy mode (S-9 asks; patter has none either).

---

## 1. The shape

One server per user holds the sessions. Two kinds of client attach to it.

```
   any terminal                          patter
 ┌───────────────┐              ┌──────────────────────────┐
 │ pitter attach │              │ Window                   │
 │ (tty pump)    │              │  pane views ◄ mirrors    │
 └──────┬────────┘              └────────────┬─────────────┘
        │ tty bytes both ways                │ snapshots + the panes' own
        │ (the server draws)                 │ bytes; input; commands
        ▼                                    ▼
 ┌────────────────────────────────────────────────────────────┐
 │ pitter server (one per user, a daemon, no window, no fonts)│
 │  sessions → windows → layout (cells) → panes               │
 │  pane = patter_vt::Terminal + patter_pty::Pty + I/O threads│
 └────────────────────────────────────────────────────────────┘
```

- **The terminal client** is a pump, as tmux's is: it puts its tty in raw
  mode and passes bytes and size changes. The server decodes its input and
  draws the layout for it with the VT renderer (section 7). All the thinking
  is in the server, so the client is about 200 lines and cannot get out of
  step with it.
- **The native client** is patter. For each pane it shows, it keeps a
  **mirror**: its own `Terminal`, started from a snapshot of the server's
  and fed the same bytes the program wrote. A mirror is a real `Terminal`,
  so everything patter does with one (frame builder, selection, search,
  links, damage) works unchanged. This is tmux's control mode with iTerm2,
  done with exact state instead of text.
- **The layout belongs to the server** and is in cells, so both clients
  show the same thing and it is there again after a detach.

Why the mirror and not cell updates sent by the server: patter's whole
pipeline takes a `&Terminal`; a passive grid would need a second
implementation of rows, selection, search and links behind a trait. The
program's own bytes are also the most compact update there is, and they
pass through at the PTY's speed. The cost is that both sides must parse
alike, which section 6.3 guards.

---

## 2. What is seamless where

| | Any terminal | patter, native client |
|---|---|---|
| Sessions, splits, windows, status row | yes | yes (same layout) |
| Drawing | escape sequences, limited to what the outer terminal can show | GPU, patter's fonts, exact |
| Select with the mouse | P7: pitter's selection inside a pane, patter's gestures and word rules (same code). Before P7, and for a pane whose program has the mouse: Shift+drag is the outer terminal's own selection, across panes | patter's own, per pane, Shift takes the mouse back |
| Copy | OSC 52 to the outer terminal (it must allow it) | the system clipboard and PRIMARY directly |
| Copy and paste keys | a chord the outer terminal can report; `ctrl+shift+c` needs the kitty keyboard protocol, else the leader key | patter's own bindings (Cmd+C, Ctrl+Shift+C, ...) |
| Paste | the outer terminal's bracketed paste, checked again for the pane (D-79) | patter's paste, with its questions |
| Scrollback | the pane's, by wheel and scroll keys; the outer terminal's own scrollback has nothing | patter's, per pane |
| Search | P7: a prompt in the status row, same matching | patter's search bar |
| Links | OSC 8 passed out; the outer terminal opens them | patter's (D-78), with the status line (D-81) |
| Input methods, kitty keys, prompt jumps | what the outer terminal gives | as in patter |
| Over ssh | yes | P6 (in-band); until then the left column |

The left column is what tmux gives, with patter's gestures where pitter
draws. The right column is the goal: a pane is not distinguishable from a
patter window.

---

## 3. The check: is the current code abstracted correctly?

Short answer: **the libraries are; the application crate is not yet, and
that is where almost all of the preparatory work is.** Read for this:
`app.rs`, `app/ui.rs`, `io.rs`, `keys.rs`, `mouse.rs`, `config.rs`,
`main.rs`, `patter-render`'s `lib.rs` and `builder.rs`, the public surface
of `patter-vt`, `patter-pty` and `patter-platform`.

### 3.1 What fits as it is

- **`patter-vt`**: no I/O, no globals, `Terminal: Send`, everything through
  `advance(bytes, &mut dyn Host)` and read-only views. A pane is a
  `Terminal`. `Host` already reports what a multiplexer must pass on
  (title, cwd, bell, clipboard, palette, cursor style, mouse mode).
- **Input encoding** (`input.rs`) takes the pane's `Modes`: re-encoding a
  key or a mouse event for the focused pane is a function call.
- **Selection, search, links** live in the core and take a `&Terminal`;
  selections anchor by `RowId`. A server-side copy in P7 reuses them whole.
- **User commands act on the terminal** (`clear_scrollback`, `reset`,
  `resize`, `set_options`), never through the parser (trap 14).
- **`patter-pty`**: one child per `Pty`, any number of them; the session
  ends at the child's exit (D-80), which is what reaping panes needs.
- **The I/O threads** (`io.rs`): `spawn_reader` takes any `Read` and
  `Writer::spawn` any `Write` (`io.rs:254`, `io.rs:199`), with the bounded
  queue, the reply limit and the panic containment a server wants too.
- **Renderers**: the `Renderer` trait and the three backends need no change
  for several panes in one frame (3.2 B says under which condition).
- **`TermOptions::version`** (D-82): the embedder says who it is.

### 3.2 What must change before a multiplexer

**A. The window and the session are one struct.** `Term` (`app.rs:117`) has
59 fields; about half belong to a pane (the shared terminal, writer, PTY,
selection and drag state, click counter, reported buttons, wheel remainder,
hover link and both status lines, search, OSC 52 answers, pending paste,
synchronized-output hold, end-of-output flags, title, the kitty key-down
set) and half to the window (platform, renderer, fonts, frame builder,
popups, configuration, pacing, pointer, modifiers, stats). `event` and
`draw` reach into both. This is seam 1 of the notes; nothing new, but it is
the largest single piece of work (P0).

**B. A frame holds one terminal, and the notes underestimate the change.**
`FrameBuilder::build` (`builder.rs:269`) takes one `&Terminal`. The notes
say the instances "already carry pixel positions": true of glyphs and
decorations, not of backgrounds. `BgInstance` (`patter-render/src/lib.rs:68`)
is addressed in cells, relative to the frame's one `padding`, with
`EXTEND_RIGHT`/`EXTEND_DOWN` meaning "to the viewport's edge", and the frame
has one `clear` color. So:

- If panes sit on the window's one cell grid (a pane is a rectangle of
  cells, dividers are a cell wide), the instance types and all three
  renderers stay as they are: a pane's instances are offset by its cell
  origin, and only panes on the right and bottom edge keep the extend
  flags. This is what section 5 chooses, and it is also what makes the two
  clients show the same layout.
- A pane whose default background differs from the frame's (OSC 11 in one
  pane) must paint its own background runs.
- The row cache is keyed by `RowId`, and ids are per terminal (each starts
  at 0, `term.rs:270`): caches must be per pane. The builder splits into a
  per-pane cache (rows, the `Key`) and the frame's output buffers and atlas
  bookkeeping.
- The atlas-overflow retry (step 5 in the guide) must rebuild every pane of
  the frame, so the loop over panes is inside `build`.

**C. Keys, bindings and policy cannot be used without a window system.**
`Chord` (`config.rs:372`) is made of `patter_platform::{KeyCode, Mods}`,
and `patter-platform` links miniquad and AppKit: a server on a headless
host cannot depend on it. `Keyboard` (`keys.rs`), the press policy and
click counter (`mouse.rs`), what a link opens (`links.rs`), the terminfo
entry (`terminfo.rs`), the configuration parser and the I/O threads are all
pure or nearly so, and all in the binary crate. `FrameWaker` and `Timers`
take `patter_platform::Waker`, which is only an `Arc<dyn Fn>`. Seams 5, 8
and 12 of the notes; the dependency on the platform crate is new.

**D. The core lacks three things.**

1. **State out and in** (seam 4): only `debug::snapshot` (text) exists. A
   mirror needs all of `Terminal` serialized, the parser and the grapheme
   segmenter included, since a snapshot can fall in the middle of an escape
   sequence or a cluster.
2. **Input decoding.** `input.rs` only encodes. A server drawing into a
   terminal receives keys, mouse reports, pastes, focus events and replies
   as bytes and must turn them back into events. New; not in the notes.
3. **Handing the stream over.** For the in-band protocol (P6) the embedder
   must take over the byte stream at an introducer. `advance` returns
   nothing and delivers a DCS only whole and at most 4 KiB
   (`parser.rs:31`). New; needed only for P6.

**E. `patter-pty` has the child's side of a terminal, not the user's.** A
terminal client needs raw mode on its own tty, its size and SIGWINCH; the
server needs to detach from its terminal and to check who connected. All
are syscalls, so they belong in the one crate where `unsafe` is allowed.
`on_sigusr1` is the only signal hook. The child's environment says
`TERM_PROGRAM=patter` unless overridden, and `TMUX` and `STY` are already
stripped; pitter's own variable joins them.

**F. Smaller ones.**

- `Terminal::take_damage` (`term.rs:430`) compares with its previous call:
  one consumer per terminal. Several clients drawing one pane must compare
  `(RowId, seq)` themselves, as the frame builder already does.
- `display_offset` is in the `Terminal`: terminal clients share a pane's
  scroll position (a mirror has its own).
- The parser thread always sends replies (`io.rs:277`); a mirror must not
  (the server's terminal answered).
- `RELOAD_WAKER` (`app.rs:48`) is one per process: fine for one window with
  many panes.
- Seams 6 (one logical-line builder) and 7 (search keyed by rows) are not
  in the way; they are done with P7, which is their second user.

None of this is a design error: `PLAN.md` put "tabs, splits" outside v1 and
the app was written as one window with one session. The seams that matter
most (the core, the PTY, the renderer trait) were kept.

---

## 4. Workspace after the work

| Path | What | New? |
|---|---|---|
| `crates/patter-keys` | `KeyCode`, `Mods`, `MouseButton`, `Chord` (parse, label), `shifted`, binding tables generic over the action. No dependencies. `patter-platform` re-exports the types | new (P0) |
| `crates/patter-session` | Everything per terminal that is not a window: `Pane` (terminal, feed and writer threads, host state, selection and mouse state, search, links, key-down set), the pure policies (`Keyboard`, mouse press, `links::target`), the configuration file parser, terminfo. Depends on `patter-vt`, `patter-pty`, `patter-keys` | new (P0), moved out of `crates/patter` |
| `crates/patter-vt` | plus `snapshot.rs` (state out and in), `input::decode`, later the hand-over in `advance` | extended (P1, P6) |
| `crates/patter-pty` | plus `tty` (raw mode guard, size, SIGWINCH), `daemon`, peer credentials | extended (P3) |
| `crates/patter-render` | the builder takes several panes | changed (P0) |
| `crates/patter-render-vt` | The VT renderer: cells to escape sequences for an outer terminal, by its capabilities, as a diff. Depends on `patter-vt` only. `#![forbid(unsafe_code)]` | new (P2) |
| `crates/patter-mux` | The model (sessions, windows, layout, commands) as a pure state machine, the protocol codec, the server, the client connection. `#![forbid(unsafe_code)]` | new (P3) |
| `crates/pitter` | The binary: server, terminal client, commands (`new`, `attach`, `ls`, `kill`, `split`, ...). No GUI or font crates | new (P3) |
| `crates/patter` | `Window` over panes; the native client | changed (P0, P5) |

`pitter` is its own binary because a remote host must not need AppKit, X11
or fonts to run it. patter links `patter-mux` for the client side.

---

## 5. The model

- **Session** (named) → **windows** (numbered; one is current) → a **layout**
  tree whose leaves are **panes**. A pane is a `patter-session` `Pane` on a
  PTY. Ids are never reused within a server.
- **The layout is in cells.** A split divides a rectangle of cells in two
  with a divider one cell wide or high between them; a status row takes one
  row at the bottom (or top, or none). Sizes are kept as cell counts and
  re-proportioned when the window's size changes. A zoomed pane fills the
  window; the tree is kept.
- **The status row and dividers are content, not chrome.** The server
  writes the status row into a one-row `Terminal` of its own (a pane with
  no program), so both clients show it through the path they already have.
  Dividers are box-drawing cells; patter draws those procedurally already.
- **The window's size** is that of the client last active in it (tmux's
  `latest`); a smaller client sees the top-left part, a larger one a
  dimmed remainder.
- **Commands** are one enum (`split_right`, `split_down`, `close_pane`,
  `focus_left`..., `next_pane`, `new_window`, `select_window n`,
  `zoom`, `resize_divider`, `rename`, `detach`, `kill_session`, ...) with
  one text form, used by key bindings, the context menu, the command line
  (`pitter split-right`) and both clients. The model is a state machine:
  `handle(event) -> effects`, with no sockets or PTYs in it, so it is unit
  tested alone (layout arithmetic by property: the rectangles tile the
  area, nothing is smaller than 2×1, a resize and its inverse restore).
- **A pane's environment**: `TERM=patter` when the entry is installed on
  that host (`pitter --install-terminfo`), else `xterm-256color`: the
  emulator the program talks to is `patter-vt` whatever the outer terminal
  is. `PITTER` (socket, session, pane) as tmux has `TMUX`; pitter refuses
  to attach inside itself unless told.
- **Threads**: per pane what patter has (reader, parser, writer; a macOS
  PTY needs the two-thread reader); one thread owns the model and takes
  every event from one queue; per client a reader and a writer with a
  bounded queue. A poll loop instead of threads per pane (seam 9) only if
  P8's measurements ask for it.
- **Lifetime**: the server starts with the first session and exits with the
  last; a session ends when its last pane's child has exited.

---

## 6. The protocol

### 6.1 Transport and framing

A Unix stream socket, `$XDG_RUNTIME_DIR/pitter/<name>` (else
`/tmp/pitter-<uid>/<name>`); the directory is created 0700 and its owner and
mode are checked before use; the peer's uid is checked on accept. Frames
are `u32` length, `u8` type, payload, little-endian, at most 16 MiB, encoded
and decoded by hand (no serde). The first frames are `Hello` (protocol
version, client kind, core version, snapshot versions it reads, and for a
terminal client `TERM`, `COLORTERM` and its size) and `Welcome` or
`Refuse(reason)`.

**Versions.** A server may be weeks older than the client that attaches.
Unknown frame types are skipped and fields are only ever appended, so minor
differences work; a major difference is refused with a message that says
what to do. Restarting a server without losing its programs (re-exec,
state carried by snapshots, PTYs inherited) is listed under "Later".

### 6.2 Terminal client

Client to server: `Input(bytes)`, `Resize`, `Detach`. Server to client:
`Output(bytes)`, `Exit(reason)`. Nothing else.

### 6.3 Native client

Client to server: `Subscribe(pane)`, `Unsubscribe`, `PaneInput(pane,
bytes)` (encoded by the client with its mirror's modes), `Command`,
`WindowSize(cols, rows, cell pixels)`, `ClipboardData` (the answer to an
OSC 52 read). Server to client: `Layout` (the whole tree with rectangles,
focus, titles, flags; small, sent whole on every change), then per
subscribed pane a stream of, in order: `Snapshot`, `Output(bytes)`,
`Resized(cols, rows)`, `Reset`, `ScrollbackCleared`, `Check(hash)`,
`Exited(status)`; and `Clipboard(kind, data)`, `Message(text)`.

**A mirror shows; it does not act.** The mirror's `Host` drops replies and
clipboard requests: the server's terminal answered the program, and OSC 52
stores and reads come as explicit frames to the one client last active.
Title, bell and working directory are taken from the mirror.

**Order is everything.** Resizes, resets and cleared scrollback travel in
the pane's stream, between the bytes they fell between on the server, and
the mirror applies them there; a subscription is itself queued into the
pane's feed, so the snapshot and the first byte after it cannot be out of
step. Trap 14 holds: the mirror is fed the program's bytes only; commands
arrive as events and act on the terminal directly.

**Three guards against a mirror that differs:**

1. *By construction:* same crate, same options (sent with the snapshot),
   same bytes, same order.
2. *By test:* after any stream (the corpus, the fuzzers, with resizes), the
   mirror's snapshot equals the server's byte for byte.
3. *In the field:* the server sends `Check(hash)` of the visible rows,
   cursor and modes after an `Output` frame now and then; a client whose
   hash differs asks for a new snapshot and logs it. This also covers a
   client and a server built from different versions of the core.

**A slow client never slows a program.** Each subscription has a bounded
queue (4 MiB); past it the server drops that subscriber's queued output for
the pane and, when its socket drains, sends a fresh snapshot.

### 6.4 The snapshot

`patter_vt::snapshot`: a versioned, canonical encoding of everything in
`Terminal`: both screens (rows as text with runs of equal style, not raw
16-byte cells; clusters, extras, hyperlinks shared in a table, wrap flags,
marks, ids), cursor and pen, saved cursors, margins, tab stops, modes,
palette, title stack, kitty flag stacks, the id counter, the segmenter and
the parser in whatever state they are. Not the view (`display_offset`):
that is each viewer's own. Canonical means equal states give equal bytes,
which is the test oracle and the `Check` hash's ground. Size is an
estimate until P1 measures it: about 100 bytes a line of ordinary shell
output, so around 1 MiB for 10,000 lines of scrollback. It is also "save
scrollback" for patter later.

### 6.5 In-band (P6)

`pitter attach` inside patter, locally or through ssh, can ask patter to
become the native client on the same tty: it sends an introducer, patter
answers, and from then on the pane's byte stream carries the frames of 6.3
until an end marker or a broken frame returns the pane to a terminal. The
core's part is the hand-over of 3.2 D3; the rest is section 10's rules.

---

## 7. Drawing into any terminal

**The VT renderer** (`patter-render-vt`) takes, per client, the rows to
show (each screen row is a sequence of pane segments, dividers and the
status row) and writes escape sequences to reach that from what the client
shows now.

- **Diff by segment**: for each screen row and pane segment the client's
  last `(RowId, seq, view offset)` is kept; only segments that changed are
  rewritten, with the SGR state tracked so only differences are sent.
  Whole frames are wrapped in mode 2026 where the terminal has it, and
  frames are paced as patter's are (a flood becomes at most one frame per
  refresh).
- **Capabilities** (`Caps`): colors (truecolor, 256, 16), underline styles
  and colors, overline, hyperlinks, synchronized output, the kitty keyboard
  protocol, OSC 52, pixel mouse, cursor styles. From `TERM` and `COLORTERM`
  first, then from queries at attach (DA, XTVERSION, DECRQM, the kitty flag
  query). What the terminal lacks is degraded (nearest color, plain
  underline), never sent blind.
- **Width disagreements**: the outer terminal may measure a cluster or an
  ambiguous character differently from `patter-vt`. After any cell that is
  not plain single-width text the cursor is addressed explicitly, so a
  disagreement costs one misdrawn cell and never shifts a row. Skipped
  when the outer terminal is patter with the same Unicode version.
- **What is passed through** for the focused pane: title, bell, cursor
  shape and visibility, OSC 52 stores, OSC 8 links (as part of the cells),
  OSC 7. Focus events, bracketed paste, the mouse and (where supported)
  the kitty protocol are switched on in the outer terminal for pitter's own
  use and re-encoded per pane.

**Input** goes the other way through `patter_vt::input::decode`: bytes to
`Key`, `Mouse`, `Paste`, `Focus` or a reply to one of our queries,
incrementally (a sequence may be split across reads). A lone ESC is told
from the start of a sequence by a short timeout, or not at all where the
kitty protocol is on. The server then looks the key up in the bindings and
otherwise encodes it for the focused pane with that pane's modes.

---

## 8. patter as the native client

After P0 the application is a `Window` (platform, renderer, fonts, frame
builder, popups, configuration, pacing) over **pane views**: a
`patter-session` `Pane`, its row cache and its rectangle in cells. Without
a session there is exactly one, filling the window: patter as it is today.

- **Where a pane's bytes come from** is behind one seam in
  `patter-session`: a local `Pty`, or a subscription to a server's pane. The
  feed is a queue of items (bytes; for a mirror also the events of 6.3), so
  the parser thread applies everything in order. What the window asks of a
  pane's far end (is a program running, its directory, its pid, has it
  exited) is a small trait both implement.
- **Attaching**: `patter --attach [session]` (starting the server if none
  runs), an `attach` action, and from P6 `pitter attach` typed in a patter
  window. The window then shows the session's current window: the server's
  `Layout`, a mirror per visible pane (panes of other windows are not
  subscribed), dividers, the status row.
- **Input**: keys go to patter's bindings first (now with the mux
  actions), then to the focused pane's `Keyboard` and as `PaneInput` to the
  server. The mouse picks the pane under the pointer; inside it everything
  is the code that runs today, with the pane's origin subtracted. A drag
  on a divider is a `resize_divider` command.
- **Per pane, as today per window**: selection, search, link hover and its
  status line, prompt jumps, the scroll position, synchronized-output
  hold. **Per window**: fonts and font size, popups, the visual bell, the
  input method (it follows the focused pane's cursor).
- **Closing the window detaches.** The close question (`confirm_close`) is
  not asked for an attached window; "Close Pane" asks it for the pane.
- The context menu gains Split Right, Split Down, Close Pane, New Window,
  Detach (only with a session; it must still fit 80×24, as its golden
  checks).

Whether patter can also split with no server (the same panes on local
PTYs, gone when the window closes) falls out of P0 almost free; S-6 asks.

---

## 9. Keys, mouse, clipboard, configuration

- **One binding syntax, one set of action names.** `[keybindings]` in
  `patter.conf` gains the mux actions. `pitter.conf` has the same format
  (same parser) for the server: the leader, the status row, the shell,
  scrollback, its own `[keybindings]` for terminal clients. Actions both
  know (copy, paste, find, the scroll actions, select_all) have one name.
- **Terminal clients need a leader**, because most terminals cannot report
  `ctrl+shift+d` as different from `ctrl+d`. Bindings may be sequences
  (`"ctrl+a d" = "detach"`); the default leader is S-4. Where the outer
  terminal has the kitty protocol, direct chords work too and the defaults
  include the same ones patter uses natively.
- **Default chords** (S-5): on every platform `ctrl+shift+d` split right,
  `ctrl+shift+e` split down, `ctrl+shift+w` close pane, `ctrl+shift+t` new
  window, `ctrl+shift+]` and `[` next and previous pane, `ctrl+shift+z`
  zoom; macOS adds `cmd+d`, `cmd+shift+d`, `cmd+w`, `cmd+t`, `cmd+]`,
  `cmd+[`, `cmd+1`..`9`. (`ctrl+shift+c/v/f` stay what they are.)
- **Mouse in a terminal client**: a click focuses the pane, a drag on a
  divider resizes, the wheel does what patter's does (to the program, as
  arrows on the alternate screen, else the pane's scrollback). Selection
  inside a pane is P7; a program that asked for the mouse gets it.
- **Clipboard**: the native client uses the system's. A terminal client
  gets OSC 52 (clipboard and primary). OSC 52 *reads* by a program in a
  pane follow pitter's `osc52` setting (default: copy only, as patter) and
  then the client's own policy (patter asks once per window).
- **Reload**: SIGUSR1 and a `reload_config` command, as patter.

---

## 10. Security

Following the third review's rules (D-78 to D-80):

1. **The socket is the user's only**: directory 0700, owner and mode
   verified, peer uid checked, no TCP.
2. **A pane's program cannot command the multiplexer.** There are no escape
   sequences that split, send keys or read other panes. Commands come over
   the socket.
3. **Replies are built from state** (trap 14, seam 10): the server answers a
   pane's queries from its terminal; a reply decoded from the outer
   terminal is only ever used as the answer to a query pitter itself sent.
4. **What reaches a shell is checked where it enters**: every paste goes
   through `encode_paste` with the target pane's modes, also when the outer
   terminal already bracketed it.
5. **What reaches the system is checked by the client that touches it**:
   links through `links::target` in patter; a terminal client only passes
   OSC 8 on.
6. **The in-band protocol gives a remote server no more than a remote
   program already has**: it can show panes, ask for the clipboard under
   the same policy as OSC 52, and nothing that runs or opens anything on
   the client. Since any program can print the introducer (`cat` of a
   file), patter asks before the first hand-over in a window, and a
   malformed frame ends the mode.
7. **Bounds everywhere a peer can make us allocate**: frame size, queues
   per client and per subscription, the number of panes.

---

## 11. Testing

The house rules apply: a failing test before each fix, expected screens
written by hand.

- **Model**: unit and property tests on the state machine alone.
- **Snapshot**: `restore(snapshot(t))` continues exactly as `t` does, for
  streams cut at every kind of place (inside a sequence, a UTF-8
  character, a cluster, a wrapped line); added to `fuzz_more`.
- **Decoder**: `decode(encode(event, modes)) == event` for every key,
  modifier, mouse event and mode combination the encoders have; bytes fed
  whole, split and one at a time agree.
- **VT renderer**: `patter-vt` is the reference outer terminal. Render any
  layout into a fresh `Terminal` of the client's size and compare cell for
  cell with the expected composition; a sequence of diffs must equal one
  full draw; the corpus replayed inside a pane. Per capability set.
- **End to end, headless**: the shim runs `pitter` with a private socket
  directory and real children (vim, less): detach, attach at another size,
  kill the client, exit the shell with a job left behind.
- **Mirror**: guard 2 of section 6.3, and no `Check` ever differs.
- **Frames**: golden images of two- and three-pane frames from the soft
  renderer; the Metal and OpenGL checks run on them unchanged.
- **Performance**: the M8 measurements again after P0 (no change allowed);
  throughput through a pane and through a mirror; key-to-screen delay
  added by the server; bytes per frame from the VT renderer.
- **By hand**: a `try-me.md` section per milestone from P3.

---

## 12. Milestones

Each ends with the commands in `CLAUDE.md` passing and its acceptance met
before the next starts. Line counts are rough, tests not included.

### P0: the seams, in patter alone (~1,000 new, ~2,500 moved)

No behaviour changes. (a) `patter-keys`; `patter-platform` and `config.rs`
use it. (b) `patter-session`: the policies, parser, terminfo and I/O
threads move; then `Term` is cut into `Window` and `Pane`. (c) The frame
builder takes several panes at cell origins, with per-pane caches.
**Acceptance:** every golden image and snapshot unchanged; the M8 numbers
within noise (`bench_frame`, `vtreplay`, the `cat` comparison); new goldens
of two- and three-pane frames; a debugging aid (`PATTER_PANES=2` with
`PATTER_SCREENSHOT`) shows two local panes through the real pipeline; the
`try-me.md` items that touch input and selection pass again by hand.

### P1: the core's additions (~900)

`snapshot` and `restore`; `input::decode`. **Acceptance:** the properties of
section 11; the long fuzz runs clean; the `no_std` build and the core's
throughput unchanged.

### P2: the VT renderer (~900)

`patter-render-vt`: capabilities, the segment diff, cursor, pacing hooks.
**Acceptance:** the oracle tests for at least three capability sets
(patter, a 256-color xterm, a 16-color terminal); the corpus through it.

### P3: one pane that outlives its terminal (~1,500)

`patter-pty`'s tty and daemon helpers; `patter-mux` with one window and one
pane; the terminal-client protocol; `pitter new`, `attach`, `ls`, `kill`,
detach. Title, bell, cursor, focus, paste, OSC 52 and the kitty protocol
pass through. **Acceptance:** vim under pitter under the shim: detach,
attach at another size, same screen as vim alone at that size; the client
killed with SIGKILL leaves the session; `sleep 300 & exit` ends it (D-80);
no descriptor leaks into children; vttest's cursor and screen tests through
pitter recorded.

### P4: layout and commands (~1,500)

Splits, windows, the status row, zoom, every command from the command line
and from bindings (leader and direct), the mouse (focus, dividers, wheel),
several clients, `pitter.conf` and reload. **Acceptance:** scripted
scenarios under the shim with hand-written screens; two clients of
different sizes; usable daily as a plain multiplexer in any terminal.

### P5: patter as the native client (~1,800)

The native protocol (subscribe, snapshot, stream, checks, flow control);
the remote pane in `patter-session`; `patter --attach`; layout, dividers
and status row in the window; mux actions and menu entries. **Acceptance:**
the mirror tests; a client stopped for five seconds under `yes` leaves the
server's memory bounded and catches up; throughput in an attached pane at
least 70% of patter alone, and at most 1 ms more from key to screen; by
hand, everything in `try-me.md` M5, M6 and M9 inside a pane of a split.

### P6: in-band, for ssh (~700)

The hand-over in `advance`; `pitter attach` offers it when the terminal is
patter; the question; the way back on any error. **Acceptance:** a test
with a real PTY between the two; a connection cut mid-frame leaves a
working terminal; by hand over ssh between the Mac and the Linux machine.

### P7: patter's gestures in terminal clients (~1,200)

Selection inside a pane with patter's press policy and word rules, copy by
OSC 52, the search prompt, select-all, prompt jumps; with them seams 6 and
7 (one logical-line builder, search keyed by rows), which patter gets too.
**Acceptance:** the selection and search tests of `patter-vt` driven
through a terminal client give the same text as patter does.

### P8: polish (~500)

`pitter.1`, a manual chapter, Help and About, packaging (pitter inside
`Patter.app` and next to the desktop entry), measurements and whatever
they ask for (the poll loop of seam 9).

### Later (not scheduled)

Restarting the server without losing programs; keyboard copy mode; local
splits without a server (if not taken in S-6); saving and restoring
sessions; sending input to several panes; scroll-region optimisation in the
VT renderer; row-level resynchronisation instead of whole snapshots.

---

## 13. Decisions for Steve

| | Question | Recommendation |
|---|---|---|
| S-1 | The shape: a server with two kinds of client (section 1), or a tmux-like program only, with patter as just another terminal? | Two kinds. Only a native client makes patter's own selection, search and links work per pane; anything drawn through escape sequences is one grid to patter |
| S-2 | Native transport: mirrors fed the program's bytes (6.3), or cell updates from the server? | Mirrors. Nothing in patter's pipeline changes, and it is the fastest path |
| S-3 | Names: `pitter` for the binary; crates `patter-keys`, `patter-session`, `patter-render-vt`, `patter-mux` | As listed; in this repository, one workspace, one version line per binary |
| S-4 | The leader key for terminal clients | `ctrl+a` (screen's; tmux's `ctrl+b` is the other candidate). Rebindable either way |
| S-5 | The default chords of section 9 | As listed (iTerm's on macOS, their `ctrl+shift` forms everywhere) |
| S-6 | Should patter split without a server (local panes, not persistent)? | Not in v1: one way to do it. P0 leaves it a small step, so it can be decided after using P5 |
| S-7 | Several clients on one window: whose size? | The last active client's |
| S-8 | Order after P5: in-band ssh (P6) before patter's gestures in terminal clients (P7)? | As written if you mostly sit in patter; swap them if you expect to attach from other terminals often |
| S-9 | Keyboard copy mode (select without the mouse) | Later, and then for patter too, from the same code |
| S-10 | What programs in a pane are told: `TERM=patter`, `TERM_PROGRAM=pitter`, XTVERSION `pitter(version)` | As listed: the capabilities are `patter-vt`'s, the program name is honest about the layer |
| S-11 | The first in-band hand-over in a window asks | Yes (section 10, rule 6) |
| S-12 | This revises `PLAN.md`'s non-goal "tabs, splits": patter's window shows a session's splits and windows when attached | Accept, recorded as a decision; unattached patter stays one window, one terminal |

---

## 14. Risks

- **P0 is a large change to code that is still being checked by hand**
  (`try-me.md` M4 to M9 are open). It changes no behaviour and is covered
  by the goldens and unit tests, but a regression would land in the middle
  of that checklist. Either finish the checklist first, as the notes said,
  or accept re-checking the input and selection items after P0.
- **Mirror divergence** would show as a wrong screen in patter only. The
  three guards of 6.3 are there for it; the snapshot being canonical is
  what makes them cheap.
- **Outer terminals differ.** Widths, missing capabilities, the lone ESC.
  The oracle tests cover what `patter-vt` does as the outer terminal; real
  ones (Terminal.app, xterm, kitty, the Linux console) need a checklist.
- **Throughput through two parsers** (server and mirror) doubles the CPU
  for a flood, on two cores. The 70% target is a guess until P5 measures.
- **The Linux half is still read-only from here** (no Linux machine in
  these sessions): daemonizing, peer credentials and SIGWINCH are exactly
  the kind of code that differs. Each gets a test Steve can run there.
