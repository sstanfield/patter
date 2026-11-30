//! macOS workarounds for miniquad gaps (tf-updates.md M-1, M-2), through
//! the Objective-C helpers miniquad already contains (no new dependency).

use miniquad::native::apple::apple_util::str_to_nsstring;
use miniquad::native::apple::frameworks::{NO, NSEventType, NSPoint, ObjcId, class, msg_send, nil, sel, sel_impl};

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
