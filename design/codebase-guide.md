# patter: codebase guide

How the code works, how to change it, and what bites. Covers what exists
(M0 to M2): `patter-unicode`, `patter-vt`, `patter-pty`, the `shim` example,
`tools/ucdgen`, `tools/vtreplay`. The
architecture of the whole terminal is `PLAN.md` section 2.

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
  (14.5 KB).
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
| `row.rs` | `Row`: cells, `wrapped`, `seq`, `RowId`, `used`, the side table (clusters, `CellExtra`) |
| `screen.rs` | `Grid` (ring of rows), `Scrollback` (`VecDeque` of rows), `Screen` (both) |
| `term.rs` | `Terminal` (public API), `State` (all emulation state and operations), `Handler` (the `Perform` impl: dispatch of every sequence), `Host`, `TermOptions` |
| `modes.rs` | `Modes`, `CursorView`, `Damage`, `BitSet` |
| `palette.rs` | `Palette`, `Rgb`, X11 color-spec parsing |
| `input.rs` | `encode_key`, `encode_mouse`, `encode_paste`, `encode_focus` |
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
- **The grid is a ring** (`Grid::top`): scrolling the whole screen up is
  `rotate_up` (the old top row goes to scrollback and the recycled row becomes
  the bottom). A partial scroll region swaps rows inside the region. Rows keep
  their `RowId` when they move; new or cleared-for-reuse rows get a new one.
- **Recycling:** when scrollback is full, the evicted oldest row is reset and
  reused as the new bottom row, so steady-state output allocates nothing
  (`tools/vtreplay/tests/no_alloc.rs`).
- **`Row::used`:** cells from `used` on are `Cell::DEFAULT`, so `Row::reset`
  clears only `[..used]`. Maintained by `cells_mut()` (sets `used = len`) and
  `cells_mut_to(end)` (raises it to `end`).
- **The pen** (`Cursor::pen`): fg, bg, SGR attributes and a `CellExtra`
  (underline color, hyperlink). Writing a cell with a non-empty extra interns
  it in the row (`Row::intern_extra`).
- **Pending wrap:** after writing the last column, the cursor stays there with
  `wrap_pending` (only if autowrap is on). The next printable character first
  wraps: `State::wrap` marks the row `wrapped`, does IND and CR. Every cursor
  motion clears it; DECSC saves it.

### Printing

- `State::print(c)`: DEC graphics translation, then the segmenter. If `c`
  continues the cluster, `attach` appends it to the cell in `last` (widening
  the cell if the width rules say so, D-16); otherwise a new cell of width 1
  or 2 is written by `put_cell` (wrap, insert mode, wide in the last column,
  then the cell and its spacer). Zero-width code points with nothing to attach
  to are dropped.
- `State::print_ascii(bytes)`: the fast path. Per row segment: one pen
  extra lookup, one wide-pair check at the edges, a tight loop writing cells,
  one cursor update. With a default pen, cells at or after the row's `used`
  get only their character stored (they are already `Cell::DEFAULT`), which is
  most of `cat`. Falls back to `print` for charsets, insert mode, or a
  pending Prepend code point.
- `last` is the cell of the current cluster; `break_cluster()` (any action but
  print and SGR) clears it and resets the segmenter.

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
`cells_mut_to(b)` (or `cells_mut()`). Add a case to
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
- `tests/parser_diff.rs`: normalised action streams against `vte`; each
  intentional difference is handled in one place (D-17).
- `tests/corpus.rs`: replays `tests/corpus/*.bin` at 80×24 and compares with
  `*.snap` (for full-screen programs, the screen just before they leave the
  alternate screen). `BLESS=1` rewrites; look at the result.

## patter-pty

The only crate with `unsafe` so far (every block has a `// SAFETY:` comment,
enforced by `clippy::undocumented_unsafe_blocks`). `src/lib.rs` is the public,
platform-neutral API; `src/unix.rs` the implementation; `src/unsupported.rs`
compiles on other targets and fails `spawn` with `Unsupported` (ConPTY later).

`Pty::spawn`:

1. In the parent, before anything else: the environment (inherited, minus
   `LINES`/`COLUMNS`, plus `TERM` (default `xterm-256color`), `COLORTERM`,
   `TERM_PROGRAM(_VERSION)`, plus `PtyConfig::env`), the program's path (a
   `PATH` search; we call `execve`, not `execvp`, because the child may not
   allocate), argv (with `-name` as `argv[0]` for a login shell), envp and the
   working directory as C strings.
2. `posix_openpt` + `grantpt` + `unlockpt`; the slave name (`ptsname_r` on
   Linux, `ptsname` under a lock elsewhere); the slave opened with `O_NOCTTY`;
   the size set with `TIOCSWINSZ`. All descriptors close-on-exec (atomically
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

Readers and writers are `try_clone`s of the master (`File`s). A reader waits
with `poll` on the master and on a wake pipe whose write end the `Pty` owns:
dropping the `Pty` closes it and every reader returns end-of-output, even if
the child ignores SIGHUP and keeps the terminal open. The reader also turns
Linux's `EIO` at the end into EOF and tolerates a non-blocking master
(`PtyWriter::set_nonblocking`, for queued pastes; the flag is shared by all
handles). `child_exited` uses `waitpid(WNOHANG)`; `wait` blocks in `waitpid`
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

## Traps

- **`Params::value_or(i, d)`** treats 0 as missing; use `value(i)` where 0
  means something (ED 0, SGR 0, DECSCUSR 0).
- **The ignore flag:** a sequence with more than 2 intermediates is not
  dispatched at all; one with too many parameters is dispatched with the first
  32 (`Params::truncated()` tells).
- **OSC strings** are collected even when they will be ignored; the 4 KiB limit
  applies unless the string starts with `52;`.
- **Scrollback rows can be longer or shorter than the screen** after a resize
  (they are never re-wrapped before M8); use `Row::cell(col)`, which returns a
  default cell beyond the end, not indexing.
- **The display offset** (`scroll_display`) only changes what `display_row`
  returns; the emulated state is unaffected, and new output keeps the view
  anchored (the offset grows with each row pushed into scrollback).
