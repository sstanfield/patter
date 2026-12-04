//! The native macOS backend (decision D-52): an AppKit window whose view is
//! backed by a `CAMetalLayer` (drawn by `patter-render-metal`), the
//! application's own run loop, and the system pasteboard.
//!
//! Everything here runs on the main thread except [`Waker`]s, which signal a
//! run-loop source. That source is scheduled in the common modes, so wakes
//! are handled during live resize and menu tracking too (miniquad's posted
//! events waited until those ended).
//!
//! AppKit calls back into the view while the application is busy (it sets
//! the window size, which resizes the view at once). Events are therefore
//! queued and delivered one at a time: whatever arrives while the
//! application runs is delivered when it returns ([`post`]).
//!
//! Keys go to the application first; a key it does not use goes to AppKit's
//! text input system (`interpretKeyEvents`), which types it, composes it
//! with a dead key, or hands it to an input method (the view is an
//! `NSTextInputClient`). While an input method composes, keys go to it
//! directly and the composition is sent as [`PlatformEvent::Preedit`].
//!
//! Draws are paced by a display link (macOS 14+): a draw requested within a
//! refresh of the last one waits for the next refresh ([`draw_now`]).

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate, NSApplicationTerminateReply,
    NSBackingStoreType, NSCursor, NSEvent, NSEventModifierFlags, NSEventType, NSMenu, NSMenuItem, NSPasteboard,
    NSPasteboardTypeString, NSResponder, NSTextInputClient, NSView, NSViewLayerContentsPlacement,
    NSViewLayerContentsRedrawPolicy, NSWindow, NSWindowDelegate, NSWindowOcclusionState, NSWindowStyleMask,
};
use objc2_core_foundation::{
    CFRetained, CFRunLoop, CFRunLoopSource, CFRunLoopSourceContext, CGSize, kCFRunLoopCommonModes,
};
use objc2_core_graphics::{CGColorSpace, kCGColorSpaceSRGB};
use objc2_foundation::{
    NSArray, NSAttributedString, NSAttributedStringKey, NSNotFound, NSNotification, NSObject, NSObjectProtocol,
    NSPoint, NSRange, NSRangePointer, NSRect, NSRunLoop, NSRunLoopCommonModes, NSSize, NSString, NSUInteger,
};
use objc2_quartz_core::{CADisplayLink, CALayer, CAMetalLayer};

use crate::{
    App, Clipboard, ClipboardKind, CursorIcon, Gpu, KeyCode, MemoryClipboard, MetalSurface, Mods, MouseButton,
    Platform, PlatformEvent, Waker, WindowConfig, is_function_key_char,
};

enum Msg {
    Event(PlatformEvent),
    Draw,
}

struct State {
    app: Box<dyn App>,
    plat: Box<dyn Platform>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    static QUEUE: RefCell<VecDeque<Msg>> = const { RefCell::new(VecDeque::new()) };
    /// A draw was requested and the run-loop source not yet handled.
    static DRAW_PENDING: Cell<bool> = const { Cell::new(false) };
    /// Set by `quit`: nothing more is delivered.
    static QUITTING: Cell<bool> = const { Cell::new(false) };
    static WAKE: RefCell<Option<WakeSource>> = const { RefCell::new(None) };
    /// Paces draws to the display (macOS 14+).
    static LINK: RefCell<Option<Retained<CADisplayLink>>> = const { RefCell::new(None) };
    /// The window can be seen (shared with the renderer).
    static VISIBLE: RefCell<Option<Arc<AtomicBool>>> = const { RefCell::new(None) };
    static LAST_DRAW: Cell<Option<Instant>> = const { Cell::new(None) };
    /// The display's refresh interval (from the display link once it runs).
    static INTERVAL: Cell<Duration> = const { Cell::new(Duration::from_micros(16_667)) };
}

/// Delivers `msg` and everything queued. While the application is running
/// (AppKit called back from inside it), `msg` is queued and the outer `post`
/// delivers it when the application returns. Before the application exists
/// `msg` is dropped: AppKit resizes the view while the window is built, at
/// a scale it does not know yet, and the application reads the real size
/// when it starts (a stale resize once halved the first grid).
///
/// Returns what the application said about `msg` when it was delivered at
/// once (for a key: whether the application used it), `None` when it was
/// queued or dropped.
fn post(msg: Msg) -> Option<bool> {
    if QUITTING.get() {
        return None;
    }
    STATE.with(|s| {
        let Ok(mut guard) = s.try_borrow_mut() else {
            QUEUE.with_borrow_mut(|q| q.push_back(msg));
            return None;
        };
        // The queue is empty here: it only fills while the application
        // runs, and is emptied before it is released.
        let st = guard.as_mut()?;
        let used = deliver(st, msg);
        while let Some(m) = QUEUE.with_borrow_mut(|q| q.pop_front()) {
            if QUITTING.get() {
                break;
            }
            deliver(st, m);
        }
        Some(used)
    })
}

fn deliver(st: &mut State, m: Msg) -> bool {
    match m {
        Msg::Event(ev) => st.app.event(ev, &mut *st.plat),
        Msg::Draw => {
            LAST_DRAW.set(Some(Instant::now()));
            st.app.draw(&mut *st.plat);
            false
        }
    }
}

/// An event, then a draw once the current batch of events is handled.
fn post_event(ev: PlatformEvent) {
    post(Msg::Event(ev));
    request_draw();
}

/// Asks for a draw from the run loop (coalesced until it is drawn). Before
/// the wake source exists (AppKit calling the delegate while the window is
/// set up) nothing is pending: the flag set with nothing signalled made
/// every later request a no-op, and the window was not drawn until another
/// thread woke the loop.
fn request_draw() {
    if DRAW_PENDING.get() {
        return;
    }
    WAKE.with_borrow(|w| {
        if let Some(w) = w {
            DRAW_PENDING.set(true);
            w.signal();
        }
    });
}

/// The run-loop source other threads signal to make the main thread draw.
#[derive(Clone)]
struct WakeSource {
    source: CFRetained<CFRunLoopSource>,
    run_loop: CFRetained<CFRunLoop>,
}

// SAFETY: CFRunLoopSourceSignal and CFRunLoopWakeUp are documented as
// callable from any thread, and those are the only calls made through these
// handles off the main thread (`signal`); CF reference counting is atomic.
unsafe impl Send for WakeSource {}
// SAFETY: as for `Send`: `signal` is the only method, and it is thread-safe.
unsafe impl Sync for WakeSource {}

/// Draw at once, or wait for the display's next refresh? At once when the
/// last frame is at least a refresh old (so a key typed after a pause shows
/// without waiting), before the first frame, and when the window is hidden
/// (the display link may not fire then, and the application's draw must
/// still run: it notices the child's exit, the title, the bell).
fn draw_now(since_last: Option<Duration>, interval: Duration, visible: bool) -> bool {
    !visible || since_last.is_none_or(|d| d >= interval)
}

/// The wake source fired: a draw was requested here, or another thread
/// woke the main thread.
fn draw_requested() {
    let waiting = LINK.with_borrow(|link| {
        let link = link.as_ref()?;
        let visible = VISIBLE.with_borrow(|v| v.as_ref().is_none_or(|v| v.load(Ordering::Acquire)));
        if draw_now(LAST_DRAW.get().map(|t| t.elapsed()), INTERVAL.get(), visible) {
            return None;
        }
        DRAW_PENDING.set(true);
        link.setPaused(false);
        Some(())
    });
    if waiting.is_none() {
        DRAW_PENDING.set(false);
        post(Msg::Draw);
    }
}

impl WakeSource {
    fn new() -> WakeSource {
        unsafe extern "C-unwind" fn perform(_info: *mut c_void) {
            draw_requested();
        }
        let mut ctx = CFRunLoopSourceContext {
            version: 0,
            info: std::ptr::null_mut(),
            retain: None,
            release: None,
            copyDescription: None,
            equal: None,
            hash: None,
            schedule: None,
            cancel: None,
            perform: Some(perform),
        };
        // SAFETY: `ctx` is a valid version-0 context (CF copies it); the
        // callback ignores `info`, which is null.
        let source = unsafe { CFRunLoopSource::new(None, 0, &mut ctx) }.expect("CFRunLoopSourceCreate");
        let run_loop = CFRunLoop::main().expect("main run loop");
        // SAFETY: reading an immutable CoreFoundation constant.
        let common = unsafe { kCFRunLoopCommonModes };
        run_loop.add_source(Some(&source), common);
        WakeSource { source, run_loop }
    }

    fn signal(&self) {
        self.source.signal();
        self.run_loop.wake_up();
    }
}

struct ViewIvars {
    layer: Retained<CAMetalLayer>,
    cursor: Cell<CursorIcon>,
    /// A live resize is in progress (shared with the renderer).
    live_resize: Arc<AtomicBool>,
    /// The text an input method is composing.
    marked: RefCell<String>,
    /// The modifiers of the key being interpreted (text typed by it gets them).
    key_mods: Cell<Option<Mods>>,
    /// A key handed to the text system without being offered to the
    /// application first (it arrived while text was marked). If the text
    /// system gives it back as a command, the application gets it then.
    unoffered: Cell<Option<PlatformEvent>>,
    /// The cursor cell in framebuffer pixels (x, y, w, h), for input methods.
    ime_area: Cell<[f64; 4]>,
}

define_class!(
    // SAFETY: NSView has no subclassing requirements beyond calling super
    // where overridden methods need it (setFrameSize:, done below);
    // `PatterView` does not implement Drop.
    #[unsafe(super(NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = ViewIvars]
    struct PatterView;

    impl PatterView {
        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        /// Top-left origin, as the platform's coordinates are.
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method_id(makeBackingLayer))]
        fn make_backing_layer(&self) -> Retained<CALayer> {
            Retained::into_super(self.ivars().layer.clone())
        }

        #[unsafe(method(wantsUpdateLayer))]
        fn wants_update_layer(&self) -> bool {
            true
        }

        #[unsafe(method(setFrameSize:))]
        fn set_frame_size(&self, size: NSSize) {
            // SAFETY: the superclass method with its own argument.
            let () = unsafe { msg_send![super(self), setFrameSize: size] };
            self.resized();
        }

        #[unsafe(method(viewDidChangeBackingProperties))]
        fn did_change_backing_properties(&self) {
            self.resized();
        }

        /// While the user drags the window's edge, frames are presented with
        /// AppKit's resize (no stretched or misplaced contents).
        #[unsafe(method(viewWillStartLiveResize))]
        fn will_start_live_resize(&self) {
            // SAFETY: the superclass method, no arguments.
            let () = unsafe { msg_send![super(self), viewWillStartLiveResize] };
            self.ivars().live_resize.store(true, Ordering::Release);
        }

        #[unsafe(method(viewDidEndLiveResize))]
        fn did_end_live_resize(&self) {
            // SAFETY: the superclass method, no arguments.
            let () = unsafe { msg_send![super(self), viewDidEndLiveResize] };
            self.ivars().live_resize.store(false, Ordering::Release);
            request_draw();
        }

        /// The display link: the next refresh is due.
        #[unsafe(method(displayLinkFired:))]
        fn display_link_fired(&self, link: &CADisplayLink) {
            link.setPaused(true);
            let interval = link.targetTimestamp() - link.timestamp();
            if interval.is_finite() && interval > 0.001 && interval < 0.1 {
                INTERVAL.set(Duration::from_secs_f64(interval));
            }
            if DRAW_PENDING.replace(false) {
                post(Msg::Draw);
            }
        }

        #[unsafe(method(resetCursorRects))]
        fn reset_cursor_rects(&self) {
            let cursor = match self.ivars().cursor.get() {
                CursorIcon::Default => NSCursor::arrowCursor(),
                CursorIcon::Text => NSCursor::IBeamCursor(),
                CursorIcon::Pointer => NSCursor::pointingHandCursor(),
            };
            self.addCursorRect_cursor(self.bounds(), &cursor);
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            self.key(event);
        }

        /// A modifier key alone: down or up, from whether that key's own
        /// (device-dependent) bit is now set, so releasing one of two held
        /// Shift keys is a release.
        #[unsafe(method(flagsChanged:))]
        fn flags_changed(&self, event: &NSEvent) {
            let f = event.modifierFlags();
            let Some(bit) = modifier_key_bit(event.keyCode()) else { return };
            let (key, mods) = (KeyCode::Modifier, mods(f));
            post(Msg::Event(if f.0 & bit != 0 {
                PlatformEvent::Key { key, mods, repeat: false }
            } else {
                PlatformEvent::KeyUp { key, mods }
            }));
        }

        #[unsafe(method(keyUp:))]
        fn key_up(&self, event: &NSEvent) {
            post_event(PlatformEvent::KeyUp { key: key(event.keyCode()), mods: mods(event.modifierFlags()) });
        }

        /// Control chords (Ctrl+Tab and the like) go to the terminal, not to
        /// AppKit's keyboard navigation; Cmd chords go to the menu first.
        #[unsafe(method(performKeyEquivalent:))]
        fn perform_key_equivalent(&self, event: &NSEvent) -> bool {
            let f = event.modifierFlags();
            let ctrl = f.contains(NSEventModifierFlags::Control) && !f.contains(NSEventModifierFlags::Command);
            if ctrl {
                self.key(event);
            }
            ctrl
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            self.button(event, MouseButton::Left, true);
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            self.button(event, MouseButton::Left, false);
        }

        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, event: &NSEvent) {
            self.button(event, MouseButton::Right, true);
        }

        #[unsafe(method(rightMouseUp:))]
        fn right_mouse_up(&self, event: &NSEvent) {
            self.button(event, MouseButton::Right, false);
        }

        #[unsafe(method(otherMouseDown:))]
        fn other_mouse_down(&self, event: &NSEvent) {
            self.button(event, other_button(event), true);
        }

        #[unsafe(method(otherMouseUp:))]
        fn other_mouse_up(&self, event: &NSEvent) {
            self.button(event, other_button(event), false);
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, event: &NSEvent) {
            // Not followed by a draw: moving the pointer changes nothing drawn.
            let (x, y) = self.position(event);
            post(Msg::Event(PlatformEvent::MouseMove { x, y, mods: mods(event.modifierFlags()) }));
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            self.dragged(event);
        }

        #[unsafe(method(rightMouseDragged:))]
        fn right_mouse_dragged(&self, event: &NSEvent) {
            self.dragged(event);
        }

        #[unsafe(method(otherMouseDragged:))]
        fn other_mouse_dragged(&self, event: &NSEvent) {
            self.dragged(event);
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, event: &NSEvent) {
            // In notches: wheels give lines (one per notch); trackpads give
            // points, about 10 to a notch.
            let (mut dx, mut dy) = (event.scrollingDeltaX(), event.scrollingDeltaY());
            if event.hasPreciseScrollingDeltas() {
                dx /= 10.0;
                dy /= 10.0;
            }
            post_event(PlatformEvent::Wheel { dx: dx as f32, dy: dy as f32, mods: mods(event.modifierFlags()) });
        }
    }

    unsafe impl NSObjectProtocol for PatterView {}

    // Text input: what AppKit's text system calls while interpreting a key
    // the application did not use, or while an input method composes.
    unsafe impl NSTextInputClient for PatterView {
        #[unsafe(method(insertText:replacementRange:))]
        fn insert_text(&self, string: &AnyObject, _replacement: NSRange) {
            self.commit(&text_of(string));
        }

        /// Commands (moveUp:, insertNewline:, ...): for a key the application
        /// was offered and did not use, nothing to do. A key that came while
        /// text was marked and that the text system does not compose (Return
        /// after a dead key: `insertText:` of the accent, then
        /// `insertNewline:`) goes to the application now.
        #[unsafe(method(doCommandBySelector:))]
        fn do_command_by_selector(&self, _selector: Sel) {
            if let Some(ev) = self.ivars().unoffered.take() {
                post(Msg::Event(ev));
            }
        }

        #[unsafe(method(setMarkedText:selectedRange:replacementRange:))]
        fn set_marked_text(&self, string: &AnyObject, _selected: NSRange, _replacement: NSRange) {
            let text = text_of(string);
            *self.ivars().marked.borrow_mut() = text.clone();
            post_event(PlatformEvent::Preedit(text));
        }

        /// The composition is accepted as it stands.
        #[unsafe(method(unmarkText))]
        fn unmark_text(&self) {
            let text = self.ivars().marked.borrow().clone();
            self.commit(&text);
        }

        #[unsafe(method(selectedRange))]
        fn selected_range(&self) -> NSRange {
            NSRange::new(NSNotFound as NSUInteger, 0)
        }

        #[unsafe(method(markedRange))]
        fn marked_range(&self) -> NSRange {
            let len = self.ivars().marked.borrow().encode_utf16().count();
            if len == 0 { NSRange::new(NSNotFound as NSUInteger, 0) } else { NSRange::new(0, len) }
        }

        #[unsafe(method(hasMarkedText))]
        fn has_marked_text(&self) -> bool {
            !self.ivars().marked.borrow().is_empty()
        }

        #[unsafe(method_id(attributedSubstringForProposedRange:actualRange:))]
        fn attributed_substring(&self, _range: NSRange, _actual: NSRangePointer) -> Option<Retained<NSAttributedString>> {
            None
        }

        #[unsafe(method_id(validAttributesForMarkedText))]
        fn valid_attributes_for_marked_text(&self) -> Retained<NSArray<NSAttributedStringKey>> {
            NSArray::new()
        }

        /// Where the input method shows its candidates: the cursor cell, in
        /// screen coordinates.
        #[unsafe(method(firstRectForCharacterRange:actualRange:))]
        fn first_rect_for_character_range(&self, _range: NSRange, _actual: NSRangePointer) -> NSRect {
            let [x, y, w, h] = self.ivars().ime_area.get();
            let s = self.scale();
            let local = NSRect::new(NSPoint::new(x / s, y / s), NSSize::new(w / s, h / s));
            let in_window = self.convertRect_toView(local, None);
            self.window().map_or(in_window, |win| win.convertRectToScreen(in_window))
        }

        #[unsafe(method(characterIndexForPoint:))]
        fn character_index_for_point(&self, _point: NSPoint) -> NSUInteger {
            NSNotFound as NSUInteger
        }
    }
);

/// The text of an `NSString` or `NSAttributedString` (input methods send
/// either).
fn text_of(string: &AnyObject) -> String {
    if let Some(a) = string.downcast_ref::<NSAttributedString>() {
        utf16_text(&a.string())
    } else if let Some(s) = string.downcast_ref::<NSString>() {
        utf16_text(s)
    } else {
        String::new()
    }
}

/// An `NSString`'s text from its UTF-16 units, unpaired surrogates left
/// out. Not `NSString::to_string`: for a string that is not valid UTF-16
/// (an input method can send one) `UTF8String` is NULL, which objc2 turns
/// into a slice (undefined behaviour; an abort in debug builds, the whole
/// string lost in release builds).
fn utf16_text(s: &NSString) -> String {
    // (Every index is below the string's length.)
    let units = (0..s.length()).map(|i| s.characterAtIndex(i));
    char::decode_utf16(units).filter_map(Result::ok).collect()
}

impl PatterView {
    fn new(
        mtm: MainThreadMarker,
        frame: NSRect,
        layer: Retained<CAMetalLayer>,
        live_resize: Arc<AtomicBool>,
    ) -> Retained<PatterView> {
        let this = Self::alloc(mtm).set_ivars(ViewIvars {
            layer,
            cursor: Cell::new(CursorIcon::Default),
            live_resize,
            marked: RefCell::new(String::new()),
            key_mods: Cell::new(None),
            unoffered: Cell::new(None),
            ime_area: Cell::new([0.0; 4]),
        });
        // SAFETY: NSView's designated initializer.
        unsafe { msg_send![super(this), initWithFrame: frame] }
    }

    fn scale(&self) -> f64 {
        self.window().map_or(1.0, |w| w.backingScaleFactor())
    }

    /// The framebuffer size in pixels.
    fn pixels(&self) -> (u32, u32) {
        let (b, s) = (self.bounds(), self.scale());
        ((b.size.width * s).round().max(1.0) as u32, (b.size.height * s).round().max(1.0) as u32)
    }

    /// The view's size or scale changed: size the drawables to match and
    /// draw at once (during a live resize nothing else would draw).
    fn resized(&self) {
        let (w, h) = self.size_layer();
        post(Msg::Event(PlatformEvent::Resize { width: w, height: h }));
        post(Msg::Draw);
    }

    /// Sizes the layer's drawables to the view; returns the size in pixels.
    fn size_layer(&self) -> (u32, u32) {
        let (w, h) = self.pixels();
        let layer = &self.ivars().layer;
        layer.setContentsScale(self.scale());
        layer.setDrawableSize(CGSize { width: f64::from(w), height: f64::from(h) });
        (w, h)
    }

    fn position(&self, event: &NSEvent) -> (f32, f32) {
        let p = self.convertPoint_fromView(event.locationInWindow(), None);
        let s = self.scale();
        ((p.x * s) as f32, (p.y * s) as f32)
    }

    /// A key went down. The application sees it first; if it does not use
    /// it, AppKit's text system does (typing, dead keys, input methods).
    /// While an input method composes, the key goes to it alone.
    ///
    /// Assumes keys do not arrive while the application is running (AppKit
    /// does not deliver key events from inside our callbacks): a queued key
    /// would have no answer yet, and its text would be typed regardless.
    fn key(&self, event: &NSEvent) {
        let m = mods(event.modifierFlags());
        let ev = PlatformEvent::Key { key: key(event.keyCode()), mods: m, repeat: event.isARepeat() };
        if self.ivars().marked.borrow().is_empty() {
            if post(Msg::Event(ev)) == Some(true) {
                request_draw();
                return;
            }
        } else {
            self.ivars().unoffered.set(Some(ev));
        }
        self.ivars().key_mods.set(Some(m));
        self.interpretKeyEvents(&NSArray::from_slice(&[event]));
        self.ivars().key_mods.set(None);
        self.ivars().unoffered.set(None);
        request_draw();
    }

    /// Text is typed: the composition (if any) ends, and each character goes
    /// to the application with the modifiers of the key that typed it.
    fn commit(&self, text: &str) {
        if !self.ivars().marked.take().is_empty() {
            post(Msg::Event(PlatformEvent::Preedit(String::new())));
        }
        let mods = self.ivars().key_mods.get().unwrap_or_default();
        for ch in text.chars().filter(|c| !is_function_key_char(*c)) {
            post(Msg::Event(PlatformEvent::Text { ch, mods }));
        }
        request_draw();
    }

    fn dragged(&self, event: &NSEvent) {
        let (x, y) = self.position(event);
        post_event(PlatformEvent::MouseMove { x, y, mods: mods(event.modifierFlags()) });
    }

    fn button(&self, event: &NSEvent, button: MouseButton, down: bool) {
        let (x, y) = self.position(event);
        let mods = mods(event.modifierFlags());
        post_event(if down {
            PlatformEvent::MouseDown { button, x, y, mods }
        } else {
            PlatformEvent::MouseUp { button, x, y, mods }
        });
    }
}

fn other_button(event: &NSEvent) -> MouseButton {
    if event.buttonNumber() == 2 { MouseButton::Middle } else { MouseButton::Other }
}

/// The device-dependent modifier bit of a modifier key (IOKit's
/// `NX_DEVICE*KEYMASK`), by virtual key code.
fn modifier_key_bit(code: u16) -> Option<usize> {
    Some(match code {
        0x3B => 0x0001, // left Control
        0x38 => 0x0002, // left Shift
        0x3C => 0x0004, // right Shift
        0x37 => 0x0008, // left Command
        0x36 => 0x0010, // right Command
        0x3A => LEFT_OPTION,
        0x3D => RIGHT_OPTION,
        0x3E => 0x2000, // right Control
        _ => return None,
    })
}

/// Device-dependent modifier bits (IOKit's `NX_DEVICELALTKEYMASK` and
/// `NX_DEVICERALTKEYMASK`): which Option key is down.
const LEFT_OPTION: usize = 0x20;
const RIGHT_OPTION: usize = 0x40;

fn mods(f: NSEventModifierFlags) -> Mods {
    let alt = f.contains(NSEventModifierFlags::Option);
    Mods {
        shift: f.contains(NSEventModifierFlags::Shift),
        ctrl: f.contains(NSEventModifierFlags::Control),
        alt,
        logo: f.contains(NSEventModifierFlags::Command),
        left_alt: alt && f.0 & LEFT_OPTION != 0,
        right_alt: alt && f.0 & RIGHT_OPTION != 0,
    }
}

/// A platform-neutral key for a macOS virtual key code (`kVK_*`, the
/// positions of a US keyboard, as miniquad mapped them).
fn key(code: u16) -> KeyCode {
    const CHARS: &[(u16, char)] = &[
        (0x00, 'a'),
        (0x01, 's'),
        (0x02, 'd'),
        (0x03, 'f'),
        (0x04, 'h'),
        (0x05, 'g'),
        (0x06, 'z'),
        (0x07, 'x'),
        (0x08, 'c'),
        (0x09, 'v'),
        (0x0B, 'b'),
        (0x0C, 'q'),
        (0x0D, 'w'),
        (0x0E, 'e'),
        (0x0F, 'r'),
        (0x10, 'y'),
        (0x11, 't'),
        (0x12, '1'),
        (0x13, '2'),
        (0x14, '3'),
        (0x15, '4'),
        (0x16, '6'),
        (0x17, '5'),
        (0x18, '='),
        (0x19, '9'),
        (0x1A, '7'),
        (0x1B, '-'),
        (0x1C, '8'),
        (0x1D, '0'),
        (0x1E, ']'),
        (0x1F, 'o'),
        (0x20, 'u'),
        (0x21, '['),
        (0x22, 'i'),
        (0x23, 'p'),
        (0x25, 'l'),
        (0x26, 'j'),
        (0x27, '\''),
        (0x28, 'k'),
        (0x29, ';'),
        (0x2A, '\\'),
        (0x2B, ','),
        (0x2C, '/'),
        (0x2D, 'n'),
        (0x2E, 'm'),
        (0x2F, '.'),
        (0x31, ' '),
        (0x32, '`'),
    ];
    if let Some(&(_, c)) = CHARS.iter().find(|(k, _)| *k == code) {
        return KeyCode::Char(c);
    }
    match code {
        0x24 => KeyCode::Enter,
        0x30 => KeyCode::Tab,
        0x33 => KeyCode::Backspace,
        0x35 => KeyCode::Escape,
        0x36..=0x3E => KeyCode::Modifier,
        0x41 => KeyCode::KpDecimal,
        0x43 => KeyCode::KpMultiply,
        0x45 => KeyCode::KpAdd,
        0x4B => KeyCode::KpDivide,
        0x4C => KeyCode::KpEnter,
        0x4E => KeyCode::KpSubtract,
        0x51 => KeyCode::KpEqual,
        0x52..=0x59 => KeyCode::KpDigit((code - 0x52) as u8),
        0x5B => KeyCode::KpDigit(8),
        0x5C => KeyCode::KpDigit(9),
        0x7A => KeyCode::F(1),
        0x78 => KeyCode::F(2),
        0x63 => KeyCode::F(3),
        0x76 => KeyCode::F(4),
        0x60 => KeyCode::F(5),
        0x61 => KeyCode::F(6),
        0x62 => KeyCode::F(7),
        0x64 => KeyCode::F(8),
        0x65 => KeyCode::F(9),
        0x6D => KeyCode::F(10),
        0x67 => KeyCode::F(11),
        0x6F => KeyCode::F(12),
        0x69 => KeyCode::F(13),
        0x6B => KeyCode::F(14),
        0x71 => KeyCode::F(15),
        0x6A => KeyCode::F(16),
        0x40 => KeyCode::F(17),
        0x4F => KeyCode::F(18),
        0x50 => KeyCode::F(19),
        0x5A => KeyCode::F(20),
        0x72 => KeyCode::Insert, // Help, where Insert is on a PC keyboard
        0x73 => KeyCode::Home,
        0x74 => KeyCode::PageUp,
        0x75 => KeyCode::Delete,
        0x77 => KeyCode::End,
        0x79 => KeyCode::PageDown,
        0x7B => KeyCode::Left,
        0x7C => KeyCode::Right,
        0x7D => KeyCode::Down,
        0x7E => KeyCode::Up,
        _ => KeyCode::Other,
    }
}

struct DelegateIvars {
    visible: Arc<AtomicBool>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements; `Delegate` does not
    // implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = DelegateIvars]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl NSApplicationDelegate for Delegate {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn did_finish_launching(&self, _: &NSNotification) {
            let mtm = self.mtm();
            let app = NSApplication::sharedApplication(mtm);
            // An unbundled program is not brought forward on its own.
            #[allow(deprecated)]
            app.activateIgnoringOtherApps(true);
            if let Some(w) = app.windows().firstObject() {
                w.makeKeyAndOrderFront(None);
            }
        }

        /// Cmd+Q, logging out, restarting: the application decides (it may
        /// ask first). If it quit, the answer is "now": cancelling would
        /// abort the user's log out.
        #[unsafe(method(applicationShouldTerminate:))]
        fn should_terminate(&self, _: &NSApplication) -> NSApplicationTerminateReply {
            post_event(PlatformEvent::QuitRequested);
            if QUITTING.get() {
                NSApplicationTerminateReply::TerminateNow
            } else {
                NSApplicationTerminateReply::TerminateCancel
            }
        }
    }

    unsafe impl NSWindowDelegate for Delegate {
        #[unsafe(method(windowShouldClose:))]
        fn window_should_close(&self, _: &NSWindow) -> bool {
            post_event(PlatformEvent::QuitRequested);
            false
        }

        #[unsafe(method(windowDidBecomeKey:))]
        fn did_become_key(&self, _: &NSNotification) {
            post_event(PlatformEvent::Focus(true));
        }

        #[unsafe(method(windowDidResignKey:))]
        fn did_resign_key(&self, _: &NSNotification) {
            post_event(PlatformEvent::Focus(false));
        }

        #[unsafe(method(windowDidChangeOcclusionState:))]
        fn did_change_occlusion_state(&self, notification: &NSNotification) {
            let Some(window) = notification.object().and_then(|o| o.downcast::<NSWindow>().ok()) else { return };
            let visible = window.occlusionState().contains(NSWindowOcclusionState::Visible);
            self.ivars().visible.store(visible, Ordering::Release);
            if visible {
                request_draw();
            }
        }
    }
);

impl Delegate {
    fn new(mtm: MainThreadMarker, visible: Arc<AtomicBool>) -> Retained<Delegate> {
        let this = Self::alloc(mtm).set_ivars(DelegateIvars { visible });
        // SAFETY: NSObject's initializer.
        unsafe { msg_send![super(this), init] }
    }
}

/// The application menu: Hide, Hide Others, Quit; a Window menu with
/// Minimize. Everything else reaches the terminal (Close would be Quit
/// again: there is one window).
fn menu(mtm: MainThreadMarker) -> Retained<NSMenu> {
    let item = |title: &str, action: Sel, key: &str| {
        // SAFETY: the actions are standard responder-chain selectors that
        // NSApplication and NSWindow implement.
        unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &NSString::from_str(title),
                Some(action),
                &NSString::from_str(key),
            )
        }
    };
    let bar = NSMenu::new(mtm);
    let app_menu = NSMenu::new(mtm);
    app_menu.addItem(&item("Hide patter", sel!(hide:), "h"));
    let others = item("Hide Others", sel!(hideOtherApplications:), "h");
    others.setKeyEquivalentModifierMask(NSEventModifierFlags::Command | NSEventModifierFlags::Option);
    app_menu.addItem(&others);
    app_menu.addItem(&NSMenuItem::separatorItem(mtm));
    app_menu.addItem(&item("Quit patter", sel!(terminate:), "q"));
    let window_menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str("Window"));
    window_menu.addItem(&item("Minimize", sel!(performMiniaturize:), "m"));
    for sub in [app_menu, window_menu] {
        let holder = NSMenuItem::new(mtm);
        holder.setSubmenu(Some(&sub));
        bar.addItem(&holder);
    }
    bar
}

/// The main screen's scale factor (2 on Retina), before any window exists.
pub fn main_screen_scale() -> f32 {
    let Some(mtm) = MainThreadMarker::new() else { return 1.0 };
    let scale = objc2_app_kit::NSScreen::mainScreen(mtm).map_or(1.0, |s| s.backingScaleFactor());
    if scale.is_finite() && scale > 0.0 { scale as f32 } else { 1.0 }
}

/// The user's locale as the system has it (`en_US`, `de_CH`), from the
/// language and region settings.
pub fn system_locale() -> Option<String> {
    let id = objc2_foundation::NSLocale::currentLocale().localeIdentifier().to_string();
    (!id.is_empty()).then_some(id)
}

/// True if `path` is a Finder alias: a regular file of any name that the
/// system resolves to another file when it is opened (what
/// `NSURLIsAliasFileKey` says; it is true for a symbolic link as well).
/// False when the system cannot say (no such file, a name that is not
/// UTF-8). Needs no window and may be called from any thread.
pub fn is_alias_file(path: &std::path::Path) -> bool {
    let Some(path) = path.to_str() else { return false };
    objc2::rc::autoreleasepool(|_| {
        let url = objc2_foundation::NSURL::fileURLWithPath(&NSString::from_str(path));
        let mut value: Option<Retained<AnyObject>> = None;
        // SAFETY: `value` is the place for any object (`id *`), which is
        // what the method stores, retained; the key is one of Foundation's
        // own constants, read here and never changed.
        let found = unsafe { url.getResourceValue_forKey_error(&mut value, objc2_foundation::NSURLIsAliasFileKey) };
        // The value of this key is a Boolean NSNumber.
        let number = value.and_then(|v| v.downcast::<objc2_foundation::NSNumber>().ok());
        found.is_ok() && number.is_some_and(|n| n.boolValue())
    })
}

/// True if the file has an "Open with" of its own (the Finder's Get Info:
/// the extended attribute `com.apple.LaunchServices.OpenWith`, which tar
/// and zip keep), so `open` hands it to that application, not its type's;
/// or if that cannot be told.
pub fn has_own_opener(path: &std::path::Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(c) = std::ffi::CString::new(path.as_os_str().as_bytes()) else { return true };
    // SAFETY: both strings are NUL-terminated and live for the call; a
    // null buffer of size 0 asks only for the value's size.
    let n = unsafe {
        libc::getxattr(c.as_ptr(), c"com.apple.LaunchServices.OpenWith".as_ptr(), std::ptr::null_mut(), 0, 0, 0)
    };
    n >= 0
}

pub fn run(cfg: WindowConfig, make: impl FnOnce(&mut dyn Platform, Gpu) -> Box<dyn App> + 'static) {
    let mtm = MainThreadMarker::new().expect("patter must run on the main thread");
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
    app.setMainMenu(Some(&menu(mtm)));

    let visible = Arc::new(AtomicBool::new(true));
    let delegate = Delegate::new(mtm, visible.clone());
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));

    let layer = CAMetalLayer::new();
    // Colors are sRGB (as themes write them); the system converts for the
    // display.
    // SAFETY: reading an immutable CoreGraphics constant.
    let srgb = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }));
    layer.setColorspace(srgb.as_deref());
    layer.setFramebufferOnly(true);
    layer.setOpaque(true);

    let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(f64::from(cfg.width), f64::from(cfg.height)));
    let style = NSWindowStyleMask::Titled
        | NSWindowStyleMask::Closable
        | NSWindowStyleMask::Miniaturizable
        | NSWindowStyleMask::Resizable;
    // SAFETY: a standard titled window; it is kept alive by `MacPlatform`
    // and not released when closed (set just below).
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            frame,
            style,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    // SAFETY: Rust owns the window (a `Retained`); AppKit must not release
    // it a second time when it closes.
    unsafe { window.setReleasedWhenClosed(false) };
    window.setTitle(&NSString::from_str(&cfg.title));
    window.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    window.setAcceptsMouseMovedEvents(true);

    let live_resize = Arc::new(AtomicBool::new(false));
    let view = PatterView::new(mtm, frame, layer.clone(), live_resize.clone());
    view.setWantsLayer(true);
    view.setLayerContentsRedrawPolicy(NSViewLayerContentsRedrawPolicy::DuringViewResize);
    view.setLayerContentsPlacement(NSViewLayerContentsPlacement::TopLeft);
    window.setContentView(Some(&view));
    window.makeFirstResponder(Some(&view));
    window.center();
    window.makeKeyAndOrderFront(None);
    view.size_layer();

    let wake = WakeSource::new();
    WAKE.with_borrow_mut(|w| *w = Some(wake.clone()));
    VISIBLE.with_borrow_mut(|v| *v = Some(visible.clone()));
    if let Some(fps) = window.screen().map(|s| s.maximumFramesPerSecond()).filter(|f| *f > 0) {
        INTERVAL.set(Duration::from_secs_f64(1.0 / fps as f64));
    }
    if view.respondsToSelector(sel!(displayLinkWithTarget:selector:)) {
        // SAFETY: the view implements `displayLinkFired:` with the argument
        // the display link passes; the link is invalidated before the view
        // goes away (end of `run`).
        let link = unsafe { view.displayLinkWithTarget_selector(&view, sel!(displayLinkFired:)) };
        link.setPaused(true);
        // SAFETY: the main run loop and a run-loop mode constant.
        unsafe { link.addToRunLoop_forMode(&NSRunLoop::mainRunLoop(), NSRunLoopCommonModes) };
        LINK.with_borrow_mut(|l| *l = Some(link));
    }
    let mut plat = MacPlatform {
        mtm,
        window: window.clone(),
        view: view.clone(),
        clipboard: Pasteboard::new(NSPasteboard::generalPasteboard()),
        title: cfg.title,
        wake,
    };
    let gpu = Gpu::Metal(MetalSurface { layer, visible, live_resize });
    let user = make(&mut plat, gpu);
    STATE.with_borrow_mut(|s| *s = Some(State { app: user, plat: Box::new(plat) }));
    request_draw();

    app.run();

    // `quit` stopped the loop. Drop the application (and its renderer)
    // while the window still exists.
    QUITTING.set(true);
    if let Some(link) = LINK.with_borrow_mut(|l| l.take()) {
        link.invalidate();
    }
    let state = STATE.with_borrow_mut(|s| s.take());
    drop(state);
    window.orderOut(None);
    window.setDelegate(None);
    app.setDelegate(None);
    drop(delegate);
}

/// The system pasteboard (in-process: no `pbcopy`), with the last text set
/// kept in memory (the primary selection lives only there).
struct Pasteboard {
    board: Retained<NSPasteboard>,
    memory: MemoryClipboard,
}

impl Pasteboard {
    fn new(board: Retained<NSPasteboard>) -> Pasteboard {
        Pasteboard { board, memory: MemoryClipboard::default() }
    }
}

impl Clipboard for Pasteboard {
    fn set(&mut self, kind: ClipboardKind, text: &str) {
        self.memory.set(kind, text);
        if kind == ClipboardKind::Clipboard {
            self.board.clearContents();
            // SAFETY: reading an immutable AppKit constant.
            self.board.setString_forType(&NSString::from_str(text), unsafe { NSPasteboardTypeString });
        }
    }

    /// The clipboard is the system pasteboard only: if it holds no text
    /// (an image was copied since), there is nothing to paste, not patter's
    /// older text.
    fn get(&mut self, kind: ClipboardKind) -> Option<String> {
        match kind {
            ClipboardKind::Clipboard => {
                // SAFETY: reading an immutable AppKit constant.
                let string_type = unsafe { NSPasteboardTypeString };
                self.board.stringForType(string_type).map(|s| s.to_string())
            }
            ClipboardKind::Primary => self.memory.get(kind),
        }
    }

    fn has_primary(&self) -> bool {
        false
    }
}

struct MacPlatform {
    mtm: MainThreadMarker,
    window: Retained<NSWindow>,
    view: Retained<PatterView>,
    clipboard: Pasteboard,
    title: String,
    wake: WakeSource,
}

impl Platform for MacPlatform {
    fn dpi_scale(&self) -> f32 {
        self.window.backingScaleFactor() as f32
    }

    fn framebuffer_size(&self) -> (u32, u32) {
        self.view.pixels()
    }

    fn set_title(&mut self, title: &str) {
        if title != self.title {
            self.title = title.to_string();
            self.window.setTitle(&NSString::from_str(title));
        }
    }

    fn set_cursor_icon(&mut self, icon: CursorIcon) {
        if self.view.ivars().cursor.replace(icon) != icon {
            self.window.invalidateCursorRectsForView(&self.view);
        }
    }

    fn set_ime_area(&mut self, x: i32, y: i32, w: u32, h: u32) {
        let area = [f64::from(x), f64::from(y), f64::from(w), f64::from(h)];
        if self.view.ivars().ime_area.replace(area) != area
            && let Some(ctx) = self.view.inputContext()
        {
            ctx.invalidateCharacterCoordinates();
        }
    }

    fn quit(&mut self) {
        QUITTING.set(true);
        let app = NSApplication::sharedApplication(self.mtm);
        app.stop(None);
        // `stop` takes effect after the next event: send one.
        let event =
            NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(
                NSEventType::ApplicationDefined,
                NSPoint::new(0.0, 0.0),
                NSEventModifierFlags::empty(),
                0.0,
                0,
                None,
                0,
                0,
                0,
            );
        if let Some(event) = event {
            app.postEvent_atStart(&event, false);
        }
    }

    fn waker(&self) -> Waker {
        let wake = self.wake.clone();
        Waker::new(move || wake.signal())
    }

    fn clipboard(&mut self) -> &mut dyn Clipboard {
        &mut self.clipboard
    }

    fn open_url(&mut self, url: &str) {
        crate::open_url_with("open", url);
    }

    fn open_path(&mut self, path: &std::path::Path, reveal: bool) {
        crate::open_path(path, reveal);
    }

    fn set_content_size(&mut self, width: u32, height: u32) {
        let s = self.window.backingScaleFactor().max(0.01);
        self.window.setContentSize(NSSize::new(f64::from(width) / s, f64::from(height) / s));
    }

    fn window_system(&self) -> &'static str {
        "AppKit"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Recorder(std::rc::Rc<RefCell<Vec<String>>>);

    impl App for Recorder {
        fn event(&mut self, ev: PlatformEvent, _: &mut dyn Platform) -> bool {
            self.0.borrow_mut().push(match &ev {
                PlatformEvent::Key { key, .. } => format!("key {key:?}"),
                PlatformEvent::Wheel { dy, .. } => format!("wheel {dy}"),
                ev => format!("{ev:?}"),
            });
            // AppKit calling back while the application is busy (it does
            // when the application sets the window size).
            if let PlatformEvent::Wheel { .. } = ev {
                assert_eq!(post(Msg::Event(PlatformEvent::Resize { width: 2, height: 2 })), None);
                self.0.borrow_mut().push(String::from("wheel handled"));
            }
            matches!(ev, PlatformEvent::Key { .. })
        }
        fn draw(&mut self, _: &mut dyn Platform) {
            self.0.borrow_mut().push(String::from("draw"));
        }
    }

    struct NoPlatform(MemoryClipboard);

    impl Platform for NoPlatform {
        fn dpi_scale(&self) -> f32 {
            1.0
        }
        fn framebuffer_size(&self) -> (u32, u32) {
            (1, 1)
        }
        fn set_title(&mut self, _: &str) {}
        fn set_cursor_icon(&mut self, _: CursorIcon) {}
        fn set_ime_area(&mut self, _: i32, _: i32, _: u32, _: u32) {}
        fn quit(&mut self) {}
        fn waker(&self) -> Waker {
            Waker::new(|| {})
        }
        fn clipboard(&mut self) -> &mut dyn Clipboard {
            &mut self.0
        }
        fn open_url(&mut self, _: &str) {}
        fn open_path(&mut self, _: &std::path::Path, _: bool) {}
        fn set_content_size(&mut self, _: u32, _: u32) {}
        fn window_system(&self) -> &'static str {
            "AppKit"
        }
    }

    /// Text from the input system with an unpaired surrogate keeps the
    /// rest (it aborted debug builds and lost the whole string in release).
    #[test]
    fn text_with_an_unpaired_surrogate_keeps_the_rest() {
        let units: [u16; 7] = [0x61, 0x62, 0xD800, 0x63, 0xD83D, 0xDE00, 0x64];
        // SAFETY: `units` is seven UTF-16 code units, copied by NSString.
        let s = unsafe {
            NSString::initWithCharacters_length(
                <NSString as objc2::AnyThread>::alloc(),
                std::ptr::NonNull::from(&units).cast(),
                units.len(),
            )
        };
        assert_eq!(text_of(&s), "abc😀d");
        assert_eq!(text_of(&NSString::from_str("plain é 中")), "plain é 中");
    }

    /// A draw asked for before the wake source exists is not recorded as
    /// pending (nothing was signalled: later requests were then no-ops).
    #[test]
    fn a_draw_requested_before_the_wake_source_exists_is_not_pending() {
        assert!(WAKE.with_borrow(|w| w.is_none()));
        DRAW_PENDING.set(false);
        request_draw();
        assert!(!DRAW_PENDING.get());
    }

    /// Events from before the application exists are dropped (a resize at
    /// the wrong scale once reached it); events posted while it runs are
    /// delivered after the current one, in order.
    #[test]
    fn events_are_delivered_one_at_a_time_and_only_to_an_application() {
        assert_eq!(post(Msg::Event(PlatformEvent::Resize { width: 644, height: 376 })), None);
        let log = std::rc::Rc::new(RefCell::new(Vec::new()));
        let app = Box::new(Recorder(log.clone()));
        STATE.with_borrow_mut(|s| *s = Some(State { app, plat: Box::new(NoPlatform(MemoryClipboard::default())) }));
        let wheel = PlatformEvent::Wheel { dx: 0.0, dy: 1.0, mods: Mods::default() };
        assert_eq!(post(Msg::Event(wheel)), Some(false));
        let key = PlatformEvent::Key { key: KeyCode::Enter, mods: Mods::default(), repeat: false };
        assert_eq!(post(Msg::Event(key)), Some(true), "the application's answer for a key");
        post(Msg::Draw);
        STATE.with_borrow_mut(|s| *s = None);
        assert_eq!(*log.borrow(), ["wheel 1", "wheel handled", "Resize { width: 2, height: 2 }", "key Enter", "draw"]);
    }

    /// Text goes to the pasteboard and back (a private one: the test must
    /// not touch the user's clipboard).
    #[test]
    fn pasteboard_round_trip() {
        let board = NSPasteboard::pasteboardWithUniqueName();
        let mut pb = Pasteboard::new(board.clone());
        for text in ["plain", "ünïcödé 中文 👍\nsecond line", ""] {
            pb.set(ClipboardKind::Clipboard, text);
            assert_eq!(pb.get(ClipboardKind::Clipboard).as_deref(), Some(text));
            // SAFETY: reading an immutable AppKit constant.
            let direct = board.stringForType(unsafe { NSPasteboardTypeString }).map(|s| s.to_string());
            assert_eq!(direct.as_deref(), Some(text), "not on the system pasteboard");
        }
        pb.set(ClipboardKind::Primary, "primary");
        assert_eq!(pb.get(ClipboardKind::Primary).as_deref(), Some("primary"));
        // SAFETY: `releaseGlobally` takes no arguments and returns nothing;
        // the pasteboard is not used after it.
        let () = unsafe { msg_send![&*board, releaseGlobally] };
    }

    /// A draw waits for the next refresh only if the last one was less than
    /// a refresh ago and the window can be seen.
    #[test]
    fn draws_wait_for_the_display_only_when_frames_come_fast() {
        let ms = Duration::from_millis;
        assert!(draw_now(None, ms(16), true), "first frame");
        assert!(draw_now(Some(ms(500)), ms(16), true), "after a pause: at once (typing latency)");
        assert!(!draw_now(Some(ms(3)), ms(16), true), "within a refresh: wait");
        assert!(draw_now(Some(ms(3)), ms(16), false), "hidden: the display link may never fire");
    }

    /// Which Option key is down comes from the device-dependent bits.
    #[test]
    fn left_and_right_option() {
        let opt = NSEventModifierFlags::Option;
        let m = mods(opt | NSEventModifierFlags(LEFT_OPTION));
        assert!(m.alt && m.left_alt && !m.right_alt);
        let m = mods(opt | NSEventModifierFlags(RIGHT_OPTION));
        assert!(m.alt && !m.left_alt && m.right_alt);
        let m = mods(opt | NSEventModifierFlags(LEFT_OPTION | RIGHT_OPTION));
        assert!(m.left_alt && m.right_alt);
        // A stale side bit without Option itself means nothing.
        let m = mods(NSEventModifierFlags(LEFT_OPTION));
        assert!(!m.alt && !m.left_alt);
    }

    #[test]
    fn keys_map_like_miniquad() {
        assert_eq!(key(0x00), KeyCode::Char('a'));
        assert_eq!(key(0x12), KeyCode::Char('1'));
        assert_eq!(key(0x31), KeyCode::Char(' '));
        assert_eq!(key(0x21), KeyCode::Char('['));
        assert_eq!(key(0x18), KeyCode::Char('='));
        assert_eq!(key(0x60), KeyCode::F(5));
        assert_eq!(key(0x3B), KeyCode::Modifier);
        assert_eq!(key(0x59), KeyCode::KpDigit(7));
        assert_eq!(key(0x5B), KeyCode::KpDigit(8));
        assert_eq!(key(0x52), KeyCode::KpDigit(0));
        assert_eq!(key(0x7E), KeyCode::Up);
    }

    /// Arrows and function keys carry private-use characters, and Return a
    /// control character: none of them is text.
    #[test]
    fn function_key_characters_are_not_text() {
        assert!(is_function_key_char('\u{F700}'));
        assert!(is_function_key_char('\r'));
        assert!(!is_function_key_char('é'));
        assert!(!is_function_key_char(' '));
    }
}
