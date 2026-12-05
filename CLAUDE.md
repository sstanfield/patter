# patter

A small, fast GPU terminal emulator for Unix-like systems, in Rust, and its
multiplexer, pitter. The plan is `PLAN.md` (the brief; section 15 is the
milestone order); pitter's is `design/multiplexer-plan.md` (P0 to P7).
Everything in both is built: **M0** to **M9** (the terminal core, PTY,
fonts, renderers, the window, selection, popups with Turbo Ferret, emoji,
reflow, the kitty keyboard protocol, links, packaging), the native macOS
backend (AppKit window, Metal renderer; D-52; X11 and Wayland are on
OpenGL through patter's own copy of miniquad, `crates/patter-miniquad`,
D-102), and **pitter** (D-84 to D-94: a server that draws
into any terminal as tmux does, with patter's selection, find and links in
each pane). M4 to M9 and pitter await Steve's checklist and daily use. What
Steve should test by hand is in `try-me.md`; keep it current when a change
needs a person to check it. Status, decisions and deviations from the plan
are in `design/decisions.md`; what patter needs from Turbo Ferret, and what
is still open in the miniquad copy (M-n), is in `tf-updates.md`.

**Read before changing anything substantial:** `design/codebase-guide.md` (how
the code works, recipes, traps). For pitter also `design/multiplexer-plan.md`
(its section 14 lists the decisions, all made: D-84 to D-86) and
`design/multiplexer-notes.md` (the seams it was built on); keep both current
when a change touches them. The supported escape sequences, each with its
test, are in `design/escape-sequences.md`.

## Where things stand (picking up after a break)

**Now (since 2026-12-04): bug fixes only.** Steve uses patter and
pitter daily and works through `try-me.md`; nothing else changes for a
while. For a report: find the area in "Layout" and "The things that
bite", read that part of `design/codebase-guide.md` and the decision it
touches in `design/decisions.md` (search its D-n), write a test that
fails, fix, record the fix next to that decision, bump the program's
patch version, run every command under "Commands", commit locally. The
history below is for when a bug needs it.

Last updated 2026-12-04 (a final review of everything since the fifth:
a hostile `GSUB`'s features read within a budget, ligature pieces
stretched by the face's advance, one sign for the horizontal wheel,
link checks bounded; Reset Terminal asks first, D-165; ligatures
documented as they stand and left; a docs and Help sweep; before that
the fifth review's Later list worked through,
D-161 to D-164: links looked at only at the click, on a thread; the
shaper's caps, `latn` and pieces stretched to their cells; pitter's
server started without its client's descriptors; the copy's wheel and
borders; the decoder's scan and the search's memory; before that the
fifth review, of everything since the fourth, D-156 to D-160: some thirty fixes, chunks kept alive by one row,
hostile ligature tables, fonts on Linux not mapped if writable, links
checked for an "Open with" or by content, lost wakes; before that the
last of the lists, D-151 to D-154: the
copy's GL misuse does nothing, links open only listed types, Wayland's
wheel and input methods, the bar cursor a touch wider (D-155); before that ligatures for code, off unless set, and fonts
to try in `fonts/`, D-149 and D-150; before that the leftovers, D-141 to D-148: output's memory
bounded, PRIMARY's late answers and big selections, REP, OSC 52, the
keypad's 5, `wheel_lines`, a bar cursor that stands out, images not
supported; before that Turbo Ferret's fixes taken in and font files
mapped, D-139 and D-140: an emoji on screen 288 to 93 MB; before that the
Later lists cleared, D-132 to D-137: what the reviews left, at Steve's
choosing; before that pitter builds on FreeBSD, NetBSD and illumos,
patter on Windows, both checked in CI, D-131; the I/O thread on kqueue and epoll, keys
written at once, D-130: a flood beside fifty idle panes a quarter
faster on the Mac; pitter's menu, Help and About drawn in the
terminal, D-129, Ctrl+click opening it; one thread a pane, D-128: pitter's 50 panes on
57 threads instead of 205; before that rows in chunks, D-127: pitter's
memory a quarter to a half after output, the core as fast or faster; the
review of the copy of miniquad, and the fourth review). Steve pushes; commit locally, never push (give
him the command if asked). Run `git log --oneline origin/main..` to see
what he has not pushed yet.

- **Waiting on Steve:** working through `try-me.md` (M4 to M9 by hand,
  macOS first, then X11; section 11 is Linux, with what the copy's review
  changed; section 12 is pitter, section 13 is what the fourth review
  changed, section 14 the rows in chunks, section 15 one thread a
  pane, section 16 pitter's menu, section 17 the Later lists cleared, section 18
Turbo Ferret's fixes and the mapped fonts, section 19 the leftovers and nvim's cursor, section 20 ligatures, section 21 the last of the lists, section 22 the fifth review, section 23 its Later list). His reports come back as bug fixes; record each in
  `design/decisions.md` next to the decision it touches. He uses patter
  and pitter daily on the Mac.
- **Versions:** patter 0.8.12, pitter 0.8.6 (each has its own; see "Rules").
- **The fifth review's Later list** (2026-12-04, D-161 to D-164, "The
  fifth review's Later list worked through" in `design/decisions.md`):
  Steve's word, every item fixed or closed. A hover looks at no file and
  a click checks and opens a local file on a thread of its own; `mailto:`
  asking to attach is not opened (D-161). The shaper reads whole tables,
  prefers `latn`, stretches pieces to their cells; the frame builder is
  keyed by the terminal (D-162). pitter's server starts without the
  client's descriptors (`keep_no_descriptors`, D-163). X11's horizontal
  wheel follows Wayland's sign; the copy's own fallback borders are gone
  (D-164). Also the exit watcher (retried, exits by watch), the decoder
  (a 1 MiB reply 4 s to 10 ms), the search (208 to 2 MB), pitter's menu
  in a tiny terminal, `Texture::resize`, the PRIMARY test's race.
  Ligatures' frame time on new words (20 ms at 300×80, only with them
  on) closed at Steve's word: documented, with the cure, to take up if
  it is ever an issue; what ligatures do and do not do is in
  "Ligatures: where they stand" in `design/decisions.md`. Then Reset
  Terminal asks first (D-165), the copy's review notes closed, and
  Steve accepted the fifth review's choices he had not seen.
- **The fifth review** (2026-12-04, D-156 to D-160, "Review
  (2026-12-04, fifth: everything since the fourth)" in
  `design/decisions.md`): four reviewers (pitter; system calls and I/O;
  the core and fonts; the application and the copy of miniquad), every
  finding with a failing test, X11's run under Xvfb. A chunk mostly dead
  gives up its rows (D-156, speed level); fonts mapped on Linux only if
  not writable (D-157: `cp` over one was SIGBUS); a file's own "Open
  with" (macOS) or content (Linux, `xdg-mime` at a click) keeps it from
  opening (D-158); configuration files regular, 1 MiB, 64 includes
  (D-159); the ligature shaper's work and cache bounded, a word cut by an
  overlay plain (D-160). Also pitter's menu (u16 overflow, a closed
  pane's entry, shrinking), pastes ending copy mode, the I/O thread's
  failed start, the decoder after ESC, the wheel's fractions, PRIMARY's
  copies, X11 event masks, lost wakes (trap 10), `Xft.dpi`. Its "Later"
  list was worked through the same day (D-161 to D-164, above).
- **The last of the lists** (2026-12-04, D-151 to D-154, "The last of
  the lists" in `design/decisions.md`): Steve's word on what was left.
  The copy's OpenGL layer does nothing on misuse (D-151); a link opens
  only folders and listed document types, an allow-list (D-152);
  Wayland's wheel is not the window's over a decoration, and is tested
  on sway through a virtual pointer (D-153); input methods on Wayland,
  text-input v3, with no dependency (D-154; X11's XIM not done, Steve
  does not need it). Left and written down: atlas pages drawn apart, a
  packed form for old rows. sway's test speaks Wayland's wire itself
  where no tool does (`patter-miniquad/tests/wire/mod.rs`).
- **Ligatures, and fonts to try** (2026-12-04, D-149 and D-150,
  "Ligatures, and fonts to try" in `design/decisions.md`): Steve wanted
  them supported but off (he won't use them). `font_ligatures = true`
  (follows a reload): our own `GSUB` shaper in `patter-font/src/shape.rs`
  (types 1, 2, 4, 5, 6, 7; `GDEF` flags), checked cell by cell against
  HarfBuzz on 1,652 cases; the word under the cursor is plain; nothing
  went into Turbo Ferret. `fonts/` has nine open-licensed terminal fonts
  (Regular and Bold, 5.0 MB) to name by path in `patter.conf`.
- **The leftovers** (2026-12-04, D-141 to D-148, "The leftovers" in
  `design/decisions.md`): Steve's "do next" list and his closures. The
  core bounds what output can make it hold (OSC 8 links 32 MiB in all;
  reflow reads a long line row by row: +452 to +5 MB); X11 PRIMARY takes
  only its own read's answer and sends big selections in pieces; REP of
  é as fast as ASCII; a deferred OSC 52 reply ends as its query did; the
  keypad's 5 without Num Lock sends `CSI E`; `wheel_lines` in patter and
  pitter; a bar, underline or hollow cursor takes a color that stands
  out from the cell (Steve's nvim with solarized lost its insert-mode
  bar on whitespace marks). Images are not supported, by design (D-148).
  Closed and documented: the kitty protocol's details and where
  terminals disagree (`escape-sequences.md`), drag and drop, the −1.8%,
  key delay, impossible blocking, other Unixes. (Since done or
  closed: D-151 to D-155 below; the bar a touch wider is D-155.)
- **Turbo Ferret's fixes taken in, fonts mapped** (2026-12-04, D-139 and
  D-140, "Turbo Ferret's fixes taken in, fonts mapped" in
  `design/decisions.md`): Turbo Ferret took patter's U-1 to U-5, U-8,
  U-9, T-6 and T-7 (its deviations 72 to 77). patter maps font files
  (`patter_pty::MappedFile`; an emoji on screen 288 to 93 MB, the font
  scan's peak 429 to 4 MB), the UI draws with the terminal's own parsed
  faces, and `popups.rs` lost its workarounds (menu items, placement and
  keys, message buttons and width). Only T-8 is left in `tf-updates.md`
  (optional).
- **A λ prompt for the icon** (2026-12-04, D-138): macOS's `.icns`,
  Linux's desktop icons with `packaging/linux/install.sh`, and X11's
  window icon (Wayland finds it by the app id), all made once and
  checked in.
- **The Later lists cleared** (2026-12-04, D-132 to D-137, "The Later
  lists cleared" in `design/decisions.md`): Steve chose from every
  "Later" and "Not done" list. pitter: held input given up after a
  silence and Alt+] at once (trap 17), copy mode's wheel, find closing
  with its pane, the cursor style only as the program chose, text links
  cached per row, a hello deadline, reloads keep a value whose line is
  wrong (patter too), the menu in a small terminal, stricter
  configuration files and absolute directories only. patter: popups
  follow a reload, the search bar's count and a click on the terminal
  giving the keys back, windows as wide as their text and fitted on a
  resize. The core's search in one pass (KMP); CI's actions by commit.
  Closed by design and off the lists: killing a child that ignores
  SIGHUP (tmux does not either), submenus in pitter's menu. What nobody chose stays on its
  list.
- **Other systems** (2026-12-04, D-131, "Other Unixes, and Windows kept
  ready" in `design/decisions.md`): pitter and its crates build on
  FreeBSD, NetBSD and illumos, patter and every crate it shares on
  Windows; CI's Linux job checks both (seconds). Never run there. patter's
  window stays macOS and Linux (Steve: GPU drawing ties it to tested
  platforms). A Windows port starts at the codebase guide's "Porting".
- **The I/O thread waits on what is ready** (2026-12-04, D-130, "Keys
  written at once" in `design/decisions.md`): `patter_pty::Poller`
  (kqueue, epoll) instead of `poll` over every terminal on every wake, a
  turn only for a terminal reported or marked, and `Writer::send` writing
  a key from the sender's thread. A flood beside fifty idle panes: Mac
  121 to 150 MB/s (the rest is macOS's own cost of fifty terminals:
  unserved ones cost the same); Linux about 10% faster with or without
  them; pitter's key delay p90 on the Mac 1.9–3.4 to 1.5–2.2 ms. What is
  left of pitter's key delay (about 1 ms, tmux 0.3) is the client and the
  server's threads per client, not measured apart yet.
- **pitter's menu, Help and About** (2026-12-04, D-129, "pitter's menu"
  in `design/decisions.md`): drawn with characters over the panes, so in
  any terminal. A right click or Ctrl+click (Shift with a program that has the mouse)
  or leader `m`: the everyday commands with their keys as bound and the
  leader; leader `?` the Help (full screen, scrolls, every key as
  bound); About from the menu. `patter-mux`'s `overlay.rs` and
  `help.rs`, pure; the server routes keys and the mouse to them first.
- **One thread a pane** (2026-12-04, D-128, "One thread a pane" in
  `design/decisions.md`): one thread polls every terminal's PTY
  (`patter-session/src/io.rs`, the `Hub`), one watches every child's exit
  (`patter-pty/src/exits.rs`: kqueue, pidfds), each terminal keeps its
  parser thread. Throughput and key delay level on both machines, a
  third less memory. Its Later list: the worst key delay on the Mac, a
  terminal that would block despite `O_NONBLOCK`.
- **Rows in chunks** (2026-12-04, D-127, "Rows in chunks" in
  `design/decisions.md`): a screen's cells live in shared chunks
  (`patter-vt/src/store.rs`), each row holding what was written to it.
  pitter's server after `seq 1 20000` went from 18 MB to 4 MB; every
  recording parses as fast or faster but Linux `git log` (−2%, Steve
  took it). Its Later list: that, and a packed form for old rows.
- **miniquad is patter's own now, and reviewed** (2026-12-03). Taken into
  the tree as `crates/patter-miniquad` (D-102 to D-110, "miniquad in the
  tree" in `design/decisions.md`): miniquad 0.4.11 cut down to X11 and
  Wayland, the macOS fallback `PATTER_BACKEND=miniquad` gone. A Windows
  port, when there is one, is Win32 and Direct3D 11 (D-103; Steve has no
  Windows machine now). Then reviewed ("Review (2026-12-03, the copy of
  miniquad)", D-111 to D-122): the OpenGL layer, X11 (the clipboard
  rewritten, X errors, key codes, no drops) and Wayland (the reviewer's
  nineteen findings, a draft fix taken in after reading; frames paced
  by the compositor, which fixed a hidden window that heard nothing).
  Dead keys and Compose work on both (D-121). Both loops wait by default
  (idle CPU 0, D-105, D-120). Every `unsafe` block has its comment
  (denied otherwise), and the crate is on edition 2024 (D-122). The
  tf-updates M-n items are all closed. Its "Later" list was then taken
  up the same day (D-123 to D-126): the GL layer checks what it was
  trusted with, Wayland takes a size asked for and counts wheel notches,
  X11 sends and reads big selections in pieces, follows `Xft.dpi`, and
  makes refused windows and contexts errors; no lint is allowed in the
  copy but `unsafe_op_in_unsafe_fn`. Left on it: XIM on X11 (D-154:
  Wayland's input methods are done; Steve does not need X11's), and
  small items. Steve has not used X11's changes by hand yet
  (try-me section 11).
- **Wayland is tested under a real compositor** now (sway and weston are on
  the Linux machine): `tests/wayland.rs` starts a headless sway itself and
  runs in CI. To drive patter there by hand, the Linux machine has
  `~/claude-patter/wl-session.sh` (source it: a headless sway on a
  private runtime directory, `WAYLAND_DISPLAY` set, `$SWAY_PID` to kill)
  and `~/claude-patter/wl-patter-check.sh` (patter typed into, compose,
  both clipboards, the close, the close while hidden). Keep a keyboard
  on the seat while `wtype` types (`wtype -s 600000 -k Shift_L &`), or
  its first keys are lost; screenshots with `PATTER_SCREENSHOT`.
- **The fourth review** (2026-12-02, "Review (2026-12-02, fourth: ...)" in
  `design/decisions.md`): five reviewers over the whole workspace, pitter
  for the first time. Some sixty fixes, each with its test: two ways a
  client or a configuration file ended the server and every session, the
  socket's start-up race and what `-S` removed, a killed client leaving the
  terminal raw, unbounded memory for a stalled client, the input decoder
  typing the tail of a sequence cut by a read, the renderer on terminals
  that draw wider or were left in odd modes, mouse and focus routing, copy
  mode under output, link targets (Finder aliases), the clipboard question,
  the bundle; in the core (D-101) where the grid is after a resize (a
  cleared screen stays cleared), HT keeping a pending wrap, mouse-mode
  resets as xterm, keypad text under the kitty protocol (Linux followed
  in D-109). Decisions D-95 to D-101. Its
  "Later" list holds what was seen and not done. CI had never passed (the
  toolchain step); fixed. Steve's push of 2026-12-03 (905dacd) was the
  first all green, macOS included (`gh run list`, then `gh run view
  <id>`). The sway test runs in CI from the commits after it.
- **Linux:** Steve's machine (X11, with sway and weston for Wayland) can
  be used over ssh (see the memory note "Linux test machine"): run the
  tests there, not only `cargo check --target x86_64-unknown-linux-gnu`.
  Build into one shared directory (`CARGO_TARGET_DIR=~/claude-patter/target`):
  its disk was full on 2026-12-03, and most of it is Steve's. Still by
  hand for Steve: `try-me.md` section 11.
- **Turbo Ferret's font work is in** (D-65): every face of a `.ttc`, CFF
  `.otf` fonts, CJK fallbacks, lazy fallback loading, fallback fonts in
  the popups, color glyphs (T-5); and since D-139 fonts over mapped bytes
  (T-7) and the UI on the terminal's own faces (T-6).
- **Earlier reviews** (all in `design/decisions.md`): after M8 (14 bugs),
  after M9 (16, one a security fix: XTGETTCAP echoed input), the third
  (security and a cross-check against other terminals: what a link opens,
  D-78; no control characters in a bracketed paste, D-79; the session ends
  when the child exits, D-80; the status line for links, D-81). Their
  "Later" lists: draws per atlas page, popups after a reload, memory
  bounds of links and of reflow.
- **Performance:** every M8 target met ("M8 measurements"); level with
  kitty on CJK, fastest elsewhere ("Closing the CJK gap"); pitter against
  tmux in "P7 measurements". st and X11 numbers later.
- **pitter** (`design/multiplexer-plan.md`, all milestones built): one
  server per socket, clients are pumps on any terminal; panes, windows,
  the status row, the mouse, `pitter.conf` with themes and reload,
  selection, copy (OSC 52), find and links per pane with patter's own
  code, copy mode with vi's keys (D-94), key pass-through (DEC private
  mode 7288, D-91) so patter's chords reach pitter and pitters nest,
  Steve's tmux settings (D-93; manual 11.9 maps tmux to pitter).
- **Known gaps (by design for now):** each milestone's "Not done" lists in
  `design/decisions.md` (the context menu leaves out Open Link when
  there is none; the search bar's count came in D-137). No input method on
  X11 (XIM; compose and dead keys work; Wayland's input methods work,
  D-154). Helix is untested (not installed).

## Layout

| Path | What |
|---|---|
| `crates/patter-unicode` | Width and grapheme-cluster tables (generated) and the UAX #29 segmenter. `no_std`, no dependencies |
| `crates/patter-vt` | The terminal core: parser, grid, scrollback, the rows' cells in chunks (`store.rs`, D-127), modes, damage, reflow (`reflow.rs`), selection, search (`search.rs`), plain-text links (`links.rs`), input encoding and its inverse for a program that is itself a terminal (`input/decode.rs`). `no_std` + `alloc`, depends only on `patter-unicode` |
| `crates/patter-vt/fuzz` | cargo-fuzz target (not a workspace member) |
| `crates/patter-vt/examples/shim` | `shim`: runs a program headless and prints the screen (runner in `run.rs`, shared with `tests/shim.rs`) |
| `crates/patter-pty` | Pseudo-terminal and child process (Unix: macOS and Linux run, FreeBSD, NetBSD, illumos build; other targets return `Unsupported`), and the other system calls its users need: raw mode and the size of standard input, signals as callbacks (`on_sigwinch`, `on_sigusr1`, `on_end`), a new session, the peer of a socket, the descriptor limit, a child started without the parent's descriptors (`keep_no_descriptors`: pitter's server), a file mapped read-only (`MappedFile`, `map.rs`: font files, D-139); one thread watching every child's exit (`exits.rs`, D-128), and a non-blocking handle with a safe `poll` for serving many terminals from one thread (`Pty::port`, `PollFd`), and `Poller` (`poller.rs`, D-130: kqueue, epoll, descriptors registered once). `unsafe` allowed (syscalls). Example `cat-pty` |
| `crates/patter-font` | Faces, fallback, cell metrics, glyph rasterization (via `turbo-ferret-ttf`), the atlases (R8 coverage pages and RGBA pages for color glyphs, `color.rs`), emoji sequences through `GSUB`/`morx` (`seq.rs`), ligatures for code through our own `GSUB` shaper (`shape.rs`, D-149; `tests/ligatures.rs` checks it against HarfBuzz's answers in `tests/data/ligatures.txt`, made by `make-ligatures.py`), procedural box drawing, font discovery (`std` feature). `no_std` + `alloc` without `std` |
| `crates/patter-font/fuzz` | cargo-fuzz target for damaged fonts (not a workspace member) |
| `crates/patter-render` | Frame builder (row cache, overlays), instance types, the `Renderer` trait. `no_std`. Example `bench_frame` |
| `crates/patter-render-soft` | CPU `Renderer`: the reference for what a frame looks like; golden-image tests |
| `crates/patter-render-vt` | pitter's renderer: a `Frame` of cells (panes, dividers, status) drawn into another terminal as the difference from what it shows, by its capabilities (`Caps`: colors degraded, links, sync). Tests with `patter-vt` as the outer terminal: `tests/oracle.rs`, `tests/edges.rs` (odd modes, wider characters, link budgets) |
| `crates/patter-keys` | Keys, modifiers, mouse buttons, chords and binding tables (generic over the action), leader sequences. No dependencies, no window system (pitter uses it) |
| `crates/patter-session` | What a terminal session needs besides a window, shared with pitter: the I/O (`io.rs`, the thread itself Unix's in `io/hub.rs`, D-131: one thread waiting on every terminal of the process in a `Poller`, looking only at what is ready, a parser thread per terminal, D-128 and D-130; keys written by the sender's thread; `examples/flood.rs` measures it; `tests/threads.rs` counts the threads), the keyboard and mouse-press policy, the mouse as a state machine in cells (`gestures.rs`: selection, drags, reports; patter's and pitter's), the configuration file format (`conf.rs`), the terminfo entry |
| `crates/patter-mux` | pitter's server: the protocol (`proto.rs`), socket paths and their checks (`paths.rs`), a pane (`pane.rs`), a window's splits (`layout.rs`), sessions and windows (`model.rs`, pure), copy mode with vi's keys (`copy.rs`, pure), the menu and the pager of Help and About (`overlay.rs`, pure) and what they say (`help.rs`, pure; D-129), commands, default bindings and `pitter.conf` (`command.rs`), dividers and the status row (`compose.rs`), keys from the outer terminal (`keys.rs`), the server (`server.rs`). No `unsafe` |
| `crates/pitter` | The multiplexer's binary (its own version): command line, the client (`client.rs`), the hidden `__server`. End-to-end tests: `tests/session.rs` (P3), `tests/multiplex.rs` (P4), `tests/interface.rs` (P5), `tests/nesting.rs` (P6), `tests/settings.rs` (D-93), `tests/copy_mode.rs` (D-94), `tests/menu.rs` (D-129: the menu, Help, About), and from the fourth review `tests/boundaries.rs` (socket, descriptors, signals, stalled clients), `tests/protocol.rs` (a peer that speaks the protocol itself), `tests/outer.rs` (what reaches the outer terminal), `tests/routing.rs` (mouse, focus, bindings, sizes); `tests/measure.rs` (P7, ignored: measurements), harness in `tests/common/` |
| `crates/patter-platform` | Window, events, clipboard, wakeups (`Platform`/`App` traits): native AppKit on macOS (`macos.rs`, objc2), patter's miniquad on X11/Wayland (`mq.rs`, Linux only), X11 PRIMARY (`x11_primary.rs`), opening and revealing files, whether a file is a Finder alias or has its own "Open with" (`resolves_elsewhere`, `has_own_opener`). `unsafe` allowed (Objective-C, Xlib) |
| `crates/patter-render-metal` | GPU `Renderer` on Metal (macOS; empty elsewhere). `unsafe` allowed (Metal calls). Test `check`: Metal vs soft renderer on the golden scenes, no window needed |
| `crates/patter-miniquad` | patter's copy of miniquad 0.4.11 (D-102), cut down to X11 and Wayland with OpenGL; the library is still called `miniquad`; empty off Linux. `VENDORED.md` says where it came from; its licences and attributions stay. `unsafe` allowed (Xlib, Wayland, GL), each block with its `// SAFETY:` comment; an `unsafe fn`'s body works under the function's contract (D-122). `native/compose.rs`: dead keys and Compose for both backends. Wayland's unit tests are a compositor over a socket pair (`--lib -- linux_wayland`); `tests/wayland.rs` a real headless sway, with a client of its own over the wire for what no tool does (`tests/wire/mod.rs`: the wheel, an input method). Protocol extensions in `native/linux_wayland/extensions/` (text-input v3 for input methods, D-154) |
| `crates/patter-render-miniquad` | GPU `Renderer` on OpenGL (instanced, GLSL 100), for X11/Wayland (Linux only; empty elsewhere). Example `check`: GL vs soft renderer on the golden scenes, on Linux under Xvfb |
| `crates/patter` | The application: command line (`cli.rs`), configuration and its reload (`config.rs`), font choice (`fonts.rs`), frame pacing, keys, the window's side of the mouse, what a link opens (`links.rs`), popups (`popups.rs` owns Turbo Ferret's `Ui`; `app/ui.rs` the terminal's side), the version stamp (`build.rs`) and the About and Help texts (`about.rs`). Tests of the bundle's files and the stamp: `tests/packaging_and_stamp.rs` |
| `terminfo/patter.terminfo` | The terminfo entry (`patter --install-terminfo`) |
| `tools/ucdgen` | Generates `patter-unicode/src/tables.rs` from the UCD (not published) |
| `tools/vtreplay` | Replays recorded output into the core: final screen, or MB/s (not published) |
| `fonts` | Fonts to try (D-150): Regular and Bold of nine open-licensed terminal fonts, as released, each with its licence (`README.md`: versions, sources). Fira Code, JetBrains Mono, Cascadia Code, Victor Mono, Monaspace Neon have ligatures; the ligature tests and the `ligatures` golden scene use them. Not in the bundle |
| `tests/fonts` | Test fonts with their licences (DejaVu Sans Mono, CJK subsets in TrueType and CFF, emoji subsets in CBDT, sbix, COLR and one keeping `GSUB` sequences, Devanagari, Nerd symbols), their subset scripts, and `ttc.rs` (builds a `.ttc` in tests); see its README |
| `tests/golden` | Golden images written by `patter-render-soft`'s tests; `scenes.rs` defines them, `check.rs` compares a GPU backend with the soft renderer (both shared by `include!`) |
| `tests/unicode` | The Unicode test page (M7 acceptance): goldens `unicode_page*`, cursor snapshot in `patter-vt`'s `wide_and_graphemes.rs` |
| `tests/golden-ui` | Golden images of the popups (context menu, search bar, message window, About, Help), written by `crates/patter`'s tests |
| `tests/corpus` | Recorded output of ls, git, vim, nvim, less, tmux (`*.bin`) and the screens they produce (`*.snap`) |
| `design` | `decisions.md` (status, every decision D-n, the reviews), `codebase-guide.md`, `escape-sequences.md`, `multiplexer-plan.md` and `multiplexer-notes.md`, `vttest/` (recorded runs, also through pitter) |
| `docs/manual.md` | The user manual: building, options, configuration, keyboard, mouse and clipboard, fonts, platforms; section 11 is pitter |
| `docs/patter.1`, `docs/pitter.1` | The man pages (`mandoc -T lint` clean) |
| `docs/pitter-themes` | Color themes for `pitter.conf`'s `include` (in the source tree, not in the bundle) |
| `packaging` | `macos/make-app.sh` (`Patter.app` with pitter and the man pages), `macos/Info.plist`, `macos/patter.icns`, `linux/patter.desktop`, `linux/icons` (hicolor PNGs) and `linux/install.sh` (both installed for a user or everyone). The icons are made once and checked in; D-138 has the drawing's measures. X11's window icon is `crates/patter/icon/*.rgba` |
| `try-me.md` | What Steve checks by hand, by milestone |
| `tf-updates.md` | What patter needs from Turbo Ferret (T-n) and miniquad (M-n) |
| `PLAN.md` | The brief |
| `.github/workflows/ci.yml` | CI on Ubuntu and macOS: the commands below, a minute of fuzzing, the PRIMARY test under Xvfb, the man pages, cross-checks (patter and its shared crates for Windows, pitter for FreeBSD, NetBSD, illumos; D-131), MSRV |

## Commands

Every change ends with all of these passing:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo +1.96 check --workspace --all-targets                 # MSRV
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
cargo build -p patter-unicode -p patter-vt -p patter-font -p patter-render -p patter-render-soft --no-default-features --target thumbv7em-none-eabihf   # no_std stays honest
cargo run -p patter-ucdgen -- --check                       # tables match the generator (needs the UCD files, see below)
```

Other useful ones:

```sh
cargo run -p patter-ucdgen -- --fetch                       # download UCD 17.0.0 into target/ucd, verify, regenerate
cargo run -p patter-pty --example cat-pty -- -v ls --color   # raw PTY output, escapes visible
cargo run -p patter-vt --example shim -- --wait-for '~' --dump --send ':q\r' -- vim -u NONE   # headless run
BLESS=1 cargo test -p patter-vt --test shim                  # rewrite crates/patter-vt/tests/shim/*.snap (then LOOK at them)
BLESS=1 cargo test -p patter-render-soft --test golden       # rewrite tests/golden/*.png (then LOOK at every one)
BLESS=1 cargo test -p patter golden                          # rewrite tests/golden-ui/*.png (popups; LOOK at them)
cargo run --release -p patter-render --example bench_frame   # frame builder timings (300x80); `-- --ligatures` for Fira Code with ligatures
python3 crates/patter-font/tests/data/make-ligatures.py > crates/patter-font/tests/data/ligatures.txt   # HarfBuzz's ligatures for the test words (needs `uharfbuzz` in a venv)
cargo test -p patter-render-metal --test check -- --nocapture   # Metal vs soft renderer, every golden scene (macOS, no window)
cargo test -p pitter                                         # pitter end to end: sessions, splits, windows, mouse, config, selection, find, nesting, copy mode, the socket and signals (real children)
cargo run -p pitter -- -S /tmp/pt/s new -- vim               # pitter by hand on a private socket (mkdir -m 700 /tmp/pt first)
cargo test --release -p pitter --test measure -- --ignored --nocapture --test-threads 1   # throughput, key delay, cost per pane vs tmux
packaging/macos/make-app.sh                                  # target/release/Patter.app with pitter and the man pages
mandoc -T lint -W warning docs/patter.1 docs/pitter.1        # the man pages stay clean
xvfb-run -a -s "-screen 0 1600x1200x24" cargo run -p patter-render-miniquad --example check   # Linux: OpenGL vs soft renderer, every golden scene (a virtual display: no window on screen)
cargo clippy --target x86_64-unknown-linux-gnu -p patter-miniquad -p patter-platform -p patter-render-miniquad -p patter --all-targets -- -D warnings   # from macOS: lint the Linux-only code (the copy of miniquad, mq.rs, the GL renderer)
cargo run --release -p patter -- --stats                     # the terminal, with frame timings on stderr
cargo run --release -p patter-session --example flood -- /tmp/flood.txt   # MB/s from a PTY into a parsed terminal (a big file: see the example)
PATTER_SCREENSHOT=/tmp/s.ppm cargo run -p patter -- -e sh -c 'ls --color'   # final screen as an image, no need to look at the window
PATTER_SHOW=about PATTER_SCREENSHOT=/tmp/a.ppm cargo run -p patter -- -e sh -c 'sleep 0.7'   # the About window (or `help`) in that image
cargo run -p patter -- --version                              # the version and the build stamp
FONT_FUZZ_ITER=20000 cargo test --release -p patter-font --test fonts   # damaged fonts, longer
cargo +nightly fuzz run font -- -max_len=400000              # in crates/patter-font/fuzz; seed corpus/font from tests/fonts
cargo run --release -p patter-vtreplay -- --bench --synthetic ascii --synthetic sgr tests/corpus/*.bin
cargo run -p patter-vtreplay -- --stats tests/corpus/vim.bin   # final screen + ignored sequences
BLESS=1 cargo test -p patter-vt --test corpus                # rewrite tests/corpus/*.snap (then LOOK at them)
FUZZ_SECS=1800 cargo test --profile fuzz -p patter-vt --test fuzz -- --ignored --nocapture   # release + overflow checks
FUZZ_SECS=120 cargo test --profile fuzz -p patter-vt --test fuzz_more -- --ignored   # split feeds, reflow text, readers
REP_CASES=30000 cargo test --release -p patter-vt --test csi rep_equals   # REP against literal printing
cargo check --target x86_64-unknown-linux-gnu --workspace --all-targets   # from macOS: the Linux code at least type-checks
RUSTFLAGS="-D warnings" cargo check -p patter -p patter-unicode -p patter-vt -p patter-pty -p patter-font -p patter-render -p patter-render-soft -p patter-keys -p patter-session -p patter-render-vt --target x86_64-pc-windows-gnu   # CI's Windows check
RUSTFLAGS="-D warnings" cargo check -p pitter --target x86_64-unknown-freebsd --target x86_64-unknown-netbsd --target x86_64-unknown-illumos   # CI's other-Unix check (rustup target add them first)
xvfb-run -a cargo test -p patter-platform -- --nocapture   # Linux: PRIMARY and CLIPBOARD between two clients (skip without a display)
xvfb-run -a -s "-screen 0 1600x1200x24" cargo test -p patter-miniquad -p patter-render-miniquad --no-fail-fast   # Linux: every window and OpenGL test of the copy and the renderer (some forty: the clipboard, keys, focus, GL state; one window per test file)
xvfb-run -a -s "-screen 0 1600x1200x24 -extension GLX" cargo run -p patter-render-miniquad --example check   # Linux: the same check with the window on EGL (an X server without GLX)
xvfb-run -a cargo test -p patter-miniquad --test wake         # Linux: a waiting event loop woken from another thread, idle in between (opens a window: skips without a display)
xvfb-run -a cargo test -p patter-miniquad --test title        # Linux: the title changed while the window is open (needs xwininfo)
xvfb-run -a cargo test -p patter-miniquad --test input        # Linux: focus and the keypad, driven over a second X connection (needs xwininfo)
xvfb-run -a cargo test -p patter-miniquad --test texture      # Linux: a texture made after another was deleted holds its own pixels (a GL context under Xvfb)
cargo test -p patter-miniquad --lib -- linux_wayland           # Linux: the Wayland backend against a compositor played over a socket pair (no display needed)
cargo test -p patter-miniquad --test wayland                   # Linux: a window on a headless sway the test starts, driven with wtype, wl-copy, wl-paste, swaymsg (skips without sway)
xvfb-run -a cargo test -p patter-miniquad --test compose       # Linux: a dead key then e is é on X11
cargo +nightly fuzz run advance -- -max_len=4096             # in crates/patter-vt/fuzz; seed corpus/advance from tests/corpus
```

Variables some tests and the program read: `PATTER_BLOCKING=1` or `0` (the
event loop on Linux waits for events and wakes, or draws every vsync; the
default is to wait, D-105 and D-120), `FUZZ_SEED`, `REFLOW_RUNS`,
`CACHE_FUZZ_STEPS`, `MORX_FUZZ_ITER` (longer or repeatable runs of the
tests that name them), `KEY_GAP_MS` (pitter's `measure`).

## Rules

- **Rust:** edition 2024, toolchain pinned in `rust-toolchain.toml` (1.100),
  MSRV 1.96 (D-25: the release from about six months back, moved up as time
  passes unless a feature needs more; CI's MSRV step names
  `dtolnay/rust-toolchain`'s branch by commit, so moving the MSRV moves
  that hash too: decisions, "CI's actions by commit"). `rustfmt.toml`: width 120.
- **Dependencies:** as few as possible; `PLAN.md` section 12 is the complete
  allowed list (miniquad there is now the copy in the tree, D-102: change
  it like any other crate of patter's, with a test, and say in
  `tf-updates.md` when an M-n item is closed). A new runtime dependency
  needs a numbered entry in `design/decisions.md` and Steve's agreement. Dev-dependencies that are
  test oracles (`vte`, `unicode-width`, `unicode-segmentation`) are pinned
  with `=`; `png` (golden images) is `0.17`.
- **`unsafe`:** forbidden (`#![forbid(unsafe_code)]`) everywhere but four
  crates: `patter-pty`, `patter-platform` and `patter-render-metal`, each
  block there with a `// SAFETY:` comment (enforced with
  `#![deny(clippy::undocumented_unsafe_blocks)]`), and `patter-miniquad`,
  the same since its review, except that an `unsafe fn`'s body there is
  not a block of its own (D-122). A system call another
  crate needs (pitter's included) gets a safe function in `patter-pty`.
  (Tools may use it for test harnesses, e.g. the counting allocator in
  `tools/vtreplay/tests`.)
- **`no_std`:** `patter-unicode`, `patter-vt`, `patter-font`,
  `patter-render` and `patter-render-soft` are `#![no_std]` + `alloc`
  (`patter-font` with its `std` feature off). The thumbv7em build above
  keeps that honest. The other crates use `std`.
- **Tests:** every fix comes with a test that fails without it. Anything a user
  sees gets a screen-snapshot test (core) or a golden image (rendering), and you
  look at the result. Expected snapshots are written by hand from the spec, not
  blessed from the output.
  A test that times something runs on CI's shared machines too, in a
  debug build, often twice as slow as here or worse: give a limit ten
  times the local debug time, set it apart from what the bug costs by as
  much, or ask for what a slow machine cannot fake (the fastest quarter
  of the keys, not the median). Exact speed is the benches' job.
- **Assets:** only fonts with an open licence, with the licence next to them
  (`tests/fonts/README.md` records where each came from). Never give a
  modified DejaVu font a name containing "Bitstream" or "Vera"; modified OFL
  fonts get a new name (no reserved font names).
- **Generated files:** `patter-unicode/src/tables.rs` and
  `patter-unicode/tests/data/GraphemeBreakTest.txt` come from `tools/ucdgen`;
  never edit them by hand.
- **Documents stay current:** this file, `design/codebase-guide.md`,
  `design/decisions.md`, `design/escape-sequences.md`, the user manual
  `docs/manual.md` (every option, setting, shortcut and gesture a user can
  rely on), the man pages `docs/patter.1` and `docs/pitter.1`, `README.md`,
  `try-me.md`, `tf-updates.md`, and for pitter `design/multiplexer-plan.md`
  and `design/multiplexer-notes.md`. When the code departs
  from `PLAN.md`, add a numbered entry to `design/decisions.md` saying why.
- **Commits:** small, described by what changed and why. End the message with
  the `Co-Authored-By` line the session gives you.
- **Version:** `version` in `crates/patter/Cargo.toml` is patter's and
  that in `crates/pitter/Cargo.toml` is pitter's (the library crates keep
  the workspace's). Every commit that changes a program bumps its version,
  in the same commit: the patch number for a fix or a small change, the
  minor number for a feature or anything bigger (D-82; Steve: "patch bumps
  for small things and minor for bigger stuff"). A change in a library
  both use bumps both. A commit of documents only leaves them. After
  editing the line run `cargo check -p patter -p pitter` so `Cargo.lock`
  follows, and commit both.
- **Reviews:** independent reviewers in their own git worktrees write
  failing tests and do not fix; the findings are verified, fixed with those
  tests, and recorded in a "Review" section of `design/decisions.md` with a
  "Later" list for what is left. Remove the worktrees and their branches
  afterwards.

## The things that bite

1. **Wide characters are two cells** (`WIDE` + `WIDE_SPACER`). Anything that
   overwrites, erases, inserts or deletes part of a pair must clear both halves:
   call `State::split_wide_around(row, a, b)` before touching `[a, b)`. The fuzz
   test checks the pairing invariant after every step.
2. **Every row mutation goes through `RowMut::cells_mut()` or
   `RowMut::cells_mut_to(end)`** (or `truncate`). They bump the row's `seq`
   (damage and renderer caches depend on it) and grow the row in its
   screen's store (D-127): a row holds only the cells written to it, and
   past its length every cell is `Cell::DEFAULT`, so the ASCII fast path
   writes only the character there. `cells_mut_to(end)` promises that
   nothing at or after `end` becomes non-default: break that and stale
   colors show up in printed text. Read cells with `Row::cell(col)`, not by
   indexing `Row::cells()` up to the width: a row may be shorter.
3. **Clusters and extras live in the row**, not globally: a cell's cluster
   handle or `extra` index only means something in its own row. Never copy a
   cell between rows without re-interning: `Row::put_from(col, src, cell)`
   does it (reflow uses it).
4. **Any non-print action ends the current grapheme cluster**
   (`State::break_cluster`); SGR does not. A combining mark after a cursor move
   is dropped, not attached to whatever is under the cursor.
5. **Between `fork` and `execve`** (`patter-pty/src/unix.rs`, `child`) only
   async-signal-safe calls: no allocation, no locks, no Rust I/O. Prepare
   everything before the fork.
6. **On macOS a child cannot finish exiting while its terminal output is
   unread.** Whoever waits for a child must keep reading (`Pty::wait` docs).
7. **Glyph slots die when the atlas is cleared.** `Fonts::generation()` is
   bumped whenever the atlas fills up and is emptied; every `GlyphSlot` taken
   before is invalid. The frame builder rebuilds the frame once if that happens
   mid-build; anything else that keeps slots must check the generation.
8. **The software renderer is the specification** of how instances look
   (decoration patterns phased on the absolute x, gamma, blending). A GPU
   backend must reproduce `patter-render-soft` exactly: run the checks
   (Metal: a test; OpenGL: the `check` example) after any shader change.
9. **The ASCII fast path** (`State::print_ascii`) skips segmentation and width
   lookups. Anything it cannot handle (charsets, insert mode, a pending Prepend)
   must fall back to `State::print`.
10. **The window's back buffer is not kept**: every `App::draw` draws the
   whole window (`redraw_last()` when nothing changed). Draws happen after
   events and on wakes, and on X11 and Wayland only then: their loops wait
   (D-105, D-120), so whatever changes the picture without an event (a
   timer, an animation, output) must wake it (`Waker`), or the window
   shows the old frame until the pointer moves. A wake is a byte on a pipe
   the loop waits on (`patter-miniquad`'s `native/wake.rs`), emptied
   first in a turn (`wake::drain`) and never later, or a wake that came
   while the turn ran is lost. On Wayland a
   frame is shown only when the compositor asks for one (D-119): never
   let EGL wait (swap interval 0), or a hidden window hears nothing.
   macOS wakes through a run-loop source.
   AppKit calls back into the view while the application runs (setting the
   window size resizes the view at once): `macos.rs` queues those events
   (`post`); never call the `App` from a view method directly.
11. **Key and text events arrive in a different order** on X11 (text first)
   than on macOS and Wayland (key first). `patter-platform` reorders X11's
   so the key always comes first. `App::event` returns whether the app used
   a key; the platform then drops its text (and on macOS keeps it from
   input methods). Never drop text in the app: input methods send text with
   no key (D-53).
12. **OpenGL gives a deleted object's name to the next one**, and the
   copy's GL layer keeps a cache of what is bound (`graphics/gl/cache.rs`).
   Whatever deletes a GL object must take its name out of that cache
   (`GlCache::forget_texture`), or the next object with the name is never
   bound and its pixels go elsewhere (upstream's `delete_texture` did not:
   D-110; the renderer kept every texture for good until then).
    A selection on X11 is a conversation with another program that may
   be stopped, gone or hostile (D-114): a read waits a bounded time, takes
   a bounded amount, and takes only its own events from the queue
   (`XCheckTypedWindowEvent`), never `XNextEvent` in a loop of its own.
   X errors are ignored for the whole process (D-115): check what a
   request returned, not that the process is still there.
13. **Turbo Ferret's `Ui` is single-threaded and not re-entrant from its
   own handlers.** Listeners only queue `UiEvent`s; the app acts after the
   UI call returned (`app/ui.rs` `handle_ui_events`). A popup's key answer
   has three outcomes (`Popups::key`: terminal's / used / the UI's with its
   text to follow): reporting a key "used" makes the platform drop its
   text, which once made the search bar untypeable.
14. **Bytes for the terminal come from the program only.** Never feed the
   parser from the main thread (`Terminal::advance` with made-up bytes): it
   may be in the middle of the program's sequence. Act on the terminal
   directly (`clear_scrollback`, `reset`). And never write the program's
   own bytes back to it in a reply: build replies from state.
15. **What the user's click or paste hands to the system or the shell is
   checked first**: links through `links::target` (a file link may be a
   program), pastes through `encode_paste` (control characters end a
   bracketed paste early).
16. **pitter's server is one thread that holds every session.** Nothing a
   client, a pane's program or a configuration file says may panic it or
   make it allocate without bound: sizes from a peer are cut
   (`client_size`), frame writes are clipped to the frame
   (`Frame::cell_mut` does not check), what waits for a client that is
   behind is bounded (`Client::store`, one bell), and a file is read again
   on reload, so a mistake in it is a reported problem, never an `expect`.
17. **A read from the outer terminal can end anywhere.** `Decoder::flush`
   decides only a lone ESC (or ESC and one character); a sequence or a
   character cut by a read waits for its end. Never drop the head of a
   sequence: the tail is then typed into the pane's program. Only after
   a long silence (1 s; a paste 5 s) is the end taken as lost
   (`Decoder::give_up`, D-132), so a lost end never swallows typing; and
   `ESC ]`, `ESC P` start a string only as a reply does (a digit, `>`,
   `!`), else they are Alt+] and Alt+P.
18. **What pitter writes to the outer terminal is cleaned where it is
   written** (titles, program names, link addresses and ids: no C0 or C1
   control, by character, not by byte), and the first frame resets the
   modes that would misplace it (the renderer's full draw). Line wrapping
   is off while attached; the client's `TEARDOWN` turns it on again, and
   runs on every way out (a drop guard: SIGTERM, SIGHUP, the end of
   input).
19. **pitter's socket is bound under a lock** (`<socket>.lock`, held while
   the server lives): look, remove and bind without it let two servers
   started at once orphan one another. Only a socket is ever removed.
