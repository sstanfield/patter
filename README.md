# patter

A small, fast GPU terminal emulator for Unix-like systems (X11, macOS, Wayland
best effort), in Rust. Work in progress: the plan is [PLAN.md](PLAN.md).

What exists today (milestones M0 to M7): a working terminal window on macOS
and X11 with selection, copy and paste, mouse support, popups (context
menu, scrollback search, confirmations), and color emoji with flags, skin
tones and ZWJ sequences (`cargo run --release -p patter`). **How to use it, every option and
setting: [docs/manual.md](docs/manual.md).** It is built from:

- **`patter-vt`**, the terminal emulation core: a `no_std` library with no
  dependencies besides `patter-unicode`. It parses what programs write
  (st's escape-sequence set plus what current software relies on: truecolor,
  styled underlines, synchronized output, grapheme cluster mode, OSC 52/8),
  keeps the screen, scrollback and modes, reports damage for rendering, and
  encodes keys, mouse, paste and focus. See
  [design/escape-sequences.md](design/escape-sequences.md).
- **`patter-unicode`**: character widths and grapheme clusters from generated
  Unicode 17 tables (14.5 KB), passing the official conformance tests.
- **`patter-pty`**: pseudo-terminals and child processes (Linux, macOS).
- **`shim`** (`cargo run -p patter-vt --example shim -- vim`): runs a program
  in a headless terminal and prints the screen, with scripted input.
- **`patter-font`, `patter-render`, `patter-render-soft`**: fonts (TrueType
  and OpenType, `.ttc` collections and color emoji through Turbo Ferret's
  font crate, emoji sequences through `GSUB` and `morx`, synthetic bold and
  italic, lazily loaded fallbacks, procedural box drawing), the frame builder and a software renderer whose
  golden images are in `tests/golden/`. Popups (Turbo Ferret's UI) are
  drawn by the same renderers (`tests/golden-ui/`).
- **`patter-platform`, `patter-render-metal`, `patter-render-miniquad`,
  `patter`**: the window (native AppKit on macOS, miniquad on X11 and
  Wayland), the GPU renderers (Metal on macOS, OpenGL elsewhere; both checked
  pixel for pixel against the software renderer), and the application.
- **`tools/vtreplay`**: replays recorded terminal output into the core, prints
  the final screen or measures throughput.

M4 to M7 (the window, selection and mouse, popups drawn with Turbo
Ferret, Unicode and emoji) are awaiting a day of use. Not yet: reflow on
resize (M8); the extras of M9. On X11 and Wayland the event loop does not yet
sleep when idle (it needs a small miniquad change, see
[tf-updates.md](tf-updates.md)). For contributors and coding agents: start
with [CLAUDE.md](CLAUDE.md).

## Licence

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option. Unless you explicitly state
otherwise, any contribution intentionally submitted for inclusion in patter by
you, as defined in the Apache-2.0 license, shall be dual licensed as above,
without any additional terms or conditions.

The Unicode tables in `crates/patter-unicode` are derived from the Unicode
Character Database under the Unicode License v3
(`crates/patter-unicode/LICENSE-UNICODE`).
