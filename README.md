# patter

A small, fast GPU terminal emulator for Unix-like systems (X11, macOS, Wayland
best effort), in Rust. Work in progress: the plan is [PLAN.md](PLAN.md).

What exists today (milestones M0 to M9): a working terminal window on macOS
and X11 with selection, copy and paste, mouse support, popups (context
menu, scrollback search, confirmations), color emoji with flags, skin
tones and ZWJ sequences, reflow on resize, the kitty keyboard protocol,
prompt marks and links (`cargo run --release -p patter`); and **pitter**,
a terminal multiplexer built on the same core, which works in any
terminal and in patter seamlessly, with a menu, Help and About drawn in
the terminal (a right click or Ctrl+click, leader `m`, leader `?`; `cargo run
--release -p pitter`; manual section 11). **How to use it, every option and
setting: [docs/manual.md](docs/manual.md).** It is built from:

- **`patter-vt`**, the terminal emulation core: a `no_std` library with no
  dependencies besides `patter-unicode`. It parses what programs write
  (st's escape-sequence set plus what current software relies on: truecolor,
  styled underlines, synchronized output, grapheme cluster mode, OSC 52/8),
  keeps the screen, scrollback and modes, reports damage for rendering, and
  encodes keys, mouse, paste and focus. See
  [design/escape-sequences.md](design/escape-sequences.md).
- **`patter-unicode`**: character widths and grapheme clusters from generated
  Unicode 17 tables (14.8 KB), passing the official conformance tests.
- **`patter-pty`**: pseudo-terminals and child processes (Linux, macOS;
  it and pitter also build on FreeBSD, NetBSD and illumos, untried).
- **`shim`** (`cargo run -p patter-vt --example shim -- vim`): runs a program
  in a headless terminal and prints the screen, with scripted input.
- **`patter-font`, `patter-render`, `patter-render-soft`**: fonts (TrueType
  and OpenType, `.ttc` collections and color emoji through Turbo Ferret's
  font crate, emoji sequences through `GSUB` and `morx`, synthetic bold and
  italic, lazily loaded fallbacks, procedural box drawing), the frame builder and a software renderer whose
  golden images are in `tests/golden/`. Popups (Turbo Ferret's UI) are
  drawn by the same renderers (`tests/golden-ui/`).
- **`patter-platform`, `patter-miniquad`, `patter-render-metal`,
  `patter-render-miniquad`, `patter`**: the window (native AppKit on macOS;
  on X11 and Wayland patter's own copy of miniquad 0.4.11, cut down to
  those two), the GPU renderers (Metal on macOS, OpenGL on X11 and Wayland;
  both checked pixel for pixel against the software renderer), and the
  application.
- **`patter-keys`, `patter-session`, `patter-render-vt`, `patter-mux`,
  `pitter`**: what a terminal session needs besides a window (keys, the
  mouse as cells, the I/O threads, the configuration format), shared by
  patter and pitter; pitter's renderer (a frame of cells drawn into
  another terminal as escape sequences), its server and its program.
- **`tools/vtreplay`**: replays recorded terminal output into the core, prints
  the final screen or measures throughput.

M4 to M9 and pitter are awaiting a day of use (`try-me.md`). On X11 and
Wayland the event loop sleeps when idle, as on macOS. For contributors and
coding agents: start with [CLAUDE.md](CLAUDE.md).

## Configuration

`~/.config/patter/patter.conf` (on macOS also `~/Library/Application
Support/patter/patter.conf`), a subset of TOML; `patter
--print-default-config` prints a commented file with every setting. The
manual ([docs/manual.md](docs/manual.md), section 3) has the defaults and
details. Every key:

| Key | What |
|---|---|
| `font`, `bold_font`, `italic_font`, `bold_italic_font` | Family names or files (styles found in the family, else synthesized) |
| `fallback_fonts` | Fonts tried for characters the font lacks, before the built-in list |
| `font_size`, `font_gamma`, `line_height`, `cell_width_adjust`, `padding` | Size in points, text weight, spacing |
| `font_ligatures` | The font's ligatures for code (`->`, `!=`), off unless set |
| `bold_is_bright` | Bold text in colours 0–7 uses 8–15 |
| `cursor_shape`, `cursor_blink` | Block, underline or bar; blinking when asked for |
| `scrollback_lines` | Lines kept above the screen |
| `shell`, `term` | The program to run; `TERM` |
| `ambiguous_width` | East Asian Ambiguous characters 1 or 2 cells wide |
| `macos_option_as_alt` | Which Option keys act as Alt (macOS) |
| `backend` | `x11` or `wayland` (Linux) |
| `bell` | `visual` or `none` |
| `osc52` | Clipboard access for programs: `off`, `copy`, `copy-paste` |
| `paste_sanitize`, `copy_on_select`, `confirm_close`, `confirm_multiline_paste` | Paste and selection behaviour, questions before closing or pasting |
| `key_passthrough` | Let pitter (or another program that asks) have the session's keys and Cmd chords |
| `word_separators` | Characters that end a word for double-click selection |
| `wheel_lines` | Lines the wheel scrolls per notch (3) |
| `[colors]` | `foreground`, `background`, `cursor`, `selection`, and the 16 colours (`red` … `bright_white`, or `color0` … `color15`) |
| `[keybindings]` | `"ctrl+shift+c" = "copy"` and the like: copy, paste, paste_primary, select_all, find, font sizes, scrolling, new_window, previous_prompt, next_prompt, reload_config, help, about, none |

Reload with the context menu, or `pkill -USR1 patter`. The context menu
(right click) shows each entry's key; its Help lists the keys and the
mouse gestures, and About patter the version (also `patter --version`),
what it was built from, the renderer and the window's state.

## Escape sequences

st's set and what current software relies on. The full table, each
sequence with the test that checks it, is
[design/escape-sequences.md](design/escape-sequences.md). In short:

| Kind | Supported |
|---|---|
| C0, ESC | BEL BS HT LF VT FF CR SO SI; IND NEL HTS RI DECSC DECRC RIS, DECKPAM/DECKPNM, charsets (DEC Special Graphics), DECALN |
| CSI | Cursor motion and positioning, erase (ED, EL, ECH), insert/delete (ICH, DCH, IL, DL), scrolling (SU, SD, DECSTBM), tabs, REP, SGR, DA1/DA2, DSR, DECRQM, DECSTR, DECSCUSR, XTWINOPS reports, XTVERSION, XTSHIFTESCAPE (`CSI > s`), the kitty keyboard protocol (`CSI > u` and friends) |
| DEC private modes | Cursor keys, origin, autowrap, cursor visibility and blink, alternate screen (47, 1047, 1049), mouse (1000, 1002, 1003, 1006, 1016), focus (1004), bracketed paste (2004), synchronized output (2026), grapheme clusters (2027), key pass-through (7288: patter's session keys and Cmd chords to a program that asks, as pitter does) |
| SGR | Bold, dim, italic, underline styles (`4:0`–`4:5`) with colours (58), blink, inverse, hidden, strike, overline; 16, 256 and 24-bit colours (`;` and `:` forms) |
| OSC | 0/2 title, 4/104 palette, 7 directory, 8 hyperlinks, 10/11/12 and 110–112 dynamic colours, 52 clipboard, 133 prompt marks |
| DCS | DECRQSS, XTGETTCAP |

## Licence

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option. Unless you explicitly state
otherwise, any contribution intentionally submitted for inclusion in patter by
you, as defined in the Apache-2.0 license, shall be dual licensed as above,
without any additional terms or conditions.

The Unicode tables in `crates/patter-unicode` are derived from the Unicode
Character Database under the Unicode License v3
(`crates/patter-unicode/LICENSE-UNICODE`).

The fonts in `fonts/` (to try patter with, and for the ligature tests)
are their authors' own, as released, each under the licence beside it
(SIL Open Font License, and MIT with the Bitstream Vera licence for Hack):
see `fonts/README.md`.
