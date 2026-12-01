# Changes patter needs in Turbo Ferret and its window backend

*Started 2026-11-30 at M4. Each entry says what, why patter needs it, how
patter copes until then, and a suggested change. "Show stopper" means an M4
acceptance criterion cannot be met without it.*

Turbo Ferret's window backend is miniquad (0.4.11); patter uses the same crate
for its window. The miniquad items below are listed here because they reach
both projects; the practical route is probably a fork
(`sstanfield/miniquad`) carrying small patches, with patter and
`turbo-ferret-miniquad` both depending on it, and the patches offered
upstream.

**Since D-52 (2026-11-30) patter on macOS has its own AppKit window and
Metal renderer.** The miniquad items below now matter to patter on X11 and
Wayland, and on macOS only for the `PATTER_BACKEND=miniquad` fallback (and
to Turbo Ferret everywhere). macOS-only items (M-8, the macOS halves of M-1,
M-2 and M-5) no longer affect patter's default build. On X11, patter now takes miniquad's
"minimized"/"restored" events as focus out/in (D-54), which covers M-3
there until miniquad has real focus events.

## Show stoppers

### M-1 Wake the blocking event loop from another thread (miniquad: X11, Wayland, macOS)

**Need.** patter parses the child's output on a reader thread and must make
the main thread draw (`PLAN.md` 5.1). With `blocking_event_loop = true`,
`miniquad::window::schedule_update()` only queues a request on a channel;
the loop is blocked in `XNextEvent` (X11), in `poll` on the Wayland fd and
the key-repeat timerfd (Wayland), or in `nextEventMatchingMask:untilDate:
distantFuture` (macOS), and does not return until some OS event arrives. So
output appears only when the mouse moves or a key is pressed.

**Why a show stopper.** Without it, the only working mode is the
non-blocking loop (vsync paced): every frame is drawn 60 times a second even
when idle, so "idle CPU 0%" (M4 acceptance) cannot be met on X11, Steve's
daily driver.

**What patter does now.** macOS: after `schedule_update()`, the waker posts
an `NSApplicationDefined` event (`[NSApp postEvent:atStart:]`, documented as
safe from any thread), which wakes the loop; the next iteration sees the
request and draws. X11 and Wayland: the non-blocking loop
(`blocking_event_loop = false`, `swap_interval = 1`); `PATTER_BLOCKING=1`
forces blocking mode once miniquad can wake.

**Suggested change.** Make `schedule_update()` wake the loop:
- X11: a pipe (or eventfd) created at startup; `schedule_update` writes a
  byte; the loop, instead of a blind `XNextEvent` when nothing is pending,
  `poll`s `ConnectionNumber(display)` and the pipe, drains the pipe, then
  handles pending X events. (Alternatively `XSendEvent` of a `ClientMessage`
  to the window from a second display connection; the pipe is simpler and
  needs no X calls off the main thread.)
- Wayland: add the same pipe as a third `pollfd` next to the display fd and
  the key-repeat timerfd.
- macOS: post an application-defined `NSEvent` (as patter does now; moving it
  into miniquad removes patter's Objective-C call).
- Keep the request channel; the wake is only to end the wait.

## Needed for M4 behaviour (not blocking acceptance)

### M-2 Change the window title at runtime (miniquad)

**Need.** OSC 0/2 set the title (shells show the directory, vim the file).
miniquad 0.4.11 takes the title only from `Conf::window_title`.
**Now.** macOS: patter sets it with `[[view window] setTitle:]`. X11/Wayland:
the title stays "patter". **Change.** `window::set_window_title(&str)`
(X11 `XStoreName` + `_NET_WM_NAME`, Wayland `xdg_toplevel_set_title`, macOS
`setTitle:`).

### M-3 Focus in/out events (miniquad)

**Need.** Focus reporting (DEC mode 1004, vim and tmux use it), the hollow
cursor when unfocused, stopping the blink timer when unfocused. miniquad
0.4.11's `EventHandler` has no focus callback. **Now.** The window is always
treated as focused; mode 1004 sends nothing. **Change.** `window_focus_event(
focused: bool)` (X11 `FocusIn`/`FocusOut`, Wayland `wl_keyboard.enter/leave`,
macOS `windowDidBecomeKey`/`windowDidResignKey`).

### M-4 Scale-factor changes (miniquad)

**Need.** Moving the window to a monitor with another scale must recompute
the font size (`PLAN.md` 8.2). **Now.** patter checks `dpi_scale()` on every
resize event (macOS sends one when the backing scale changes; X11 has a
single scale). **Change.** A `scale_changed_event(scale)` would make this
explicit.

### M-7 `delete_texture` leaves a stale binding cache entry (miniquad GL backend)

**Bug.** `GlContext::delete_texture` deletes the GL texture but leaves its
name in the texture binding cache (`cache.clear_texture_bindings()` is
commented out there). GL reuses freed names, so the next texture created can
get the same name; the cache then believes it is bound, skips
`glBindTexture`, and the new texture's storage and uploads go to whatever is
really bound. Symptoms: "texture unloadable" from macOS's GL, glyphs
missing or wrong after a font change. Found by patter's GPU check (which
recreates textures for every scene). **Now.** patter never deletes a
texture: atlas pages and offscreen targets are reused when their size
matches, other textures are kept unused (`MiniquadRenderer::retired`).
**Change.** In `delete_texture`, reset every cache slot holding that name
(or call `clear_texture_bindings`); the same check is worth doing for
buffers and render passes. Turbo Ferret's renderer may be exposed too if it
deletes textures (font atlas resets).

### M-8 macOS activation and the "minimized" events (miniquad)

**Bugs.** (1) The window started behind the terminal that launched it:
miniquad activates with `NSRunningApplication activateWithOptions:
IgnoringOtherApps`, an option macOS 14+ ignores. (2) `window_minimized_event`
/ `window_restored_event` do not mean minimized: on macOS they fire when the
window resigns / becomes key **and when it moves** (`windowDidMove:` calls
`window_minimized_event`); on X11 they are FocusOut / FocusIn. patter
stopped drawing while "minimized", so after a move (macOS) or in any
unfocused window (X11) typed text seemed not to arrive. **Now.** patter
calls `[NSApp activateIgnoringOtherApps:YES]` (deprecated, still effective
on macOS 15.8, unlike the cooperative `activate`) and orders its window
front on the first frame, and ignores both events. **Change.** Activate with
`activateIgnoringOtherApps:` (or launch through LaunchServices); remove the
`window_minimized_event` call from `windowDidMove:`; report focus as focus
(M-3) and minimizing only from `windowDidMiniaturize:` / X11 `UnmapNotify`
/ the Wayland toplevel state.

## turbo-ferret-ttf

### T-3 Fonts in a collection other than the first (`.ttc`)

**Need.** `Font::parse` uses the first font of a `.ttc`. On macOS the
monospace system fonts are collections (Menlo.ttc holds Regular, Bold,
Italic, Bold Italic), so patter can only use Menlo Regular and synthesizes
bold and italic. **Change.** `Font::parse_index(data, index)` and a
`collection_len(data)`; patter's discovery already reads every font's
`name` table and would index them.

### T-4 CFF outlines (`.otf`)

**Need.** Many fonts ship only as `.otf` with PostScript outlines (several
system CJK fonts on macOS, Noto Sans CJK on Linux, some coding fonts).
patter refuses them with a message. **Change.** A Type 2 charstring
interpreter producing the outline (cubic curves split into quadratics, or a
`cubic_to` in `OutlineSink` and `Raster`); about 600 lines (`PLAN.md` 8.1).

### T-2 OS/2, post and name tables (optional)

patter parses these itself (`crates/patter-font/src/sfnt.rs`, about 200
lines, bounds-checked and fuzzed). Moving them into `turbo-ferret-ttf` would
let both projects share them; nothing in patter is blocked.

### T-5 Color glyphs (M7)

`sbix` (Apple Color Emoji) and `CBDT`/`CBLC` (Noto Color Emoji) bitmaps, then
`COLR` v0 (`PLAN.md` 8.7). patter can do this on its own from `Font::data()`;
listed in case it belongs upstream.

## Later milestones (listed early so they can be planned together)

- **M-5 Clipboard (M5).** macOS: miniquad's clipboard is a stub; patter will
  use `NSPasteboard` itself. X11: no PRIMARY selection (`PLAN.md` D-7: a
  miniquad patch adding `clipboard_get/set` for PRIMARY).
- **M-6 IME preedit.** No preedit (composition) events in miniquad; committed
  text works.
