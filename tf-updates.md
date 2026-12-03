# Changes patter needs in Turbo Ferret and its window backend

*Started 2026-11-30 at M4. Each entry says what, why patter needs it, how
patter copes until then, and a suggested change. "Show stopper" means an M4
acceptance criterion cannot be met without it. Done items shrink to one
line under "At a glance"; their write-ups are removed.*

**Since 2026-12-03 (D-102) patter carries its own copy of miniquad** in
`crates/patter-miniquad`: miniquad 0.4.11, cut down to X11 and Wayland with
OpenGL (`VENDORED.md` there says where it came from). patter no longer
depends on the crate from crates.io, so the miniquad items below (M-n) are
patter's own to fix, in its tree. They stay listed here until they are
fixed. None of the open ones is fixed yet; the one change made to the copy
so far is that the X11 clipboard's text, a `static mut` upstream, is behind
a lock.

The items also still describe upstream miniquad 0.4.11, which Turbo
Ferret's demo backend (`turbo-ferret-miniquad`) uses and stays on, should
Steve want them there. Turbo Ferret is not involved in patter's copy:
patter draws Turbo Ferret's popups with its own renderers.

**On macOS patter does not use miniquad at all.** It has had its own AppKit
window and Metal renderer since D-52 (2026-11-30), and the miniquad
fallback there (`PATTER_BACKEND=miniquad`) was removed on 2026-12-03
(D-104). M-8 and the macOS halves of M-1, M-2 and M-5 no longer concern
patter; their text is kept for upstream. On X11, patter takes miniquad's
"minimized"/"restored" events as focus out/in (D-54), which covers M-3
there until the copy has real focus events.

## At a glance (2026-12-03)

Open, most important first:

| Item | What | Blocks |
|---|---|---|
| M-1 | Wake miniquad's blocking loop from another thread | idle CPU 0% on X11/Wayland (M4 acceptance) |
| T-7 | Fonts over shared or mapped bytes | memory: 295 MB resident once an Apple emoji is shown (85 MB without); index scans peak at 440 MB |
| M-3 | Focus in/out events | focus reporting, hollow cursor on X11/Wayland (D-54 approximates) |
| M-2 | Set the window title at runtime | OSC 0/2 on X11/Wayland |
| M-8 | macOS activation and the "minimized" events | not patter's any more: the macOS fallback is gone (D-104). Upstream only |
| M-7 | `delete_texture` leaves a stale binding | nothing (patter never deletes textures) |
| M-9 | `schedule_update` from another thread can panic the main loop (`try_lock().unwrap()`) | nothing now (patter no longer calls it on X11/Wayland); it comes back with M-1 |
| M-10 | Whether a key event types text (Num Lock) | keypad digits as text under the kitty keyboard protocol on X11/Wayland |
| M-4 | Scale-factor change event | nothing (patter checks on resize) |
| M-5, M-6 | PRIMARY / clipboard, IME preedit | nothing in patter now; Turbo Ferret's own use |
| T-6 | Small font items (UI face in a `.ttc`, name language, copies) | nothing |
| T-8 | Emoji ligatures (`GSUB`, `morx`) could move into `turbo-ferret-ttf` | nothing (patter has its own, D-67) |
| U-1 to U-5, U-8, U-9 | Turbo Ferret UI papercuts (U-1 now also: shortcuts in menu items; U-8: a message window to read; U-9: a menu opened low loses its top) | nothing (workarounds in `popups.rs`) |

Done (kept here as one line each; the details are in Turbo Ferret's
`design/decisions-and-status.md` and patter's D-65):

- **T-2** OS/2, post and name tables, **T-3** faces of a `.ttc`, **T-4** CFF
  outlines, **T-5** color glyphs (sbix, CBDT, COLR v0), **U-7** UI fallback
  fonts: Turbo Ferret `7c44927` (2026-12-01). patter uses all of them (T-5
  since M7: D-66 to D-68).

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

**What patter does now.** X11 and Wayland: the non-blocking loop
(`blocking_event_loop = false`, `swap_interval = 1`); `PATTER_BLOCKING=1`
forces blocking mode once the copy can wake. macOS: patter's own window
wakes through a run-loop source and does not use miniquad. (While patter
had the macOS fallback, its waker posted an `NSApplicationDefined` event
after `schedule_update()`, `[NSApp postEvent:atStart:]`, documented as safe
from any thread; the loop woke, saw the request and drew.)

**Suggested change.** Make `schedule_update()` wake the loop:
- X11: a pipe (or eventfd) created at startup; `schedule_update` writes a
  byte; the loop, instead of a blind `XNextEvent` when nothing is pending,
  `poll`s `ConnectionNumber(display)` and the pipe, drains the pipe, then
  handles pending X events. (Alternatively `XSendEvent` of a `ClientMessage`
  to the window from a second display connection; the pipe is simpler and
  needs no X calls off the main thread.)
- Wayland: add the same pipe as a third `pollfd` next to the display fd and
  the key-repeat timerfd.
- macOS (upstream only; patter's copy has no macOS code): post an
  application-defined `NSEvent`, as patter's fallback did.
- Keep the request channel; the wake is only to end the wait.

## Needed for M4 behaviour (not blocking acceptance)

### M-2 Change the window title at runtime (miniquad)

**Need.** OSC 0/2 set the title (shells show the directory, vim the file).
miniquad 0.4.11 takes the title only from `Conf::window_title`.
**Now.** X11/Wayland: the title stays "patter". (macOS: patter's own
window sets it; the fallback did with `[[view window] setTitle:]`.)
**Change.** `window::set_window_title(&str)`
(X11 `XStoreName` + `_NET_WM_NAME`, Wayland `xdg_toplevel_set_title`, macOS
`setTitle:`).

### M-3 Focus in/out events (miniquad)

**Need.** Focus reporting (DEC mode 1004, vim and tmux use it), the hollow
cursor when unfocused, stopping the blink timer when unfocused. miniquad
0.4.11's `EventHandler` has no focus callback. **Now.** X11: miniquad's
"minimized" / "restored" events are taken as focus out / in (D-54, see
M-8). Wayland: the window is always treated as focused; mode 1004 sends
nothing. **Change.** `window_focus_event(
focused: bool)` (X11 `FocusIn`/`FocusOut`, Wayland `wl_keyboard.enter/leave`,
macOS `windowDidBecomeKey`/`windowDidResignKey`).

### M-4 Scale-factor changes (miniquad)

**Need.** Moving the window to a monitor with another scale must recompute
the font size (`PLAN.md` 8.2). **Now.** patter checks `dpi_scale()` on every
resize event (X11 has a single scale; on macOS, where miniquad sends one
when the backing scale changes, patter no longer uses it). **Change.** A
`scale_changed_event(scale)` would make this explicit.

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
buffers and render passes. Turbo Ferret's own renderer works around it
since `7c44927` (it leaves its white texture bound after each submission);
the miniquad bug itself is still there.

### M-8 macOS activation and the "minimized" events (miniquad)

**Not patter's any more** (2026-12-03, D-104): the macOS fallback that
needed this is gone, so the macOS part below describes upstream miniquad
and what patter did while it had the fallback; on X11 the two events are
still taken as focus (M-3).

**Bugs.** (1) The window started behind the terminal that launched it:
miniquad activates with `NSRunningApplication activateWithOptions:
IgnoringOtherApps`, an option macOS 14+ ignores. (2) `window_minimized_event`
/ `window_restored_event` do not mean minimized: on macOS they fire when the
window resigns / becomes key **and when it moves** (`windowDidMove:` calls
`window_minimized_event`); on X11 they are FocusOut / FocusIn. patter
stopped drawing while "minimized", so after a move (macOS) or in any
unfocused window (X11) typed text seemed not to arrive. **Then.** patter's
fallback called `[NSApp activateIgnoringOtherApps:YES]` (deprecated, still
effective on macOS 15.8, unlike the cooperative `activate`), ordered its
window front on the first frame and ignored both events. **Now.** On X11
the two events are focus (M-3). **Change.** Activate with
`activateIgnoringOtherApps:` (or launch through LaunchServices); remove the
`window_minimized_event` call from `windowDidMove:`; report focus as focus
(M-3) and minimizing only from `windowDidMiniaturize:` / X11 `UnmapNotify`
/ the Wayland toplevel state.

### M-9 `schedule_update` from another thread can panic the main loop (miniquad: X11, Wayland)

**Bug** (found by review, 2026-12-01; by reading, not seen). The X11 and
Wayland main loops read miniquad's shared display state with
`native_display().try_lock().unwrap()`, once per loop iteration and once
per event (`linux_x11.rs`, `linux_wayland.rs`). `window::schedule_update()`
takes the same lock with `lock()` and sends on a channel while holding it.
Called from another thread (which is its purpose), it can hold the lock at
the moment the main loop's `try_lock` runs: `WouldBlock`, the `unwrap`
panics, the window is gone. Rare (the lock is held some 60 ns per wake),
but a terminal wakes thousands of times a second under output. **Now.**
patter calls `schedule_update` only when miniquad's loop blocks
(`PATTER_BLOCKING=1`); by default the loop on X11/Wayland does not block
(M-1) and the call did nothing there anyway. **Change.** `lock()` instead
of `try_lock().unwrap()` in the main loops (or keep the wake flag in an
atomic outside the mutex). Needed before M-1 is useful: a blocking loop is
woken exactly this way.

### M-10 Whether a key types (miniquad: X11, Wayland)

**Missing** (the fourth review, 2026-12-02). Under the kitty keyboard
protocol a key that types text sends the text unless the program asked for
every key as an escape code (flag 8); only keys that type nothing get the
protocol's codes. For the keypad that depends on Num Lock, and miniquad's
key event does not say: the key code is the keypad's either way, and the
text, if any, comes as a separate event afterwards. **Now.** patter sends
the keypad's code on X11 and Wayland (`CSI 57404 u` for `5`), Num Lock on
or off, so a program that pushed flag 1 and does not know those codes gets
no digits from the keypad; on macOS, where the keypad always types, the
key is left to its text event (`patter-session` `keys.rs`, D-101).
**Change.** Either the Num Lock state in the key event's modifiers, or the
key's text with the key event.

## turbo-ferret-ttf

### T-7 Fonts over shared or mapped bytes (memory)

**Need.** `Apple Color Emoji.ttc` is 188 MB (eight `sbix` strikes, 20 to
160 pixels per em, for about 3,700 glyphs). `Font::parse_index` takes a
`Vec<u8>`, so patter reads the whole file into memory: resident memory goes
from about 85 MB to 295 MB at the first emoji on screen (measured
2026-12-01, macOS 15, Metal), although what is read is one strike's PNGs
for the glyphs shown, a few megabytes. CJK fonts are 7 to 30 MB each and
pay the same way, less dramatically. Building the font index reads every
font file whole too: a first scan on macOS peaks at about 440 MB resident
(it was 870 MB while each face of a collection took its own copy; patter
now reads the file again per face). **Now.** Fallback fonts are read only
when first needed (D-65), so a session without emoji does not pay.
**Change.** A way to build a `Font` over bytes it does not own, e.g.
`Font::parse_shared(data: Arc<dyn AsRef<[u8]> + Send + Sync>, index)` (or
`Font` generic over `D: AsRef<[u8]>`). patter would then map the file
(`mmap` in `patter-platform`, which may use `unsafe`), and the system
would page in only what is read. It also removes T-6's copies (one shared
buffer for every face of a collection, and for the UI's copy).

### T-8 Emoji ligatures (optional)

patter follows a color font's ligatures for one emoji cluster
(`crates/patter-font/src/seq.rs`, about 640 lines with tests): `GSUB`
ligature lookups (types 4 and 7) for Noto Color Emoji and Twemoji, and
`morx` state machines (non-contextual, ligature and contextual subtables)
for Apple Color Emoji. It reads the tables from `Font::data()` with its own
table directory reader. If Turbo Ferret wants emoji sequences in UI text
(`TtfFace` draws one glyph per `char` today), this could move upstream as
`Font::ligature(&[char]) -> Option<u16>`; patter would then drop its copy.
Tested against fontTools' listing of a Noto subset and Apple's own glyph
names (D-67).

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
  per face, and a UI fallback font is held twice (patter's and the UI's).
  The UI also gets a fresh copy of every added fallback for each new window
  scale (the loader hands the bytes over again and `TtfBackend::open`
  compares and copies them): one emoji typed in the search bar on macOS
  copies Apple Color Emoji (188 MB) once per scale. An `Arc<[u8]>` (or
  `Rc`) way in would share one copy (found in the post-M8 review).

## Turbo Ferret UI (found while building M6's popups)

None blocks patter; each has a workaround in `crates/patter/src/popups.rs`.

- **U-1 Disabled menu items and shortcuts.** `StringItemSource` cannot
  mark an item disabled, and an item is one text: no place for the key
  that does the same. patter left unavailable items out at first (Copy
  without a selection); since D-83 it has its own `SelectItemSource` and
  row widget (`MenuSource`, `MenuRow`: a copy of `SelectItemWidget` with a
  second, right-aligned text, and `set_disabled` on the row). A `disabled`
  flag and a `shortcut` text on `StringItem`, drawn by the default item
  widget, would replace both.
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
- **U-8 A message to read.** `show_message`'s text field scrolls when the
  window is smaller than the text, but nothing shows it (no scroll bar)
  and no key reaches it (the focus is on the button). patter says so in
  the title and scrolls the field itself (`Popups::scroll_text`). A scroll
  bar when the text overflows, and the arrow and page keys scrolling the
  text of a message window, would do it there. Also: a third button (or
  per-window button ids) for About's Copy, which patter makes out of
  "cancel" (U-4).
- **U-9 A menu at a position can lose its top.** `PopupAlignment::at(p,
  Align::Bottom)` puts a menu that does not fit below `p` at `p.y - h`,
  also when that is above the root (a context menu opened in the lower
  two thirds of an 80×24 terminal: its first entries were cut off).
  patter sets the menu's rectangle itself after `show_menu`
  (`menu_origin`: below, else above, else moved up just enough). In
  `aligned_rect`, clamping `y` to `0..=root.h - h` after choosing the side
  would do it (the horizontal direction is clamped already).
- **U-6 Without `std`/`png`.** Settled: `png` is on since D-65 (through
  `turbo-ferret-ttf`'s default feature), so skins could use images; patter
  keeps its flat skin generated from the terminal's colors by choice.

## Later milestones (listed early so they can be planned together)

- **M-5 Clipboard (M5).** macOS: miniquad's clipboard is a stub (patter's
  native backend uses `NSPasteboard`). X11: no PRIMARY selection in
  miniquad; patter now keeps its own X connection for it (D-59), so a
  miniquad patch would only matter to Turbo Ferret.
- **M-6 IME preedit.** No preedit (composition) events in miniquad; committed
  text works. patter's native macOS backend has full input methods (D-53);
  this matters for X11/Wayland and Turbo Ferret.
