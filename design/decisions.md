# patter: decisions and status

*The record of what was decided, what departs from `PLAN.md` and why, and where
things stand. Last updated 2026-12-04 (M0 to M9 and the multiplexer built,
four reviews done, miniquad taken into the tree and reviewed, rows kept in
chunks, one thread a pane, pitter's menu, the I/O thread on kqueue and
epoll, pitter building on the BSDs and illumos, the Later lists cleared;
the newest section is "The fifth review's Later list worked through
(2026-12-04)", D-161 to D-164).*

## Status

| Milestone | Status | Notes |
|---|---|---|
| M0 Workspace and foundations | Done 2026-11-30 | All acceptance criteria met locally. CI has run on GitHub since and failed at its toolchain step until the fourth review (see there) |
| M1 Terminal core, headless | Done 2026-11-30 | Throughput targets met after a short optimization pass (see "Measurements") |
| M2 PTY and headless shim | Done 2026-11-30 | macOS and Linux pass (Linux on the X11 machine since 2026-12-02) |
| M3 Fonts, glyph cache, soft renderer | Done 2026-11-30 | Frame times recorded on Steve's M1 Max only; the X11 machine at M4 |
| M4 First window | Implemented 2026-11-30, awaiting Steve's day of use | macOS verified here; X11 and Wayland wait for events since patter's copy of miniquad can be woken (D-105, D-120). See "M4 status" |
| Detour: native macOS window, Metal renderer (D-52) | Implemented 2026-11-30, awaiting Steve's use | Metal identical to the soft renderer on all golden scenes (a test now); Steve's daily driver. miniquad stays for X11/Wayland, since 2026-12-03 as patter's own copy (D-102); its macOS fallback is gone (D-104) |
| M5 Selection, clipboard, mouse | Implemented 2026-11-30, awaiting Steve's checklist (`try-me.md`) | Copy formatting and gestures unit tested; X11 PRIMARY tested under Xvfb in CI only |
| M6 Popups with Turbo Ferret | Implemented 2026-12-01, awaiting Steve's checklist (`try-me.md`) | UI drawn by patter's own renderers, identical on soft/Metal/GL; golden images of the menu, search bar and a message window |
| Turbo Ferret font work (D-65) | Done 2026-12-01 | Pinned at `7c44927`: `.ttc` faces, CFF fonts, lazy fallbacks, UI fallback fonts. Color glyphs are in TF and wait for M7 |
| M7 Unicode and emoji completeness | Implemented 2026-12-01, awaiting Steve's checklist (`try-me.md`) | Color emoji (D-66), sequences (D-67), the Unicode test page (D-68), identical on soft/Metal/GL; Linux (Noto Color Emoji) to check on Steve's X11 machine. See "M7 acceptance" |
| M8 Reflow and performance | Implemented 2026-12-01 | Reflow (D-69), no allocation in steady-state frames (D-70), targets met; compared with Alacritty and kitty ("M8 measurements"); st and X11 numbers later |
| M9 Modern extras and polish | Implemented 2026-12-01, awaiting Steve's checklist (`try-me.md`) | Kitty keyboard protocol (D-71), prompt marks (D-72), links (D-73), configuration reload (D-74), packaging (D-75); vttest recorded. See "M9 acceptance" |
| Reviews after M8 and M9, the third review | Done 2026-12-01 | Their sections below; D-76 to D-81 came of them and of Steve's first reports |
| Version stamp, About and Help (D-82, D-83) | Done 2026-12-01 | patter has its own version, bumped with every change to the program |
| The multiplexer, pitter: P0 to P7 (D-84 to D-92) | Built 2026-12-02, awaiting Steve's daily use | Its section below; then his tmux settings (D-93) and copy mode with vi's keys (D-94) |
| Fourth review: all of patter and pitter, security, CI | Done 2026-12-02 | pitter reviewed for the first time; D-95 on. Its section below, with its "Later" list |
| miniquad taken into the tree (D-102 to D-110) and reviewed (D-111 to D-122) | Done 2026-12-03 | The OpenGL layer, X11 and Wayland, the last also on a real compositor (sway, weston); CI runs a headless sway. Steve's X11 checks by hand: `try-me.md` section 11 |
| Rows in chunks (D-127) | Done 2026-12-04 | Rows hold what was written, in shared chunks: pitter's server a quarter to a half the memory after output, the core level or faster on every recording but one (Linux `git log`, −2%). Its section below |
| One thread a pane (D-128) | Done 2026-12-04 | Reading, writing and exit watching shared by every terminal; a pane keeps its parser thread. pitter with 50 panes: 57 threads instead of 205, a third less memory, throughput and key delay level. Its section below |
| Keys written at once, a wait for what is ready (D-130) | Done 2026-12-04 | `Poller` (kqueue, epoll) in the I/O thread, a turn only for what is ready or marked, keys written by the sender's thread: a flood beside fifty idle panes 121 to 150 MB/s on the Mac, Linux 10% faster, pitter's key delay p90 lower. Its section below |
| Other Unixes, Windows kept ready (D-131) | Done 2026-12-04 | pitter and every crate it uses build on FreeBSD, NetBSD and illumos; patter and every shared crate on Windows; CI checks both (seconds). Not run there. Its section below |
| The Later lists cleared (D-132 to D-137) | Done 2026-12-04, awaiting Steve's checks (`try-me.md` section 17) | Every "Later" and "Not done" item Steve picked: pitter's held input, copy mode and find, the cursor style, links cached, the hello deadline, reloads keeping values, stricter files, patter's popups after a reload, the search bar's count and focus, windows fitted, search in one pass, CI's actions by commit. Two closed by design, off the lists (a child ignoring SIGHUP, submenus). Its section below |
| A λ prompt for the icon (D-138) | Done 2026-12-04, awaiting Steve's look (`try-me.md` section 17) | macOS's `.icns`, Linux's desktop icons and `install.sh`, X11's window icon (checked under Xvfb); made once and checked in, no generator |
| Turbo Ferret's fixes taken in, fonts mapped (D-139, D-140) | Done 2026-12-04, Turbo Ferret pinned at `8445c8f` (Steve pushes Turbo Ferret first). Awaiting Steve's checks (`try-me.md` section 18) | Font files mapped: an emoji on screen 288 to 93 MB, the font scan's peak 429 to 4 MB. The popups' workarounds gone: Turbo Ferret's menu items, keys, placement and message windows |
| The leftovers, and nvim's cursor (D-141 to D-148) | Done 2026-12-04. Awaiting Steve's checks (`try-me.md` section 19) | Memory a program can make the core hold bounded (links, reflow); PRIMARY's late answers and big selections; REP of non-ASCII as fast as ASCII; OSC 52's terminator; the keypad's middle key; `wheel_lines`; a bar cursor that stands out (nvim with solarized); images not supported, by design |
| The last of the lists (D-151 to D-154) | Done 2026-12-04, Turbo Ferret pinned at `4ea94b0`. Awaiting Steve's checks (`try-me.md` section 21) | The copy's OpenGL layer does nothing on misuse; links open only listed document types; Wayland's wheel not over a decoration; input methods on Wayland (text-input v3). Left: XIM, atlas pages drawn apart, packed old rows |
| Fifth review: everything since the fourth (D-156 to D-160) | Done 2026-12-04. Awaiting Steve's checks (`try-me.md` section 22) | Four reviewers: pitter, system calls and I/O, the core and fonts, the application and the copy. Some thirty fixes, each with a failing test: chunks kept alive by one row, hostile ligature tables, fonts on Linux, links by an "Open with" or by content, lost wakes. Its section below, with its "Later" list |
| The fifth review's Later list (D-161 to D-164) | Done 2026-12-04. Awaiting Steve's checks (`try-me.md` section 23); the ligatures' frame time on new words closed, documented, at his word | Every item fixed or closed: links looked at only at the click, on a thread; the shaper's caps, `latn`, pieces stretched to their cells; the exit watcher; the server's descriptors; the decoder's scan (4 s to 10 ms) and the search's memory (208 to 2 MB); pitter's menu in a tiny terminal; the copy's wheel and borders |
| Ligatures, and fonts to try (D-149, D-150) | Done 2026-12-04. Awaiting Steve's checks (`try-me.md` section 20) | `font_ligatures` (off unless set, follows a reload): the font's `calt`, `liga`, `clig` through our own `GSUB` shaper, checked cell by cell against HarfBuzz; the word under the cursor plain. `fonts/`: nine open-licensed terminal fonts, Regular and Bold, 5.0 MB |
| pitter's menu, Help and About (D-129) | Built 2026-12-04, awaiting Steve's use | Drawn with characters over the panes, in any terminal: a right click or leader `m`, leader `?`, About from the menu. Its section below; `try-me.md` section 16 |

### M0 acceptance

- `GraphemeBreakTest.txt` (Unicode 17.0.0) passes 100%:
  `crates/patter-unicode/tests/grapheme_break.rs`; also a cross-check against
  `unicode-segmentation` on all triples of 24 interesting code points.
- Width matches `unicode-width` 0.2.2 for every code point except the three
  listed in `crates/patter-unicode/tests/width.rs` (D-13).
- `no_std` build for `thumbv7em-none-eabihf` passes (also `patter-vt`).
- CI: `.github/workflows/ci.yml` runs fmt, clippy, tests, docs, MSRV, the
  `no_std` build and `cargo check --target x86_64-pc-windows-gnu` for the
  platform-independent crates, on Ubuntu and macOS. (Written before the
  repository had a remote. It has run on GitHub since and failed every
  time, for the reasons found in the fourth review, which also ran the
  Windows check locally for the first time: it passes.)

### M1 acceptance

- Snapshot tests for every supported sequence: `design/escape-sequences.md`
  lists each sequence with its test (161 integration tests in `crates/patter-vt/tests`, plus 18 unit tests).
- Wide-character and grapheme torture suite:
  `crates/patter-vt/tests/wide_and_graphemes.rs` (33 tests).
- Parser differential against `vte` 0.15.0: zero unexplained differences on the
  corpus (`tests/corpus/*.bin`, each also fed in small chunks) and on 3,000
  random streams (`crates/patter-vt/tests/parser_diff.rs`; differences D-17).
- Fuzzing: 30 minutes of `tests/fuzz.rs` `long_fuzz` without failure, in the
  `fuzz` profile (release speed with overflow checks and debug assertions),
  checking the invariants after every step, and 30 minutes of the cargo-fuzz
  target without a crash (see "Measurements").
- Throughput (3.8): met after a throughput pass following M1: plain ASCII 502
  to 1110 MB/s depending on line length, SGR-heavy 224 MB/s (see
  "Measurements"). No allocation per byte or per cell:
  `tools/vtreplay/tests/no_alloc.rs`.
- `no_std` build passes.

### M2 acceptance

- PTY integration tests (`crates/patter-pty/tests/pty.rs`, 17 tests: output
  and exit status, size and resize, input, environment, working directory,
  login `argv[0]`, missing and non-executable programs, signal reset, no
  inherited descriptors, controlling terminal, foreground job detection,
  foreground cwd, hang-up on drop, large output) pass on macOS, stable over
  repeated parallel runs. Linux: they pass on Steve's X11 machine (run
  there since 2026-12-02; CI itself had not passed before the fourth
  review); the Linux-only paths are `ptsname_r`, `close_range` and
  `/proc/<pid>/cwd`.
- `shim` runs match: our own scripts exactly (colors, wide characters, tabs),
  vim's screen against `crates/patter-vt/tests/shim/vim-echo.snap` (text;
  attributes differ between vim versions), less by its essentials (D-28);
  scripted input, resize, exit status and signals, terminal replies (DSR)
  reaching the program (`crates/patter-vt/tests/shim.rs`). neovim also runs
  correctly by hand.
- Child exit (EOF, then status) and resize (`stty size` before and after)
  behave as specified.
- No `unsafe` outside `patter-pty` (except the counting allocator in a tool
  test, D-23); `patter-pty` denies undocumented unsafe blocks.
- The non-Unix fallback compiles (checked by building it with the `cfg`s
  flipped; CI checks it for `x86_64-pc-windows-gnu`).

### M3 acceptance

- Golden images for every item of `PLAN.md` 13.3 except emoji, in
  `tests/golden/` (17 images, `crates/patter-render-soft/tests/golden.rs`):
  ASCII in four styles (real bold, synthetic oblique) and with every style
  synthesized, underline styles and colors with strikethrough and overline,
  every box-drawing and block character (joined, and spaced out at 24 px),
  braille, Powerline, wide CJK from a fallback font with missing glyphs,
  combining marks, the five cursor states, selection, search highlight,
  colors with inverse, dim and hidden, reverse video. **All reviewed by eye**
  (scaled up 2 to 3×) on 2026-11-30; two scenes were fixed after review (they
  wrapped because they were too narrow).
- Box drawing joins seamlessly: checked for every pair of line characters that
  meet, horizontally and vertically, at the cell sizes of 10 to 24 px fonts
  (`strokes_join_seamlessly_across_cells`).
- Frame builder at 300×80 cells, release, Apple M1 Max: full damage 230 to 350 µs,
  one-row change 15 to 17 µs, scroll by one line 5 µs (targets: 1 ms,
  50 µs). Steve's X11 machine: to record at M4.
- Damaged font files never panic: an in-tree test mutating the test fonts
  (20,000 runs in release) and a cargo-fuzz target (`crates/patter-font/fuzz`).
  Fuzzing found one panic (metrics `clamp` with an empty range for a tiny
  cell), fixed with a regression test from the crash input. After the fixes
  from review: 15 minutes of cargo-fuzz (719,015 inputs, coverage 2,512
  edges, seeded with the test fonts), no crash.

### M4 status

What can be checked without a person at the keyboard is done and recorded
here; the rest of the acceptance is Steve's day of use on X11 and macOS.

- `--check` (`cargo run -p patter-render-miniquad --example check`): all 19
  golden scenes and three extra gammas identical to the soft renderer
  (largest channel difference 0) on macOS, OpenGL 4.1 (Metal 89.4), Apple
  M1 Max. Mutating a shader
  (dash length, coverage × 0.98) makes it fail, so the comparison is real.
  X11: to run on Steve's machine.
- Idle CPU on macOS: 0.0% (`ps` over five seconds with the shell idle):
  blocking loop, woken by the reader thread through a posted `NSEvent`.
  X11/Wayland: not 0% until miniquad can be woken from another thread
  (tf-updates.md M-1, a show stopper for this criterion); until then the
  loop runs at vsync and idle frames redraw the last frame from the GPU
  buffers without building it.
- `cat` of 197 MB of recorded `cat` output (`tests`' `cat-rust.bin` × 12)
  on macOS: 1.49 s (132 MB/s), with 100 frames per second drawn during it,
  none over 16.6 ms. The macOS PTY alone moves the same file in 1.31 s
  (`cat-pty`), so patter is within 14% of what the kernel delivers. No
  alacritty here: the 1.5× comparison is for Steve's machines.
- vim with syntax highlighting, colors, wide CJK through the Arial Unicode
  fallback, box drawing, styled underlines: drawn correctly through the real
  pipeline (checked with `PATTER_SCREENSHOT`, see the codebase guide).
- Not yet checked: vttest screens, tmux, htop, ssh, fish, font size
  shortcuts and resizing by hand, Linux at all (it type-checks and passes
  clippy for `x86_64-unknown-linux-gnu`; CI builds and tests it).

## Decisions accepted by Steve (PLAN.md section 16)

Accepted 2026-11-29 unless noted. Implement as recommended until Steve says otherwise.

| # | Question | Decision |
|---|---|---|
| D-1 | Project and crate name | `patter` (Steve, 2026-11-29, "at least for now") |
| D-2 | Own Unicode tables or `unicode-width` + `unicode-segmentation` at runtime | Own tables (generated by `tools/ucdgen`); the crates are test oracles only |
| D-3 | Hinting | Unhinted `turbo-ferret-ttf` with gamma tuning; FreeType feature only if not good enough on the X11 box (M3/M4) |
| D-4 | Font discovery | Own directory scanner; fontconfig only as an optional feature if needed |
| D-5 | `TERM` default | `patter` when its terminfo is installed locally, else `xterm-256color` |
| D-6 | Embedded fallback font | No; fail clearly with what was searched |
| D-7 | X11 PRIMARY selection | Patch miniquad upstream; own Xlib client if that stalls; in-memory fallback until then |
| D-8 | Config format | Own TOML-subset parser |
| D-9 | Scrollback reflow | At M8 |
| D-10 | Kitty keyboard protocol | Include flags 1 and 8 at M9 |
| D-11 | UI rendering | Own the pipeline; implement Turbo Ferret's `Renderer` trait (Steve, 2026-11-30) |

Upstream Turbo Ferret changes: **T-1** none needed. **T-2** (optional) move
OS/2, post and name table parsing into `turbo-ferret-ttf` later.

## Implementation decisions and deviations from the plan

Numbered on from D-11. Each says what and why; dates are when decided.

**D-12 Unicode 17.0.0** (2026-11-30). The tables are generated from UCD
17.0.0, the version of the pinned oracles (`unicode-width` 0.2.2,
`unicode-segmentation` 1.13.2), so the cross-checks compare like with like.
`tools/ucdgen` pins the SHA-256 of every input file. Tables: 14.5 KB (30
property combinations in a three-level table; target was < 40 KB; 14.8 KB
and 33 combinations since M7's emoji properties). Hangul
syllables store LV for the whole block and derive LVT arithmetically (the
generator verifies the data agrees), which saves about 11 KB.

**D-13 Width rules and exceptions** (2026-11-30). Zero width: Cc,
Default_Ignorable_Code_Point, Grapheme_Extend, Hangul medial/final jamo,
Prepend that is not a Prepended_Concatenation_Mark (plus the invisible PCMs and
U+A8FA), as `unicode-width` does. Regional indicators are narrow alone (as
`wcwidth`). Exceptions to `unicode-width`, listed in the test: U+00AD SOFT
HYPHEN is 1 (the plan; xterm, st and glibc agree), U+17D8 is 1 (`unicode-width`
says 3, which a cell grid cannot show), U+17A4 is 1 (a string-ligature special
case in `unicode-width`). Ambiguous is East_Asian_Width=A only; `unicode-width`'s
CJK mode also widens LineBreak=AI and some decomposable negations, and keeps
ambiguous letters narrow; patter's `ambiguous_wide` follows xterm's
`cjk_width`. The differing code points are listed in the test.

**D-14 Scrollback rows are not trimmed** (2026-11-30; superseded by D-127,
whose rows hold only what was written, at no cost). The plan trims trailing
default cells when a row enters scrollback "to save memory". Truncating the
`Vec` saves nothing (the capacity stays, so the row can be recycled without an
allocation), shrinking it costs an allocation per line, and the scan cost 30% of
`cat` throughput. Instead each row records `used`, the extent of cells that may
be non-default, so clearing a recycled row touches only what was written.
Compacting scrollback memory (a packed representation for old rows) is left
for M8, with measurements.

**D-15 Clusters and cell extras are stored per row** (2026-11-30). The plan
describes a per-screen `GraphemeStore` with reference counts. Instead every row
has an optional side table holding its multi-code-point clusters and its
`CellExtra` entries (underline color, OSC 8 hyperlink as `Arc<Hyperlink>`); a
cell's handle or `extra` index refers to its own row. No reference counting
across the many operations that move or overwrite cells, rows carry their data
into scrollback, and entries are reclaimed by compacting the table when it
grows past 2 × columns. Cell size is still 16 bytes. Cost: copying a cell to
another row needs re-interning (nothing does that yet; M8 reflow will).

**D-16 Cluster width in the default mode follows wcswidth** (2026-11-30). The
plan says the default width of a cluster is that of its first code point. That
desynchronises the cursor from what shells compute (`wcswidth`, the sum over
code points) for ZWJ sequences, emoji modifiers and Indic spacing marks. So, in
the default mode, a code point that continues a cluster is appended to it only
while the sum of the `wcwidth`s stays at most 2; otherwise it starts a new
cell. Results: `e` + U+0301 is one cell; a flag (two regional indicators, 1+1)
is one cluster of two cells; KA VIRAMA SSA is one cluster of two cells; a ZWJ
family is three emoji of two cells each (6, as `wcswidth` says); thumbs-up plus
skin tone is two emoji (4). The plan's exception is kept: an emoji presentation
sequence (an Emoji base + VS16) is two cells. In mode 2027 the whole cluster is
one cell group, two cells wide if it starts wide, contains an
Emoji_Presentation code point (except a lone regional indicator), VS16 after an
Emoji base, or a regional-indicator pair. A cluster that would need to widen
with no room (last column) stays narrow (mode 2027, VS16) or starts a new cell
on the next line (default mode), matching `wcswidth`. Clusters are capped at 64
bytes; further combining code points are dropped. *Emoji sequences changed
by D-76: they are two cells in the default mode too (a skin tone only on
an Emoji_Modifier_Base: third review).*

**D-17 Parser: differences from `vte`, and string termination** (2026-11-30).
CAN/SUB inside an OSC or DCS string dispatch the string before executing (the
diagram's exit actions `osc_end`/`unhook` run on every exit; `vte` does the
same); the plan said strings are aborted. `ESC k ... ST` is collected as a
title string (st/screen), which `vte` does not do. Intentional differences from
`vte`, handled by the differential test: DEL in the ground state is ignored
(`vte` prints it); raw C1 bytes print U+FFFD (`vte` executes them; C1 code
points received as UTF-8 execute in both and the terminal ignores them);
parameter limits are 32 parameters × 8 values (`vte`: 32 values in total);
DCS payload bytes 0x7F and above are kept (`vte` drops them and treats 0x9C as
ST); OSC strings keep all parameters (`vte` keeps 16) and have a length limit.

**D-18 Soft wrap is recorded once, on the row** (2026-11-30). The plan has both
a `wrapped` row flag and a `wrap` attribute bit on the last cell; only the row
flag exists, so there is one source of truth.

**D-19 Damage is computed when it is taken** (2026-11-30). Instead of marking
rows in every operation, `take_damage` compares each visible row's
`(RowId, seq)` with the previous call; global changes set `all`. A missed mark
cannot happen, and it costs one comparison per visible row per frame. Rows
moved by scrolling keep their id and seq, so renderer caches keyed by them hit.

**D-20 Resets** (2026-11-30). RIS keeps the scrollback (as xterm; `ED 3`
clears it). DECSTR turns autowrap on (patter's default) rather than off as the
VT510 manual says, as most current terminals do.

**D-21 Paste encoding takes a `sanitize` flag** (2026-11-30).
`encode_paste(text, modes, sanitize, out)`, for the `paste_sanitize` config key;
the plan's signature had no way to pass it. Inside bracketed paste only ESC is
removed (other controls are the application's business); without brackets C0
controls other than HT, CR, LF, and DEL are removed when `sanitize` is set.

**D-22 OSC 7 and OSC 8 in M1** (2026-11-30). Not in the M1 list, but trivial
once the per-row side table existed: OSC 7 calls `Host::set_cwd`, OSC 8 stores
the link per cell. Opening links is application work (M5/M6).

**D-23 Small choices** (2026-11-30).
- REP repeats the last printed code point, not a whole cluster.
- DA2 reports the version as `major·10000 + minor·100 + patch` (`100` for 0.1.0).
- DECRQM reports mode 1048 as reset (it has no state).
- XTGETTCAP answers `TN` with `TermOptions::term_name` (default `patter`),
  `Co`/`colors` with 256 and `RGB` with `8/8/8`.
- The ignored-sequence statistics record kinds until 64 are known, then only
  the total (building a key allocates; steady-state output must not).
- C1 code points received as UTF-8 are ignored (counted), never acted on.
- `Cell` is 16-byte aligned (size unchanged), so whole-cell copies are single
  128-bit stores.
- The counting allocator that proves "no allocation per byte or per cell"
  needs `unsafe`, so that test lives in `tools/vtreplay/tests`, not in
  `patter-vt`.

## Review (2026-11-30)

An independent review of the core (a separate agent, with reproductions)
found four defects and three minor issues; all are fixed, each with a test that
fails without the fix:

1. Scrolling a partial region that starts at row 1 by its full height
   underflowed (panic): `csi.rs` `scrolling_a_whole_region_that_starts_at_the_top`.
2. DECRC / SCORC with origin mode could put the cursor above a region set
   after the save, and DSR then underflowed: the row is now clamped into the
   region (as xterm): `c0_esc.rs` `decrc_with_origin_mode_stays_inside_the_current_region`.
3. A cluster widening in insert mode overwrote the next character instead of
   shifting it: `wide_and_graphemes.rs` `widening_a_cluster_in_insert_mode_shifts_the_row`.
4. Resize moved the inactive screen's saved cursor with its rows but not the
   active one's: `screen.rs` `resize_moves_the_active_screens_saved_cursor_with_its_rows`.
5. (minor) Wrapping on the last line below the scroll region marked the row
   soft-wrapped although the text continues over the same row.
6. (minor) Digits after the 8th sub-parameter were appended to it.
7. (minor) `scroll_display(Lines(isize::MAX))` overflowed.

The fuzzer missed 1 and 2 (its dictionary had no region starting at row 1, and
release builds do not check overflow); it now has those sequences and runs in
the `fuzz` profile, and finds 1 within a second when the fix is reverted.

## Measurements

Release build (toolchain 1.100), Apple M1 Max, 80×24, scrollback 10,000,
`vtreplay --bench`, best of three (2026-11-30, after the throughput pass):

| Input | MB/s | At M1 | Target |
|---|---|---|---|
| synthetic ascii (random printable lines of 0 to 100 characters, CR LF) | 582 | 440 | 500 |
| `cat` of 16 MB of Rust source (38 bytes per line on average) | 502 | 390 | 500 |
| 50-character lines | 835 | 550 | 500 |
| one long line (wrapping every 80) | 1110 | 720 | 500 |
| empty lines (CR LF only) | 130 | 43 | none |
| synthetic sgr (a color change every few characters) | 224 | 206 | 100 |
| synthetic unicode (CJK, accents, emoji, flags) | 116 | 99 | none |
| corpus: less 664, nvim 520, ls 442, git log 334, vim 304, tmux 129 | | | |

All targets of `PLAN.md` 3.8 are met. What made the difference, in order of
effect (each a commit with its numbers):

1. No trim scan when a row enters scrollback (D-14): +40% on `cat`.
2. `Row::used` (cells from there on are default): recycled rows clear only
   what was written, so empty lines are 2.7× faster.
3. With a default pen, printing ASCII on cells at or after `used` stores only
   the character (one 32-bit store instead of four partial ones): +18% on
   `cat`, +35% on 50-character lines. Tests prove nothing carries over from
   recycled or colored cells.
4. The end of a printable run comes from the SWAR mask (`trailing_zeros`)
   rather than a byte loop with an unpredictable exit; the per-line path is
   inlined with rare branches in cold functions: +6%.
5. CSI parameter bytes are consumed in a tight loop: +9% on SGR-heavy output.
6. Complete UTF-8 sequences are decoded in one step: +6% on Unicode text.

Tried and dropped: writing a run as a whole-cell fill followed by a character
pass (slower: two passes over memory); touching the next recycled row early to
start its cache miss (no gain: the hardware prefetcher already follows the
recycling order, and with scrollback that fits in cache `cat` is only 2%
faster). What is left is mostly per-line dispatch (CR, LF, scroll) and, for
Unicode, per-code-point width and segmentation work: candidates for M8.

Fuzzing: `FUZZ_SECS=1800 cargo test --profile fuzz -p patter-vt --test fuzz
-- --ignored` (2026-11-30, after the review fixes): 214,908 runs of 5,000 steps
(about 1.07 billion steps) in 30 minutes, no failure. After the throughput
pass: 218,326 runs (about 1.09 billion steps) in 30 minutes, no failure.

cargo-fuzz (`cargo +nightly fuzz run advance -- -max_len=4096`, seeded with
`tests/corpus`, 2026-11-30, after the throughput pass): 7.4 million inputs in
30 minutes (4,100 per second, coverage 3,096 edges), no crash. The target first
checked the invariants after every input byte, which made it 35 inputs per
second; it now checks after each chunk and command.

## Decided after M1

**D-24 Licence** (Steve, 2026-11-30): MIT OR Apache-2.0, the usual Rust dual
licence (`LICENSE-MIT`, `LICENSE-APACHE`, `license` in every manifest). The
generated Unicode tables carry the Unicode License v3 notice.

**D-25 MSRV: the release from about six months back** (Steve, 2026-11-30).
Replaces the plan's "MSRV equal to Turbo Ferret's (1.86)": recent language and
library features without the bleeding edge. Now MSRV 1.96 (May 2026), pinned
toolchain 1.100 (latest stable, November 2026). Move both up from time to time;
a newer MSRV only when a feature needs it. Let-chains (stable since 1.88) are
now allowed. Turbo Ferret's lower MSRV is no constraint: a dependent may
require a newer compiler than its dependencies.

**D-16 confirmed** (Steve, 2026-11-30): cluster widths in the default mode
follow `wcswidth`, as implemented. (Emoji sequences since D-76.)

## M2 decisions

**D-26 PTY API additions** (2026-11-30). `PtyConfig` has `login: bool`
(`argv[0]` = `-name`, the macOS convention; `PtyConfig::shell` sets it on macOS
only) and constructors `command` and `shell`; `Pty` has `wait()` (blocking)
and `pid()`. `TERM` defaults to `xterm-256color` in the PTY crate; the
application overrides it through `PtyConfig::env` (D-5 is decided there, at
M4, once the terminfo entry exists).

**D-27 Spawning details** (2026-11-30). The program is looked up in `PATH` by
the parent and started with `execve` (not `execvp`), so that the child does
no allocation after `fork`; exec errors come back through a close-on-exec
pipe as a proper `io::Error` (not-found and permission-denied are tested).
The slave is opened in the parent (`O_NOCTTY`) and made the controlling
terminal in the child with `TIOCSCTTY` (missing from `libc` for Apple, so
defined locally). Descriptors are closed with `close_range` on glibc, else a
loop up to `getdtablesize()` (capped at 65,536). `Drop` sends SIGHUP to the
child's process group before reaping on a thread, because a reader thread may
keep the master open. A missing working directory is not an error (the
shell starts in the current one).

**D-28 External programs in shim tests** (2026-11-30). The plan asks for
checked-in snapshots of vim and less runs. Attributes and layout of these
programs differ between versions (macOS and Ubuntu ship different ones), so
vim is compared by text with a snapshot and less by properties (the file's
lines at the top, the `five.txt (END)` prompt in inverse video). Our own
scripts are compared exactly. A missing program skips its test with a note;
CI installs both on Linux.

**D-29 The shim lives in `patter-vt`'s examples** (2026-11-30), as the plan
says, so `patter-vt` has `patter-pty` as a dev-dependency (only examples and
tests use it; the library stays `no_std` without it). Its runner is a module
shared with the tests by `#[path]`. `debug::ansi` (screen as text with SGR)
and `debug::screen_text` were added to the core for it; `ansi` round-trips on
every corpus screen (`tests/corpus.rs`).

## Review of patter-pty (2026-11-30)

An independent review (a separate agent, with reproductions on macOS) found
these; all fixed, each with a test that fails without the fix where one can
be written:

1. With the parent's stdin or stderr closed, new descriptors landed on 0..=2
   and the child's `dup2`s clobbered them (no terminal for the child, or exec
   errors written to the terminal). Every descriptor is now moved above 2:
   `works_with_stdin_and_stderr_closed` (runs the test binary with 0 and 2
   closed).
2. Dropping the `Pty` did not end readers while anything kept the terminal
   open (a child ignoring SIGHUP, a `nohup` job): blocked reader threads would
   leak per closed window. Readers now `poll` a wake pipe closed on drop; drop
   also hangs up the foreground job:
   `dropping_the_pty_ends_readers_even_if_the_child_ignores_sighup`.
3. `wait` held the status lock while blocked, so `child_exited` (documented
   as never blocking) blocked on other threads:
   `child_exited_does_not_wait_for_another_thread_in_wait`.
4. Readers and writers share one open file description, so a non-blocking
   writer (PLAN 5.1, large pastes) made readers fail. Readers now handle
   `WouldBlock`, and `PtyWriter::set_nonblocking` exists:
   `readers_work_with_a_non_blocking_master`.
5. Close-on-exec was set in a second step after `posix_openpt` and `pipe`
   (a concurrent fork could inherit them): now atomic with `O_CLOEXEC` and
   `pipe2` where available (macOS has no `pipe2`; as with Rust's std, that
   window remains there).
6. Smaller: signals are now blocked around `fork` (a parent's handler could
   run in the child before the reset); the child is reaped if reading the
   exec-error pipe fails; relative program paths and `PATH` entries resolve
   against the child's working directory (`relative_programs_are_found_in_
   the_working_directory`); errno in the child comes from
   `io::Error::last_os_error` (no per-platform `__error`/`__errno_location`);
   the shim's final wait has a deadline
   (`program_that_closes_its_terminal_but_keeps_running`). Documented rather
   than changed: ignoring SIGCHLD or reaping the child elsewhere makes its exit
   unobservable; the descriptor-closing loop (non-glibc) stops at 65,536.

## M3 decisions

**D-30 Turbo Ferret as a git dependency** (2026-11-30). `turbo-ferret` and
`turbo-ferret-ttf` come from github.com/sstanfield/turbo-ferret pinned to a
revision in the root `Cargo.toml` (it works in CI; a path dependency would
not). `patter-font` uses `turbo_ferret::math` for float functions so it stays
`no_std`.

**D-31 Font limits inherited from turbo-ferret-ttf** (2026-11-30). Only the
first font of a `.ttc` is used (so `Menlo.ttc` gives Menlo Regular; bold and
italic are synthesized), CFF fonts are refused with a message saying to use a
TrueType build, variable fonts render their default instance. Collection
indices and CFF belong upstream (T-2).

**D-32 Synthetic styles** (2026-11-30). Bold: the outline is drawn twice,
shifted right by max(1, size/14) px (the rasterizer unions overlaps). Oblique:
the outline is sheared by tan 12° about the baseline. Fallback faces get the
same synthesis for bold and italic cells.

**D-33 Atlas and glyph cache** (2026-11-30). Patter's own R8 atlas (Turbo
Ferret's is RGBA-only and tied to its renderer, as the plan expected): pages of
1024² (not 2048²; a terminal's glyphs fit easily) up to four, shelf packing
with 1/8 headroom, everything cleared when full (`generation` bumped). The
cache is keyed by text, style and span rather than face and glyph id (the
face is resolved inside), with a fixed table for ASCII.

**D-34 Renderer interface details** (2026-11-30). Atlas pages are numbered by
the frame builder (`create_atlas_page(page, format, size)`) instead of the
backend returning a `PageId`, so instances carry the page directly;
`update_atlas` takes an `AtlasUpdate`; a `Frame` also lists the pages to
create and carries `font_gamma`. `GlyphInstance` has the atlas position only
(`uv: [u16; 2]`; the size is shared), 20 bytes. `BgInstance` has flags to
extend the last column's run into the right padding and the last row's into
the bottom padding (`PLAN.md` 14.3).

**D-35 Decoration patterns** (2026-11-30). Defined by `rect_covers` in the
soft renderer and phased on the absolute x, so they continue across cells and
runs: double (top and bottom thirds), curly (a triangle wave, exactly
reproducible in a shader, unlike a sine), dotted, dashed. The overline is at
the top of the cell, so it can read as an underline of the row above.

**D-36 Overlays and cursor** (2026-11-30). Selection and search are opaque
background overlays; the text keeps its color. The block cursor is a
background in the cursor color plus the cell's glyph redrawn in the cell's
background color; unfocused it is a 1 px hollow box; underline and bar cursors
are max(2, underline thickness) thick.

**D-37 Row cache follows rows** (2026-11-30). Row caches are found by
`RowId`, not display index, so scrolling rebuilds only the new rows (the plan
asks for this; a first version keyed by index rebuilt every row on scroll).

**D-38 Font gamma** (2026-11-30). `font_gamma` defaults to 1.0 (linear
coverage): the goldens look right with it on dark backgrounds. Tuning (the
plan suggests about 1.4) is left for the live window at M4, on Steve's X11
machine.

## Review of M3 (2026-11-30)

An independent review (a separate agent, with reproductions) found these; all
fixed, each with a test that fails without the fix (checked by reverting it)
unless noted:

1. A new `Fonts` (a config reload with another face, same metrics) reused
   cached rows with the old atlas positions, and its pages were not announced.
   `Fonts` now has a unique id in the frame builder's key:
   `new_fonts_rebuild_rows_and_announce_pages`.
2. A glyph larger than an atlas page cleared the atlas on every attempt, so a
   frame with two of them thrashed forever and drew stale slots. Bitmaps that
   can never fit are dropped without clearing, and pages are sized to hold a
   two-cell glyph: `huge_cells_get_big_enough_pages_and_never_thrash`.
3. The fit-to-cell scaling meant for fallback symbols also shrank the
   primary face when the rounded cell was narrower than its advance (8 pt at
   1×, or a negative `cell_width_adjust`). Only fallback glyphs are fitted now:
   `the_primary_face_is_never_scaled_to_the_cell`.
4. The underline cursor could underflow on a cell shorter than its
   thickness. The thickness is limited to the cell (`underline_cursor_in_a_
   tiny_cell` exercises a damaged font's tiny cell; it does not reach the
   1 px height of the original report, the arithmetic is now safe by
   construction).
5. `▌` used a rounded half width while `▐` and the quadrants used the floor,
   so they overlapped at odd widths: `halves_and_quadrants_tile_at_odd_widths`.
6. Cursor blink, focus and gamma were part of the cache key, so every blink
   rebuilt every row (against PLAN 14.2): only what rows depend on is in the
   key now: `cursor_blink_focus_and_gamma_do_not_rebuild_rows`.
7. Smaller: rows and columns beyond the viewport (or beyond i16 positions)
   are not drawn (`rows_and_columns_beyond_the_viewport_or_i16_are_skipped`);
   a wide character in the last column of a narrower view is drawn in one cell
   (`wide_character_in_the_last_column_is_drawn_in_one_cell`); decoration
   widths saturate; the font index keeps its root directories (fewer roots,
   fewer fonts), is not trusted for directories changed in the second it was
   made, is not written when a path cannot be stored, and `find` prefers
   monospaced fonts (tests in `crates/patter-font/tests/fonts.rs`); `.ttc`
   offsets cannot overflow on 32-bit targets; atlas pages are limited to 256;
   the soft renderer sizes its buffer in `usize`.

## M4 decisions

**D-39 Waking the event loop** (2026-11-30). miniquad 0.4.11's
`schedule_update()` only queues a request; a blocking loop does not notice it
until some OS event arrives (all three backends; tf-updates.md M-1). macOS:
the waker also posts an application-defined `NSEvent` (`[NSApp postEvent:
atStart:]`, thread-safe; GLFW's `glfwPostEmptyEvent` does the same) from
`patter-platform/src/apple.rs`, so the blocking loop works and idle CPU is
0%. X11 and Wayland: the non-blocking loop with vsync until miniquad is
patched; `PATTER_BLOCKING=1` forces blocking mode to try a patched miniquad.

**D-40 The GPU check** (2026-11-30; glyph blending since D-77). An example of `patter-render-miniquad`
(`cargo run -p patter-render-miniquad --example check`), not a `patter
--check` flag: it needs the repository's test fonts and golden scenes
(`tests/golden/scenes.rs`, shared with the golden test through `include!`).
The images must be identical; `--tolerance N` exists for a GPU whose blending
rounds differently from the soft renderer's integer arithmetic. The glyph
shader looks coverage up in the soft renderer's own gamma table
(`patter_render::gamma_table`, a 256×1 texture) rather than computing the
curve, and the decoration shader divides with a form that is exact for whole
numbers even when the GPU's division is one ulp low. The check also runs the
gamma scene at 1.18, 1.35 and 3.9, where a computed curve lands within 1e-5
of a rounding tie.

**D-41 Font size in points** (2026-11-30). The plan's `px = pt × scale ×
96/72` holds on Linux. On macOS a point is one logical pixel (Terminal,
iTerm2 and every Mac app use that convention), so `px = pt × scale`;
otherwise 13 pt Menlo would come out a third larger than in every other Mac
terminal. Defaults: 13 pt on macOS, 11 pt elsewhere. `padding` is in logical
pixels.

**D-42 Statistics** (2026-11-30). `--stats` prints once a second to stderr
(frames, frames built, worst frame time, frames over 16.6 ms, MB/s parsed,
the frame builder's counters) instead of an on-screen overlay: drawing text
outside the terminal grid needs the UI layer of M6. The acceptance item
"stats overlay shows no frames over budget" is read from that output.

**D-43 Frame pacing** (2026-11-30). On macOS the swap did not wait for vsync
for a window in the background, and the reader's wakes drove about 3,800
frames a second during `cat`, halving throughput. The waker now paces:
a wake less than 8.3 ms (120 Hz) after the last frame started is deferred to
the timer thread, and wakes coalesce until the main thread draws. Where vsync
blocks, it sets the pace as the plan says. A frame with no damage (and no
blink, bell, resize or option change) redraws the last frame from the
instance buffers already on the GPU (`MiniquadRenderer::redraw_last`); the
window's back buffer is not kept between frames, so something must be drawn.

**D-44 All writes to the child through one thread** (2026-11-30). Key
input, replies from the parser (DA, DSR) and pastes go through a channel to
a writer thread, in order. A child that stops reading cannot block the
window, and a large paste needs no separate path (`PLAN.md` 5.1). Replies are
dropped while more than 1 MiB waits to be written (a child that floods
queries and reads nothing would otherwise fill memory); input never is.

**D-45 Platform interface** (2026-11-30). Compared with `PLAN.md` 9:
`quit` instead of `request_quit` (the app decides whether to ask first; the
platform cancels miniquad's own quit and sends `QuitRequested`). No `Focus`
event (miniquad has none, tf-updates.md M-3; the window is treated as always
focused, so focus reporting sends nothing yet). No `ScaleChanged` (the app
checks `dpi_scale()` on each resize). No `Wake` event (a wake is a `draw`).
Text arrives as `Text { ch, mods }`, keys as `Key { key, mods, repeat }`
with printable keys as their unshifted character. The window title can only
be changed on macOS (miniquad has no call for it, tf-updates.md M-2). No
`Minimized` event either: miniquad's minimized/restored callbacks are focus
changes and window moves (tf-updates.md M-8), so the app always draws (an
idle window draws nothing anyway).

**D-46 Clipboard before M5** (2026-11-30). Paste was cheap to provide now:
the platform's clipboard is miniquad's on X11 and Wayland and `pbcopy` /
`pbpaste` on macOS (miniquad's is a stub; Turbo Ferret does the same). OSC 52
stores reach the system clipboard. Selection, copy, the primary selection and
OSC 52 queries are M5.

**D-47 Key routing** (2026-11-30). miniquad sends a key press as a key event
plus, for keys that type something, a text event, in a different order per
platform (X11: text first; macOS and Wayland: key first). `patter-platform`
holds X11's text back until the key event has gone out (miniquad sends the
two together), so the application always sees the key first; which backend
miniquad will use is judged from `DISPLAY` / `WAYLAND_DISPLAY` as miniquad
itself chooses. Text comes from text events (they know the layout); Ctrl
chords, special keys and the keypad from key events; a key event that sent
something drops its own text; Cmd never reaches the child. Bindings written
with a shifted character (`ctrl++`) match Shift + the base key (US layout). `macos_option_as_alt`
sends ESC + the key from the key event, with a US-layout table for shifted
symbols. miniquad does not tell left from right Option, so `left` and `right`
act like `both`.

**D-48 Shaders in GLSL 100** (2026-11-30). The plan says GLSL 330 and ES 300;
miniquad compiles GLSL 100 on every GL context it creates (including macOS's
3.2 core profile), as Turbo Ferret's renderer does, so one source serves all.
Instancing is still required (GL 3.3 / GLES 3); without it the renderer stops
with a message naming the context. Metal (MSL) comes when the default on
macOS switches (`PLAN.md` 9.1).

**D-49 Cursor shape default** (2026-11-30). `TermOptions::cursor_shape`
(config `cursor_shape`) is the shape at start, after RIS and after `DECSCUSR
0`; before, these were always a block. `DECSCUSR 0` also turns blinking off, as at start
(review, 2026-11-30): programs send it on exit to restore the terminal's
default, and xterm's "blinking block" is only xterm's own default.

**D-50 Configuration mistakes do not stop patter** (2026-11-30). Each
problem is printed as `file:line:column: message` and the key keeps its
default. Keys of later milestones (`copy_on_select`, `confirm_close`, ...)
are accepted silently. `--print-default-config` prints every key with its
default; a test checks that file, uncommented, parses back to the defaults.

**D-51 TERM** (2026-11-30). `terminfo/patter.terminfo` uses
`xterm-256color` and adds `Tc`, `Smulx`, `Setulc` (colon form), `Ss`/`Se`,
`Sync`, `BE`/`BD`/`PS`/`PE`, `Ms`, `E3`, the status line (`hs`, `tsl`,
`fsl`, `dsl`) and `kbs=\177`; it cancels printing, memory lock and meta mode.
`RGB` is left out (with `colors#256` it changes how ncurses reads `setaf`);
`COLORTERM=truecolor` covers what it would say. patter looks for a compiled
entry where ncurses looks (`$TERMINFO`, `~/.terminfo`, `$TERMINFO_DIRS`, the
system directories, both the `p/` and macOS's `70/` layouts).

## Native macOS backend (detour before M5)

**D-52 macOS: AppKit window and Metal renderer, without miniquad**
(2026-11-30, Steve's request; departs from `PLAN.md` 9.1 and section 12).
On macOS patter opens its own AppKit window (`patter-platform/src/macos.rs`)
whose view is backed by a `CAMetalLayer`, runs `NSApplication`'s loop, and
draws with Metal (`patter-render-metal`). miniquad is no longer in the loop
there. It stays for X11 and Wayland (OpenGL), and on macOS behind
`PATTER_BACKEND=miniquad` (`WindowConfig::miniquad`) as a fallback for a
release. (The fallback was removed on 2026-12-03: D-104.)

Why: OpenGL on macOS is deprecated (and runs on Metal underneath: the GL
renderer reports "OpenGL 4.1 Metal"), and owning the window removes the
miniquad gaps on macOS: waking from other threads (M-1; a
`CFRunLoopSource` in the common modes, which also fires during live resize
and menu tracking, where miniquad's posted events waited), the title (M-2),
scale changes (M-4), the clipboard (M-5; `NSPasteboard` in process instead
of running `pbcopy`/`pbpaste`), activation and the misreported "minimized"
events (M-8). Focus events (M-3) and input methods (M-6) are now patter's to
do on macOS; neither is done yet (below).

Dependencies, macOS only (additions to section 12; Steve agreed to the
objc2 family): `objc2` 0.6, `objc2-foundation`, `objc2-app-kit`,
`objc2-quartz-core`, `objc2-core-foundation`, `objc2-core-graphics`,
`objc2-metal` 0.3, all from one project, with only the features used
enabled; they bring `objc2-encode` and `bitflags` (patter's own code still
does not use `bitflags`). Rejected: the `metal` crate (deprecated in favour
of `objc2-metal`), raw `objc_msgSend` as `apple.rs` does through miniquad's
helpers (no types: every call unsafe and unchecked), winit + wgpu (large).

`unsafe`: `patter-render-metal` joins `patter-pty` and `patter-platform` as
a crate allowed `unsafe` (Metal calls taking pointers, byte counts and
indices are `unsafe` in the bindings), every block with `// SAFETY:` and
`clippy::undocumented_unsafe_blocks` denied.

How it draws (see the codebase guide): the same three instanced draws as
GL; shaders in MSL compiled from source at start (2.5 ms on the M1 Max),
reading the instance arrays as structs and working in integers, so
`rect_covers` is transcribed directly (no exact-division care as in GLSL);
the gamma table is a 256-byte constant. Three instance buffer sets, each
reused only after the GPU finished with it. A hidden window (occlusion) gets
no drawable, since `nextDrawable` can block for a second then; frames are
still uploaded so `redraw_last` is right when it shows again. The layer is
tagged sRGB: colours are given in sRGB, and the system converts them for the
display (on a P3 display an untagged layer shows them more saturated).
Whether the miniquad/GL window was tagged could not be measured here
(`screencapture` lacks screen-recording permission); Steve: if colours look
different from the GL build, say which looks right.

Closed 2026-12-01: Steve's report that with his Solarized palette (set
through `OSC 4`) "subdued colors look bright" next to iTerm2. The palette
reached the pixels exactly; side by side (normal, bold, faint and bright of
each color) the difference was bold: patter draws bold text with a bold
face, and his iTerm2 does not. No change: colours, faint (66%) and the
sRGB tag stay as they are; `bold_is_bright` stays off by default.

Behaviour that changed with the backend:

- Menu: Hide (Cmd+H), Hide Others (Cmd+Opt+H), Quit (Cmd+Q), Minimize
  (Cmd+M). Quit and the close button become `QuitRequested`. Under miniquad
  Cmd+H/M reached the terminal as keys (unbound by default). A Close item
  (Cmd+W) was dropped at Steve's review: with one window it is Quit again;
  Cmd+W reaches the terminal.
- Control chords bypass AppKit's key equivalents (Ctrl+Tab reaches the
  terminal).
- After each event a draw is requested (coalesced), except plain mouse
  moves; a resize draws at once, so live resizing redraws continuously.
- Key codes as miniquad produced them (US-position `kVK_*` codes).
  Modifier keys alone arrive as `Key`/`KeyUp` with `KeyCode::Modifier`.
  Text: see D-53.

The follow-ups first listed here (input methods, focus, live-resize
presentation, display-link pacing) are D-53 to D-55.

Checks and measurements (M1 Max, macOS 15):

- `cargo test -p patter-render-metal --test check`: all 22 scenes (19
  golden, three extra gammas) identical to the soft renderer. Moving the
  curly underline by one pixel in the shader fails it (245 pixels). The
  test needs no window, so it runs on CI's macOS runner if its VM has a
  Metal device (it says "skipped" otherwise). The GL check example still
  passes (shared code in `tests/golden/check.rs`).
- `cat` of 200 MB of text with colour escapes and CJK, three runs each:
  native 103.6 MB/s, miniquad 101.4 MB/s.
- Idle CPU 0.0% on both; resident memory 82 MB native, 87 MB miniquad.
- Found while testing: AppKit resizes the view while the window is being
  built, before it is on a screen (scale 1). That resize reached the
  application after it started and briefly halved the grid (`ls` laid out
  for 40 columns). Events before the application exists are now dropped;
  `events_are_delivered_one_at_a_time_and_only_to_an_application`.

**D-53 Keys are offered to the application first; the platform drops a
used key's text; input methods on macOS** (2026-11-30). `App::event`
returns a bool: for a `Key`, whether the application used it
(`keys::Outcome::used`: an action, or bytes sent). The platform then drops
that key's text, on every backend (miniquad: X11's held text or the text
event after the key), and on macOS the key never reaches the text system.
`keys.rs` no longer drops "the next text event" after a used key: text can
come with no key (an input method commits, the character viewer), and such
text once would have been lost after any shortcut.

On macOS a key the application did not use goes through
`interpretKeyEvents`: the view is an `NSTextInputClient`, so dead keys
compose (Option+e, e gives é), input methods work, and the character viewer
can type. While an input method composes, keys go to it alone (Enter
commits instead of reaching the shell). The composition arrives as
`PlatformEvent::Preedit` and is drawn at the cursor, underlined, in place
of the cursor (`Overlays::preedit`; golden scenes `preedit` and
`preedit_at_edge`: shifted left when it would not fit, cut when wider than
the row). The app gives the cursor cell to the platform
(`Platform::set_ime_area`, which replaces `set_ime_position`) so candidate
windows open at the cursor. With `macos_option_as_alt` the key is used
(ESC + key), so Option chords do not compose: as before.

`PlatformEvent` is no longer `Copy` (`Preedit` holds a `String`).

**D-54 Focus events** (2026-11-30). `PlatformEvent::Focus(bool)`: macOS
from the window becoming or resigning key; X11 from miniquad's
"minimized"/"restored" events, which are focus out/in there (on macOS's
miniquad fallback they also fire when the window moves, so they stay
ignored; Wayland: none from miniquad). The app draws the block cursor
hollow when unfocused (the frame builder already could) and sends focus
reports when the program asked for them (mode 1004, `encode_focus`).
Changing the font size keeps the focus state (it once reset the frame
options). (Since D-108 the copy of miniquad has a focus event of its own,
on X11 and Wayland.)

**D-55 macOS frame pacing and live resize** (2026-11-30). Draws are paced
by a display link (`NSView::displayLinkWithTarget:selector:`, macOS 14+;
older systems draw at once as before): a draw requested less than a refresh
after the last one waits for the next refresh; otherwise (a key after a
pause, the first frame) it happens at once, so typing latency is not
traded for pacing (`draw_now`). A hidden window always draws at once (the
link may not fire, and the app's draw handles the child's exit and the
title). The interval comes from the screen (`maximumFramesPerSecond`), then
from the link. `FrameWaker` still limits wakes from the reader thread to
120 a second. During a live resize the layer presents with the window's own
transaction (`presentsWithTransaction`, set while the view is in live
resize; the frame is committed, waited until scheduled, then presented), so
contents do not lag or stretch behind the edge being dragged.

**D-56 Left and right Option** (2026-11-30). The native macOS window
tells the two Option keys apart (the device-dependent modifier bits), so
`macos_option_as_alt = "left"` or `"right"` makes only that key Alt; the
other keeps composing (é, å, dead keys) through the text system. `Mods`
carries `left_alt`/`right_alt` (both false where unknown: the miniquad
fallback, where any setting but `none` still means both, as D-47 had it).
Keybindings ignore the side (`Mods::sideless`): `alt+enter` matches either.

Measured after D-53 to D-55: `cat` 200 MB 103.5 MB/s (unchanged), idle CPU
0.0%. First start after a new build compiles the shaders (90 ms; 2 ms once
the system has cached them).

## M5 decisions

**D-57 The selection model lives in `patter-vt`** (2026-11-30).
`selection.rs`: anchors are `(RowId, column)` (`PLAN.md` 10.4), resolved to
absolute lines (`Terminal::line`, `line_count`, `view_top`, `find_row`:
scrollback oldest first, then the visible rows) whenever needed, so a
selection follows its rows through scrolling and into scrollback. Columns
are cell boundaries for cell and block selections (the pointer picks the
nearest boundary, so a click without a drag selects nothing) and cells for
word and line selections. Words: runs of one class (word characters, blanks,
or one repeated separator), continuing over soft wraps; the separators are
config `word_separators` (default `` \t`'"()[]{}<>|,;│``: not `:` or `/`, so
paths and URLs select whole). Lines follow soft wraps. Copy (`text`) joins
soft-wrapped rows, trims trailing blanks at hard line ends, keeps wide
characters and clusters whole, copies a run of blanks as nothing. A
selection ends when an anchor's row is gone (evicted, cleared, other
screen) or a visible row inside it changes `seq` (st); rows scrolling into
scrollback keep their `seq`, so output below a selection keeps it.

**D-58 Mouse gestures** (2026-11-30). `crates/patter/src/mouse.rs`
(pure): click counting in the app (400 ms, same cell; 1, 2, 3, then 1),
the same on every platform rather than each system's setting; press
decisions (`press`); pointer to grid (`grid_pos`). Left drag: cells;
double: words; triple: lines; Alt/Option+drag: block; Shift+click: extend;
middle: paste primary; right: nothing until M6's context menu. When the
program asked for the mouse (1000/1002/1003), presses, releases, motion
(once per cell) and the wheel go to it, with Ctrl/Alt in the report;
Shift takes the mouse back (select, scroll the scrollback) and the pointer
shows the I-beam then, the arrow otherwise. Dragging past the top or bottom
scrolls every 50 ms, faster further out. Selecting sets the primary
selection (`copy_on_select = true` also the clipboard); Cmd+C / Ctrl+Shift+C
copy; Cmd+A / Ctrl+Shift+A select scrollback and screen; `paste_primary`
is bindable. Platform mouse events now carry modifiers (miniquad: tracked
from key events, `held`).

**D-59 X11 PRIMARY with patter's own connection** (2026-11-30; D-7's
fallback, chosen because the miniquad patch is not written and the code
also serves a future X11 backend). `patter-platform/src/x11_primary.rs`:
libX11 loaded with `dlopen`, a second display connection with an unmapped
window on its own thread (poll on the X socket and a wake pipe). Setting
PRIMARY takes ownership and answers `TARGETS`, `UTF8_STRING`, `STRING`,
`TEXT`; reading asks the owner (`UTF8_STRING`, 300 ms timeout) or answers
from patter's own text. Selections over 256 KiB stay in memory (no INCR).
`libc` is now also a dependency of `patter-platform` on Linux (section 12
lists it for the platform crate). Tested in CI under Xvfb (two connections
pass the selection both ways); not run on a desktop yet. Wayland's primary
selection protocol is not done: PRIMARY is in memory there, and on macOS.

**D-60 OSC 52 reads are answered without asking, until M6** (2026-11-30).
With `osc52 = "copy-paste"` the core reports the query to the host; the
reader thread cannot reach the clipboard, so `HostState` queues it and the
main thread replies (`osc52_reply`, ended by ST rather than the request's
terminator). `PLAN.md` 10.6 asks for a confirmation popup once per
session: that needs M6's popups. The default stays `copy`, so nothing can
read the clipboard unless the user turned it on.

## M6 decisions

**D-61 Turbo Ferret draws through patter's renderers** (2026-12-01; `PLAN.md`
11.3 as decided). `patter-render`'s `UiLayer` implements Turbo Ferret's
`Renderer` by recording bitmap operations and quads, each quad with its clip
rectangle; the frame carries them as a fourth stream (`Frame::ui`), drawn
after the decorations. The soft renderer specifies the drawing with
`turbo-ferret-soft`'s arithmetic (nearest texel by an exact integer
formula, color multiply rounded per channel, premultiplied over); Metal
(integer MSL) and GL (exact-float GLSL) match it exactly on the `ui_quads`
golden scene, and a one-unit rounding change fails the check. Solid fills
are textured quads on a 1×1 white bitmap every backend keeps (id 0), so
there is one code path. Bitmap ids are patter's (slots reused).

**D-62 The UI's font and skin** (2026-12-01). Turbo Ferret is built without
its `std`, `png` and `default-font` features (as `patter-font` already used
it; since D-65 `png` is on, through `turbo-ferret-ttf`'s default feature, for
color emoji), so: the UI text is the terminal's own font file (Turbo Ferret's
TrueType backend reads the first face of a collection: Menlo works) at 13
logical pixels; the skin is generated from the terminal's colors (a flat
dark skin, no images: panels a little lighter than the background, the
selection color as accent). Popups scale with the window (`Config::for_dpi`,
the skin's `base-dpi 96`). `turbo-ferret` and `turbo-ferret-ttf` are new
dependencies of the `patter` crate (section 12 lists both).

**D-63 The popups** (2026-12-01). `crates/patter/src/popups.rs` owns the
`Ui` (main thread only: it uses `Rc`), feeds it time and input, and turns
what the user did into `UiEvent`s, handled by the app after the UI call
returns (`app/ui.rs`). Input goes to an open popup first; the context menu
and message windows are modal (nothing reaches the terminal), the search
bar keeps the keys while it has the focus (Esc closes it). The menu's list
never has the focus in Turbo Ferret, so arrows, Enter and Esc are forwarded
to it (since D-140 the menu has the focus and the keys itself). Answers from menus and message windows bubble from the window, which
per-widget listeners do not hear: a global listener catches them.

- Context menu: right click (Shift+right click when the program has the
  mouse; also Ctrl+click on macOS). Copy (only with a selection; Turbo
  Ferret's item source cannot disable items, so unavailable items are left
  out), Paste, Paste Selection (not on macOS), Select All, Find…, Open Link
  (on an `http`/`https`/`mailto`/`file` OSC 8 link), Clear Scrollback,
  Reset Terminal, the font sizes, New Window. Not there yet: Reload Config
  (config reload is M9). No Cut (terminal output is read-only).
- Search bar (Find…, Cmd+F / Ctrl+Shift+F): bottom right; incremental
  (`patter_vt::search::find_all`: logical lines, so matches cross soft
  wraps; smart case; at most 20,000 matches); Enter goes to the next older
  match, Shift+Enter newer, wrapping; the current match is scrolled into
  view a third from the top; matches are recomputed when the terminal
  changes. Highlights use the frame builder's search overlays.
- Message windows: `confirm_close` (default on) asks before closing while
  `Pty::has_foreground_process` (a program other than the shell runs);
  `confirm_multiline_paste` (default off) asks before pasting several lines
  without bracketed paste, showing the first four; OSC 52 reads with
  `osc52 = "copy-paste"` are asked once per window (Allow/Deny; denied
  reads get an empty answer so the program does not wait); problems in the
  configuration file are shown at start (file name, a line each). D-60's
  "answered without asking" no longer applies.

**D-64 How the popups are tested** (2026-12-01). Unit tests drive the real
Turbo Ferret without a window: keys typed in the search field are reported
used (so they never reach the child: M6 acceptance), menus by keyboard and a
click outside, message window answers. Golden images (`tests/golden-ui`,
written by the app's tests with the soft renderer: `BLESS=1 cargo test -p
patter golden`) show the context menu, the search bar and a message window
over terminal text. They are outside `tests/golden` (whose images must each
be a render scene); the GPU side of UI drawing is covered by `ui_quads`.
`PATTER_SCREENSHOT` includes open popups.

Fixed after Steve's first try (2026-12-01): typing into the search bar did
nothing. The popups reported every key they took as used, and the platform
then drops a used key's text (D-53), so letters never arrived. `Popups::key`
now answers `None` (the terminal's key), `Some(true)` (used: no text) or
`Some(false)` (the UI's, but its text should follow); whose key it is is
decided before handling it (Escape that closes a window was otherwise
passed on). The test now checks the answer, not only that text is accepted.

Not done: a match count in the search bar; clicking the terminal does not
take the focus from the search field (Esc does); message windows are sized
by an estimate of the text width (monospace font). (All three done since:
D-137.)

## Turbo Ferret font work (2026-12-01, before M7)

**D-65 Fonts through Turbo Ferret's T-2 to T-5 and U-7** (2026-12-01).
Turbo Ferret is pinned at `7c44927` (its hand-off: `tf-tonight-done.md`,
its decisions 60 to 71). What patter does with it:

- **Tables (T-2):** `patter-font`'s own `sfnt.rs` (OS/2, post, name, head)
  is gone; `FontData` takes them from `Font::os2()`, `post()`,
  `mac_style()`, `family_name()` and `subfamily_name()`. Behaviour is the
  same (the old reader's choices are TF's), except that an OS/2 table of
  version 0 (68 bytes) is now read for weight and style, its typographic
  metrics absent.
- **Collections (T-3):** discovery indexes every face of a `.ttc`
  (`Entry::index`; index file format 4), `FontData::load_index` loads one.
  A regular face given by path (Menlo.ttc, the macOS default) takes bold,
  italic and bold italic from the other faces of its own file with the same
  family, so Menlo's real faces replace the synthesized ones without a font
  scan. A path in the configuration still means the first face.
- **CFF (T-4):** `.otf` fonts load; the refusal, its error message and the
  `--list-fonts` marker are gone. The rasterizer sink takes cubics
  (`Raster::cubic_to`) instead of TF's quadratic fallback. Golden scene
  `cff_cjk` (a CFF subset of Noto Sans CJK JP, copied from TF's tests).
- **Fonts without outlines:** `Font::parse` now accepts color-bitmap fonts
  (Noto Color Emoji). Lookups pass over them (`FontData::has_glyph` is
  false) until M7 draws their color glyphs; one as the main font is an
  error ("colour bitmaps only"). `--list-fonts` marks color fonts.
- **Default fallbacks** (STIX Two Math added after Apple Symbols later:
  "Steve's reports (2026-12-01, after M9)"): macOS: Apple Symbols, Hiragino Sans GB, Hiragino
  Sans W3, Apple SD Gothic Neo, Arial Unicode (was Arial Unicode, Apple
  Symbols): symbols first (a CJK font's arrows are full-width designs
  shrunk into a cell), CJK fonts before the catch-all, whose CJK is
  plainer. By path, so no scan at start. PingFang is not used: on macOS 15
  it is not a file under `/System/Library/Fonts` (only in a private
  framework). Linux: Noto Sans CJK SC and Source Han Sans SC before Droid
  Sans Fallback.
- **Lazy fallbacks** (a deviation: `PLAN.md` 8.3 loads the chain at start):
  the built-in fallbacks are loaded the first time a lookup reaches them
  (`patter_font::Fallback::Lazy`; the app's loader keeps what it read, so
  each font size's `Fonts` shares it). Loading all five macOS fallbacks at
  start took resident memory from 103 MB to about 175 MB (85 MB of font
  files); lazily, a Latin-only session uses 84 to 89 MB, and CJK plus
  Hangul on screen 154 MB. A missing character still loads every fallback
  once. `fallback_fonts` from the configuration are loaded at start, so a
  mistake there is reported at once. M7's emoji font (Apple Color Emoji is
  188 MB) depends on this.
- **UI fallback (U-7):** the popups get the terminal's fallback chain and
  add a fallback to Turbo Ferret (`add_font_fallback`) only when UI text
  (search text typed or given, a message's title or text) has a character
  neither the main font nor an added fallback has: Turbo Ferret copies each
  font it loads, so adding all of them would copy tens of megabytes for
  nothing. The UI's fonts come from the loaded `FontData` (a loader over
  them) instead of reading the font file again. Golden `ui_search_cjk`.
  Known gap: Turbo Ferret's TrueType backend reads the first face of a
  file, so a regular face further into a `.ttc` shows in the UI as that
  file's first face (tf-updates.md T-6).

## M7 decisions

**D-66 Color emoji** (2026-12-01; `PLAN.md` 8.7). Turbo Ferret's
`Font::color_glyph` (sbix, CBDT, COLR v0, T-5) gives the image; patter
places it:

- **Which glyphs:** a glyph is drawn as color emoji when its text asks for
  emoji presentation (`patter_font::wants_emoji`, UTS #51): VS16, or an
  Emoji_Presentation base (regional indicators included), or a pictographic
  base followed by a skin tone or a ZWJ; VS15 asks for text. Those look in
  the color fallbacks first; text looks in the outline faces first and in
  color fonts last, only those already loaded (a character only an emoji
  font has is drawn in color rather than as a box, but a text lookup never
  loads an emoji font: since the post-M8 review). Color fonts are never synthesized bold or oblique.
  Widths are the core's business and unchanged (default mode: wcwidth
  plus "VS16 makes it wide"; mode 2027: the cluster).
- **Placement:** the image at its natural size (the em size over its
  strike's), made smaller when larger than its cells (never larger),
  centred across the cells, its baseline offset kept but clamped inside the
  cell. Scaling is a box filter in integer arithmetic on premultiplied
  pixels (`color::resample`), so the image is the same on every platform.
  COLR layers in the text color are drawn black (the cache is not keyed by
  color; Twemoji uses none).
- **Atlas:** a second atlas of RGBA8 pages, numbered from
  `COLOR_PAGE_BASE` (128) so one page index space serves both; filling
  either clears both (one `generation`). `GlyphSlot::color` and
  `GlyphInstance::COLOR` (laid out at M3) carry it to the renderers.
- **Drawing:** coverage glyphs first, then color glyphs, each in frame
  order; a color texel is premultiplied-over the target exactly as UI quads
  are (`blend_over`). Metal and GL have a color fragment shader that passes
  the texel through, with (One, OneMinusSrcAlpha) blending: identical to the
  soft renderer on the three emoji golden scenes (largest difference 0).
  GL now indexes its glyph instance buffers by draw, not by page number.
- **Fonts:** a built-in emoji font is the last fallback: Apple Color Emoji
  by path on macOS; on Linux the first of Noto Color Emoji, Twemoji,
  JoyPixels found by discovery (`FontIndex::find_color`: CBDT fonts have no
  outlines, so `find` skips them). Lazy fallbacks carry a color flag
  (`LazyFace::with_color`) so a text lookup never loads an emoji font, and
  an emoji lookup never loads a CJK one.
- **Memory:** Apple Color Emoji is 188 MB and read whole when the first
  emoji is shown: resident memory 295 MB then (85 MB before). Fixing it
  needs a Turbo Ferret `Font` over mapped bytes (tf-updates.md T-7).
- **Tests:** golden scenes `emoji_cbdt`, `emoji_sbix`, `emoji_colr`
  (TF's test subsets of Noto Color Emoji and Twemoji Mozilla, copied with
  their licences); unit tests for presentation, placement, the color pages,
  text-presentation hearts, lazy color loading; the damaged-font test now
  includes the three emoji fonts (30,000 runs in release, no failure).

**D-67 Emoji sequences** (2026-12-01). A flag, a skin tone, a ZWJ sequence,
a keycap or a tag flag is one glyph in a color font, reached through its
ligatures; `patter-font/src/seq.rs` follows them for one cluster at a time
and uses the result only if a single glyph comes out (else the base
emoji). Not shaping (`PLAN.md` 8.6 stands): nothing else goes through it.

- **`GSUB`** (Noto Color Emoji, Twemoji): the ligature lookups (type 4, and
  inside extension lookups) of `ccmp`, `liga`, `rlig`, `clig`, in lookup
  order, with variation selectors left out of the input as HarfBuzz skips
  default-ignorables (Noto's 3,887 ligatures contain no U+FE0F). Noto's
  context lookups only handle invalid flag letters; not followed.
- **`morx`** (Apple Color Emoji, which has no `GSUB`): Apple's extended
  state machines, the subtable types its emoji chain enables by default:
  non-contextual (4), ligature (2), contextual (1); the insertion and
  rearrangement subtables sit behind features that are off by default.
  Subtables are chosen by the chain's default flags. Families of several
  people are assembled by `GPOS` from parts in Apple's font, so they come
  out as several glyphs and draw as their first (the base); every sequence
  with a glyph of its own works.
- **Width is unchanged:** in the default mode a sequence wider than two
  cells by wcwidth (👍🏽, 👨‍⚕️, ❤️‍🔥) is split into cells, as shells and
  readline count it, and each cell draws its own part; in mode 2027 the
  sequence is one cluster of two cells and draws as one emoji. Golden scene
  `emoji_sequences` shows both.
- **A glyph without an image** (Apple maps U+2695 to a glyph that exists
  only inside sequences) is drawn from the outline fonts, not as a box.
- **Tests:** `PatterTestEmojiSeq.ttf`, a Noto Color Emoji subset that keeps
  its `GSUB` (made with `tests/fonts/make-emoji-seq-subset.py`), checked
  against fontTools' listing of its ligatures; Apple's font on macOS
  against its own glyph names (`u1F1FA_u1F1F8`, `u1F44D.3`, ...), ten
  sequences; Apple's real `morx` damaged 5,000 times; the sequence font in
  the damaged-font test (40,000 runs). Those needing Apple's font skip
  where it is not installed (Linux CI).

**D-68 The Unicode test page, cluster layout, lazy family fallbacks**
(2026-12-01).

- **The page** (`tests/unicode/test-page.txt`, M7 acceptance): Latin with
  combining marks, CJK, kana, Hangul, Devanagari, box drawing and blocks,
  Nerd Font symbols, emoji with VS15/VS16, flags (with a tag flag), skin
  tones and ZWJ sequences, each line labelled and ended with `|`. Golden
  scenes `unicode_page` and `unicode_page_2027` draw it with the test fonts
  (two new ones: Noto Sans Devanagari and Nerd Fonts' Powerline glyphs,
  subsets made by `tests/fonts/make-script-subsets.py`); the cursor after
  every line, in both modes, is checked against columns worked out by hand
  (`unicode_test_page_cursor_positions`; all twenty matched on the first
  run).
- **Cluster layout:** a cluster's parts used to be drawn at one origin
  (right for a monospace font's combining marks, which have an advance and
  sit over their cell; wrong for a conjunct, whose consonants landed on
  each other). Now spacing glyphs follow one another, a mark with no
  advance (a proportional font's) goes at the pen after its base, a mark
  with an advance at its base's origin, and the whole is centred and fitted
  into the cells. Every earlier golden is unchanged. Not shaping: no
  reordering (ि shows after its consonant), no conjunct forms; recorded in
  the manual.
- **Mode 2027 and Indic clusters:** a cluster takes its first code point's
  width there (Contour's rule, as patter implements it since M1), so स्ते
  is one cell and drawn small. As specified; noted in the manual.
- **Lazy family fallbacks:** default fallbacks given by family name are
  looked up in the font index when a character first reaches them (one
  index shared by all of them), so a macOS start still never reads the
  index; this let the macOS list take `Symbols Nerd Font Mono` and
  `Symbols Nerd Font` (from `~/Library/Fonts`, where Nerd Fonts install).
  Checked live with the Nerd font in a scratch `HOME`. Linux's family
  fallbacks and emoji fonts go the same way.
- **Index scan memory:** D-65's discovery copied a collection once per face
  while indexing it: a first scan on macOS peaked at 870 MB. It now reads
  the file again per face (from the page cache): 438 MB, against 467 MB
  before D-65. Reading whole files is T-7's problem.

### M7 acceptance

- Unicode test page in goldens, both width modes, all checked by eye:
  `unicode_page`, `unicode_page_2027`; plus `emoji_cbdt`, `emoji_sbix`,
  `emoji_colr`, `emoji_sequences`, `cff_cjk`, `combining`. Metal and GL
  identical to the soft renderer on every scene (largest difference 0).
- Live on macOS (Metal, Apple Color Emoji, the system fallbacks): the page
  through `cat` in patter (`PATTER_SCREENSHOT`), in both modes: everything
  as in the goldens; families of several people draw as their first person
  (D-67); Nerd symbols with a Nerd font installed. **Linux (Noto Color
  Emoji): not run here**, for Steve's X11 machine (`try-me.md`).
- Cursor positions: default mode follows wcwidth plus "VS16 widens"
  (what readline and zsh count per code point; fish agrees on VS16), mode
  2027 the cluster widths: the page's snapshot test, on top of M1's torture
  suite (flags, ZWJ, skin tones, keycaps, Hangul, Devanagari, ambiguous
  width). Mode 2027 answers DECRQM (`focus_bracketed_paste_sync_grapheme_modes`).
- Ambiguous width: `ambiguous_width = 2` makes box drawing and the
  private-use symbols wide (M1, `ambiguous_width_option`), DEC graphics
  stay narrow.

Not done: shaping for Indic and other complex scripts (by design, `PLAN.md`
8.6); Apple's composed families (`GPOS`); COLR layers in the text color
(drawn black); memory of large fonts (T-7).

## M8 decisions

**D-69 Reflow on resize** (2026-12-01; `PLAN.md` 3.7). `patter-vt`'s
`reflow.rs`; `State::reflow_primary` places the result.

- **What is reflowed:** the primary screen with its scrollback, on every
  size change (also height alone: see placement). The alternate screen
  keeps st's resize (full-screen programs redraw on SIGWINCH).
- **Logical lines** are runs of rows each `wrapped` into the next, cut
  after the last row with text or a cursor (blank rows below are not
  text). Trailing blank cells of a line (no character, no attributes) are
  not text whatever their background (erasing or scrolling with a
  background color makes whole rows of them); their color becomes the
  line's fill, painted to the end of its new last row. A fill is lost when
  the text ends exactly at a row's end.
- **Wide characters never split.** The empty cell a wide character leaves
  when it does not fit at a row's end is now marked (`Attrs::WRAP_PAD`, a
  new layout bit next to `WIDE` and `WIDE_SPACER`): reflow drops exactly
  those cells and marks the ones it leaves; copy skips them (it used to
  guess from "empty and the next row starts wide", which the property test
  showed is ambiguous with a real empty cell). In a one-column grid a wide
  character becomes a blank (as st).
- **Positions:** the cursor (primary screen active) and the primary
  screen's saved cursor keep their place in the text; a pending wrap stays
  pending if the position is again at a full row's end. A position past
  its line's text (after an erase, or a cursor moved right) stays on the
  line's last row with its column clamped: no rows are made of blank
  space (st clamps too).
- **Placement:** the grid shows the last rows with the primary screen's
  cursor on it; earlier rows go to scrollback (within its limit); rows
  below a cursor near the top that do not fit are dropped (as st's height
  shrink). Growing (wider, or taller) brings rows back from scrollback, as
  kitty, alacritty and macOS Terminal do (st added blank rows at the
  bottom; height changes now follow the same placement, so a window
  getting taller shows more history). **Amended by D-101** (the fourth
  review): "the last rows" refilled a cleared screen from the scrollback
  at any resize; the grid now starts where it did.
- **Clusters and extras** are interned in the new rows
  (`Row::put_from`, CLAUDE.md trap 3).
- **Speed:** a one-row line whose text fits the new width is resized in
  place and keeps its `RowId` (the renderer's row cache survives); longer
  lines are rebuilt. With 10,000 rows of scrollback (release, M1 Max,
  `vtreplay --bench-resize`): 1.1 to 2.8 ms per resize at 80 columns, 3 to
  4 ms at 200 (rebuilding every row: 6 ms at 80). A window drag resizes
  once per frame.
- **The view and the selection:** a resize changes every row (the
  selection is dropped, as before); a view scrolled into scrollback keeps
  its offset clamped, so it may show other lines after a reflow.
- **Tests** (`crates/patter-vt/tests/reflow.rs`, `screen.rs`): the M8
  property, shrink then grow gives back every logical line cell for cell
  (text, colors, attributes, links, underline colors) and the cursor, on
  random text with wide characters, clusters, emoji, colors, links,
  background erases and line breaks (400 runs in the suite; 200,000 in
  release without a failure); the cursor keeping its place at a prompt;
  the alternate screen left alone while the primary behind it is reflowed
  with its saved cursor; wide characters not split; rows that fit keeping
  their identity. The core fuzz test (random sequences and resizes, the
  pairing invariant after every step) ran 4 minutes without a failure.
  Two st-era tests changed (narrowing now rewraps instead of cutting).

**D-70 Allocation audit** (2026-12-01; M8). Steady-state output already
allocated nothing in the core (`tools/vtreplay/tests/no_alloc.rs`, since
M1). The frame builder did: 9 allocations per frame while output scrolled
(the id index, a `taken` mask, the wanted list, the spare caches and a new
row list, rebuilt each frame to match caches to rows). They are kept as
scratch buffers in the builder now (`Scratch`), and
`tools/vtreplay/tests/no_alloc_frame.rs` checks that 2,000 steps of
scrolling colored text with a frame built after each line allocate nothing
(18,000 allocations before). The GPU backends' per-frame bookkeeping is not
counted (Objective-C and GL drivers allocate on their own).

### M8 measurements (2026-12-01, release, Apple M1 Max, macOS 15)

Core throughput (`vtreplay --bench`, 80×24, 10,000 lines of scrollback):

| Input | MB/s | Target (`PLAN.md` 3.8) |
|---|---|---|
| synthetic ASCII | 520 to 546 | ≥ 500 |
| synthetic SGR | 216 | ≥ 100 |
| synthetic Unicode (CJK, combining, emoji) | 108 | none |
| recorded `ls --color` | 433 | ≥ 100 |
| recorded vim / nvim / tmux / less / `git log --graph` | 302 / 515 / 129 / 670 / 326 | ≥ 100 |

Profile of the ASCII case (`sample`, 3 s): `print_ascii` 35%,
`Row::reset` 33% (clearing rows recycled from a full scrollback: cold
memory, so mostly cache misses), the parser 16%, C0 controls 9%. Skipping
the clear for cells about to be overwritten would need a "lazy reset"
through the ASCII fast path; at 520+ MB/s (M1 measured 502 to 1,110 by line
length) the benchmark does not justify it (`PLAN.md`: optimize what the
benchmarks justify).

Frame builder (`bench_frame`, 300×80, 18,032 glyphs): full rebuild 268 µs
(target 1 ms), one-row change 20 µs (target 50 µs), scroll by one line
5 µs. Reflow (`vtreplay --bench-resize`, 10,000 rows): 1.1 to 2.8 ms per
resize at 80 columns, 3 to 4 ms at 200.

Against other terminals (2026-12-01; `cat` of a file inside each
terminal, `/usr/bin/time`, best of three, 100×30 cells, Menlo 13 pt, no
configuration, M1 Max, macOS 15; lower is better):

| File | patter | Alacritty 0.17.0 | kitty 0.51.1 |
|---|---|---|---|
| 64 MB of source-like ASCII lines | 0.47 s | 0.96 s | 0.57 s |
| 32 MB of `ls --color` output | 0.28 s | 0.49 s | 0.31 s |
| 16 MB of CJK, combining marks and Hangul | 0.26 s | 0.24 s | 0.17 s |
| the same with emoji and flags | 0.29 s | 0.23 s | 0.17 s |

patter is fastest on ASCII and colored text; kitty is clearly faster on
CJK and emoji (about 1.5×). Part of patter's emoji time is reading Apple
Color Emoji whole (tf-updates.md T-7); the rest of the CJK gap is frame
building for rows of non-ASCII cells (the core alone parses that file at
133 MB/s), a candidate for M9 or later. (It was not: see "Closing the CJK
gap" below.) A `cat` timing also rewards
drawing fewer frames during a flood (kitty waits `repaint_delay`, 10 ms,
between redraws; patter draws up to 100 per second). Alacritty was built
from source (`cargo install alacritty`: Homebrew disabled its cask, it
fails Gatekeeper); kitty from Homebrew, run with `--config NONE` and
`macos_quit_when_last_window_closed=yes`. Not measured yet: st (Linux),
Steve's X11 machine.

## M9 decisions

**D-71 The kitty keyboard protocol** (2026-12-01; `PLAN.md` 6.4).

- **Core** (`patter-vt`): `CSI > flags u` pushes, `CSI < n u` pops (more
  than were pushed: flags 0), `CSI = flags ; mode u` sets the current flags
  (1 exactly, 2 adds, 3 removes), `CSI ? u` answers `CSI ? flags u`. Each
  screen has its own stack (the spec's "must"), 16 entries deep, the oldest
  evicted; RIS empties both. The active screen's flags are
  `Modes::kitty_keyboard`. Only the five defined bits are kept.
- **Encoding** (`input::encode_kitty_key`): flags 1 (disambiguate), 2
  (event types), 4 (alternate keys: the shifted key), 8 (all keys as escape
  codes) and 16 (associated text). Checked against kitty's own encoder:
  `tests/data/kitty-keys.txt` is what kitty 0.51.1 sends for 13,608
  combinations of keys (letters, digits, punctuation, space, every
  functional and keypad key), modifiers, flags and press/repeat/release
  (made by `make-kitty-keys.py` through `kitty +runpy`), and
  `tests/kitty_keys.rs` requires the same bytes for each of the 12,852 that
  apply. Two parts are left out: modifier keys themselves (reported with
  flag 8: the platform does not say which modifier key changed), and flags
  2 or 4 without 1 or 8, which enhance only keys already sent as escape
  codes. There patter keeps its st-style legacy encoding, which differs from
  kitty's own legacy encoding in details such as Shift+Enter; programs push
  1 or 8.
- **The app** (`keys.rs`): with the protocol on, text keys alone or with
  Shift still type through their text event (input methods keep working)
  unless flag 8 asks for every key as an escape code; everything else is
  encoded at the key and reported used, so its text is dropped. Releases
  (flag 2) come from the platform's key-up events, not while a popup is
  open. macOS: an Option key that composes characters is not Alt; one set
  as Alt (`macos_option_as_alt`) is. Cmd stays the application's. Text for
  flag 16 is the key's character (with Shift: US layout pairs, as
  `config::shifted`); a composed character under flag 8 goes as plain text.
- **Acceptance:** neovim 0.12 pushes flag 1 at start and pops it at exit,
  and receives kitty's Ctrl+I as `<C-i>` and Tab as `<Tab>`
  (`neovim_uses_the_kitty_keyboard_protocol`, through the headless shim).
  Helix: not installed here; for Steve's checklist.

**D-72 Prompt marks (OSC 133)** (2026-12-01; `PLAN.md` 6.6). The marks
are bits on the row the cursor is on (`Row::marks`: A prompt, B input,
C output, D end; the exit status of D is not kept), so they scroll into
scrollback with their rows, leave with a recycled row, and move through a
reflow to the row where their row's text starts. `Terminal::prompt_line`
finds the nearest prompt above or below a line; `scroll_to_line` puts a
line at the top of the view. The app's `previous_prompt` / `next_prompt`
(Cmd+Shift+Up/Down on macOS, as iTerm2; Ctrl+Shift+Z/X elsewhere, as
kitty) jump from the top of the view; past the last prompt, back to the
live screen. "Select the command's output" (PLAN mentions it) is left for
later: the marks it needs are there.

**D-73 Links** (2026-12-01; `PLAN.md` 11.4). `patter_vt::links::link_at`
finds the link under a cell over its logical line (so across soft
wraps): the cell's OSC 8 hyperlink with every neighbouring cell carrying
the same one, else a URL in the text (`http://`, `https://`, `file://`;
no regular expressions: the run of URL characters around the cell from a
scheme at or before it, trailing `.,:;!?'` and a closing bracket without
its opening one left out). The app looks while the link modifier is held
(Cmd on macOS, Ctrl elsewhere): the link is underlined (`Overlays::link`,
foreground color) and the pointer is a hand; a click opens it, before the
program's mouse reporting (the modifier says what is meant). Only `http`,
`https`, `mailto` and `file` open (as before for OSC 8). The context
menu's Open Link takes plain URLs too. Golden scene `link_hover`.

**D-74 Configuration reload** (2026-12-01; `PLAN.md` 11.2). From the
context menu (Reload Configuration), the `reload_config` action (unbound
by default) and SIGUSR1. `patter_pty::on_sigusr1` installs a handler that
only writes a byte to a non-blocking self-pipe; a thread reading it calls
back. The app installs it first thing in `main`, before the child starts:
a signal before the window existed killed patter (the default action;
found by the live check). The callback sets a flag and wakes the main
thread, which reloads at its next frame. A reload reads the file again
(`--config` if given), reloads fonts only if a font key changed, takes
`font_size` only if it changed and `-s` was not given (a zoom survives
otherwise), and hands the terminal new options through
`Terminal::set_options`: a color or the cursor shape takes the new
configured value only if it still had the old one, so what a program set
(Steve's shell sets its palette with OSC 4) stays. The scrollback size
and limits apply to new windows. Problems show as at start; an unreadable
file changes nothing. Not reloaded: the popups' skin colors (built once;
done since, D-136).
Checked live: a background color changed and SIGUSR1 sent from the child,
the screenshot shows the new color.

**D-75 Packaging, man page, size** (2026-12-01). `packaging/macos/`:
`Info.plist` (identifier `io.github.sstanfield.patter`, minimum macOS 11)
and `make-app.sh`, which builds `target/release/Patter.app` with the
stripped binary and an icon drawn by `make-icon.py` (a dark rounded
square with a prompt; no image checked in; since D-138 a λ prompt, the
icons made once and checked in, the script gone), signed ad hoc. An app started
from the Dock or the Finder gets `/` as its directory: the shell then
starts in `$HOME` (`main::start_dir`). `packaging/linux/patter.desktop`
(category TerminalEmulator, class `patter`). `docs/patter.1` in mdoc,
clean under `mandoc -T lint -W warning` (plain `-T lint` adds a style
note when st(1) is not installed). The README lists every configuration key
(a test checks it against `--print-default-config`) and summarizes the
escape sequences, pointing to the full table. Binary size, release,
stripped (macOS arm64): 2,712,240 bytes (2.6 MB, under PLAN's ~3 MB).

### M9 acceptance

- Kitty keyboard protocol: neovim 0.12 detects and uses it, Ctrl+I and
  Tab distinguished (`neovim_uses_the_kitty_keyboard_protocol`). Helix not
  installed here (Steve's checklist).
- A full vttest run is recorded: `design/vttest/` (tests 1, 2, 8 in full;
  3, 6, 11 their menus), reviewed screen by screen and against tmux: no
  screen wrong. DECCOLM stays ignored as in st (no 132 columns, no clear);
  the 132-column screens and the borders left on test 1's autowrap
  screens follow from that.
- Binary size: 2.6 MB stripped (macOS arm64), under ~3 MB (D-75).
- The README documents every configuration key (checked by a test) and
  the supported escape sequences, with the full table linked.
- Not done here: a Wayland testing round (no hardware); `--install-terminfo`
  and Metal by default were done earlier (M4, D-52).

### Closing the CJK gap (2026-12-01, after M9)

The CJK and emoji gap to kitty was not frame building. A sample of
patter during a CJK flood showed the reader thread parsing only half the
time and waiting in `poll`/`read` the other half: a macOS terminal holds
about 1 KiB and hands over at most that per read, so while patter parsed a
kilobyte the child sat blocked on a full buffer, and reading and parsing
never overlapped (ASCII parses fast enough for it not to show). Now
(`io.rs`, `spawn_reader`) one thread only reads, into a queue of at most
1 MiB (`READ_AHEAD`: past it the child waits, so Ctrl+C still acts within
milliseconds), and a second parses up to 64 KiB at a time from it; the PTY
reader also takes whatever else is ready after each read (`Reader::drain`).
Same method as the M8 table (best of three):

| File | patter before | patter now | Alacritty 0.17.0 | kitty 0.51.1 |
|---|---|---|---|---|
| 64 MB ASCII | 0.47 s | 0.47 s | 0.78 s | 0.57 s |
| 32 MB `ls --color` | 0.28 s | 0.27 s | 0.47 s | 0.29 s |
| 16 MB CJK, combining, Hangul | 0.26 s | 0.15 s | 0.22 s | 0.15 s |
| the same with emoji and flags | 0.29 s | 0.18 s | 0.22 s | 0.15 s |

patter is now level with kitty on CJK and within 0.03 s with emoji (the
rest is reading Apple Color Emoji, tf-updates.md T-7), and fastest on the
others.

## Review (2026-12-01, after M9)

Four independent reviewers (the kitty keyboard protocol; prompt marks,
links and reflow; reload, signals and packaging; a cross-cutting bug
hunt), each confirming findings with a failing test. Fixed, each with its
test:

- **Security: XTGETTCAP echoed input.** A capability name that was not
  hex was copied into the reply unchanged, and a DCS keeps CR: output could
  type a command line into the shell (`printf '\033P+q\rtouch x\r\033\\'`;
  the class of iTerm2's CVE-2022-45872). Only hex names are echoed now
  (`xtgettcap_does_not_echo_names_that_are_not_hex`). No other reply
  echoes what a program sent: DECRQSS answers from patter's own state, the
  OSC colour replies format patter's own values.
- **Lock held for seconds:** `CSI 65535 b` (REP) printed 65,535 times;
  64 KiB of them parsed in 5.6 s with the terminal locked, freezing the
  window. REP now prints a screenful and the remainder modulo a row
  (`State::rep_count`: the result is the same as printing every one,
  checked against literal printing), through the ASCII fast path when it
  can. CHT and CBT stop at the margin.
- **Search** kept the oldest 20,000 matches when there were more, so
  nothing on the screen was highlighted and the search jumped thousands of
  lines up; it now scans newest first and keeps the newest.
- **Prompt marks:** ED (`clear`, Ctrl+L) left the erased rows' OSC 133
  marks, so output later written there counted as prompts.
- **Links:** the padding a wide character leaves at a wrapped row's end
  cut URLs and OSC 8 links in two; a URL lost its clusters' combining marks
  (the link opened was not the text shown); OSC 8 pieces with the same
  `id=` (drawn with a style change between) were separate links; and the
  lookup walked the whole logical line on every mouse move with the link
  modifier held (10 ms for one line of 10,000 rows): it looks 32 rows each
  way now. `links.rs` builds its line with `search::push_row`, so the two
  agree on padding and clusters.
- **Kitty keyboard (app):** on macOS, Option stopped being Alt on keys
  that type no character once a program pushed flag 1 (Option+Backspace,
  Option+Left lost their Alt); under flag 8 an Option-composed character
  (å, dead keys) was sent as its key and the text dropped; and releases went
  to the program for keys whose press it never got (a binding's key such
  as Shift+PageUp, the Escape that closed a popup). `Keyboard` now
  remembers the keys whose press the program got (at most 16) and sends
  releases for those only; a reload keeps them.
- **Reload:** a changed `font_size` did not move the size Cmd/Ctrl+0
  returns to; fonts that failed to load left the new font settings in
  place, so the next reload never tried them again (the old fonts and their
  settings stay now, and the message says so); a new window lost
  `--config`, `-f` and `-s`. The manual lists `term` and `backend` with the
  settings that need a new window.
- **Packaging:** the Linux window class was miniquad's
  "miniquad-application", so `StartupWMClass=patter` never matched and
  Wayland's app id was wrong; `-c` did nothing. `WindowConfig::class`
  (default `patter`, `-c` sets it) goes to miniquad. `make-app.sh` copied
  from `target/` even when `CARGO_TARGET_DIR` moved the build.

Not changed: SIGUSR1's reader thread ending on EINTR (the handler is
installed with `SA_RESTART`, so reads are not interrupted), and a failed
`sigaction` leaving the pipe set (it does not fail for SIGUSR1).
`set_options` replacing a program's value that equals the old configured
one (nvim's `CSI 2 q` with `cursor_shape = "block"`) is D-74's rule:
patter cannot tell them apart.

Later, noted by the reviewers:

- The search bar runs `find_all` again on every frame with damage while it
  has text: 11 ms at 10,000 lines, 113 ms at 100,000 (200 columns). Once
  the scrollback is full, absolute line numbers shift with each new line
  and the current match is lost. Both want incremental search keyed by
  `(RowId, seq)` (also what a multiplexer would reuse). **Done since**
  (D-90: `patter_vt::search::Search`, shared with pitter).
- Memory bounds: OSC 8 links are one `Arc` each with a URI up to 4 KiB,
  up to `cols + 16` per row, with no total cap; reflow of one very long
  logical line builds a vector of every cell. (Done since: D-141.)
- Kitty protocol details outside the spec: non-US layouts under flag 8
  (the key code is the US position), releases of keys an input method
  used while composing. (Closed: documented in `escape-sequences.md`,
  "Where terminals disagree".)
- OSC 52 replies always end with ST, even after a query ending with BEL
  (done since: D-144);
  clipboard reads are answered after later queries (DA1 used as a
  sentinel arrives first).

## Steve's reports (2026-12-01, after M9)

**D-76 Emoji sequences are two cells in the default mode too** (revises
D-16). From the macOS emoji picker, 👍🏽 showed as a thumb and a skin-tone
swatch (Apple Color Emoji draws a lone modifier as a coloured square),
where iTerm2 shows one emoji. iTerm2, Terminal.app, kitty, WezTerm and
Node's `string-width` (Claude Code, Ink apps) all make an emoji sequence
one emoji two cells wide; only `wcswidth` (zsh, readline) adds 2 + 2. Now,
in the default mode, a cluster starting with an emoji is two cells when it
continues with VS16 (as before), a skin-tone modifier (U+1F3FB–U+1F3FF) or
an emoji after ZWJ: 👍🏽, 👩🏽‍💻, 👨‍👩‍👧 and ❤️‍🔥 are each one emoji. A
narrow base in the last column stays narrow rather than lose the code
point (as VS16 did). Everything else in D-16 stands (Indic conjuncts,
combining marks, flags). The cost: zsh counts 4 for 👍🏽 and 6 for a
family, so editing a command line holding them can leave the cursor two
cells off, as in iTerm2. Tests: `skin_tone_modifier`,
`zwj_family_in_default_mode_is_one_wide_emoji`, the Unicode test page's
cursor columns (now equal in both modes for its emoji lines), goldens
`emoji_sequences` and `unicode_page`.

**D-77 Glyph coverage blends in whole bytes** (revises D-40's arithmetic).
The GL check on Linux (Mesa 26.2, OpenGL 4.6) failed 18 scenes, every
difference exactly one level, all on text over a colour: the glyph shader
gave the blender `c · a / 255²`, a fraction, which that GPU rounds (or
dithers) before blending, where the soft renderer rounded once over the
whole sum. Color glyphs and UI quads, whose sources are whole bytes,
matched exactly. Now text is the same as those: `c` premultiplied by the
coverage in bytes (`mul255`, `round(c · a / 255)`), then `blend_over`. In
the soft renderer, the GL shader (exact `idiv`) and the Metal shader. The
goldens moved by one level in a few pixels; the ones that changed (596 in
`selection`, 188 `search`, 165 `colors`, 40 `reverse_video`, 13
`glyph_order_pages`) are exactly the pixels Steve's GPU drew differently.
Metal and macOS GL still match exactly; the Linux check needs a rerun.

**⏺ was a missing-glyph box.** Claude Code's bullet (U+23FA) and the
other media symbols (⏵ ⏸ ⏻) are in no built-in fallback on macOS: Menlo,
Apple Symbols and the CJK fonts lack them; Apple Color Emoji has them only
as emoji (an earlier build drew them from it, squeezed into one cell).
STIX Two Math (`/System/Library/Fonts/Supplemental/STIXTwoMath.otf`,
shipped with macOS) has them as text, so it joins the macOS list after
Apple Symbols; on Linux the family "STIX Two Math", if installed, after
Noto Sans Symbols 2. Test: `macos_fallbacks_have_the_media_symbols`.

**The Ctrl+Shift shortcuts on every platform** (Steve, 2026-12-01: to
switch between macOS and Linux without changing habits). The Linux set
(Ctrl+Shift+C/V/A/F/N/=/-/0/Up/Down/Z/X, Shift+Insert) is now bound on
macOS as well, alongside the Cmd keys. macOS reports keys by their US
position (`KeyCode::Char('c')` with Ctrl+Shift), as X11 does, so one set
of chords matches both; Ctrl and Shift chords reach the app past AppKit's
key equivalents (native macOS backend). A program using the kitty protocol no longer
sees those chords on macOS, as on Linux. Test:
`ctrl_shift_shortcuts_work_everywhere`.

## Review (2026-12-01, third: security and a cross-check against other terminals)

Steve asked for another review with security in mind, checked against the
problems other terminals have had. Done as before (three reviewers in
worktrees: the core; the app and PTY; platform, renderers and fonts), plus
a pass by hand over the two classic holes: what the terminal writes back to
the program, and what a click on a link runs. 35 entries below (some hold
several fixes), each with its test unless said otherwise. Three are
decisions (and D-81 followed from the "Later" list):

**D-78 What opening a link does** (`crates/patter/src/links.rs`). A link's
target is the program's choice (an OSC 8 hyperlink shows any text over any
URI) and went straight to `open` / `xdg-open`, which do whatever the
system does with it: for a local file that can mean running it (a
`.command` or `.terminal` file, an application bundle, a `.desktop`
launcher). This is the class of kitty's CVE-2025-43929, Konsole's
CVE-2025-49091 and iTerm2's CVE-2023-46321. Now:

- `http`, `https` and `mailto` URIs go to the opener as they are; a URI
  with a control character is no link.
- A `file` URI must name this machine (no host, `localhost`, or
  `gethostname`, with or without the domain). One of another machine (`ls
  --hyperlink` over ssh) is not opened: a message names the machine and
  the path (`Dialog::LinkElsewhere`).
- The path is percent-decoded (an encoded extension hides nothing; a NUL
  refuses it; `#L10` and `?x` are dropped) and resolved (`canonicalize`: a
  symbolic link is judged by what it points to, and the opener gets the
  path that was looked at, not the URI).
- It is opened only if opening cannot run it. An executable file, a
  launcher by its extension (`LAUNCHERS`: also those that need no
  executable bit: `.terminal`, `.inetloc`, `.webloc`, `.jar`, `.desktop`,
  installers, disk images) and, on macOS, any directory with an extension
  (bundles) are **revealed** instead: `open -R` (selected in the Finder),
  or on Linux the folder is opened. Nothing is asked: revealing is always
  safe, and the user can still open it there.
- `Platform::open_path(path, reveal)` is new; the policy is the app's.

Left: between the check and the opener the file could be swapped (needs
local write access to the path); `mailto:` goes to the mail program
whatever its parameters. A link's target is shown before the click since
D-81.

**D-81 A link's target is shown before the click** (2026-12-01, after
the review, at Steve's request). An OSC 8 link can read
`https://bank.example` and lead anywhere; other terminals show the target
while hovering, and patter showed nothing. Now a status line says where
the link leads while the pointer is on it with the link modifier held,
and while the context menu is open on one (the two ways to open a link):

- **What it says** (`links::describe`): what `target` decided, in
  words. A URL as it is; a local file as its resolved path, with "(a
  program: shown, not opened)" when it is only revealed; "(another
  computer: not opened)"; "(not opened)" for anything else. Controls,
  zero-width characters, direction marks and overrides, the soft hyphen
  and tag characters are shown as U+FFFD: nothing in the address is
  invisible or reordered (patter draws cells left to right; there is no
  bidi to abuse, and the hidden characters are the rest of that trick).
  Not done: a mixed-script host name (Cyrillic `е` in `example`) is
  shown as it is, as text; browsers show punycode there.
- **Where** (`Overlays::status`, a `StatusLine`, drawn by the frame
  builder as cells in the terminal's font): over the top row when the
  pointer is in the lower half of the grid, else over the bottom row, so
  it covers neither the link nor, mostly, the menu; from the left, a
  blank cell each side, in inverse colors (the default foreground as
  background), cut with `…` (the start of an address is the part that
  matters). It replaces what the row shows there, its underline and the
  cursor included, and takes a wide character's second half with the
  first. Not a Turbo Ferret popup: it has to appear with no delay, stay
  out of the pointer's way and never take input.
- Tests: `the_status_line_says_where_a_link_leads`, `the_status_line_
  covers_its_row_and_is_cut_to_it`, `the_status_line_keeps_away_from_
  the_pointer`; golden scenes `link_status`, `link_status_cut`,
  `link_status_short` (Metal and GL match them); `cache_fuzz` draws
  random status lines.

**D-79 No control characters inside a bracketed paste** (changes
`PLAN.md` 10.5, which removed ESC only). A Ctrl+C (0x03) in pasted text
interrupts zsh and bash in the middle of the paste: the terminal driver
sends SIGINT before the shell reads the byte, the shell drops the paste,
and the rest of the text is read as typed, a command line with its Enter
included. Reproduced in the shim with both shells (`echo one^Cecho
BROKE-OUT` ran the second command). Now every C0 control except tab and
newline, DEL, and the C1 controls (U+0080 to U+009F) are removed inside
the brackets, whatever `paste_sanitize` says (it is for programs without
bracketed paste), as xterm, VTE and Alacritty do. Test:
`bracketed_paste_cannot_be_escaped`.

**D-80 The session ends when the child exits.** Readers of the PTY
report the end of output once the child has exited and nothing is left
to read, not only when the terminal closes. On Linux a pseudo-terminal
is not hung up when its session leader exits, so a job the shell left
behind (`sleep 1000 &`, `gitk &`, then `exit`) kept the terminal open
and the window stayed, with no shell. A thread per `Pty` watches the
child with `waitid(WNOWAIT)` (it does not reap: `wait`, `child_exited`
and `Drop` are unchanged) and closes a pipe the readers poll; output
still on its way gets 30 ms. **Not seen failing here** (macOS revokes
the terminal, so the test passes before and after): Steve's Linux run
of `cargo test -p patter-pty` is the confirmation.

Security, besides D-78 and D-79:

1. The OSC 52 "Allow clipboard reading?" question (only with `osc52 =
   "copy-paste"`) appears when a program likes: the user's next Enter or
   Space pressed "Allow" and the clipboard was sent at once. Keys no
   longer answer it (Escape denies); the mouse does.
   `typing_does_not_allow_clipboard_reading`.
2. The multi-line paste question counted lines with `str::lines`, which
   does not know a bare CR, which the paste sends as Enter: text with CR
   line ends ran three commands unasked. It also cut long lines at 60
   bytes with no mark, hiding a command after a run of blanks. Lines are
   counted as Enters; a cut line ends with `…`; control characters show
   as signs. `the_paste_question_counts_lines_as_enters_and_shows_what_
   was_cut`.
3. OSC 52 read replies went around the reply limit (a flood of queries,
   each answered with the whole clipboard); they are replies like the
   others now.
4. OSC 7's directory for New Window is only taken from a URI of this
   machine, decoded strictly (`%+f` was a byte; `%00` made the spawn fail
   silently). `the_osc7_directory_must_be_on_this_machine`.
5. An `ESC k` title starting with `52;` got OSC 52's limit: a megabyte
   of title to the window system, copied by each `CSI 22 t`.
   `an_esc_k_title_starting_with_52_keeps_the_osc_limit`.
6. X11: a middle click pasted patter's own older selection whenever
   reading PRIMARY failed (the owner slow, or its selection sent in
   pieces): a command line selected an hour ago instead of nothing. Now
   only what the owner gives, or patter's own when it was too big to
   offer and nobody has selected since (`primary_text`). A property with
   more than was asked for is refused, not pasted in part; a
   `SelectionClear` from before a newer `Own` no longer disowns it. By
   reading and type-checking for Linux: `primary_between_two_clients`
   needs an X server.
7. macOS: text from the input system with an unpaired surrogate was
   undefined behaviour in objc2's `to_string` (NULL from `UTF8String`
   made into a slice): an abort in debug builds, the string lost in
   release. Read as UTF-16 now. `text_with_an_unpaired_surrogate_keeps_
   the_rest`.
8. Variables describing the terminal patter was started from no longer
   reach the child: `TMUX`, `TMUX_PANE`, `STY`, `WINDOWID`, `TERMCAP`,
   `ITERM_*`, `KITTY_*`, `LC_TERMINAL*`, `VTE_VERSION` and the like
   (`STALE_VARS`). `the_environment_does_not_describe_another_terminal`.
9. Font discovery read anything named like a font: a FIFO blocked the
   scan (on the main thread) for ever. Regular files up to 1 GiB only.

Checked and sound: everything written back to the program (DA, DSR,
DECRQM, DECRQSS, XTGETTCAP, XTVERSION, the kitty query, OSC 4/10/11/12
queries, OSC 52) is built from state or from parsed values, never from
the program's own bytes, and there is no title report (`CSI 21 t`: the
hole of xterm, rxvt, Ghostty and iTerm2 at one time or another); ENQ has
no answerback; synchronized output times out; `--install-terminfo`
writes no file in a shared directory; descriptors are close-on-exec;
nothing between fork and exec allocates; a reply flood stays near 1 MB
queued.

Denial of service (the terminal locked or memory growing from output):

10. REP in insert mode shifted the row for every character (5.3 s of
    lock per 64 KiB of `CSI 9999 b` at 300×80), and without autowrap
    rewrote the last column through the row's side table (15.7 s). REP
    now works row by row (`State::repeat`): one shift per row in insert
    mode, the count cut at the last column without autowrap. On an odd
    width a wide character's REP left old text in the last column of
    rows that literal printing scrolls out: two screenfuls there.
    `rep_floods_stay_fast_in_insert_mode_and_without_autowrap`,
    `rep_equals_printing_in_every_mode` (random cases against literal
    printing in every mode; 30,000 in a long run).
11. Reflow placed OSC 133 marks with a pass over all of them per cell:
    one long line with a mark on each row took 3 s to resize.
12. The link lookup counted brackets again for each trailing one it cut:
    57 ms per mouse move on a URL followed by rows of `)`.
13. Word selection in a one-column alternate screen underflowed (a hang
    in release builds).
14. The glyph caches kept every cluster that draws nothing (they take
    no atlas room, so the atlas filling never dropped them): 43 MB for
    2.5 MB of output, without limit. All three caches are capped
    (`CACHE_CAP`).
15. The configuration's duplicate check was quadratic (20,000 entries:
    seconds); a set now.

Behaviour:

16. **A scroll region from the top row feeds the scrollback** (rows kept
    below it: a status line, apt's progress bar), as in xterm, VTE and
    Alacritty and as `PLAN.md` 3.3 says ("rows that scroll off the top
    of the primary screen"). They were dropped: the old test
    `partial_scroll_region_does_not_feed_scrollback` asserted it, and is
    now `a_region_from_the_top_row_feeds_scrollback`.
17. **The child gets a UTF-8 locale when none is inherited** (patter
    started from the Finder or the Dock: `ls` showed `caf??`): `LANG`
    from the system's locale (`NSLocale`) if installed, else
    `en_US.UTF-8`, else `C.UTF-8`. `LC_ALL`, `LC_CTYPE` or `LANG` set by
    the user stay.
18. The terminal is told its input is UTF-8 (`IUTF8`): Backspace in a
    line the terminal driver reads (a password prompt) erased one byte
    of a character.
19. Clear Scrollback and Reset Terminal were bytes fed through the
    parser, which is often in the middle of the program's own sequence
    or character at that moment: `196mred` printed as text. They are
    `Terminal::clear_scrollback` and `Terminal::reset` now; Reset also
    abandons a string that never ended (what a user resets for).
20. A skin-tone modifier (D-76) joined any character with the Emoji
    property: `1`, `#`, `*`, ©. Only an Emoji_Modifier_Base now (a new
    property bit from `ucdgen`).
21. A pictograph that is text by default and that only the emoji font
    has (🛠; ⏺ before STIX was added) was a missing-glyph box until some
    emoji had loaded that font, and stayed one after (the miss was
    cached). Emoji and pictographs load the emoji font when nothing else
    has them.
22. A padding mark was set on a row that does not wrap (the last line
    below a scroll region); reflow then counted the cell as text.
23. `Pty::spawn` failed when patter's own working directory had been
    deleted (also a New Window from such a patter): the child starts at
    home or `/`.
24. No context menu over a question (its entries acted with the question
    open). Key and mouse releases are handled while a popup is open (a
    key or button the program saw go down stayed down for it; a drag
    stayed selecting). Losing focus clears the link hover.
25. New Window passes `-c` and `-g` on. Closing asks under `-e program`
    when the program is not a shell (`is_shell`).
26. Replies were dropped while more than 1 MiB of anything waited for
    the child, a large paste included; only replies count now.
27. The visual bell's blend left the frame non-opaque (alpha 207; on a
    composited X11 or Wayland desktop the window would flash
    see-through) and had no specification. It is premultiplied like
    glyphs and UI quads (`patter_render::flash_premultiplied`), and the
    GPU checks cover it (`check_flash`).
28. A preedit on the last row cut link underlines on other rows.
29. X11 and Wayland: a wake from the parser thread called miniquad's
    `schedule_update`, whose lock miniquad's main loop reads with
    `try_lock().unwrap()`: a rare panic of the main thread, for a call
    that does nothing without a blocking loop (tf-updates.md M-9).
30. macOS: a draw asked for before the wake source existed was recorded
    as pending with nothing signalled; later requests were no-ops.
31. A byte-order mark at the start of the configuration file lost its
    first line.
32. GL: each glyph run's instance buffer started at 1024 instances and
    was kept (42 MiB for a screen of CJK text over three atlas pages);
    runs after the first start at 16. Not tested (needs a GL context).

Tests kept from the reviewers: `crates/patter-vt/tests/fuzz_more.rs`
(run on demand: split-feed equivalence, text and cursor across reflow,
the readers and more invariants on random screens) and
`crates/patter-render-soft/tests/cache_fuzz.rs` (a long-lived builder
against a fresh one, pixel for pixel).

Later, noted and not done:

- A link's target was not shown before the click: done since (D-81).
  Left of it: mixed-script host names are shown as they are.
- Text on several atlas pages is drawn in one run per change of page
  (frame order, the post-M8 fix): thousands of draws for a screen of
  CJK text over three pages. Draw page by page where no glyphs of
  different pages overlap.
- REP of a non-ASCII character still costs about 1 s of lock per 64 KiB
  of `CSI 9999 b` at 300×80 (0.1 to 0.2 s at 80×24): a screenful of
  `print` calls per sequence. Writing the cells directly per row would
  bring it to the ASCII path's 80 ms. (Done since: D-143.)
- A configuration reload does not reach the popups (their colors and
  fonts are from the start). (Done since: D-136.)
- X11 PRIMARY: a late answer to a read that timed out is taken as the
  answer to the next read.
- Not confirmed on Linux then (no machine here): D-80, the X11 PRIMARY
  changes, the wake change, the visual bell's blend and the GL buffer
  size. Since 2026-12-02 the tests (D-80's and PRIMARY's among them) run
  on the X11 machine and pass; what needs eyes is still in `try-me.md`
  section 11.

## The version stamp, About and Help (2026-12-01, at Steve's request)

**D-82 patter has its own version, stamped with what it was built from.**
`crates/patter/build.rs` (after overlords' `build.rs`) puts into the
program: `PATTER_COMMIT` (`main 9056171+`: the branch, the commit, `+` if
the sources differ from it), `PATTER_BUILD` (`release,
aarch64-apple-darwin, 2026-12-01 18:05 UTC, rustc 1.100.0`: the profile,
the target, when, the compiler; `SOURCE_DATE_EPOCH` fixes the time), and
the Turbo Ferret commit and miniquad version it is built with (read from
the workspace's `Cargo.toml` and `Cargo.lock`). `about.rs` holds them;
`patter --version` prints them in one line.

- "The sources" are every crate's `src`, `Cargo.toml` and `build.rs`, the
  terminfo entry and the workspace's manifest and lock file: a change to a
  test, an example or a document neither marks the build `+` nor runs the
  script again. A commit does (the script watches git's `HEAD`, `index`
  and refs).
- **The version departs from the workspace's.** `crates/patter/Cargo.toml`
  has its own `version` (0.2.0 with this change); the library crates stay
  at the workspace's 0.1.0. One number to bump, and the libraries' version
  requirements on each other (`version = "0.1.0"` in
  `[workspace.dependencies]`) do not have to follow it.
- **The rule (Steve):** every commit that changes the program bumps it,
  in the same commit: the patch number for a fix or a small change, the
  minor number for a feature or anything bigger. A commit of documents
  only leaves it. `CLAUDE.md` has the rule and the two commands.
- `packaging/macos/make-app.sh` takes the bundle's version from the same
  line.
- **Programs are told the same number.** XTVERSION and DA2 reported the
  core crate's version and `TERM_PROGRAM_VERSION` the PTY crate's (both
  0.1.0 whatever patter was). The core takes the version from its embedder
  now (`TermOptions::version`; DA2's number is `major*10000 + minor*100 +
  patch`, each part at most 99), and `main` sets `TERM_PROGRAM_VERSION`.

**D-83 The context menu keeps its shape and shows the keys; Help and
About.** The menu left Copy out when nothing was selected (Turbo Ferret's
string items cannot be disabled: tf-updates.md U-1), so Steve did not find
it. Now:

- Copy is always first, dimmed without a selection. A dimmed entry is not
  highlighted, the arrow keys pass it and a click on it does nothing
  (Turbo Ferret's disabled state does all three).
- Each entry shows the key bound to its action, at the right, dimmer:
  `Config::shortcut(action)`, so a binding of the user's shows instead of
  the default, and an entry whose action has no key shows none. Of several
  chords the first shown is the user's newest, then the defaults with the
  Cmd one first on macOS (`Cmd+C` there, `Ctrl+Shift+C` on Linux; both
  work on both since the Ctrl+Shift set was bound everywhere).
  `Chord::label` names the modifiers as the platform does (Cmd and Option;
  Super and Alt). Words, not the Mac's symbols: the UI's font is the
  terminal's, which may lack them.
- The entries are patter's own item source and row widget (`MenuSource`,
  `MenuRow` in `popups.rs`: a label and a shortcut in a layout that takes
  no input, after Turbo Ferret's `SelectItemWidget`). Since D-140 they are
  Turbo Ferret's string items, which have both now. What the menu offers
  is `menu_items` in `app/ui.rs`, pure and tested; a golden image has the
  whole menu in a window of 80×24.
- **Help** opens a window with the keys as they are bound now (up to three
  chords per action; an action without a key is left out), the search
  bar's keys and the mouse gestures (`about::help_text`). **About patter**
  opens one with the version, the stamp of D-82 and the window's state:
  the renderer and its device, the window system, the size in pixels and
  the scale, the grid and the cell, the font, the scrollback in use, the
  program and its process id, `TERM`, and the configuration file
  (`about::about_text` from `Term::about_state`). Its second button,
  Copy, puts the text on the clipboard: what a bug report needs.
- Both are Turbo Ferret message windows whose text is laid out in columns
  with spaces (the UI's font is the terminal's: one width). When the
  window is too small for the text, the title says "(scroll for more)" and
  the wheel, the arrow keys, Page Up and Down, Space, Home and End scroll
  it (`Popups::scroll_text`; the keys never reach the program and do not
  press the button). At 80×24 About fits; Help shows about two thirds.
- `help` and `about` are actions too, not bound by default (F1 belongs to
  the programs in the terminal: htop, mc).
- `PATTER_SHOW=about|help` opens the window at start: a debugging aid
  with `PATTER_SCREENSHOT`, since both need a real window's state.
- The message window's width limit went from four fifths to nine tenths
  of the window (a help line is 61 columns).

**The menu is whole wherever it is opened** (Steve, 2026-12-02; 0.2.1).
Opened too low to fit below the pointer, the menu was put above it, also
where that cut its top off: with 17 entries, in most of an 80×24 window
(Turbo Ferret's `aligned_rect`: tf-updates.md U-9). `menu_origin` places
it now: below and right of the pointer if it fits; else above, ending at
the pointer, if it fits there; else moved up just as far as it must, so
it ends at the window's bottom. (Since D-140 Turbo Ferret places it so,
its deviation 72; `menu_origin` is gone.) Only a window smaller than the menu cuts
it: it starts at the top and its list scrolls. Tests:
`the_menu_fits_wherever_it_is_opened` (the whole menu down an 80×24
window, a tall one and one too small; golden `ui_context_menu_low`),
`where_a_menu_goes`.

Not done: the window stays as it was laid out when the terminal's window
is resized under it; the popups still do not follow a configuration reload
(the "Later" list above), so a reloaded key binding shows in the menu and
in Help (both are built when opened) but new colors do not. (Both done
since: D-136, D-137.)

## The multiplexer, pitter (2026-12-02; P0 to P7 done)

The plan is `design/multiplexer-plan.md`; these are the decisions Steve
has made on it, then the ones made while building it.

**D-84 pitter is a generic server; patter is not a special client.** One
server per user holds the sessions; the only client is a pump on a
terminal, and the server draws the layout with escape sequences, as tmux
does. patter's interface (select with the mouse, copy, search, scrollback,
prompt jumps) is built into pitter with the code patter uses, so it is
there in every terminal. Steve: "I want to have the same core interface
but that could be done by just implementing that in pitter I think (then
I would also get it in any terminal I run in not just patter)"; then "the
generic server is probably the way to go".

- The plan's first draft had a second, native client: patter kept a
  mirror of each pane's terminal (restored from a snapshot, fed the
  program's bytes) and drew panes itself. Dropped, because the interface
  had to be built in pitter anyway for other terminals; because it needed
  `Term` cut into window and pane, a multi-pane frame builder, a canonical
  serialization of all terminal state, an in-band protocol for ssh and
  the identical core on both ends; and because it was not faster (every
  byte parsed twice, two scrollbacks).
- Given up: pitter's prompts are drawn in cells, not patter's popups, and
  patter has no splits without pitter. `PLAN.md`'s non-goal "tabs, splits"
  stands.
- What patter must change is small: shared code leaves the binary crate
  (key types, key and mouse policy, the configuration parser, the I/O
  threads), and D-85.

**D-85 A terminal hands its shortcuts to the program through a DEC
private mode, in-band.** For Cmd+C or Cmd+F to act on a pitter pane,
patter must not act on them itself. No standard exists (kitty and WezTerm:
a variable the program sets and the user's configuration tests; Ghostty:
binding prefixes), so: one private mode the program sets, answered by
DECRQM. While it is set the terminal sends the chords of its per-session
actions (copy, find, select all, scrolling, prompt jumps) to the program
in `CSI u` form, and Cmd chords it has no window action for; it keeps
paste (a program must not get a way to read the clipboard), new window,
fonts, reload, Help, About and the system menu's keys. Copy is passed
only when the terminal has no selection of its own. Steve agreed to the
mode over a side channel (a socket between the two).

- In-band because the tty goes where the session goes (ssh, sudo,
  containers), keeps keys and text in one order, and needs no pairing of
  a socket with a window.
- Safe when set by a stranger (a file shown with `cat`): it only diverts
  keys to the program that already reads the typing; the worst case is
  shortcuts that do nothing until a reset, as with mouse reporting left
  on. Reset and the child's exit end it; a setting turns it off.
- The bit is the core's and the policy the embedder's, so pitter honours
  the mode for its own panes: a pitter inside a pitter (local, then one
  through ssh) gets the session chords at the innermost pane with no
  second prefix. Which of two nested pitters gets the mux chords (split,
  next pane) is D-86's S-5.
- The mode's number is chosen when it is implemented (the plan's P6),
  against the numbers other terminals use; there is no registry.

**D-86 The plan's remaining choices, as recommended.** Steve: "I reviewed
and accept your S-1 to 10 recomendations." They are the plan's section 14:

- S-1: the binary is `pitter`; the new crates are `patter-keys`,
  `patter-session`, `patter-render-vt`, `patter-mux`, in this workspace.
- S-2: the leader key is `ctrl+a`, rebindable; it stays on in patter too.
- S-3: the direct chords of the plan's section 10 (`ctrl+shift+d`/`e`
  split right and down, `w` close pane, `t` new window, `]`/`[` next and
  previous pane, `enter` zoom, `o` toggle inner; on macOS also the Cmd
  forms). patter must never bind them itself.
- S-4: a window shared by several clients has the size of the client last
  active in it.
- S-5: while the focus is in a nested pitter, the outer one passes its mux
  chords inward too; `toggle_inner`, which the outer always keeps, gives
  them back to it for that pane. A setting reverses the default.
- S-6: Shift+drag under pitter is pitter's selection inside the pane.
  patter gains xterm's XTSHIFTESCAPE (`CSI > 1 s`) for it, so its own
  selection across the window is not reachable while pitter asks for
  Shift (Reset ends it).
- S-7: no keyboard copy mode in v1; later, for patter too.
- S-8: `pitter.conf` and `patter.conf` each have their own `[keybindings]`
  with the same defaults for the actions both know.
- S-9: programs in a pane see `TERM=patter` (else `xterm-256color`),
  `TERM_PROGRAM=pitter`, XTVERSION `pitter(version)`.
- S-10: patter's interface in a pane (P5) before the mode and nesting
  (P6).

**D-87 The VT renderer diffs composed frames, cell by cell, not pane
segments.** The plan (section 7) kept, per screen row and pane segment,
the last `(RowId, seq, view offset, overlay)` and rewrote the segments
whose key changed. Built instead: the server composes what a client sees
into a `Frame` of cells (panes with `Frame::put_pane`, dividers, the
status row, overlays written over the cells), and the renderer compares it
with the last frame it sent, cell by cell, and writes the changed spans
(joined across gaps of up to 8 cells, a blank tail erased with EL).

- One rule for everything on screen: dividers, the status row, a
  selection or a search prompt are cells like a pane's, with no key of
  their own to invent and get wrong (a stale key is a screen that never
  heals).
- Smaller output: a changed row rewrites only the cells that changed, not
  the segment.
- The cost is a compare of every cell per frame (24,000 at 300×80, a few
  microseconds) and a copy of the pane's visible rows, clusters allocated
  as boxed strings. If that ever shows in a profile, `(RowId, seq)` can
  still skip copying unchanged rows into the frame; the diff stays.
- Also from P2: an underline color is sent only with an underline (it does
  not show otherwise); a cell holding a control character is drawn as
  U+FFFD and link targets lose control characters, so a pane's program
  cannot reach the outer terminal with sequences of its own.

**D-88 P3 as built: one pane per session, and what was settled on the
way.** Steve: "go ahead with P0 to P3". `patter-mux` (protocol, paths,
pane, keys, server) and the `pitter` binary (version 0.1.0).

- **The protocol's hello** carries what attaching needs in one message:
  the kind of connection (attach or command), `TERM`, `COLORTERM`, the
  size, the session, whether it may or must be created, and for a new one
  the program and directory. Commands are argument lists, as on the
  command line; `pitter new -d` is the `new-session` command.
- **The server starts on demand**: the client runs `pitter -S path
  __server` (standard error read until it answers, so a failure is
  reported); the server calls `setsid` and goes to `/`. It exits with its
  last session, or 10 s after starting with none.
- **Mouse and kitty flags follow the pane**: the server sets in the outer
  terminal the mouse mode and kitty flags the pane's program asked for
  (always SGR encoding), so a program gets keys and the mouse as it asked
  and, otherwise, the outer terminal's own selection still works. pitter's
  own selection (P5) will change this. The kitty flags are pushed on
  attach and popped by the client on leaving.
- **A slow client skips frames** instead of having its queue dropped and
  its screen redrawn whole (the plan's section 6): while more than 1 MiB
  waits for it nothing new is drawn for it, and since the renderer diffs
  against what it sent, the next frame is right. Memory per client: 1 MiB
  and one frame.
- **Leader**: `ctrl+a d` detaches, `ctrl+a a` sends `ctrl+a` (screen's
  convention); the leader then a key bound to nothing drops both (tmux's
  way). Fixed bindings for now; `pitter.conf` is P4.
- **XTVERSION in a pane** is `pitter <version>`, the form patter's has
  (`TermOptions::program`, new; S-9 wrote `pitter(version)`).
- **Capabilities come from `TERM` and `COLORTERM` only**: no queries at
  attach yet, so `same_widths` is off even in patter (a cursor move after
  each non-ASCII cell; correct, a few bytes more).
- **The socket path** must fit `sun_path` (104 bytes on macOS); the client
  says so rather than starting a server that cannot listen.
- **Attaching to one's own server from inside a pane is refused**
  (`PITTER` names the socket), as tmux refuses nesting without unsetting
  `TMUX`; another server's sessions can be attached (nesting is P6).
- Found while testing: a server that left with its last session dropped
  its clients' queues, so a client that was behind saw `[lost server]`
  instead of the end; closed clients' writers are now waited for (test
  `the_last_session_ending_is_reported`, which makes the client slow).
- vttest's cursor and screen tests through pitter are the same as direct
  but for wrap markers and reverse video drawn as inverse cells
  (`design/vttest/README.md`).
- patter itself: `PITTER` joins the variables its children do not
  inherit; 0.2.3.

**D-89 P4 as built: windows, splits, the status row, the mouse,
commands, `pitter.conf`; and what departs from the plan.** Steve: "Go
ahead to P4." pitter 0.2.0. New in `patter-mux`: `layout.rs`, `model.rs`,
`command.rs`, `compose.rs`; the server rewritten on them.

- **The current window is the session's, as in tmux**, not each client's
  (the plan's section 5 said "each client has a current one"). All the
  clients of a session show its current window; with one size per session
  (S-4) and one window shown, the command line's `select-window` and a
  second terminal agree without a rule for whose window a command means.
  Two terminals on different windows of one session would need tmux's
  grouped sessions: later, if asked for.
- **Dividers keep their place as a fraction** of their split's rectangle
  (the plan said cell counts re-proportioned on resize): a window made
  small and big again is exactly as it was, and repeated resizes do not
  drift. Each side keeps the minimum of its whole subtree (2x1 per pane):
  the property test found a nested pane squeezed to one column by an outer
  divider that only checked its own side's minimum.
- **Windows are numbered from 1** (tmux starts at 0): the first window is
  under the first number key (`leader 1`, `cmd+1`), the change most tmux
  users make. The lowest free number is reused.
- **pitter turns on the kitty protocol's first flag** in the outer
  terminal whatever the pane asked (D-88 mirrored the pane's flags), so
  `ctrl+shift+d` is told from `ctrl+d` and `ctrl+shift+[` from Escape; keys
  are encoded again for each pane with its own modes (`encode_for_pane`).
  Terminals without the protocol ignore the request and only the leader's
  bindings are available there.
- **pitter takes the mouse** (`mouse = true`, the default): presses and
  drags (all motion while a program shown asks for it), SGR. Click
  focuses, a divider drags, the wheel follows patter's rule, the status
  row picks windows. The outer terminal's own selection is then reached
  with Shift (as under tmux with `mouse on`) until pitter has its own
  (P5). `mouse = false` gives D-88's behaviour for the active pane.
- **A command names a pane**, and only those that act through the active
  pane (focus moves, zoom, resize) make it active first; the others
  (split, rename, scroll, kill) act on it, its window or its session
  without moving the focus, so a script in a background pane steals
  nothing. Found by the test: `pitter rename-window` from a pane moved the
  focus there.
- **Inside a pane, `pitter` without `-S` or `-L` talks to the pane's own
  server** (`PITTER`, as tmux reads `TMUX`), and `-t` defaults to the pane
  it runs in. Found by looking: the first build sent `pitter split-right`
  from a pane to the default socket. `PITTER` gained the pane:
  `socket,pid,session,pane`.
- **`new_window` is in both programs with two meanings** (patter: an OS
  window, `ctrl+shift+n`; pitter: a pitter window, `ctrl+shift+t`), as
  the plan's chords already had it. The test that holds the default tables
  against each other (`patter`'s `config.rs`) lists the actions that are
  shared (what a pane does: scroll, prompts, copy, find, select all,
  reload) and checks those have the same chords, and that patter binds
  none of pitter's direct chords.
- **Commands are typed by name** with `-` or `_` (`pitter split-right`,
  `"leader v" = "split_right"`); `list-windows` and `list-panes` were added
  for scripts and the tests. `close_pane` and `kill_window` ask nothing
  (tmux asks); a question needs a prompt in the status row, which comes
  with search (P5).
- **New panes start in the foreground program's directory** of the pane
  they come from (`Pty::foreground_cwd`), else the session's starting
  directory.
- **`pitter.conf`**: `leader`, `status`, `shell`, `scrollback_lines`,
  `osc52` (`copy` or `off`: reads are never passed), `mouse`,
  `[keybindings]`; `copy_on_select` accepted for P5. Read at the server's
  start (`-f` names it), again on `reload_config` (`leader r`, `pitter
  reload-config`) or SIGUSR1; problems go to the status row of each
  terminal that attaches and to `reload-config`'s answer.

**After P4: Steve's first report (2026-12-02).** "I exited pitter from
the original term and it also exited from another I attached from as
well." Every way of leaving was tried with a second terminal on the same
session and a third on another (`leaving_one_terminal_leaves_the_others`):
closing the first terminal (whose client started the server), detaching,
a terminal closed under its client; only `exit` of the session's program
ends the other terminal on that session, as in tmux, since the session is
gone. Most likely what was seen. Found while looking: the server's
standard error stayed a pipe to the client that started it, which stops
reading once the server answers, so a later message there (a
configuration reloaded that is not UTF-8; the core failing) made
`eprintln!` panic and ended every session. The server now points it at
`/dev/null` once it listens (`patter_pty::stderr_to_null`; test
`the_server_outlives_its_standard_error`); pitter 0.2.1.

**D-90 P5 as built: patter's interface in a pane; and what departs from
the plan.** Steve: "You may proceed on P5." pitter 0.3.0, patter 0.2.4.

- **The gestures left `app.rs`** for `patter_session::gestures`: a state
  machine fed with cells (press, release, motion, scrolling while a drag
  is past an edge, select all, the selection's spans and text), giving an
  `Outcome` (bytes for the program, paste the primary, copy the
  selection, redraw, keep scrolling). patter feeds it its pixel position
  (the nearer cell boundary) and keeps links, icons and timers; no change
  of behaviour is meant, and `try-me.md` asks for the M5 mouse items
  again.
- **Known by cells only, a drag includes both the cell pressed and the
  cell under the pointer**, whichever way it goes (the gestures keep the
  pressed cell and rebuild the selection around it). The plan's half
  cells from SGR-pixel reports are not done: pitter asks its terminal for
  cell reports (1006), which every terminal has.
- **One selection per pane**, shared by the clients that show it, in
  reverse video (the outer terminal's colours are unknown, reverse reads
  in all of them). Click counting is per pane too.
- **On release the selection goes to the terminal's primary selection**
  (OSC 52 `p`, and `c` too with `copy_on_select`, a setting now), as
  patter does with its own. **The middle button pastes pitter's last
  selection** into the pane: the plan said paste is not pitter's, which
  holds for the terminal's paste key, but with pitter holding the mouse a
  middle click would otherwise do nothing, and pitter cannot read the
  terminal's clipboard (reads are never asked for).
- **Find is a client's prompt** on the status row (the last row with
  `status = "off"`), for the pane active when it opened. Typing searches
  at once (smart case); matches yellow, the current red, `n/m` at the
  right (patter's bar has no count yet: M6's "not done"). Enter and Up
  go older, Shift+Enter and Down newer, Escape closes; keys go to the
  prompt while it is open, so the leader does not act there.
- **Seam 7: `patter_vt::search::Search`** keeps matches per logical line
  keyed by its rows' ids and `seq`s and rescans only lines that changed;
  its current match is held by its row, so it stays on the same text
  once the scrollback is full and line numbers shift. pitter's prompt and
  patter's search bar both use it (`find_all` is a one-shot on top). The
  fuzz test keeps one across every step and compares it with a fresh
  search.
- **Seam 6: `search::row_chars`** is the one place cells become text:
  search, links and selection copy read through it (the selection's own
  copy of the loop is gone).
- **URLs in plain text become OSC 8 links** for the terminal
  (`links::text_links`, each logical line in view scanned once), when it
  takes OSC 8 (anything but the Linux console and the like): the terminal
  opens them its own way. Programs' own links are left as they are.
- **Bindings**: `copy` (`ctrl+shift+c`, `cmd+c`, leader `y`),
  `select_all` (`ctrl+shift+a`, `cmd+a`), `find` (`ctrl+shift+f`,
  `cmd+f`, leader `/`): patter's chords for the shared actions (the
  tables' test holds them together). tmux's leader `[` (copy mode) is not
  used: copy mode is later (S-7), and `[` copying at once would surprise.
  Select all includes the blank rows at the end, as patter's does.
- **Not done**: the context menu (as planned), a question before
  `close_pane` (the prompt could ask now; left as D-89 says).

**D-91 P6 as built: key pass-through, Shift with the mouse, nesting; and
what departs from the plan.** Steve: "Great, start on P6." patter 0.3.0,
pitter 0.4.0.

- **The mode is 7288** ("PATT" on a phone's keypad): not among the modes
  of xterm (1 to 1070, 2001 to 2005), contour, foot and the 2026-2048
  proposals (2026, 2027, 2031, 2033, 2048), mintty (77xx, 8452), conpty
  (9001), kitty (19997) or foot (737769), as of 2026-12-02 (foot's
  ctlseqs page and the others' documents; there is no registry). The bit
  is `Modes::key_passthrough`, the number `patter_vt::KEY_PASSTHROUGH`;
  DECRQM answers 1 or 2, or 4 when the embedder refuses it
  (`TermOptions::key_passthrough`, patter's `key_passthrough = false`;
  a reload that turns it off also clears it). RIS ends it.
- **What patter passes** while it is set: a chord bound to a session
  action (`Action::is_session`: copy, find, select all, the six scroll
  actions, the prompt jumps), copy only when patter has no selection of
  its own, and a Cmd chord bound to nothing. Window actions never pass.
  The bytes are `CSI code ; mods u` (`CSI 1 ; mods A` for the arrows)
  with every modifier, Super included, whatever the keyboard flags
  (`patter_vt::input::encode_passthrough`); no release follows, as for
  any key a binding took. The decision is `config::passes_through`, pure
  and tested; the macOS menu's own Cmd keys never reach the key path.
- **XTSHIFTESCAPE** (`CSI > Ps s`): 1 and 2 set `Modes::shift_escape`, 0
  and 3 clear it (xterm's 1, "conditionally", has nothing to be
  conditional on here). While set and the program has the mouse, Shift no
  longer takes it back: presses, drags, the wheel and the pointer's shape
  treat Shift as a modifier for the report. The policy is in
  `patter_session::gestures` (both programs) and patter's wheel and icon.
- **Departure: in patter over pitter, Shift+drag is pitter's selection**
  (in the pane, through OSC 52), not patter's across panes and dividers.
  That is S-6 as decided; the manual says to set pitter's `mouse = false`
  for patter's own selection.
- **pitter sets 7288 on its terminal with the attach sequence, and
  `CSI > 1 s` while it has the mouse** (`mouse = true`; with `false`, as
  the active pane asks); the client clears both on leaving. Per pane it
  honours both with the same code: a Cmd chord bound to nothing reaches a
  pane whose program set 7288 (dropped otherwise, as before), and
  Shift+drag reaches a pane's program that set XTSHIFTESCAPE.
- **Nesting (S-5)**: while the active pane's program has 7288 set and
  the pane is not toggled, a chord bound in pitter by itself (not a
  leader sequence) goes to the program as `CSI u`, but `toggle_inner`,
  and copy while pitter has a selection in that pane. Leader sequences
  stay pitter's (leader twice sends the leader in, as before). So in
  patter, `cmd+d` acts on the innermost pitter, and a click on another
  pane leaves it (keys follow the active pane). `toggle_inner`
  (`ctrl+shift+o`, leader `i`; the plan named no chord) switches that
  pane; the state is the pane's, shared by its clients. The status row's
  right end says `keys: inner` or `keys: here` when the active pane's
  program asked and nothing else is shown there.
- **The Cmd bindings are pitter's on every system** (`MACOS_BINDINGS`
  became `CMD_BINDINGS`): Cmd reaches pitter only from a terminal that
  passes it, and patter on a Mac may run pitter on Linux over ssh.
  patter binds Cmd on macOS only; the keys' agreement test compares the
  Cmd chords there.
- **Not done**: the hand-back of a chord the inner pitter cannot use
  (later, as the plan says); the setting that turns S-5 round (the outer
  pitter keeping its chords by default).

**D-92 P7 as built: packaging, the man page, the measurements; and what
they asked for.** Steve: "Great, start on P7." pitter 0.4.1, patter
0.3.1.

- **`Patter.app` carries pitter** (`make-app.sh`: built, stripped and
  signed next to patter, before the bundle) and both man pages
  (`Contents/Resources/man/man1`). **patter puts the bundle's
  `Contents/MacOS` at the end of its shells' `PATH`** when it runs from an
  `.app` with pitter beside it (`main::bundle_path`), as kitty does for its
  `kitten`: `pitter` works in patter at once, a pitter installed
  elsewhere still wins, and a login shell's `path_helper` keeps it (it
  appends what it does not know). A `.zshrc` that sets `PATH` from
  scratch loses it; the manual gives the link to make. **The desktop
  entry** gains the action "New pitter Session" (`patter -e pitter`).
- **`docs/pitter.1`** in mdoc, clean under `mandoc -T lint -W warning`;
  `patter.1` points to it. `pitter --help` lists `--commands`. The manual's
  chapter (11) loses "(early)" and gains installing and speed; the
  escape-sequence table had the mode and XTSHIFTESCAPE from P6. The
  README said M0 to M7 and listed reflow as missing: now M0 to M9 and
  pitter.
- **Measurements**: `crates/pitter/tests/measure.rs`, ignored tests run in
  release; each set-up is a shell on a pty read by a `patter-vt` terminal
  (the harness), 120x40, `TERM=xterm-256color`: no multiplexer, pitter,
  tmux (3.5a on the Mac, 3.4 on Linux) with an empty configuration. See
  "P7 measurements" below.
- **They asked for one fix: keys typed faster than the frame interval
  waited for it.** A frame was drawn at once only after 16 ms without
  one, so with keys 5 ms apart (a key held down, a burst) every echo
  waited out the interval: 11.4 ms a key against tmux's 0.4. Input from
  a client now lets its next two frames (`PROMPT_FRAMES`: the key may
  draw one before its echo comes) go at once; floods stay paced.
  `fast_keys_echo_at_once` (`multiplex.rs`) fails without it (median 15
  ms). On the way: a deadline computed with a second `Instant::now()`
  was never reached by the loop's own `now` and spun; `next_deadline`
  and `frame_due` now take the loop's.
- **Seam 9's poll loop is not needed.** pitter has four threads per pane
  (reader, parser, writer, the watch on the child's exit): 205 with 50 panes, no CPU
  while idle on either system, about 0.4 MB per pane before scrollback.
  Nothing in the numbers is spent on threads; tmux's single thread buys
  0.7 to 1 ms of key delay, which nobody feels next to a frame.
- **Left as found**: a pane's full scrollback (10,000 lines at 120
  columns) takes about 21 MB, as in patter's own window (its cells, the
  review's "memory bounds" in "Later"); tmux keeps 2,000 lines by
  default, compactly. The 17 to 26 bytes pitter sends per typed key are
  mostly the synchronized-output brackets, which replace hiding the
  cursor (12 bytes) and keep the update whole.

**D-93 Steve's tmux settings: colors, themes, and the rest.** Steve
(2026-12-02): "I put my tmux configs in tmux_conf/ for you to look at
... I do want to be able to set colors and the other settings are
examples of things I do or have used so we should cover some sort of
equivalent if possible." pitter 0.5.0. Each of his settings and what
pitter has for it is the manual's 11.9.

- **`[colors]`** (`compose::Colors`): the status row, the windows'
  labels, the current window's, messages and the find prompt, dividers,
  the active divider, the selection (else reverse video), the find
  matches, and the panes' own default colors (tmux's `window-style`),
  with `inactive_*` for the panes but the active one. A label, message or
  inactive pane color not set falls back to the status row's or the
  panes'. Values: `"#rrggbb"`, 0 to 255, `"colourN"`, the 16 names,
  `"default"`. The defaults are the old fixed colors, so nothing changes
  without the section. The panes' colors become their terminals' default
  colors too, so OSC 10 and 11 answer them (vim picks `background=dark`).
- **`include`** (tmux's `source`): another file's settings at that point,
  relative to the including file, nested up to four deep; `leader` only in
  the main file (the bindings are made with it before the rest is read).
  His two themes are `docs/pitter-themes/solarized-dark.conf` and
  `solarized-mix.conf`, tested to read cleanly.
- **The terminal's colors are asked for**: the attach sequence ends with
  XTVERSION (`CSI > 0 q`), and the answer (`Caps::refine`) gives 24-bit
  colors, styled underlines and the rest to patter, pitter, kitty,
  WezTerm, foot, ghostty, contour and iTerm2, and 24-bit colors to xterm.
  `TERM` and `COLORTERM` are often lost on the way (ssh does not pass
  `COLORTERM`; a remote host without patter's terminfo says
  `xterm-256color`), so his RGB themes would have been rounded to 256
  colors over ssh. `terminal_colors` ("auto", "truecolor", "256", "16")
  is tmux's `Tc` override. `Caps::from_env`'s comment had said queries
  refine it; none were made until now.
- **Settings**: `escape_time` (milliseconds, default 20; his 0 is fine:
  patter and kitty never send a lone ESC once pitter turns on the kitty
  protocol's first flag), `term` (TERM in panes), `renumber_windows`
  (after a window closes; the model's `renumber`).
- **Commands `swap_window_left` and `swap_window_right`** (tmux's
  `swap-window -t -1` / `+1`): the current window changes places and
  numbers with its neighbour and stays current; no wrap at the ends.
  Bound to leader `<` and `>` (his leader Alt+arrows are pitter's resize
  by 5; he can take them, the manual says how).
- **Already there**: the leader `ctrl+a` with leader twice to send it,
  leader `r`, `h j k l`, the mouse, windows from 1, the shell; and
  bindings take any chord, so `ctrl+t`, `alt+h`/`alt+l`, `alt+1` to
  `alt+0` (window 10) are lines in `[keybindings]` (tested). On macOS
  Alt chords need patter's `macos_option_as_alt`.
- **No equivalent**: `set-clipboard off` is `osc52 = "off"` for programs'
  copies only (pitter's own copies are why it sends OSC 52 at all);
  `display-panes` and the clock do not exist; `status-keys vi` has no
  command prompt to apply to; `mode-keys vi` is copy mode (D-94).

**D-94 Copy mode, with vi's keys.** Steve's tmux file sets `mode-keys
vi`; pitter had no keyboard copy mode (D-93 named this entry). pitter
0.6.0.

- **Leader `[`** (tmux's), command `copy_mode`. Per pane, as tmux: a
  cursor over the pane's screen and history, starting at the program's
  cursor; the keys go to it (after the bindings, so the leader still
  works) and never to the program; the mouse still selects and scrolls.
  `[offset/history]` at the pane's top right, in the message colors.
  Leaving returns the view to the bottom, as tmux.
- **The keys are vim's where tmux's differ**: `v` starts a selection
  (tmux's default `v` toggles the rectangle; `space` starts one there,
  and does here too), `ctrl+v` a rectangle, `V` lines, `o` the other
  end, `y` or Enter copies and leaves, Escape drops the selection then
  leaves. Words are vi's (letters, digits and `_` against punctuation),
  not the double click's `word_separators`; a line's end ends a word, a
  soft wrap does not. Counts work for motions. No emacs set: Steve uses
  vi, and the arrows, Home, End and the page keys work anyway.
- **Pure, in `patter-mux`'s `copy.rs`**: the cursor's row is held by id
  (`RowId`), so it stays on its text while output scrolls; the selection
  is an ordinary `Selection` given to the pane's `Gestures`
  (`set_selection`, new), so drawing, copying and the primary selection
  are the mouse's code. A copy sends the primary selection and the
  clipboard, as the mouse's selection then leader `y`.
- **Search**: `/` and `?` open the find prompt (labelled "search down"
  / "search up"; matches show while typing); Enter closes it and moves
  the cursor to the first match that way; `n` and `N` repeat it,
  wrapping.
- **Not done**: marks, `f`/`t` jumps, text objects, a jump list; copy
  mode by dragging the wheel (tmux enters it on the wheel; pitter
  scrolls without it).

### P7 measurements

`cargo test --release -p pitter --test measure -- --ignored --nocapture
--test-threads 1` (2026-12-02; Mac: M-series, macOS 15; Linux: the X11
machine, 16 threads). Throughput is the best of three `cat`s of a file,
until the end marker shows; "got" is what the outer terminal received.

| | Mac ASCII | Mac SGR | Linux ASCII | Linux SGR |
|---|---|---|---|---|
| no multiplexer | 146 MB/s | 126 MB/s | 162 MB/s | 176 MB/s |
| pitter | 136 MB/s (got 0.01 MB) | 120 MB/s (0.02 MB) | 161 MB/s (0.01 MB) | 151 MB/s (0.02 MB) |
| tmux | 24 MB/s (got 0.76 MB) | 17 MB/s (0.68 MB) | 57 MB/s (22.95 MB) | 29 MB/s (16.05 MB) |

(The files: 30.0 MB of numbered ASCII lines, 20.9 MB of lines with a
colour change every few words. Without a multiplexer the harness's own
reading and parsing is the limit, so pitter is level with it.)

Key to screen (`cat` with `-icanon`; 200 keys; after the fix):

| | Mac, 5 ms apart | Mac, 40 ms | Linux, 5 ms | Linux, 40 ms |
|---|---|---|---|---|
| no multiplexer | 0.44 ms (p90 0.55) | 0.46 | 0.30 (0.54) | 0.30 |
| pitter | 1.14 ms (p90 1.61) | 1.53 | 1.36 (1.60) | 1.60 |
| tmux | 0.41 ms (p90 0.80) | 0.82 | 0.55 (0.81) | 0.54 |

Before the fix pitter was 11.4 ms (p90 12.8) on the Mac with keys 5 ms
apart, 1.5 ms 40 ms apart.

The server (resident memory, threads; idle CPU over 10 s was 0.00 % for
pitter everywhere, at most 0.10 % for tmux):

| | 1 pane | 10 panes | 50 panes | 50, one with 20,000 lines |
|---|---|---|---|---|
| pitter, Mac | 4.0 MB, 9 | 8.4 MB, 45 | 22.2 MB, 205 | 43.5 MB |
| pitter, Linux | 4.2 MB, 9 | 7.1 MB, 45 | 16.4 MB, 205 | 36.4 MB |
| tmux, Mac | 4.5 MB, 1 | 5.6 MB, 1 | 7.1 MB, 1 | 6.0 MB |
| tmux, Linux | 6.9 MB, 1 | 7.1 MB, 1 | 7.4 MB, 1 | 7.7 MB |

(Since D-127 rows hold only what was written: on the Mac 50 panes take
17.3 MB, and 50 with one of 20,000 lines 20.0 MB.)
(Since D-128 a pane has one thread of its own, its parser: 50 panes run
57 threads, and take 11.1 MB on the Mac, 6.5 MB on Linux.)

## Review (2026-12-02, fourth: all of patter and pitter, security, CI)

Steve: "give the project a full review and bug hunt ... a full security
review including checking for other known terminal/multiplexer issues. Fix
any issues found. Also check all docs and be sure all AI agent hints are up
to date." Five reviewers, each in its own worktree, wrote failing tests and
fixed nothing: pitter's trust boundaries (the socket, the protocol, what a
pane can do to the server and to the outer terminal; against the published
flaws of tmux, screen and zellij), pitter's logic, the renderer for
terminals with the session crate and the input decoder, the core, and the
application with the PTY, the platform layer, fonts, packaging and CI. A
sixth read every document against the code. pitter (some 12,000 lines,
D-84 to D-94) had not been reviewed before. Every fix below has a test that
failed without it; patter 0.3.2, pitter 0.6.1.

### Decisions

**D-95 pitter's server believes nothing a peer, a pane or a file says.**
It is one thread holding every session, so a panic or an allocation
without bound there costs everything. As built now:

- Sizes from a client or a command are cut to 2000 by 1000 cells
  (`server::client_size`; a frame and every pane allocate their cells, and
  a `Hello` of 65535 by 65535 was four thousand million of them).
- Session names may not hold `:` or begin with `%` (`clean_session_name`):
  a session called `a:1` read as window 1 of session `a`, and `kill -t a:1`
  ended `a`.
- The socket is bound under a lock on `<socket>.lock`, held while the
  server lives (tmux locks around its start in the same way): of several
  servers started at once one binds, and a socket is known to be a dead
  server's by the lock being free. Before, a second server removed the
  socket the first had just bound and the first ran on unreachable. Only a
  socket is ever removed: `-S` given a regular file deleted it.
- The server closes every descriptor it inherited from the client that
  started it, and raises its soft limit on open descriptors to the hard
  one (10240 at most on macOS, 65536 elsewhere); children get the old
  limit back before they run (`patter_pty::raise_fd_limit`,
  `close_inherited_fds`). At macOS's 256 some 35 panes were the end.
- What waits for a client that is behind is bounded: one bell, the last
  clipboard store of each kind (they were appended without limit, a
  megabyte each), and `Output` goes out in pieces of 1 MiB (one frame over
  the protocol's 16 MiB made the client leave with `[lost server]`).
- Drawing a client's frame runs inside `caught`: a fault there closes that
  client with the reason. A configuration file never panics: the default
  bindings are made without `expect`.
- `-S` and `-f` are made absolute by the client (the server works in `/`
  and looked for `/pitter.conf`).

**D-96 Only a lone ESC is decided by waiting** (amends D-93's
`escape_time`). `Decoder::flush` after `escape_time` turned whatever was
pending into something: it dropped the head of a sequence cut by a read,
and the tail was typed into the pane's program (`;5A` for Ctrl+Up, the
terminal's name from its XTVERSION answer, two U+FFFD for an `é`). With
Steve's `escape_time = 0` that was at every split read. Now `pending` is
true only for ESC alone or ESC and one character (Escape, or Alt and that
key); a sequence, a string, a character or a paste under way waits for its
end however long that takes, as xterm's parser does, and a control
sequence over the 256-byte limit is swallowed to its final byte. Known and
accepted: with `escape_time = 0` a read that ends right after an ESC makes
it the Escape key (tmux's `escape-time 0` has the same price).

**D-97 The outer terminal while pitter is attached.** The renderer's full
draw puts right what the screen's last user may have left on (the
line-drawing character set, insert mode, origin mode, a scroll region, a
link left open) and turns line wrapping off (`CSI ?7l`); the client's
`TEARDOWN` turns it on again. Every cell is placed, so nothing relied on
wrapping; with it on, a character the outer terminal draws wider than
pitter counts (an East Asian ambiguous one, pitter's own `─` among them)
wrapped into the next row from the last column and scrolled the whole
screen from the last cell. Links are written whole wherever they start
again, so they are bounded: an address over 2083 bytes (VTE's limit) is
not passed on, and past 256 KiB of addresses in one frame the cells are
drawn without their link and get it in a later frame (two 4 KiB links in
alternate cells made one 120x40 frame 19 MB). `TEARDOWN` runs from a drop
guard, and SIGTERM, SIGHUP or the end of input end the client through it:
a killed client left the terminal raw, on the alternate screen, with the
mouse typed at the shell.

**D-98 Bindings: a capital letter is Shift and the letter, and `none`
unbinds.** `"leader D"` (tmux's `bind D`) was read as `d`: it could not be
typed and took `d`'s binding. `patter_keys::capital` makes `D`, `shift+d`
and a typed `D` (or `d` with Shift, as the kitty protocol reports it) the
same chord; with Ctrl, Alt or Cmd the case says nothing, as before. A
single key bound to `"none"` is left out of the table and goes to the
program, which is what the manual said (`"shift+pageup" = "none"`); a
leader sequence bound to `none` is still taken. `leader` must be one key
in one word (`ctrl+space` for the space key): `"ctrl+ "` passed the check
and panicked the server at the next reload.

**D-99 Copy mode holds the view** (amends D-94: "it stays on its text
while output scrolls" was true of the cursor's row only). At the live
screen the view followed the output, the next frame moved the cursor into
the view, and a selection being made grew over the new lines. `CopyMode`
now remembers the view's top row and puts the view back on it when output
has scrolled the screen (`hold`; tmux does the same); the cursor is moved
into the view only when the user moved the view. `w` and `e` with no word
after the cursor stay on the last word, as vi (they went to the screen's
last cell). A cursor or an anchor whose row was trimmed from a full
scrollback goes to the oldest line left.

**D-100 What a click hands to the system** (adds to D-78). A Finder alias
is a regular file of any name that the system resolves to its target when
opened; `canonicalize` does not follow it, so `notes.txt`, an alias of
`run.command`, was opened as a text file and ran. Such a file is revealed,
and the status line says "(an alias: shown, not opened)"
(`patter_platform::resolves_elsewhere`, `NSURLIsAliasFileKey`). The
launcher list gains the types macOS treats like the listed ones (`term`,
`afploc`, `ftploc`, `mailloc`, `vncloc`, `newsloc`) and `wflow`,
`configprofile`, `webarchive`, `rdp`, `vnc`. The question "Allow clipboard
reading?" (`osc52 = "copy-paste"`) takes no click for half a second after
it appears: a program that saw the first click of a double click could ask
then, and the second landed on "Allow" (the third review had done the same
for keys).

**D-101 The core: where the grid is after a resize, and four rules taken
from xterm** (amends D-69's placement).

- **Resize.** The grid showed "the last rows", so after `clear` (the prompt
  on the top row, blank rows below) any resize, one column narrower was
  enough, refilled the screen from the scrollback. Now the grid starts at
  the row it started at; a cursor that was on the bottom row stays on the
  bottom row (so narrowing a full screen and widening it again gives it
  back: the round-trip property of `tests/reflow.rs` needs this, and
  without the clause it failed); a taller window brings back as many rows
  as it gained (D-69's pull); and the grid moves down only as far as the
  cursor needs. With the cursor mid-screen and text below it, a shorter
  window therefore drops the rows at the bottom rather than pushing the
  top ones into the scrollback (Alacritty's rule). Behind the alternate
  screen the end of the primary screen's text is held in place of a
  cursor.
- **HT and CHT keep a pending wrap** (xterm, st, tmux, foot; kitty and the
  old code cleared it): a field ending exactly at the right edge lost its
  last character to whatever followed the tab.
- **Mouse modes are one value** (xterm, kitty): resetting any of 1000,
  1002, 1003 turns tracking off whichever was set, and resetting 1006 or
  1016 gives X10. The old rule (Alacritty's: a reset of a mode that is not
  the active one does nothing) left the shell with mouse reports after a
  program that set two and reset one. The `mouse_modes` test was rewritten
  by hand.
- **OSC 52 with several selection letters** (`pc`) stores once per kind
  named; it stored to the first only.
- **A key that types sends its text under the kitty protocol** unless flag
  8 asks for every key as an escape code: keypad `5` was `CSI 57404 u` to
  a shell that had pushed flag 1. The encoder does this for any key given
  with text. patter gives the keypad's text on macOS, where the keypad
  always types (the key is left to its text event). On Linux the key event
  cannot tell whether text follows (Num Lock), so the keypad's escape code
  stays there: tf-updates.md M-10. (Since D-109 it can, and Linux does as
  macOS.)
- **What a cell and a link may hold.** OSC 8 kept DEL and C1 controls in a
  link's address and id (the parser drops only C0 from a string): written
  out again by pitter, U+009C ended the sequence in the outer terminal and
  the rest was read as a sequence of its own. An address with a control
  character is now no link, an id is cleaned and cut to 256 bytes, and OSC
  7 with a control character is dropped; pitter's renderer filters again.
  Tag characters (U+E0020 to U+E007F, invisible, an ASCII alphabet of
  their own) are kept in a cluster only after U+1F3F4, where they spell a
  flag: after anything else they rode along into what was copied, up to 15
  hidden characters per cell.
- **`text_links` is one pass per run.** A screen of
  `http://http://http://` made each call quadratic (195 ms at 300x80 in
  release), and pitter calls it for every pane on every frame. A URL in
  text is cut at 4096 characters.

### Fixed besides, by area

pitter's server and client:

- A client smaller than its session (a second, smaller terminal) and a
  selection, link or find match beyond its frame: `overlays` wrote past
  the frame's end, a panic that ended every session (`[lost server]` in
  every terminal), or into the next row. Clipped as `put_pane` is.
- `pitter new` without a terminal (a script, cron, `ssh host pitter`) left
  a session behind at each run: standard input is checked before the
  hello that makes the session.
- A program's name went into the outer terminal's title and the status row
  as it was (a file may be called `p ESC ] 2 ; evil BEL x`); names and
  titles are cleaned of controls and cut to 256 characters. A link's id
  was filtered by byte, so a C1 control (two bytes in UTF-8) went through.
- A button released on the status row was dropped: a selection never
  copied, a divider that moved with the next drag, a program never told of
  the release. The status row takes presses only, and none while the find
  prompt covers it (a click there chose the window whose label had been in
  that place).
- A divider drag followed into another window when the current window
  changed under the button; the drag knows its window and split.
- `mouse = false`: a release outside the active pane was never reported
  (`mouse_to`'s `clamp`, which no caller set).
- Closing the active pane or the current window did not tell the pane
  active next that it has the focus (mode 1004).
- Releases of keys pitter took (the leader, a binding's key, keys typed in
  copy mode or at the find prompt) reached a program that asked for
  releases.
- The status row: with long titles the current window could be off the
  row with nothing to click; names are shortened to fit, then the windows
  around the current one are shown between `<` and `>`. A message was cut
  to half the row whatever room there was, so a mistake in `pitter.conf`
  showed its file's path and nothing else.
- `Placed::neighbour` added in `u16` (a debug panic, a wrong neighbour in
  release, at a window 65535 cells wide; unreachable now that sizes are
  cut).
- The accept loop no longer spins when `accept` fails.

`patter-render-vt`, `patter-session`, `patter-keys`:

- `Frame::put_str` and `fill` left half a wide character (the copy-mode
  mark over a CJK character drew the character over the mark).
- A rectangle dragged by cells (pitter: Alt+drag) lost both corner columns
  when dragged down-left or up-right; Shift+click extended a selection
  made with keys (copy mode, select all) from the cell of an older press.
- The configuration parser took `1.`, `.5`, `01`, `1__0`, which TOML does
  not have.

The application, packaging, CI:

- The glyph atlas grew past `atlas_max_pages` at every eviction (4 to 16
  pages for good after two), not only when one screen needs more: the
  builder asked for more room whenever the atlas had been emptied under
  it. Now only the retry's own need grows it.
- `make-app.sh` advised `cp -R` over the old bundle, which leaves a patter
  that macOS kills at start (a code signature is kept per file); it now
  says to remove the old one first, and shows `codesign`'s error.
- `Info.plist` had no usage strings: a program run in Patter.app could not
  ask for Automation, the camera, the microphone or the guarded folders
  (refused or killed without a prompt).
- The build stamp named the commit of whatever repository lay around the
  sources (a packaging repository, a home directory in git); it is taken
  only when the workspace is the repository's top level, and a git
  worktree's branch is watched.
- Key pass-through outlived the program under `--hold`; a bundle directory
  with a colon went onto `PATH` as two; with no `PATH` inherited the
  shell's became the bundle's directory alone; `PATTER_SCREENSHOT` and
  `PATTER_SHOW` were handed on to New Window and to child shells; the X11
  PRIMARY thread's display leaked when the thread could not start.
- X11 PRIMARY: a client answered a read from its own text after losing the
  selection, until it had seen the `SelectionClear` (asks the server who
  owns it first). This is the test that failed in CI on Linux.
- **CI had never passed.** The action installed toolchain `1.100.0` beside
  the `1.100` that `rust-toolchain.toml` selects, so the Windows target
  was never where cargo looked; the workflow now installs what the file
  says. Also: `permissions: contents: read`, the man pages linted, MSRV
  checked on macOS too. The Windows check was run locally for the first
  time and passes. To be confirmed by the next push.
  **The first run after the push (2026-12-03):** the toolchain, fmt, clippy
  and MSRV steps pass on both systems; the tests step failed on one test
  on each, both the tests' own doing. On Ubuntu `a_programs_name_is_no_sequence`
  ran `cat` through a symbolic link of another name, and Ubuntu's tools are
  one program that looks at its name (it exited at once): the test runs the
  shell on a command now. On macOS `the_find_prompt` wrote ESC and the next
  key without waiting between, and on the slow runner they came in one
  read, which is Alt and that key (D-96): it waits for the prompt to close.
  CI now runs every test binary (`--no-fail-fast`), so the next run shows
  whatever was behind those two.

### Checked and found sound

- pitter: the socket directory's checks and the peer's uid; protocol
  bounds (lengths checked before allocating); a pane's text, links and
  titles reaching the outer terminal only as cells or cleaned; replies
  from the outer terminal dropped except XTVERSION's; pastes sanitized
  again for the pane (D-79); no descriptor of the server in a pane's
  program; the named flaws of tmux, screen and zellij looked up one by one
  (none applies). Layouts and the model under random operations (2000
  layouts, 400 runs of 200 operations: tiling, minimums, focus, numbering);
  copy mode with wide characters, counts and random keys; the status row
  at widths 1 to 7; every commented default of the default file.
- The renderer's difference drawing under random frames, capabilities and
  resizes (150 rounds of 60 frames: the oracle equals the frame, nothing
  scrolls, no control is sent, an unchanged frame sends nothing); the
  decoder cut at every byte and fed byte by byte; the terminfo entry
  against `encode_key`.
- The application: key pass-through (Cmd+Q, H and M are the menu's; window
  actions never pass; the context menu stays reachable), links (D-78,
  D-81), the PTY between fork and exec, `macos.rs`'s unsafe blocks and
  event queueing, `patter-render-metal`'s, the font cache. Two new long
  tests pass: every renderer at extreme sizes under overflow checks, and a
  long-lived Metal renderer against a fresh software one.

### Later (seen, not done)

- pitter: a peer that connects and never says hello keeps its thread (it
  is the same user's; done since); `patter-session`'s `expect`s when a thread cannot
  be started would end the server at a new pane (since D-128 the pane's
  I/O reports it instead: `io::start` returns the error, and the new pane
  fails); a child that ignores
  SIGHUP is never killed harder (closed: by design, off the list; see
  "Closed by design" in "The Later lists cleared"); the find prompt
  stays open when its pane's window stops being current (done since); a
  paste and the wheel on the alternate screen go to the program in copy
  mode (done since, D-133); a leader equal to a direct chord silently
  hides its sequences (done since); `text_links` runs for every pane on
  every frame (done since). (See "The Later lists cleared (2026-12-04)".)
- The decoder: strings (`ESC ]`, `ESC P`) end only at BEL or ST, so Alt+]
  and keys within `escape_time` wait for a pause; a paste whose end never
  comes swallows input. Done since: D-132.
- The renderer: the cursor's shape is sent again every frame without
  synchronized output, and replaces the user's own while attached. Done
  since: D-134.
- Search: naive matching is quadratic for a long needle with a long common
  prefix on a huge wrapped line. Done since: "Search in one pass" in "The
  Later lists cleared".
- The launcher list is a deny-list and will miss types; an allow-list of
  what opens in an editor or viewer would not. Done since: D-152.
- `conf.rs`: a relative `XDG_CONFIG_HOME` or an empty `HOME` gives a
  configuration file relative to the working directory; a repeated
  `[section]` and raw control characters in strings are accepted. Done
  since.
- About shows the configured `scrollback_lines` after a reload though the
  terminal keeps its old size; a reload applies defaults for keys whose
  lines have problems. Both done since (D-135).
- CI: actions are pinned by tag, not by commit. Done since: "CI's actions
  by commit" in "The Later lists cleared".
- The core, where terminals disagree or the effect is small: ED 3 on the
  alternate screen; `?1049l` outside the alternate screen and `?1049h`
  after `?47h`; tab stops in columns gained after `CSI 3 g`; a stale
  `wrapped` flag when a once-wrapped row is rewritten by CUP and text;
  unknown character set designations (`ESC ( A`) ignored rather than
  ASCII; a plain-text URL taking trailing CJK punctuation; an XTGETTCAP of
  empty names answered with six times its bytes (bounded by the reply
  cap). (Closed: documented in `escape-sequences.md`, "Where terminals
  disagree".)
- The keypad under the kitty protocol on Linux (above; tf-updates.md
  M-10). Done: D-109.

## miniquad in the tree (2026-12-03, at Steve's request)

**D-102 patter carries its own copy of miniquad, cut down to X11 and
Wayland.** Every open item patter had with miniquad but one was in its X11
and Wayland window code (tf-updates.md M-1 to M-10: waking the event loop,
the title, focus, whether a key types), and waiting for upstream left the
M4 acceptance criterion "idle CPU 0%" unmet on Linux. Steve: "we could
ditch miniquad and write our own GL renderer or we could vendor miniquad
and then we can fix the issues, review it for other issues and generally
make it our own"; then "let's vendor and trim it". Writing the two window
backends from nothing was the alternative; the Wayland half (xdg-shell,
decorations, xkbcommon, the clipboard) is the expensive one and the one
least tested here, so the copy is where to start, and pieces are replaced
when there is a reason.

- **Where:** `crates/patter-miniquad` (the library is still called
  `miniquad`), from miniquad 0.4.11 as published. Its first commit is
  upstream's files byte for byte; `VENDORED.md` there says where the code
  came from, and its licences (MIT OR Apache-2.0, as patter's) and the
  attributions inside the files (sokol_app, Makepad) are kept. This
  replaces the `miniquad` entry of `PLAN.md` section 12; no new outside
  dependency comes with it (`libc` on Linux, as before).
- **Turbo Ferret is not involved:** patter draws Turbo Ferret's popups
  with its own renderers through Turbo Ferret's trait; Turbo Ferret's
  miniquad backend exists for its demo and stays on upstream. (Steve:
  "We absolutely should not need the renderer in TF".)
- **Cut:** Android, iOS, wasm and Windows.
  - *wasm:* a browser has no pseudo-terminal; a patter there would be a
    demo in front of a server (Steve: "a demo with no value").
  - *Android, iOS:* some 2,300 lines; a port, if one comes, "should
    probably be more bespoke than a generic lib anyway" (Steve).
  - *Windows:* see D-103.
- **`unsafe`:** the crate is the fourth allowed to use it, and until its
  review it is the one without a `// SAFETY:` comment on each block
  (upstream has none). The review adds them.

**D-103 A Windows port, when there is one, is direct: a Win32 window and a
Direct3D 11 renderer.** Not miniquad's Windows backend (Win32 with OpenGL
through WGL, 2,000 lines, removed with D-102), for the reasons the Mac got
AppKit and Metal (D-52):

- OpenGL on Windows is the graphics vendor's driver. A Remote Desktop
  session, a virtual machine or a machine on Microsoft's basic driver
  often has OpenGL 1.1 and nothing more; Direct3D 11 is always there, with
  a software device (WARP) behind it.
- What a terminal needs from the window system is what a game does not:
  input methods (TSF), per-monitor scale changes, the title bar. On the
  Mac those were the reasons to leave miniquad.
- The renderer is the small part: the `Renderer` trait, the software
  reference and the golden scenes exist (Metal is 834 lines, checked
  against the software renderer without a window).

What the port needs, none of it from miniquad: ConPTY behind
`patter-pty`'s interface (the crate returns `Unsupported` there now), a
`Platform` on Win32 in `patter-platform`, a `patter-render-d3d11`, font
discovery (the Fonts directory and the registry, or DirectWrite's list),
the clipboard, opening links. The door is kept open by CI's check that
the platform-independent crates build for Windows (since D-131 patter
itself and every crate it shares, without warnings; the codebase guide's
"Porting" lists what a port fills in). No placeholder crate:
an empty one proves less than that check. Steve has no Windows machine
now; speed to a first window is not a goal ("max speed to first window is
not a concern").

**D-104 macOS is AppKit and Metal only: the miniquad fallback is gone**
(amends D-52, which kept `PATTER_BACKEND=miniquad` "as a fallback for a
while"). Steve, typing in the native window daily: "not sure we need to
keep miniquad support in OSX anymore at all ... I like having two examples
of the renderer and I think it gives us some finer Mac specific control".

- There are still two GPU renderers, Metal and OpenGL, each held to the
  software renderer on the golden scenes.
- The fallback's last use was to run the OpenGL renderer on the Mac. That
  check now runs on Linux under a virtual display, no window on anyone's
  screen: `xvfb-run -a -s "-screen 0 1600x1200x24" cargo run -p
  patter-render-miniquad --example check` (run on the X11 machine before
  the cut: every scene equal, largest difference 0).
- Gone with it: miniquad's macOS backend, its Apple bindings and its Metal
  context (some 4,800 lines of the copy), the `objc-rs` dependency,
  `patter-platform`'s `apple.rs` (workarounds for M-1, M-2 and M-8 on
  macOS), the `pbcopy`/`pbpaste` clipboard, `WindowConfig::miniquad`. The
  copy, `mq.rs` and `patter-render-miniquad` are compiled on Linux only;
  from the Mac they are type-checked and linted with `--target
  x86_64-unknown-linux-gnu`, and tested on the X11 machine.
- `PATTER_BACKEND` now means `x11` or `wayland`. patter 0.4.0.

**D-105 The event loop on X11 waits, and any thread can wake it** (closes
tf-updates.md M-1 and M-9; the M4 acceptance criterion "idle CPU 0%" on
X11, open since M4).

- **What was wrong.** With `blocking_event_loop` miniquad's X11 loop
  waited in `XNextEvent` and its Wayland loop in a `poll` of the display:
  `window::schedule_update()` from the reader thread queued a request
  nobody looked at until the next key or pointer event. So patter ran the
  other loop, which draws every vsync, idle or not. And `schedule_update`
  took the display's lock, which the loops read with
  `try_lock().unwrap()`: a wake at the wrong moment was a panic of the
  main thread (M-9).
- **Now** (`crates/patter-miniquad/src/native/wake.rs`): the loops wait on
  the window system's connection and on a pipe. `schedule_update` sets a
  flag and, if it was not set, writes one byte: no lock, no channel, no
  window needed, so a wake is safe from any thread, before the window
  exists and after it is gone (patter's `ALIVE` lock around it is gone).
  The loop empties the pipe and reads the flag once per turn, in that
  order, so a request between the two leaves its byte and the next wait
  returns at once: none is lost. Requests to the loop (cursor shape,
  window size) and the quit flags wake it too. The loops take the lock
  with `lock()`.
- **When a waiting loop draws:** when the turn handled events, when an
  update was asked for, and for the first frame. Upstream drew only when
  asked; patter's `App` is drawn after events and on wakes on every
  platform (things that bite, 10), and the copy now does that itself.
- **X11 waits by default; Wayland does not yet.** The wake is in both
  loops, but the waiting loop has been run only on X11 (under Xvfb, and
  Steve's machine is X11). Wayland keeps drawing every vsync until it has
  been tried under a compositor; `PATTER_BLOCKING=1` turns the waiting
  loop on there, `PATTER_BLOCKING=0` gives X11 the old one. (Wayland
  waits by default too since D-120, once it had been tried under sway.)
- **Measured** (the X11 machine, Xvfb, release build, a shell idle at its
  prompt for 5 seconds): 0 clock ticks of CPU with the waiting loop, 1104
  with the loop that draws every frame (software OpenGL with no vsync
  under Xvfb, more than two cores' worth; on a real display it was a
  frame's work 60 times a second).
- **Tests:** `wake.rs`'s `a_request_is_taken_once_and_ends_a_wait`;
  `crates/patter-miniquad/tests/wake.rs` opens a window whose loop waits,
  and from another thread counts the frames of an idle second (none) and
  of five wakes (five), then lets four threads wake it two thousand times
  each and orders the quit (under Xvfb; against the old loop it never
  returns); `mq.rs` `the_loop_waits_and_a_wake_needs_no_window`.
- **For Steve on X11** (try-me section 11): every draw now follows an
  event or a wake, so anything that used to animate for free must have
  asked for its frames. Output, the first frame and a child's exit were
  checked under Xvfb; keys, the pointer, blinking, the bell, popups and
  input methods need a person (or `xdotool`, once it is installed there).
  patter 0.4.1.

**D-106 The window's title follows the program on X11 and Wayland**
(closes tf-updates.md M-2). miniquad took a title once, when the window
was made, so OSC 0 and 2 did nothing there and the title stayed "patter".
The copy has `window::set_window_title` now: a request to the loop, which
sets it as the window's creation does (X11: `Xutf8SetWMProperties` and
`_NET_WM_NAME`; Wayland: `xdg_toplevel.set_title`, or libdecor's when it
draws the frame). A title comes from whatever program runs in the
terminal, so the copy cleans it where it leaves (`title_text`): no control
characters (upstream's `CString::new(title).unwrap()` panicked on a NUL;
a title bar is one line; a task list shows what it is given) and at most
1024 characters. Tests: `a_title_holds_no_control_and_has_an_end`;
`tests/title.rs` changes the title from another thread while the loop
waits and looks for the window by its new name (`xwininfo`, under Xvfb).
Checked end to end under Xvfb: patter's window is called what the child's
OSC 2 said. Wayland's side is written and not run (no compositor there
yet). patter 0.4.2.

**D-107 A second trim of the copy: what a terminal does not use.** Steve
asked to "look for any other areas to trim". Gone, 2,700 lines of 13,400:

- **Leftovers of the removed platforms:** `WebGLVersion` and the Android
  settings in `conf.rs`, `window::show_keyboard`, `KeyCode::Back`,
  `Backend::Metal`, `ShaderSource::Msl`, the WebGL 1 test in the GL layer,
  three EGL bindings only Android called, and two source files no `mod`
  named (`linux_x11/x.rs`, 995 lines, and `rand.rs`: never compiled).
- **Features of a game library:** `fs` (asset loading), `log` and its
  `log-impl` feature, `date`, `ElapsedQuery` (GPU timing) with its GL
  bindings, and cursor grab with raw mouse motion.
- **libXi is no longer loaded.** Raw motion was its only use, and
  upstream's X11 backend failed to start without the library. Wayland no
  longer binds pointer constraints or relative pointers.
- **No window icon on X11 for now.** `Conf::icon` defaulted to miniquad's
  logo (900 lines of pixels), which patter's window showed. The default
  is `None`, which sets no icon; `Icon` stays, so patter can pass its own
  (the macOS one is drawn by `packaging/macos/make-icon.py`): offered,
  not done. Done since: D-138.
- **Kept though unused:** drag and drop, touch, fullscreen, the window's
  position, the IME calls, EGL on X11, libdecor and the fallback
  decorations, every texture format and render pass.

Three lints left the list of debts in `lib.rs` (`not_unsafe_ptr_arg_deref`,
`mut_from_ref`, `collapsible_match`); six remain. Test: `tests/title.rs`
also reads `/proc/self/maps` while the window is open and finds no libXi
(it fails on the tree before). Checked on the X11 machine: every test,
the OpenGL check against the software renderer, a screenshot of a window
under Xvfb. What the trim's reader noticed and did not touch is for the
copy's review: a dropped file is read whole into memory on the event
thread whether or not the application wants it; `Module::try_load`
panics on a missing symbol where the fallbacks expect an error; an empty
shader log panics; `eglChooseConfig` on zero configs panics. patter 0.4.3.

**D-108 The window's focus is told as focus, on X11 and Wayland, and not
for keyboard grabs** (closes tf-updates.md M-3; replaces D-54's reading of
two misnamed events). miniquad had no focus event. On X11 it called
`window_restored_event` and `window_minimized_event` for `FocusIn` and
`FocusOut`, which patter took as focus (D-54); on Wayland it called them
when the keyboard entered and left, which patter ignored, so the window
always looked focused there and DEC mode 1004 reported nothing.

- The copy has `EventHandler::window_focus_event(focused)` and no
  "minimized" or "restored" (nothing in it ever told of minimizing). It
  is called when the focus changes, never twice with the same value.
- **X11 leaves out the `FocusOut` and `FocusIn` of a keyboard grab**
  (modes `NotifyGrab`, `NotifyUngrab`), as GLFW and SDL do. A window
  manager grabs the keyboard around a key chord, for its menus and
  while it moves a window; patter went hollow and back, and sent `CSI O`
  and `CSI I` to a program that asked for focus reports, at every chord.
- Wayland sends `Focus` now. Its side is written and not run (no
  compositor on the test machine yet).
- Tests: `only_changes_of_focus_are_passed_on`,
  `a_keyboard_grab_is_no_change_of_focus`, `mq.rs`
  `focus_reaches_the_application_on_x11_and_wayland`, and
  `crates/patter-miniquad/tests/input.rs`: a window under Xvfb, and a
  second connection to the server that gives it the focus, grabs and
  releases the keyboard, takes the focus and gives it back. The handler
  hears true, false, true; with the grab rule off, five events.
  patter 0.4.4.

**D-109 A keypad key is named by what it does: digits type, and with Num
Lock off the keypad is Home and the arrows** (closes tf-updates.md M-10
and the fourth review's "Later" item). miniquad looks a key up without
modifiers, so the keypad's 7 was `Kp7` whether it typed a 7 or was Home.
Two things followed on X11 and Wayland:

- with Num Lock off patter still typed digits from the keypad (it sends
  the keypad's text from the key event), where xterm, kitty and the rest
  send Home, End, the arrows, the page keys, Insert and Delete;
- under the kitty keyboard protocol patter could not know whether text
  followed, and sent the keypad's escape code, Num Lock on or off: no
  digits from the keypad in fish (D-101 fixed that for macOS only).

Now both backends also look at what the key gives with the modifiers and
locks as they are (X11: `XLookupString`; Wayland:
`xkb_state_key_get_one_sym`), and `keypad_now` names the key: `Kp0` to
`Kp9` and `KpDecimal` while the keysym is the digit's, the navigation key
when it is `KP_Home` to `KP_Delete`. What Shift does to the keypad is the
keyboard map's choice and is followed. The middle key without Num Lock
(`KP_Begin`; xterm sends `CSI E`) has no key code and sends nothing: not
done. (Done since: D-145.) In `patter-session` a keypad digit is then a key that types on
every system, so under the kitty protocol it is left to its text event
(flag 8, a chord or its release still make the escape code).

Tests: `a_keypad_key_is_what_it_does_now` (every keypad keysym);
`tests/input.rs` sends the window key events for the keypad's 7 and
decimal key with and without Num Lock and reads what the handler is
told (Home and Delete with no character; `Kp7` and `KpDecimal` with
theirs); `keys.rs` `kitty_keypad_types` (Linux as macOS). Wayland's side
is written and not run. patter 0.4.5, pitter 0.6.2 (`patter-session` is
in both; pitter's own keys come from the outer terminal and do not
change).

**D-110 A deleted texture leaves the binding cache, and the OpenGL
renderer frees what it no longer uses** (closes tf-updates.md M-7).
OpenGL gives a deleted texture's name to the next texture made. The GL
layer's cache of bound textures kept the dead name, so `bind_texture`
skipped the bind for the new one, and its storage and pixels went to
whatever was really bound: glyphs missing or wrong after a font change,
found by the GPU check at M3. patter's renderer therefore never deleted
a texture (`retired`): every atlas page of an old size, every popup
bitmap and every offscreen target stayed until the program ended.

- `GlCache::forget_texture` takes the name out of every slot and out of
  the stored binding; `delete_texture` calls it (upstream has
  `clear_texture_bindings` there, commented out). Deleting the render
  pass that is the current one clears that too.
- The renderer deletes atlas pages, popup bitmaps and offscreen passes
  when they are replaced; `retired` and `retired_passes` are gone.
- Tests: `crates/patter-miniquad/tests/texture.rs` draws with one
  texture so that it is the bound one, deletes it, makes a second and
  reads it back (all zeros without the fix, under Xvfb); the OpenGL
  check against the software renderer, which makes new pages and targets
  for every scene, passes with real deletion (difference 0).
- Not done: the texture table itself (`Textures`, a `Vec`) never
  shrinks, a few words per texture ever made. For the copy's review.
  patter 0.4.6.

## Review (2026-12-03, the copy of miniquad)

Steve: "vendor miniquad and then we can fix the issues, review it for
other issues and generally make it our own". With the copy in the tree
and cut down (D-102 to D-110), three reviewers, each in its own worktree,
wrote failing tests and fixed nothing: the OpenGL layer with patter's
renderer on it, the X11 backend with patter's side of it (`mq.rs`,
`x11_primary.rs`), and the Wayland backend. The first two ran their tests
on the Linux machine under Xvfb. No compositor was installed there, so
the Wayland reviewer wrote one: a socket pair whose far end speaks the
wire format by hand, with the backend's real listeners, libwayland,
xkbcommon, libdecor and Mesa's EGL on the near end.
Upstream's default on Linux is X11, and little of what follows for Wayland
can have been met there often; the X11 findings are mostly in the
clipboard, which a game uses rarely and a terminal all day. Every fix has
a test that failed without it unless it says "by reading". patter 0.4.7
to 0.5.6; pitter is untouched. It took two sessions, both on 2026-12-03.
The first fixed the OpenGL layer and X11 and stopped half way through
Wayland, whose fixes the reviewer had written and never compiled. The
second came once a compositor was on the Linux machine (sway and weston,
headless): it read that draft as a stranger's patch, made it build, took
it in, and ran the backend and patter on a real compositor, which found
F12 for certain and the AltGr slip below. `tests/wayland.rs` now runs a
headless sway in CI.

### Decisions

**D-111 What a context can do is read from its version and its
extensions, and the renderer refuses a context it cannot draw on.**
Upstream took everything whose version string did not begin with "2" for
modern: OpenGL 3.0 to 3.2 was told to have instanced arrays (core in 3.3)
and drew garbage, and nothing said whether the swizzle that alpha
textures are read through exists. `features_of` (pure, unit-tested on the
version strings drivers give) reads the numbers and asks for
`GL_ARB_instanced_arrays` and the swizzle extensions below 3.3;
`Features::alpha_swizzle` is new; `MiniquadRenderer::new` panics with the
context's version when either is missing (`old_context` test: refused or
drawn right). Two things every window got without asking for them are
gone: a debug context on GLX (the context's flags were given the value of
the core-profile bit, which among the flags is the debug bit) and a 4x
multisampled framebuffer on EGL, so on all of Wayland (`EGL_SAMPLES` is
"at least", and the default count of 1 is not 0).

**D-112 The OpenGL layer's safe functions check what they hand to
OpenGL.** They are safe Rust functions that pass a slice's pointer to a
call which reads or writes a size computed elsewhere:
`texture_read_pixels` (no length check, and rows padded to four bytes, so
a 3-pixel-wide alpha texture read back wrong and past the slice),
`texture_resize`, `apply_uniforms` (a bound that compared floats with
bytes and left out arrays), RGBA16F uploads (declared as 32-bit floats,
sized as 16-bit ones). Each now refuses a slice of the wrong size. None
was reached by patter's renderer, whose sizes are right; the functions
are public and the renderer will grow. Not done: a draw call's counts
against the index and vertex buffers (Later).

**D-113 The backend that opened the window says which it is, and a
window that cannot be opened is an error with its reasons.** patter
guessed X11 or Wayland from the environment, and the order of key and
text events, the wheel's unit, PRIMARY and whether the loop waits all
followed the guess: wrong whenever a display was named and not there.
And the fallback it guessed about did not exist: with no X server
`XOpenDisplay` failing was a panic, so a Wayland session without Xwayland
never got its window.

- `window::window_system()` is set by the backend once it has reached
  its display; `mq.rs` asks it when the window is open.
  `conf.platform.wayland_blocking_event_loop` lets the caller say whether
  the loop waits on each (D-105's defaults, now without a guess).
- `try_start` returns `NoWindow` with what each attempt lacked ("X11: no
  X server to connect to; Wayland: no compositor or library to use");
  `start` prints it. patter prints it and exits 1.
- Within X11: where GLX cannot make a window (the extension, a
  configuration, a visual, `ARB_create_context`) it is an error and EGL
  is tried, and the other way round; EGL makes its context before its
  window. These were panics, and the EGL loop had never been run: an X
  server without GLX (`Xvfb -extension GLX`) shows it works, the
  renderer matches the software renderer there (GLES 3.2), and CI runs
  that. Test `no_glx` starts such a server itself.
- A backend that stored its display data and then gave up no longer
  makes the next one panic. A library without one of its symbols is an
  error like a missing library.

**D-114 A selection is a conversation with another program, and the
window does not trust the other side of it.** (X11 here; Wayland's is
D-118.) The owner of the clipboard may be slow, stopped, gone or
hostile, and the read ran on the event thread:

- Each step of a read waits one second at most (`READ_WAIT`) and a read
  takes 64 MiB at most (`READ_MAX`). It waited for ever: copy in a
  program, stop it, paste in patter, and the window was dead.
- The read takes only its own events from the queue
  (`XCheckTypedWindowEvent`). It used `XNextEvent` in a loop and threw
  away what else it met: keys typed behind the paste key, a resize, the
  close button. The loop then waited in `XNextEvent` for events that
  were gone, where no wake reaches it; it now asks before each event
  whether one is there.
- A clipboard sent in pieces (INCR) is read by its own property only. Any
  property change of the window ended it (a window manager makes them at
  any time): part of a command line reached the shell. Every piece
  leaked.
- Text is format 8. A format 16 property was read at four bytes an item,
  twice Xlib's buffer; the format is the owner's choice.
- As owner: `TARGETS` is answered (ICCCM 2.6.2; programs that ask it
  first saw an empty clipboard after a copy in patter), with
  `UTF8_STRING`, `text/plain;charset=utf-8`, `TEXT` and `STRING`. A
  text too big for one request was refused; it had been "given" in a
  property that was not there. Since D-126 it is sent in pieces. patter's own clipboard is read without the server.
- The clipboard has its own lock (it shared the display's, which every
  `window::*` call takes), and is dropped before the connection closes.
- In patter: when the clipboard gives no text, a paste gives nothing. Its
  own remembered copy was the fallback, which is by then older than what
  the clipboard holds: copy a command line, copy a picture elsewhere,
  paste, and the command line came back (PRIMARY had this fixed in the
  third review).
- Not done: sending a clipboard in pieces (16 MiB is the limit of one
  request on X.Org; a copy that big is refused), `TIMESTAMP` and
  `MULTIPLE`.

**D-115 X errors do not end the process.** Xlib's own handler prints the
error and calls `exit`. The window sends requests that name other
programs' windows (the answer to a request for the clipboard), and a
paste tool that exits before its answer made that a `BadWindow`: the
terminal and its shells were gone, unless PRIMARY's connection had
happened to install its handler. The copy installs an ignoring handler
when it opens the display and keeps it.

**D-116 The window takes no drops.** Upstream's window said it speaks
XDND, accepted whatever was dragged onto it, read every dropped file
whole into memory on the event thread, and never told the source it was
done; patter did nothing with a drop, so the user saw "accepted" and
then nothing. Any client could start one with three messages. The copy
no longer speaks XDND, and on Wayland an offer dragged over the window
is destroyed unanswered, which refuses it (upstream asked for it as
`UTF8_STRING` and read it as paths). `files_dropped_event` and
`window::dropped_file_*` are gone from the copy's interface. Dropping a
file to paste its path is a feature to build when it is wanted, on all
three systems.

**D-117 Keys on X11.** A key's name comes from Xlib's own copy of the
keyboard map (`XkbKeycodeToKeysym`), which it keeps current: upstream
asked the server at every key event, two round trips a key stroke, and
asserted that an answer came, so a key event with a code no keyboard has
(any client can send one) ended the process. No key is held after a
`FocusOut`, a grab's included: a key released while the keyboard was
elsewhere was a repeat at its next press for good (under the kitty
protocol a repeat with no press). AltGr (`ISO_Level3_Shift`,
`Mode_switch`) is no Alt: a click with it held was an Alt+click. (Wayland
had the same slip, found under sway: fixed the same way, test
`altgr_is_no_alt`.)

**D-118 Wayland's clipboard, as X11's (D-114): bounded, and in the
names Wayland programs use.**

- Text is offered and asked for as `text/plain;charset=utf-8` and
  `text/plain`, then X11's `UTF8_STRING`, `STRING` and `TEXT`. Upstream
  knew `UTF8_STRING` only, so nothing came from a program that offers
  only the Wayland names, and Qt programs saw nothing (F7).
- The window's own copy is recognised by a type only its source offers
  (`application/x-miniquad-window-<pid>-<time>`) and pasted from
  memory. Asking the compositor sent the request back to this very
  thread, which then waited for itself once the text was longer than a
  pipe holds (F3).
- Another program's text costs no round trip: a flush, then a read of
  the pipe that ends at one second of silence, five seconds in all or
  32 MiB, and then nothing is pasted. Upstream read to the end, on the
  event thread, without a limit (F4). Its round trip also ran every
  listener in the middle of the application's event (F14).
- What was copied here is written to each reader on a thread of its
  own: at most eight at once, and a reader that takes nothing for ten
  seconds is given up. Upstream wrote once on the event thread and
  ignored a short write.
- A copy claims the selection with the serial of the last key, button or
  keyboard focus, or at the first keyboard focus when there has been
  none. Upstream had none to give, so a copy before any key did nothing.
- An offer that is replaced is destroyed; upstream kept every one.

Tests: the reviewer's (F3, F4, F7, the leaked offers), and under sway
`tests/wayland.rs`: a paste of `wl-copy`'s text, and the window's copy
read by `wl-paste`. patter by hand under sway: Ctrl+Shift+V, and OSC 52
read by `wl-paste`.

**D-119 On Wayland a frame waits for the compositor in the loop, not
in EGL (F12).** With a swap interval of 1, Mesa waits in
`eglSwapBuffers` until the compositor asks for the next frame, and a
compositor does not ask a window it does not show (on another
workspace, minimized). The loop sat there and heard nothing: the close
button, the compositor's pings, keys. Under sway, patter hidden and then
closed stayed open until its workspace was shown again, in either
loop. Now:

- EGL's swap interval is 0, and each frame shown asks for a
  `wl_surface.frame` callback.
- `plan` (pure, unit-tested) decides each turn. A frame is shown when
  the compositor has asked for one and there is something to show; until
  then the loop waits in `poll`, where it hears everything. A
  configuration's `swap_interval` of 0 still means no waiting at all.
- After 100 ms without an ask (`FRAME_STALL`), the window is taken to be
  out of sight. A frame the application asks for is then drawn unseen,
  at most that often, and shown at the next ask: patter's own work in
  `draw` goes on while hidden (the title, the bell, the end of the
  session).
- In the loop that does not wait, a frame is drawn at each ask (about
  62 a second under sway when shown) and none while hidden, where it
  used to spin in EGL.

Tests: `a_frame_shown_asks_for_the_next_and_the_answer_lets_one_be_shown`,
`the_loop_draws_when_asked_and_waits_otherwise`, and `tests/wayland.rs`.
Hidden, a redraw is asked for and must come, then the window is closed
and must end; with EGL waiting as before it is still open after 40 s.
The F10 test also needed a frame (`before_swap`) before it looked for
`set_buffer_scale`. A new scale is sent with the first buffer drawn at
it, because sent with the configure's commit it met the old buffer, and
a buffer whose size is no multiple of the scale is a protocol error
that ends the connection. Under sway: 1→2→1→2 while running, and
401 by 301 at scale 2 (an 802 by 602 buffer).

**D-120 The loop waits for events on Wayland too.** D-105 left Wayland
drawing every vsync by default until the waiting loop had been tried
under a compositor. It has been, under sway: `tests/wayland.rs` passes
with either loop, and so does patter itself, driven by hand (typing,
compose, paste, OSC 52, output with no input, the close, the close
while hidden). Idle and shown, the old default drew about 62 frames a
second; the waiting loop draws none. `PATTER_BLOCKING=0` still asks for
the other, on either system.

**D-121 Dead keys and the Compose key, on X11 and on Wayland.** Neither
backend had any: a key's keysym went straight to its character, so a
dead key typed nothing and the letter after it came out bare, and the
Compose key did nothing (F9; X11's reviewer found the same).
`native/compose.rs` feeds each key press's keysym to xkbcommon's compose
tables (`xkb_compose`, from the libxkbcommon both backends load already:
no new dependency), for the locale of `LC_ALL`, `LC_CTYPE` or `LANG`,
falling back to "C". A sequence begun is forgotten when the keyboard
leaves. The key's own event is sent as before; only its text changes.
Not done: an input method (XIM, or Wayland's text-input), for the
languages that need one. Tests: `compose.rs`'s, expected by hand from
libX11's `en_US.UTF-8/Compose` (é, É, ´, ©, ﬀ, —; a sequence that leads
nowhere types nothing); X11's reviewer's `tests/compose.rs`; and under
sway `tests/wayland.rs` and patter by hand (`dead_acute e`,
`Multi_key o c`, à, ü).

**D-122 In the copy, an `unsafe fn`'s body works under the function's
contract.** Edition 2024 (D-25's edition, which the copy moved to from
upstream's 2018) warns about an unsafe operation in an `unsafe fn`
outside a block of its own (`unsafe_op_in_unsafe_fn`), so every such
body would need a block. In patter's other three crates with `unsafe`,
each block carries its `// SAFETY:` comment. The copy has some ninety
`unsafe fn`s, most of them callbacks that are calls into the window
system's libraries from end to end. A block around each body would only
repeat its function's contract, so the lint stays allowed there, with
that reason in `lib.rs`. Every block that is written has its comment,
and `clippy::undocumented_unsafe_blocks` is denied as in the other three
crates. The Wayland protocol tables, which upstream made `static mut`
only because they hold raw pointers, are plain statics: nothing ever
wrote to them.

**D-123 A safe call of the copy's OpenGL layer is checked, not trusted**
(2026-12-03, the review's Later list). The review made the GL layer's
safe functions check sizes (D-111); what was left is now checked too. A
draw's counts are checked against the buffers bound: the indices read
must have been written (an index buffer keeps a copy of what it holds),
and the vertices they name and the instances drawn must end inside every
enabled attribute's buffer, divisors followed. A draw that does not fit,
or has no index buffer bound, does nothing (a line on stderr in debug
builds), where OpenGL would read past the buffer or upstream panicked.
A pipeline whose shader was deleted stays, and does nothing when applied
or drawn with. Texture sizes are checked arithmetic
(`TextureFormat::size` is an `Option<usize>`), and an `Array` source is
checked face by face and level by level; upstream uploaded every mipmap
level at level 0's size, and each has its own now. A render pass checks
its framebuffer's completeness: `try_new_render_pass` and
`try_new_render_pass_mrt` return a `RenderPassError` (no attachments,
resolves that do not match the colors, an incomplete framebuffer), and
`new_render_pass` keeps its signature and panics with the error, as
before for its other failures. patter's OpenGL renderer treats a popup
bitmap of the wrong length as the software renderer does (too few bytes
ignored, the first of too many used), and an offscreen target that
OpenGL cannot draw into is reported and the frame goes to the window.
Tests: `tests/draw_counts.rs`, `deleted_shader.rs`,
`texture_array_len.rs`, `pass_incomplete.rs` in the copy;
`patter-render-miniquad`'s `tests/refused.rs`.

**D-124 Wayland: a size asked for is taken where the size is the
window's** (2026-12-03). `window::set_window_size` was ignored on
Wayland. patter calls it once, to bring a window that opened before its
scale was known to the grid asked for. A floating window now resizes as
a configure does (the buffer, `wl_egl_window_resize`, the resize event;
libdecor is told too). The size is in the application's pixels, as on
X11 and as patter passes it, rounded up to whole compositor units.
While the last configure said maximized, fullscreen, resizing or tiled,
the request is ignored: there the size is the compositor's. The states
come from `xdg_toplevel.configure` (`xdg_wm_base` is bound at up to 2,
which has the tiled states) or from libdecor's
`libdecor_configuration_get_window_state`.

**D-125 The wheel in notches on both backends** (2026-12-03). Wayland's
wheel was the axis value, taken as 10 a notch, where compositors send 10
or 15. The seat is now bound at up to version 8; from version 5 the
axes are summed to the pointer's frame and told in notches, from
`axis_value120` (120 a notch), else `axis_discrete`, else the value at
10 a notch (a touchpad, which has no notches, scrolls smoothly as
before). The copy tells notches on X11 and Wayland alike, so `mq.rs`
no longer divides. Touch, on the way: a touch down took the pointer's
focused surface, so a touch on a decoration made the window ignore the
pointer, and a touch's end was lost while the pointer was over a
border. A touch now belongs to the window it went down on, by its id.
Touch is tested against the played compositor only: headless sway has
no touch device.

**D-126 X11: big selections in pieces, refusals as errors, the scale
followed, the window system as the window says** (2026-12-03, the
review's Later list).
- **A clipboard too big for one request is sent by INCR** (ICCCM
  2.7.2), from the event loop and never blocking it: pieces of at most
  1 MiB, each written when the asker deletes the property; an asker
  that takes no piece for 5 s is dropped with what it held, and at most
  8 transfers run at once. The text is shared between them (`Arc<str>`).
  A property change no longer draws a frame.
- **A PRIMARY sent by INCR is read** (`x11_primary.rs`): 300 ms for the
  answer and for each piece, 5 s and 64 MiB in all; one property may
  now be up to 64 MiB as well (it was about 3 MiB).
- **A window or GLX context the server refuses is an error**, not a
  panic: X errors are watched around those requests
  (`watch_errors`/`watched_error`, for that display only, with an
  `XSync`), the window is destroyed, and EGL is tried after GLX as at
  start-up (D-113); an EGL surface or make-current that fails is an
  error with what was made cleaned up. libGL and libEGL stay loaded
  while the display is open: Xlib runs GLX's close hook from libGL at
  `XCloseDisplay`, and unloading it first was a crash.
- **The scale follows `Xft.dpi`** while the window is open: the window
  listens to the root window's `RESOURCE_MANAGER`, reads `Xft.dpi` from
  the property as it is now (Xlib's copy is from when the display was
  opened), and with `high_dpi` sends a resize at the new scale, from
  which patter recomputes the font.
- **About names the window system the window is on**
  (`Platform::window_system`), not the environment's guess (which said
  Wayland when `WAYLAND_DISPLAY` named no compositor and the window had
  fallen back to X11). `--version` never named one.

Tests (each failed on Linux before its fix): the copy's
`clipboard_big.rs` (20 MiB read piece by piece beside an asker that
stops), `window_refused.rs`, `glx_context_refused.rs` (Mesa's
`MESA_GL_VERSION_OVERRIDE=2.0`), `xft_dpi.rs`; patter-platform's
`primary_sent_in_pieces_is_read_whole` and `tests/window_system.rs`.

### Fixed besides, by area

**The OpenGL layer.** A clear obeyed the last pipeline's color and depth
masks. A shader made between `apply_pipeline` and `draw` stayed in use,
and a pass made while another was drawn sent the rest of it to the
window. Only the first attachment of a multisampled pass with several was
resolved. The depth test ran only where depth was written.
`delete_pipeline` left the pipeline current. GLX's choice of a
framebuffer configuration dropped the alpha and depth differences (`=`
for `+=`). An empty shader log panicked and every log lost its last
character; shader and program objects leaked on failure; the source was
passed as a `[CString]` cast to C pointers. A texture array's last mipmap
level was the number of faces. The table of textures only grew (D-110's
"not done"): a deleted texture's place is used again.

**X11.** A quit asked for from another thread is acted on without an
event. A turn of the loop has an end under a flood of events.
`set_fullscreen(false)` asked the window manager to add a state named by
the empty atom, after hiding and showing the window; it asks to remove
the fullscreen state (test `fullscreen`, which is the window manager).
`XCreateFontCursor`'s argument is an unsigned int (a short on the stack
of an aarch64 call).

**Wayland** (besides the findings below). libdecor's callback tables are
as long as libdecor's, with the popup callback it calls without
looking. A decoration the compositor leaves to the window is said on
standard error. The close button is an event in the queue, not a flag
set under the display's lock where a waiting loop did not look. A
keyboard map is read with its length (it need not end with a NUL), and
one that does not compile leaves the last one in place. A repeat delay
of 0 is a gap's wait, not a timer that never fires. A touch device
taken away cancels its touches. A monitor that goes is released.

**The copy as patter's own code.** The six lints it allowed by name as
debts are gone with the code they hid (the last with the `static mut`
protocol tables, D-122). Every `unsafe` block has its `// SAFETY:`
comment, and the crate denies blocks without one. It is on edition 2024,
and its tests set the environment in blocks that say why nothing reads it
then. Writing the comments found that
`Module::get_symbol` copied a pointer's bytes into any type it was asked
for, and that `gl_info` read the version string without looking whether
there was one.

### Checked and found sound

- The renderer against the software renderer: OpenGL 4.6 on GLX, GLES
  3.2 on EGL, in a window, and over a sequence of frames that makes and
  deletes textures (D-110's guard).
- Every Xlib struct the code reads or writes against the C headers on the
  Linux machine (sizes and the offsets of the fields used, 69 values,
  compared with a compiled C program), and the function signatures (one
  wrong: `XCreateFontCursor`).
- The wake (`wake.rs`): no lost wake between taking the request and the
  wait; `turn` waits only after a count of 0. Keyboard map changes are
  followed. Focus and its filter (D-108), the title (D-106), a garbage
  `Xft.dpi` (scale 0, which patter guards).
- `x11_primary.rs` (layouts, the thread and its shutdown, bounds) and
  `mq.rs` (key and text order, wheel units, quit).
- Wayland, by its reviewer: every core listener against wayland.xml for
  the versions bound, the opcode constants and the argument lists of
  every request, the extension tables, the keyboard (key before text,
  the keypad, focus), the balance of `prepare_read` and `cancel_read`,
  the wake.
- Wayland on a real compositor (sway 1.12 and weston 15, headless, on the
  Linux machine): the renderer against the software renderer, every
  golden scene, under each; patter by hand under sway (the screen, keys,
  compose, both clipboards, scales, an odd size, the close, hidden or
  not, idle CPU); and the whole of `tests/wayland.rs` on sway's software
  renderer as CI has it.

### Later (seen, not done)

- OpenGL (the first list's items done, D-123): an atlas update whose
  data is not its width by its height still panics (the software
  renderer panics too; patter's own sizes are right); applying or
  deleting a deleted pipeline, and deleting a shader twice, panic.
  Done since: D-151.
- X11 (the first list's items done, D-126): no input method (XIM;
  compose and dead keys work, D-121; Wayland's done since D-154, XIM
  left: D-154). PRIMARY's owner side still
  refuses a selection over 192 KiB (patter keeps it for its own
  pastes), and a PRIMARY read given up part way leaves its owner to its
  own timeout (INCR has no way to say stop). (The 192 KiB and a late
  answer taken by the next read: done since D-142.) An EGL surface that cannot
  be made has no test: nothing found makes Mesa refuse one. One run of
  the whole suite hung in `clipboard_silent_owner` once, beside two
  crashing tests that are fixed; it has not come back since.
  (These four, with touch on a real compositor below, closed 2026-12-04
  at Steve's word as known limits: INCR has no way to say stop; nothing
  makes Mesa refuse a surface; the hang never came back; headless sway
  has no touch device. "Reset Terminal asks first", below.)
- Wayland (the size asked for and the wheel done, D-124, D-125): no
  input method (text-input v3; done since D-154). Touch has not met a real compositor
  (headless sway has no touch device), and the wheel has not met one
  either (no tool scrolls on it): both rest on the played compositor.
  The wheel over a decoration still goes to the application. The seat
  is not bound at 9 (`axis_relative_direction`). Done or closed since:
  D-153.
- The copy passes patter's lints with none allowed but
  `unsafe_op_in_unsafe_fn` (D-122): upstream's five are gone, its
  public `unsafe fn`s have their Safety sections.
- M-4 (a scale event) is closed as not needed: patter's `Resize` comes
  with every change of scale (the Wayland backend always sends one; the
  F10 test checks it), and X11 sends one when `Xft.dpi` changes
  (D-126).

### Wayland: the findings and what became of them

The reviewer's tests are in `linux_wayland.rs`'s test module: a
compositor played over a socket pair, each test in a child process of
its own, no display needed (`cargo test -p patter-miniquad --lib --
linux_wayland` on Linux). Twenty-two tests, nineteen of which failed.
The reviewer then wrote fixes on its branch and was stopped before
compiling any of them. The second session read that draft, made it
build (two constants and an opcode it named and nobody had defined, the
test helper brought to the new shapes), took it in, and added F12's fix
and the tests below. All of the module's tests pass (46 with the
frame-pacing and AltGr ones).

- F1 **hang**: the key-repeat timer was read blocking, after the events
  that may have disarmed it; a key released as it repeated stopped the
  loop for good. Now the timer descriptor does not block, and its count
  is read once a turn.
- F2: the clipboard had the display's lock. Fixed in the first session
  (D-114).
- F3 **hang**: pasting the window's own selection above 64 KiB. F4
  **hang**: a paste waited without limit. Both D-118.
- F5 **crash at start** when a global or capability was missing or late:
  start-up was two dispatches. It is two round trips now, and everything
  a compositor may lack is looked for before use; without
  `wl_compositor` or `xdg_wm_base` there is no window, and the caller
  may try X11. F6 **crash**: a keymap that did not compile, or the
  `no_keymap` format. Both are refused with a message, and the last
  keymap stays.
- F7: the clipboard's names, D-118.
- F8: `wl_seat.capabilities` sent again made a second keyboard (every
  key twice after a mouse was plugged in). Each device is kept, or
  released when it goes.
- F9: compose and dead keys, D-121.
- F10: the scale was that of whichever monitor was announced last, with
  no resize and no buffer scale. It is now the largest of the monitors
  the window is on, told to the application with a resize and sent with
  the first buffer drawn at it (D-119).
- F11: the waiting loop waited without flushing what its listeners had
  asked to send (a pong, an ack). It flushes first.
- F12 **hang while hidden**: confirmed under sway; D-119.
- F13: a click right after the pointer entered was at (0, 0). The
  enter's place is kept.
- F14: a paste from a handler dispatched events into the list the loop
  was draining. A paste no longer dispatches (D-118), and the loop takes
  the list before it tells the application.
- F15: multisampling by default. Fixed in the first session (D-111).
- F16: libdecor without a loadable plugin panicked. It gives a bare
  window now. F17: libdecor's callback structs were 3 and 1 pointers
  long where libdecor's are 14 and 11; they are libdecor's length now.
- F18: the repeat timer ran on after the keyboard left. It stops.
- F19: the window system was guessed. Fixed in the first session
  (D-113).
- F20, smaller: offers are destroyed and a copy before any key works
  (D-118); a listener on the toplevel decoration; a repeat delay of 0;
  drops are refused (D-116); the compositor going away ends the loop
  with a message instead of a panic; AltGr is no Alt (D-117).
  `SetWindowSize` and the wheel's unit followed from the Later list
  (D-124, D-125).

## Rows in chunks (2026-12-04, at Steve's request)

Steve asked for less memory without giving up speed, and suggested a
chunked ring buffer (what tmux does); the bar agreed beforehand was that
it goes in only if it matches or beats the old rows on speed. The trimming
experiments before it (rows cut to their text when idle, or when they
entered scrollback) cost throughput and were dropped.

**D-127 A screen's cells live in chunks; a row holds what was written to
it** (2026-12-04; supersedes D-14's full-width rows). Each screen has a
store (`patter-vt/src/store.rs`, `Cells`): chunks of 16 Ki cells (256 KiB;
the first is two screenfuls), in a slab, written front to back. A row
(`Line`) names its chunk, start, length and capacity; past its length its
cells are `Cell::DEFAULT` without being stored.

- Output streams into the row at the head of the newest chunk, which
  grows in place: a character costs a few comparisons (`grow_in_place`,
  inlined in `RowMut::cells_mut_to`). Scrolling copies nothing: the top
  row stays where it is, a new row holding nothing starts at the head.
- A row written further than it holds, away from the head, moves to the
  head once, with room for the full width; a new row moves for nothing.
  An erased row keeps its room (giving it back made `less` move rows on
  every redraw: −13% until then).
- A chunk counts its rows and is free when none is left; the next chunk
  takes it, its buffer kept (one free buffer at most; the others are
  given back). Visible rows still in older chunks than the newest two
  are moved on when a chunk starts (`Screen::unpin`), so a status line
  does not keep the scrollback's oldest chunk alive.
- Cells past where a chunk is written are made empty about a row ahead of
  the writing (64 cells), so printing with a default pen stores only the
  character, as before. A block of 16 KiB at a time filled the
  processor's store buffer with stores to memory not in its caches (an old
  chunk's): 30,000 stall cycles per pass of `ls` on Linux against 600, and
  `ls` 6% slower. A row at a time drains while the next is parsed, as the
  old rows' reset did.
- Rows are views now: `Row<'a>` (cells and line, `Copy`) to read and
  `RowMut<'a>` to change; every change of cells still goes through
  `cells_mut_to`/`cells_mut` (they bump `seq`). Reflow reads a wrapped
  row up to the old width (the primary screen reflows on every resize,
  so every row of it was written at the current width) and builds rows in
  the same store. `Terminal::check_rows` checks the bookkeeping (live
  counts, no shared cells, empty past the written part); both fuzz tests
  call it after every step.

Measured (best of three, alternating; `vtreplay --bench`, 80×24, 10,000
rows of scrollback; Linux pinned to one performance core of the X11
machine, an i7-1360P):

| MB/s | Mac before | Mac after | Linux before | Linux after |
|---|---|---|---|---|
| plain text | 602 | 727 (+21%) | 722 | 899 (+24%) |
| SGR | 232 | 232 (0%) | 289 | 292 (+1%) |
| Unicode | 124 | 123 (−1%, within the noise) | 143 | 147 (+2.5%) |
| `git log --graph` | 347 | 359 (+3%) | 503 | 494 (−1.8%) |
| `less` | 789 | 788 (0%) | 1059 | 1060 (0%) |
| `ls --color` | 458 | 495 (+8%) | 684 | 715 (+5%) |
| nvim | 540 | 570 (+6%) | 714 | 786 (+10%) |
| tmux | 135 | 169 (+26%) | 162 | 231 (+43%) |
| vim | 317 | 334 (+5%) | 457 | 492 (+8%) |

pitter's server on the Mac (`vmmap` footprint, after the output, one
pane): after `seq 1 20000` 18.0 MB before, 4.1 MB after; after `cat` of
780 KB of source 17.9 MB, 9.4 MB; idle 2.1 MB, 1.9 MB. pitter's
`measure` test: 50 panes, one with 20,000 lines, 43.2 MB before, 20.0 MB
after (50 idle panes 22.1, 17.3); its throughput and key delay unchanged
(126 MB/s ASCII, 119 SGR; key to screen 1.0 ms). Steady state still
allocates nothing (`no_alloc`).

Steve took it with the one loss (2026-12-04: "This seems like a keeper").

Tests (`crates/patter-vt/tests/screen.rs`): rows store only what was
written (also through resizes); a wrapped row keeps its erased cells
through a reflow; a row's fill is its cell at the edge; the cells stored
follow the text, not the width; chunks are given back as the scrollback
drops rows; rows kept on screen do not hold old chunks; the alternate
screen reuses its rows; an erased screen keeps its rows' room. Each
fails with the piece it guards broken (checked by breaking it).

### Later (seen, not done)

- `git log --graph` on Linux, −1.8%: 60 short lines with many colour
  changes. The store runs more instructions per line (taking the oldest
  row out and putting it back, freeing its cells) than the old ring did;
  turning the deque in place instead (`rotate_left`) did not help. Not
  noticeable; worth a look only if the per-line path is touched again. (Closed 2026-12-04: "The leftovers", below; this note stays.)
- A pane's memory after a big `cat` is mostly cells (16 bytes each); a
  packed form for old scrollback rows (no colours: 4 bytes a cell) would
  roughly quarter it again, at a cost on reading them (selection, search,
  scrolling back).

## One thread a pane (2026-12-04, at Steve's request)

Steve asked for one or two threads a pane instead of four, with no loss of
speed ("I think one thread per pane is perfectly fine so we probably don't
need the thread pool").

**D-128 Every terminal's reading, writing and exit watching share two
threads of the process; a terminal keeps its parser thread** (2026-12-04;
`PLAN.md` 5.1 had a reader per terminal, and D-92 kept four threads a pane
since P7 did not ask for fewer). A terminal had a reader, a parser, a
writer and a thread waiting for its child's exit; pitter with 50 panes ran
205 threads.

- **Exit watching** (`patter-pty/src/exits.rs`): one thread for every
  child. On macOS a `kqueue` with an `EVFILT_PROC`/`NOTE_EXIT` event per
  child (a child that exited before it was added is found with `waitid`,
  `WNOHANG|WNOWAIT`); on Linux a `pidfd` per child, all in one `poll`, a
  pipe telling the thread of new ones. Elsewhere, or if those cannot
  start (a kernel before 5.3), a thread per child as before. Still only
  watched, never reaped; still the exit pipe closed, so `Reader` works as
  it did. No `SIGCHLD` handler: it would make system calls on every
  thread fail with `EINTR`.
- **I/O** (`patter-session/src/io.rs`, the `Hub`): one thread, `patter-io`,
  polls every terminal (its master non-blocking: `Pty::port`, with
  `patter_pty::poll` and `PollFd` as safe wrappers). For each it reads
  into the terminal's queue (1 MiB at most, as before; a terminal whose
  queue is full is left out of the `poll` until its parser makes room),
  at most 64 KiB a turn so a flood in one pane does not hold the others,
  and writes what `Writer` queued as the terminal takes it, in order. The
  ends are as before: the `Pty` dropped, the parser stopped, the end of
  output, or the child exited and 30 ms passed without output.
  `Writer::send` and the parser's wake it through a pipe, one byte while
  a flag is set.
- **Parsing** stays a thread per terminal (`patter-parser`): a flood in
  one pane parses beside the others and never delays keys to another.
- The API: `patter_session::io::start(&pty, shared, wake)` returns the
  `Writer` (it replaces `spawn_reader` and `Writer::spawn`).

Two things were found by measuring and testing, each with its test:

- After each read the thread asks whether there is more (a `poll` that
  does not wait) instead of reading until the read would block. A macOS
  terminal holds about 1 KiB; reading again at once found it empty every
  time, and every kilobyte cost a wait in `poll`: 130 MB/s through a PTY
  instead of 190 (`examples/flood.rs`). Asking takes about as long as the
  child needs to fill it again, and runs of a dozen reads go by per wait,
  as the old reader's did.
- The wake flag is cleared after the pipe is read, not before. Before, a
  byte written between the two was read with the old one and the flag
  stayed set with the pipe empty: no wake came again, and keys waited for
  the pane's next output (pitter's `the_find_prompt` failed one run in
  four; `input_from_many_threads_is_all_written` fails every time with
  the order swapped). And a child that exited while its queue was full
  made the 30 ms grace a zero timeout: the thread spun until the parser
  made room (`a_full_queue_after_the_exit_is_waited_on`: 38,000 turns in
  300 ms before, none after).

Measured: pitter's `measure` test, the commit before against this, run
alternately:

| | Mac before | Mac after | Linux before | Linux after |
|---|---|---|---|---|
| 50 panes: threads | 205 | 57 | 205 | 57 |
| 50 panes: memory | 16.6 MB | 11.1 MB | 9.3 MB | 6.5 MB |
| 50, one with 20,000 lines | 19.1 MB | 13.8 MB | 11.2 MB | 8.4 MB |
| ASCII, MB/s | 146 | 150 | 172 (mean of five) | 163 |
| SGR, MB/s | 125 | 122 | 158 (mean of five) | 168 |
| key to screen, median | 0.95 ms | 0.97 ms | 1.45 ms | 1.52 ms |

(Throughput on Linux varies from 148 to 194 MB/s from run to run on both
builds; the sums of the means are level. The worst key delay of 200 is
noisy on both: 1.6 to 10.7 ms before, 3 to 11.5 after on the Mac.) The
PTY path alone (`cargo run --release -p patter-session --example flood`,
30 MB of base64 through `cat`): Mac 189 MB/s before, 184 after; Linux 171
before, 189 after. Idle CPU is still 0.

A pane now costs its parser thread, and a third less memory (each
thread's stack and buffers). patter runs its main thread, the timers, its
terminal's parser and the shared two (before: a reader, a writer and an
exit watcher instead of the shared two).

Tests: `patter-pty/tests/exits.rs` (thirty children add no thread; an exit
ends the reader while a job keeps the terminal open: fails with a thread
per child, "5 threads, then 33"), `patter-session/tests/threads.rs` (a
terminal costs one thread), and in `io.rs` output in order, the bounded
read-ahead, input in order and past what the terminal holds, replies
under a paste, replies bounded while the child does not read, the end at
the child's exit, input from many threads, a full queue after the exit.

### Later (seen, not done)

- The worst key delay on the Mac was higher in some runs (up to 11.5 ms
  of 200 keys; before up to 10.7). The median is level; if Steve feels a
  stutter, the place to look is a turn reading 64 KiB from a flooding
  pane before the key's pane is served. (Closed 2026-12-04: "The leftovers", below; this note stays.)
- Writing and reading the same terminal share one thread: a child that
  reads its input slowly costs nothing (the write waits in `poll`), but a
  terminal whose master blocks despite `O_NONBLOCK` would stop every pane.
  None does on macOS or Linux. (Closed 2026-12-04: "The leftovers", below; this note stays.)

## pitter's menu, Help and About (2026-12-04, at Steve's request)

Steve asked for a context menu in pitter "like the menu in patter except
it will have to be built as a TUI": the basic commands with their keys,
the leader shown, a Help with more (scrollable, taking the screen) and an
About.

**D-129 pitter draws a menu, a Help and an About with characters over
its panes, per client** (2026-12-04; the multiplexer plan had "a context
menu drawn in cells" under Later). Nothing new is asked of the outer
terminal: box characters, colors as the frame already degrades them, the
mouse modes pitter already uses.

- **What a client shows** (`Client::overlay`: `Overlay::Menu(Menu, pane)`
  or `Overlay::Pager(Pager)`, in `patter-mux/src/overlay.rs`, pure) is
  drawn last into its frame, over panes, dividers and the status row,
  with the cursor hidden; it is the client's, as the find prompt is, so
  another terminal on the session sees its panes. While it is open it
  takes every key, paste and mouse event, before the find prompt and the
  bindings, and the outer terminal reports every motion (1003) for the
  menu, presses and drags (1002) for a pager, whatever `mouse` says.
- **The menu**: a right press, or Ctrl with the left (see below), opens it at the pointer (below it if it
  fits, else above; moved in from the right edge), on a pane or on the
  status row; leader `m` (`menu`) in the middle. On a pane whose program
  asked for the mouse the press is the program's and Shift takes it back,
  the rule for every press (`Server::reports_press`; `shift_escape`). Its entries
  (`help::menu_items`) are the everyday commands as in patter's menu,
  pitter's added: Copy, Paste Selection (a new command,
  `paste_selection`: pitter's last selection, as the middle button),
  Select All, Find, Copy Mode; Split Right and Down, Zoom, Close Pane;
  New, Next and Previous Window; Clear Scrollback, Reset Terminal, Reload
  Configuration, Detach; Help, About. Each shows its keys as bound now
  (`keys_of`: a later binding of the same keys wins, a key after the
  leader first, then a direct chord, Cmd last); the leader is in the
  bottom edge. What cannot be done is dim and passed over (nothing
  selected; one pane; one window). Keys as in patter's and a list's:
  arrows, `j` `k`, Tab, Home, End, Enter or Space, Escape or `q`. The
  mouse: a click runs an entry; the right button may be held, moved and
  let go on an entry (the release where it was pressed is not a choice:
  `opened_at`); a press outside closes. An entry acts on the pane the
  menu was opened on, if it is still there.
- **The Help** (leader `?`, `help`) takes the whole terminal and scrolls
  as `less` does; **About** (`about`, from the menu) is a box as big as
  its text, any key closing it. Both are a `Pager` of lines that wrap at
  blanks to the box (a table's row goes on under its second column). The
  Help is written from the configuration in effect (`help::help_lines`):
  every command with up to three of its keys, sections for panes,
  windows, scrolling, selection, the session, the find prompt, copy
  mode, the mouse and the commands from a shell; commands without a key
  are left out. About: the version, the server's process, uptime,
  socket, sessions, windows and panes, the configuration file, the
  leader, `TERM` in panes, Unicode's version, and this terminal: its
  size, colors, links, and what it said it is (its XTVERSION answer, now
  kept, cleaned, for every client).
- From a shell, `pitter menu`, `help` and `about` open them on the
  terminal that shows the session (its active client).
- Colors: `menu`, `menu_selected` and `menu_border` in `[colors]`
  (`_foreground` and `_background`); by default the panes' colors, the
  status row's for the selection, the active divider's color for the
  edges, so a theme colors them with nothing more.

Tests: `overlay.rs` (placement at the pointer and centred, keys over
separators and dimmed entries, the mouse, the pager's scrolling, a box
that fits, wrapping), `help.rs` (keys as bound, a rebinding, every Help
line within 76 columns, About's rows), and end to end `pitter/tests/menu.rs`
(the menu drawn as written by hand at the pointer, a click splitting, the
keyboard and the selected entry's colors, Escape, the Help scrolling a
page, About's rows, a program with the mouse keeping the right button,
Shift taking it, the status row). Looked at in patter
(`PATTER_SCREENSHOT`): the menu, the Help, About.

### Later (seen, not done)

- The menu has no submenus (patter's has none either) and no entries for
  windows by name; leader `1` to `9` and the status row choose those.
  Closed: by design, off the list (Steve, 2026-12-04; "Closed by design"
  in "The Later lists cleared").
- A terminal narrower than the box cuts its labels; a terminal shorter
  than the menu scrolls it (▲ ▼). Neither was tried by hand. Tried in a
  test since ("The Later lists cleared").
- The Help lists keys, not what each command takes as an argument (the
  manual and `pitter --commands` do). Done since.

### Steve's report (2026-12-04)

- **Ctrl+click opened nothing** (pitter 0.7.1). On a Mac without a mouse
  the secondary click is Ctrl+click, and a terminal reports it to the
  program as the left button with Ctrl (patter does, `\e[<16;…M`): pitter
  opened the menu for the right button only. A left press with Ctrl (not
  Alt) now opens it too (`opens_menu`), with the same rule for a program
  that has the mouse (it gets the click; Shift takes it back); xterm's
  Ctrl+click is its menu as well, and Ctrl+left meant nothing else in
  pitter (links are opened by the outer terminal). The menu runs an entry
  on the release of the left button as of the right
  (`ctrl_click_opens_the_menu`). Found with it: the menu's box was only
  placed when drawn, so a press, a move and a release read at once found
  no entries; it is placed when it opens (`Menu::fit`).

## Keys written at once, and a wait for what is ready (2026-12-04, at Steve's request)

Steve noticed the key delay was a little longer after D-128 and asked
why; told that the threads removed were not on a key's path (a key still
went from the sender to the I/O thread and back from it to the parser),
he asked for the key to be written directly, "as long as you don't think
there are other side effects", and whether rebuilding the list of panes
on every wake was a bottleneck.

**D-130 The I/O thread waits on a kqueue (epoll on Linux) and looks only
at what is ready; a key is written by the thread that sends it**
(2026-12-04; D-128 had the thread `poll` every terminal and look at each
on every wake).

- **It was a bottleneck**, though not where it seemed: `flood` (30 MB
  through `cat`) beside fifty idle terminals ran at 121 MB/s against
  172 alone on the Mac. Looking only at marked terminals changed nothing
  (the locks were cheap); leaving the idle terminals' descriptors out of
  the `poll` gave the speed back. `poll` hands the kernel all 151
  descriptors on every wake, and a Mac terminal wakes the thread every
  kilobyte or so.
- **`patter_pty::Poller`** (`poller.rs`): descriptors watched for
  reading and writing under a token, registered once, waited on together:
  kqueue on macOS and the BSDs, epoll on Linux and Android, `poll` over
  what is registered elsewhere. kqueue reports a terminal's master
  correctly on macOS (tried on 15 before it was used: data, room, the
  other side closed; tmux turns kqueue off on macOS for older systems'
  terminals). Level-triggered; a descriptor is forgotten before it
  closes (epoll would report its file on under the old token) and once
  it stays readable for good (the child's exit pipe).
- **The I/O thread** keeps its terminals in slots (a token is the slot
  times four and which descriptor), works out what a terminal waits for
  only after its turn or a mark, and gives a turn only to a terminal the
  wait reported, that is marked (`Link::mark`: input queued, room in its
  queue, its parser ended), or whose exit grace is due. A marked
  terminal makes the next wait return at once. If a terminal cannot be
  watched its output ends (a pane that shows nothing would be worse).
- **Keys**: `Writer::send` (and `send_reply`) write at once, from the
  caller's thread, when nothing is queued before them; the master is
  non-blocking (`Pty::port`), so what the terminal does not take is
  queued for the I/O thread as before. The write is under the queue's
  lock, so input from several threads stays in order. Side effects: the
  sender (patter's main thread, pitter's server) makes one `write`
  where it made a pipe `write` before (it poked the I/O thread); a paste
  writes its first kilobytes there. Nothing waits: a child that does not
  read gets the rest from the I/O thread.

Measured, the commit before (0cdc0d7, built in a worktree) against this,
alternately:

| | Mac before | Mac after | Linux before | Linux after |
|---|---|---|---|---|
| `flood` alone, MB/s | 170–179 (30 MB) | 164–173 (240 MB), 169–178 (30 MB) | 174–186 | 192–202 |
| `flood` beside 50 idle terminals | 121 (30 MB runs) | 140–160 | 171–180 | 192–212 |
| pitter key to screen, median | 1.11–1.39 ms | 1.03–1.17 ms | 1.29–1.53 ms | 1.28–1.53 ms |
| pitter key to screen, p90 | 1.85–3.36 ms | 1.47–2.21 ms | 1.55–1.57 ms | 1.33–1.79 ms |
| a key without pitter, p90 | 0.31–0.71 ms | 0.33–0.39 ms | 0.53 ms | 0.27–0.53 ms |
| pitter ASCII, SGR (MB/s) | 124–137, 109–110 | 128–129, 111–118 | | |

(Linux's `flood` ran the 240 MB file, base64 in lines; Linux's key delays come in steps of about 0.26 ms, so a smaller change
does not show there. The worst key of 200 is level: 4 to 8 ms on the
Mac both before and after, one run after had a 26 ms key and the next
four did not.) Beside fifty idle terminals the Mac is still 12% slower
than alone; fifty idle terminals the I/O thread never serves cost the
same (150 against 147 MB/s), so that is macOS's, not pitter's.

Tests: `patter-pty`'s `poller` (reading, writing, tokens, a change of
interest, forgetting, a hang-up seen until forgotten, a timeout under a
millisecond waited for), `io.rs`'s `a_key_is_written_at_once` (fails
before: the key was queued for the I/O thread) and
`idle_terminals_are_left_alone` (fails before: 91 turns for an idle
terminal during another's flood). `flood --idle N` measures the cost of
idle terminals.

### Later (seen, not done)

- pitter's key delay is still about 1 ms against tmux's 0.3: the rest is
  the way through pitter's client and the server's threads per client
  (a reader, a writer and a channel), not measured apart yet. (Closed 2026-12-04: "The leftovers", below; this note stays.)
- If a future macOS refused a terminal in a kqueue, its pane would end
  at once (reported, not silent); a `poll` fallback for one descriptor
  is not there. (Closed 2026-12-04: "The leftovers", below; this note stays.)

## Other Unixes, and Windows kept ready (2026-12-04, at Steve's request)

Asked whether patter works on the BSDs or Solaris, and told nothing built
there, Steve: "I would like it to compile and try to work (fighting
chance anyway) on any reasonably modern Unix variant", "as long it won't
make the code a cluttered cfg mess or make CI take forever to run"; patter
itself, being drawn with the GPU, is "locked in to tested platforms and I
can live with that"; and Windows is "someone else's problem if they want
it but keeping it 'warm' for that port I think is in scope (imagine you
get this project cold and are tasked with adding Windows support:
minimize that workload)".

**D-131 pitter builds on FreeBSD, NetBSD and illumos; patter and every
crate it shares build on Windows; CI checks both, nothing runs there.**

What failed, all in `patter-pty` (most of it from before D-130):

- `IUTF8`, the terminal driver's flag that makes Backspace in a line it
  reads erase a whole character: Linux and macOS have it, the others
  (in the `libc` crate) not. It is a constant that is 0 where there is
  none, and then not set: a password prompt's Backspace there erases one
  byte of a character that is more than one.
- Where errno is: `__error` (macOS, FreeBSD), `__errno` (NetBSD,
  OpenBSD, Android), `__errno_location` (Linux, DragonFly), `___errno`
  (illumos, Solaris). One `use ... as errno_location` a system.
- The peer of a socket: illumos has no `getpeereid`; `getpeerucred`
  there.
- `kevent`'s fields and counts have other types on NetBSD (`u32` for the
  filter and flags, `size_t` for the counts): the changes are built from
  libc's constants without casts, the counts with `as _`.
- An import used only on macOS and Linux (a warning elsewhere).

Five small branches, no new module: the "cfg mess" was kept to one place
for each thing, each named for what it is (`errno_location`, `IUTF8`,
`peer_uid`). What these systems get otherwise was there already: kqueue
on the BSDs (`Poller`, and from FreeBSD; exits by a waiting thread a child
off macOS and Linux), `poll` over what is registered on illumos (event
ports would be its equal, not worth it untested). patter there starts and
says it has no window (`patter-platform`); its X11 and Wayland code is
Linux's only, and stays so.

For Windows, the check grew from five crates to patter and every crate
it shares (`patter-keys`, `patter-session`, `patter-render-soft`,
`patter-render-vt` added), with warnings as errors. `patter-session`
did not build: its I/O thread (D-128, D-130) is Unix's. It moved to
`io/hub.rs`, behind three functions (`port`, `add`, `poke`); `io.rs`
keeps the queues, the parser thread and the `Writer`, the same on every
system, and on other systems a stub `hub` whose `port` returns
`Unsupported`. A port writes that module and nothing else in the crate.
pitter itself is not checked on Windows: its socket, signals and client
are Unix's, and a Windows pitter is its own decision. The guide's new
"Porting" section lists, for someone coming to it cold, what a Windows
port fills in, where, and what to check it against.

CI runs the cross-checks on the Linux runner only (once is enough):
`cargo check`, no code generation; from an empty target directory both
took under two seconds of compilation here. They are not tests: nothing
of this has been run on a BSD or illumos. A report from one is welcome
and is the next step.

Tests: the cross-checks are the test (each of the errors above fails
them before; OpenBSD is not checked, Rust has no prebuilt standard
library for it). Everything else as before, on macOS and Linux.

### Later (seen, not done)

- `IUTF8` on a system whose kernel has it but whose `libc` crate does
  not export it (newer FreeBSD may): a value of our own would do, once
  someone runs it there and can check it.
- illumos's event ports for `Poller` if anyone serves many panes there.
- OpenBSD: no check; `libc` has what the code uses.
- (All three closed 2026-12-04 until someone runs pitter there: "The
  leftovers", below.)

## The Later lists cleared (2026-12-04, at Steve's request)

Shown every "Later" and "Not done" list in one place, Steve: "Lets do
1-19 plus any you recommend outside that window. You can push back on
any item you feel is not worth it for some reason, some of these we are
doing to clear a list". Each item below names the list it came from, what
was done and its test (each fails before).

**D-132 What the outer terminal leaves unfinished is given up after a
silence, and `ESC ]` starts a string only as a reply does** (the fourth
review's list: "strings end only at BEL or ST, so Alt+] and keys within
`escape_time` wait for a pause; a paste whose end never comes swallows
input"). Worse than the list said: `ESC ] a` was held until BEL, ST or a
megabyte, so Alt+] then a key swallowed what was typed for good. Now:

- `ESC ]` is a string only if a digit follows (every OSC reply starts
  with its number), `ESC P` if a digit, `>` or `!` (`1+r`, `0$r`,
  XTVERSION's `>|`, DECRPTUI's `!|`), `ESC _` if `G` (kitty graphics);
  `ESC ^` and `ESC X` never (no terminal replies with PM or SOS). Else
  Alt and the key, at once.
- What is still held (Alt+] then a digit, a sequence or character cut by
  a read whose rest never comes, a paste whose end never comes) is given
  up after a silence: `Decoder::held` and `give_up`; pitter's timer is
  `escape_time`'s, 1 s for a sequence (a reply arrives in one burst; a
  second's gap inside one is a dead link), 5 s for a paste (what follows
  a paste given up is typed, newlines and all, so a slow link's pause
  must not end it). A paste given up is what came of it; a late end
  marker is ignored (a stray one always was).

Tests: `decode.rs`'s `alt_and_a_string_introducer_then_typing`,
`held_input_is_given_up`; pitter's `routing.rs`
`held_input_is_not_held_for_good`.

**D-133 Copy mode has the pane's wheel; a paste ends copy mode** (the
fourth review's list: "a paste and the wheel on the alternate screen go
to the program in copy mode"). The wheel in copy mode scrolls its view
as Ctrl+Y and Ctrl+E do; on the alternate screen there is nothing to
scroll and nothing is sent (it was arrows, or mouse reports to a program
with the mouse, moving the program under the copy cursor). A paste is
for the program: it ends copy mode, the pane goes live, the paste goes
in (keys typed in copy mode stay copy mode's; a paste is not keys).
Test: `copy_mode.rs`'s `the_wheel_and_a_paste_in_copy_mode_on_the_alternate_screen`.

**The find prompt closes when its pane is not shown** (same list): its
window no longer current, or another pane zoomed. It stayed open,
searching what could not be seen and taking the keys. Test: `routing.rs`'s
`the_find_prompt_closes_with_its_window`.

**The leader bound alone is a problem** (same list: "a leader equal to a
direct chord silently hides its sequences"): a key is looked up alone
first, so `"ctrl+a" = ...` with the leader Ctrl+A hid every `leader ...`.
Reported with its line, and not bound. Test: `command.rs`'s
`the_leader_bound_alone_is_a_problem`.

**D-134 The cursor's style passes through only as the program chose it**
(same list: "the cursor's shape is sent again every frame without
synchronized output, and replaces the user's own while attached").
Hiding the cursor while drawing forgot the style sent, so it went again
with every frame; the renderer now keeps the style sent apart from
whether the cursor shows. And a pane whose program never chose a style
sent `CSI 1 q`, a blinking block over the user's bar: the core says
whether the program chose (`CursorView::styled`: DECSCUSR 1 to 6 or mode
12; not at start, after RIS or DECSCUSR 0), and an unstyled cursor is
`CSI 0 q`, the outer terminal's own. pitter's own cursors (copy mode,
the prompt) are styled. Test: `edges.rs`'s
`the_cursor_style_is_sent_once_and_left_alone_unless_chosen`; the
randomized `oracle.rs` and `edges.rs` runs check both kinds.

**Text links are found again only when a row changed** (same list:
"`text_links` runs for every pane on every frame"). `patter_vt::links::TextLinks`
keeps a pane's links with each row's identity and change count (the
rows a wrapped line may reach beyond the view included); pitter keeps
one per pane. A frame drawn for one pane's change no longer reads every
other pane's text. Test: `links.rs`'s
`text_links_are_kept_until_a_row_changes`.

**A connection that never says hello is closed after 3 s** (same list:
"a peer that connects and never says hello keeps its thread"). pitter's
client says hello first thing; one that does not is closed, which ends
its thread. Test: `protocol.rs`'s
`a_connection_that_never_says_hello_is_closed`.

**Closed by design: a child that ignores SIGHUP is not killed harder**
(same list; off every list, Steve agreeing). Closing a pane hangs up its terminal as tmux does,
and a program that ignores the hang-up (`nohup`, a daemon started from
the pane) has asked to outlive it. Killing it would be a surprise, and
tmux does not either.

**About's scrollback is the terminal's** (same list: "About shows the
configured `scrollback_lines` after a reload though the terminal keeps
its old size"; patter's About). `Terminal::scrollback_lines` is the
size the terminal was made with, and About shows it. Test:
`sgr_osc_dcs.rs`'s `a_reload_keeps_the_scrollback_size`.

**D-135 A reload keeps the value in use for a line with a problem** (same
list: "a reload applies defaults for keys whose lines have problems"),
in patter and pitter. Each configuration keeps the lines that applied
(`conf::Applied`); on a reload a line with a problem applies the last
value its key had from the file, and its message ends "(the value in
use stays)". A key that had no line before takes the default, as at
start. pitter's reload of a file that cannot be read changes nothing
(it reset every setting); patter's already did. Tests: `command.rs`'s
and `config.rs`'s `a_reload_keeps_a_value_whose_line_has_a_problem`.

**The menu in a small terminal, tried** (D-129's list: "a terminal
narrower than the box cuts its labels; a terminal shorter than the menu
scrolls it; neither was tried by hand"). Driven at 24 by 10 in a test:
it fits, scrolls with ▲ and ▼, End reaches About and Enter runs it. One
thing found: keys were cut when only the two blanks before them did not
fit ("Ctrl+A…" where "Ctrl+A %" fits after one); one blank is enough
there now. Test: `menu.rs`'s `the_menu_in_a_small_terminal`.

**Closed by design: no submenus or windows by name in the menu**
(D-129's list; off every list, Steve agreeing). The status row and
leader 1 to 9 choose windows; a list of
them would make the everyday menu long and change as windows come and
go.

**The Help says what commands take** (D-129's list: "the Help lists
keys, not what each command takes as an argument"): a last section,
"Commands with an argument", from the commands' own table (so it cannot
fall behind). Test: `help.rs`'s `the_help_lists_the_keys_as_bound`.

**Only absolute directories name files** (the fourth review's list: "a
relative `XDG_CONFIG_HOME` or an empty `HOME` gives a configuration file
relative to the working directory"). The configuration file, pitter's
`include = "~/…"`, and by the same token patter's font directories and
font index (`XDG_DATA_HOME`, `XDG_CACHE_HOME`: the index would have been
written under the working directory) use a variable only if it is an
absolute path (`conf::absolute`, `conf::home`). Tests: `conf.rs`'s
`only_absolute_directories_name_the_file`, `discovery.rs`'s
`only_absolute_directories_are_used`.

**A repeated `[section]` and raw control characters are problems** (same
list). TOML refuses both. A second `[colors]` in one file is reported,
and its keys are still read as its own (else they would fall into the
section above). A raw control character other than a tab in a string is
a problem that says how to write it (`\u001b`). Test: `conf.rs`'s
`a_repeated_section_and_control_characters_are_problems`.

**D-136 The popups follow a reload** (M6's and the third review's lists:
"a configuration reload does not reach the popups"). Turbo Ferret's skin
and fonts are loaded once with the `Ui`; a reload whose fonts or colours
changed now makes the popups again (`Popups::restyle`). A menu or a
question open at that moment stays as it is and the change waits for it
to close (made again under the user, it would vanish); an open search bar
is opened again with its text, its count and its focus. Found on the
way: the search bar opened with text (Find again) put the caret before
it, so typing went in front; it goes after it now. Test:
`a_reload_restyles_the_popups` (the theme before and after, the search
bar's text typed on, the menu left alone until it closes).

**D-137 The search bar counts, gives the keys back, and windows fit**
(M6's "Not done" and D-129's sibling in patter: "the window stays as it
was laid out when the terminal's window is resized"):
- A count left of the search field, as pitter's find prompt says it:
  `3/7`, `no matches`, nothing while the field is empty. Golden
  `ui_search_bar`; test `the_search_count`.
- A click on the terminal gives it the keys (and Escape) while the bar
  stays open with its matches; a click on the bar, or Find, takes them
  back. Turbo Ferret keeps the field focused: `Popups` decides where keys
  go (`search_focus`). Links hover with the bar open (only a menu or a
  question stops them now). Test
  `a_click_on_the_terminal_takes_the_keys_from_the_search_bar`.
- A message window, About and Help are as wide as their longest line as
  the UI's font draws it (`Ui::text_width`, with its fallbacks), not an
  estimate from the number of characters (too narrow for CJK, too wide
  for a narrow font). Test `a_message_window_is_as_wide_as_its_text`
  (fails with the estimate: the same width for sixteen wide characters
  as for sixteen narrow ones); goldens `ui_message`, `ui_about`,
  `ui_help`, `ui_help_small*` a few pixels narrower.
- An open dialog is fitted again when the window is resized: inside a
  smaller window, saying "(scroll for more)" only while it must. Test
  `a_text_window_follows_the_window_size`.

**Search in one pass** (the third review's list: "naive matching is
quadratic for a long needle with a long common prefix on a huge wrapped
line"). `patter-vt`'s search (patter's search bar, pitter's find and copy
mode) compared the whole needle at every place of a logical line: 2,000
`a` and a `b` over a wrapped line of 200,000 `a` took 396 million
comparisons. It is Knuth, Morris and Pratt's matcher now (a table per
needle, made when the text is set), at most two comparisons per character
of the line, the same matches (leftmost, none overlapping). Tests in
`search.rs`: `the_matches_are_the_naive_ones` (every needle up to 5 and
line up to 11 over two letters) and
`a_long_needle_with_a_long_repeated_prefix_is_linear` (fails with the
naive matcher: its count of comparisons).

**D-138 A λ prompt for the icon, on Linux too** (Steve: "replace the >
with lambda λ. This is a subtle tie to my shell project"; D-107's offer of
an X11 window icon taken: "generate the X/wayland icon and knock that
out"; "pregenerate and get rid of the python"). The icon: on a 1024 grid,
a rounded square (`#1d222b`, margin 88, corner radius 185); a λ in
`#e8ecf1`, strokes 64 wide with round ends, its long leg from (322, 376)
to (470, 656), its short one from (384, 496) to (286, 656); a cursor block
in `#6cc68c` from (540, 600) to (690, 664). Edges are anti-aliased (each
pixel takes the share of it the shape covers): the small Linux sizes
were jagged without. Linux's icons are the same drawing zoomed by
472/424 about the centre (margin 40), as Linux icons fill more of their
square. Made once and checked in (the generator, `make-icon.py`, is
gone: Steve's word; the measures above redraw it):
- `packaging/macos/patter.icns`, which `make-app.sh` copies (no more
  Python or `iconutil` in the build).
- `packaging/linux/icons/hicolor/NxN/apps/patter.png`, 16 to 512, which
  `packaging/linux/install.sh` installs with the desktop entry, for the
  user (`$XDG_DATA_HOME`) or into a directory given (`/usr/local/share`).
  The entry names `Icon=patter` (it named the theme's terminal). Wayland
  has no request for a window's icon: the compositor takes the entry's,
  found by the window's app id, `patter`.
- `crates/patter/icon/patter-{16,32,64}.rgba`, the X11 window's
  `_NET_WM_ICON` (`WindowConfig::icon`, passed to the copy's
  `Conf::icon`, whose X11 code was there unused since D-107). Linux only;
  macOS takes the bundle's.
Tests: `mq.rs`'s `the_window_icon_is_passed_on`; the copy's `title.rs`
reads the icon back from the X server with `xprop` (three sizes, every
pixel); `packaging_and_stamp.rs`'s `the_icons_are_patters_at_every_size`
and `the_window_icon_is_the_lambda_prompt`. Checked on the Linux machine:
patter under Xvfb has a 16, 32 and 64 pixel `_NET_WM_ICON` and the class
`patter`. Not tried: a real desktop showing it (try-me).

**CI's actions by commit** (the third review's list: "actions are pinned
by tag, not by commit"). A tag or a branch can be moved to other code by
whoever holds the action's repository; a commit cannot. `actions/checkout`
and `dtolnay/rust-toolchain` are named by commit, the tag or branch they
were taken from in a comment (`# v5`, `# 1.96`). To move one on: `git
ls-remote https://github.com/actions/checkout refs/tags/v5` (for the
toolchain action the branch, `refs/heads/1.96`, named after the MSRV),
and the hash goes in its place. No program changes, no version.

## Turbo Ferret's fixes taken in, fonts mapped (2026-12-04, at Steve's request)

Steve: "lets get the TF related fixes in and I can push and we can update
to the latest version". Turbo Ferret took what patter's `tf-updates.md`
asked of it (its deviations 72 to 77: U-1 to U-5, U-8, U-9, T-6, T-7; T-8
left, patter's own code works), and patter dropped its workarounds.
Turbo Ferret is pinned at `8445c8f` (its three commits of the day: the
UI, the fonts, its review of both); patter was built against it from the
local checkout before it was pushed.

**D-139 Font files are mapped, not read** (tf-updates.md T-7). A font was
read into memory whole: Apple Color Emoji is 188 MB, of which a terminal
reads one strike's PNGs for the glyphs shown, and the UI took a copy of
each font it drew with. Now:
- `patter_pty::MappedFile` maps a file private and read-only (`mmap`),
  reading it instead where the system will not (an empty file, other
  systems; Windows reads). It is `Send` and `Sync` and unmaps on drop.
  Its one risk, written down there: another process making a mapped
  file shorter makes a read past the new end raise SIGBUS. Font files are
  replaced by a rename, which leaves the mapped one whole (a test), and
  CoreText and FreeType map fonts the same way.
- `FontData::load_index` maps (`FontData::map`, then `parse_shared` over
  Turbo Ferret's `SharedBytes`); `patter-font`'s `std` feature takes
  `patter-pty` for it (the `no_std` build has neither).
- The font scan maps each file once and parses every face of a
  collection from the one mapping (it read the file again per face).
- The popups give Turbo Ferret the terminal's parsed fonts
  (`TtfBackend::add_font` on an `Rc<TtfBackend>` the `Popups` keep, which
  Turbo Ferret's manager takes as a backend too): the UI loads no font file and holds no copy, and draws with
  the very face the terminal uses, a later one of a `.ttc` too (T-6).
- Measured on the M2 (release, macOS 15, peak resident memory of a
  window that shows a line and ends; the old build is the last commit):

  | Shown | Before | After |
  |---|---|---|
  | Latin (`ls`) | 90 MB | 79 MB |
  | An emoji | 288 MB | 93 MB |
  | CJK | 118 MB | 79 MB |
  | `--list-fonts`, no index (1,530 faces) | 429 MB, 0.56 s | 4 MB, 0.06 s |

- Turbo Ferret's names in English first (T-6) changed the index's
  families (Al Tarikh, Damascus, Geeza Pro and twenty-odd more were in
  Arabic or Hindi): the index file's format is 5, so an index of 4 is
  scanned again.
Tests: `patter-pty`'s `map.rs` (the bytes, threads, a rename under the
mapping, an empty and a missing file); `popups.rs`'s
`the_ui_shares_the_terminals_font_bytes` (the main font and a fallback
held by the UI are the terminal's buffers); `fonts.rs`'s
`an_index_of_an_older_format_is_scanned_again` (fails with format 4).

**D-140 The popups on Turbo Ferret's own ways** (tf-updates.md U-1 to
U-5, U-8, U-9). What `popups.rs` did around Turbo Ferret, gone:
- `MenuSource` and `MenuRow`: the menu's entries are `StringItem`s with
  `shortcut` and `disabled` (Turbo Ferret's 75). The gap between a label
  and its key is two lines high (it was two of the UI's font sizes): the
  menu is four pixels wider at 13 points.
- `menu_origin`: Turbo Ferret keeps a menu in the window as patter did
  (72).
- The keys forwarded to the menu: it has the focus (76), and Home, End
  and a sub menu's keys come with it. A search bar that had the keys gets
  them back when the menu closes: Turbo Ferret's menu gives back the focus
  it took (its review, below: patter had a `refocus_search` until then;
  test `the_search_bar_has_the_keys_again_after_a_menu`, which failed
  with the first version of 76).
- The language strings rewritten before each question, and About's
  "cancel" as Copy: `show_message_with` takes the buttons (73); patter's
  are `p.first` and `p.second`, Escape answers as the close button.
- `widen_message`: Turbo Ferret's `fit_message` (73), with one
  character's width to spare (patter left two). Only "(scroll for more)"
  stays patter's.
- The arrows, Page Up and Down, Home and End in About and Help: Turbo
  Ferret's message window scrolls by them (74). Space stays patter's (a
  pager's key; on the focused button it would press it).
- The global listener for answers stays: a widget listener hears only its
  own widget's events, now Turbo Ferret's documented rule (U-5).
- patter's skin has scroll bars now (U-8's other half): a thumb, no
  track (a multi line field always has a bar; one that does not scroll
  shows nothing).
Goldens rewritten and looked at: the menu (four pixels wider), the
message windows (a few narrower), About and Help (the same text; Help in
a small window with its thumb).

**Turbo Ferret's review of 72 to 77** (at Steve's request: "give the
latest TF changes an extra sanity review before I push"). An independent
reviewer in its own worktree found nine faults, each with a failing test,
all fixed in Turbo Ferret (its "Review (2026-12-04, of 72 to 77)"): a
menu lost the focus it took (patter's search bar with it) and a sub
menu's Escape closed its parent; Enter in a sub menu answered under the
wrong id; keys and clicks the menu did not use reached the terminal
behind it; a refit scrolled a message back up; a message was measured in
the default font, not its own; language-tag ids counted as English; a
cached copy outlived `add_font`. Found here with Help: a message's scroll
bar ate the end of its widest line. Left on purpose: the TrueType crate
needs atomic pointers now (no thumbv6m), popups are kept in the root
vertically only, an overlong word overflows sideways.

## Turbo Ferret's leftovers N1 to N4 (2026-12-04, at Steve's word)

The four left from "Turbo Ferret's fixes taken in" above:
- **N1, T-8 (emoji sequences in Turbo Ferret):** closed. They stay in
  `patter-font` (`seq.rs`), whose table readers the ligature shaper now
  shares (D-149).
- **N2, the TrueType crate needs atomic pointers (no thumbv6m):** closed.
  Steve: a device that small would pre-process its fonts into bitmap
  fonts and atlases (`turbo-ferret-fontgen`, what Turbo Badger was built
  for), not read TrueType on the device.
- **N3, popups past the root's sides and words wider than a message:**
  fixed in Turbo Ferret as bugs (Steve: "two legit bugs whether we hit
  them now or not"), its deviations 78 and 79: a popup is clamped into
  the root both ways, Left and Right choose sides as Top and Bottom do;
  a word with no break point is broken where the line ends (a font
  error naming a long file). An independent review in two further
  passes found the layout quadratic for a long word, then for many, and
  an indentation as wide as the line putting a rule of dashes one a
  line outside the field; each fixed with its failing test (Turbo
  Ferret's "Review (2026-12-04, of 78 and 79)"). patter's tests pass on
  it unchanged; patter takes it by moving its pin once Steve pushes.
  Taken in: Steve pushed, Turbo Ferret pinned at `4ea94b0` (patter
  0.8.1), every patter test passing on it, the popups' goldens unchanged.
- **N4, M-5, M-6 and M-8:** closed; they concern only Turbo Ferret's
  demo, which stays on upstream miniquad.

## The leftovers: the do-next list, the closures, and nvim's cursor (2026-12-04, at Steve's request)

Shown what was left after the Later lists were cleared, with a triage,
Steve: "knock out the 'do next' list", close drag and drop and images,
answer the font question with the configuration, close or document the
rest he named, and "add a config for scroll wheel speed". While it was
done he reported nvim's cursor missing in insert mode.

**D-141 What a program's output can make the core hold is bounded**
(review after M8, "memory bounds"). Two places grew with output:

- OSC 8 links: every link its own `Arc` with up to 4 KiB of address, and
  nothing capped the total (a program giving every cell a new link held
  4 KiB a cell, the scrollback's worth). The links alive in a terminal
  now take at most 32 MiB (`LINK_BUDGET`, counting each one's text and
  64 bytes besides); past it the text prints without its link (counted
  as ignored). A link is not told when its last cell goes, so the
  terminal keeps weak references and counts the dead out when the budget
  looks spent, no more often than input pays for: a count that leaves the
  budget all but full waits for a quarter of it in refused links before
  the next. A day of `ls --hyperlink` in a full scrollback is some 20 MB.
  A new field on `Hyperlink` would have told it exactly, but pitter and
  the tests build `Hyperlink`s themselves.
- Reflow of one logical line copied all its cells first (24 bytes each)
  and built the new rows beside the old: a line as long as the
  scrollback (a file without newlines; 6 million cells in the test) took
  +452 MB to resize. Now `wrap_line` reads one old row at a time and
  gives each back to the store once placed, so the new rows take its
  chunks: +5 MB. Resizing a full scrollback at 300×80 (M2, release): a
  long line 400 to 236 ms, short lines level, lines of 700 cells 157 to
  170 ms (+8%: the bookkeeping per cell; taken for the bound).

Tests: `tools/vtreplay/tests/memory_bounds.rs` (an allocator that counts
live and peak bytes): `links_take_at_most_their_budget` (47 MB before,
32 now; links again once their rows are gone),
`a_reflow_reads_a_long_line_as_it_goes` (+452 MB before, under 24
asserted). `REFLOW_RUNS=20000` and two minutes of `fuzz_more` pass.

**D-142 PRIMARY: a late answer is not the next read's, and big
selections are offered in pieces** (the copy's review, X11's Later
list). Every read asked for the selection in one property of patter's
window: an owner that answered after the read was given up (300 ms)
answered into the property the next read was waiting on, and a middle
click pasted the older text. Reads now take turns with eight properties
(`PATTER_SELECTION_0` to `_7`) and take only an answer in their own; a
late refusal still fails the next read (it names no property), which
pastes nothing, never the wrong text. And patter gave PRIMARY up for a
selection over 192 KiB (one request on a server without BIG-REQUESTS);
it now sends anything up to 64 MiB, in 64 KiB pieces past 192 KiB
(ICCCM 2.7.2, INCR: it watches the reader's property and sends the next
piece each time the reader deletes it; a reader silent for 5 s is
dropped).

Tests (`x11_primary.rs`, under Xvfb on the Linux machine):
`a_late_answer_is_not_the_next_reads` (a test owner that answers its
first request late: "stale" was pasted), and
`primary_between_two_clients` now sends a 1.3 MB selection twice (it was
refused). The tests failed now and then with no display: Xvfb resets
when its last client leaves, and a test that connected during the reset
skipped; they now keep one connection open (and call `XInitThreads`, as
patter does through miniquad). Fifteen runs clean.

**D-143 REP of a non-ASCII character writes its rows at once** (review
after M8). `CSI 9999 b` after `é` printed each repeat through `print`:
a second per 64 KiB of such sequences at 300×80, the terminal locked.
The first is printed (pen, link, charset), the rest of the row are
copies of its cell (its cluster and extra stay in their row). é 1.1 s to
77 ms, 中 1.26 s to 127 ms, as fast as ASCII. Tests:
`rep_floods_stay_fast_in_insert_mode_and_without_autowrap` now also
times é and 中; `rep_equals_printing_in_every_mode` passes 30,000 cases.

**D-144 A deferred OSC 52 reply ends as its query did** (review after
M8). The reply made at once used the query's terminator, but patter's
(and every host's that answers from another thread) went through
`osc52_reply`, which always wrote ST. `Host::clipboard_load` is now told
the terminator, and `osc52_reply` takes it. Test: `osc52_reply_format`.

**D-145 The keypad's middle key without Num Lock** (D-109's "not
done"). `KP_Begin` had no key code and sent nothing; it is `KeyCode::
Begin` / `Key::Begin` now and sends `CSI E` (`SS3 E` with application
cursor keys, `CSI 1;m E` with modifiers), as xterm does and as kitty
0.51.1's own encoder does under every flag (checked with it, and
`tests/data/kitty-keys.txt` made again with KP_BEGIN: only its lines
were added). pitter decodes it. Tests:
`the_keypad_middle_key_without_num_lock`, `kitty_keys.rs` (kitty's
table), `input_decode.rs` (round trips), and the copy's
`a_keypad_key_is_what_it_does_now`.

**D-146 `wheel_lines`** (Steve: "add a config for scroll wheel speed").
patter: lines per notch, 0.1 to 100, default 3 (it was a constant);
fractions of a notch from a trackpad add up; the arrows sent to a
full-screen program and the scrolling of About and Help follow it; a
program that takes the mouse still gets one wheel event per notch.
pitter: the same setting, 1 to 100 (the outer terminal reports whole
notches). Both reload. Tests: `the_wheel_scrolls_as_set` (patter's
step), `wheel_lines_read`, and pitter's `the_wheel_scrolls_as_set` (five
lines a notch, end to end).

**D-147 A cursor beside the text stands out from the cell's background**
(Steve's report: nvim's cursor gone in insert mode, back as a block in
normal mode). Not a lost style: nvim sends `CSI 6 q` and patter draws a
bar. The bar was in the color of the character under it, and Steve's
solarized (`g:solarized_visibility="low"`, `set list`) draws spaces and
line ends a shade from the background: on them the bar was #073642 on
#002b36. A block fills the cell and draws the character in the
background color, so it always showed. A bar, an underline and the
hollow (unfocused) block now take the character's color only if its
contrast with the cell's background is 3 or more (WCAG's ratio, gamma
taken as 2: `no_std`), else the first of the default foreground, the
default background, white and black that has it. A cursor color that
was set (configuration, OSC 12) still wins. The bar stays 2 pixels: next
to a letter's stem in the same color it is still hard to see (offered
to Steve: a thicker bar; done since: D-155). Tests:
`a_cursor_beside_the_text_stands_out_from_the_background` (fails before:
the dim color), golden `cursor_bar_on_dim` (looked at; Metal matches).

**D-148 Images are not supported** (Steve: "I have never once used my
terminal for images or wanted to"; `PLAN.md` deferred them). No program
needs them: sixel and the kitty graphics protocol are optional
everywhere (image previews in file managers, logos in system summaries),
and programs find out by asking. Their sequences stay consumed and
ignored (DCS, APC), so asking gets no answer and a program falls back.
The cell model's room for them stays unused.

**Closed, by design or with Steve:**

- Font for ⎿ (offered: STIX Two Math over Apple Symbols): a matter of
  configuration. `fallback_fonts = ["STIX Two Math"]` does it (checked
  with a screenshot: full height); the sample configuration and the
  manual say so.
- Dropping a file on the window to paste its path (offered; drag and
  drop went in the copy's review, D-116): closed.
- The kitty protocol's details outside its spec, and the cases where
  terminals disagree (the fourth review's list): documented in
  `escape-sequences.md`, "Where terminals disagree"; reopened if a
  program breaks on one.
- Linux `git log --graph` −1.8% since rows in chunks, and the worst key
  delay on the Mac and pitter's 1 ms against tmux's 0.3: closed; their
  notes stay where they are in case they are looked at again.
- A terminal that blocks despite `O_NONBLOCK`, and a macOS that refused
  terminals in a kqueue: neither happens; closed (their notes stay).
- Other Unixes (`IUTF8` on newer FreeBSD, illumos event ports, OpenBSD):
  closed until someone runs pitter there. Windows stays kept ready.

**Kept:** the copy's OpenGL layer panicking on misuse patter never does
(for completeness), Wayland's notes (touch and the wheel against a real
compositor, the wheel over a decoration, seat version 9), input methods
on Linux, the launcher's allow-list, drawing atlas pages apart, a packed
form for old rows, and ligatures (Steve: "we probably want" them, where
a font has them): to be talked over next.

## Ligatures, and fonts to try (2026-12-04, at Steve's request)

Steve: "lets do it but default it to off (since it is not my
preference...). I should be able to reload a config to test it. Pull down
some open licensed fonts and include them for testing, in fact a small
collection of open licensed fonts popular with terms would be good as
long as they are not too large." And: font support that belongs in Turbo
Ferret goes there (none did; below).

**D-149 Ligatures for code, off unless set** (departs from `PLAN.md`
section 2 and 8.6, which left a seam and no shaper). `font_ligatures =
true` makes a font's `calt`, `liga` and `clig` substitutions draw: `->`,
`!=`, `===`, `<!--` as the font's shapes. It follows a reload (the frame
options are taken from the configuration again; the row caches' key
holds the setting, so every row is drawn again).

- **Why it fits the grid:** coding fonts (Fira Code, JetBrains Mono,
  Cascadia Code, Victor Mono, Monaspace) draw a ligature as pieces, one
  glyph per character, the last drawing back over the cells before it.
  Nothing about cells, the cursor, selection or copying changes; only the
  glyph some cells draw. A type 4 ligature (one glyph for several
  characters) is drawn in its first cell, the others blank; a glyph split
  back into as many as its cells (Monaspace) maps one per cell; anything
  else (Fira Code makes one long dash three glyphs) leaves the word
  plain.
- **What shapes:** `patter-font/src/shape.rs`, our own, beside the emoji
  sequences' `GSUB` reader (`seq.rs`), not HarfBuzz (no dependency) and
  not Turbo Ferret (its UI text is proportional and has no use for it;
  T-8, emoji ligatures in Turbo Ferret, was declined for the same
  reason). Lookup types 1, 2, 4, 5, 6, 7, every format; the lookup flags
  through `GDEF`'s classes and mark filtering sets; `DFLT`, else `latn`.
  Bounded as `seq.rs` is (every read checked) and more: nested lookups
  eight deep, 64 glyphs a rule, a budget of 400,000 steps a word.
- **What takes part:** runs of one style of characters the style's own
  face draws (no blanks, box drawing, emoji, fallback faces, wide or
  hidden cells), shaped a word at a time with a neighbouring space as
  context, and cached by word (`CACHE_CAP`). The word under the cursor is
  drawn plain (kitty's "cursor" choice), so what is being typed stays
  readable; a cursor on a blank (the end of a line being typed) changes
  nothing, so only a cursor moving along a word rebuilds its row.
- **Colours:** a piece takes its own cell's colour, so a `!=` coloured
  red then green is a green `≠` (the font draws it from the second cell).
  Other terminals do the same.

Measurements (300×80, release, M2): a full-screen frame in Fira Code 308
µs without ligatures, 793 µs with them (the words cached; about 120 ns a
word, most of it the lookup); a one-row change 18.5 to 22.7 µs, a scroll
4.6 to 6.2 µs; a word never seen before 6.8 µs to shape. Every target
(`PLAN.md` M3) holds.

Tests:
- `patter-font/tests/ligatures.rs` against HarfBuzz 15.0.0: 118 words,
  each alone and between spaces, in Fira Code Regular and Bold, JetBrains
  Mono, Cascadia Code, Victor Mono, Monaspace Neon and Hack (1,652 cases),
  cell by cell; `tests/data/make-ligatures.py` writes the data with
  `uharfbuzz` (only `calt`, `liga`, `clig`). All agree; without `calt`
  930 of the 1,652 lines differ (the test was checked that way).
- `damaged_ligature_tables_never_panic`: bytes of `GSUB` or `GDEF`
  damaged where they are, in four fonts; 2,000 runs in release, 98% still
  shaping. `exercise` (every damaged font) and the cargo-fuzz target
  shape words too; the fuzzer ran five minutes seeded with the ligature
  fonts: 377,916 runs, no crash.
- `ligatures_are_drawn_when_asked_except_under_the_cursor` (the builder:
  off is unchanged, the cursor's word, one row rebuilt, a hidden cursor
  hides nothing, turned off rebuilds all); `ligatures_follow_the_file_and_
  its_reload`; golden `ligatures` (Fira Code: arrows, comparisons, bold,
  colours, the cursor's word; looked at; Metal matches exactly; OpenGL on
  Linux).
- `bench_frame -- --ligatures`.

**D-150 Fonts to try, in the source tree** (`fonts/`): the Regular and
Bold faces of nine open-licensed fonts popular in terminals, as
released, each with its licence: Fira Code, JetBrains Mono, Cascadia
Code, Victor Mono, Monaspace Neon (with ligatures), Hack, Source Code Pro,
IBM Plex Mono, Inconsolata. 5.0 MB; `fonts/README.md` has versions,
sources and licences. Named by path in `patter.conf` (`font`,
`bold_font`), nothing to install. Not in the app bundle. The ligature
tests and the golden scene use them; `tests/fonts` keeps the small
subsets the other tests use. Italic faces are left out (patter slants
the regular).

### Later (seen, not done)

- `font_features` (stylistic sets, character variants such as Fira
  Code's `ss01` or `cv01`): the shaper would take more feature tags;
  nobody asked.
- Shaping for scripts that need it (Devanagari, Arabic): still not done;
  it needs positioning (`GPOS`) and reordering, not only substitutions.
- `morx` ligatures (Apple's own fonts): none of the macOS monospaced
  fonts has code ligatures.
- A full-screen frame with ligatures costs some 120 ns a word for the
  cache lookup (a sorted map): fine for the targets, a hash would halve
  it.

## Review (2026-12-01, after M8)

Four independent reviewers (core resize and reflow; fonts; renderers and
frame builder; the application's fonts and popups), each confirming
findings with a failing test. Fixed, each with its test:

- **Reflow and padding** (`patter-vt`): a wide character wrapping with the
  cursor on another wide character's spacer marked that spacer as padding,
  and reflow then deleted the first character; the padding mark was kept on
  cells that DCH moved inside a row (and on cells reflow copied), so a
  later reflow dropped a real empty cell; while the alternate screen was
  active, a stale primary saved cursor (mode 47 does not save on entry)
  held the placement up and dropped the newest primary lines (only the
  active cursor holds the grid now); in a one-column grid a cursor on a
  wide character's spacer kept its old position; search did not skip the
  padding cell (copy did).
- **OpenGL glyph order**: GL drew glyphs page by page, the soft renderer
  and Metal in frame order, so overlapping glyphs on different atlas pages
  blended differently. GL now draws runs in frame order (a buffer per
  draw: miniquad has no base instance). New golden scene
  `glyph_order_pages` (64-pixel pages, overlapping oblique glyphs): the old
  GL code fails it by 3 pixels, the new matches.
- **Popups**: a question asked while another was open replaced it
  unanswered (a program reading the clipboard then waited for its reply for
  ever); questions now wait in a queue, the same question asked again
  replacing its earlier text. An emoji font of bitmaps only (Noto Color
  Emoji, the Linux default) was never added to the UI (`FontData::can_draw`
  counts color glyphs now).
- **Configuration**: `fallback_fonts = ["Noto Color Emoji"]` was refused
  ("has no regular face": family lookup skips faces without outlines);
  `resolve_fallback` takes the family's color face.
- **Allocations with clusters** (found while comparing with Alacritty):
  every multi-code-point cluster allocated twice per rebuilt row, once in
  the core (each new cluster a fresh `String`) and once in the glyph cache
  (an owned key per lookup). Recycled rows now keep their cluster strings,
  and clusters have their own glyph cache keyed by text (lookups borrow).
  `no_alloc_frame.rs` covers clusters: 12,000 allocations before, 0 now.

- **Fonts** (`patter-font`): a damaged `GSUB` with a one-component
  ligature covering its own output looped for ever (the matcher did not
  move past a substitution; it does now, as OpenType and HarfBuzz do); a
  damaged font's huge glyph bounds made a raster of about a gigabyte,
  kept for the life of the fonts (a bitmap no atlas page can hold is not
  rasterized now); an emoji that did not fit a full color atlas (growth
  limit while a frame is rebuilt) became a cached missing-glyph box (it is
  left out now, like any glyph that does not fit); a character no font had
  loaded the emoji font (188 MB) through the "color fonts last" step for
  text (that step now looks only at loaded color fonts). The reviewer also
  shaped 3,430 sequences with Core Text against Apple Color Emoji: `morx`
  agreed on every one.

Reported and left (by design or unconfirmed): trailing blanks of mixed
colors repainted with the last cell's fill on a reflow (D-69's rule); the
UI's Turbo Ferret copies each added fallback again for every window scale
(T-6, T-7); a font listed both in `fallback_fonts` and as a built-in
default is read twice in the worst case; per-frame allocations in the GPU
backends' bookkeeping; 32-bit overflow in some `seq.rs` offset arithmetic
(64-bit targets only today); a crafted `GSUB` can still cost seconds per
cluster within its bounds; a text font with a small color table is used
only for emoji.

## Full code review (2026-11-30, after M5)

Four reviewers read the whole workspace, one area each (the core; platform
and PTY; fonts and rendering; the application), without seeing each other's
conclusions. Nothing unsound was found in the `unsafe` code (FFI signatures
and struct layouts checked against the headers, fork-to-exec code, the
`Send`/`Sync` claims). Every fix below has a test that fails without it,
except where noted.

Core (`patter-vt`):

1. A click inside a wide character selected it (snapping widened an empty
   selection); now empty.
2. Copy starting at the right edge of a soft-wrapped row began with a
   newline.
3. A wide character that wrapped because it did not fit in the last column
   left that cell empty; copy turned it into a space and word selection
   stopped there. Now skipped (`skipped_last_cell`).
4. Lines inserted into or deleted from the middle of a selection did not end
   it; `still_valid` now requires the same rows.
5. Widening the screen while a wrap was pending left the cursor in the old
   last column: the next character overwrote the last one (`resized_col`).
   Narrowing is unchanged.
6. OSC and title strings ended the grapheme cluster only when terminated by
   ST; with BEL a combining mark after them attached to the character before.
7. A wide character dropped (no room, autowrap off) left the previous cell
   as "last written" (a following combining mark attached to it) and was
   what REP repeated.
8. RIS reset the title, palette, cursor and mouse modes without telling the
   host: the window kept the old title.
9. `DECSCUSR 0` now also turns blinking off (D-49 amended).
10. DEL inside a DCS payload was kept or dropped depending on how the input
    was split into reads; a dead parser field was removed.

Platform and PTY:

11. Logging out or restarting macOS with patter open was cancelled (the
    terminate request was always answered "cancel"); now "now" once the
    application quit.
12. After a dead key, a key AppKit gives back as a command (Return, an
    arrow, Ctrl+C) was lost; it now goes to the application (no test: needs
    AppKit's text system).
13. A selection too big to offer as X11 PRIMARY (over 192 KiB; the limit was
    above what one request carries) left patter offering the previous one;
    patter now gives PRIMARY up. Xlib's default error handler, which exits,
    is replaced by one that ignores errors (a requestor's window vanishing
    no longer kills patter). The wake pipe is close-on-exec and closed on
    drop; STRING is answered in Latin-1.
14. miniquad backend: modifiers stuck after switching windows (they come
    from key events, and the release went elsewhere): reset on focus
    changes. The flag that drops a used key's text is used up by that text.
    The wake could race the loop's end (`ALIVE` is now a lock).
15. macOS: releasing one of two held Shift keys was reported as a press
    (device-dependent bits now); the pasteboard no longer falls back to
    patter's older text when it holds something else; delegates are
    cleared before they are released; `open_url` refuses arguments that
    look like options and reaps the opener.
16. The child's signal reset uses `sigaction` (async-signal-safe) instead
    of `signal`.
17. Wheel deltas are in notches, converted by each backend: the app used
    the configured backend, not the one in use (Wayland fallback, or
    `PATTER_BACKEND`), so a notch could scroll ten lines too many or few.

Rendering and fonts:

18. Input method text let the row's text and underlines show through (the
    `preedit_at_edge` golden image had been blessed with it). Overlays that
    replace content now blank the covered cells (`clear_cells`); the block
    cursor uses it too, which removes a fringe of the text color around the
    character under a cursor with a color of its own.
19. When one screen needed more glyphs than the atlas holds, the retry
    emptied the atlas again: that frame used stale slots and every later
    frame rebuilt everything. The atlas now grows (to `MAX_GROWN_PAGES`, 16)
    and the retry never empties it.
20. Metal: refilling an emptied atlas page now waits for frames in flight
    (no test: a GPU timing hazard); bounds checks cannot overflow; glyphs
    are drawn in the frame's order, as the soft renderer does, with one draw
    per run of a page. GL: the offscreen target is no longer deleted
    through `delete_render_pass` (which deletes its texture, M-7).
21. The font index did not notice a font directory created after the first
    scan (missing roots are now recorded); concurrent writers no longer
    share one temporary file.

Application:

22. Dragging a selection outside the window scrolled at the frame rate
    (120 lines a second, not 20) and redrew every frame even when nothing
    could scroll; one step per 50 ms now, redrawn only when something moved.
23. Focus reports jumped the view to the live screen; OSC 52 reads in the
    same output as a store answered with the old clipboard; side mouse
    buttons sent nonsense reports; two held buttons lost a release.
24. Synchronized updates back to back with no frame between could hold the
    screen for ever; at most `SYNC_LIMIT` (500 ms) together now.
25. A panic in the reader thread froze the window silently; it now ends the
    session with a message.
26. `--hold` added a poll timer per draw; "new window" left zombies;
    non-UTF-8 arguments panicked (paths are now kept as they are); an empty
    title restored "patter" instead of `-t`'s; the PTY's pixel size went
    stale after a font change with the same grid; motion in pixel mode
    (1016) was reported per cell; an unfocused cursor kept blinking (and
    waking); a config file that is not UTF-8 stopped patter; `color+5` and
    `\u+041` were accepted.

Looked at and left (with reasons):

- GL draws glyphs per atlas page (miniquad has no base-instance draw), so
  overlapping glyphs on different pages can blend in another order than the
  soft renderer. Only with two or more pages; Metal is fixed.
- If `$DISPLAY` is set but X11 fails and miniquad falls back to Wayland,
  the backend still assumes X11's key/text order. Rare; noted.
- Reading an INCR (very large) PRIMARY selection from another program is
  not done; patter gets nothing rather than part of it. (Done since
  D-126.)
- The child closes inherited descriptors up to 65536 when no faster way
  exists (musl, macOS); a raised limit beyond that is not covered.
- A HiDPI Linux start resizes the PTY twice; harmless.
- Numbers in the config file are parsed more leniently than TOML (`.5`,
  `08`); a key set twice keeps the first value and is reported.

## Review of M4 (2026-11-30)

Found while testing:

1. The soft renderer's `no_std` `powf` (used for `font_gamma`) was wrong for
   small coverage values: its `ln` series converges very slowly near 0 and
   its `exp` series cancels for large negative arguments. A new golden scene
   at gamma 1.8 (`font_gamma`) disagreed with the GPU by up to 2. Both
   series now use range reduction; `gamma_curve` compares every coverage
   value at six gammas with `std`'s `powf`, and fails without the fix.

2. Font discovery indexed fonts twice when roots overlapped (macOS lists
   `/System/Library/Fonts` and its `Supplemental` subdirectory: 289 of 661
   entries were duplicates) or a link pointed back into a scanned directory.
   Each directory is now scanned once (by canonical path; real directories
   before links), and the index format version is bumped so old indexes are
   rebuilt: `overlapping_roots_and_links_index_each_font_once`.

An independent review (a separate agent, reading the code with
reproductions) found the rest; all fixed, each with a test that fails
without the fix (checked by undoing it) unless noted:

3. Linux typed every keypad key twice (X11 sends the text '5' before the
   key event, so nothing could drop it): `keys_come_before_their_text_on_
   every_backend` (platform), `keypad_is_sent_once`.
4. `--hold` called the blocking `wait` on the main thread at the end of
   output, which on Linux can come long before the child exits (a child
   that closes the terminal and keeps running): the window froze. The exit
   status is polled: `exit_title_does_not_wait_for_the_child`.
5. The synchronized-output timeout was measured from the first update a
   frame saw, so an application wrapping every update in mode 2026, with
   updates split across reads, got one 150 ms hold and then torn frames.
   The core counts updates (`Terminal::sync_updates`) and each gets its own
   timeout: `each_synchronized_update_gets_its_own_timeout`,
   `synchronized_updates_are_counted`.
6. Replies to queries piled up without limit for a child that did not read:
   `replies_are_bounded_while_the_child_does_not_read` (D-44).
7. On a Retina display the window was sized from scale-1 cell metrics, so
   `-g 80x24` gave 86×24 at 11 pt or 72×25 at 9 pt. The window is sized at
   the main screen's scale (`patter_platform::initial_scale`) and resized
   once if the grid still differs: `the_window_holds_the_requested_grid`;
   `-g 100x30` at 9 and 14 pt and `80x24` at 11 and 16 pt checked with
   `stty size` in the window.
8. The GPU computed the gamma curve; near rounding ties it could differ from
   the table by one level. Now it uses the table (D-40); the check runs the
   tie-prone gammas. Found while making this change: miniquad's
   `delete_texture` leaves a stale binding-cache entry, and with GL's name
   reuse the next texture is never bound (tf-updates.md M-7); the check
   failed with "texture unloadable" until patter stopped deleting textures.
   The app was exposed too (a font size change recreated atlas page 0).
9. Decoration patterns used `floor(a / b)` and `mod`, which a GPU's
   reciprocal division can get wrong by one: `shader_patterns_match_the_
   soft_renderer_even_with_sloppy_division` restates the shader in Rust
   with the worst division and compares with `rect_covers`.
10. OSC 52 ran `pbcopy` on the main thread, once per store: copying now
    runs on a thread that only copies the newest text, and only the last
    store per frame is passed on: `copies_are_off_the_main_thread_and_
    coalesced`.
11. A configuration value of 200,000 `[` overflowed the stack: lists of
    lists are refused: `nested_lists_are_an_error_not_a_crash`.
12. Font size steps clamped to 4–200 pt while `-s` and the file accept 1–500
    (so "bigger" at 300 pt made it smaller), and "reset" ignored `-s`:
    `font_size_steps`.
13. Bindings written with a shifted character (`ctrl++`, `cmd+plus`) could
    never match: `bindings_with_shifted_characters_match`.
14. Smaller, without tests of their own: a resize during a synchronized
    update or while minimized redrew the last frame at the old size (a
    new size is always built now); a blink change during a hold was lost
    until the next one (options change only when a frame is built); a wake
    after the event loop ended could panic in the waking thread (wakes are
    ignored once the window is closing); `--install-terminfo` wrote its
    temporary source to a guessable name in the shared temporary directory
    (it goes in `~/.terminfo` now).

Found by Steve on first use (macOS 15.8):

15. The window opened behind the terminal that started it (miniquad's
    activation option is ignored since macOS 14). patter activates with
    `activateIgnoringOtherApps:` and orders the window front on the first
    frame; checked by launching from a shell with iTerm2 frontmost
    (`lsappinfo front` and the window order from
    `CGWindowListCopyWindowInfo`: before, iTerm2 stayed active with patter
    behind it; after, patter is active and on top). No automated test: it
    needs a window server.
16. After moving the window, typing seemed to stop: miniquad reports a move
    (and losing key status; on X11, losing focus) as "minimized", and patter
    stopped drawing while minimized, so the shell's echo never appeared.
    Those events are ignored now: `minimized_and_restored_are_not_forwarded`.

First CI run (GitHub Actions, 2026-12-01): fmt, clippy and MSRV passed on
Ubuntu and macOS; three tests failed, none in patter itself:

17. Ubuntu's vim shows the ruler with `-u NONE`: the shim test sets
    `noruler` (its snapshot, written from the spec, has no ruler).
18. less paints a full screen by scrolling up from the bottom unless given
    `-c`, so on Ubuntu the short test file sat just above the prompt; the
    test runs less with `LESS=-c` (macOS's less painted from the top anyway).
19. `timers_wake_at_deadlines` assumed two wakes for two deadlines 40 ms
    apart; on a slow runner the timer thread first ran after both, and one
    wake covering both is right. The test accepts that and checks a later
    deadline on its own.


Second run: one failure left, on both runners.

20. The vim test dumped the screen as soon as `hi` appeared; CI's vim builds
    show the message before drawing the `~` lines, so the dump caught a
    half-drawn screen (cursor hidden, no tildes). The shim runner gained
    `Step::Quiet` (`--quiet MS`: process output until none arrives for that
    long) and the test waits for vim to stop drawing. Local vim draws in
    the other order, so this one cannot be made to fail here; CI is the test.

## The last of the lists (2026-12-04, at Steve's word)

Steve on what was left: input methods on Linux, Wayland's if it is not a
heavy lift and adds nothing ("if someone needs it their agents can add
it or they can open an issue"); the launcher's allow-list ("I don't
really use the term links much and would prefer them not to be an
attack vector"); atlas pages drawn apart documented and left; a packed
form for old rows if it is not a huge lift and costs no speed; the copy's
OpenGL misuse fixed "just for completeness"; Wayland's notes fixed where
they are bugs.

**D-151 Misuse of the OpenGL layer does nothing.** What patter never does
but a caller could panicked in the copy: an update whose data is not the
part's size, or whose part is outside the texture; applying, drawing with
or deleting a deleted pipeline, and drawing or binding with none;
deleting a shader, a buffer or a render pass twice; writing, measuring
or binding a deleted buffer, an index buffer written with indices of
another size or past its end; beginning or ending a deleted pass. Each
now does nothing (a line on stderr in debug builds), as D-123's checks
do: `ResourceManager::remove` gives an `Option`. A texture's id is
still not generational: deleting a texture twice after its place was
given to another deletes that one (patter deletes each once).
The software renderer skipped nothing either: an atlas update whose data
is not its region's size sliced past it; it is not written now, and
Metal, which skipped short data, skips any other size too. Tests:
`patter-miniquad/tests/misuse.rs` (under Xvfb),
`patter-render-soft`'s `an_atlas_update_of_the_wrong_size_is_not_written`.

**D-152 A link opens only folders and listed document types** (an
allow-list; Steve: links "not to be an attack vector"). The deny-list of
launchers (D-78) opened every file but those it named, and a type it did
not know (a new launcher, a handler someone installed) ran. Now a file
opens only if it is not executable and its extension is one of `OPENS`
in `links.rs`: text and data, source code of languages whose files no
system runs when opened (`.py` is out: macOS's Python Launcher runs it;
`.sh`, `.js`, `.html` and the like too), images, PDF, audio and video.
Everything else is shown in the file manager, as programs were: no
extension (`Makefile`, `README`), archives, office documents, fonts
(Font Book installs them), web pages. Folders open as before (on macOS
not one with an extension: a bundle). The status line says
`(shown, not opened)` (it said "a program"). The aliases' check (D-100)
stays. Tests: `links.rs` `only_listed_documents_and_folders_are_opened`,
`every_launcher_the_old_list_named_is_shown`, and a file with no
extension in `local_files_are_checked_on_disk`.

**D-153 Wayland's wheel: not over a decoration, and met on sway.** The
wheel over a border the window draws itself scrolled the terminal, where
a click there moves or resizes the window and motion is not told: a
frame of the wheel is told only while the pointer is over the window's
own surface. The wheel had met only the played compositor; sway's test
(`tests/wayland.rs`) now turns it on a virtual pointer
(`zwlr_virtual_pointer_v1`, which no installed tool drives: the test
speaks the wire format itself, `tests/wire/mod.rs`, no dependency), a
notch down and two to the right, under both loops. Closed, not bugs:
the seat stays bound at 8 (version 9 adds `axis_relative_direction`,
whether the user's scrolling is "natural": the compositor has already
applied it to the values, and only a control that follows the fingers,
a slider, wants to know); touch stays checked on the played compositor
only (sway has no virtual touch device). Tests: `linux_wayland.rs`
`the_wheel_over_a_decoration_is_not_told`, and the sway test.

**D-154 Input methods on Wayland (text-input v3); none on X11.** An input
method (fcitx5, IBus: Japanese, Chinese, Korean) now composes and types
into patter on Wayland, where the compositor has text-input v3 (sway,
GNOME, KDE). The copy binds `zwp_text_input_manager_v3` and asks for its
seat's text input; when the compositor gives the window the method
(`enter`) it turns the input on as a terminal's (`set_content_type`,
purpose terminal) and says where the cursor's cell is
(`set_cursor_rectangle`, from `window::set_ime_area`, new: miniquad's
`set_ime_position` took a point), again whenever the cursor moves while
the method is there; on `leave` it turns it off and the composition
ends. The method's events are applied whole at each `done`, in the
protocol's order: the composition taken away, the text typed, the new
composition. Two new `EventHandler` calls carry them:
`ime_preedit_event` (to `PlatformEvent::Preedit`, which patter draws at
the cursor as on macOS, D-53) and `ime_commit_event` (to
`PlatformEvent::Text`, each character, sent as it is: a key's verdict
does not drop it, since it comes with no key; miniquad's default, a
`char_event` each, would have lost the first character after a key the
application used). Not done, as not needed by a terminal: the cursor
within the composition (patter draws the composition plain, as on
macOS); the text around the cursor (a terminal's line is the program's,
so a method's request to delete some is dropped); `set_ime_enabled`
(nothing in patter turns input methods off). No dependency: the
protocol's tables are written by hand as the other extensions' are
(`extensions/text_input.rs`, pinned against the XML in the tables'
test).

Found on the way: every event table the copy writes by hand had no table
of its arguments' interfaces (upstream gave a null one), and libwayland
reads that table for each object argument of an event: the first such
event, text-input's `enter`, crashed the client (SIGSEGV). Every event
now points at a table of none (`NO_TYPES`, "any object"); the tables'
test checks that each has one.

X11's input method (XIM) is not done: it is a conversation with a
server of its own (`XOpenIM`, `XCreateIC`, `Xutf8LookupString` in place
of `XLookupString`, filtering every event through `XFilterEvent`, the
preedit callbacks), a heavier piece than Wayland's, and Steve does not
need it ("if someone needs it their agents can add it or they can open
an issue"). Dead keys and Compose work on X11 (D-121); macOS has input
methods in full (D-53). Tests: `linux_wayland.rs`
`an_input_methods_text_is_told_whole_at_its_done` (the played
compositor: enter, the content type and rectangle, groups applied at
`done`, null strings, the cursor moved at scale 2, leave), the tables'
test; sway's `tests/wayland.rs`, where an input method spoken over the
wire (`tests/wire/mod.rs`; none is installed) shows a composition and
types か into the window and leaves; `patter-platform`'s
`an_input_methods_text_is_not_a_keys`. patter itself was run on
headless sway with such a method (a script): its text reached the shell
(`PATTER_SCREENSHOT`; the screenshot draws no overlays, so not the
composition).

**Atlas pages drawn apart: left** (Steve: "fine to document and leave
for now"). Each atlas page is a draw of its own (the review's Later
list): a screen of CJK whose glyphs fill several pages is a few draws
more, which no measurement has shown to cost anything. Left until one
does; `patter-render`'s `bench_frame` is where it would show.

**A packed form for old rows: not done** (Steve: if it is not a huge
lift and costs no speed). The rows' cells are read as slices
(`Row::cells`) by the frame builder, reflow and the fuzz test's
invariants, and as `Row::cell` everywhere else; a packed row would have
to be unpacked into memory of its own to be read so, or every reader
would gain a second way to read. And packing is work done to each row
as it ages, on the path output takes: D-127's measurements were won and
lost by 2% there. A large change likely to cost speed for memory Steve
does not need: left. A row already holds only the cells written to it
(D-127), which took the most of what packing would have saved
(pitter's server after `seq 1 20000`: 18 MB to 4 MB).

**D-155 The bar cursor a touch wider.** Steve: 2 pixels "would be OK
but I think a touch wider will work better". The bar was as thick as
the underline cursor (the font's underline, at least 2 pixels); it is
now a third more and at least a pixel more, never as wide as its cell:
3 pixels where the underline is 2 (1.5 points on a Retina screen), 4
where it is 3. The underline cursor is unchanged. Tests: `patter-render`'s
`the_bar_is_a_touch_wider_than_the_underline` (fails before: the bar
was the underline's width); goldens `cursor_bar`, `cursor_bar_on_dim`
and `ligatures` rewritten (looked at: one pixel wider, still thinner
than a letter's stem beside it; Metal matches).

## Review (2026-12-04, fifth: everything since the fourth)

Steve: "do a full review of all the code that has gone in since the last
full review. Look for anything, bugs, security whatever and fix it."
Since the fourth review (2026-12-02): everything from D-102 on, the copy
of miniquad since its own review. Four reviewers in their own worktrees
wrote failing tests and fixed nothing: pitter (the menu, Help, includes,
the server's deadlines); system calls and I/O (`patter-pty`, the I/O
thread, mapped fonts, the configuration format); the core and fonts
(the rows in chunks, the input decoder, the ligature shaper, the
renderers); the application, the platform layer and the copy of
miniquad (links, the wheel, X11's selections and wakes, `Xft.dpi`; the
copy by a sub-reviewer of its own). Every finding was checked against
the code before it was fixed; X11's were run under Xvfb on the Linux
machine, the mapping's there too. Four commits: patter 0.8.3 to 0.8.6,
pitter 0.8.1 to 0.8.3.

### Decisions

**D-156 A chunk mostly dead gives up its rows.** D-127 freed a chunk
when no row was left in it, and moved only visible rows out of old
chunks (`Screen::unpin`). One row could so keep a whole chunk (16,384
cells, 256 KiB) alive: output that moved rows to the head and cut them
back filled chunks with dead cells, and a row of each in the scrollback
kept every one (the reviewer: 2.6 GB for a terminal's scrollback from
26 MB of output; on a screen that does not scroll, a chunk per row). Now
a chunk counts its dead cells (freed away from the head; growth at the
head leaves the count alone, so it costs nothing per character), and
when a chunk starts, while the chunks in use hold more than twice what
their rows need and four chunks more, the rows of every old chunk less
than half used move to the head (the scrollback's oldest chunk aside:
it is being dropped row by row). `Terminal::advance` ends with the same
check, for a screen that never scrolls. Output as it comes never meets
the condition: parsing speed level within noise on every recording
(vtreplay, four rounds against the commit before; an earlier form that
compacted at every chunk was 0.5 to 1% slower on vim and SGR and was
dropped). `check_rows` checks the dead count against the rows. Tests:
`review_core.rs`'s `a_scrollback_row_does_not_keep_a_whole_chunk_alive`
and `rows_on_a_screen_that_does_not_scroll_do_not_each_keep_a_chunk`.

**D-157 Fonts are mapped on Linux only when this process cannot write
them** (amends D-139). On Linux a private mapping shows a file rewritten
in place, and a read past a new, shorter end raises SIGBUS: `cp` of
another version over a font in `~/.local/share/fonts` (cp opens the old
file with `O_TRUNC`) killed patter, or changed a font under its parsed
tables. macOS keeps a private mapping's pages as they were (checked:
the same tests pass there), so it maps as before. On Linux a file is
mapped only if `access(W_OK)` fails, a system's font, which package
managers replace by rename; a user's own fonts are read into memory
(Linux's fonts are small: Noto Color Emoji is 10 MB). Tests:
`patter-pty/tests/map.rs` (both fail on Linux without this: SIGBUS,
signal 7, and changed bytes) and `a_file_that_may_be_rewritten_is_read_on_linux`.

**D-158 What opens a file is checked, not only its name** (amends
D-152). Two ways around the allow-list:

- macOS: a file's own "Open with" (Get Info; the extended attribute
  `com.apple.LaunchServices.OpenWith`, kept by tar and zip) makes `open`
  use that application, Terminal say, for a plain `notes.txt`. A file
  with the attribute is only shown (`getxattr`; `libc` added to the
  platform layer's macOS dependencies, a crate it already used on
  Linux), and the status line says why.
- Linux: `xdg-open` outside GNOME and KDE decides by `xdg-mime query
  filetype`, which is the content (`file --mime-type`): a `notes.txt`
  holding a page went to the browser, an SVG named `.png` too. At a
  click (not at a hover: it runs a program) patter asks `xdg-mime` the
  same way, in the same environment, and opens only if the type is the
  name's kind: text that is not a page, markup or a script, or a data
  type (JSON, YAML, TOML, SQL, empty); an image that is not SVG; a PDF;
  sound or video. Otherwise its folder is opened.

Tests: `links.rs`'s `a_file_with_its_own_open_with_application_is_shown_not_opened`
(macOS), `a_listed_name_over_other_content_is_not_opened_on_linux`, and
`a_files_system_type_must_be_its_names_kind` (with what `xdg-mime`
answered on the Linux machine).

**D-159 Configuration files are regular files of at most 1 MiB, and a
load reads 64 at most.** pitter's `include` read a FIFO or a device to
its end, on the server's one thread, and includes that included each
other twice fanned out without limit. `conf::read` (patter's and
pitter's) takes a regular file of at most 1 MiB; pitter reads 64 files
a load; on a reload, an include that cannot be read keeps the values it
gave, and the message says so (D-136's rule for a line, for a file).
The format refuses three more things TOML refuses: a key and a section
of one name, an integer past 64 bits (it was read as a float), a
control character in a comment. Tests: `command.rs`'s
`an_include_that_never_ends_does_not_hold_the_server`,
`includes_that_fan_out_stay_cheap`,
`a_reload_keeps_what_an_unreadable_include_gave`; `conf_toml.rs`.

**D-160 The ligature shaper's work is bounded by what a frame can
afford** (amends D-149). `Shaper::new` read every subtable's coverage
of every lookup with no budget (a hostile `GSUB`: some 10¹⁰ steps,
minutes on the thread that draws): it reads 2²⁰ coverage entries at
most (the fonts in `fonts/` read 600 to 1,300), and a lookup read after
takes every glyph as one it may start at. A word's budget (400,000)
now counts every glyph `next` and `prev` look at (a `GDEF` calling most
glyphs marks made each step walk the word). The word cache is bounded
by its bytes (4 MiB) as well as its entries: words as long as a row,
which output chooses, held 25 to 42 MB. And a word that the status line
or composed text cuts is drawn plain (a ligature is one glyph over all
its cells: it covered the overlay or vanished with it); the overlays'
places are worked out before the rows, and the row cache's key holds
the cut. Tests: `ligature_tables.rs` (both), `builder.rs`'s
`a_ligature_cut_by_the_status_line_neither_covers_it_nor_vanishes` and
`a_ligature_cut_by_composed_text_keeps_its_cells_outside`,
`memory_bounds.rs`'s `the_ligature_word_cache_holds_a_bounded_amount`.

### Fixed (each with its failing test)

pitter (patter 0.8.3, pitter 0.8.1):

- A mouse report at column 65535 with the menu open overflowed a `u16`:
  a debug server panicked, a release one ran the wrong entry
  (`a_mouse_report_at_the_last_column_with_the_menu_open`,
  `a_press_at_the_last_column_closes_the_menu`).
- A menu open when the terminal shrank stayed below it, unseen, taking
  every key (`the_menu_stays_on_screen_when_the_terminal_shrinks`,
  `a_menu_open_low_stays_inside_a_terminal_made_shorter`).
- A menu whose pane had closed ran its entry on the active pane: Close
  Pane closed another (`close_pane_from_the_menu_never_closes_another_pane`).
  The menu now closes with its pane.
- The release of a press made before the menu opened never reached the
  program (`a_release_under_the_menu_still_reaches_the_program_that_had_the_press`);
  a leader pending as the menu opened stayed pending
  (`a_leader_pending_when_the_menu_opens_is_over_when_it_closes`).
- Pasting the selection and the middle button left copy mode on: every
  paste ends it (`pasting_the_selection_ends_copy_mode`).
- A command connection that never sent its command was kept for good
  (`a_command_connection_that_never_sends_its_command_is_closed`).
- Help and About wrote `~` for a home that was empty or `/`
  (`a_home_that_is_empty_or_the_root_is_not_written_as_tilde`); the
  Help's wheel ignored `wheel_lines` (`the_pagers_wheel_follows_wheel_lines`);
  finding a command's keys was quadratic in the bindings: 36 s for
  17,576 (`keys_are_found_in_linear_time`).

System calls and I/O (patter 0.8.4, pitter 0.8.2): D-157; D-159's
format; a first start of the I/O thread that failed (no descriptor at
that moment) was kept, and every later terminal failed
(`a_moment_without_descriptors_does_not_stop_every_later_terminal`);
`poll` rounded a wait under a millisecond down to none, a busy loop
(`poll_waits_for_a_timeout_under_a_millisecond`).

The core and fonts (patter 0.8.5, pitter 0.8.3): D-156, D-160; the
input decoder typed the tail of an over-long sequence after an ESC
(Alt and a sequence) cut by a read: the inner decoder's `skipping` was
lost (`an_over_long_sequence_after_esc_is_dropped_whole_across_reads`;
trap 17); the software renderer wrote part of an atlas update past its
page where Metal and OpenGL write none: it refuses it whole
(`an_update_past_the_page_edge_is_drawn_alike`).

The application and the copy (patter 0.8.6): D-158; and

- A program with the mouse got a wheel event for every turn of a
  trackpad's fractions (eight for two notches): events are counted from
  whole notches (`a_program_gets_one_wheel_event_a_notch_from_fractions_too`).
- Every reader of a big PRIMARY held a copy of it (64 readers of 2 MiB,
  128 MiB): the text is shared (`many_readers_of_a_big_primary_do_not_each_get_a_copy`).
  A reader naming the PRIMARY connection's own window no longer takes
  its property events when it is done.
- Sending CLIPBOARD in pieces set the asker's window's events to
  `PropertyChangeMask` alone: an asker naming patter's window took its
  keys, pointer and focus for good, one naming the root its `Xft.dpi`
  changes. The events chosen before are kept and put back
  (`a_transfer_in_pieces_leaves_the_windows_own_event_masks_alone`).
- A wake from another thread during a turn was lost (a quit, a new
  title: the loop slept until an unrelated event): the wake pipe is
  emptied first in a turn, before the quit flags and requests are read,
  never later (`a_request_from_another_thread_is_not_lost_while_the_window_is_busy`;
  Wayland's loop the same). Trap 10.
- `Xft.dpi` of 0, -96, `nan` or `1e40` became a scale of 0, -1, NaN or
  infinity: a value that is not 24 to 960 is ignored, and patter's start
  takes a scale it cannot draw at as 1
  (`a_scale_that_is_not_one_is_not_taken_from_xft_dpi`).

### Later

Worked through the same day: every item fixed or closed, in "The fifth
review's Later list worked through" below (D-161 to D-164). What is left
open is in that section's own Later list.

## The fifth review's Later list worked through (2026-12-04, at Steve's word)

Steve: "For links, I want those fast and safe ... If a link is clicked
and it was a problem it should be ok to find out then vs touching files
and running programs etc in a live terminal. The search bar count is
probably fine. You can fix the copy::Texture SAFETY comment. ... I want
to close these out or mark note we are not doing them." Every item of
the fifth review's Later list, and four more the reviewers' notes held
(the decoder's scan, the search's memory, pitter's menu in a tiny
terminal, the server's descriptors), each fixed with a test that fails
without it, or closed here with why. X11's and Wayland's were run on the
Linux machine.

### Decisions

**D-161 A hover looks at no file; the click does, on a thread of its
own** (amends D-81, D-152, D-158). The status line read a file's
metadata, resolved it, and on macOS read its extended attributes, on the
main thread at every hover with the modifier: a link into a network
mount that hangs froze the window. `links::classify` is the URI alone
(`Url`, `Local(path)`, `Elsewhere`), and `describe` builds the status
line from it and the name (`by_name`): the path as written, and what its
extension says will happen. At a click a URL opens at once; a local file
is checked (`target`: resolved, executable, alias, its own "Open with";
`as_clicked`: `xdg-mime` on Linux) and opened on a thread
(`patter-link`, `patter_platform::open_path`). What the click finds wins
over what the status line said: a `notes.txt` that is a link to a
program is shown, not opened; a missing file opens nothing. And a
`mailto:` link whose query asks to attach a file (`attach`, `attachment`,
however written or encoded) is not opened: some mail programs honoured
it. Tests: `links.rs`'s `a_hover_goes_by_the_name_and_the_click_by_the_file`,
`a_mail_link_asking_to_attach_a_file_is_not_opened`, and the status
line's and the alias's tests changed to say the name.

**D-162 The ligature shaper reads whole tables, prefers `latn`, and its
pieces reach their cells** (amends D-149, D-160). A lookup's subtables
were read up to 256, a feature's lookups up to 1,024, a rule set's rules
up to 1,024: the budgets of D-160 bound the work now, and the caps only
cut what a large font says (the mark filtering set, after the last
subtable, was read at the 256th's place). The script is `latn` before
`DFLT` (then `dflt`), as HarfBuzz chooses for Latin text, which is how
`tests/data/ligatures.txt` was made; the 1,652 cases still agree. And a
ligature's pieces are drawn stretched by the cell's width over the
font's advance: they are made for cells of the advance, and a cell is
that rounded plus `cell_width_adjust`, so with cells 3 pixels wider
Fira Code's `->` had a 1-pixel gap between shaft and head (at 16 px with
no adjustment the stretch is the rounding, a few percent: the
`ligatures` golden changed in 747 pixels by sub-pixel amounts, looked
at; Metal agrees). The frame builder's key holds the terminal
(`Terminal::instance`): row ids are a terminal's own, and a builder
given another terminal took its rows for the first one's. Tests:
`ligature_tables.rs`'s `a_lookup_past_256_subtables_is_read_whole`,
`the_latin_script_is_chosen_before_the_default`,
`a_ligatures_pieces_join_when_cells_are_wider_than_the_font`;
`builder.rs`'s `a_builder_given_another_terminal_draws_that_ones_rows`.

**D-163 pitter's server starts without its client's descriptors;
nothing closes them in the server.** `close_inherited_fds` was a safe
function closing every descriptor from 3 up in the calling process,
whatever owned them (sound only as the server's first act, which
nothing enforced). `patter_pty::keep_no_descriptors(&mut Command)`
instead marks them close-on-exec in the child between fork and exec,
where nothing else owns any (async-signal-safe: `close_range` with
`CLOSE_RANGE_CLOEXEC` on Linux, else `fcntl` on each); std's pipe for a
failed exec, close-on-exec already, still reports one. Test:
`boundaries.rs`'s `the_server_keeps_no_descriptor_of_the_client_that_started_it`,
which fails without it.

**D-164 The copy: one sign for the horizontal wheel, and its own
borders are gone.** X11 told the horizontal wheel left as +1, Wayland
right; patter ignores horizontal motion, but a program given it later
should get one meaning. (First X11 was made to follow Wayland; the final
review below found macOS's `scrollingDeltaX` positive to the left, as
X11's was, so it is Wayland's horizontal axis that is negated now, as
its vertical always was: positive is towards the start, up or left, on
every backend, `PlatformEvent::Wheel`'s `dx`.) The copy's fallback
decorations (gray borders for a compositor with neither server-side
decorations nor libdecor) were never used by patter, which asks for
libdecor and takes none when it fails; their size was also counted in
the window and not in the surface. Removed, with `shm.rs` (only they
used it) and `WaylandDecorations::ServerWithMiniquadFallback`. Test:
`tests/input.rs` (X11, Xvfb) turns the wheel up, down, right and left.

### Fixed (each with its failing test)

- The exit watcher (`patter-pty/src/exits.rs`): a start that failed (no
  descriptor free at that moment) was kept for good, every later child
  getting a thread of its own; it is tried again by the next child, as
  the I/O thread's start is (`a_watcher_that_could_not_start_is_started_later`,
  a process of its own under `ulimit -n 64`). And an exit is taken for
  its own watch only: on macOS by the watch's number in the event's
  `udata`, on Linux by the pidfd. By pid, a child given an exited one's
  pid between the event and its handling lost its watch (not made to
  happen in a test: the window is between two system calls on one
  thread).
- The input decoder (pitter's reads of the outer terminal) looked for a
  string's end from its start at every read: a 1 MiB OSC 52 reply in
  256-byte reads took 4.0 s of the server's one thread, 10 ms now. It
  goes on from where it stopped (`scanned`), and an ST cut between two
  reads still ends it (`a_long_reply_cut_into_many_reads_is_scanned_once`).
- The search read a logical line whole into a character and a position
  a cell (some 30 bytes each) before matching, and kept every match of a
  line: one line wrapped over 10,000 rows of 300, with 1.5 million
  matches, peaked at 208 MB. It matches as it reads (KMP a character at
  a time, the last needle's positions in a ring) and keeps a line's
  newest `limit` matches, the only ones shown: under 2 MB
  (`memory_bounds.rs`'s `a_search_over_one_long_line_takes_little_beside_it`).
- pitter's menu, Help or About in a terminal under 4 by 3 was not drawn
  and took every key: it is not opened there, and one open is closed
  (`menu.rs`'s `a_menu_the_terminal_is_too_small_to_show_takes_no_keys`).
- The copy's `Texture::resize` relied on an unpack alignment of 1 set by
  other uploads: it sets it itself, and its `// SAFETY:` says why that
  makes the slice's size what OpenGL reads.
- `a_late_answer_is_not_the_next_reads` (PRIMARY, Linux), which failed
  once: its owner said it was ready after a flush, before the server had
  made it the owner, so the reader could find none. The owners in both
  such tests ask the server (`XGetSelectionOwner`, a round trip) first;
  eight runs since, all passing.

### Closed, not done

- `write_out` with no cap a turn: measured with `cat` draining a 4 MiB
  paste as fast as it can, one turn wrote at most 2 KiB on the Mac and
  29 KiB on Linux, and the whole paste took 20 ms: the terminal's own
  buffer bounds a turn.
- The search bar's count not refreshed when output changes the matches:
  Steve, "probably fine".
- An old `usro` resource's "Open with": Launch Services ignored it here;
  not checked.
- The Linux check of D-158 made at the click only: every status line
  goes by the name now (D-161), on both systems, by design.

### Later

- A full 300×80 screen of words never seen, with ligatures on, builds
  in some 20 ms: each new row's word is shaped anew (about 250 µs for a
  300-character word with Fira Code: 90 of its 101 lookups may start at
  some glyph of a symbol-dense word, and each is walked over it). Only
  with `font_ligatures = true`, only while new long words stream by
  (minified code); typical words cost 7 µs. Closed, documented (Steve:
  "if it is ever an issue we can address it then"). If it is: the
  measurement is `builder.rs`'s ignored
  `a_full_frame_of_new_text_with_ligatures_builds_within_budget` and
  `bench_frame -- --ligatures`; the cheapest cure is a shaping budget a
  frame (rows past it drawn plain, the frame marked to be built again,
  shaped the next), then a faster shaper (an index from glyph to the
  lookups that may start at it, instead of each lookup's digest walked
  over the word: perhaps 2 to 4 times), last shaping off the drawing
  thread.

## Ligatures: where they stand (2026-12-04, at Steve's word)

Steve: "document the current state of ligatures and lets leave it for
now." Ligatures for code are supported, off unless set, and not worked
on further until someone needs more. As of patter 0.8.10:

**What there is.** `font_ligatures = true` (follows a reload) draws a
font's `calt`, `liga` and `clig` substitutions for code (D-149):
patter's own `GSUB` shaper in `patter-font/src/shape.rs`, lookup types
1, 2, 4, 5, 6 and 7 with `GDEF`'s classes and mark filtering sets, the
script `latn`, else `DFLT`, else `dflt` (D-162). Every character keeps
its cell; a ligature is pieces, one a cell, as coding fonts draw them,
each stretched to its cell (D-162). Words are shaped with the blanks
beside them as context and cached (by count and by bytes, D-160); the
word under the cursor, and a word an overlay cuts, is drawn plain. The
shaper is checked cell by cell against HarfBuzz on 1,652 cases
(`tests/ligatures.rs`, `tests/data/ligatures.txt`, made by
`make-ligatures.py`), against hostile tables (`tests/ligature_tables.rs`,
budgets of D-160), and in the `ligatures` golden scene. The fonts in
`fonts/` with ligatures: Fira Code, JetBrains Mono, Cascadia Code,
Victor Mono, Monaspace Neon (D-150). Nothing of it is in Turbo Ferret.

**What there is not, and would be wanted only if asked:**

- Speed on a screen of new long words: some 20 ms to build a 300×80
  frame of 300-character words never seen (typical words, 7 µs; cached
  words, nothing). The measurement and the cures, cheapest first, are in
  "The fifth review's Later list worked through", Later.
- Font features: stylistic sets and character variants (Fira Code's
  `ss01`, `cv01`); the shaper would take more feature tags.
- Shaping for scripts that need it (Devanagari, Arabic): positioning
  (`GPOS`) and reordering, not substitutions; the manual's "Not yet".
- `morx` ligatures (Apple's own format): no macOS monospaced font has
  code ligatures.
- The word cache's lookup is a sorted map, about 120 ns a word on a full
  frame; a hash would halve it.
- Emoji sequences through `GSUB` are separate (`seq.rs`, D-67) and done;
  T-8 (moving them to Turbo Ferret) was not taken.

## Reset Terminal asks first; the last notes closed (2026-12-04, at Steve's word)

**D-165 Reset Terminal asks before it resets.** Steve: "when someone
selects 'reset terminal' in patter (just patter) this should ask for
confirmation. If done accidentally it will wreak havoc on a pitter in
the term." The context menu's Reset Terminal asks "Reset the terminal?"
(Reset, Cancel; Escape cancels), saying what it does and that a program
running in the terminal may be left confused; only Reset resets
(`menu_question`, `Dialog::ResetTerminal`). Nothing else in the menu
asks. pitter's own Reset (its menu, a pane) is unchanged: it resets one
pane's terminal, and pitter is what would be confused in patter. Tests:
`ui.rs`'s `only_reset_terminal_asks_first`; golden
`ui_reset_question`.

Closed at the same word: the copy of miniquad's review notes (a PRIMARY
read given up leaves its owner to its own timeout; no test of a surface
EGL refuses; a hang seen once in `clipboard_silent_owner`; touch never
met a real compositor): known limits, nothing to do. And Steve accepted
the choices made in the fifth review he had not seen: fonts on Linux
read into memory when writable (D-157), Linux link clicks asking
`xdg-mime` (D-158), chunk compaction past twice the need (D-156), a
resize keeping the grid's top (D-101), Shift+drag over pitter being
pitter's (D-91).

## Final review of the work since the fifth review (2026-12-04, at Steve's word)

Steve: "Do a final review on anything you think is suspect." One
reviewer read everything from c365da3 on (D-161 to D-165) with fresh
eyes, ran what it suspected, and fixed nothing; a second checked every
user document and the Help texts against the code (that sweep is its
own commit). Fixed, each with a test that fails without it:

- D-162 lifted the shaper's caps on a language's features and a
  feature's lookups, and with them the bound on reading them: a `GSUB`
  listing `calt` 65,535 times, and lookup 0 as often in it, made the
  first shaped word take 9.3 s (release) on the drawing thread. Every
  index read is a step of a budget (`DIGEST_BUDGET`, 2²⁰); past it the
  face has no ligatures (`a_feature_listed_over_and_over_is_read_within_a_budget`).
- D-162's stretch was the cell's width over the piece's own advance: a
  ligature that is one glyph n cells wide (drawn from the first cell, as
  the shaper allows) was squeezed into one cell, and a piece of a tiny
  advance blown up. It is over the face's cell advance now
  (`nominal_advance`, what the cell's width is made from), as D-162 says
  (`a_glyph_two_cells_wide_keeps_its_width`); Fira Code's pieces are of
  that advance, so nothing drawn changed.
- The horizontal wheel's sign: see D-164 (macOS, X11 and Wayland all
  positive to the left now; Wayland's played-compositor tests and the
  sway test, and X11's `tests/input.rs`, say so).
- pitter: in a terminal under 4 by 3 the key that closed the unseen
  menu then went on to the pane (`q` typed into the shell); it goes no
  further now, nor a paste or a press (`menu.rs`'s
  `a_menu_the_terminal_is_too_small_to_show_takes_no_keys`, extended).
- D-161: each click on a link into a hung mount left a thread stuck for
  good: at most four clicked files are looked at at once
  (`links::check_turn`), a click past that does nothing until one ends
  (`clicked_files_are_looked_at_a_few_at_a_time`). `Platform::open_path`,
  unused since, is gone (`patter_platform::open_path` is what opens).
- `search.rs`: a doc comment of `occurrences` had stayed on `Kmp`.

Checked and sound, by the reviewer: the KMP ring's indices for every
needle length; the decoder's `scanned` on every way out; `Terminal`'s
instance across resets; the exit watcher's watch numbers, pidfds and
retry; `keep_no_descriptors` (async-signal-safe, std's stdio and its
exec pipe); the shaper's lookup set and mark filtering set; the
`mailto:` check; the link thread; `shown_in`; the copy's texture and
removed borders; the PRIMARY test's round trip.


Measured after it (patter 0.8.12, pitter 0.8.6; Mac M2, release; Linux
the X11 machine, `vtreplay` pinned to one core), against the last
numbers recorded (D-127, D-130, D-149):

| | Mac | Mac before | Linux | Linux before |
|---|---|---|---|---|
| `vtreplay` plain text, MB/s | 725 | 727 | 894 | 899 |
| SGR | 232 | 232 | 293 | 292 |
| Unicode | 123 | 123 | 146 | 147 |
| `git log --graph` | 360 | 359 | 510 | 494 |
| `less` | 790 | 788 | 1060 | 1060 |
| `ls --color` | 492 | 495 | 719 | 715 |
| nvim | 573 | 570 | 775 | 786 |
| tmux | 172 | 169 | 234 | 231 |
| vim | 335 | 334 | 492 | 492 |
| `flood` alone, MB/s | 180–185 | 164–178 | 175–207 | 192–202 |
| `flood` beside 50 idle | 163–166 | 140–160 | 173–203 | 192–212 |
| pitter key to screen, median / p90 | 0.97 / 1.36 ms | 1.03–1.17 / 1.47–2.21 | 1.29 / 1.54 ms | 1.28–1.53 / 1.33–1.79 |
| pitter ASCII, SGR (MB/s) | 135, 120 | 128–129, 111–118 | 175, 175 | |
| tmux ASCII, SGR (MB/s) | 24, 17 | | 58, 28 | |

The frame builder (`bench_frame`, 300×80): a full frame 240 to 312 µs
(M8: 268), one row 18 µs, a scroll 5 µs; with ligatures (Fira Code,
words cached) 643 to 655 µs (D-149: 793), a new word 6.7 µs (6.8). On
Linux 193 µs, and 550 µs with ligatures. pitter's server with 50 panes:
10 to 13 MB on the Mac, 7 to 9 MB on Linux; idle CPU 0. Everything level
or better; Linux's `flood` varies from run to run as it always has.
