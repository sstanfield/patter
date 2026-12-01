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

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use objc2::rc::Retained;
use objc2::runtime::{ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate, NSApplicationTerminateReply,
    NSBackingStoreType, NSCursor, NSEvent, NSEventModifierFlags, NSEventType, NSMenu, NSMenuItem, NSPasteboard,
    NSPasteboardTypeString, NSResponder, NSView, NSViewLayerContentsPlacement, NSViewLayerContentsRedrawPolicy,
    NSWindow, NSWindowDelegate, NSWindowOcclusionState, NSWindowStyleMask,
};
use objc2_core_foundation::{
    CFRetained, CFRunLoop, CFRunLoopSource, CFRunLoopSourceContext, CGSize, kCFRunLoopCommonModes,
};
use objc2_core_graphics::{CGColorSpace, kCGColorSpaceSRGB};
use objc2_foundation::{NSNotification, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString};
use objc2_quartz_core::{CALayer, CAMetalLayer};

use crate::{
    App, Clipboard, ClipboardKind, CursorIcon, Gpu, KeyCode, MemoryClipboard, MetalSurface, Mods, MouseButton,
    Platform, PlatformEvent, Waker, WindowConfig,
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
}

/// Delivers `msg` and everything queued. While the application is running
/// (AppKit called back from inside it), `msg` is queued and the outer `post`
/// delivers it when the application returns. Before the application exists
/// `msg` is dropped: AppKit resizes the view while the window is built, at
/// a scale it does not know yet, and the application reads the real size
/// when it starts (a stale resize once halved the first grid).
fn post(msg: Msg) {
    if QUITTING.get() {
        return;
    }
    STATE.with(|s| {
        let Ok(mut guard) = s.try_borrow_mut() else {
            QUEUE.with_borrow_mut(|q| q.push_back(msg));
            return;
        };
        let Some(st) = guard.as_mut() else { return };
        QUEUE.with_borrow_mut(|q| q.push_back(msg));
        while let Some(m) = QUEUE.with_borrow_mut(|q| q.pop_front()) {
            if QUITTING.get() {
                break;
            }
            match m {
                Msg::Event(ev) => st.app.event(ev, &mut *st.plat),
                Msg::Draw => st.app.draw(&mut *st.plat),
            }
        }
    });
}

/// An event, then a draw once the current batch of events is handled.
fn post_event(ev: PlatformEvent) {
    post(Msg::Event(ev));
    request_draw();
}

/// Asks for a draw from the run loop (coalesced).
fn request_draw() {
    if !DRAW_PENDING.replace(true) {
        WAKE.with_borrow(|w| {
            if let Some(w) = w {
                w.signal();
            }
        });
    }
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

impl WakeSource {
    fn new() -> WakeSource {
        unsafe extern "C-unwind" fn perform(_info: *mut c_void) {
            DRAW_PENDING.set(false);
            post(Msg::Draw);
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

        /// A modifier key alone: down or up, from whether its flag is now set.
        #[unsafe(method(flagsChanged:))]
        fn flags_changed(&self, event: &NSEvent) {
            let f = event.modifierFlags();
            let flag = match event.keyCode() {
                0x38 | 0x3C => NSEventModifierFlags::Shift,
                0x3B | 0x3E => NSEventModifierFlags::Control,
                0x3A | 0x3D => NSEventModifierFlags::Option,
                0x37 | 0x36 => NSEventModifierFlags::Command,
                _ => return,
            };
            let (key, mods) = (KeyCode::Modifier, mods(f));
            post(Msg::Event(if f.contains(flag) {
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
            post(Msg::Event(PlatformEvent::MouseMove { x, y }));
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
            // As miniquad reported it: points for trackpads, lines × 10 for
            // wheels with notches.
            let (mut dx, mut dy) = (event.scrollingDeltaX(), event.scrollingDeltaY());
            if !event.hasPreciseScrollingDeltas() {
                dx *= 10.0;
                dy *= 10.0;
            }
            post_event(PlatformEvent::Wheel { dx: dx as f32, dy: dy as f32 });
        }
    }
);

impl PatterView {
    fn new(mtm: MainThreadMarker, frame: NSRect, layer: Retained<CAMetalLayer>) -> Retained<PatterView> {
        let this = Self::alloc(mtm).set_ivars(ViewIvars { layer, cursor: Cell::new(CursorIcon::Default) });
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
        let (w, h) = self.pixels();
        let layer = &self.ivars().layer;
        layer.setContentsScale(self.scale());
        layer.setDrawableSize(CGSize { width: f64::from(w), height: f64::from(h) });
        post(Msg::Event(PlatformEvent::Resize { width: w, height: h }));
        post(Msg::Draw);
    }

    fn position(&self, event: &NSEvent) -> (f32, f32) {
        let p = self.convertPoint_fromView(event.locationInWindow(), None);
        let s = self.scale();
        ((p.x * s) as f32, (p.y * s) as f32)
    }

    /// A key went down: the key, then its text (the order the application
    /// relies on: a key it handles claims the text that follows).
    fn key(&self, event: &NSEvent) {
        let m = mods(event.modifierFlags());
        post(Msg::Event(PlatformEvent::Key { key: key(event.keyCode()), mods: m, repeat: event.isARepeat() }));
        if let Some(ch) = event.characters().and_then(|s| s.to_string().chars().next())
            && !is_function_key_char(ch)
        {
            post(Msg::Event(PlatformEvent::Text { ch, mods: m }));
        }
        request_draw();
    }

    fn dragged(&self, event: &NSEvent) {
        let (x, y) = self.position(event);
        post_event(PlatformEvent::MouseMove { x, y });
    }

    fn button(&self, event: &NSEvent, button: MouseButton, down: bool) {
        let (x, y) = self.position(event);
        post_event(if down {
            PlatformEvent::MouseDown { button, x, y }
        } else {
            PlatformEvent::MouseUp { button, x, y }
        });
    }
}

fn other_button(event: &NSEvent) -> MouseButton {
    if event.buttonNumber() == 2 { MouseButton::Middle } else { MouseButton::Other }
}

/// Characters a key event carries that are not text: control characters
/// (the key event covers them) and the private-use characters AppKit gives
/// arrows and function keys.
fn is_function_key_char(ch: char) -> bool {
    ch.is_control() || ('\u{F700}'..='\u{F8FF}').contains(&ch)
}

fn mods(f: NSEventModifierFlags) -> Mods {
    Mods {
        shift: f.contains(NSEventModifierFlags::Shift),
        ctrl: f.contains(NSEventModifierFlags::Control),
        alt: f.contains(NSEventModifierFlags::Option),
        logo: f.contains(NSEventModifierFlags::Command),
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

        /// Cmd+Q: the application decides (it may ask first) and calls `quit`.
        #[unsafe(method(applicationShouldTerminate:))]
        fn should_terminate(&self, _: &NSApplication) -> NSApplicationTerminateReply {
            post_event(PlatformEvent::QuitRequested);
            NSApplicationTerminateReply::TerminateCancel
        }
    }

    unsafe impl NSWindowDelegate for Delegate {
        #[unsafe(method(windowShouldClose:))]
        fn window_should_close(&self, _: &NSWindow) -> bool {
            post_event(PlatformEvent::QuitRequested);
            false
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
/// Minimize and Close. Everything else reaches the terminal.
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
    window_menu.addItem(&item("Close", sel!(performClose:), "w"));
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

    let view = PatterView::new(mtm, frame, layer.clone());
    view.setWantsLayer(true);
    view.setLayerContentsRedrawPolicy(NSViewLayerContentsRedrawPolicy::DuringViewResize);
    view.setLayerContentsPlacement(NSViewLayerContentsPlacement::TopLeft);
    window.setContentView(Some(&view));
    window.makeFirstResponder(Some(&view));
    window.center();
    window.makeKeyAndOrderFront(None);
    view.resized_layer_only();

    let wake = WakeSource::new();
    WAKE.with_borrow_mut(|w| *w = Some(wake.clone()));
    let mut plat = MacPlatform {
        mtm,
        window: window.clone(),
        view: view.clone(),
        clipboard: Pasteboard::new(NSPasteboard::generalPasteboard()),
        title: cfg.title,
        wake,
    };
    let gpu = Gpu::Metal(MetalSurface { layer, visible });
    let user = make(&mut plat, gpu);
    STATE.with_borrow_mut(|s| *s = Some(State { app: user, plat: Box::new(plat) }));
    request_draw();

    app.run();

    // `quit` stopped the loop. Drop the application (and its renderer)
    // while the window still exists.
    QUITTING.set(true);
    let state = STATE.with_borrow_mut(|s| s.take());
    drop(state);
    window.orderOut(None);
    drop(delegate);
}

impl PatterView {
    /// Sizes the drawables before the first frame (no events: the
    /// application does not exist yet).
    fn resized_layer_only(&self) {
        let (w, h) = self.pixels();
        let layer = &self.ivars().layer;
        layer.setContentsScale(self.scale());
        layer.setDrawableSize(CGSize { width: f64::from(w), height: f64::from(h) });
    }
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

    fn get(&mut self, kind: ClipboardKind) -> Option<String> {
        if kind == ClipboardKind::Clipboard {
            // SAFETY: reading an immutable AppKit constant.
            let s = self.board.stringForType(unsafe { NSPasteboardTypeString });
            if let Some(s) = s {
                return Some(s.to_string());
            }
        }
        self.memory.get(kind)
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

    fn set_ime_position(&mut self, _x: i32, _y: i32) {
        // No input method support yet (decision D-52).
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
        let _ = std::process::Command::new("open")
            .arg(url)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }

    fn set_content_size(&mut self, width: u32, height: u32) {
        let s = self.window.backingScaleFactor().max(0.01);
        self.window.setContentSize(NSSize::new(f64::from(width) / s, f64::from(height) / s));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Recorder(std::rc::Rc<RefCell<Vec<String>>>);

    impl App for Recorder {
        fn event(&mut self, ev: PlatformEvent, _: &mut dyn Platform) {
            self.0.borrow_mut().push(format!("{ev:?}"));
            // AppKit calling back while the application is busy (it does
            // when the application sets the window size).
            if let PlatformEvent::Wheel { .. } = ev {
                post(Msg::Event(PlatformEvent::Resize { width: 2, height: 2 }));
                self.0.borrow_mut().push(String::from("wheel handled"));
            }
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
        fn set_ime_position(&mut self, _: i32, _: i32) {}
        fn quit(&mut self) {}
        fn waker(&self) -> Waker {
            Waker::new(|| {})
        }
        fn clipboard(&mut self) -> &mut dyn Clipboard {
            &mut self.0
        }
        fn open_url(&mut self, _: &str) {}
        fn set_content_size(&mut self, _: u32, _: u32) {}
    }

    /// Events from before the application exists are dropped (a resize at
    /// the wrong scale once reached it); events posted while it runs are
    /// delivered after the current one, in order.
    #[test]
    fn events_are_delivered_one_at_a_time_and_only_to_an_application() {
        post(Msg::Event(PlatformEvent::Resize { width: 644, height: 376 }));
        let log = std::rc::Rc::new(RefCell::new(Vec::new()));
        let app = Box::new(Recorder(log.clone()));
        STATE.with_borrow_mut(|s| *s = Some(State { app, plat: Box::new(NoPlatform(MemoryClipboard::default())) }));
        post(Msg::Event(PlatformEvent::Wheel { dx: 0.0, dy: 1.0 }));
        post(Msg::Draw);
        STATE.with_borrow_mut(|s| *s = None);
        assert_eq!(
            *log.borrow(),
            ["Wheel { dx: 0.0, dy: 1.0 }", "wheel handled", "Resize { width: 2, height: 2 }", "draw"]
        );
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
