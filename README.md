# patter

A small, fast GPU terminal emulator for Unix-like systems (X11, macOS, Wayland
best effort), in Rust. Work in progress: the plan is [PLAN.md](PLAN.md).

What exists today (milestones M0 to M3):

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
  through Turbo Ferret's rasterizer, synthetic bold and italic, fallback,
  procedural box drawing), the frame builder and a software renderer whose
  golden images are in `tests/golden/`.
- **`tools/vtreplay`**: replays recorded terminal output into the core, prints
  the final screen or measures throughput.

There is no window yet (M4). For contributors and coding agents: start with
[CLAUDE.md](CLAUDE.md).

## Licence

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option. Unless you explicitly state
otherwise, any contribution intentionally submitted for inclusion in patter by
you, as defined in the Apache-2.0 license, shall be dual licensed as above,
without any additional terms or conditions.

The Unicode tables in `crates/patter-unicode` are derived from the Unicode
Character Database under the Unicode License v3
(`crates/patter-unicode/LICENSE-UNICODE`).
