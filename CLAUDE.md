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

Last updated 2026-12-03 (the review of the copy of miniquad, **stopped
half way: Wayland's fixes are not in**; before that miniquad taken into
the tree, and the fourth review). Steve pushes; commit locally, never push
(give him the command if asked). Run `git log --oneline origin/main..` to
see what he has not pushed yet.

- **Waiting on Steve:** working through `try-me.md` (M4 to M9 by hand,
  macOS first, then X11; section 12 is pitter, section 13 is what the
  fourth review changed). His reports come back as bug fixes; record each
  in `design/decisions.md` next to the decision it touches. He uses patter
  and pitter daily on the Mac.
- **Versions:** patter 0.4.12, pitter 0.6.2 (each has its own; see "Rules").
- **Unfinished, pick up here: the review of the copy** ("Review
  (2026-12-03, the copy of miniquad)" in `design/decisions.md`, D-111 to
  D-117). Done and committed: the OpenGL layer, X11 (the clipboard
  rewritten, key codes, errors, no drops), what the two backends share
  (which one started, `try_start`, the clipboard's lock), start-up
  errors with the EGL fallback run for the first time, safety comments
  outside Wayland. **Not done**, in this order:
  1. Wayland: nineteen findings with failing tests, listed in that
     section's "Wayland: found, not yet fixed", which also says exactly
     what state the fixes are in. In short: branch
     `worktree-agent-a0e794b28ea1a53a3` (worktree
     `.claude/worktrees/agent-a0e794b28ea1a53a3`; main merged in at
     05925c0, so merge main again first) holds the tests (commit
     `cface6d`), then fixes that were **written and never compiled or
     run** (`cb3e00c`, which does not build), and in `wip/` the new body
     of `linux_wayland.rs` as text, not spliced in. Treat all of it as a
     draft by someone else: read it, make it build, run the tests on
     Linux (`cargo test -p patter-miniquad --lib -- linux_wayland`),
     then take it into main with `git diff main <branch> | git apply`.
     Do not remove that worktree or branch until then.
  2. Compose and dead keys, one module for X11 and Wayland
     (`native/compose.rs` on xkbcommon, drafted on the Wayland branch,
     never compiled); X11's failing test is kept as
     `wip/x11-compose-test.rs.txt` on that branch (it goes to
     `crates/patter-miniquad/tests/compose.rs`), and X11's wiring is not
     written.
  3. Drag and drop out of the Wayland backend, then `files_dropped_event`
     and `window::dropped_file_*` out of the copy (D-116).
  4. `// SAFETY:` on the Wayland blocks, then
     `#![deny(clippy::undocumented_unsafe_blocks)]` and the last allowed
     lint in the copy's `lib.rs`; edition 2018 to 2024; M-4.
  5. Record what was done in that Review section, `try-me.md` section 11,
     the manual (dead keys), and remove the worktrees, their branches and
     `~/claude-patter/review-*`.
- **miniquad is patter's own now** (2026-12-03, D-102 to D-110, "miniquad
  in the tree" in `design/decisions.md`): `crates/patter-miniquad` is
  miniquad 0.4.11 cut down to X11 and Wayland (Android, iOS, wasm, Windows
  and macOS removed; the macOS fallback `PATTER_BACKEND=miniquad` is gone
  with it). A Windows port, when there is one, is Win32 and Direct3D 11
  (D-103; Steve has no Windows machine now). The event loop on X11 now
  waits and any thread can wake it (D-105: idle CPU is 0, M-1 and M-9
  closed; Wayland has the wake but still draws every vsync by default,
  until it has been tried under a compositor). Steve has not yet used the
  waiting loop by hand on X11 (try-me section 11). The window's title
  follows the program on X11 and Wayland (D-106, M-2 closed). A second
  trim took out what a terminal does not use (D-107: no libXi, no
  miniquad logo as the X11 icon; patter's own icon there is offered,
  not done). Focus is told as focus on X11 and Wayland, without the
  keyboard grabs of a window manager's chords (D-108, M-3 closed), and
  a keypad key is named by what it does: digits type under the kitty
  protocol, and with Num Lock off the keypad is Home and the arrows
  (D-109, M-10 closed). A deleted texture leaves the binding cache, so
  the OpenGL renderer frees what it no longer uses (D-110, M-7 closed).
  Still open in the copy: the scale event (M-4, blocks nothing), and the
  rest of its review (the bullet above).
  Wayland can be tested under a real compositor once Steve installs one
  on the Linux machine (asked: `sudo pacman -S sway weston wtype grim
  wl-clipboard xdotool`; on 2026-12-03 that had not gone through, check
  `command -v sway weston` first). Until then its tests are the
  reviewer's: a compositor played over a socket pair.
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
  toolchain step); fixed. On Steve's push of 2026-12-03 (d4304cd) the
  Ubuntu jobs passed for the first time, every step, the copy's tests
  under Xvfb among them; the macOS jobs got no runner from GitHub that
  day ("not acquired by Runner"), so macOS on CI is still unconfirmed
  (`gh run list`, then `gh run view <id>`).
- **Linux:** Steve's X11 machine can be used over ssh (see the memory note
  "Linux test machine"): run the tests there, not only
  `cargo check --target x86_64-unknown-linux-gnu`. Still by hand for Steve:
  `try-me.md` section 11.
- **Turbo Ferret's font work is in** (D-65, pinned at `7c44927`): every
  face of a `.ttc`, CFF `.otf` fonts, CJK fallbacks, lazy fallback loading,
  fallback fonts in the popups, color glyphs (T-5). Open: memory of big
  fonts (tf-updates.md T-7).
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
  `design/decisions.md` (M6: no match count in the search bar; the context
  menu leaves out Open Link when there is none). Wayland draws every vsync
  (idle CPU is not 0 there, D-105). Helix is untested (not installed).

## Layout

| Path | What |
|---|---|
| `crates/patter-unicode` | Width and grapheme-cluster tables (generated) and the UAX #29 segmenter. `no_std`, no dependencies |
| `crates/patter-vt` | The terminal core: parser, grid, scrollback, modes, damage, reflow (`reflow.rs`), selection, search (`search.rs`), plain-text links (`links.rs`), input encoding and its inverse for a program that is itself a terminal (`input/decode.rs`). `no_std` + `alloc`, depends only on `patter-unicode` |
| `crates/patter-vt/fuzz` | cargo-fuzz target (not a workspace member) |
| `crates/patter-vt/examples/shim` | `shim`: runs a program headless and prints the screen (runner in `run.rs`, shared with `tests/shim.rs`) |
| `crates/patter-pty` | Pseudo-terminal and child process (Unix; other targets return `Unsupported`), and the other system calls its users need: raw mode and the size of standard input, signals as callbacks (`on_sigwinch`, `on_sigusr1`, `on_end`), a new session, the peer of a socket, the descriptor limit, closing inherited descriptors (pitter's client and server). `unsafe` allowed (syscalls). Example `cat-pty` |
| `crates/patter-font` | Faces, fallback, cell metrics, glyph rasterization (via `turbo-ferret-ttf`), the atlases (R8 coverage pages and RGBA pages for color glyphs, `color.rs`), emoji sequences through `GSUB`/`morx` (`seq.rs`), procedural box drawing, font discovery (`std` feature). `no_std` + `alloc` without `std` |
| `crates/patter-font/fuzz` | cargo-fuzz target for damaged fonts (not a workspace member) |
| `crates/patter-render` | Frame builder (row cache, overlays), instance types, the `Renderer` trait. `no_std`. Example `bench_frame` |
| `crates/patter-render-soft` | CPU `Renderer`: the reference for what a frame looks like; golden-image tests |
| `crates/patter-render-vt` | pitter's renderer: a `Frame` of cells (panes, dividers, status) drawn into another terminal as the difference from what it shows, by its capabilities (`Caps`: colors degraded, links, sync). Tests with `patter-vt` as the outer terminal: `tests/oracle.rs`, `tests/edges.rs` (odd modes, wider characters, link budgets) |
| `crates/patter-keys` | Keys, modifiers, mouse buttons, chords and binding tables (generic over the action), leader sequences. No dependencies, no window system (pitter uses it) |
| `crates/patter-session` | What a terminal session needs besides a window, shared with pitter: the I/O threads (`io.rs`), the keyboard and mouse-press policy, the mouse as a state machine in cells (`gestures.rs`: selection, drags, reports; patter's and pitter's), the configuration file format (`conf.rs`), the terminfo entry |
| `crates/patter-mux` | pitter's server: the protocol (`proto.rs`), socket paths and their checks (`paths.rs`), a pane (`pane.rs`), a window's splits (`layout.rs`), sessions and windows (`model.rs`, pure), copy mode with vi's keys (`copy.rs`, pure), commands, default bindings and `pitter.conf` (`command.rs`), dividers and the status row (`compose.rs`), keys from the outer terminal (`keys.rs`), the server (`server.rs`). No `unsafe` |
| `crates/pitter` | The multiplexer's binary (its own version): command line, the client (`client.rs`), the hidden `__server`. End-to-end tests: `tests/session.rs` (P3), `tests/multiplex.rs` (P4), `tests/interface.rs` (P5), `tests/nesting.rs` (P6), `tests/settings.rs` (D-93), `tests/copy_mode.rs` (D-94), and from the fourth review `tests/boundaries.rs` (socket, descriptors, signals, stalled clients), `tests/protocol.rs` (a peer that speaks the protocol itself), `tests/outer.rs` (what reaches the outer terminal), `tests/routing.rs` (mouse, focus, bindings, sizes); `tests/measure.rs` (P7, ignored: measurements), harness in `tests/common/` |
| `crates/patter-platform` | Window, events, clipboard, wakeups (`Platform`/`App` traits): native AppKit on macOS (`macos.rs`, objc2), patter's miniquad on X11/Wayland (`mq.rs`, Linux only), X11 PRIMARY (`x11_primary.rs`), opening and revealing files, whether a file is a Finder alias (`resolves_elsewhere`). `unsafe` allowed (Objective-C, Xlib) |
| `crates/patter-render-metal` | GPU `Renderer` on Metal (macOS; empty elsewhere). `unsafe` allowed (Metal calls). Test `check`: Metal vs soft renderer on the golden scenes, no window needed |
| `crates/patter-miniquad` | patter's copy of miniquad 0.4.11 (D-102), cut down to X11 and Wayland with OpenGL; the library is still called `miniquad`; empty off Linux. `VENDORED.md` says where it came from; its licences and attributions stay. `unsafe` allowed (Xlib, Wayland, GL), not yet with a `// SAFETY:` comment per block; upstream's clippy lints are allowed by name in `lib.rs` as a list of debts for its review |
| `crates/patter-render-miniquad` | GPU `Renderer` on OpenGL (instanced, GLSL 100), for X11/Wayland (Linux only; empty elsewhere). Example `check`: GL vs soft renderer on the golden scenes, on Linux under Xvfb |
| `crates/patter` | The application: command line (`cli.rs`), configuration and its reload (`config.rs`), font choice (`fonts.rs`), frame pacing, keys, the window's side of the mouse, what a link opens (`links.rs`), popups (`popups.rs` owns Turbo Ferret's `Ui`; `app/ui.rs` the terminal's side), the version stamp (`build.rs`) and the About and Help texts (`about.rs`). Tests of the bundle's files and the stamp: `tests/packaging_and_stamp.rs` |
| `terminfo/patter.terminfo` | The terminfo entry (`patter --install-terminfo`) |
| `tools/ucdgen` | Generates `patter-unicode/src/tables.rs` from the UCD (not published) |
| `tools/vtreplay` | Replays recorded output into the core: final screen, or MB/s (not published) |
| `tests/fonts` | Test fonts with their licences (DejaVu Sans Mono, CJK subsets in TrueType and CFF, emoji subsets in CBDT, sbix, COLR and one keeping `GSUB` sequences, Devanagari, Nerd symbols), their subset scripts, and `ttc.rs` (builds a `.ttc` in tests); see its README |
| `tests/golden` | Golden images written by `patter-render-soft`'s tests; `scenes.rs` defines them, `check.rs` compares a GPU backend with the soft renderer (both shared by `include!`) |
| `tests/unicode` | The Unicode test page (M7 acceptance): goldens `unicode_page*`, cursor snapshot in `patter-vt`'s `wide_and_graphemes.rs` |
| `tests/golden-ui` | Golden images of the popups (context menu, search bar, message window, About, Help), written by `crates/patter`'s tests |
| `tests/corpus` | Recorded output of ls, git, vim, nvim, less, tmux (`*.bin`) and the screens they produce (`*.snap`) |
| `design` | `decisions.md` (status, every decision D-n, the reviews), `codebase-guide.md`, `escape-sequences.md`, `multiplexer-plan.md` and `multiplexer-notes.md`, `vttest/` (recorded runs, also through pitter) |
| `docs/manual.md` | The user manual: building, options, configuration, keyboard, mouse and clipboard, fonts, platforms; section 11 is pitter |
| `docs/patter.1`, `docs/pitter.1` | The man pages (`mandoc -T lint` clean) |
| `docs/pitter-themes` | Color themes for `pitter.conf`'s `include` (in the source tree, not in the bundle) |
| `packaging` | `macos/make-app.sh` (`Patter.app` with pitter and the man pages), `macos/Info.plist`, `linux/patter.desktop` |
| `try-me.md` | What Steve checks by hand, by milestone |
| `tf-updates.md` | What patter needs from Turbo Ferret (T-n) and miniquad (M-n) |
| `PLAN.md` | The brief |
| `.github/workflows/ci.yml` | CI on Ubuntu and macOS: the commands below, a minute of fuzzing, the PRIMARY test under Xvfb, the man pages, a Windows check of the platform-independent crates, MSRV |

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
cargo run --release -p patter-render --example bench_frame   # frame builder timings (300x80)
cargo test -p patter-render-metal --test check -- --nocapture   # Metal vs soft renderer, every golden scene (macOS, no window)
cargo test -p pitter                                         # pitter end to end: sessions, splits, windows, mouse, config, selection, find, nesting, copy mode, the socket and signals (real children)
cargo run -p pitter -- -S /tmp/pt/s new -- vim               # pitter by hand on a private socket (mkdir -m 700 /tmp/pt first)
cargo test --release -p pitter --test measure -- --ignored --nocapture --test-threads 1   # throughput, key delay, cost per pane vs tmux
packaging/macos/make-app.sh                                  # target/release/Patter.app with pitter and the man pages
mandoc -T lint -W warning docs/patter.1 docs/pitter.1        # the man pages stay clean
xvfb-run -a -s "-screen 0 1600x1200x24" cargo run -p patter-render-miniquad --example check   # Linux: OpenGL vs soft renderer, every golden scene (a virtual display: no window on screen)
cargo clippy --target x86_64-unknown-linux-gnu -p patter-miniquad -p patter-platform -p patter-render-miniquad -p patter --all-targets -- -D warnings   # from macOS: lint the Linux-only code (the copy of miniquad, mq.rs, the GL renderer)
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
cargo check -p patter-unicode -p patter-vt -p patter-pty -p patter-font -p patter-render --target x86_64-pc-windows-gnu   # CI's Windows check
xvfb-run -a cargo test -p patter-platform -- --nocapture   # Linux: PRIMARY and CLIPBOARD between two clients (skip without a display)
xvfb-run -a -s "-screen 0 1600x1200x24" cargo test -p patter-miniquad -p patter-render-miniquad --no-fail-fast   # Linux: every window and OpenGL test of the copy and the renderer (some forty: the clipboard, keys, focus, GL state; one window per test file)
xvfb-run -a -s "-screen 0 1600x1200x24 -extension GLX" cargo run -p patter-render-miniquad --example check   # Linux: the same check with the window on EGL (an X server without GLX)
xvfb-run -a cargo test -p patter-miniquad --test wake         # Linux: a waiting event loop woken from another thread, idle in between (opens a window: skips without a display)
xvfb-run -a cargo test -p patter-miniquad --test title        # Linux: the title changed while the window is open (needs xwininfo)
xvfb-run -a cargo test -p patter-miniquad --test input        # Linux: focus and the keypad, driven over a second X connection (needs xwininfo)
xvfb-run -a cargo test -p patter-miniquad --test texture      # Linux: a texture made after another was deleted holds its own pixels (a GL context under Xvfb)
cargo +nightly fuzz run advance -- -max_len=4096             # in crates/patter-vt/fuzz; seed corpus/advance from tests/corpus
```

Variables some tests and the program read: `PATTER_BLOCKING=1` or `0` (the
event loop on Linux waits for events and wakes, or draws every vsync; the
default is to wait on X11 and not on Wayland, D-105), `FUZZ_SEED`, `REFLOW_RUNS`,
`CACHE_FUZZ_STEPS`, `MORX_FUZZ_ITER` (longer or repeatable runs of the
tests that name them), `KEY_GAP_MS` (pitter's `measure`).

## Rules

- **Rust:** edition 2024, toolchain pinned in `rust-toolchain.toml` (1.100),
  MSRV 1.96 (D-25: the release from about six months back, moved up as time
  passes unless a feature needs more). `rustfmt.toml`: width 120.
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
  which came without them (D-102): new and changed blocks there get the
  comment, and its review adds the rest. A system call another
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
9. **The ASCII fast path** (`State::print_ascii`) skips segmentation and width
   lookups. Anything it cannot handle (charsets, insert mode, a pending Prepend)
   must fall back to `State::print`.
10. **The window's back buffer is not kept**: every `App::draw` draws the
   whole window (`redraw_last()` when nothing changed). Draws happen after
   events and on wakes, and on X11 only then: its loop waits (D-105), so
   whatever changes the picture without an event (a timer, an animation,
   output) must wake it (`Waker`), or the window shows the old frame until
   the pointer moves. A wake is a byte on a pipe the loop waits on
   (`patter-miniquad`'s `native/wake.rs`); Wayland has it too but still
   draws every vsync by default. macOS wakes through a run-loop source.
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
   sequence: the tail is then typed into the pane's program.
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
