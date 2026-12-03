# patter

A small, fast GPU terminal emulator for Unix-like systems, in Rust. The plan
is `PLAN.md` (the brief; section 15 is the milestone order). Done so far: **M0**
(workspace, Unicode tables), **M1** (the terminal core, headless), **M2**
(PTY and the headless shim) and **M3** (fonts, glyph cache, frame builder,
software renderer). **M4** (the window: platform layer, GPU renderer, the
application), **M5** (selection, clipboard, mouse), **M6** (popups with
Turbo Ferret), **M7** (color emoji, emoji sequences, the Unicode test
page), **M8** (reflow, performance) and **M9** (kitty keyboard protocol,
prompt marks, links, configuration reload, packaging, man page) are
implemented and awaiting Steve's checklist. Since then macOS
has its own native backend (AppKit window, Metal renderer; D-52); X11 and
Wayland stay on miniquad and OpenGL. What Steve should test by hand is in
`try-me.md`; keep it current when a change needs a person to check it. Status,
decisions and deviations from the plan are in `design/decisions.md`; what
patter needs from Turbo Ferret and miniquad is in `tf-updates.md`.

**Read before changing anything substantial:** `design/codebase-guide.md` (how
the code works, recipes, traps). A companion multiplexer (pitter) is
planned, not started: `design/multiplexer-plan.md` is the plan (a generic
server that draws into any terminal, as tmux does, with patter's interface
built in; milestones P0 to P7; its section 14 lists the decisions, all made:
D-84 to D-86), and `design/multiplexer-notes.md` lists the seams it
builds on; keep both current when a change touches them. The supported escape sequences, each with its
test, are in `design/escape-sequences.md`.

## Where things stand (picking up after a break)

Last updated 2026-12-02 (after M9, its review, the third review, the
version stamp with About and Help, and the multiplexer plan). Steve pushes;
commit locally, never push (give him the command if asked). Run
`git log --oneline origin/main..` to see what he has not pushed yet.

- **Waiting on Steve:** working through `try-me.md` (M4 to M9 by hand,
  macOS first, then X11). His reports come back as bug fixes; record each in
  `design/decisions.md` next to the decision it touches.
- **Turbo Ferret's font work is in** (D-65, pinned at `7c44927`): every
  face of a `.ttc` (Menlo's real bold and italic), CFF `.otf` fonts, CJK
  fallbacks (Hiragino, Apple SD Gothic Neo; Noto Sans CJK on Linux), lazy
  fallback loading, fallback fonts in the popups. Its color glyphs (T-5:
  `Font::color_glyph`) are there for M7.
- **M7 (Unicode and emoji) is implemented** (D-66 to D-68): color emoji in
  every renderer, emoji sequences through `GSUB`/`morx` (`patter-font`'s
  `seq.rs`), the Unicode test page (`tests/unicode/test-page.txt`) in
  goldens and live on macOS. Awaiting Steve's checklist, including the
  Linux half (Noto Color Emoji on X11). Open: memory of big fonts
  (tf-updates.md T-7).
- **M8 (reflow and performance) is implemented:** reflow on resize
  (D-69: `patter-vt`'s `reflow.rs`, the round-trip property test in
  `tests/reflow.rs`), and frames allocate nothing in steady state (D-70).
  Profiled and measured ("M8 measurements" in `design/decisions.md`): every
  target met; fastest of patter, Alacritty and kitty on ASCII and colored
  text. st and X11 numbers later.
- **M9 is implemented** (D-71 to D-75): kitty keyboard protocol, prompt
  marks, links, configuration reload, `Patter.app`, the desktop entry, the
  man page; vttest recorded in `design/vttest/`. Helix untested (not
  installed). Next: Steve's daily use on both platforms.
- **The multiplexer is built** (P0 to P7, 2026-12-02,
  `design/multiplexer-plan.md`; D-84 to D-86): a server (`pitter`) with one
  kind of client, a pump on any terminal; the server draws with escape
  sequences and does selection, copy, search and scrollback per pane with
  patter's own code. patter does not draw panes itself (the first draft's
  native client is dropped). Seamless in patter through one DEC private
  mode by which patter passes its per-session chords (and Cmd) to the
  program; pitter honours the same mode for its panes, so pitters nest.
  The check of the code: the libraries fit; key types, key and mouse
  policy, the configuration parser and the I/O threads must leave the
  binary crate (P0, moves only), and the core needs `input::decode`.
  Every decision of the plan's section 14 is made (D-86). Steve said
  go for P0 to P3 (2026-12-02). Done: P0 (`patter-keys`,
  `patter-session`), P1 (`patter_vt::input::decode`), P2
  (`patter-render-vt`, D-87), P3 (`patter-mux`, the `pitter` binary,
  D-88; vttest through it in `design/vttest/pitter/`). Steve said go
  for P4: done (D-89, pitter 0.2.0): windows, splits, the status row,
  zoom, the mouse, every command from bindings and the command line,
  `pitter.conf` and reload; screens written by hand in
  `crates/pitter/tests/multiplex.rs`. Steve said go for P5: done
  (D-90, pitter 0.3.0, patter 0.2.4): selection, copy (OSC 52), find,
  links in a pane; patter's mouse code is now
  `patter_session::gestures` (Steve to re-check the M5 mouse items), its
  search bar `patter_vt::search::Search`. Steve said start on P6: done
  (D-91, pitter 0.4.0, patter 0.3.0): key pass-through (mode 7288: patter
  sends its session chords and Cmd to a program that asks; setting
  `key_passthrough`), XTSHIFTESCAPE, pitter honouring both per pane and
  passing its chords to a pitter inside (`toggle_inner`); tests in
  `crates/pitter/tests/nesting.rs`. Steve said start on P7: done (D-92,
  pitter 0.4.1, patter 0.3.1): `docs/pitter.1`, pitter inside
  `Patter.app` (and on its shells' `PATH`), the desktop entry's "New
  pitter Session", measurements against tmux ("P7 measurements"; they
  found keys waiting out the frame interval, fixed; no poll loop
  needed). The plan's milestones are all built. Then Steve's tmux
  settings (his `tmux_conf/`, untracked): `[colors]`, `include`, themes
  in `docs/pitter-themes/`, the terminal asked what it is (XTVERSION),
  `escape_time`, `term`, `terminal_colors`, `renumber_windows`, window
  swapping (D-93, pitter 0.5.0); manual 11.9 maps tmux to pitter.
  Copy mode with vi's keys, leader `[` (D-94, pitter 0.6.0).
- **Post-M8 review done** (2026-12-01, "Review (2026-12-01, after M8)" in
  `design/decisions.md`): 14 bugs fixed, each with its test.
- **Post-M9 review done** (2026-12-01, "Review (2026-12-01, after M9)"): 16
  fixes including a security one (XTGETTCAP echoed input); its "Later" list
  holds what is left (search rescans per frame, memory bounds).
- **Perf vs kitty closed** ("Closing the CJK gap"): reading and parsing are
  separate threads (a macOS PTY holds 1 KiB); patter is level with kitty on
  CJK, 0.03 s behind with emoji (T-7), fastest elsewhere.
- **Steve's first reports fixed** ("Steve's reports (2026-12-01, after
  M9)" in `design/decisions.md`): emoji sequences are two cells in the
  default mode (D-76), STIX Two Math in the fallbacks (⏺), glyph blending
  in whole bytes so GPUs match exactly (D-77; Linux GL check to rerun).
- **Third review done** (2026-12-01, "Review (2026-12-01, third: security
  and a cross-check against other terminals)"): what a link opens (D-78,
  `crates/patter/src/links.rs`), no control characters in a bracketed
  paste (D-79), the session ends when the child exits (D-80), and some
  thirty more fixes; then the status line that shows where a link leads
  before the click (D-81). Its "Later" list: draws per atlas page, popups
  after a reload. Several Linux-side fixes were made by
  reading only (no Linux machine): `try-me.md` section 11 says what Steve
  should run.
- **Version stamp, About and Help** (2026-12-01, D-82 and D-83): patter
  has its own version (`crates/patter/Cargo.toml`, 0.2.0 then; 0.2.1:
  the menu is placed to fit the window), bumped
  with every commit that changes the program (see "Rules"); `build.rs`
  stamps the commit and the build into it (`patter --version`, the About
  window). The context menu always has Copy (dimmed without a selection),
  shows each entry's key, and ends with Help (keys and mouse) and About
  patter (version, build, renderer, window state; Copy for bug reports).
- **Known gaps (by design for now):** each milestone's "Not done" lists in
  `design/decisions.md` (M6: no match count in the search bar, unavailable
  menu items omitted). X11/Wayland idle CPU waits
  for tf-updates.md M-1.

## Layout

| Path | What |
|---|---|
| `crates/patter-unicode` | Width and grapheme-cluster tables (generated) and the UAX #29 segmenter. `no_std`, no dependencies |
| `crates/patter-vt` | The terminal core: parser, grid, scrollback, modes, damage, input encoding. `no_std` + `alloc`, depends only on `patter-unicode` |
| `crates/patter-vt/fuzz` | cargo-fuzz target (not a workspace member) |
| `crates/patter-vt/examples/shim` | `shim`: runs a program headless and prints the screen (runner in `run.rs`, shared with `tests/shim.rs`) |
| `crates/patter-pty` | Pseudo-terminal and child process (Unix; other targets return `Unsupported`). `unsafe` allowed (syscalls). Example `cat-pty` |
| `crates/patter-font` | Faces, fallback, cell metrics, glyph rasterization (via `turbo-ferret-ttf`), R8 atlas, procedural box drawing, font discovery (`std` feature). `no_std` + `alloc` without `std` |
| `crates/patter-font/fuzz` | cargo-fuzz target for damaged fonts (not a workspace member) |
| `crates/patter-render` | Frame builder (row cache, overlays), instance types, the `Renderer` trait. `no_std`. Example `bench_frame` |
| `crates/patter-render-soft` | CPU `Renderer`: the reference for what a frame looks like; golden-image tests |
| `crates/patter-render-vt` | pitter's renderer: a `Frame` of cells (panes, dividers, status) drawn into another terminal as the difference from what it shows, by its capabilities (`Caps`: colors degraded, links, sync). Oracle tests with `patter-vt` as the outer terminal |
| `crates/patter-keys` | Keys, modifiers, mouse buttons, chords and binding tables (generic over the action), leader sequences. No dependencies, no window system (pitter uses it) |
| `crates/patter-session` | What a terminal session needs besides a window, shared with pitter: the I/O threads (`io.rs`), the keyboard and mouse-press policy, the mouse as a state machine in cells (`gestures.rs`: selection, drags, reports; patter's and pitter's), the configuration file format (`conf.rs`), the terminfo entry |
| `crates/patter-mux` | pitter's server: the protocol (`proto.rs`), socket paths and their checks (`paths.rs`), a pane (`pane.rs`), a window's splits (`layout.rs`), sessions and windows (`model.rs`, pure), copy mode with vi's keys (`copy.rs`, pure), commands, default bindings and `pitter.conf` (`command.rs`), dividers and the status row (`compose.rs`), keys from the outer terminal (`keys.rs`), the server (`server.rs`). No `unsafe` |
| `crates/pitter` | The multiplexer's binary (its own version): command line, the client (`client.rs`), the hidden `__server`. End-to-end tests: `tests/session.rs` (P3), `tests/multiplex.rs` (P4), `tests/interface.rs` (P5), `tests/nesting.rs` (P6), `tests/settings.rs` (D-93), `tests/copy_mode.rs` (D-94), `tests/measure.rs` (P7, ignored: measurements), harness in `tests/common/`; man page `docs/pitter.1` |
| `crates/patter-platform` | Window, events, clipboard, wakeups (`Platform`/`App` traits): native AppKit on macOS (`macos.rs`, objc2), miniquad 0.4.11 on X11/Wayland and as the macOS fallback (`mq.rs`), X11 PRIMARY (`x11_primary.rs`). `unsafe` allowed (Objective-C, Xlib) |
| `crates/patter-render-metal` | GPU `Renderer` on Metal (macOS; empty elsewhere). `unsafe` allowed (Metal calls). Test `check`: Metal vs soft renderer on the golden scenes, no window needed |
| `crates/patter-render-miniquad` | GPU `Renderer` on OpenGL (instanced, GLSL 100), for X11/Wayland. Example `check`: GL vs soft renderer on the golden scenes |
| `crates/patter` | The application: CLI, config file, font choice, threads, frame pacing, keys, mouse, what a link opens (`links.rs`), popups (`popups.rs` owns Turbo Ferret's `Ui`; `app/ui.rs` the terminal's side), the version stamp (`build.rs`) and the About and Help texts (`about.rs`) (`src/`) |
| `terminfo/patter.terminfo` | The terminfo entry (`patter --install-terminfo`) |
| `tools/ucdgen` | Generates `patter-unicode/src/tables.rs` from the UCD (not published) |
| `tools/vtreplay` | Replays recorded output into the core: final screen, or MB/s (not published) |
| `tests/fonts` | Test fonts with their licences (DejaVu Sans Mono, CJK subsets in TrueType and CFF, emoji subsets in CBDT, sbix, COLR and one keeping `GSUB` sequences, Devanagari, Nerd symbols), their subset scripts, and `ttc.rs` (builds a `.ttc` in tests); see its README |
| `tests/golden` | Golden images written by `patter-render-soft`'s tests; `scenes.rs` defines them, `check.rs` compares a GPU backend with the soft renderer (both shared by `include!`) |
| `tests/unicode` | The Unicode test page (M7 acceptance): goldens `unicode_page*`, cursor snapshot in `patter-vt`'s `wide_and_graphemes.rs` |
| `tests/golden-ui` | Golden images of the popups (context menu, search bar, message window), written by `crates/patter`'s tests |
| `tests/corpus` | Recorded output of ls, git, vim, nvim, less, tmux (`*.bin`) and the screens they produce (`*.snap`) |
| `design` | Decisions, codebase guide, escape-sequence table |
| `docs/manual.md` | The user manual: building, options, configuration, keyboard, mouse and clipboard, fonts, platforms |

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
BLESS=1 cargo test -p patter-vt --test shim                  # rewrite tests/shim/*.snap (then LOOK at them)
BLESS=1 cargo test -p patter-render-soft --test golden       # rewrite tests/golden/*.png (then LOOK at every one)
BLESS=1 cargo test -p patter golden                          # rewrite tests/golden-ui/*.png (popups; LOOK at them)
cargo run --release -p patter-render --example bench_frame   # frame builder timings (300x80)
cargo test -p patter-render-metal --test check -- --nocapture   # Metal vs soft renderer, every golden scene (macOS, no window)
cargo test -p pitter                                         # pitter end to end: sessions, splits, windows, mouse, config, selection, find (real children)
cargo run -p pitter -- -S /tmp/pt/s new -- vim               # pitter by hand on a private socket (mkdir -m 700 /tmp/pt first)
cargo test --release -p pitter --test measure -- --ignored --nocapture --test-threads 1   # throughput, key delay, cost per pane vs tmux
packaging/macos/make-app.sh                                  # target/release/Patter.app with pitter and the man pages
mandoc -T lint -W warning docs/patter.1 docs/pitter.1        # the man pages stay clean
cargo run -p patter-render-miniquad --example check          # OpenGL vs soft renderer, every golden scene (opens a window)
PATTER_BACKEND=miniquad cargo run -p patter                  # macOS: the miniquad/OpenGL fallback instead of AppKit/Metal
cargo run --release -p patter -- --stats                     # the terminal, with frame timings on stderr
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
cargo +nightly fuzz run advance -- -max_len=4096             # in crates/patter-vt/fuzz; seed corpus/advance from tests/corpus
```

## Rules

- **Rust:** edition 2024, toolchain pinned in `rust-toolchain.toml` (1.100),
  MSRV 1.96 (D-25: the release from about six months back, moved up as time
  passes unless a feature needs more). `rustfmt.toml`: width 120.
- **Dependencies:** as few as possible; `PLAN.md` section 12 is the complete
  allowed list. A new runtime dependency needs a numbered entry in
  `design/decisions.md` and Steve's agreement. Dev-dependencies (test oracles:
  `vte`, `unicode-width`, `unicode-segmentation`) are pinned with `=`.
- **`unsafe`:** forbidden in `patter-vt`, `patter-unicode`, `patter-font`,
  `patter-render`, `patter-render-miniquad`, `patter` (`#![forbid(unsafe_code)]`). Allowed only in `patter-pty`,
  `patter-platform` and `patter-render-metal`, each block with a `// SAFETY:` comment (enforced with
  `#![deny(clippy::undocumented_unsafe_blocks)]`). (Tools may use it
  for test harnesses, e.g. the counting allocator in `tools/vtreplay/tests`.)
- **`no_std`:** `patter-vt` and `patter-unicode` are `#![no_std]` + `alloc`.
  The thumbv7em build above keeps that honest.
- **Tests:** every fix comes with a test that fails without it. Anything a user
  sees gets a screen-snapshot test (core) or a golden image (rendering), and you
  look at the result. Expected snapshots are written by hand from the spec, not
  blessed from the output.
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
  rely on) and `try-me.md`. When the code departs
  from `PLAN.md`, add a numbered entry to `design/decisions.md` saying why.
- **Commits:** small, described by what changed and why. End the message with
  the `Co-Authored-By` line the session gives you.
- **Version:** `version` in `crates/patter/Cargo.toml` is patter's (the
  library crates keep the workspace's). Every commit that changes the
  program bumps it, in the same commit: the patch number for a fix or a
  small change, the minor number for a feature or anything bigger (D-82;
  Steve: "patch bumps for small things and minor for bigger stuff"). A
  commit of documents only leaves it. After editing the line run `cargo
  check -p patter` so `Cargo.lock` follows, and commit both.

## The things that bite

1. **Wide characters are two cells** (`WIDE` + `WIDE_SPACER`). Anything that
   overwrites, erases, inserts or deletes part of a pair must clear both halves:
   call `State::split_wide_around(row, a, b)` before touching `[a, b)`. The fuzz
   test checks the pairing invariant after every step.
2. **Every row mutation goes through `Row::cells_mut()` or
   `Row::cells_mut_to(end)`.** They bump the row's `seq` (damage and renderer
   caches depend on it) and maintain `used` (cells from `used` on are
   `Cell::DEFAULT`, so clearing a recycled row is cheap, and the ASCII fast
   path writes only the character there). `cells_mut_to(end)` promises that
   nothing at or after `end` becomes non-default: break that and stale colors
   show up in printed text.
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
10. **The window's back buffer is not kept**: every `App::draw` draws the
   whole window (`redraw_last()` when nothing changed). Draws happen after
   events and on wakes; on X11/Wayland a wake from another thread is not
   noticed until the next OS event (tf-updates.md M-1), so miniquad runs
   non-blocking there for now. macOS wakes through a run-loop source.
   AppKit calls back into the view while the application runs (setting the
   window size resizes the view at once): `macos.rs` queues those events
   (`post`); never call the `App` from a view method directly.
11. **Key and text events arrive in a different order** on X11 (text first)
   than on macOS and Wayland (key first). `patter-platform` reorders X11's
   so the key always comes first. `App::event` returns whether the app used
   a key; the platform then drops its text (and on macOS keeps it from
   input methods). Never drop text in the app: input methods send text with
   no key (D-53).
12. **Never delete a miniquad texture** (OpenGL renderer; `delete_texture` leaves a stale
   binding-cache entry and the next texture with the reused GL name is never
   bound: tf-updates.md M-7). Reuse or retire it (`MiniquadRenderer::retired`).
14. **Bytes for the terminal come from the program only.** Never feed the
   parser from the main thread (`Terminal::advance` with made-up bytes): it
   may be in the middle of the program's sequence. Act on the terminal
   directly (`clear_scrollback`, `reset`). And never write the program's
   own bytes back to it in a reply: build replies from state.
15. **What the user's click or paste hands to the system or the shell is
   checked first**: links through `links::target` (a file link may be a
   program), pastes through `encode_paste` (control characters end a
   bracketed paste early).
13. **Turbo Ferret's `Ui` is single-threaded and not re-entrant from its
   own handlers.** Listeners only queue `UiEvent`s; the app acts after the
   UI call returned (`app/ui.rs` `handle_ui_events`). A popup's key answer
   has three outcomes (`Popups::key`: terminal's / used / the UI's with its
   text to follow): reporting a key "used" makes the platform drop its
   text, which once made the search bar untypeable.
9. **The ASCII fast path** (`State::print_ascii`) skips segmentation and width
   lookups. Anything it cannot handle (charsets, insert mode, a pending Prepend)
   must fall back to `State::print`.
