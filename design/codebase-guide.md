# patter: codebase guide

How the code works, how to change it, and what bites. Covers what exists
(M0 to M9 and the multiplexer: P0 to P7, D-93, D-94): `patter-unicode`,
`patter-vt`, `patter-pty`, the `shim` example, `patter-font`,
`patter-render`, `patter-render-soft`, `patter-platform`,
`patter-miniquad`, `patter-render-metal`, `patter-render-miniquad`,
`patter-render-vt`,
`patter-keys`, `patter-session`, the `patter` application, `patter-mux`,
the `pitter` binary, `tools/ucdgen`, `tools/vtreplay`. The architecture of the whole terminal is `PLAN.md`
section 2. What patter needs from Turbo Ferret, and what is still to fix
in its copy of miniquad, is in `tf-updates.md`.

## patter-unicode

`no_std`, no dependencies, `#![forbid(unsafe_code)]`.

- **`src/tables.rs` is generated** by `tools/ucdgen` (never edit it). Every code
  point maps to one of ~30 *property combinations*, packed in a `u16`:
  width class (2 bits), Grapheme_Cluster_Break (4), Extended_Pictographic,
  Emoji, Emoji_Presentation (1 each), InCB (2). The layout is in
  `tools/ucdgen/src/main.rs` and `src/lib.rs` (constants `GCB_SHIFT` etc.;
  they must agree). The lookup is three levels: `ROOT[cp >> 9]` → mid block,
  `MID[.. | (cp >> 4) & 31]` → leaf block, `LEAF[.. | cp & 15]` → combination
  index, `PROPS[index]`. The generator tries block sizes and keeps the smallest
  (14.8 KB).
- **Hangul syllables** (U+AC00..U+D7A3) are stored as LV; `props()` derives LVT
  (`(cp - 0xAC00) % 28 != 0`). The generator checks the data agrees.
- **`props(c)`** returns everything from one lookup; `width`, `grapheme_break`,
  etc. are conveniences. `width` has an ASCII shortcut.
- **`GraphemeSegmenter`** is incremental UAX #29: `feed(c)` returns true if `c`
  starts a cluster. State: previous GCB, regional-indicator parity (GB12/13),
  `ExtPict Extend* ZWJ` tracking (GB11), Indic conjunct state (GB9c).
  `set_after_printable_ascii()` sets the state any printable ASCII character
  leaves, for the core's fast path (a unit test proves it equals feeding).

**Recipe: new Unicode version.** Change `VERSION` in `tools/ucdgen/src/main.rs`,
run `cargo run -p patter-ucdgen -- --fetch --update-hashes`, paste the printed
hashes into `FILES`, run again, review the diff of `tables.rs`, update the
pinned oracle versions in `crates/patter-unicode/Cargo.toml` to ones with the
same Unicode version, run the tests (exceptions in `tests/width.rs` that no
longer differ make the test fail; remove them), record it in
`design/decisions.md`.

**Recipe: a width rule.** Change `width_class` in `tools/ucdgen/src/main.rs`,
regenerate, and list any new difference from `unicode-width` in
`crates/patter-unicode/tests/width.rs` with its reason.

## patter-vt

`no_std` + `alloc`, depends only on `patter-unicode`, `#![forbid(unsafe_code)]`.

### Modules

| File | What |
|---|---|
| `parser.rs` | The DEC state machine (`Parser`, `Params`, `Perform`, `Limits`). Public: usable without the terminal |
| `cell.rs` | `Cell` (16 bytes, 16-aligned), `Color`, `Attrs`, `CellChar`, `UnderlineStyle` |
| `row.rs` | `Line` (a row's place in the store, `wrapped`, `seq`, `RowId`, marks, the side table: clusters, `CellExtra`); `Row` (a view to read: the cells and the line); `RowMut` (a view to change: every change of cells goes through it) |
| `store.rs` | `Cells` (D-127): a screen's cells in chunks, each row holding what was written to it; growth in place at the head, moves, freeing |
| `screen.rs` | `Screen`: scrollback and visible rows in one `VecDeque<Line>`, with the screen's `Cells`; `Scrollback` (a view) |
| `reflow.rs` | Reflow on resize (D-69): logical lines re-wrapped at a new width, positions carried along (`Point`) |
| `term.rs` | `Terminal` (public API), `State` (all emulation state and operations), `Handler` (the `Perform` impl: dispatch of every sequence), `Host`, `TermOptions` |
| `modes.rs` | `Modes`, `CursorView`, `Damage`, `BitSet` |
| `palette.rs` | `Palette`, `Rgb`, X11 color-spec parsing |
| `input.rs` | `encode_key`, `encode_kitty_key`, `encode_mouse`, `encode_paste`, `encode_focus`, `encode_passthrough` (mode 7288: a chord as `CSI u` with every modifier, D-91) |
| `input/decode.rs` | The way back, for a program that is itself a terminal (pitter): `Decoder::feed` turns bytes into `Input` (keys, mouse, paste pieces of at most 1 MiB, focus, and replies to queries whole); incremental (a string cut by reads is looked through from where the last read stopped, `scanned`); a lone ESC (or ESC and one character) waits for `flush` (the caller's short timeout: `pending`), and nothing else does: a sequence or a character cut by a read is completed by the next, and a control sequence over the limit is swallowed to its final byte, never typed. What is `held` for an end that never comes is given up after a long silence (`give_up`: the caller's timer, pitter's 1 s, a paste 5 s; D-132). `ESC ]`, `ESC P`, `ESC _` start a string only as replies do (`starts_reply`); `ESC ^`, `ESC X` never: else they are Alt and the key. Typed characters are `Key::Char` as typed (`'A'`), kitty reports the key's own (`'a'` with Shift). `CSI 1;m R` is a cursor report, never F3 |
| `selection.rs` | `Selection` (D-57): anchors by `RowId`, resolved to absolute lines (`Terminal::line`/`find_row`); words, lines, blocks; the copy text; `still_valid` |
| `search.rs` | `row_chars`: the one place cells become text (spacers and wrap padding skipped, clusters whole): search, links and selection copy read through it (seam 6). `Search` (D-90, seam 7): matches kept per logical line keyed by its rows' `(RowId, seq)`, rescanning only lines that changed, matched as read (KMP a character at a time, the last needle's positions kept, never the line whole) and only a line's newest `limit` kept; the current match held by its row. `find_all`: a one-shot |
| `links.rs` | `link_at` (an OSC 8 link, else a URL in the text around a cell); `text_links` (every plain-text URL on some lines, for pitter's OSC 8; one pass over each run of URL characters: a screen of `http://http://...` was quadratic). A URL in text is at most `URL_MAX` (4096) characters |
| `debug.rs` | `snapshot` (the test format), `scrollback_text` |

### Data flow

`Terminal::advance(bytes, host)` builds a `Handler { st, host }` and runs
`Parser::advance`. The parser calls `print_ascii` for runs of printable ASCII
(found eight bytes at a time), `print` for other characters (complete UTF-8
sequences are decoded in one step), `execute` for C0,
and `csi_dispatch` / `esc_dispatch` / `osc_dispatch` / `dcs_dispatch` /
`title_dispatch` with complete sequences. `Handler` matches on
`(intermediates, final)` and calls `State` methods. Replies go straight to
`host.write_to_pty` (the app queues them; `PLAN.md` 5.1).

### State

- **Two screens** (`primary`, `alt`), selected by `modes.alt_screen`. The cursor,
  scroll region, tab stops, modes and palette are terminal-wide (xterm); each
  screen has its own saved cursor (`saved_primary`, `saved_alt`). The alternate
  screen's scrollback has limit 0.
- **Rows are lines in one deque** (`Screen::lines`: scrollback, then the
  visible rows). Scrolling the whole screen up pushes a new line at the
  back: the top row becomes scrollback where it is, nothing is copied. A
  partial scroll region swaps lines inside the region. Rows keep their
  `RowId` when they move; new or cleared-for-reuse rows get a new one.
- **Cells live in the screen's store** (`store.rs`, D-127), not in the
  rows: a `Line` names where its cells are (chunk, start, length,
  capacity). A row holds the cells written to it, no more; past its length
  every cell is `Cell::DEFAULT`. Output streams into the row at the head of
  the newest chunk, which grows in place (`Cells::grow_in_place`, inlined
  into `RowMut::cells_mut_to`); a row written away from the head moves
  there once, with room for the full width. A chunk (16 Ki cells, two
  screenfuls at least) is given back when no row holds cells in it;
  visible rows left in old chunks are moved on when a chunk starts
  (`Screen::unpin`), so a status line does not keep the scrollback's
  oldest chunk. A chunk also counts its dead cells (freed away from the
  head; growth at the head leaves the count alone), and while the chunks
  hold more than twice what their rows need, the rows of old chunks less
  than half used move to the head too, the scrollback's included
  (`Cells::sparse`, D-156: one row kept a whole chunk of dead cells
  alive); `Terminal::advance` ends with that check, for a screen that
  never scrolls. Cells past where a chunk is written are made empty about
  a row ahead of the writing (`AHEAD`: a bigger block at a time stalled
  the processor on stores to memory not in its caches).
- **Recycling:** when scrollback is full, the evicted oldest line gives its
  cells back and is reused as the new bottom row (its side table kept), and
  a free chunk's buffer is kept for the next, so steady-state output
  allocates nothing (`tools/vtreplay/tests/no_alloc.rs`).
- **Erasing to the end of a row shortens it** (`RowMut::truncate`); an
  emptied row keeps its room (giving it back made `less` move rows on
  every redraw). `Terminal::check_rows` checks the store's bookkeeping
  (the fuzz tests call it after every step); `Terminal::stored_cells`
  tells what it holds.
- **The pen** (`Cursor::pen`): fg, bg, SGR attributes and a `CellExtra`
  (underline color, hyperlink). Writing a cell with a non-empty extra interns
  it in the row (`Row::intern_extra`). The OSC 8 links alive in a terminal
  take at most `LINK_BUDGET` (32 MiB, `LinkBudget` in `term.rs`, D-141):
  weak references, the dead counted out when the budget looks spent; past
  it text prints without its link.
- **Pending wrap:** after writing the last column, the cursor stays there with
  `wrap_pending` (only if autowrap is on). The next printable character first
  wraps: `State::wrap` marks the row `wrapped`, does IND and CR. Every cursor
  motion clears it, but not HT and CHT at the last column (xterm: `abcd`,
  a tab and `X` in four columns keep the `d`); DECSC saves it.

### Printing

- `State::print(c)`: DEC graphics translation, then the segmenter. If `c`
  continues the cluster, `attach` appends it to the cell in `last` (widening
  the cell if the width rules say so, D-16, D-76: emoji sequences are two
  cells); otherwise a new cell of width 1
  or 2 is written by `put_cell` (wrap, insert mode, wide in the last column,
  then the cell and its spacer). Zero-width code points with nothing to attach
  to are dropped.
- `State::print_ascii(bytes)`: the fast path. Per row segment: one pen
  extra lookup, one wide-pair check at the edges, a tight loop writing cells,
  one cursor update. With a default pen, cells past the row's length get
  only their character stored (they come in as `Cell::DEFAULT`), which is
  most of `cat`. Falls back to `print` for charsets, insert mode, or a
  pending Prepend code point.
- `last` is the cell of the current cluster; `break_cluster()` (any action but
  print and SGR) clears it and resets the segmenter.

### Resize and reflow (D-69)

`State::resize` reflows the primary screen and places it again on any size
change (`reflow_primary`); the alternate screen gets st's resize (truncate
or pad, rows off the top to keep the cursor row). `reflow::reflow` takes the
rows (scrollback then grid, cut after the last text or cursor) and the
positions to carry (`Point`: the cursor if the primary screen is active, its
saved cursor), joins soft wraps into logical lines, drops `WRAP_PAD` cells,
trims trailing blanks into a fill color, and wraps again; a one-row line
that fits is resized in place (keeps its `RowId`). A wrapped row is read up
to the old width, its last row up to its last cell that is not blank, and
the new rows are built in the same store (D-127). A long line is read one
old row at a time (a buffer of one row) and each old row's cells given
back as soon as it is placed, so the new rows take its chunks: never a
copy of the whole line (D-141; a line as long as the scrollback took
+452 MB to resize). Placement
(`reflow_primary`, D-101): the grid starts at the row it started at (carried
through the reflow as a `Point`), so a cleared screen stays cleared; a
cursor on the bottom row stays there (rows come back when lines above it
join again); a taller window brings back the rows it gained; and the grid
moves down only as far as the cursor needs to stay on it (rows below the
cursor that no longer fit are dropped). Behind the alternate screen the end
of the text is held instead of a cursor. Earlier rows go to scrollback
(within its limit).

### Damage

`take_damage` compares each visible row's `(RowId, seq)` with the previous
call and returns those rows; `damage_all` (resize, screen switch, palette,
reverse video, RIS) and a changed display offset return everything. Cursor
damage compares the `CursorView`. Nothing else needs to mark damage, but every
row change must bump `seq` (it does if it goes through `cells_mut*` or `touch`).

### Recipes

**A new CSI sequence.** Add an arm in `Handler::csi_dispatch` matching
`(intermediates, final)` (private markers are the first intermediate), call
into `State`, write a snapshot test in `tests/csi.rs` (expected output written
by hand from the spec), add a row to `design/escape-sequences.md`.

**A new DEC mode.** Add the field to `Modes` (`modes.rs`), set it in
`Handler::set_dec_modes`, report it in `Handler::mode_state` (DECRQM), test in
`tests/modes.rs` including the DECRQM case.

**A new OSC.** Add an arm in `Handler::osc_dispatch` (the number is parsed;
`rest` is everything after the first `;`). Replies use the query's terminator
(`term`). Test in `tests/sgr_osc_dcs.rs`.

**Anything touching cells.** Call `State::split_wide_around(row, a, b)` before
overwriting `[a, b)` (or splitting at `a == b`), then mutate through
`cells_mut_to(b)` (or `cells_mut()`); erasing to the end of what the row
holds is `truncate(a)` (the row gets shorter). Add a case to
`tests/wide_and_graphemes.rs` for each half of a wide character.

### Tests

- `tests/common/mod.rs`: `snap(input, cols, rows)`, `replies(input)`, `check`
  (diff on mismatch; expected blocks may be indented), `Rec` (a recording `Host`).
- Snapshot format (`debug::snapshot`): `|...|` rows, `·` empty, `›` spacer, a
  trailing `\` for a soft-wrapped row, then `cursor col,row visible|hidden shape
  [pending]`, then `attrs  rR cA-B ...` runs of non-default attributes.
- `tests/fuzz.rs`: random bytes biased towards real sequences, resizes,
  scrollback moves, with invariant checks after every step. Quick in
  `cargo test`; `long_fuzz` is `#[ignore]`d (`FUZZ_SECS`, `FUZZ_SEED`).
- `tests/fuzz_more.rs` (all `#[ignore]`d, `FUZZ_SECS` each): more
  invariants and the readers (search, links, selection) on random screens;
  a stream fed whole, in chunks and byte by byte gives the same result;
  every resize keeps the text and the cursor's place. Run them after
  touching the parser, printing, scrolling or reflow.
- `tests/input_decode.rs`: decoding against the encoders: every key,
  modifier, mouse event and mode they have, decoded and encoded again, is
  the same bytes; split feeds decode alike; `fuzz_decoder` is `#[ignore]`d
  (`FUZZ_SECS`).
- `rep_equals_printing_in_every_mode` (`tests/csi.rs`): REP against
  literal printing on random setups (`REP_CASES` for a long run).
- `tests/parser_diff.rs`: normalised action streams against `vte`; each
  intentional difference is handled in one place (D-17).
- `tests/corpus.rs`: replays `tests/corpus/*.bin` at 80×24 and compares with
  `*.snap` (for full-screen programs, the screen just before they leave the
  alternate screen). `BLESS=1` rewrites; look at the result.

## patter-pty

One of the four crates with `unsafe` (with `patter-platform`,
`patter-render-metal` and `patter-miniquad`). In the first three every
block has a `// SAFETY:` comment, enforced by
`clippy::undocumented_unsafe_blocks`; `patter-miniquad` is, until its
review, the one without (D-102). `src/lib.rs` is the public,
platform-neutral API; `src/unix.rs` the implementation; `src/unsupported.rs`
compiles on other targets and fails `spawn` with `Unsupported` (ConPTY later).
`unix.rs` builds on macOS, Linux, FreeBSD, NetBSD and illumos (CI checks
the last three, D-131): what differs among them is named once for what it
is (`errno_location`, `IUTF8`, `peer_uid`), not branched where used. Add
a system's difference the same way.

`Pty::spawn`:

1. In the parent, before anything else: the environment (inherited, minus
   what describes the terminal patter was started from: `STALE_VARS`,
   `STALE_PREFIXES` (`LINES`, `TMUX`, `WINDOWID`, `ITERM_*`, ...), plus
   `TERM` (default `xterm-256color`), `COLORTERM`,
   `TERM_PROGRAM(_VERSION)`, plus `PtyConfig::env`), the program's path (a
   `PATH` search; we call `execve`, not `execvp`, because the child may not
   allocate), argv (with `-name` as `argv[0]` for a login shell), envp and the
   working directory as C strings.
2. `posix_openpt` + `grantpt` + `unlockpt`; the slave name (`ptsname_r` on
   Linux, `ptsname` under a lock elsewhere); the slave opened with `O_NOCTTY`;
   `IUTF8` set on it (Backspace erases a character, not a byte, in lines
   the terminal driver reads); the size set with `TIOCSWINSZ`. All descriptors close-on-exec (atomically
   where the platform allows) and moved above 2 (`above_stdio`): a parent
   running with stdin or stderr closed would otherwise get them at 0..=2,
   where the child's `dup2`s clobber them.
3. A close-on-exec pipe for exec errors; all signals blocked; `fork`; the
   parent restores its mask. The child (`child()`):
   `setsid`, `TIOCSCTTY` on the slave (its controlling terminal), `dup2` to
   0/1/2, closes everything else (`close_range` on glibc, else a loop),
   resets all signal dispositions, then unblocks everything (Rust ignores
   SIGPIPE, and an ignored signal survives exec; blocking around `fork`
   keeps the parent's handlers from running in the child), `chdir` (failure
   ignored), `execve`. On failure it writes errno to the pipe and
   `_exit(127)`s.
4. The parent reads the pipe: nothing means exec succeeded; four bytes are the
   errno, returned as the error (after reaping the child).

`Poller` (`poller.rs`, D-130): descriptors watched for reading and
writing under a token, waited on together, level-triggered; kqueue on
macOS and the BSDs (`EV_RECEIPT` to see each change's error), epoll on
Linux, `poll` over what is registered elsewhere. A hang-up is readable
and may be writable. Forget a descriptor before closing it, and one that
stays readable for good (a pipe whose writer closed) once seen. Never
give it `/dev/tty` on macOS: kqueue (and `poll`) do not report that alias
device there (asciinema and others hit it); PTY masters and pipes, which
is all patter gives it, work. macOS 11 is the floor (`Info.plist`,
manual section 8). The BSDs have kqueue too (FreeBSD's, which macOS
took); illumos and Solaris have neither it nor epoll and get `poll` over
what is registered (event ports would be their equal).

Readers and writers are `try_clone`s of the master (`File`s). A reader waits
with `poll` on the master and on two pipes. The wake pipe's write end the
`Pty` owns: dropping the `Pty` closes it and every reader returns
end-of-output, even if the child ignores SIGHUP and keeps the terminal
open. The exit pipe's write end is closed when the child exits, by one
thread watching every child of the process (`exits.rs`, D-128: a `kqueue`
on macOS, `pidfd`s in one `poll` on Linux, a thread per child elsewhere;
never reaping, and no `SIGCHLD` handler; an exit is taken for its own
watch, by the watch's number in the event or by the pidfd, never by a
pid that may be reused; a start that failed is tried again by the next
child): once the
child has exited and nothing is left to read (30 ms of grace), readers
return end-of-output too (D-80: on Linux a job the shell left behind keeps
the terminal open, and the window would stay). The reader also turns
Linux's `EIO` at the end into EOF and tolerates a non-blocking master
(`PtyWriter::set_nonblocking`, for queued pastes; the flag is shared by all
handles). For a program that serves many terminals from one thread
(`patter-session`'s I/O thread), `Pty::port` gives a non-blocking handle
(`PtyPort`: `read`, `write`, and its three descriptors: the master, the
wake pipe, the exit pipe), and `patter_pty::poll` with `PollFd` waits on
any of them safely. `child_exited` uses `waitpid(WNOHANG)`; `wait` blocks in `waitpid`
without holding the status lock (so `child_exited` on the UI thread never
waits for it) and a condvar hands the status to the other side if they race. `has_foreground_process` compares the terminal's foreground
process group (`tcgetpgrp`) with the child's pid (the child is a session and
group leader). `foreground_cwd`: `/proc/<pid>/cwd` on Linux, `proc_pidinfo` on
macOS. `Drop` sends SIGHUP to the child's group (the master may still be open
through a reader) and reaps it on a thread.

**macOS:** a process cannot finish exiting while output it wrote to the
terminal is unread; `wait` blocks until someone reads. The tests keep a
draining thread (`drain` in `tests/pty.rs`).

Tests (`tests/pty.rs`) run real children. Descriptor leaks are checked by
having the child exec the test binary itself (`fd_probe_helper`), which lists
its descriptors with `fcntl`: shells and `ls` open their own descriptors and
cannot be used for that.

**The other side of a terminal** (for pitter, `lib.rs` behind
`cfg(unix)`): `RawMode::enter_stdin` (`cfmakeraw`, restored with
`TCSADRAIN` on drop), `stdin_size`, `on_sigwinch` (the same self-pipe as
`on_sigusr1`: `on_signal` takes the signal and its slot, one handler
`signal_to_pipe` serves both), `uid`, `new_session` (`setsid`: the server
loses the terminal it was started from), `peer_uid` (`SO_PEERCRED` on
Linux, `getpeereid` elsewhere). `PITTER` is among `STALE_VARS`: pitter
sets it again for its own panes.

## The shim (`crates/patter-vt/examples/shim`)

`run.rs` is the runner, `main.rs` the command line; `tests/shim.rs` includes
`run.rs` with `#[path]`. A reader thread sends the PTY output over a channel;
the main thread advances the `Terminal` (its `Host` writes replies such as DA
and DSR straight back to the program, which matters: vim and neovim wait for
them) and runs the steps: `Send`, `Sleep`, `WaitFor(text)` (until
`debug::screen_text` contains it, or the timeout), `Resize`, `Dump`. After the
steps it reads until the program closes the terminal, then waits for the exit
status. Dumps are `debug::snapshot` or `debug::ansi`.

The shim tests compare our own scripts' screens exactly, vim's text with a
checked-in snapshot (`tests/shim/*.snap`; attributes differ between vim
versions), and less by properties (where the prompt lands differs between less
versions). Missing programs skip with a note.

## patter-font

`no_std` + `alloc`; the `std` feature (default) adds `FontData::load` and
`discovery`, and with them `patter-pty` for `MappedFile`: a font file is
mapped, never read whole (D-139; on Linux only one this process cannot
write, D-157: a mapping there shows a file rewritten in place, and SIGBUS
past a new end), and every face of a collection shares
the one mapping (`FontData::map`, `parse_shared` over Turbo Ferret's
`SharedBytes`). Depends on `turbo-ferret` (its `math`, for floats without libm)
and `turbo-ferret-ttf` (parsing TrueType and CFF fonts and any face of a
`.ttc`, their OS/2, post and name tables, rasterizing outlines), pinned by
git revision in the root `Cargo.toml`.

| File | What |
|---|---|
| `lib.rs` | `FontData` (one parsed face, with its OS/2, post and names), `Fallback` (a face, or a `LazyFace` loaded when first needed), `FontConfig`, `CellMetrics`, `Fonts` (faces, resolution, the glyph cache, rasterization), `compute_metrics` |
| `atlas.rs` | `Atlas`: square pages, shelf packing, 1 px padding, dirty rectangles (`take_updates`) |
| `color.rs` | Color emoji: `wants_emoji` (which text asks for emoji presentation), `resample` (integer box filter on premultiplied RGBA) |
| `seq.rs` | Emoji sequences: `ligature(font, face, cluster)` through `GSUB` ligature lookups or `morx` state machines (types 4, 2, 1); raw table access (`table`, `u16_at`, `coverage`) |
| `shape.rs` | Ligatures for code (D-149): `Shaper` (a face's `calt`, `liga`, `clig` lookups for `latn`, else `DFLT`, as HarfBuzz for Latin text (D-162); every subtable of a lookup, the budgets bounding the work; each with a digest of the glyphs it may start at), `shape` (lookup types 1, 2, 4, 5, 6, 7 over a run, in lookup order; `GDEF` classes for the lookup flags), `per_cell` (the glyphs back onto the cells they came from), `Shaped` |
| `boxdraw.rs` | U+2500..U+259F, braille, Powerline, drawn to the cell size |
| `discovery.rs` (`std`) | `FontIndex`: scan font directories, one `Entry` per face (path and face index), cache in `fonts.idx` (its first line names the format: a new number makes old indexes stale); `read_file` lists one file's faces from one mapping, `best_style` picks among them |

**Metrics** (`compute_metrics`): cell width = advance of `0` (or the widest
ASCII advance for a proportional font) rounded, plus `cell_width_adjust`;
height = ascent + descent + line gap (typo metrics if `USE_TYPO_METRICS`,
else hhea) × `line_height`, rounded up; the baseline sits at the ascent plus
half the extra height. Underline from `post`, strikeout from `OS/2`, at least
1 px, kept inside the cell.

**Faces:** `faces` holds the style faces that exist (`style_faces` of
them), then the fallbacks loaded so far; `fallback` is the chain in order,
each slot loaded (an index into `faces`), lazy or failed. `styles[s]` says
which face draws style `s` and whether to synthesize bold (the outline drawn
twice, shifted by max(1, px/14)) or oblique (sheared 12° about the
baseline). `resolve(c, style, emoji)` tries the styled face, then each
fallback in order (with synthesized styles), loading a lazy one when the
lookup reaches it (`fallback_face`); misses draw the styled face's
`.notdef` box. Color fonts (no outlines) are tried first for emoji and last
for text (see "Color glyphs" below). CFF outlines
arrive as cubics (`Sink::cubic_to`).

**Glyphs:** `glyph_char(c, style, span)` and `glyph_cluster(text, style,
span)` return a `GlyphSlot` (atlas page and position, size, offset from the
cell's top-left), rasterizing on a miss. ASCII at span 1 has a fixed table;
everything else a `BTreeMap` keyed by the text, style and span. A glyph wider
than its cells is scaled down to fit (never up); fallback and wide glyphs are
centred. A cluster's parts (`parts`: ZWJ and variation selectors have none) are
laid out with a pen: spacing glyphs one after another, a zero-advance mark
at the pen, a mark with an advance (monospace fonts) at its base's origin;
the run is centred and fitted into its cells (D-68).
Procedural characters bypass the fonts (`boxdraw::draw`).

**Ligatures** (D-149, `shape.rs`; what is and is not there:
`decisions.md`, "Ligatures: where they stand"): coding fonts draw `->` as pieces, one
glyph per character (a blank, then a wide glyph drawing back over it), so
the grid never changes; only some cells draw another glyph of the same
face. `ligature_char(c, style)` says whether a character may take part (the
style's own face draws it; not a blank, box drawing or an emoji).
`ligatures(word, style, space_before, space_after, out)` shapes a word with
the spaces beside it as context and says what each cell draws
(`Shaped::Same`, `Glyph(id)`, or `Nothing` under a ligature drawn from an
earlier cell); words are cached by text and context (`words`, capped at
`CACHE_CAP`). A piece (`glyph_id`) is drawn stretched by the cell's width
over its advance (D-162): pieces are made for cells of the font's advance,
and cells are that rounded plus `cell_width_adjust`, so unstretched they
did not join. Each run glyph carries the first cell it came from and how
many (`Glyph::cell`, `span`): a ligature (type 4) covers its components'
cells; a multiple substitution keeps its source's; `per_cell` maps a group
of glyphs back only if it is one glyph or one per cell, else the word stays
plain (Fira Code turns one dash into three glyphs). Lookups are applied as
HarfBuzz does (each over the whole run, first subtable that applies wins,
nested lookups at matched positions), bounded: eight levels, a budget of
steps per word, 64 glyphs a rule. `glyph_id(g, style)` rasterizes a piece
like any glyph of the face (`GlyphKey::Id`, same cache). The test is
HarfBuzz itself: `tests/data/make-ligatures.py` writes what HarfBuzz makes
of 118 words in seven font files of `fonts/`, cell by cell, and
`tests/ligatures.rs` must agree with every one.

**Color glyphs** (D-66): `rasterize` asks `wants_emoji` about the key's
text; `resolve(c, style, emoji)` then looks in the color fallbacks first
(emoji) or last (text). A part from a color font goes to `rasterize_color`:
Turbo Ferret's `color_glyph` at the em size, scaled to fit the cells, into
`color_atlas` (RGBA8, pages numbered from `COLOR_PAGE_BASE`), with
`GlyphSlot::color` set. Every renderer draws coverage glyphs, then color
glyphs. For a cluster, `seq::ligature` first finds the sequence's own glyph
in the same font (D-67); a glyph without an image falls back to
`resolve_outline` (outline fonts only).

`resolve`'s last step: text no other font has is taken from a color font
that is loaded already; an emoji or pictograph that is text by default (🛠)
loads the color font for it (a Nerd icon never does: the emoji font is
188 MB). The three caches (`cache`, `clusters`, `resolved`) are capped at
`CACHE_CAP` entries: glyphs that draw nothing take no atlas room, so the
atlas filling up never drops them.

**Atlas full:** everything (both atlases) is cleared and `generation`
bumped (see the traps in CLAUDE.md). Pages are 1024² by default, at most
four of each kind (R8 coverage, RGBA8 color).

**Box drawing** (`boxdraw.rs`): each line character has four arm weights
(none, light, heavy, double) in `ARMS`. Strokes are whole-pixel rectangles at
`(n - t) / 2` across the cell, so they are identical in every cell and join;
arms reach into the perpendicular structure; double-double joins stop each
stroke at the inner or outer line (corners, tees, crosses). Arcs leave at
least one pixel of straight stroke at the edges. A test checks every pair of
characters that meet, at ten cell sizes.

**Recipe: a new procedural character.** Add it to `is_procedural` and `draw`;
if it has straight arms, give it an `ARMS` entry so the join test covers it;
look at `box_drawing_spaced.png`.

## patter-render

`no_std`. Types (`lib.rs`): `Frame` (borrowed instance slices plus atlas pages
to create and regions to upload), `BgInstance` (cell runs, flags to extend
into the padding at the right edge and bottom), `GlyphInstance` (20 bytes),
`RectInstance` (decorations and non-block cursors, with a pattern style), the
`Renderer` trait, `render()` which drives a backend for one frame, and
`WindowRenderer` (what the app needs beyond `Renderer` from the GPU
backends: `redraw_last`, the visual bell, offscreen drawing, `info`).
`ui.rs`: `UiLayer` (Turbo Ferret's `Renderer`, recording into a
`UiFrame`: bitmap ops, `UiQuad`s with their clip, batches per bitmap) and
the specification helpers `ui_texel`, `mul255`, `blend_over` (D-61); every
backend implements `Renderer::ui_bitmap` and draws `Frame::ui` last.

The builder (`builder.rs`):

1. A `Key` of everything that changes all rows (the terminal,
   `Terminal::instance`: row ids are a terminal's own; font generation,
   metrics, palette, reverse video, options, columns); if it differs,
   every row cache is dropped.
2. Row caches follow their rows: the previous frame's caches are looked up by
   `RowId`, so after a scroll only new rows are built. Unclaimed caches are
   reused as buffers. A cache is good while its row's `seq` is the same;
   with ligatures on (`FrameOptions::ligatures`, D-149) its key also holds
   the cursor's column when the cursor is on a character that may take
   part (the word under it is drawn plain), so a cursor moving along a
   word rebuilds that row only; `shape_row` shapes the row's words (runs
   of one style) into the builder's scratch before `build_row` draws
   them.
3. `build_row` resolves colors (bold-is-bright, inverse, dim, hidden, reverse
   video), merges background runs, looks up glyphs, and merges decorations
   (underline styles and colors from the cell's extra, strike, overline).
   Positions are row-relative; copying a cached row patches y and the row
   number.
4. Overlays (selection, search, the current match, input method text, the
   cursor) are appended every frame. The block cursor is a background plus
   the cell's glyph again in the background color; unfocused it is hollow.
   Input method text (`Overlays::preedit`) replaces the cursor: default
   colors, underlined, shifted left to fit the row and cut if wider.
   The status line (`Overlays::status`, a `StatusLine`: where a hovered
   link leads) is drawn first, over the top or bottom row in inverse
   colors, cut with `…`; link underlines and the cursor under it are left
   out, and it never ends in the middle of a wide character.
   Overlays that replace what is under them blank it first: `clear_cells`
   empties the row's glyphs whose middle lies in the area and cuts its
   decorations around it (`row_starts` says where each display row's
   instances are).
5. If the atlas was cleared during the build, everything is rebuilt once
   with eviction off (`Fonts::set_evict(false)`), so the retry never
   empties the atlas again: if that one screen does not fit the emptied
   atlas, `Fonts` grows it as far as the screen needs (up to
   `MAX_GROWN_PAGES`). It is not grown just because it was cleared: most
   clears are for glyphs long scrolled away, and growing at each took the
   atlas to four times its limit (`tests/atlas_limit.rs`).
6. New atlas pages and dirty regions come from `Fonts`.

`examples/bench_frame.rs` measures a full-damage frame, a one-row change and a
scroll at 300×80.

## patter-render-soft

The CPU `Renderer`: backgrounds (filling the padding where flagged), glyphs
(R8 coverage through a gamma table, blended over the destination; RGBA pages
premultiplied), decorations (`rect_covers` defines the patterns). It is the
reference for GPU backends. `tests/golden.rs` renders the scenes of
`tests/golden/scenes.rs` (shared with the GPU check through `include!`) with
the test fonts at 16 px (DejaVu Sans Mono regular and bold, the CJK subset as
fallback) and compares exactly with `tests/golden/*.png`; on a mismatch it
writes the new image to the temp directory and names it. `BLESS=1` rewrites
the goldens; look at every one (scale them up to review: `sips -z` on macOS).
A new scene: add it to `scenes()` and a `check("name")` call in a test (a
test fails if a scene has no test or an image no scene).

## patter-platform

`lib.rs`: `Platform` (what the app asks of the window), `App` (what the
window calls: `event`, `draw`), `PlatformEvent`, `KeyCode` and `Mods`
(re-exported from `patter-keys`),
`Clipboard`, `Waker`, `Gpu` (the drawing context the window comes with:
`Gl` or `Metal`), `WindowConfig`, and `run()`, which starts the backend of
the system it was built for (macOS has one, AppKit with Metal: the
miniquad fallback there was removed, D-104):

- **`macos.rs`** (macOS, D-52): an AppKit window and a `PatterView`
  (an `NSView` subclass defined with objc2's `define_class!`) backed by a
  `CAMetalLayer`, handed to the app as `Gpu::Metal(MetalSurface)`; the
  layer's drawable size follows the view in `resized()`. `NSApplication`
  runs the loop. Events go through `post()`: one at a time to the app, and
  anything AppKit sends while the app is running (it calls back into the
  view when the app sets the window size) waits in a queue until the app
  returns; nothing is delivered before the app exists. After an event a draw
  is requested (`request_draw`, coalesced): wakes from any thread and draw
  requests signal a `CFRunLoopSource` scheduled in the common modes, so they
  are handled during live resize and menu tracking too. A resize draws at
  once. The run-loop source does not always draw at once: with a display
  link (macOS 14+) a draw within a refresh of the last one waits for the
  next refresh (`draw_now`, D-55). A delegate object is both the
  application's and the window's delegate: Cmd+Q and the close button
  become `QuitRequested` (the app calls `quit`, which stops the loop),
  becoming or resigning key is `Focus`, and occlusion sets
  `MetalSurface::visible` (the renderer skips drawing a hidden window).
  Live resize sets `MetalSurface::live_resize`. The menu has Hide, Hide
  Others, Quit and Minimize; Control chords bypass AppKit's key equivalents
  and reach the terminal. Key codes are `kVK_*` (US positions, as miniquad
  mapped them). Keys (D-53): `key()` posts the `Key` and, if the app did
  not use it, hands the event to `interpretKeyEvents`; the view's
  `NSTextInputClient` methods turn what AppKit decides into `Text`
  (`insertText:`, `unmarkText`) and `Preedit` (`setMarkedText:`). While
  text is marked, keys skip the app (and if the text system hands such a
  key back as a command, `unoffered` delivers it to the app then).
  Terminating (Cmd+Q, log out) answers "now" once the app has quit. Wheel
  deltas are converted to notches here (and in `mq.rs`), so the app never
  needs to know the backend. `firstRectForCharacterRange:` returns
  the cursor cell the app gave `set_ime_area`. The pasteboard is
  `NSPasteboard`, in process.
- **`mq.rs`** (X11 and Wayland; compiled on Linux only): `run()`
  drives an `App` from miniquad's `EventHandler` (patter's copy,
  `patter-miniquad` below); key codes become `KeyCode`
  (printable keys as their unshifted character: miniquad's key codes are X11
  keysyms); text events drop control characters (`is_function_key_char`,
  shared with `macos.rs`, which needs its private-use range);
  X11's text is held back until its key event
  (D-47), and the text of a key the app used is dropped (D-53); the
  copy's focus event is passed on, on X11 and Wayland (D-108; it resets
  the tracked modifiers); a keypad key arrives named by what it does now
  (`KpDigit` while it types, Home and the arrows with Num Lock off,
  D-109); an input method's composition and text (Wayland's
  text-input v3, D-154: `ime_preedit_event`, `ime_commit_event`) become
  `Preedit` and `Text`, the text sent whatever the key before it did (it
  comes with no key); `set_ime_area` is the copy's, a rectangle; quit
  requests are cancelled and passed to the app. Mouse events get the
  modifiers tracked from key events (`held`). The loop waits for events
  and wakes on X11 and on Wayland (`WAITS_BY_DEFAULT`, D-105 and D-120;
  `WindowConfig::blocking`, from `PATTER_BLOCKING`, overrides it), and
  the `Waker` is `miniquad::window::schedule_update`, which takes no lock
  and needs no window (D-105). On X11 the clipboard's
  primary selection is `x11_primary.rs` (D-59): a second X connection on a
  thread of its own that owns PRIMARY and asks its owner, with libX11
  loaded by `dlopen`. Each read asks for an answer in a property of its
  own (eight in turn), so a late answer to a read given up is never the
  next one's; selections past one request (192 KiB) are sent and read in
  pieces (INCR, D-142).

## patter-miniquad

patter's own copy of miniquad 0.4.11 (D-102), cut down to X11 and Wayland
with OpenGL: the window, the events and the GL layer that `mq.rs` and
`patter-render-miniquad` use. The library is still named `miniquad`, so
`miniquad::` in patter's code reads as before. The crate is empty on every
system but Linux (`#![cfg(target_os = "linux")]` in `lib.rs`); Android,
iOS, wasm, Windows and macOS are removed. `VENDORED.md` next to the
manifest says where the code came from and what its first commit holds;
the licences (MIT OR Apache-2.0) are beside it. The only dependency is
`libc`.

| File (`src/`) | What |
|---|---|
| `lib.rs` | `window::*` (size, scale, `schedule_update`, the clipboard, quit, the cursor: calls on the one window) and `start(conf, f)`, which opens the window and runs the loop |
| `conf.rs` | `Conf`: title, size, `blocking_event_loop`, the Linux choices (X11 or Wayland first, GLX or EGL) |
| `event.rs` | `EventHandler` (what the window calls), `KeyCode`, `KeyMods`, `MouseButton` |
| `graphics.rs`, `graphics/gl.rs` | The OpenGL layer: `RenderingBackend` and `GlContext` (textures, buffers, shaders, pipelines, passes), with the binding cache in `graphics/gl/cache.rs` |
| `native.rs` | What the two window backends share: `NativeDisplayData`, the request channel, the `Clipboard` trait |
| `native/linux_x11.rs`, `native/linux_x11/` | The X11 backend: the loop, libX11 and GLX bindings, key codes, the clipboard (D-114; no drag and drop, D-116; no libXi, D-107) |
| `native/linux_wayland.rs`, `native/linux_wayland/` | The Wayland backend: libwayland and xkbcommon bindings, xdg-shell, decorations, the clipboard (D-118), the loop and its frames (`plan`, D-119); its unit tests are a compositor played over a socket pair |
| `native/compose.rs` | Dead keys and the Compose key for both backends, on xkbcommon's compose tables (D-121) |
| `native/wake.rs` | Waking the loop from any thread (patter's, not upstream's, D-105): a pipe the loops wait on next to the window system's connection, and the flag `schedule_update` sets |
| `native/egl.rs` | EGL (Wayland, and X11 when asked) |
| `native/gl.rs` | The GL bindings, loaded by name at start |
| `native/module.rs` | Loads the system's libraries with `dlopen` (`declare_module!`), so one binary serves X11 and Wayland and links to neither |
| `../tests/wake.rs` | Beside `src/`: opens a window whose loop waits; another thread counts the frames of an idle second (none) and of its wakes, then wakes it from four threads at once and orders the quit. Needs an X server, skips without `DISPLAY`: `xvfb-run -a cargo test -p patter-miniquad --test wake` |
| `../tests/wayland.rs` | A headless sway that the test starts itself, and a window on it driven with `wtype`, `wl-copy`, `wl-paste` and `swaymsg`: keys, compose, both clipboards, scales, an odd size, the close while hidden; each loop in a child process. Skips without sway (CI installs it) |
| `../tests/x11/` | The X11 tests' second connection to the server (libX11 by `dlopen`): selections, properties, client messages, key events, a stand-in window manager |

What differs from the rest of the workspace:

- **Lints:** none allowed but `unsafe_op_in_unsafe_fn` (below):
  upstream's own are gone, and a public `unsafe fn` has a `# Safety`
  section. Do not start a list of allowed lints again.
- **`unsafe`:** every block has its `// SAFETY:` comment, and
  `clippy::undocumented_unsafe_blocks` is denied, as in the other crates
  with `unsafe`. Unlike them, `unsafe_op_in_unsafe_fn` is allowed: an
  `unsafe fn`'s body works under the function's contract (D-122). The
  Wayland protocol tables are plain statics; keep them so. A new
  protocol's tables go in `native/linux_wayland/extensions/` through
  `wayland_interface!`, written from its XML and added to the test that
  pins them (`the_extension_tables_say_what_the_protocols_say`). Every
  event points at `NO_TYPES` (its arguments' interfaces, none named):
  libwayland reads that table for an event's object argument, and a null
  one crashed on text-input's `enter` (D-154). An event that makes an
  object (`n`) would need its interface named there instead.
- **Tests on a real compositor** (`tests/wayland.rs`, sway): what no
  installed tool does, the test does over the wire itself
  (`tests/wire/mod.rs`, no libwayland): a virtual pointer's wheel, an
  input method. Its first new id is 2, ids go up by one.
- **Doctests are off** (`doctest = false` in `Cargo.toml`): upstream's
  examples in doc comments open a window.

Changes so far: the X11 clipboard's text was a `static mut`; it is behind
a lock (`linux_x11/clipboard.rs`). And the loop can be woken from any
thread (D-105, which closed tf-updates.md M-1 and M-9): with
`blocking_event_loop` the X11 and Wayland loops wait on the window
system's connection and on a pipe (`native/wake.rs`), and
`window::schedule_update()` sets a flag and writes a byte to it, with no
lock and no window needed, so it is safe before the window exists and
after it is gone. The loops take the display's lock with `lock()`
(upstream's `try_lock().unwrap()` panicked when a wake held it). A waiting
loop draws when its turn handled events, when an update was asked for, and
for the first frame (`turn` in `linux_x11.rs`; upstream drew only when
asked); a turn with nothing to do waits and draws nothing. Requests to the
loop (`request` in `lib.rs`) and the quit flags wake it too. The pipe is
emptied first in a turn (`wake::drain`), before the quit flags, the
requests and the update flag are read, and never later: emptied after
them, it took the byte of a request that came in between, and the loop
slept on it (the fifth review).
`window::set_window_title` changes the title while the window is open
(D-106; upstream had no such call), cleaned by `title_text` (no control
characters, 1024 characters at most); `tests/title.rs` looks for the
window by its name with `xwininfo`. `EventHandler::window_focus_event`
tells of the keyboard focus when it changes (D-108; `Focus` in
`native.rs` keeps the last word, `x11_focus` leaves out a keyboard
grab's `FocusOut` and `FocusIn`); upstream's "minimized" and "restored"
events, which were these, are gone. A keypad key is named by what it does
now (`keypad_now` in `native.rs`, D-109: both backends look the key up
without modifiers for its place and with them for its keysym).
`tests/input.rs` checks both on X11 over a second connection to the
server (`tests/x11/mod.rs` loads libX11 by name: it gives and takes the
focus, grabs the keyboard, sends key events with and without Num Lock).
`delete_texture` takes the texture out of the binding cache (D-110;
`tests/texture.rs` draws with one texture, deletes it, makes another and
reads it back).

The review of the copy (D-111 to D-122) changed most of the rest; the
parts to know before changing the code:

- **Wayland's frames wait for the compositor in `poll`, never in EGL**
  (D-119). EGL's swap interval is 0; `before_swap` asks for a
  `wl_surface.frame` callback with each frame shown and sends a new
  buffer scale with the first buffer drawn at it; `plan` decides each
  turn whether to show a frame, draw one unseen (out of sight for
  `FRAME_STALL`), or wait, and for how long. Anything that makes
  `eglSwapBuffers` wait again brings back F12: a hidden window that
  hears nothing.
- **Nothing a compositor lacks is a panic.** Globals and devices are
  looked for before use; start-up is round trips (`meet_compositor`); the
  connection's end is `alive()`'s to tell, and ends the loop.
- **The clipboards are conversations with other programs** (D-114,
  D-118): bounded in time and size, and never a dispatch of the
  display's events from inside an application's call.
- **Keys:** both backends feed a press's keysym to `compose.rs` before
  it becomes text, and name AltGr as no key (D-117, D-121).

From macOS the crate is type-checked and linted with

```sh
cargo clippy --target x86_64-unknown-linux-gnu -p patter-miniquad -p patter-platform -p patter-render-miniquad -p patter --all-targets -- -D warnings
```

## patter-render-metal

`MetalRenderer` (macOS; the crate is empty elsewhere) implements `Renderer`
and `WindowRenderer` with Metal through `objc2-metal`. `new(MetalSurface)`
draws into the window's layer; `headless()` only offscreen (the check). The
shaders are MSL in `SHADERS`, compiled from source at start (about 2.5 ms;
the system caches the result). Each pipeline draws a four-vertex strip per
instance and reads the instance arrays as structs laid out like
`patter-render`'s `#[repr(C)]` types (const asserts check the sizes), so
there are no vertex descriptors. The fragment shaders work in integers from
`[[position]]` (pixel centers): glyph texels are `read()` at
`uv + (pixel − origin)`, coverage goes through the gamma table passed as 256
bytes, and `rect_fs` is `rect_covers` transcribed. Blending is
`(One, OneMinusSourceAlpha)` for everything blended, the visual bell
included (its color premultiplied on the CPU:
`patter_render::flash_premultiplied`, the specification the checks compare
with), as in GL.

Frames: `draw_grid` uploads instances into the next of three buffer sets
(`Slot`), after waiting for the last command buffer that read that set;
`end_frame` (and `redraw_last`) encode the last frame's draws into the next
drawable and present it. A hidden window gets no drawable (asking can block
for a second) but the data is still uploaded, so `redraw_last` is right
when it reappears. Atlas regions are written with `replaceRegion` (new
regions are never read by a frame in flight; replacing a page waits for the
GPU first). Offscreen targets are BGRA like the drawables; `read_offscreen`
swaps to RGBA.

`tests/check.rs` renders every golden scene (`tests/golden/check.rs`,
shared with the GL check) and requires identical pixels. During a live
resize (`MetalSurface::live_resize`) the layer presents with AppKit's
transaction: commit, wait until scheduled, then `present`. It needs a Metal
device, not a window, so it runs in `cargo test` on any Mac.

## patter-render-miniquad

`MiniquadRenderer` (Linux; the crate is empty elsewhere) implements
`Renderer` on the GL context of `patter-miniquad`: one unit
quad, three instanced pipelines (backgrounds, glyphs, decorations), one
instance buffer per atlas page (miniquad has no base-instance draw). The
shaders (GLSL 100, D-48) restate the soft renderer: cell geometry from the
same integers, coverage through the soft renderer's gamma table (a 256×1
texture from `patter_render::gamma_table`), premultiplied blending `(One,
OneMinusSrcAlpha)`, `rect_covers` in the decoration shader with divisions
that stay exact on a GPU (`tests/patterns.rs` checks the arithmetic). 16-bit attributes arrive unsigned (`s16()` restores
negative positions). Extras: `redraw_last()` re-issues the last frame's draws
from the buffers already on the GPU; `set_flash()` is the visual bell (the
background shader over the whole window, its color premultiplied and
blended as glyphs are, so the frame stays opaque); `set_offscreen()` and
`read_offscreen()` render into a texture for the check and screenshots.

`examples/check.rs` renders every golden scene with both renderers and
compares (`tests/golden/check.rs`). It needs a display, and a virtual one
will do, so no window appears on anyone's screen. Run it after any shader
change, on Linux:

```sh
xvfb-run -a -s "-screen 0 1600x1200x24" cargo run -p patter-render-miniquad --example check
```

Every scene must match with difference 0. It cannot run on macOS any more
(D-104); there the Linux code is only type-checked and linted (the clippy
command under `patter-miniquad` above).

## patter-render-vt

pitter's renderer: panes drawn into another terminal with escape
sequences (D-87). Depends on `patter-vt` and `patter-unicode` only.

- `Frame`: what one client sees, a grid of `VCell`s (text, wide/spacer,
  colors, SGR bits, underline color, link). `put_pane` copies a
  `Terminal`'s visible rows (its scrollback view, reverse video applied; a
  wide character cut by the rectangle's edge becomes a blank); `put_str`
  and `fill` draw the status row and dividers, and blank the other half
  of a wide character they cut (`split_pairs`). Keep wide pairs whole when
  writing cells by hand, and stay inside the frame: `cell_mut` does not
  check, and a write past a smaller client's frame once ended the server.
- `VtRenderer::render(frame, cursor, out)`: the bytes that turn what the
  client shows into `frame`. It keeps the last frame, the SGR state
  (`Pen`), the open link, where the outer cursor is and how it looks.
  Changed spans per row, joined across `GAP` (8) unchanged cells; a span
  reaching the row's blank tail ends with EL. Smallest SGR: only what
  turns on, from a reset when anything turns off. Mode 2026 around the
  frame if `Caps::sync`, else the cursor is hidden while drawing. The
  cursor's style (DECSCUSR) is kept apart from whether it is shown and
  sent only when it changes; a cursor not `styled` (its program chose no
  style, `CursorView::styled`) is the outer terminal's own (`CSI 0 q`).
  `invalidate` after a resize or anything else that wrote to the client:
  the next frame clears and draws everything, after putting right what
  the screen's last user may have left on and what would misplace the
  cells: G0 and ASCII, no insert mode, no origin mode, no scroll region, an
  open link closed, and autowrap off (`CSI ?7l`: every cell is placed, and
  a character the outer terminal draws wider than the frame has it cannot
  wrap into the next row or scroll the screen; pitter's client turns it on
  again in `TEARDOWN`).
- Links are written whole wherever they start again, so they are bounded:
  an address over `LINK_MAX` (2083 bytes) is left out, and past
  `LINK_BUDGET` (256 KiB of addresses in one frame) cells are drawn
  without their link and remembered so (`unlinked`), to get it in a later
  frame. An id is cut to `ID_MAX` characters.
- `Caps`: depth (`color::degrade`: nearest 256-color index, nearest of the
  16), underline styles and color, overline, links, sync, `same_widths`.
  `Caps::from_env(TERM, COLORTERM)` is the first guess;
  `Caps::refine(text)` corrects it from the terminal's XTVERSION answer
  (D-93), applied with `VtRenderer::set_caps`.
- Trap: the cursor position is forgotten after the last column (pending
  wrap) and, unless `same_widths`, after any cell that is not ASCII: the
  next cell is placed with CUP. That is what keeps a width disagreement to
  one cell (`a_width_disagreement_stays_local`).
- Trap: a pane's text never reaches the client as a control (U+FFFD), nor
  does a link's target.
- Tests (`tests/oracle.rs`): `patter-vt` is the outer terminal. For three
  capability sets, every frame shows exactly (degraded as the caps say),
  and a run of differences ends where one full draw does: the corpus
  replayed through a pane in chunks, random frames (wide, clusters,
  controls, links, every attribute), composed panes, exact bytes of small
  cases. `tests/edges.rs`: a terminal left in odd modes or with a link
  open, one that counts ambiguous characters wide (the last column, the
  last cell), half a wide character written over, two long links in
  alternate cells, random capabilities and resizes.

## patter-keys

No dependencies, no window system: what patter's window and pitter (on a
host with no display) both speak. `KeyCode`, `Mods`, `MouseButton` (the
platform layer re-exports them); `Chord` (`parse` of `ctrl+shift+c`,
`label` for menus); `shifted` (US layout); `lookup` and `shortcuts`, a
table of bindings generic over the program's action type; `Sequence` and
`SequenceMatcher`, chords one after the other (a leader key: `ctrl+a d`).
`capital`: a capital letter without Ctrl, Alt or Cmd is Shift and the small
letter, in `Chord::parse` (`"ctrl+a D"`), in the matcher and in pitter's
`chord_of`, so a binding written `D` matches `D` as a terminal types it
and `d` with Shift as the kitty protocol reports it.

## patter-session

What a terminal session needs besides a window, used by patter and by
pitter. No pixels, fonts or window system.

- `conf.rs`'s `Applied`: the lines of a file that applied, kept in each
  program's `Config` (equal whatever it holds); a reload (`reloaded`,
  `reload`) gives a line with a problem the value its key had, and says
  so (`KEPT`).
- `io.rs`: `SharedLock` (the terminal and `HostState`, which collects what
  `advance` reports: replies, title, bell, OSC 52, OSC 7); `start(&pty,
  shared, wake)` starts a terminal's I/O and returns its `Writer` (D-128).
  The I/O thread is Unix's and lives in `io/hub.rs`, reached through
  `hub::port`, `hub::add` and `hub::poke` (D-131); off Unix a stub there
  fails `port`. One thread for the whole process (`Hub`, `patter-io`) waits on every
  terminal in a `patter_pty::Poller` (kqueue, epoll: registered once, a
  wait costs what is ready; D-130): it reads into each one's `ReadQueue`
  (at most 1 MiB; a full queue is not watched for reading until its
  parser makes room), 64 KiB a turn at most, asking after each read
  whether more is there rather than reading until it would block (a macOS
  PTY holds about 1 KiB: see D-128), and writes what the `Writer` queued,
  in order, as the terminal takes it. Only a terminal that the wait
  reported, that is marked (`Link::mark`: input queued, room in its
  queue, its parser ended) or whose exit grace is due has a turn, and only
  then is what it waits for worked out again (`Served::wait_for`): idle
  panes cost a wake nothing. A marked terminal makes the next wait return
  at once (a parser that ended has no descriptor to report it).
  `Writer::send` writes at once from the caller's thread when nothing is
  queued before it (non-blocking, under the queue's lock so order holds;
  what the terminal does not take is queued for the hub): a key does not
  wait for the hub (D-130). A terminal ends when its `Pty` is dropped, its
  parser stops, its output ends, or 30 ms after its child exited with
  nothing more read. Each terminal has its own parser thread (takes up to
  64 KiB, lock, parse, unlock, hand replies to the `Writer`, wake): a
  flood in one pane never delays another's keys. `Writer::send` for
  input (never dropped), `send_reply` for answers to the program's
  queries, dropped while more than 1 MiB of replies waits: use it for
  anything a program can ask for in a loop. Pokes are a byte on a pipe
  while a flag is set; the I/O thread reads the pipe *then* clears the
  flag (the other order loses a poke), and looks at the marks after that.
  A descriptor leaves the `Poller` before it closes (`Served::forget`):
  epoll would report its file on under the old token. `FrameWaker` (coalesces wakes and
  paces them, D-43); `Timers` (a thread that wakes the main thread at
  deadlines). `examples/flood.rs` measures the path from a PTY to a
  parsed terminal.
- `keys.rs`: key and text events to actions or bytes (D-47); pure and unit
  tested. `Outcome::used` is what `Term::event` returns for a key: the
  platform drops a used key's text (D-53). `passthrough(key, mods)`: a
  chord as key pass-through sends it (P6, D-91: `CSI u`, every modifier,
  Cmd included; the core's `input::encode_passthrough`).
- `mouse.rs`: click counting (`Clicks`) and what a press does (`press`:
  report, select which kind, extend, paste the primary, nothing); pure.
- `gestures.rs` (P5, D-90): the mouse as a state machine in cells,
  `Gestures` per terminal: `press`, `release`, `motion`, `autoscroll`
  (a drag past an edge), `select_all`, `spans` (each frame; drops a
  selection whose rows changed), `text`. Each returns an `Outcome`: bytes
  for the program, paste the primary, a selection made (copy it),
  redraw, keep scrolling (call again after `AUTOSCROLL`). A `Pointer`
  with a `boundary` (patter, from pixels) selects to the nearer cell
  edge; without (pitter, cells only) the cell pressed and the one under
  the pointer are both in (`pressed`; a rectangle takes the smaller column
  to the larger, whichever corner was pressed; `set_selection`,
  `select_all` and `clear` forget `pressed`, so a Shift+click extends a
  selection made with keys from its own start). Shift takes the mouse back from a
  reporting program unless it set XTSHIFTESCAPE (`Modes::shift_escape`);
  patter's wheel and pointer shape follow the same rule.
- `conf.rs`: the configuration file format (a TOML subset; patter's and
  pitter's; every file it accepts is TOML: `toml_number` refuses `1.`,
  `.5`, `01`), `default_paths`, the `want_*` readers, `Report`.
- `terminfo.rs`: `TERM` detection and `--install-terminfo`.

## The application (`crates/patter`)

- `main.rs`: command line, configuration, fonts, the terminal and the child
  are all set up before the window opens (the child starts early); then
  `patter_platform::run` with an `app::Term`. The child's environment:
  `terminal_env`, `LANG` when none was inherited (`child_locale`), the app
  bundle's directory at the end of `PATH` when pitter is in it
  (`bundle_path`, D-92).
- `cli.rs`: `Cli` and `parse` (the options, each with its long form, and
  the `--help` text); `main.rs` acts on it.
- `build.rs` and `about.rs` (D-82): the build script stamps the commit
  (`+` if the sources differ from it), the profile, target, time and
  compiler, and the Turbo Ferret and miniquad versions into the program
  as `PATTER_*` environment variables; `about.rs` has them as constants,
  `line()` for `--version`, and the text of the About window
  (`about_text(&State)`: `Term::about_state` fills the window's part) and
  of the Help window (`help_text(&Config, mac)`: the keys as bound now).
  Both texts are columns made with spaces (the UI's font has one width)
  and pure: their tests read them line by line. The version is this
  crate's own (`Cargo.toml`), and the one programs are told too
  (`TermOptions::version` for XTVERSION and DA2, `TERM_PROGRAM_VERSION`).
- `links.rs`: what a click on a link does (D-78, D-161). `classify(uri,
  hostname)` is the URI alone, no file looked at: `Url` (http, https,
  mailto without `attach`), `Local(path)` or `Elsewhere`. `target`
  then looks at a local file (resolved; `reveal` when opening could run
  it: executable, alias, its own "Open with", not a listed type) and
  `as_clicked` asks `xdg-mime` on Linux. `Term::open_link` (`app/ui.rs`)
  opens a URL at once, and checks and opens a local file on a thread of
  its own (`patter_platform::open_path`): never on the main thread, a
  hung mount would freeze the window. Add a scheme here, nowhere else.
  `describe(uri, hostname)` is the status line's words (D-81), from
  `classify` and `by_name` only: no file system, no program, at every
  hover. `Term` keeps it with the hovered link (`hover_status`, set in
  `update_hover`) and with the link the context menu was opened on
  (`menu_status`), each with the row it goes over (`status_on_top`).
- `app.rs`: `Term` handles events and draws. It holds the renderer as a
  `Box<dyn WindowRenderer>`, made by `renderer_for` from the window's `Gpu`
  (Metal on macOS, OpenGL with miniquad on Linux). `draw` takes host effects
  (title, bell, clipboard, end of output), applies a pending relayout (grid
  and PTY size, at most once per frame), decides whether synchronized output
  holds the screen (150 ms at most), works out the cursor blink phase, and
  either builds and renders a frame (damage, or something else changed) or
  redraws the last one. Font size changes and scale changes build a new
  `Fonts`. `Focus` sets the frame option and sends focus reports (1004);
  `Preedit` is kept and drawn as an overlay; after each frame built, the
  cursor cell goes to `Platform::set_ime_area` when it moved.
- `popups.rs`: Turbo Ferret's `Ui` (main thread only), its skin from the
  terminal's colors and the terminal's font (D-62; fallback fonts added by
  `cover` when UI text needs them, D-65), the context menu, the
  search bar and message windows; input returns whether the UI used it;
  results come back as `UiEvent`s (`take_events`). The UI draws with the
  terminal's parsed fonts, given to Turbo Ferret's backend (an
  `Rc<TtfBackend>` the `Popups` keep to add fallbacks to): no font file is
  loaded or copied for it (D-139). The menu's entries are `MenuEntry`s
  (the item, its shortcut's label, dimmed or not) made into Turbo
  Ferret's `StringItem`s (`shortcut`, `disabled`); Turbo Ferret keeps the
  menu in the window and gives it the focus, which it gives back when it
  closes (to the search bar, if it had it; D-140). Questions are
  `show_message_with` with patter's two buttons (`FIRST_BUTTON`,
  `SECOND_BUTTON`), fitted by Turbo Ferret's `fit_message`. About and Help
  are message windows too (`show_text`; `Dialog::is_text`): Turbo
  Ferret's message window scrolls by the scrolling keys, patter adds the
  wheel and Space (`scroll_text`) and "(scroll for more)" in the title,
  and About's second button is `UiEvent::CopyAbout`. The skin
  (`skin`) is made from the terminal's colors, scroll bars included. `app/ui.rs` is the
  terminal's side (a second `impl Term`): routing input to the popups first,
  building the menu (`menu_items`: what it offers; `menu_entries`: each
  with the key bound to its action now, `Config::shortcut`, and Copy
  dimmed without a selection; `menu_action` maps an entry to its action),
  menu actions (Clear Scrollback and Reset call
  `Terminal::clear_scrollback` / `reset`: never feed bytes to the parser
  from the main thread, it may be in the middle of the program's
  sequence), the search (overlays, stepping, scrolling), and the
  questions (close, paste, OSC 52 read, config problems, a link to
  another machine). A question a program can make appear (OSC 52 read)
  is not answered by keys (`Popups::key`). `draw` paints the UI each frame while it is `active` and
  rebuilds the frame then.
- `mouse.rs`: pointer to grid (`grid_pos`: cell, nearest boundary, rows
  outside for autoscroll); pure and unit tested (D-58). `app.rs` feeds
  it to `patter_session::gestures` (`pointer_at`; `mouse_down`/`up`/
  `move`, `autoscroll`) and acts on the outcome (`gesture`: bytes to the
  program, `paste`, `finish_selection`: primary, and clipboard with
  `copy_on_select`); links under the link modifier and `update_icon`
  stay here. The search bar's state is a `patter_vt::search::Search`
  (`app/ui.rs`). OSC 52 queries queued by the parser thread are
  answered in `host_effects`.
- `config.rs`: `Config` with defaults (the file format is
  `patter_session::conf`'s), keybindings (`action`, `bound`: without the
  removed ones, `shortcuts`), `DEFAULT_CONFIG` for
  `--print-default-config`. `Action::is_session` and `passes_through`:
  what key pass-through hands to the program (D-91; `Term::passes` asks
  only while the mode is set).
- Configuration reload (M9): the context menu, the `reload_config`
  action or SIGUSR1 (`handle_sigusr1` wakes the main thread) end in
  `Term::reload_config`: the file is read again, the terminal takes what
  can change (`Terminal::set_options`: everything but the scrollback
  size), fonts and the window follow (`reloaded_size`), problems are
  shown in a window.
- Prompt marks (OSC 133): a row's `RowMarks` (`Row::marks`);
  `Terminal::prompt_line` finds the next one from a line,
  `Term::jump_to_prompt` scrolls there.
- `fonts.rs`: faces from paths or family names (discovery's index is built
  only if a family name is used), styled faces from the regular face's own
  `.ttc` (`sibling`), the built-in defaults and fallbacks per platform (the
  fallbacks lazy, shared by every font size through a `OnceLock`: D-65),
  `pixel_size` (D-41).

### Recipes

- **A new action:** add it to `config::Action` and `Action::NAMES`, handle it
  in `Term::action`, and list it in `DEFAULT_CONFIG` (a test parses that
  file). If users should find it, give it a line in `about::help_text`
  (it shows once it has a key) and the manual's table. Decide whether it
  is the session's (`Action::is_session`: pitter does it to a pane under
  key pass-through) or the window's.
- **A new menu entry:** a `MenuItem` with its label and id (`popups.rs`),
  its place in `menu_items` and its action in `menu_action`, or its own
  arm in `Term::menu_choice` (`app/ui.rs`). The key shows by itself. The
  golden `ui_context_menu_whole` has the whole menu in 80×24: it must
  still fit (bless it and look).
- **Bumping the version** (every commit that changes the program, D-82):
  the `version` line in `crates/patter/Cargo.toml`, then `cargo check -p
  patter` so `Cargo.lock` follows; both go in the commit.
- **A new configuration key:** a field with its default in `Config`, a match
  arm in `Config::apply`, a commented line in `DEFAULT_CONFIG` with the
  default value (the test `default_file_matches_defaults` checks it).
- **A new reply to the program** (a report, a query's answer): build it
  from the terminal's state or from parsed values, never from the
  program's own bytes (an echo is typed into the shell: the XTGETTCAP
  bug), and send it with `Writer::send_reply`.
- **Debugging what the window shows without looking at it:**
  `PATTER_SCREENSHOT=/tmp/s.ppm patter -e sh -c '...'` writes the final screen
  (drawn offscreen by the real pipeline) when the child exits; `sips -s
  format png` converts it. For full-screen programs keep their screen after
  they exit (vim: `-c 'set t_ti= t_te='`). `PATTER_SHOW=about` (or `help`)
  opens that window at start, so the screenshot has it with the real
  renderer's and window's values.
- **Timings:** `patter --stats` prints frames, frame times and parse rate
  every second. `PATTER_BLOCKING=1|0` makes the event loop on X11 and
  Wayland wait for events and wakes (`1`) or draw every vsync (`0`); not
  set, both wait (D-105, D-120).
  `PATTER_BACKEND=x11|wayland` picks the Linux window system.

## patter-mux

pitter's server (the multiplexer plan; P4: sessions of windows of split
panes; P5: patter's selection, copy, find and links in a pane; P6: key
pass-through and nesting; D-93: colors, `include`, tmux's settings; D-94:
copy mode). `#![forbid(unsafe_code)]`; the syscalls are `patter-pty`'s.

- `proto.rs`: frames `u32 len | u8 type | payload`, little-endian, at most
  16 MiB; `Msg` (`Hello`, `Welcome`, `Refuse`, `Input`, `Resize`, `Detach`,
  `Output`, `Exit`, `Command`, `Reply`), encoded by hand. Unknown types are
  skipped and trailing bytes ignored (fields are only appended); `MAJOR`
  differs: refused. A list's count is checked against the bytes left
  before allocating.
- `paths.rs`: `$XDG_RUNTIME_DIR/pitter/<name>`, else
  `/tmp/pitter-<uid>/<name>`; `ensure_private_dir`/`check_private_dir`:
  a real directory (not a link), the user's, mode `& 077 == 0`.
- `pane.rs`: `Pane::spawn`: a `Pty`, a `Terminal` behind
  `patter-session`'s `SharedLock`, and its I/O (`io::start`: the
  shared I/O thread, a parser thread, the `Writer`), as patter has them. `queued` keeps a flood of output to one wake in the
  server's queue. `cwd()`: the foreground program's directory (new panes
  start there).
- `layout.rs`: a window's tree of splits, pure. A split keeps its divider
  as a fraction (1/65536ths), not cells, so resizing and resizing back
  restores the layout exactly; `part` rounds it to cells and clamps so
  each side keeps the **minimum of its whole subtree** (`min_size`; 2x1
  per pane, plus dividers). `layout(area)` gives `Placed`: each pane's
  `Rect` and the `Divider`s (with the path to their split and the split's
  area, for dragging). `neighbour` picks the pane across a divider that
  overlaps most. Property test: random splits, removals and resizes tile
  the area exactly, keep the minimums, and survive a resize and back.
- `model.rs`: the state machine of the plan's section 5, ids only:
  `Model` (sessions, `StatusPos`), `Session` (windows sorted by index,
  `current`, `last_window`, `size` = the active client's, status row
  included; names through `clean_session_name`: no `:` and no leading
  `%`, which name windows and panes in a target), `Window` (`index` from 1, lowest free; `layout`, `active`,
  `last`, `zoomed`). `sizes(sid)` is what every pane should be (a zoomed
  window's other panes are left out: they keep their size). Removing a
  pane picks the last active one, else the pane now where it was;
  removing a window picks the last window, else the next.
  `swap_window(sid, ±1)` exchanges the current window with its neighbour;
  with `renumber` (the `renumber_windows` setting) windows are numbered
  again from 1 when one closes (D-93).
- `command.rs`: `Command` (one enum, `parse` from `split_right`,
  `select-window 3`, `rename_window "a b"`), `DEFAULT_BINDINGS` and
  `CMD_BINDINGS` (keys with `leader` for the leader key), `Config`
  (`pitter.conf`: the leader is read first (one chord in one word: the
  bindings are written `leader x` and split at blanks), then the defaults
  are made with it, then the file's bindings appended; nothing a file
  says may panic, the server reads it again on reload; `include` reads other files
  at its place, `from_file_text` knowing the directory; D-93's
  `escape_time`, `term`, `terminal_colors` (`TerminalColors`),
  `renumber_windows` and `colors`), `want_term_color`, `load`,
  `DEFAULT_CONFIG`. A test reads every `docs/pitter-themes/*.conf` and
  wants no problem reported. patter's `config.rs` has a test holding its default
  keys against these (pitter's direct chords unbound in patter; the shared
  pane actions on the same chords).
- `copy.rs`: copy mode (D-94), pure: `CopyMode` holds a cursor (row by
  id, so it stays on its text while output scrolls), the view as it last
  left it (`hold` puts the view back on its rows when output scrolled the
  live screen, as tmux does; `in_view` moves the cursor into the view only
  when the user moved the view) and an anchor;
  `key` moves it with vi's keys and scrolls the view after it, and says
  what the server should do (`Outcome`: copy, leave, open the prompt);
  `selection` is the `Selection` from anchor to cursor, which the server
  hands to the pane's `Gestures` (`set_selection`), so it draws and
  copies like the mouse's. Keys reach it in `input_event` after the
  bindings did not match; the find prompt it opens (`Find::copy`) moves
  its cursor on Enter.
- `compose.rs`: `Colors` (`[colors]`, with the fall-backs: labels and
  messages to the status row, inactive panes to the panes) and
  `pane_colors` (a pane's default colors drawn as configured); what
  pitter draws itself into a `Frame`: dividers
  (`draw_dividers`: junctions from the four neighbours;
  `Colors::active_divider`, green by default, next to the active pane),
  the status row (`draw_status`: returns where each window's label is,
  for clicks; names are shortened to fit, down to `NAME_MIN`, then the
  windows around the current one are shown between `<` and `>`; the right
  end, a message or the keys so far, gets the room the windows leave and
  half the row at least), the find prompt (`draw_prompt`; the matches are drawn by
  the server in `Colors::find` and `Colors::find_current`), dots where a
  bigger client's rows are outside the session (`draw_outside`).
- `overlay.rs` (D-129), pure: what a client shows over its panes,
  `Overlay::Menu(Menu, pane)` or `Overlay::Pager(Pager)`; none in a
  terminal under 4 by 3 (`shown_in`: the server opens none there and
  closes one open before it would take a key unseen). `Menu`: items
  (`Item::Entry` with its label, keys, `Command`, `enabled`;
  `Item::Separator`), placed at the pointer (below it if it fits, else
  above, moved in from the right edge) or centred, scrolled in a short
  terminal; `key` and `mouse` return an `Outcome` (`Nothing`, `Redraw`,
  `Close`, `Run(cmd)`): keys move over enabled entries round the ends, a
  click or the right button let go on an entry runs it (not the release
  of the press that opened the menu: `opened_at`), a press outside
  closes. `Pager`: lines (`Line`, headings bold) wrapped at blanks to the
  box (`wrap`: a table row goes on under its second column, never right
  after its label), the whole terminal (Help) or a centred box as big as
  its text (About: any key closes it when it all fits); `less`'s keys and
  the wheel. Both draw with box characters in `Colors::menu`,
  `menu_selected`, `menu_border`; a capital arrives as Shift and the
  letter (`typed` makes it `G` again).
- `help.rs` (D-129), pure: what they say, from the `Config` in effect.
  `keys_of(cfg, cmd)`: the sequences that run `cmd` now (a later binding
  of the same keys wins; the leader's first, Cmd last);
  `sequence_label` (`Ctrl+A x`: a key after the leader as typed, Cmd for
  the logo key); `menu_items(cfg, MenuState)` (dims what cannot be done);
  `help_lines` (sections of commands with up to three keys each, groups
  written short by `group_keys`: `Ctrl+A arrows`, `Ctrl+A 1 to 9`; then
  the find prompt, copy mode, the mouse, the shell); `about_lines`
  (`About`: version, server, socket, counts, configuration, leader,
  `TERM`, this terminal and its XTVERSION answer).
- `keys.rs`: `chord_of` (a decoded key as a `patter-keys` chord; a symbol
  with Shift alone is its shifted character, so `%` matches however it
  came; a capital letter is the letter with Shift, `patter_keys::capital`), `key_input` (a chord as a key, to send the leader on),
  `encode_for_pane` (a decoded key as the pane's bytes: unchanged when
  both sides use the same encoding, else as patter would send it;
  releases only with kitty flag 2; Super never without the protocol).
- `server.rs`: `run` binds (`bind`: under a lock on `<socket>.lock` that
  the server holds while it lives, so of several servers started at once
  one binds; refused if one is running; only a socket is replaced, a
  dead server's), raises the limit on open descriptors (children keep
  the old one), an accept thread checks the peer's uid, SIGUSR1
  reloads, and one thread owns everything (`Server::run`: one `mpsc`
  queue of `Event`s, deadlines for the ESC wait, messages and frame
  pacing). The server owns the panes (`PaneEntry`: the pane, its title,
  its program's name), the clients and `Meta` per session (active client,
  last use, starting directory); the arrangement is the `Model`'s.
  - **After any change to the model, `changed(sid, before)`**: panes take
    `model.sizes`, focus in/out go to panes that asked (mode 1004; `before`
    may be a pane just closed, the one active now is still told), the
    session's clients are marked dirty. Forgetting it leaves a pane at a
    stale size.
  - What a peer says is not believed: sizes are cut to `MAX_COLS` by
    `MAX_ROWS` (`client_size`: a frame and every pane allocate their
    cells), names and titles are cleaned and cut, and `render` runs inside
    `caught`: a fault in drawing one client's terminal closes that client
    with the reason, not the server.
  - Keys: the client's `Decoder`; if the active pane's program set key
    pass-through (7288) and the pane is not toggled (`keys_outer`,
    `toggle_inner`), a chord bound here by itself goes to it as `CSI u`
    (`keys_inward`, `direct_binding`; not `toggle_inner`, not copy with a
    selection there). Else its `SequenceMatcher` over the bindings
    (indexes into `commands`: the matcher wants `Copy`; a single key bound
    to `none` is left out of the table, so it goes to the program), else
    copy mode's (`key_press` says whether pitter took the key; the keys it
    took are remembered in `Client::taken` and their releases dropped),
    else the active pane (`encode_for_pane`; a Cmd chord as `CSI u` only to a pane in
    7288; a scrolled-back pane returns to the live screen).
  - Commands: `run_command(client, Target { sid, pane }, cmd)`; keys
    target the active pane, the command line `-t` (`%N`, `name:N`,
    `name`) or the pane `PITTER` names. Only the commands that act
    through the active pane (focus moves, zoom, resize) make the named
    pane active first; the rest never move the focus.
  - Mouse (`mouse = true`): the status row takes presses only (it picks
    windows, not while the find prompt covers it; a release or a drag
    passing over it belongs to what was pressed); a press on a
    divider starts a drag (the window and its `Divider` kept in the
    client; motion calls `place_divider` while that window is current and
    the split is still there), elsewhere focuses the pane and keeps it as
    `mouse_pane` for the motion and release; the wheel is patter's rule
    (program, arrows on the alternate screen, scrollback). Presses,
    motion and releases go through the pane's `Gestures` (`pane_mouse`,
    in the pane's cells, `outside` when the drag left it); `gesture`
    acts on the outcome (bytes to the program, `selected`: OSC 52 to the
    client and `primary` for middle clicks, the client's `autoscroll`
    deadline). With `mouse = false` the active pane's program alone gets
    the mouse (`mouse_to`; what follows a press in the pane is reported at
    its edge when the pointer left it).
  - The find prompt is the client's (`Find`: the pane and a `Search`);
    while it is open every key goes to `find_key`.
  - The menu, the Help or About is the client's (`Client::overlay`,
    D-129): while one is open it takes every key, paste and mouse event
    (before the find prompt and the bindings) and acts on the `Outcome`
    in `overlay_outcome` (`Run` closes it, then `run_command` on the pane
    the menu was opened on, if still there, else the active one). A right
    press or Ctrl+left (`opens_menu`) opens the menu (`open_menu`, which
    places it at once with `Menu::fit` so the mouse finds its entries
    before the first frame) on the status row, and on a pane
    unless its program has the mouse (`reports_press`: the press policy,
    Shift taking it back); `menu`, `help`, `about` from a binding or the
    command line open them on the client that asked, else the session's
    active client. Drawn last in `render`, the cursor hidden; while the
    menu is open the outer mouse mode is 1003 (it follows the pointer),
    while a pager is, at least 1002 (the wheel), whatever `mouse` says.
    The XTVERSION answer is kept in `Client::said` for About.
  - Drawing (`render`): panes copied in (`put_pane`) with `overlays`
    (plain-text URLs as OSC 8 links when the client's terminal takes
    them, the pane's selection in reverse video, the find prompt's
    matches), then dividers, dots, the status row (per client: its own
    width, message, the leader waiting) or the find prompt in its place
    (with the cursor in it). The outer terminal's modes follow: mouse 1002 (1003 while a
    shown program wants all motion; the active pane's own mode with
    `mouse = false`), kitty flags = the active pane's `| 1` (so
    `ctrl+shift+d` is told from `ctrl+d`), XTSHIFTESCAPE 1 while pitter
    has the mouse (or the active pane asked), the title = the active
    pane's. `SETUP` sets 7288 (key pass-through) once and asks
    XTVERSION (`CSI > 0 q`: the answer refines the client's `Caps`,
    unless `terminal_colors` forces a depth); the client's `TEARDOWN`
    clears 7288 and XTSHIFTESCAPE.
  - What waits for a client that is behind is bounded: the setup bytes in
    `pending`, one `bell`, and `clips`, the last clipboard store of each
    kind (`Client::store`). `Output` goes out in pieces of `OUTPUT_PIECE`
    (a frame over the protocol's 16 MiB is a broken server to the client).
  - Pacing: a frame at once after a quiet spell or a client's input (the
    next `PROMPT_FRAMES`, so a key's echo never waits), then at most one
    per 16 ms (`Client::frame_due`, given the loop's `now`: a second
    `Instant::now()` makes a deadline the loop never reaches); none while more than 1 MiB waits for a client (skipping is safe:
    the renderer diffs against what it sent), `Drained` resumes.
  - Sizes: a session takes the size of its active client (the last to
    attach or type: S-4); when it leaves, another client of the session
    takes over.
  - A pane closes when its output ends (`SharedLock`'s `eof`, D-80
    through `patter-pty`), its window with its last pane, the session
    with its last window; the server ends with its last session (or 10 s
    after starting with none).
  - Trap: a closed client's `Out` goes to `closing` and the server waits
    (up to 2 s) for those writers before exiting; dropping it lost the last
    frame and the `Exit` (`the_last_session_ending_is_reported`).
  - Trap: input from the outer terminal is decoded, never forwarded raw;
    pastes go through `encode_paste` with sanitizing on, whatever the
    outer terminal did.

## pitter

The binary (`crates/pitter`, its own version). `main.rs`: options (`-S`,
`-L`, `-f`) before the command; without `-S` or `-L`, `PITTER`'s socket
(inside a pane: its own server), else `default`. `new` (also the default;
`-d` sends a `new-session` command instead of attaching), `attach`,
`ls`, `kill-server`, `has-session` (aliases: `new-session`,
`attach-session`, `a`, `list-sessions`, `kill` for `kill-session`; and
`--version`, `--help`, `--print-default-config`, `--commands`,
`--install-terminfo` end at once), and every other word as a command
for the server (checked with `Command::parse` first, `list-windows` and
`list-panes` as they are), with `-t %pane` added from `PITTER` when run
inside a pane of that server. `-S` and `-f` are made absolute first (the
server works in `/`). The hidden `__server` is what a client
starts (`pitter -S path [-f file] __server`, with no descriptor of the
client's: `patter_pty::keep_no_descriptors` marks every one from 3 up
close-on-exec in the child before it runs, D-163; the server calls
`new_session` and `chdir("/")`). `client.rs`: `connect` (starts the server when given a
`Start`, reading its stderr only until it answers, so a failure is
reported and a later write never blocks), `command`, `attach` (standard
input must be a terminal, checked before the hello that would make a
session; raw mode, a stdin thread, SIGWINCH, the socket to stdout, then
`TEARDOWN` whatever the server set: from a drop guard (`Restore`), and
SIGTERM, SIGHUP (`patter_pty::on_end`) or the end of input shut the
socket so the loop ends and the guard runs). The client refuses to attach to its own server from inside a
pane (`PITTER`: socket, server pid, session, pane).

Tests (`tests/`): `common/mod.rs` is the harness (pitter on a pty feeding
a `patter-vt` terminal; a private socket directory and an empty
`pitter.conf` per test, never the user's); `session.rs` P3's acceptance;
`multiplex.rs` P4's, with screens written by hand (`wait_screen`);
`interface.rs` P5's (mouse reports sent as the outer terminal's bytes;
clipboard stores, reverse video, colours and links read from its cells);
`nesting.rs` P6's (keys as patter sends them under 7288; a program in a
pane shows what it got through `od -c`; a real pitter inside a pitter);
`settings.rs` D-93's (colors, `include`, the settings from tmux);
`copy_mode.rs` D-94's; `menu.rs` D-129's (the menu drawn as written by
hand, right clicks, keys, the Help scrolling, About, a program that has
the mouse); from the fourth review `boundaries.rs` (the socket
and its lock, descriptors, signals, a stalled client, names as targets),
`protocol.rs` (a peer speaking the protocol itself: made-up sizes),
`outer.rs` (what reaches the outer terminal: names, wrapping) and
`routing.rs` (clients of two sizes, mouse, focus, bindings, releases, copy
mode under output); `measure.rs`, ignored, P7's measurements (throughput, key delay, cost per
pane, against tmux and no multiplexer; run in release).

The harness keeps a private socket directory per test in `$TMPDIR` if it is
short, else `/tmp` (a socket path must be under about 100 bytes; macOS's
temporary directory is too long),
`Server`'s drop kills the server. `Tty::paused` stops reading the client's
terminal (a slow terminal). Descriptor leaks are compared against the same
command started directly (`ls` has descriptors of its own: 3, and 4 on
macOS).

## tools

- **`ucdgen`** (`patter-ucdgen`): `--fetch` downloads with `curl` into
  `target/ucd/<version>/`, verifies SHA-256 (own implementation,
  `src/sha256.rs`), writes `tables.rs` and copies `GraphemeBreakTest.txt`.
  `--check` compares instead of writing.
- **`vtreplay`** (`patter-vtreplay`): prints the final screen of a recording
  (`--stats` adds ignored sequences), or with `--bench` the throughput.
  `--synthetic ascii|sgr|unicode` generates 16 MB corpora deterministically.
  Record new corpus files with `script -q out.bin cmd` (macOS) or
  `script -q -c cmd out.bin` (Linux) at 80×24 (`stty rows 24 cols 80` inside),
  and check them for personal data (paths, host names, user names) before
  adding them. Output captured through a pipe has bare LF: convert it to
  CR LF, as the tty's `onlcr` would.

## Porting

Where patter builds (CI checks it): macOS and Linux, where it runs;
patter and every crate it shares on Windows (`x86_64-pc-windows-gnu`),
and pitter with its crates on FreeBSD, NetBSD and illumos (D-131). Built
is not working: on Windows every terminal fails to start and there is no
window. What a Windows port fills in (D-103 has the why), each behind an
interface that exists:

1. **ConPTY** in `patter-pty`: a `src/windows.rs` beside `unix.rs` with
   what `unsupported.rs` stubs (`Pty::spawn`, reader, writer, resize, the
   child's exit, the shell). `PtyConfig` and `WinSize` are neutral.
2. **The I/O thread** in `patter-session`: `io/hub.rs` is Unix's; a
   Windows one gives the same `port`, `add`, `poke` (overlapped I/O or a
   thread a terminal; the `Link`, `ReadQueue` and `Writer` it feeds stay).
   `examples/flood.rs` and `io.rs`'s tests are what to measure it with.
3. **A `Platform` on Win32** in `patter-platform` (`run`, the window,
   events, clipboard, `Waker`, opening links), as `macos.rs` is on AppKit;
   the `App` trait is what the application already implements.
4. **A Direct3D 11 renderer**, a new crate beside `patter-render-metal`:
   the `Renderer` trait, checked against `patter-render-soft` on the
   golden scenes the way Metal's `check` test is (trap 8).
5. **Fonts:** discovery in `patter-font`'s `std` feature (the Fonts
   directory, or DirectWrite's list); rasterizing is already portable.
6. **The application:** `crates/patter`'s `#[cfg(unix)]` places (`cli.rs`,
   `links.rs`) and the configuration directory.

Each step can land on its own and be checked by the cross-check. pitter
on Windows is a different question (its socket, signals and client are
Unix's): decide it separately.

## Traps

- **`Params::value_or(i, d)`** treats 0 as missing; use `value(i)` where 0
  means something (ED 0, SGR 0, DECSCUSR 0).
- **The ignore flag:** a sequence with more than 2 intermediates is not
  dispatched at all; one with too many parameters is dispatched with the first
  32 (`Params::truncated()` tells).
- **OSC strings** are collected even when they will be ignored; the 4 KiB limit
  applies unless the string starts with `52;`.
- **A row holds what was written to it** (D-127), from none to the width
  of the screen: read with `Row::cell(col)` (a default cell beyond what is
  stored), never by indexing `Row::cells()` up to the width. A row of a
  wider screen keeps its length until reflow rebuilds it.
- **`Attrs::WRAP_PAD`** marks the empty last cell a wide character left when
  it wrapped early. It is layout, not text: reflow drops it, copy skips it,
  and SGR comparisons ignore it (`SGR_MASK`).
- **The display offset** (`scroll_display`) only changes what `display_row`
  returns; the emulated state is unaffected, and new output keeps the view
  anchored (the offset grows with each row pushed into scrollback).
- **The back buffer is not kept:** every `App::draw` must draw the whole
  window (miniquad swaps after it; Metal draws into a fresh drawable).
  Nothing to change? `redraw_last()`.
- **A wake that does not draw:** draws follow events and wakes. Anything
  that changes what is on screen without an event must wake
  (`Term::request_frame`). On X11 and Wayland the loop waits and a wake
  from another thread ends the wait through a pipe (`patter-miniquad`'s
  `native/wake.rs`, D-105, D-120), so there too nothing is drawn that
  neither an event nor a wake asked for: a forgotten wake shows as a
  screen that is stale until the next event (`PATTER_BLOCKING=0` gives the
  loop that draws every vsync, to compare). On macOS (native) a plain
  mouse move does not draw.
- **AppKit re-enters:** `NSWindow::setContentSize` (and other calls the app
  makes through `Platform`) can call the view's methods before returning.
  In `macos.rs` every event goes through `post()`, which queues while the
  app is running. Calling the `App` directly from a view method would
  borrow it twice.
- **Metal buffers in flight:** never write an instance buffer or texture
  region a submitted frame may still read. `Slot::wait` before reusing a
  buffer set; `wait_idle` before replacing an atlas page or rewriting a
  whole one (an emptied atlas is refilled in place).
- **Turbo Ferret is re-entrant only through its own calls:** never call
  back into the `Ui` from its listeners; queue a `UiEvent` and act after
  the call returned (`handle_ui_events`). Menus and message windows answer
  from the window; only a global listener hears that.
- **Overlays drawn instead of the row** (preedit, the block cursor's
  character) must `clear_cells` what they cover: backgrounds are drawn
  before all glyphs, so a background alone does not hide the row's text.
- **Key events and text events come in a different order** on X11 (text
  first) than on macOS and Wayland. `patter-platform`'s `Stage` holds X11's
  text back so the app always sees the key first (D-47); keep it that way.
  Whether a key's text is typed is the platform's decision, from what
  `App::event` returned for the key (D-53): never drop text in the app,
  since text can arrive with no key (input methods).
- **Deleting a GL object** in the copy's GL layer must take its name out
  of the binding cache (`GlCache::forget_texture`, D-110): GL reuses the
  name, and a cache that still says it is bound skips the bind for the
  next texture. The renderer deletes atlas pages, popup bitmaps and
  offscreen targets it no longer uses (it kept them all until D-110).
- **Shader changes** must keep `examples/check.rs` exact; the soft renderer
  is the specification. Integer-valued float arithmetic is exact, so write
  shader formulas over whole pixels as the soft renderer does.
