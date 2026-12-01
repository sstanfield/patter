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

**Done in Turbo Ferret** (2026-12-01, `7c44927`, its hand-off
`tf-tonight-done.md`): T-2, T-3, T-4, T-5 and U-7, all used by patter
except T-5, which is M7's work (D-65 says what patter does with each).
Kept below for the record. Open: T-6.

### T-6 Small font items found while using T-2 to T-4 (not blocking)

- **The UI's face in a collection.** `TtfBackend::open` parses the first
  face of a file, so UI text uses face 0 of a `.ttc` even when the
  terminal's regular face is another one (a family whose Regular is not
  first). A face index in the path (`file.ttc#2`) or a way to register a
  parsed `Font` would let the UI use the same face. patter shows the first
  face until then.
- **Name language.** `Font::name` prefers any Windows Unicode record over a
  Mac Roman English one, so a few Apple fonts (Al Tarikh, Al Nile) report
  their family in Arabic and cannot be named in a configuration in English.
  Preferring English on any platform before other languages would fix it.
  (patter's old `sfnt.rs` made the same choice.)
- **Copies.** `TtfBackend` copies the file it opens, and `Font::parse_index`
  takes the bytes by value: reading the faces of a collection copies it once
  per face, and a UI fallback font is held twice (patter's and the UI's). An
  `Arc<[u8]>` (or `Rc`) way in would share one copy.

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

## Turbo Ferret UI (found while building M6's popups)

None blocks patter; each has a workaround in `crates/patter/src/popups.rs`.

- **U-1 Disabled menu items.** `StringItemSource` cannot mark an item
  disabled; patter leaves unavailable items out (Copy without a selection).
  A `disabled` flag on `StringItem` would let menus keep a stable shape.
- **U-2 Menu keyboard.** A menu's `SelectList` never has the focus, so the
  host forwards Up/Down/Enter/Esc itself (as `turbo-ferret-miniquad` does).
  Giving the list the focus when a menu opens would remove that.
- **U-3 Message window width.** `show_message` sizes the window from the
  text field's default preferred width, so any line wraps at about 180
  logical pixels. patter widens the field afterwards (`widen_message`,
  an estimate from the character count). Measuring the longest line, up to
  a fraction of the root, would do it properly.
- **U-4 Button labels.** `MessageButtons` has fixed sets whose labels come
  from language strings shared by every window; patter rewrites
  `TBMessageWindow.ok`/`.cancel` before each `show_message`. Per-window
  labels in `MessageSettings` would be cleaner.
- **U-5 Listeners and bubbling.** Per-widget listeners hear only events
  whose original target is their widget, not events bubbling through it
  (menus and message windows answer through their target by bubbling).
  patter uses a global listener. Worth a sentence in the docs, or calling
  per-widget listeners while bubbling.
- **U-6 Without `std`/`png`.** With `default-features = false` (as patter
  uses it) there is no image decoder, so skins are flat colors only. A
  `no_std` PNG path, or skins drawing borders from colors, would allow a
  nicer look.
- **U-7 UI text fallback.** UI text has no fallback font: a character the
  UI font lacks is skipped. Matters for file names and search text in other
  scripts.

## Later milestones (listed early so they can be planned together)

- **M-5 Clipboard (M5).** macOS: miniquad's clipboard is a stub (patter's
  native backend uses `NSPasteboard`). X11: no PRIMARY selection in
  miniquad; patter now keeps its own X connection for it (D-59), so a
  miniquad patch would only matter to Turbo Ferret.
- **M-6 IME preedit.** No preedit (composition) events in miniquad; committed
  text works. patter's native macOS backend has full input methods (D-53);
  this matters for X11/Wayland and Turbo Ferret.
