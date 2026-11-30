//! macOS workarounds for miniquad gaps (tf-updates.md M-1, M-2), through
//! the Objective-C helpers miniquad already contains (no new dependency).

use miniquad::native::apple::apple_util::str_to_nsstring;
use miniquad::native::apple::frameworks::{
    NO, NSEventType, NSPoint, NSSize, ObjcId, YES, class, msg_send, nil, sel, sel_impl,
};

/// Wakes the main thread's event loop: posts an application-defined event
/// (what GLFW's `glfwPostEmptyEvent` does). Callable from any thread.
pub fn post_wake_event() {
    // SAFETY: Objective-C messages to Foundation/AppKit classes with the
    // argument types their documented signatures take. `postEvent:atStart:`
    // may be called from secondary threads (Apple's NSApplication docs); the
    // autorelease pool collects the event object created on this thread.
    unsafe {
        let pool: ObjcId = msg_send![class!(NSAutoreleasePool), new];
        let event: ObjcId = msg_send![class!(NSEvent),
            otherEventWithType: NSEventType::NSApplicationDefined as u64
            location: NSPoint { x: 0.0, y: 0.0 }
            modifierFlags: 0u64
            timestamp: 0.0f64
            windowNumber: 0i64
            context: nil
            subtype: 0i16
            data1: 0i64
            data2: 0i64];
        if event != nil {
            let app: ObjcId = msg_send![class!(NSApplication), sharedApplication];
            let () = msg_send![app, postEvent: event atStart: NO];
        }
        let () = msg_send![pool, drain];
    }
}

/// Sets the window title. Main thread only.
pub fn set_title(title: &str) {
    let view = miniquad::window::apple_view();
    if view.is_null() {
        return;
    }
    // SAFETY: `view` is miniquad's NSView (non-null); `window` returns its
    // NSWindow (or nil, checked); `setTitle:` takes an NSString, which
    // `str_to_nsstring` creates. Called on the main thread (from App methods).
    unsafe {
        let window: ObjcId = msg_send![view, window];
        if window != nil {
            let s = str_to_nsstring(title);
            let () = msg_send![window, setTitle: s];
        }
    }
}

/// The main screen's backing scale (2 on Retina), before any window exists.
pub fn main_screen_scale() -> f32 {
    // SAFETY: class messages with documented signatures: `mainScreen`
    // returns an NSScreen or nil (checked), `backingScaleFactor` a CGFloat
    // (f64 on 64-bit macOS). The pool releases the autoreleased screen.
    unsafe {
        let pool: ObjcId = msg_send![class!(NSAutoreleasePool), new];
        let screen: ObjcId = msg_send![class!(NSScreen), mainScreen];
        let scale: f64 = if screen != nil { msg_send![screen, backingScaleFactor] } else { 1.0 };
        let () = msg_send![pool, drain];
        if scale.is_finite() && scale > 0.0 { scale as f32 } else { 1.0 }
    }
}

/// Sets the size of the window's content (not its frame) in points. Main
/// thread only.
pub fn set_content_size(width: f64, height: f64) {
    let view = miniquad::window::apple_view();
    if view.is_null() {
        return;
    }
    // SAFETY: as in `set_title`; `setContentSize:` takes an NSSize by value.
    unsafe {
        let window: ObjcId = msg_send![view, window];
        if window != nil {
            let () = msg_send![window, setContentSize: NSSize { width, height }];
        }
    }
}

/// Brings the application and its window to the front (miniquad's own
/// activation uses an option macOS 14 and later ignore, so a window started
/// from a terminal stayed behind it; tf-updates.md M-8). Main thread only.
pub fn activate() {
    // SAFETY: messages with documented signatures to the shared
    // NSApplication and miniquad's window (nil checked): each activation
    // call is checked with `respondsToSelector:` first (`activate` exists on
    // macOS 14+, the other takes a BOOL); the window calls take an id (nil
    // allowed).
    unsafe {
        let app: ObjcId = msg_send![class!(NSApplication), sharedApplication];
        // The deprecated call still takes the focus from the terminal that
        // started patter (measured on macOS 15.8); the cooperative `activate`
        // of macOS 14+ does not. Use it while it exists.
        let old: bool = msg_send![app, respondsToSelector: sel!(activateIgnoringOtherApps:)];
        if old {
            let () = msg_send![app, activateIgnoringOtherApps: YES];
        } else {
            let () = msg_send![app, activate];
        }
        let view = miniquad::window::apple_view();
        if !view.is_null() {
            let window: ObjcId = msg_send![view, window];
            if window != nil {
                let () = msg_send![window, makeKeyAndOrderFront: nil];
                let () = msg_send![window, orderFrontRegardless];
            }
        }
    }
}
