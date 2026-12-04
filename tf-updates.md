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
fixed. Fixed in the copy so far (see "Done" below): M-1 and M-9 (the event
loop waits and any thread can wake it, D-105), M-2 (the title, D-106), M-3
(focus, D-108), M-10 (the keypad, D-109) and M-7 (texture deletion,
D-110); M-4 (a scale event) is closed as not needed. None is open. The
copy's other changes, its review's among them (D-111 to D-122), are in
its `VENDORED.md`.

The items also still describe upstream miniquad 0.4.11, which Turbo
Ferret's demo backend (`turbo-ferret-miniquad`) uses and stays on, should
Steve want them there. Turbo Ferret is not involved in patter's copy:
patter draws Turbo Ferret's popups with its own renderers.

**On macOS patter does not use miniquad at all.** It has had its own AppKit
window and Metal renderer since D-52 (2026-11-30), and the miniquad
fallback there (`PATTER_BACKEND=miniquad`) was removed on 2026-12-03
(D-104). M-8 and the macOS half of M-5 no longer concern
patter; their text is kept for upstream.

## At a glance (2026-12-04)

Open, most important first:

| Item | What | Blocks |
|---|---|---|
| M-8 | macOS activation and the "minimized" events | not patter's any more: the macOS fallback is gone (D-104). Upstream only |
| M-5, M-6 | PRIMARY / clipboard, IME preedit | nothing in patter now; Turbo Ferret's own use |

Closed by Steve (2026-12-04): T-8 stays in patter (`seq.rs` now shares
its table readers with the ligature shaper, D-149); M-5, M-6 and M-8 stay
upstream's, Turbo Ferret's demo staying on upstream miniquad ("it is just
a demo"). Below, their text is kept for reference.

Done (kept here as one line each; the details are in Turbo Ferret's
`design/decisions-and-status.md` and patter's D-65 and D-105 to D-110):

- **T-6** the UI's face in a `.ttc`, names in English first, no copies;
  **T-7** fonts over shared or mapped bytes; **U-1** disabled menu items
  and shortcuts, **U-2** the menu's keys, **U-3** a message as wide as its
  text, **U-4** a message's own buttons, **U-5** what a widget listener
  hears (documented), **U-8** a message's text scrolls by keys (and shows
  a scroll bar with patter's skin), **U-9** a menu kept in the window:
  Turbo Ferret's deviations 72 to 77 (2026-12-04). patter uses all of them
  (D-139: its fonts mapped; D-140: the popups' workarounds gone).
- **T-2** OS/2, post and name tables, **T-3** faces of a `.ttc`, **T-4** CFF
  outlines, **T-5** color glyphs (sbix, CBDT, COLR v0), **U-7** UI fallback
  fonts: Turbo Ferret `7c44927` (2026-12-01). patter uses all of them (T-5
  since M7: D-66 to D-68).
- **M-1** Wake the waiting event loop from another thread: in patter's
  copy, `crates/patter-miniquad/src/native/wake.rs` (D-105, 2026-12-03).
  The loops wait on the display and on a pipe that `schedule_update`
  writes to. Both wait by default (idle CPU 0%, the M4 criterion): X11
  since D-105, Wayland since D-120, once it had been run under sway.
- **M-9** `schedule_update` from another thread could panic the main loop:
  with M-1, same file (D-105, 2026-12-03). It takes no lock now, and the
  loops take the display's with `lock()`, not `try_lock().unwrap()`.
- **M-2** The window title at runtime: in patter's copy,
  `window::set_window_title` (D-106, 2026-12-03; X11
  `Xutf8SetWMProperties` and `_NET_WM_NAME`, Wayland
  `xdg_toplevel.set_title` or libdecor's), with the title cleaned of
  control characters and cut to 1024 characters. Upstream still takes a
  title only from `Conf::window_title`, and panics on a NUL in it.
- **M-3** Focus in and out: in patter's copy,
  `EventHandler::window_focus_event(focused)` (D-108, 2026-12-03; X11
  `FocusIn`/`FocusOut` without those of a keyboard grab, Wayland the
  keyboard entering and leaving), told on changes only. Upstream calls
  `window_restored_event` and `window_minimized_event` for these, grabs
  included.
- **M-10** Whether a keypad key types: in patter's copy the key is named
  by what it does now (D-109, 2026-12-03; `keypad_now` in `native.rs`):
  `Kp7` while it types a 7, `Home` with Num Lock off, on X11 and Wayland.
  Upstream says `Kp7` either way.
- **M-7** `delete_texture` left the texture's name in the binding cache:
  in patter's copy, `GlCache::forget_texture` (D-110, 2026-12-03); the
  OpenGL renderer deletes what it no longer uses. Upstream still has it
  (the `clear_texture_bindings` call in `delete_texture` is commented
  out); Turbo Ferret's own renderer works around it since `7c44927` by
  leaving its white texture bound after each submission.
- **M-4** A scale-change event: closed as not needed (2026-12-03, in the
  copy's review). patter's `Resize` comes with every change of scale: the
  copy's Wayland backend always sends one with a new scale (the review's
  F10 test checks it), and X11 has one scale for a window's life.
  Upstream has such an event on macOS only.

## Show stoppers

None open; M-1 was the only one.

**Upstream miniquad 0.4.11 still has M-1 and M-9**, and Turbo Ferret's demo
backend (`turbo-ferret-miniquad`) uses it. The change to offer is the
copy's `crates/patter-miniquad/src/native/wake.rs` and the loops' use of it
(`turn` in `linux_x11.rs`, `poll_new_event` in `linux_wayland.rs`).
Upstream's macOS loop, which the copy does not have, needs a wake of its
own (an application-defined `NSEvent` posted to `NSApp`).

## Needed for M4 behaviour (not blocking acceptance)

### M-8 macOS activation and the "minimized" events (miniquad)

**Not patter's any more** (2026-12-03, D-104): the macOS fallback that
needed this is gone, so the macOS part below describes upstream miniquad
and what patter did while it had the fallback; patter's copy has a focus
event now and neither of the two (M-3, done).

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
window front on the first frame and ignored both events. **Change.** Activate with
`activateIgnoringOtherApps:` (or launch through LaunchServices); remove the
`window_minimized_event` call from `windowDidMove:`; report focus as focus
(M-3) and minimizing only from `windowDidMiniaturize:` / X11 `UnmapNotify`
/ the Wayland toplevel state.

## turbo-ferret-ttf

### T-8 Emoji ligatures (closed: stays in patter)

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

## Turbo Ferret UI (found while building M6's popups)

All done (see "At a glance"); one settled:

- **U-6 Without `std`/`png`.** Settled: `png` is on since D-65 (through
  `turbo-ferret-ttf`'s default feature), so skins could use images; patter
  keeps its flat skin generated from the terminal's colors by choice.

## Later milestones (listed early so they can be planned together)

- **M-5 Clipboard (M5).** macOS: miniquad's clipboard is a stub (patter's
  native backend uses `NSPasteboard`). X11: no PRIMARY selection in
  miniquad; patter now keeps its own X connection for it (D-59), so a
  miniquad patch would only matter to Turbo Ferret.
- **M-6 IME preedit.** Done on Wayland in patter's copy (D-154):
  `EventHandler::ime_preedit_event` and `ime_commit_event`, and
  `window::set_ime_area`, through text-input v3. X11 has none (no XIM).
  patter's native macOS backend has full input methods (D-53).
