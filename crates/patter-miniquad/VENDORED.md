# Where this code came from

This crate began as a copy of **miniquad 0.4.11** by Fedor Logachev and its
contributors (<https://github.com/not-fl3/miniquad>), taken from the crate
as published on crates.io (checksum
`dcbaea978d741f3b60ced666b06a2a1e4a2bc81cb8b9dd29f4a40965e1f59e65`).
miniquad is licensed "MIT OR Apache-2.0"; both licence texts are kept here
unchanged as `LICENSE-MIT` and `LICENSE-APACHE`, and they cover this crate.
Upstream's `README.md` is kept as `README.upstream.md` and its manifest as
`Cargo.upstream.toml`.

miniquad's own sources name where parts of it came from, and those notes
stay in the files: the X11 code and the key tables follow sokol_app
(<https://github.com/floooh/sokol>, zlib licence), and the Apple framework
bindings followed Makepad's (<https://github.com/makepad/makepad>, MIT;
they left this copy with the macOS backend, D-104).

## Why a copy

patter needs changes in the X11 and Wayland window code (waking the event
loop from another thread, the window title, focus events, whether a key
types: the M-n items of `tf-updates.md`, which says which are done) and
wants that code reviewed and tested like the rest of patter. Decision
D-102 in `design/decisions.md`.

## What the first commit holds

Upstream's files, byte for byte, without the platforms patter does not
build for: `src/native/android*`, `src/native/ios.rs`, `src/native/wasm*`,
`src/native/windows*`, the `java/` and `js/` directories, `shell.nix` and
`ime_output.txt`. Every later change is patter's, and git's history from
that commit on shows it. To see what upstream has changed since, compare
with its tag for 0.4.11.

## What has changed since

Kept short; the commits and `design/decisions.md` have the detail.

- Android, iOS, wasm and Windows removed (D-102); macOS removed (D-104).
  The crate is empty on every system but Linux.
- Formatted at patter's width; the crate's description is its own.
- The X11 clipboard's text is behind a lock (it was a `static mut`).
- The event loops wait on the display and on a pipe, and any thread can
  wake them; `window::schedule_update` takes no lock; a waiting loop
  draws after events (`src/native/wake.rs`, D-105).
- `window::set_window_title`, with the title cleaned of control characters
  and cut to 1024 characters (D-106).
- A second trim, of what a terminal does not use: the leftovers of the
  removed platforms (`WebGLVersion`, the Android settings, `show_keyboard`,
  `KeyCode::Back`, `Backend::Metal`, `ShaderSource::Msl`), `fs`, `log` and
  its `log-impl` feature, `date`, `ElapsedQuery`, cursor grab and raw mouse
  motion (X11 no longer loads libXi; Wayland binds neither pointer
  constraints nor relative pointers).
- miniquad's logo is gone: `Conf::icon` defaults to `None`, which sets no
  icon (`Icon` stays, for a window that passes its own).
- `EventHandler::window_focus_event` in place of the "minimized" and
  "restored" events, which were focus; a keyboard grab is no change of
  focus (D-108).
- A keypad key is named by what it does now: `Kp7` while it types, `Home`
  with Num Lock off (D-109).
- `delete_texture` takes the texture's name out of the binding cache
  (D-110).
- The review of the copy (D-111 to D-117, "Review (2026-12-03, the copy
  of miniquad)"): a context's features from its version and extensions;
  no debug context, no multisampling unless asked; the GL layer's safe
  functions check sizes; `window::window_system`, `try_start` and errors
  where upstream panicked at start, with the GLX and EGL fallbacks both
  ways; the X11 clipboard rewritten (bounded waits, its own events only,
  INCR, `TARGETS`); X errors ignored; no XDND; key codes from Xlib's own
  map; safety comments outside the Wayland backend. Wayland's part of
  that review is not in yet.
