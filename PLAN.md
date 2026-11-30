# Patter: implementation plan for a small, fast GPU terminal

*Plan for Claude Code to implement. Written 2026-11-29, revised 2026-11-30. The name "patter" is confirmed by Steve for now; it appears in crate names, `TERM`, config paths. The recommendations in section 16 were accepted by Steve on 2026-11-29.*

This document is the brief. Read it top to bottom before writing code. Section 15 is the milestone order; each milestone has acceptance criteria that must pass before the next one starts. Section 16 lists the decisions made; they are accepted, and should be copied into `design/decisions.md` at M0.

---

## 0. Goals and non-goals

**Goals**

1. A terminal emulator for Unix-like systems (X11, macOS, Wayland best effort), in Rust, GPU-rendered, that feels instant: no dropped frames while scrolling, minimal key-to-screen latency, zero CPU when idle.
2. Small. Few dependencies, small code base, one window per process, st's attitude to features.
3. Modern-terminal correctness where it matters: full UTF-8, grapheme clusters, wide characters, truecolor, the escape sequences that current software (shells, vim/neovim, tmux, less, htop, fzf, git) actually sends.
4. Consistent cut/copy/paste across platforms (section 10).
5. A clean architecture so that:
   - the terminal emulation core is a library others can use (a headless "shim", a tmux-like multiplexer, a test harness) with no GUI, font or PTY code in it;
   - the renderer is a trait with miniquad as the first backend, replaceable later by a platform-specific one (Metal, a hand-written GL or Vulkan path);
   - platform support is a thin, explicit layer present from day one, so Windows can be added later without restructuring.

**Non-goals (v1)**

- Emulating every terminal ever made. No VT52, no Tektronix, no DECCOLM 132-column switching, no printer controls, no 8-bit C1 control *output*, no national replacement character sets.
- Tabs, splits, multiple windows in one process (st spirit: run another instance, or use tmux or an app built on the core crate).
- Ligatures and complex-script shaping (Arabic, Indic). The design leaves a seam for a shaper (section 8.6) but v1 does not ship one.
- Inline images (sixel, kitty graphics). Deferred; the cell model reserves room for it (section 5.2).
- Windows. Kept in mind in every interface (sections 4 and 9), not implemented.

**What the references are for.** st (`git.suckless.org/st`, files `st.c`, `x.c`, `config.def.h`) is the reference for which escape sequences matter and how simple their handling can be. rterm (`github.com/mechpen/rterm`) shows the same design in Rust (and what not to copy: it is an X11-only port with globals, uses the `vte` crate and fontconfig, and lacks wide-character support). Turbo Ferret (`github.com/sstanfield/turbo-ferret`) is Steve's UI toolkit and is a dependency here, and its repository is also the model for how this project is run: `CLAUDE.md`, `design/` documents, numbered decisions, golden-image tests, a software renderer next to the GPU one. None of these is to be ported; read them as documentation.

---

## 1. Ground rules for the implementer

These go into the repository's `CLAUDE.md` at M0.

- **Rust edition 2024**, a pinned toolchain in `rust-toolchain.toml`, MSRV equal to Turbo Ferret's (1.86 at the time of writing; no let-chains).
- **Dependencies:** as few as possible (section 12 is the complete allowed list). A new runtime dependency needs a written justification in `design/decisions.md` and Steve's agreement. Dev-dependencies (test oracles) are less strict.
- **`unsafe`:** forbidden in `patter-vt`, `patter-unicode`, `patter-font` and `patter-render` (`#![forbid(unsafe_code)]`). Allowed only in `patter-pty` and `patter-platform`, each block with a `// SAFETY:` comment.
- **`no_std`:** `patter-vt` and `patter-unicode` are `#![no_std]` + `alloc` (a shim on an embedded or WASM target is plausible, and it keeps I/O out of the core by construction). `patter-font` and `patter-render` are `no_std` too if it costs nothing; otherwise std is fine.
- **Tests:** every fix comes with a test that fails without it. Anything a user sees gets a screen-snapshot test (core) or a golden image (rendering), and the implementer looks at the image.
- **Every change ends with:** `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, MSRV check, `cargo doc` with `-D warnings`.
- **Documents stay current:** `CLAUDE.md`, `design/codebase-guide.md`, `design/decisions.md` (numbered decisions and deviations from this plan, with dates). When the code departs from this plan, add a numbered entry saying why.
- **Commits:** small, described by what changed and why.

---

## 2. Architecture at a glance

```
                ┌───────────────────────────────────────────────────────────┐
                │  patter (the app binary)                                  │
                │  config · keybindings · input encoding · selection ·      │
                │  clipboard policy · UI popups (turbo-ferret) · main loop  │
                └───┬────────────┬──────────────┬──────────────┬────────────┘
                    │            │              │              │
         ┌──────────▼──┐  ┌──────▼──────┐  ┌────▼─────────┐  ┌─▼───────────────┐
         │ patter-vt   │  │ patter-pty  │  │ patter-render│  │ patter-platform │
         │ parser,     │  │ Unix PTY    │  │ frame builder│  │ window, events, │
         │ screen,     │  │ (ConPTY     │  │ + Renderer   │  │ clipboard, DPI, │
         │ scrollback, │  │  later)     │  │ trait        │  │ wakeups         │
         │ modes       │  └─────────────┘  └──┬────────┬──┘  │ (miniquad impl) │
         └────┬────────┘                      │        │     └─────────────────┘
              │                        ┌──────▼─────┐ ┌▼──────────────────────┐
         ┌────▼────────────┐           │patter-font │ │patter-render-miniquad │
         │ patter-unicode  │◄──────────┤faces, cell │ │(GL 3.3 / GLES3 / Metal│
         │ width, grapheme │           │metrics,    │ │ via miniquad)         │
         │ tables          │           │glyph cache,│ ├───────────────────────┤
         └─────────────────┘           │atlas, box  │ │patter-render-soft     │
                                       │drawing     │ │(CPU, tests/reference) │
                                       └─────┬──────┘ └───────────────────────┘
                                             │
                                       turbo-ferret-ttf (parser + rasterizer)
```

Dependency direction is strictly downward. `patter-vt` knows nothing about fonts, pixels, PTYs or windows. `patter-render` knows about cells and glyphs, not about PTYs or windows. The app crate is the only place where everything meets.

### 2.1 Workspace layout

```
Cargo.toml                    workspace
CLAUDE.md                     brief for coding agents
design/
  decisions.md                numbered decisions, deviations, status
  codebase-guide.md           how the code works, recipes, traps
  escape-sequences.md         the supported-sequence table (section 6), kept current
crates/
  patter-unicode/             no_std; generated width + grapheme tables
  patter-vt/                  no_std; the terminal emulation core
  patter-pty/                 PTY + child process (Unix now, Windows later)
  patter-font/                font loading, fallback, cell metrics, glyph cache, atlas
  patter-render/              frame builder, Renderer trait, shared types
  patter-render-miniquad/     first GPU backend
  patter-render-soft/         CPU backend for golden images and --check
  patter-platform/            Platform trait + miniquad implementation + clipboard
  patter/                     the application
tools/
  ucdgen/                     generates patter-unicode tables from UCD files (not published)
  vtreplay/                   feeds a recorded byte stream to the core, prints/benches (not published)
examples/ (inside crates)     patter-vt: `shim` (headless run-and-dump); patter-pty: `cat-pty`
tests/golden/                 golden PNGs written by patter-render-soft tests
terminfo/patter.terminfo      our terminfo entry
```

---

## 3. The terminal core: `patter-vt`

The heart of the project and the reusable part. `#![no_std]` + `alloc`, no dependencies except `patter-unicode`.

### 3.1 Public API shape

```rust
pub struct Terminal { /* screens, modes, parser, cursor, tabs, palette, ... */ }

impl Terminal {
    pub fn new(size: GridSize, opts: TermOptions) -> Terminal;

    /// Feed bytes from the child. Never blocks, never allocates per byte.
    /// Side effects that leave the terminal go to `host`.
    pub fn advance(&mut self, bytes: &[u8], host: &mut dyn Host);

    pub fn resize(&mut self, size: GridSize);           // reflow: see 3.7

    /// Read access for renderers, shims and tests.
    pub fn screen(&self) -> &Screen;                    // active screen (primary/alt)
    pub fn modes(&self) -> &Modes;                      // what the input encoder needs
    pub fn cursor(&self) -> CursorView;                 // position, shape, visible, blink
    pub fn palette(&self) -> &Palette;                  // 256 + fg/bg/cursor, OSC-modifiable
    pub fn title(&self) -> &str;

    /// Damage since the last call: which rows changed, plus "everything" flags.
    pub fn take_damage(&mut self) -> Damage;

    /// Scrollback viewing (does not change the emulated state).
    pub fn scroll_display(&mut self, delta: ScrollDelta);
    pub fn display_offset(&self) -> usize;

    /// Synchronized output (mode 2026): true while the app asked us to hold frames.
    pub fn is_synchronized(&self) -> bool;
}

/// Everything the core needs from the outside world. All methods have
/// default no-op implementations so a shim implements only what it needs.
pub trait Host {
    fn write_to_pty(&mut self, bytes: &[u8]) {}         // DA, DSR, DECRQM replies...
    fn bell(&mut self) {}
    fn set_title(&mut self, title: &str) {}
    fn set_cwd(&mut self, uri: &str) {}                 // OSC 7
    fn clipboard_store(&mut self, sel: ClipboardKind, data: &[u8]) {}   // OSC 52 set
    fn clipboard_load(&mut self, sel: ClipboardKind) -> Option<Vec<u8>> { None } // OSC 52 query
    fn palette_changed(&mut self) {}
    fn cursor_style_changed(&mut self) {}
    fn mouse_mode_changed(&mut self) {}
    fn report_window_size_px(&mut self) -> Option<(u32, u32)> { None } // CSI 14 t
}
```

Input encoding (keys and mouse to bytes) also lives in `patter-vt`, in a separate module `input`, because it depends only on modes and must be shared by every front end:

```rust
pub fn encode_key(key: Key, mods: Mods, modes: &Modes, out: &mut Vec<u8>);
pub fn encode_mouse(ev: MouseEvent, modes: &Modes, out: &mut Vec<u8>) -> bool;
pub fn encode_paste(text: &str, modes: &Modes, out: &mut Vec<u8>);   // bracketed paste + sanitizing
pub fn encode_focus(focused: bool, modes: &Modes, out: &mut Vec<u8>);
```

`Key` is the core's own enum (named keys plus `Char(char)`), so the core does not depend on miniquad's key codes. The app maps platform keys to it.

### 3.2 Parser

Hand-rolled, table-driven state machine following Paul Williams' DEC parser diagram (`vt100.net/emu/dec_ansi_parser`), the same model the `vte` crate implements. We write our own because it is ~500 lines, we need control over UTF-8 handling, string (OSC/DCS) length limits and colon sub-parameters, and it avoids a dependency. The `vte` crate is a dev-dependency used as a differential oracle (section 13.2).

Details that matter:

- **UTF-8 decoding is part of the ground state.** Bytes ≥ 0x80 in ground state are UTF-8, decoded incrementally across `advance` calls. Invalid sequences produce U+FFFD (one per maximal invalid subpart, as the Unicode standard recommends). 8-bit C1 controls (0x80–0x9F as raw bytes) are *not* interpreted as controls, since in a UTF-8 terminal they are continuation bytes. This matches st's default.
- **ASCII fast path.** In ground state, scan for the longest run of printable ASCII (0x20–0x7E) and hand the whole run to the screen in one call. Most terminal traffic is this, and it is where throughput comes from. A similar path for valid multi-byte UTF-8 runs is a later optimization.
- **Parameters:** up to 32 parameters, each with up to 8 colon-separated sub-parameters (needed for `38:2::r:g:b`, `4:3`, `58:5:n`). Values saturate at 65535. Excess parameters are ignored, not an error.
- **Strings (OSC, DCS, APC, PM, SOS):** collected into a buffer with a hard limit (default 1 MiB for OSC 52, 4 KiB for others; configurable). Over the limit, the string is dropped. Terminated by BEL or ST (`ESC \`). APC/PM/SOS are consumed and ignored.
- **CAN/SUB abort sequences, ESC restarts them**, per the diagram.

### 3.3 Grid and cells

```rust
#[repr(C)]
pub struct Cell {            // 16 bytes; keep it there (static assert)
    pub ch: CellChar,        // u32: a char, or a handle to a multi-codepoint grapheme
    pub fg: Color,           // u32: tag (default / palette index / rgb) + payload
    pub bg: Color,           // u32
    pub attrs: Attrs,        // u16 bit flags: bold, dim, italic, underline style (3 bits),
                             // blink, inverse, hidden, strike, overline, wide, wide_spacer,
                             // wrap (on last cell of a soft-wrapped row)
    pub extra: u16,          // index into a per-screen side table: underline color,
                             // hyperlink id (OSC 8); 0 = none
}
```

- **Rows** are `Vec<Cell>` plus per-row metadata: `wrapped: bool` (soft wrap, needed for reflow, selection and copy), `seq: u32` (bumped on every change, used by the renderer's row cache), and a stable `RowId: u64` assigned when the row is created (survives scrolling; the renderer caches by it).
- **Screen** holds the visible rows in a ring buffer (scrolling the full screen is an index rotation, not a memmove), the scroll region, cursor, saved cursor, tab stops, charset state.
- **Scrollback** is a separate ring buffer of rows with a configurable limit (default 10,000 lines; 0 disables). Rows that scroll off the top of the primary screen move into it; the alternate screen has no scrollback (like xterm and st). Trailing default cells are trimmed when a row enters scrollback to save memory.
- **Wide characters** occupy two cells: the first carries the char and `wide`, the second is a `wide_spacer`. Every operation that can split a pair (overwrite either half, insert/delete chars, erase, cursor motion followed by print) must clear both halves. This is the area where terminals get bugs; give it dedicated tests (section 13.1). A wide char printed in the last column wraps first (if autowrap is on) or is not printed.
- **Grapheme storage:** a cell whose cluster is a single code point stores the char directly. A multi-code-point cluster (base + combining marks, ZWJ emoji, flags, VS16 sequences) is interned in a per-screen `GraphemeStore` (a `Vec<String>`-like arena with a free list and reference counts per row). `CellChar` uses the top bit to distinguish. Rows release their handles when cleared or dropped from scrollback.

### 3.4 Unicode handling (grapheme clusters and width)

Implemented with tables from `patter-unicode` (section 7). The rules:

1. Every printed code point goes through grapheme segmentation (UAX #29 extended grapheme clusters). The core keeps "the last cell written and its cluster state"; if the new code point continues the cluster (combining mark, ZWJ continuation, variation selector, regional-indicator pair, Hangul jamo sequence, emoji modifier), it is appended to that cell instead of advancing the cursor.
2. **Width of a cluster**, two policies:
   - **Default (compatible):** width is the `wcwidth`-style width of the first code point (0, 1 or 2), with the single exception that an emoji presentation sequence (base + VS16, U+FE0F) is width 2. This is what shells, readline and most programs assume today, so cursors line up.
   - **Mode 2027 (grapheme cluster mode)**, set by the application with `CSI ? 2027 h`: width comes from the whole cluster (any emoji presentation in the cluster, regional-indicator pairs, etc. make it 2). Report support via DECRQM. This is the emerging convention (Contour's proposal, implemented by foot, WezTerm, Ghostty, and others).
3. **Zero-width code points that do not attach** (a combining mark at the start of a line, U+200B) are dropped, not given a cell.
4. **East Asian Ambiguous** width defaults to 1, configurable to 2.
5. Unicode version is pinned by the generated tables and recorded in `design/decisions.md`. Upgrading is running `tools/ucdgen` against new UCD files.

### 3.5 Damage tracking

The core tracks what changed so the renderer can do minimal work:

```rust
pub struct Damage {
    pub all: bool,                 // resize, screen switch, palette change, reverse video, display offset change
    pub rows: BitSet,              // visible row indices touched since last take
    pub cursor: bool,              // cursor moved, changed shape or visibility
}
```

Each row also carries `seq`, so a consumer that missed a `take_damage` (or a second consumer such as a multiplexer) can still detect changes by comparing sequence numbers. Scrolling marks rows by their stable `RowId`, so the renderer can reuse cached row geometry after a scroll (section 8.4).

### 3.6 Modes

A plain struct of booleans and small enums (`Modes`), public read-only. Contains DECCKM, DECKPAM, DECAWM, DECOM, IRM, LNM, DECTCEM, reverse video, alt screen, mouse tracking mode and encoding, focus reporting, bracketed paste, synchronized output, grapheme cluster mode, kitty keyboard flags (later, section 6.4).

### 3.7 Resize and reflow

- **v1 (M1):** st behaviour: truncate or pad columns, keep the cursor row on screen by pushing rows into scrollback when shrinking height.
- **M8:** reflow of the primary screen and scrollback on width change, using the `wrapped` flag: join soft-wrapped rows into logical lines, re-wrap to the new width, keep the cursor at the same logical position. Wide chars never split across rows. The alternate screen is not reflowed (full-screen apps redraw on SIGWINCH). The data model supports this from M1 (the `wrapped` flag is set from the start), so it is purely additive.

### 3.8 Performance targets for the core (measured by `tools/vtreplay --bench`)

- ≥ 500 MB/s for plain ASCII text with newlines into an 80×24 screen with scrollback (release build, a modern laptop).
- ≥ 100 MB/s for SGR-heavy output (recorded `ls --color`, `htop`, a vim session).
- No allocation per byte or per cell in steady state (verify with a counting allocator in a test).

---

## 4. PTY and child process: `patter-pty`

```rust
pub struct PtyConfig { pub program: String, pub args: Vec<String>, pub env: Vec<(String, String)>,
                       pub cwd: Option<PathBuf>, pub size: WinSize }
pub struct WinSize { pub cols: u16, pub rows: u16, pub px_w: u16, pub px_h: u16 }

pub struct Pty { /* master fd, child pid */ }
impl Pty {
    pub fn spawn(cfg: &PtyConfig) -> io::Result<Pty>;
    pub fn reader(&self) -> io::Result<PtyReader>;     // impl Read, for the reader thread
    pub fn writer(&self) -> io::Result<PtyWriter>;     // impl Write
    pub fn resize(&self, size: WinSize) -> io::Result<()>;
    pub fn child_exited(&self) -> Option<ExitStatus>;  // non-blocking
    pub fn has_foreground_process(&self) -> bool;      // tcgetpgrp != child pid: for "close window?" prompt
    pub fn foreground_cwd(&self) -> Option<PathBuf>;   // best effort, platform-specific
}
```

**Unix implementation** (only `libc`):

1. `posix_openpt(O_RDWR | O_NOCTTY | O_CLOEXEC)`, `grantpt`, `unlockpt`, `ptsname_r` (Linux) / `ptsname` under a lock (macOS).
2. `fork()`. In the child: `setsid()`, open the slave (becomes the controlling terminal; `ioctl(TIOCSCTTY)` for portability), `dup2` to 0/1/2, close everything else, reset signal dispositions and the signal mask, set `TERM`, `COLORTERM=truecolor`, `TERM_PROGRAM=patter`, `TERM_PROGRAM_VERSION`, unset `LINES`/`COLUMNS`, `chdir`, `execvp`. Prepare all `CString`s before `fork` (no allocation between `fork` and `exec`).
3. Initial size via `TIOCSWINSZ` before exec.
4. Shell choice: config, else `$SHELL`, else the passwd entry (`getpwuid_r`), else `/bin/sh`. Launch it as a login shell on macOS (convention there: `argv[0] = "-zsh"`), not on Linux (st behaviour).
5. Child exit: a `SIGCHLD` handler is avoided (signals and threads mix badly). The reader thread sees EOF/`EIO` on the master when the child side closes; then `waitpid(pid, WNOHANG)`. The app closes the window when the shell exits; a `--hold` option keeps it open showing the exit status (st lacks this, but it is a tiny feature).
6. On drop: close the master (the child receives SIGHUP), `waitpid` in the background.

**Windows (future):** the same interface over ConPTY (`CreatePseudoConsole`, pipes). The trait boundary is `Read`/`Write`/`resize`, which ConPTY supports. Nothing in the Unix code may leak into the public API (no `RawFd` in signatures; expose `AsRawFd` only behind `cfg(unix)`).

**Example:** `cargo run -p patter-pty --example cat-pty -- ls --color` prints raw bytes, proving the PTY works without a window.

---

## 5. Threads, event loop and data flow

### 5.1 Threads

```
 main thread (owned by miniquad)            PTY reader thread
 ───────────────────────────────            ─────────────────
 window events ──► input encoder ──┐        loop {
                                   │          n = read(master, buf[64 KiB])   // blocks
      write(master) ◄──────────────┘          lock(term)
                                              term.advance(buf[..n], host)    // budgeted
 on update/draw:                              unlock(term)
   lock(term) ─ snapshot damage ─ unlock      wake.schedule()                 // miniquad::schedule_update
   frame builder ─► renderer                }
```

- **Terminal state** sits in `Arc<Mutex<TermState>>` (std `Mutex`; contention is two threads and short holds, so no extra crate).
- **The reader thread parses.** It reads up to 64 KiB, locks, parses, unlocks. To keep the UI responsive under a flood (`cat` of a huge file), it parses at most ~1 MiB or ~2 ms per lock hold, then releases and yields, so the main thread can grab the lock for a frame.
- **Writes** to the PTY happen on the main thread for key input (small, effectively never blocks), and replies generated inside `advance` (DA, DSR) are queued in the `Host` and flushed by the reader thread after unlocking. A large paste goes through a small writer thread or non-blocking writes with a queue, because a child that is not reading would otherwise block the UI (bracketed pastes of megabytes are real).
- **Wakeups:** `patter-platform` exposes a `Waker` (thread-safe, cloneable) that the reader thread calls. On miniquad it is `window::schedule_update()` with `conf.platform.blocking_event_loop = true`.

### 5.2 Frame pacing

- **Idle is zero CPU:** blocking event loop; nothing redraws without damage, input, a timer or a UI animation.
- **Render on damage, at most once per display refresh:** vsync on (`swap_interval = 1`). When the reader thread produces damage faster than the display, frames coalesce naturally: the main thread takes all damage accumulated since the last frame.
- **Input latency:** a key press writes to the PTY immediately (not at the next frame). The echo wakes the main thread through the waker. No artificial delays (st's `minlatency`/`maxlatency` heuristic is not needed with vsync and a parser thread, but keep a config knob `max_frame_hold_ms`, default 0, in case some workload tears visibly).
- **Synchronized output (mode 2026):** while set, the main thread does not render terminal damage (UI still renders). A 150 ms timeout releases it in case the app dies mid-update.
- **Timers:** cursor blink (default off, st style; when on, 500 ms), visual bell, synchronized-output timeout, and Turbo Ferret's `next_wake_time()`. A single timer thread sleeps until the earliest deadline and calls the waker. Blink only redraws the cursor cell.
- **Unfocused or minimized windows:** stop the blink timer; when minimized, skip rendering entirely and mark full damage for when it is restored.

---

## 6. Escape sequence scope

The supported set is st's, plus the handful of things modern software relies on that st lacks or added late. Every row below becomes a line in `design/escape-sequences.md` with its test. Anything not listed is parsed and ignored (never printed as garbage), and the ignore is counted in a debug counter so we can find out what real programs send.

### 6.1 C0 and ESC

| Sequence | Action |
|---|---|
| BEL, BS, HT, LF, VT, FF, CR | Standard. VT and FF act as LF. LNM affects LF. |
| SO / SI | Switch G1 / G0. |
| ENQ, NUL, XON, XOFF | Ignored. |
| `ESC 7` / `ESC 8` | DECSC / DECRC (cursor, attributes, charset, origin mode, wrap-pending). |
| `ESC D`, `ESC E`, `ESC M` | IND, NEL, RI (respect scroll region). |
| `ESC H` | HTS. |
| `ESC c` | RIS: full reset. |
| `ESC =` / `ESC >` | DECKPAM / DECKPNM. |
| `ESC ( 0`, `ESC ( B` (and `)` for G1) | DEC Special Graphics (line drawing) and ASCII. **Only these two charsets.** |
| `ESC # 8` | DECALN (screen alignment test; trivial, used by vttest). |
| `ESC \` | ST. |

### 6.2 CSI

| Final | Name | Notes |
|---|---|---|
| `@` `P` `X` | ICH, DCH, ECH | Wide-char aware. |
| `A` `B` `C` `D` `E` `F` `G` `H` `f` `d` `` ` `` `a` `e` | Cursor motion | CUU, CUD, CUF, CUB, CNL, CPL, CHA, CUP, HVP, VPA, HPA, HPR, VPR. |
| `I` `Z` | CHT, CBT | |
| `J` `K` | ED (0,1,2,3), EL (0,1,2) | ED 3 clears scrollback. DECSED/DECSEL (`?J`, `?K`) treated as ED/EL (no protected attribute). |
| `L` `M` | IL, DL | Inside the scroll region only. |
| `S` `T` | SU, SD | |
| `b` | REP | |
| `c`, `> c` | DA1, DA2 | DA1 answers `CSI ? 62 ; 22 c` (VT220-level, ANSI color). DA2 answers `CSI > 1 ; <version> ; 0 c`. |
| `g` | TBC | |
| `h` `l` | SM / RM | IRM (4), LNM (20). |
| `? h` `? l` | DECSET / DECRST | See 6.3. |
| `m` | SGR | See 6.5. |
| `n` | DSR | 5 (status), 6 (CPR); `? 6` (DECXCPR). |
| `$ p` / `? $ p` | DECRQM | Report every mode in 6.3 as set/reset/permanently-reset. Apps probe 2026/2027 this way. |
| `r` | DECSTBM | |
| `s` / `u` | SCOSC / SCORC | (When DECLRMM is not supported, `s` is always SCOSC.) |
| `t` | XTWINOPS, subset | 14 (report px size), 18 (report cells), 22/23 (title push/pop). **No window move/resize/iconify** (an app must not move my window). |
| `SP q` | DECSCUSR | Block, underline, bar; blinking/steady. |
| `> q` | XTVERSION | Answers `DCS > | patter <version> ST`. |
| `! p` | DECSTR | Soft reset. |
| `> u`, `< u`, `= u`, `? u` | Kitty keyboard protocol | **M9**, see 6.4. Until then parsed and ignored, `? u` gets no reply (apps then fall back). |

### 6.3 DEC private modes (`CSI ? n h/l`)

| Mode | Meaning |
|---|---|
| 1 | DECCKM (application cursor keys) |
| 5 | DECSCNM (reverse video) |
| 6 | DECOM (origin) |
| 7 | DECAWM (autowrap) |
| 12 | Cursor blink (honoured only if blinking is enabled in config) |
| 25 | DECTCEM (cursor visible) |
| 47, 1047, 1048, 1049 | Alternate screen and cursor save, xterm semantics (1049 is the one that matters) |
| 1000, 1002, 1003 | Mouse: press/release, button-motion, any-motion |
| 1004 | Focus in/out reporting |
| 1006 | SGR mouse encoding (the only encoding besides legacy X10 for compatibility) |
| 1016 | SGR-pixels mouse encoding (cheap to add, used by a few modern apps) |
| 2004 | Bracketed paste |
| 2026 | Synchronized output |
| 2027 | Grapheme cluster mode (section 3.4) |
| 9, 1001, 1005, 1015 | **Not supported**: X10-only, highlight tracking, UTF-8 and urxvt mouse encodings. (st also refuses 1001/1005/1015.) DECRQM reports them as permanently reset. |

### 6.4 Keyboard encoding

- Legacy xterm encoding as st's `config.def.h` key table does it: cursor and keypad keys depending on DECCKM/DECKPAM, `CSI 1;mod X` for modified cursor keys, `CSI n;mod ~` for editing and function keys F1–F12 (F13+ optional), Ctrl+letter to C0, Ctrl+Space/@ to NUL, Ctrl+[\]^_ mapping, Alt as ESC-prefix (meta sends escape), Backspace sends DEL (0x7f), Shift+Tab sends `CSI Z`.
- **macOS:** Option is a compose key by default (types `é`, `å` etc., what Mac users expect); config `macos_option_as_alt = left | right | both | none`. Cmd never reaches the PTY; it is for app shortcuts.
- **Kitty keyboard protocol** (progressive enhancement, `CSI > flags u`) at M9: at least flags 1 (disambiguate) and 8 (report all keys as escape codes). neovim, helix, fish and others use it when present; it resolves Ctrl+I vs Tab, etc. It is the one "big" protocol worth adding because it is now the de facto standard for modern TUIs.
- `modifyOtherKeys` (xterm): not supported (kitty protocol supersedes it).

### 6.5 SGR

0 reset; 1 bold; 2 dim; 3 italic; 4 underline (with sub-params `4:0`–`4:5`: none, single, double, curly, dotted, dashed); 5/6 blink (rendered as blink only if enabled, else ignored); 7 inverse; 8 hidden; 9 strike; 21 double underline; 22, 23, 24, 25, 27, 28, 29 resets; 30–37, 40–47, 90–97, 100–107; 38/48/58 with `5;n` and `2;r;g;b`, both semicolon and colon forms (`38:2::r:g:b` and `38:2:r:g:b`); 39, 49, 59 defaults; 53/55 overline. Bold does not brighten colors by default (config `bold_is_bright`, default false: modern apps use explicit bright colors).

### 6.6 OSC

| OSC | Action |
|---|---|
| 0, 1, 2 | Title (icon name ignored). Also `ESC k ... ST` (st/screen old style). |
| 4, 104 | Set/query/reset palette entries (query answers in `rgb:rrrr/gggg/bbbb`). |
| 10, 11, 12, 110, 111, 112 | Default fg/bg/cursor color set/query/reset. (Queries matter: vim/neovim and many tools detect dark/light backgrounds with OSC 11.) |
| 7 | Current working directory (`file://host/path`); used for "new window here". |
| 8 | Hyperlinks: stored per cell via the `extra` side table; Cmd/Ctrl+click opens (section 11.4). |
| 52 | Clipboard: set allowed by default, **query disabled by default** (security: a remote host could read your clipboard). See section 10. |
| 133 | Shell integration marks (prompt start/end, command start/end): recorded on rows for "jump to previous prompt" and "select command output". Cheap; M9. |
| 9, 777 | Desktop notifications: ignored in v1. |

### 6.7 DCS

- `DCS $ q ... ST` (DECRQSS): answer for `m` (SGR), `r` (DECSTBM), `SP q` (DECSCUSR); invalid otherwise. Some apps use it to probe.
- `DCS + q ... ST` (XTGETTCAP): answer `TN` (terminal name), `Co`/`colors` (256), `RGB`. Others: "not found". (Neovim and kitty-aware tools use it.)
- Everything else (sixel, ReGIS, DECUDK): consumed and ignored.

### 6.8 TERM and terminfo

Ship `terminfo/patter.terminfo` (based on xterm-256color minus what we do not support, plus `Tc`/`RGB`, `Smulx` (styled underlines), `Setulc`, `Ss`/`Se` (cursor shape), `Sync`, `BE`/`BD`/`PS`/`PE` (bracketed paste), `fsl`/`tsl`). The app sets `TERM=patter` if `tic` finds it installed (check `~/.terminfo`, `/usr/share/terminfo`, the paths in `$TERMINFO_DIRS`), else `TERM=xterm-256color` so SSH to hosts without our entry still works. `patter --install-terminfo` runs `tic -x` on the bundled file into `~/.terminfo`. See decision D-5.

---

## 7. Unicode tables: `patter-unicode` and `tools/ucdgen`

Turbo Ferret's approach (own implementation, a dependency only as a test oracle) applied to Unicode:

- `tools/ucdgen` reads `UnicodeData.txt`, `EastAsianWidth.txt`, `emoji-data.txt`, `GraphemeBreakProperty.txt`, `DerivedCoreProperties.txt` (for `InCB` of UAX #29 rule GB9c) from a pinned Unicode version (16.0 or later; record it) and emits Rust source with compact two-level lookup tables: `width(cp) -> {0,1,2,ambiguous}`, `grapheme_break_property(cp)`, `is_extended_pictographic(cp)`, `emoji_presentation(cp)`, `incb(cp)`. The generated file is checked in; the downloaded UCD files are not (the tool documents the URLs and verifies SHA-256s).
- `patter-unicode` (`no_std`, no deps) exposes the lookups plus an incremental `GraphemeSegmenter` (feed code points, it says "continues the cluster" or "starts a new one") implementing UAX #29 extended grapheme cluster rules, including GB9c (Indic conjunct breaks) and GB11 (ZWJ emoji) and GB12/13 (regional indicator pairs).
- Width rules mirror `wcwidth` as glibc/musl and the `unicode-width` crate apply them for terminals: C0/C1 and most format characters are 0 (excluding soft hyphen, which is 1), combining marks (Mn, Me) and Hangul medial/final jamo are 0, East Asian Wide/Fullwidth are 2, `Emoji_Presentation=Yes` is 2, everything else 1.
- **Tests:** the official `GraphemeBreakTest.txt` must pass 100% (checked in as test data), and widths are compared against `unicode-width` (dev-dependency) for every code point; any intentional difference is listed in the test with a reason.

Table size target: under 40 KB total.

---

## 8. Fonts and glyphs: `patter-font`

This is the area with the most real tradeoffs. Summary of the decision: **start from Turbo Ferret's TrueType parser and rasterizer (`turbo-ferret-ttf`), use it at the glyph-index level (not through Turbo Ferret's `char`-based `FontBackend`), and add the terminal-specific layer on top: cell metrics, a face set (regular/bold/italic/bold-italic), a fallback chain, a glyph cache keyed by glyph id, procedural box drawing, and later color emoji.** No FreeType, no HarfBuzz, no fontconfig in v1.

### 8.1 What `turbo-ferret-ttf` gives us, and what it does not

Read from its source (`crates/turbo-ferret-ttf/src/{font.rs,raster.rs,lib.rs}`):

- `Font::parse(Vec<u8>)`, `glyph_index(char) -> Option<u16>` (cmap formats 0, 4, 6, 12), `advance_width(glyph)`, `glyph_bounds(glyph)`, `outline(glyph, &mut dyn OutlineSink)` (quadratic Béziers in font units), `ascent/descent/line_gap/units_per_em`, and `data()` for the raw bytes.
- `Raster`: an anti-aliased coverage rasterizer (`move_to/line_to/quad_to/close`, `coverage() -> Vec<u8>`), tested against `fontdue` and 16× supersampling.
- **Not supported:** CFF outlines (`.otf` with PostScript outlines), hinting, kerning, shaping (GSUB/GPOS), variable-font axes, color glyphs, the `name` table, the OS/2 table.

For a terminal this is mostly fine:

- **Monospace terminals need no kerning or shaping** for Latin, Greek, Cyrillic, CJK, symbols. Every glyph is placed at its cell origin.
- **No hinting:** acceptable on HiDPI (all Macs, most new laptops); on 1× displays text is slightly softer than FreeType's hinted output. Mitigations, in order: snap the baseline and cell size to whole pixels; apply a gamma/contrast curve to coverage (config `font_gamma`, default ~1.4 on light-on-dark, tuned by eye with golden images); optional "stem darkening" (slight outline emboldening at small sizes). If this proves not good enough on Steve's X11 box, the fallback plan is D-3 (optional FreeType backend behind a feature), not hinting from scratch.
- **CFF/OTF fonts are refused.** Most popular coding fonts ship TTF builds (JetBrains Mono, Fira Code, Cascadia Code, Source Code Pro has TTF, DejaVu Sans Mono, Iosevka TTF, Noto Sans Mono). The config error message must say so. Adding a CFF charstring interpreter (Type 2, cubic → split into quadratics or extend `Raster` with `cubic_to`) is a contained later task (~600 lines) and belongs upstream in `turbo-ferret-ttf`.

Things we add in `patter-font` without changing Turbo Ferret, by parsing extra tables from `Font::data()`: `OS/2` (`xAvgCharWidth`, `sTypoAscender/Descender/LineGap`, `usWinAscent/Descent`, `fsSelection` for USE_TYPO_METRICS), `post` (underline position/thickness, `isFixedPitch`), `name` (family/subfamily, for discovery). Each is ~50–100 lines. If Steve prefers, they move upstream into `turbo-ferret-ttf` later (decision T-2).

### 8.2 Cell metrics

- Cell width = advance of `'0'` (or the max advance of ASCII 0x20–0x7E if the font is not fixed pitch), at the pixel size, **rounded to whole pixels** (config `cell_width_adjust` ±px).
- Cell height = ascent + descent + line gap (typo metrics if `USE_TYPO_METRICS`, else hhea), rounded up; config `line_height` multiplier (default 1.0).
- Baseline = round(ascent) from the top of the cell (plus half of any extra line height).
- Underline position/thickness from `post`, strikeout from `OS/2`, both snapped to pixels with a minimum thickness of 1 px (scaled by DPI).
- Pixel size = `font_size_pt × dpi_scale × 96/72` (on macOS, points map to 2× pixels on Retina via miniquad's `dpi_scale()`). Changing font size (Ctrl/Cmd +/−/0) or moving to a monitor with another scale recomputes metrics, clears the glyph cache and resizes the grid.

### 8.3 Faces, fallback, discovery

- **Face set:** regular, bold, italic, bold italic, each a font file (path or family name). Missing bold → synthetic bold (draw the outline with a slight embolden: offset contours, or render twice at +1 px for small sizes; pick one and test). Missing italic → synthetic oblique (shear the outline by ~12° in the outline sink; trivial since we feed `Raster` ourselves).
- **Fallback chain:** an ordered list from config (e.g. `["Noto Sans Mono CJK", "Symbols Nerd Font", "Noto Color Emoji"]`), plus a small built-in default list per platform (macOS: `/System/Library/Fonts/Menlo.ttc`, `Apple Color Emoji` (sbix); skip CFF-only system fonts such as PingFang until CFF is supported. Linux: DejaVu Sans Mono, Noto families if present). For each code point the first face with a glyph wins; the result (`char → (face, glyph id)`) is cached in a hash map. Multi-code-point clusters use the face of the base character for every code point if possible, else per-code-point.
- **Glyphs wider than one cell** (a fallback CJK glyph is two cells wide by the width table; a symbol from a fallback font may overflow): scale down to fit the cell span (config: `fit` vs `overflow`, default fit for non-wide symbols, never upscale).
- **Discovery without fontconfig:** a family name is resolved by scanning standard font directories (Linux: `$XDG_DATA_HOME/fonts`, `~/.fonts`, `/usr/share/fonts`, `/usr/local/share/fonts`; macOS: `~/Library/Fonts`, `/Library/Fonts`, `/System/Library/Fonts`, `/System/Library/Fonts/Supplemental`), reading only the `name` table of each `.ttf/.ttc`. Results cached in `$XDG_CACHE_HOME/patter/fonts.idx` (path, mtime, family, subfamily, weight, italic, fixed pitch), rebuilt when a directory mtime changes. A path in config always works and skips the scan. This is ~300 lines and removes the largest native dependency rterm/st carry. Optional `fontconfig` feature later if Linux users ask (decision D-4).
- **Bundled font:** none by default (keeps the binary small and avoids licence notices). If no configured or default font is found, fail with a clear message listing what was tried. (Alternative: embed DejaVu Sans Mono under its licence, as Turbo Ferret embeds DejaVu Sans; decision D-6.)

### 8.4 Glyph cache and atlas

- **Key:** `(face_id, glyph_id, style flags (synthetic bold/oblique), cell span)` → atlas slot + bearing offsets. Grapheme clusters with combining marks get a composite key (the cluster handle's content hash) and are rasterized as one image: base glyph plus each mark's glyph drawn at the same origin (marks in monospace fonts are designed with negative-bearing/zero-advance for that). Without GPOS this is approximate for stacked marks; it is correct for the common single-mark case (é as e + U+0301). Document the limitation.
- **Atlas:** a single-channel (R8) texture for coverage, 2048×2048 to start, growing to 4096 or a second page when full; plus an RGBA8 atlas for color glyphs (emoji). Shelf packing (rows of similar height); glyph heights in a terminal are nearly uniform, so a simple shelf allocator beats anything clever. Turbo Ferret's `render::atlas` (shelf + first-fit space allocator, CPU-side copy, dirty upload, renderer-lost handling) is the model; reuse it directly if its RGBA8-only, `Renderer`-coupled API can be used, else write a ~200-line R8 version on the same principle (likely, since it uploads RGBA8 through Turbo Ferret's renderer).
- **Eviction:** when all pages are full, clear the atlas and re-rasterize on demand (LRU per glyph is not worth the complexity; a terminal's working set is a few hundred glyphs). Count evictions in stats.
- **Pre-warm:** rasterize printable ASCII for the four styles at startup (on the main thread, ~400 glyphs, a few ms).
- **Rasterize off the main thread?** Not in v1. Measure first; uncached glyphs appear rarely after warm-up.

### 8.5 Box drawing, block elements, powerline

U+2500–U+259F (box drawing and blocks), U+2800–U+28FF (braille), and the Powerline symbols U+E0B0–U+E0B3 are **drawn procedurally** into atlas slots sized exactly to the cell, not taken from the font. Font versions never line up across cells and leave gaps; every serious terminal does this. ~400 lines with a table of segment descriptions (light/heavy/double lines, arcs as quarter circles, diagonal lines, shades as alpha, sextants/octants later). Golden-image tested.

### 8.6 Shaping and ligatures: the seam, not the feature

The renderer consumes `(cell position, glyph key)` pairs produced by a `GlyphResolver` in `patter-font`. v1 resolves per cell. A future shaper (own minimal GSUB `liga`/`calt` for ligature fonts, or HarfBuzz behind a feature) would operate on runs of same-style cells in a row and return the same pairs (with multi-cell glyphs). Nothing else changes. Do not build it in v1.

### 8.7 Color emoji (M7)

`turbo-ferret-ttf` has no color glyph support. Options, in order of value per line of code:

1. **`sbix` (Apple Color Emoji) and `CBDT/CBLC` (Noto Color Emoji)** are embedded PNGs at fixed sizes. Turbo Ferret's core has a hand-rolled PNG decoder (`png` feature). Parse the tables (~200 lines), decode the PNG, scale to the cell span (box filter), premultiply, put in the RGBA atlas. Covers macOS and most Linux distributions.
2. **COLRv0** (layered vector glyphs, e.g. Twemoji-COLR): render each layer with `Raster` and a palette color. ~150 lines. Do if cheap after 1.
3. COLRv1 and SVG: no.

If no color font is available, emoji render as monochrome outlines from whatever fallback has them, or as the replacement box.

---

## 9. Platform layer: `patter-platform`

Thin by design. One trait the app talks to, one implementation per windowing backend. v1 has exactly one implementation, on miniquad, which serves X11, Wayland and macOS.

```rust
pub trait Platform {
    fn dpi_scale(&self) -> f32;
    fn framebuffer_size(&self) -> (u32, u32);
    fn set_title(&mut self, title: &str);
    fn set_cursor_icon(&mut self, icon: CursorIcon);      // text I-beam, pointer (hyperlink), default
    fn set_ime_position(&mut self, x: i32, y: i32);
    fn request_quit(&mut self);
    fn waker(&self) -> Waker;                              // Send + Sync + Clone
    fn clipboard(&mut self) -> &mut dyn Clipboard;         // section 10
    fn open_url(&mut self, url: &str);                     // xdg-open / open
}

/// Events the app receives (translated from miniquad's EventHandler callbacks).
pub enum PlatformEvent { Resize, ScaleChanged, Key{..}, Char{..}, MouseDown{..}, MouseUp{..},
                         MouseMove{..}, Wheel{..}, Focus(bool), Minimized(bool), Quit, Wake }
```

The miniquad implementation owns the `miniquad::EventHandler` and forwards to an `App` trait that the binary implements; the app never imports miniquad except inside `patter-render-miniquad` (which needs the rendering context). This keeps a future native backend (own X11 via `libX11`+`xkbcommon`, own Cocoa, Win32) a drop-in replacement for one crate.

### 9.1 miniquad specifics to handle (read from miniquad 0.4.11 sources and Turbo Ferret's adapter)

- **Linux backend selection:** `conf.platform.linux_backend = X11WithWaylandFallback` by default (X11 is Steve's daily driver; Wayland when no X server). Config/env override `PATTER_BACKEND=wayland|x11`.
- **Blocking loop:** `blocking_event_loop = true`, `schedule_update()` from the reader/timer threads.
- **HiDPI:** `high_dpi = true`; coordinates are framebuffer pixels on every platform (Turbo Ferret's input adapter documents this).
- **Keys:** Ctrl/Cmd + key produce no usable `char_event`, so control codes are computed from `KeyCode` (Turbo Ferret's `key_char` shows the mapping). On macOS no key-up arrives for keys released while Cmd is held, and Alt/Option types text on non-Linux platforms (Turbo Ferret's `KeyQuirks`). Reuse or copy that knowledge; write the terminal key mapping as a table (`Key × Mods → bytes`) in `patter-vt::input`.
- **IME:** miniquad has `set_ime_position`/`set_ime_enabled` on X11 and macOS; there is no preedit (composition) text event. So CJK input methods that commit text work; inline preedit display does not. Record as a known limitation; fixing it means extending miniquad or a native backend.
- **Clipboard:** miniquad has CLIPBOARD on X11 and Wayland, but **no PRIMARY selection**, and **its macOS clipboard is a stub** (Turbo Ferret's `turbo-ferret-miniquad/src/clipboard.rs` works around it with `pbcopy`/`pbpaste`). Section 10 handles both.
- **Metal vs GL on macOS:** start with OpenGL (simplest, one shader dialect besides GLES); switch the default to Metal once the MSL shader passes the `--check` comparison (Turbo Ferret's painter example does this, and its renderer documents Metal quirks: draws must start at index 0, a buffer may be updated at most ~30 times per frame).
- **Window close:** intercept quit; if the PTY has a foreground process other than the shell, show a Turbo Ferret confirmation popup (config `confirm_close = auto|always|never`).

### 9.2 Windows later

Windows needs: ConPTY in `patter-pty`, the same `Platform` impl (miniquad supports Windows), Win32 clipboard (miniquad has it), and key encoding for Windows' different `char_event` behaviour (`KeyQuirks`). The likely product shape there is different (an app with a built-in shell, possibly launching WSL), which is fine: the core and renderer do not care. Keep `cfg(windows)` stubs compiling in CI from M0 (`cargo check --target x86_64-pc-windows-gnu` for the crates that should build there: vt, unicode, font, render) so nothing Unix-only leaks into shared crates.

---

## 10. Cut, copy and paste (consistent across platforms)

Steve asked for this to be consistent everywhere. The principle: **one internal model, the same default gestures on every platform (adjusted only for the platform's primary modifier), and platform extras that are opt-in and degrade to the same behaviour when unavailable.**

### 10.1 Model

```rust
pub enum ClipboardKind { Clipboard, Primary }
pub trait Clipboard {
    fn set(&mut self, kind: ClipboardKind, text: &str);
    fn get(&mut self, kind: ClipboardKind) -> Option<String>;
    fn has_primary(&self) -> bool;     // true only where the OS really has one (X11, Wayland w/ protocol)
}
```

- The implementation always also keeps the last text set for each kind **in memory**, so copy then paste inside the terminal works even when the system clipboard is unreachable (Turbo Ferret's `MiniquadClipboard` does the same).
- Where the OS has no primary selection (macOS, Windows, Wayland without the primary-selection protocol), `Primary` is the in-memory buffer. So "select, then middle-click to paste" works identically everywhere, just not across applications on those platforms.

### 10.2 Gestures and actions (defaults; all rebindable, section 11.2)

| Action | Linux (X11/Wayland) | macOS | Windows (future) |
|---|---|---|---|
| Copy selection | Ctrl+Shift+C | Cmd+C | Ctrl+Shift+C (and Ctrl+C when a selection exists, configurable) |
| Paste | Ctrl+Shift+V, Shift+Insert | Cmd+V | Ctrl+Shift+V, Shift+Insert |
| Paste primary | Middle click, Shift+Insert (config) | Middle click | Middle click |
| Select all (scrollback + screen) | Ctrl+Shift+A | Cmd+A | Ctrl+Shift+A |
| Context menu | Right click | Right click / Ctrl+click | Right click |

- Ctrl+C/Ctrl+V without Shift must reach the shell on Linux/Windows (SIGINT, literal-next). Cmd on macOS never reaches the PTY, so Cmd+C/V are free.
- **Selecting text** always sets `Primary` (on X11 that is the real PRIMARY, which other apps can middle-click paste). Config `copy_on_select = false` (default) additionally sets `Clipboard`, for people who want that everywhere.
- **Cut** has no meaning for terminal output (it is read-only). The app's single cut/copy/paste implementation is shared with Turbo Ferret's edit fields (search box, rename fields in popups): Cut/Copy/Paste in those use the same `Clipboard` and the same shortcuts, so the gestures are consistent inside popups too. In the terminal's context menu, Cut is shown disabled (or omitted; decide by looking at it), Copy is enabled when a selection exists, Paste when the clipboard has text.

### 10.3 Platform implementations

- **X11:** CLIPBOARD through miniquad. PRIMARY needs our own selection owner: either a small Xlib/XCB client on a hidden window inside `patter-platform` (dlopen `libX11` like miniquad does, ~250 lines for `SetSelectionOwner`/`ConvertSelection`/`SelectionRequest` with `UTF8_STRING`, INCR for large data later), or an upstream patch to miniquad adding PRIMARY. Recommend the patch (small, benefits Turbo Ferret too) with the in-crate client as fallback (decision D-7). Until it lands, `has_primary()` is false and the in-memory buffer is used: behaviour is still consistent, just not cross-application.
- **Wayland:** CLIPBOARD through miniquad's `wl_data_device`. PRIMARY via `zwp_primary_selection_device_manager_v1`: best effort, same fallback.
- **macOS:** miniquad's clipboard is a stub. Implement `NSPasteboard` (`generalPasteboard`, `stringForType:NSPasteboardTypeString`, `clearContents` + `setString:forType:`) with the `objc` crate miniquad already depends on (no new dependency; ~60 lines of `unsafe` with SAFETY notes). Do not use `pbcopy`/`pbpaste` here: a paste must not fork a process and Turbo Ferret's approach is fine for a UI demo but adds tens of milliseconds to every paste.
- **Windows (future):** miniquad's Win32 clipboard; Primary in memory.

### 10.4 What gets copied

- Text of the selection with soft-wrapped rows joined (no newline at a `wrapped` boundary), hard line ends as `\n`, trailing blanks on each line trimmed, wide-char spacers skipped, grapheme clusters copied in full, tabs copied as spaces (st behaviour; a "preserve tabs" mode is not worth it).
- Rectangular (block) selection with Alt/Option+drag: each row's slice, `\n` between.
- Selection anchors are stored as `(RowId, column)` so they survive scrolling and new output; the selection clears when the selected rows are modified (st behaviour) or scroll out of scrollback.
- Double click selects a word (configurable word-separator characters, st's `worddelimiters`), triple click selects a logical line (follows `wrapped`); Shift+click extends.
- When mouse reporting is on, selection requires Shift held (standard convention), and the hint shows in the I-beam cursor.

### 10.5 What gets pasted

- Newlines normalized to CR (`\r\n` and `\n` → `\r`), as terminals do.
- With bracketed paste (2004) on: wrap in `ESC[200~ … ESC[201~` and **strip any `ESC[201~` (and all ESC bytes) inside the text**, so pasted content cannot break out of the bracket (a real attack).
- Without bracketed paste: strip C0 controls except HT, CR and LF (config `paste_sanitize = true`).
- Multi-line paste into a shell without bracketed paste: optional confirmation popup (config `confirm_multiline_paste = false` by default; when true, a Turbo Ferret message window shows the first lines).
- Large pastes are written through the non-blocking write queue (section 5.1).

### 10.6 OSC 52

- `OSC 52 ; c|p|s ; <base64> ST` sets the clipboard or primary (allowed by default, size limit 1 MiB decoded; config `osc52 = copy | copy-paste | off`).
- `OSC 52 ; c ; ? ST` (read) is off by default; when enabled, ask once per session with a popup. This is what lets tmux and remote vim copy to the local clipboard over SSH.

---

## 11. The application crate: `patter`

### 11.1 Responsibilities

- Parse command line (hand-rolled, ~100 lines; st's flags as the model: `-e cmd...`, `-t title`, `-c class`, `-d dir`, `-f font`, `-g geometry` (`COLSxROWS`), `--config path`, `--install-terminfo`, `--version`, `--hold`).
- Load config (11.2), resolve fonts, create the window, spawn the PTY, start the reader and timer threads.
- Own the main loop callbacks: route input either to Turbo Ferret's `Ui` (if a popup or edit field has focus) or to the terminal input encoder; handle app shortcuts (font size, copy/paste, scrollback paging with Shift+PgUp/PgDn, search, new window).
- Selection state, mouse selection gestures, hyperlink hover.
- Drive the frame: take damage, build the frame (`patter-render`), add the UI pass, present.
- New window: re-exec itself (`std::env::current_exe()`) with `-d <cwd from OSC 7 or PTY>`; no multi-window state in one process.

### 11.2 Configuration

- **Format:** a tiny hand-rolled `key = value` format with `[sections]`, `#` comments, strings, numbers, booleans, colors (`#rrggbb`), and lists (`[a, b]`). ~300 lines with good error messages (file:line:column). No TOML crate (it pulls in serde and friends). Keep the grammar a strict subset of TOML so a TOML file with the same keys parses, in case we switch later (decision D-8; an alternative is to reuse Turbo Ferret's resource-file parser, which exists and supports includes, but its tab-indentation format is unusual for users).
- **Location:** `$XDG_CONFIG_HOME/patter/patter.conf` (default `~/.config/...`) on Linux *and* macOS (developers' dotfiles expect that), also checking `~/Library/Application Support/patter/patter.conf` on macOS. Missing file means defaults; `patter --print-default-config` prints a fully commented default file.
- **Reload:** on SIGUSR1 (st convention, through a self-pipe the timer thread watches) and from the context menu. Fonts, colors, padding and keybindings reload live; scrollback size and shell need a new window.
- **Keys:** `font`, `font_size`, `bold_font`, `italic_font`, `bold_italic_font`, `fallback_fonts`, `font_gamma`, `line_height`, `cell_width_adjust`, `padding`, `colors` (16 + fg/bg/cursor/selection), `bold_is_bright`, `cursor_shape`, `cursor_blink`, `scrollback_lines`, `shell`, `term`, `ambiguous_width`, `copy_on_select`, `paste_sanitize`, `confirm_multiline_paste`, `confirm_close`, `osc52`, `word_separators`, `macos_option_as_alt`, `backend` (linux), `vsync`, `bell = none|visual|urgent`, `[keybindings]` (`"ctrl+shift+c" = "copy"`, action names from a fixed list).

### 11.3 GUI popups via Turbo Ferret

Turbo Ferret is host-driven (the host feeds input and time, calls `update` and `paint`), which fits exactly: the terminal is the host.

- **Uses:** right-click context menu (Copy, Paste, Paste Primary, Select All, Find…, Clear Scrollback, Reset Terminal, Font Size ±/Reset, Open Link (on a hyperlink), New Window, Reload Config); the search bar (an `EditField` at the bottom of the window: incremental search through scrollback, Enter/Shift+Enter next/previous, Esc closes; matches highlighted via the frame builder's overlay); message windows (close confirmation, paste confirmation, OSC 52 read permission, config errors at startup or reload).
- **We own the render pipeline; Turbo Ferret plugs into it** (decided by Steve 2026-11-30; this is how Turbo Ferret is meant to be used, as in a game with its own renderer). We do **not** use `turbo-ferret-miniquad`. Instead, each patter render backend also implements Turbo Ferret's `turbo_ferret::render::Renderer` trait (`begin_frame`, `end_frame`, `create_bitmap`, `update_bitmap`, `destroy_bitmap`, `draw` of premultiplied quads with a clip rect). Concretely, `patter-render` defines a `UiLayer` adapter type that implements TF's trait by recording TF's quads into a UI instance list of our `Frame` (a fourth instance stream, drawn last, with per-batch bitmap and scissor), and maps TF bitmaps onto our own textures. The backend then draws them in its own pass. So:
  - one GPU pipeline, one context, one set of buffers, owned by us; no upstream change to Turbo Ferret is needed;
  - replacing the miniquad backend (Metal, Vulkan, a native GL path) replaces the UI drawing too, for free;
  - the soft renderer implements the same adapter, so UI golden images come from our own soft backend;
  - we can go beyond TF's interface where we want to (for example, UI text drawn with our own glyph atlas and font stack, rounded rects or shadows done in our shader, the UI composited with the terminal's gamma) without asking TF for anything. TF keeps its narrow interface; extras live on our side.
  - `turbo-ferret-miniquad`'s renderer (and its notes on Metal quirks) stays useful as reference reading only.
- **Input:** we translate our `PlatformEvent`s (section 9) into `Ui` calls ourselves, in a small `ui_input` module in the app (~200 lines), using `turbo-ferret-miniquad`'s `InputAdapter` and `KeyQuirks` as documentation of the platform quirks, not as a dependency. When a popup is open or an edit field is focused, events go to the `Ui`; otherwise to the terminal. Clicking outside a menu closes it and does not reach the terminal.
- **Clipboard:** give the `Ui` our `Clipboard` (wrap it to Turbo Ferret's `Clipboard` service trait), so edit fields share cut/copy/paste with the terminal (section 10.2).
- **Fonts and look:** UI text uses `turbo-ferret-ttf` with the terminal's regular font file at a UI size, or the built-in DejaVu Sans (decide by look). A small skin matching the terminal colors (dark background, accent = cursor color). Popups scale with `dpi_scale`.
- **Time:** call `ui.set_time(ms)` each frame and include `ui.next_wake_time()` in the timer thread's deadlines, so animations and long-click work under the blocking loop.
- **Dependency cost:** `turbo-ferret` (core, zero deps) and `turbo-ferret-ttf` (zero deps beyond core). The UI adds no third-party dependency.

### 11.4 Hyperlinks and URL detection

- OSC 8 links: hover underline plus pointer cursor while Ctrl (Linux) / Cmd (macOS) is held; Ctrl/Cmd+click opens via `xdg-open` / `open` (spawned, detached). Only `http`, `https`, `mailto`, `file` schemes by default.
- Plain-text URL detection (regex-free scanner for `https?://` runs) on hover with the modifier held: M9, nice-to-have.

---

## 12. Dependencies

Complete allowed list. Anything else needs a decision entry.

| Crate | Where | Why it is needed | Alternatives rejected |
|---|---|---|---|
| `miniquad` 0.4 | platform, render-miniquad | Window, events, GL/GLES/Metal context on X11, Wayland, macOS, Windows, in one small crate with few deps of its own (on Linux it dlopens X11/GL/Wayland; `libc`; on macOS `objc-rs`; on Windows `winapi`). Steve chose it; Turbo Ferret already runs on it. | winit + wgpu (dozens of crates, large); SDL2 (C dependency); glutin. |
| `turbo-ferret`, `turbo-ferret-ttf` | render, font, app | Popups/menus/edit fields (TF draws through our own renderer via its `Renderer` trait, section 11.3); TrueType parsing and rasterization. Steve's own, zero third-party deps. `turbo-ferret-miniquad` is *not* used. | egui (large, immediate-mode, own text stack); FreeType. |
| `libc` 0.2 | pty, platform | PTY syscalls, `fork`/`exec`, `ioctl`, `waitpid`, `getpwuid_r`, `tcgetpgrp`. Already in the tree through miniquad on Linux. | `nix` (larger, extra layers), `rustix` (more code than we need). |
| `objc` (as `objc-rs`, via miniquad) | platform (macOS) | NSPasteboard; later IME/preedit if we extend. Already in the tree through miniquad. | `pbcopy`/`pbpaste` subprocesses (slow per paste). |

That is the runtime list. **Explicitly not used:** `vte` (own parser), `unicode-width`/`unicode-segmentation` (own tables), `fontdue`/`ab_glyph`/`swash`/FreeType/HarfBuzz (turbo-ferret-ttf), `fontconfig` (own scanner), `serde`/`toml` (own config parser), `clap` (own arg parsing), `log`/`env_logger` (a 30-line logger to stderr gated by `PATTER_LOG=debug`), `anyhow`/`thiserror` (plain error enums), `bitflags` (const u16 masks), `crossbeam`/`parking_lot` (std `Mutex` and `mpsc` suffice), `memchr` (the ASCII scan is simple; revisit only if benchmarks say so).

**Dev-dependencies (oracles and tooling only):** `vte` (parser differential tests), `unicode-width` and `unicode-segmentation` (table cross-checks), `fontdue` (rasterizer cross-check, as Turbo Ferret does), `png` (writing golden images). Fuzzing with `cargo-fuzz` in a separate excluded crate, as Turbo Ferret does.

**Optional features for later, off by default:** `freetype` (hinted rasterization, D-3), `fontconfig` (D-4).

---

## 13. Testing strategy

### 13.1 Core (`patter-vt`)

- **Screen snapshot tests**: a helper `snap(input: &[u8], cols, rows) -> String` renders the screen as text plus an attribute map in a compact, diff-friendly format:

  ```
  |hello wor|      text rows, '|' delimits, '·' for an empty cell, wide chars followed by '›'
  |ld·······|
  cursor 2,1 visible block
  attrs  r0 c0-4 bold fg=1
  ```

  Expected snapshots live inline in tests (or under `tests/snapshots/`, re-blessed with `BLESS=1` and reviewed). Every row of section 6 gets at least one test.
- **Wide-char and grapheme torture tests**: overwrite each half of a wide char, insert/delete across one, wrap at the last column, combining mark after a wide char, ZWJ family emoji, flag pairs, VS15/VS16, mode 2027 on/off, cursor positioning after each.
- **Parser differential**: feed random and recorded byte streams to our parser and to `vte`, compare the action streams (print, execute, CSI with params/intermediates, OSC, DCS). Known intentional differences listed.
- **Fuzzing** (`cargo-fuzz`): `advance` on arbitrary bytes, interleaved with `resize` and `scroll_display`. Invariants after each step: cursor in bounds, no wide char without its spacer and vice versa, every row has `cols` cells, grapheme store refcounts consistent, no panic. Also a long-running `#[ignore]` fuzz test that runs without cargo-fuzz (Turbo Ferret pattern).
- **vttest**: run it under the real terminal by hand at M4 and M9 and record which screens pass in `design/decisions.md`. Automate the parts that are deterministic by recording vttest's output stream with `script` and replaying it through the `shim` example into snapshots.
- **Replay corpus**: recordings (`script -q -T`/`asciinema`-style raw streams) of vim, neovim, tmux, htop, less, `ls --color`, a long `cargo build`, fzf, `git log --graph --color`; checked in under `tests/corpus/` (small ones) and used for snapshot, differential and benchmark runs.

### 13.2 Unicode

`GraphemeBreakTest.txt` 100%, width table vs `unicode-width` for all code points with listed exceptions.

### 13.3 Fonts and rendering

- `patter-render-soft` implements the `Renderer` trait (section 14) on the CPU into an RGBA buffer, exactly like Turbo Ferret's soft renderer. Golden images (`tests/golden/*.png`) for: ASCII in four styles, underline styles and colors, strikethrough/overline, box drawing and blocks (every code point in a grid), braille, wide CJK, combining marks, emoji (with a test color font checked in under an open licence), cursor shapes, selection, search highlight, inverse, dim. `BLESS=1` re-blesses; look at every changed image.
- `patter-render-miniquad` gets a `--check` mode (copy of Turbo Ferret's painter example idea): render the golden scenes offscreen on the GPU with nearest filtering and compare to the soft renderer; exit non-zero on difference. Run it by hand on each platform (CI has no GPU).
- Font unit tests: metrics for DejaVu Sans Mono at several sizes, fallback resolution, discovery index on a temp directory of fonts, damaged font files never panic.

### 13.4 PTY and integration

- Spawn `/bin/sh -c 'printf "\033[31mhi"; exit 3'`, read until EOF, check bytes and exit status. Resize and check `stty size` output. Run on Linux and macOS in CI.
- The `shim` example (`cargo run -p patter-vt --example shim -- vim -c q`) runs a command in a PTY, feeds the core, and prints the final screen: this is the end-to-end headless test and the proof that the core is reusable.

### 13.5 Performance

- `tools/vtreplay --bench corpus/*.bin`: parse throughput (MB/s) per corpus file, with and without scrollback.
- Frame builder benchmark: full-damage frame for 300×80 cells, and a one-row change, in microseconds.
- An in-app stats overlay (toggle with a debug key or `PATTER_STATS=1`): frame time, CPU build time, draw calls, instances, atlas fill, glyph cache misses, parse MB/s.
- Manual: `time cat large.txt` (1 GB of mixed text) compared with st, alacritty and kitty on the same machine; scrolling a big file in `less` and in neovim stays at the display refresh rate; key-to-photon latency measured once with Typometer or a high-speed camera, compared with st.

### 13.6 CI

GitHub Actions on Ubuntu and macOS: fmt, clippy, tests, docs, MSRV, `cargo check --target x86_64-pc-windows-gnu` for the platform-independent crates, `--no-default-features` builds of `no_std` crates for a `thumbv7em-none-eabihf` target (the same trick Turbo Ferret uses to keep `no_std` honest).

---

## 14. Rendering: `patter-render` and backends

### 14.1 Split of work

All the thinking happens in backend-independent code; a backend only uploads and draws. This makes a future Metal or Vulkan backend a few hundred lines.

- **Frame builder** (`patter-render`, CPU, pure Rust): takes a read-only view of the terminal (visible rows, cursor, palette, selection, search matches, hyperlink hover) and the glyph cache, and produces a `Frame`:

  ```rust
  pub struct Frame<'a> {
      pub viewport: Size, pub cell: CellMetrics, pub padding: Insets,
      pub clear: Rgba,                        // default background
      pub bg: &'a [BgInstance],               // one per cell with non-default bg (incl. selection, inverse)
      pub glyphs: &'a [GlyphInstance],        // one per visible glyph
      pub decorations: &'a [RectInstance],    // underlines (all styles), strike, overline, cursor (non-block), hyperlink hover
      pub atlas_updates: &'a [AtlasUpdate],   // dirty regions of R8 / RGBA8 atlas pages
  }
  #[repr(C)] pub struct BgInstance    { pub col: u16, pub row: u16, pub span: u16, pub _pad: u16, pub color: [u8; 4] }
  #[repr(C)] pub struct GlyphInstance { pub pos: [i16; 2], pub size: [u16; 2], pub uv: [u16; 4],
                                        pub color: [u8; 4], pub page: u8, pub kind: u8 /* mask | color */, pub _pad: [u8; 2] }
  #[repr(C)] pub struct RectInstance  { pub pos: [i16; 2], pub size: [u16; 2], pub color: [u8; 4], pub style: u8, pub _pad: [u8; 3] }
  ```

  Positions are integer pixels (no subpixel positioning in a monospace grid: crisp text and perfect caching).

- **Renderer trait** (backends implement it):

  ```rust
  pub trait Renderer {
      fn begin_frame(&mut self, viewport: Size, clear: Rgba);
      fn create_atlas_page(&mut self, format: AtlasFormat, size: Size) -> PageId;
      fn update_atlas(&mut self, page: PageId, rect: Rect, data: &[u8]);
      fn draw_grid(&mut self, frame: &Frame);      // bg, glyphs, decorations, in that order
      fn end_frame(&mut self);
      fn context_lost(&mut self) -> bool { false } // re-create pages, frame builder re-uploads
  }
  ```

  The UI pass is part of the same frame: Turbo Ferret paints into our `UiLayer` (which implements TF's `Renderer` trait, section 11.3), producing a UI quad stream with bitmap and clip batches that the backend draws after the grid, before `end_frame`. TF bitmaps become textures owned by the same backend.

### 14.2 Damage and caching in the frame builder

- **Per-row instance cache** keyed by `RowId` with the row's `seq`: if a visible row is unchanged, its instances are copied from the cache (a `memcpy` of a few hundred bytes) with the row index patched; only changed rows are rebuilt (glyph lookups, color resolution). After a scroll, all but the new rows are cache hits.
- **Cursor, selection, search highlight** are overlays applied per frame (cheap), so moving the cursor or the selection never invalidates row caches.
- **Uploads:** instance buffers are uploaded once per frame (miniquad's `buffer_update` replaces the whole buffer; at 300×80 cells that is ~1 MB worst case, fine at 60–120 Hz; measured, not guessed). Atlas updates upload only the dirty sub-rectangle (`texture_update_part`).
- **No frame at all** when nothing changed.

### 14.3 miniquad backend

- **Three instanced draw calls per frame** (backgrounds, glyphs, decorations) with a unit quad and per-instance attributes (`VertexStep::PerInstance`). Requires GL 3.3 / GLES 3.0 / Metal, which every target machine has; GLSL 330 + GLSL ES 300 + MSL shader variants. (If instancing ever proves unavailable somewhere, a fallback that expands instances into vertices on the CPU is ~100 lines; do not build it unless needed.)
- **Glyph shader:** for mask glyphs, `out = vec4(fg.rgb, 1) * coverage` with premultiplied alpha and an optional gamma adjustment of coverage (uniform), blended `(One, OneMinusSrcAlpha)`; for color glyphs, sample RGBA directly. Text is drawn in linear-ish space consistent with the soft renderer so the `--check` comparison is exact with nearest filtering and a fixed gamma.
- **Backgrounds** drawn as instanced rectangles merged per run of equal color in a row (`span`), so a full-screen colored background is one instance per row, not per cell.
- **Metal constraint** (from Turbo Ferret's renderer notes): miniquad's Metal backend draws from base element 0 only and keeps a limited number of copies per buffer per frame. With three draws per frame from three separate buffers we stay far inside both limits.
- **Window resize:** reallocate nothing but the instance buffers if they must grow (capacity doubling); recompute grid size; resize PTY (`TIOCSWINSZ`) debounced to once per frame.
- **Padding and fractional remainder:** the grid is anchored top-left inside `padding`; the leftover strip at right/bottom is painted with the default background (and the last column's background extends into it when it is non-default, so full-width colored bars look right).

---

## 15. Milestones

Each milestone ends with all acceptance criteria met, the checks in section 1 green, and `design/decisions.md` updated with status and deviations. Rough size estimates are lines of non-test code, to calibrate scope.

### M0: Workspace and foundations (~800)

- Workspace, crates as in 2.1 (empty where not yet needed), `CLAUDE.md`, `design/` documents seeded from this plan, CI (section 13.6), `rust-toolchain.toml`, `rustfmt.toml` (width 120 like Turbo Ferret).
- `tools/ucdgen` and `patter-unicode` complete: width, grapheme segmenter.
- **Accept:** `GraphemeBreakTest.txt` passes 100%; width matches `unicode-width` for all code points except listed exceptions; `no_std` build of `patter-unicode` for `thumbv7em-none-eabihf` passes; CI green on Linux and macOS.

### M1: Terminal core, headless (~3,500)

- Parser (3.2), grid/cells/scrollback (3.3), print path with graphemes and wide chars (3.4), all of section 6.1, 6.2 (except kitty keyboard), 6.3, 6.5, 6.6 (0/1/2/4/10/11/12/104/110–112/52 set), 6.7, damage (3.5), st-style resize (3.7), input encoding (6.4 legacy), `Host` trait.
- `tools/vtreplay`.
- **Accept:** snapshot tests for every supported sequence; wide-char/grapheme torture suite; parser differential vs `vte` on the corpus with zero unexplained differences; fuzzing 30 min without failure; throughput targets of 3.8 met (or the gap recorded with a profile); `no_std` build passes.

### M2: PTY and headless shim (~600)

- `patter-pty` for Linux and macOS (section 4); `cat-pty` example; `shim` example (`patter-vt` + `patter-pty`) that runs a command, optionally replays scripted input, and prints the final screen as text or ANSI.
- **Accept:** PTY integration tests pass on Linux and macOS CI; `shim` runs of deterministic commands (for example `vim -u NONE -c 'echo "hi"'` with scripted `:q`, `printf` color tests, `less` on a fixed file) match checked-in snapshots; child exit and resize behave as specified; no `unsafe` outside `patter-pty`.

### M3: Fonts, glyph cache, soft renderer (~2,500)

- `patter-font`: extra tables (OS/2, post, name), cell metrics (8.2), face set with synthetic bold/oblique, fallback chain, discovery index (8.3), glyph cache and R8 atlas (8.4), procedural box drawing/blocks/braille/powerline (8.5).
- `patter-render`: frame builder with row cache and overlays (14.1, 14.2), `Renderer` trait.
- `patter-render-soft`.
- **Accept:** golden images for every item listed in 13.3 except emoji, reviewed by eye; box drawing joins seamlessly across cells at sizes 10–24 px; a full-damage frame for 300×80 builds in < 1 ms and a one-row change in < 50 µs (release, recorded on Steve's machines); damaged font files never panic (fuzzed).

### M4: First window: a usable terminal on X11 and macOS (~2,000)

- `patter-platform` with the miniquad implementation (section 9); `patter-render-miniquad` (14.3) with `--check`; the app with threads and frame pacing (section 5), keyboard and basic mouse wheel scrollback, resize, HiDPI, font size shortcuts, title, bell (visual), config file with fonts/colors/keys (11.2, minimal), terminfo (6.8).
- **Accept:** Steve uses it as his daily terminal on X11 and macOS for a day: bash/zsh/fish, vim/neovim, tmux, htop, less, ssh, git all render and behave correctly; `--check` passes on both machines; idle CPU 0% (check with `top` over a minute); `cat` of a 1 GB file finishes within 1.5× the time of alacritty on the same machine and the window stays responsive during it; scrolling in less/neovim holds the display refresh rate (stats overlay shows no frames over budget); vttest screens 1, 2, 3, 6, 8 pass (record the rest).

### M5: Selection, clipboard, mouse (~1,500)

- Section 10 complete: selection model, gestures, copy formatting, paste sanitizing and bracketed paste, NSPasteboard on macOS, PRIMARY on X11 (D-7), in-memory fallbacks, OSC 52 with policy, mouse reporting modes 1000/1002/1003/1006/1016 with Shift override, focus reporting.
- **Accept:** the manual checklist passes on X11, macOS and (best effort) Wayland: copy/paste between the terminal and a browser both ways; select + middle click within the terminal on all platforms and to/from other X11 apps; a paste containing `ESC[201~` cannot escape bracketed paste (test); copy of soft-wrapped lines has no extra newlines (test); rectangular selection works; tmux with `set -g set-clipboard on` copies to the system clipboard over SSH via OSC 52; mouse works in htop, vim (`set mouse=a`), tmux.

### M6: UI popups with Turbo Ferret (~1,400)

- The `UiLayer` adapter (TF's `Renderer` trait implemented on our pipeline, in the miniquad and soft backends), our own UI input translation, context menu, search bar with highlight, message windows (close confirmation, paste confirmation, OSC 52 read, config errors), shared clipboard with edit fields, Turbo Ferret time integration, a skin matching the terminal.
- **Accept:** each popup works with mouse and keyboard, scales on HiDPI, and never leaks input to the shell (test: keys typed into the search field do not reach the PTY); cut/copy/paste in the search field uses the same shortcuts and clipboard as the terminal; idle CPU stays 0% with a popup open (except during animations); golden images (via Turbo Ferret's soft renderer) of the context menu and search bar.

### M7: Unicode and emoji completeness (~800)

- Color emoji (8.7: sbix + CBDT/CBLC, then COLRv0 if cheap), RGBA atlas, mode 2027 end-to-end with DECRQM, ambiguous-width config, combining-mark composite glyphs reviewed in goldens, fallback fonts for CJK.
- **Accept:** a Unicode test page (checked in: Latin with combining marks, CJK, Hangul, Devanagari, flags, ZWJ families, skin tones, VS15/VS16, box drawing, Nerd Font symbols) renders correctly in goldens and live on macOS (Apple Color Emoji) and Linux (Noto Color Emoji); cursor positions match what readline/zsh/fish expect in default mode, and match the cluster widths in mode 2027 (snapshot tests).

### M8: Reflow and performance pass (~800)

- Resize reflow (3.7), allocation audit, profiling of parse and frame build, any optimizations that the benchmarks justify (UTF-8 fast path, `memchr`-style scanning, instance upload strategy).
- **Accept:** reflow round-trips (shrink then grow returns the original logical lines) on fuzzed content; throughput ≥ targets in 3.8; no allocation in steady-state output (counting allocator test); recorded numbers vs st/alacritty/kitty in `design/decisions.md`.

### M9: Modern extras and polish (~1,200)

- Kitty keyboard protocol (6.4), OSC 133 prompt marks with jump-to-prompt, URL detection, `--install-terminfo`, macOS `.app` bundle and Info.plist (so it gets a Dock icon and Cmd+Q), Linux `.desktop` file, Metal as default on macOS, Wayland testing round (if hardware is available), config reload on SIGUSR1, man page.
- **Accept:** neovim and helix detect and use the kitty keyboard protocol (Ctrl+I vs Tab distinguished); a full vttest run is recorded; the binary size (release, stripped) is recorded and under ~3 MB; the README documents the supported escape-sequence table and all config keys.

### Later (not scheduled)

Windows (ConPTY + Windows key quirks, possibly an "app with a built-in shell" shape); native renderer backends; CFF fonts upstream in turbo-ferret-ttf; ligatures through a minimal GSUB shaper; IME preedit; sixel or kitty graphics; FreeType/fontconfig optional features.

---

## 16. Decisions for Steve

Implement the recommendation until Steve says otherwise; record each answer in `design/decisions.md`.

| # | Question | Recommendation |
|---|---|---|
| D-1 | Project and crate name. | **`patter`** (Steve, 2026-11-29, "at least for now"). |
| D-2 | Own Unicode tables (generated) or the `unicode-width` + `unicode-segmentation` crates at runtime? | Own tables, crates as test oracles only. Same trade Turbo Ferret made for PNG. |
| D-3 | Hinting: accept unhinted `turbo-ferret-ttf` output with gamma tuning, or plan an optional FreeType feature for 1× displays? | Unhinted first; look at goldens and the live window on the X11 box at M3/M4; add the FreeType feature only if it is not good enough. |
| D-4 | Font discovery: own directory scanner, or fontconfig on Linux? | Own scanner; fontconfig as an optional feature only if someone needs it. |
| D-5 | `TERM` default: our own `patter` entry or `xterm-256color`? | `patter` when its terminfo is installed locally, else `xterm-256color` (SSH works everywhere). |
| D-6 | Embed a fallback monospace font (DejaVu Sans Mono, with its licence notice) in the binary? | No; fail clearly with what was searched. Revisit if first-run experience suffers. |
| D-7 | X11 PRIMARY selection: patch miniquad upstream, or a small own Xlib client in `patter-platform`? | Patch miniquad (benefits Turbo Ferret too); own client if the patch stalls. In-memory fallback until then. |
| D-8 | Config format: tiny own TOML-subset parser, or reuse Turbo Ferret's resource format? | Own TOML-subset (familiar to users, no deps, upgradeable to real TOML). |
| D-9 | Scrollback reflow in v1 (M8) or never (st does not)? | M8: the data model supports it from M1, and users expect it now. |
| D-10 | Kitty keyboard protocol (M9): include or skip in an "st spirit" terminal? | Include flags 1 and 8 at least: it is what modern TUIs use and is small. |
| D-11 | Use `turbo-ferret-miniquad` for the UI, or own the pipeline and implement TF's `Renderer` trait ourselves? | **Own the pipeline** (Steve, 2026-11-30). TF plugs into our renderer like it would into a game engine; see 11.3. |

**Upstream Turbo Ferret changes this plan assumes** (Steve's repository):

- **T-1:** none needed. (An earlier draft asked for `MiniquadRenderer` to share its context; dropped because patter owns the render pipeline and implements TF's `Renderer` trait itself, D-11.)
- **T-2 (optional):** move OS/2, post and name table parsing into `turbo-ferret-ttf` so both projects share them; later CFF outlines and color-glyph tables (sbix/CBDT) there too.

---

## 17. Known limitations to state in the README

- No ligatures or complex-script shaping; stacked combining marks are approximate (no GPOS).
- No hinting (soft text on 1× displays compared with FreeType-based terminals); CFF/OTF fonts not supported until CFF lands upstream.
- IME composition (preedit) is not displayed inline (miniquad limitation); committed text works.
- X11 PRIMARY selection only once D-7 lands; until then middle-click paste works within the terminal only.
- No tabs/splits (use tmux), no images, no Windows yet.
