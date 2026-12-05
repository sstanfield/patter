// Spiritual successor of an X11 part of https://github.com/floooh/sokol/blob/master/sokol_app.h

mod clipboard;
mod glx;
mod keycodes;
pub mod libx11;
mod libx11_ex;
mod x_cursor;

use crate::{
    CursorIcon, MouseButton,
    event::EventHandler,
    native::{NativeDisplayData, Request, egl, gl, module},
};

use libx11::*;

use std::collections::HashMap;

#[derive(Debug, PartialEq, Eq, Clone)]
pub enum X11Error {
    LibraryNotFound(module::Error),
    GLXError(String),
    /// No X server answered (`DISPLAY` not set, or naming one that is gone).
    NoDisplay,
    EGLError(String),
    /// Neither GLX nor EGL could be used: what each said.
    NoContext(String),
    /// The server refused to make the window: the error's name.
    WindowRefused(String),
}
impl std::fmt::Display for X11Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::LibraryNotFound(e) => write!(f, "{e}"),
            Self::GLXError(msg) => write!(f, "GLX: {msg}"),
            Self::NoDisplay => write!(f, "no X server to connect to"),
            Self::EGLError(msg) => write!(f, "EGL: {msg}"),
            Self::NoContext(msg) => write!(f, "no OpenGL context ({msg})"),
            Self::WindowRefused(error) => write!(f, "the X server refused to make the window ({error})"),
        }
    }
}
impl From<module::Error> for X11Error {
    fn from(error: module::Error) -> X11Error {
        X11Error::LibraryNotFound(error)
    }
}
impl std::error::Error for X11Error {}

/// The most events one turn of the loop handles before it draws.
const TURN_EVENTS: usize = 4096;

pub struct X11Display {
    libx11: LibX11,
    libxkbcommon: LibXkbCommon,
    display: *mut Display,
    root: Window,
    window: Window,
    repeated_keycodes: [bool; 256],
    /// Compose sequences and dead keys (`compose.rs`, shared with
    /// Wayland); `None` where xkbcommon has none. Upstream turned each
    /// key into its character alone: a dead key typed nothing and the
    /// letter after it came out bare, and the Compose key did nothing.
    compose: Option<super::compose::Compose>,
    empty_cursor: libx11::Cursor,
    cursor_cache: HashMap<CursorIcon, libx11::Cursor>,
    cursor_icon: CursorIcon,
    cursor_visible: bool,
    update_requested: bool,
    focus: super::Focus,
    /// The clipboard's texts being sent in pieces.
    sends: clipboard::Sends,
}

/// What a `FocusIn` (9) or `FocusOut` (10) event of the given mode says
/// about the window's focus: `None` for the pair a keyboard grab makes
/// (modes `NotifyGrab`, 1, and `NotifyUngrab`, 2). A window manager grabs
/// the keyboard for a key chord, for its window menu and while it moves a
/// window; the window stays the one in use, and a terminal that reported
/// those would flicker its cursor and send focus reports (DEC mode 1004)
/// to its program at every chord. GLFW and SDL leave them out too.
fn x11_focus(event_type: libc::c_int, mode: libc::c_int) -> Option<bool> {
    const NOTIFY_GRAB: libc::c_int = 1;
    const NOTIFY_UNGRAB: libc::c_int = 2;
    if mode == NOTIFY_GRAB || mode == NOTIFY_UNGRAB {
        return None;
    }
    Some(event_type == 9)
}

impl X11Display {
    /// What a key event's key gives with the modifiers and locks the event
    /// carries (Num Lock among them): its keysym, 0 if it has none.
    unsafe fn keysym_now(&mut self, event: &mut XKeyEvent) -> u32 {
        let mut keysym: KeySym = 0;
        (self.libx11.XLookupString)(event, std::ptr::null_mut(), 0 as libc::c_int, &mut keysym, std::ptr::null_mut());
        keysym as u32
    }

    unsafe fn process_event(&mut self, event: &mut XEvent, event_handler: &mut dyn EventHandler) {
        match event.type_0 {
            2 => {
                let keycode = event.xkey.keycode as libc::c_int;
                let key = keycodes::translate_key(&mut self.libx11, self.display, keycode);
                let keysym = self.keysym_now(&mut event.xkey);
                let key = super::keypad_now(key, keysym);
                let repeat = self.repeated_keycodes[(keycode & 0xff) as usize];
                self.repeated_keycodes[(keycode & 0xff) as usize] = true;
                let mods = keycodes::translate_mod(event.xkey.state as libc::c_int);
                // What the key types: with a dead key or the Compose key
                // before it, nothing yet, or the composed text in its place.
                use super::compose::Composed;
                let composed = match self.compose.as_mut() {
                    Some(compose) if keysym != 0 => compose.feed(keysym),
                    _ => Composed::NotComposing,
                };
                match composed {
                    Composed::NotComposing => {
                        let chr = keycodes::keysym_to_unicode(&mut self.libxkbcommon, keysym as KeySym);
                        if chr > 0
                            && let Some(chr) = char::from_u32(chr as u32)
                        {
                            event_handler.char_event(chr, mods, repeat);
                        }
                    }
                    Composed::Text(text) => {
                        for chr in text.chars() {
                            event_handler.char_event(chr, mods, repeat);
                        }
                    }
                    Composed::Composing | Composed::Cancelled => {}
                }
                event_handler.key_down_event(key, mods, repeat);
            }
            3 => {
                let keycode = event.xkey.keycode;
                let key = keycodes::translate_key(&mut self.libx11, self.display, keycode as _);
                let key = super::keypad_now(key, self.keysym_now(&mut event.xkey));
                self.repeated_keycodes[(keycode & 0xff) as usize] = false;
                let mods = keycodes::translate_mod(event.xkey.state as libc::c_int);
                event_handler.key_up_event(key, mods);
            }
            4 => {
                let btn = keycodes::translate_mouse_button(event.xbutton.button as _);
                let x = event.xmotion.x as libc::c_float;
                let y = event.xmotion.y as libc::c_float;

                if btn != crate::event::MouseButton::Unknown {
                    event_handler.mouse_button_down_event(btn, x, y);
                } else {
                    match event.xbutton.button {
                        4 => {
                            event_handler.mouse_wheel_event(0.0, 1.0);
                        }
                        5 => {
                            event_handler.mouse_wheel_event(0.0, -1.0);
                        }
                        // Left and right: right is positive, as on Wayland
                        // (it was the other way here).
                        6 => {
                            event_handler.mouse_wheel_event(-1.0, 0.0);
                        }
                        7 => {
                            event_handler.mouse_wheel_event(1.0, 0.0);
                        }
                        _ => {}
                    }
                }
            }
            5 => {
                let btn = keycodes::translate_mouse_button(event.xbutton.button as _);
                let x = event.xmotion.x as libc::c_float;
                let y = event.xmotion.y as libc::c_float;

                if btn != crate::event::MouseButton::Unknown {
                    event_handler.mouse_button_up_event(btn, x, y);
                }
            }
            6 => {
                let x = event.xmotion.x as libc::c_float;
                let y = event.xmotion.y as libc::c_float;
                event_handler.mouse_motion_event(x, y);
            }
            7 => {
                let x = event.xcrossing.x as libc::c_float;
                let y = event.xcrossing.y as libc::c_float;
                let state = event.xcrossing.state as libc::c_long;

                let btn = match () {
                    _ if (state & Button1MotionMask) != 0 => MouseButton::Left,
                    _ if (state & Button2MotionMask) != 0 => MouseButton::Middle,
                    _ if (state & Button3MotionMask) != 0 => MouseButton::Right,
                    _ => MouseButton::Unknown,
                };
                event_handler.mouse_enter_event(btn, x, y);
            }
            8 => {
                event_handler.mouse_leave_event();
            }
            // FocusIn, FocusOut.
            9 | 10 => {
                // A key held when the keyboard goes elsewhere is released
                // elsewhere: the release never comes here, and the key's
                // next press would be told as a repeat for good. So no key
                // is held after a FocusOut, a keyboard grab's included (the
                // release of a window manager's chord goes to the grab).
                // A sequence begun is forgotten too: its next key would
                // come from elsewhere.
                if event.type_0 == 10 {
                    self.repeated_keycodes = [false; 256];
                    if let Some(compose) = self.compose.as_mut() {
                        compose.reset();
                    }
                }
                if let Some(now) = x11_focus(event.type_0, event.xfocus.mode)
                    && let Some(focused) = self.focus.set(now)
                {
                    event_handler.window_focus_event(focused);
                }
            }
            22 => {
                let mut d = crate::native_display().lock().unwrap();
                let left = event.xconfigure.x;
                let top = event.xconfigure.y;
                d.screen_position = (left as _, top as _);
                if event.xconfigure.width != d.screen_width || event.xconfigure.height != d.screen_height {
                    let width = event.xconfigure.width;
                    let height = event.xconfigure.height;
                    d.screen_width = width;
                    d.screen_height = height;
                    drop(d);
                    event_handler.resize_event(width as _, height as _);
                }
            }
            // ClientMessage
            33 => match event.xclient.message_type {
                t if t == self.libx11.extensions.wm_protocols => {
                    let mut d = crate::native_display().lock().unwrap();
                    let protocol = event.xclient.data.l[0 as libc::c_int as usize] as Atom;
                    if protocol == self.libx11.extensions.wm_delete_window {
                        d.quit_requested = true;
                    }
                }
                // (The window takes no drops: upstream answered XDND, read
                // every dropped file whole and never finished the drop,
                // and patter does nothing with one.)
                _ => (),
            },
            // PropertyNotify of the root window: the resources (Xft.dpi)
            // may say another scale.
            28 if event.xproperty.window == self.root => {
                if event.xproperty.atom == self.libx11.extensions.resource_manager {
                    self.scale_changed(event_handler);
                }
            }
            // PropertyNotify of another program's window: a piece of the
            // clipboard taken (the window's own are those of a read of
            // the clipboard, which takes them itself, and the window
            // manager's).
            28 if event.xproperty.window != self.window => {
                self.sends.property_changed(&mut self.libx11, self.display, &event.xproperty);
            }
            // SelectionRequest: another program asks for the clipboard.
            30 => {
                clipboard::respond_to_clipboard_request(&mut self.libx11, self.display, event, &mut self.sends);
            }
            // SelectionClear: another program has taken it.
            29 if event.xselectionclear.selection == self.libx11.extensions.clipboard => {
                clipboard::forget_owned();
            }
            // (SelectionNotify, 31, is taken by the clipboard's read while
            // it waits; one that comes later is too late.)
            _ => {}
        };

        self.tell_of_quit(event_handler);
    }

    /// The root window's resources changed: when `Xft.dpi` now says
    /// another scale, the application hears of it with a resize (the
    /// window's size in pixels is the same; what is drawn in it is not),
    /// with `high_dpi` (without it the scale is told and not followed).
    /// Upstream read the scale once, when the window opened.
    unsafe fn scale_changed(&mut self, event_handler: &mut dyn EventHandler) {
        // Not a scale: the one in use stays.
        let Some(scale) = self.libx11.update_system_dpi(self.display, self.root) else { return };
        let mut d = crate::native_display().lock().unwrap();
        if !d.high_dpi || d.dpi_scale == scale {
            return;
        }
        d.dpi_scale = scale;
        let (width, height) = (d.screen_width, d.screen_height);
        drop(d);
        event_handler.resize_event(width as _, height as _);
        self.update_requested = true;
    }

    /// Tells the application of a request to quit (the window's close
    /// button, `window::request_quit`), which it may cancel.
    fn tell_of_quit(&mut self, event_handler: &mut dyn EventHandler) {
        let d = crate::native_display().lock().unwrap();
        if d.quit_requested && !d.quit_ordered {
            drop(d);
            event_handler.quit_requested_event();
            let mut d = crate::native_display().lock().unwrap();
            if d.quit_requested {
                d.quit_ordered = true
            }
        }
    }

    /// Makes the window fullscreen, or a window again (upstream: only the
    /// first, and for the second it interned an atom with an empty name
    /// and hid and showed the window around it).
    unsafe fn set_fullscreen(&mut self, window: Window, fullscreen: bool) {
        let wm_state =
            (self.libx11.XInternAtom)(self.display, b"_NET_WM_STATE\x00" as *const u8 as *const _, false as _);
        let wm_fullscreen = (self.libx11.XInternAtom)(
            self.display,
            b"_NET_WM_STATE_FULLSCREEN\x00" as *const u8 as *const _,
            false as _,
        );

        // Before the window is shown the property is read by the window
        // manager when it maps the window.
        if fullscreen {
            let atoms: [Atom; 1] = [wm_fullscreen];
            (self.libx11.XChangeProperty)(
                self.display,
                window,
                wm_state,
                4 as _,
                32,
                PropModeReplace,
                atoms.as_ptr() as *const _,
                1,
            );
        }
        // A window that is shown asks the window manager with a message to
        // the root window (EWMH): 1 adds the state, 0 removes it.
        let mut data = [0 as libc::c_long; 5];
        data[0] = fullscreen as libc::c_long;
        data[1] = wm_fullscreen as libc::c_long;
        let mut ev = XClientMessageEvent {
            type_0: 33,
            serial: 0,
            send_event: true as _,
            message_type: wm_state,
            window,
            display: self.display,
            format: 32,
            data: ClientMessageData { l: data },
        };
        // SubstructureRedirectMask | SubstructureNotifyMask.
        (self.libx11.XSendEvent)(
            self.display as _,
            self.root,
            false as _,
            (1048576 | 131072) as _,
            &mut ev as *mut XClientMessageEvent as *mut _,
        );
        (self.libx11.XFlush)(self.display);
    }

    unsafe fn set_window_size(&mut self, window: Window, new_width: i32, new_height: i32) {
        (self.libx11.XResizeWindow)(self.display, window, new_width, new_height);
        (self.libx11.XFlush)(self.display);
    }

    /// Set the window position in screen coordinates.
    unsafe fn set_window_position(&mut self, window: Window, new_x: i32, new_y: i32) {
        (self.libx11.XMoveWindow)(self.display, window, new_x, new_y);
    }

    /// Shows `cursor` over the window (`None`: none).
    ///
    /// # Safety
    ///
    /// `window` is this display's window, and the call is on the thread that
    /// runs the loop.
    pub unsafe fn set_cursor(&mut self, window: Window, cursor: Option<CursorIcon>) {
        let libx11 = &mut self.libx11;
        let display = self.display;

        let cursor = match cursor {
            None => self.empty_cursor,
            Some(cursor_icon) => *self.cursor_cache.entry(cursor_icon).or_insert_with(|| {
                (libx11.XCreateFontCursor)(
                    display,
                    match cursor_icon {
                        CursorIcon::Default => libx11::XC_left_ptr,
                        CursorIcon::Help => libx11::XC_question_arrow,
                        CursorIcon::Pointer => libx11::XC_hand2,
                        CursorIcon::Wait => libx11::XC_watch,
                        CursorIcon::Crosshair => libx11::XC_crosshair,
                        CursorIcon::Text => libx11::XC_xterm,
                        CursorIcon::Move => libx11::XC_fleur,
                        CursorIcon::NotAllowed => libx11::XC_pirate,
                        CursorIcon::EWResize => libx11::XC_sb_h_double_arrow,
                        CursorIcon::NSResize => libx11::XC_sb_v_double_arrow,
                        CursorIcon::NESWResize => libx11::XC_top_right_corner,
                        CursorIcon::NWSEResize => libx11::XC_top_left_corner,
                    },
                )
            }),
        };
        (libx11.XDefineCursor)(display, window, cursor);
    }

    /// One turn of the event loop, shared by the GLX and the EGL loop:
    /// handles the events that wait and says whether to update and draw.
    ///
    /// Without `blocking_event_loop` every turn draws (the swap paces the
    /// loop). With it, a turn draws when it handled events, when an update
    /// was asked for (`window::schedule_update`, from any thread) or for
    /// the first frame; a turn with nothing to do waits for the server or
    /// for a wake (`wake.rs`) and draws nothing. Upstream waited in
    /// `XNextEvent`, where no other thread could reach it, and drew only
    /// when asked: an event's handler had to ask for its own frame.
    unsafe fn turn(&mut self, conf: &crate::conf::Conf, event_handler: &mut dyn EventHandler) -> bool {
        // XPending sends what is buffered and reads what the server sent,
        // so after a count of 0 nothing waits on either side.
        // Asked before each event, not counted once: a handler may take
        // events itself (a read of the clipboard takes its answer), and
        // XNextEvent for an event that is no longer there waits where no
        // wake reaches it. A turn has an end even under a flood of events.
        let mut count = 0;
        // The events that may change the picture. A property's change
        // does not (pieces of the clipboard taken, a window manager's
        // notes): one frame for each piece sent would be wasted, and what
        // does change it asks for a frame (`update_requested`).
        let mut drawn_for = 0;
        while count < TURN_EVENTS && (self.libx11.XPending)(self.display) > 0 {
            let mut xevent = _XEvent { type_0: 0 };
            (self.libx11.XNextEvent)(self.display, &mut xevent);
            if xevent.type_0 != PropertyNotify {
                drawn_for += 1;
            }
            self.process_event(&mut xevent, event_handler);
            count += 1;
        }
        // A quit asked for from another thread comes with a wake and no
        // event (upstream looked only after an event).
        self.tell_of_quit(event_handler);
        // Askers that stopped taking the clipboard's pieces are given up,
        // and the wait below ends in time for the next one due.
        let due = self.sends.expire(&mut self.libx11, self.display, std::time::Instant::now());
        // The pipe was emptied at the turn's start (`wake::drain`), so it
        // never fills.
        let asked = super::wake::take_update() | std::mem::take(&mut self.update_requested);
        if !conf.platform.blocking_event_loop || asked || drawn_for > 0 {
            return true;
        }
        // Nothing to do. The quit flags and the requests are looked at by
        // the loop on its next turn, and whoever sets them wakes it.
        wait_until((*(self.display as _XPrivDisplay)).fd, due);
        false
    }

    fn process_request(&mut self, request: Request) {
        use Request::*;
        // SAFETY: the display is open and the window is its own: both
        // are made before the loop that calls this and closed after it.
        unsafe {
            match request {
                ShowMouse(show) => {
                    self.cursor_visible = show;
                    self.set_cursor(self.window, self.cursor_visible.then_some(self.cursor_icon));
                }
                SetMouseCursor(icon) => {
                    self.cursor_icon = icon;
                    self.set_cursor(self.window, self.cursor_visible.then_some(self.cursor_icon));
                }
                SetWindowSize { new_width, new_height } => {
                    self.set_window_size(self.window, new_width as _, new_height as _)
                }
                SetWindowPosition { new_x, new_y } => self.set_window_position(self.window, new_x as _, new_y as _),
                SetFullscreen(fullscreen) => self.set_fullscreen(self.window, fullscreen),
                SetWindowTitle(title) => self.libx11.update_window_title(self.display, self.window, &title),
                // No input method on X11 (XIM is not spoken; dead keys and
                // Compose are: `compose.rs`).
                SetImeArea { .. } | SetImeEnabled(..) => {}
            }
        }
    }
}

/// Waits as `wake::wait` does, and no later than `until`.
fn wait_until(fd: libc::c_int, until: Option<std::time::Instant>) {
    let Some(until) = until else {
        super::wake::wait(fd);
        return;
    };
    let (wake, forever) = super::wake::pollfd();
    // Rounded up: the loop turns once the deadline has passed.
    let left = (until.saturating_duration_since(std::time::Instant::now()).as_millis() + 1).min(60_000) as libc::c_int;
    let timeout = if forever < 0 { left } else { left.min(forever) };
    let mut fds = [libc::pollfd { fd, events: libc::POLLIN, revents: 0 }, wake];
    // SAFETY: `fds` is a live array of the two entries its length says.
    unsafe {
        libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout);
    }
}

/// Runs the window on GLX until it closes. An error before a window was
/// made, when GLX cannot be used here: the caller may try EGL.
unsafe fn glx_main_loop<F>(
    display: &mut X11Display,
    conf: &crate::conf::Conf,
    f: &mut Option<F>,
    screen: i32,
) -> Result<(), X11Error>
where
    F: 'static + FnOnce() -> Box<dyn EventHandler>,
{
    let mut glx = glx::Glx::init(&mut display.libx11, display.display, screen, conf)?;
    let visual = glx.visual;
    let depth = glx.depth;
    display.window = display.libx11.create_window(display.root, display.display, visual, depth, conf)?;

    let (glx_context, glx_window) = match glx.create_context(&mut display.libx11, display.display, display.window) {
        Ok(made) => made,
        Err(e) => {
            // A window GLX cannot draw in (its visual is GLX's): gone, so
            // that EGL, if tried next, makes its own (upstream panicked).
            (display.libx11.XDestroyWindow)(display.display, display.window);
            display.window = 0;
            return Err(e);
        }
    };
    glx.swap_interval(display.display, glx_window, glx_context, conf.platform.swap_interval.unwrap_or(1));
    gl::load_gl_funcs(|proc| glx.libgl.get_procaddr(proc));

    display.libx11.show_window(display.display, display.window);

    (display.libx11.XFlush)(display.display);

    let (w, h) = display.libx11.query_window_size(display.display, display.window);

    let (tx, rx) = std::sync::mpsc::channel();
    let clipboard = Box::new(clipboard::X11Clipboard::new(display.libx11.clone(), display.display, display.window));
    crate::set_display(NativeDisplayData {
        high_dpi: conf.high_dpi,
        dpi_scale: display.libx11.update_system_dpi(display.display, display.root).unwrap_or(1.0),
        blocking_event_loop: conf.platform.blocking_event_loop,
        ..NativeDisplayData::new(w, h, tx, clipboard)
    });
    if conf.fullscreen {
        display.set_fullscreen(display.window, true);
    }

    super::wake::init();
    let mut event_handler = (f.take().unwrap())();

    loop {
        // First: what a wake stands for is looked at after (`wake::drain`).
        super::wake::drain();
        if crate::native_display().lock().unwrap().quit_ordered {
            break;
        }
        while let Ok(request) = rx.try_recv() {
            display.process_request(request);
        }
        glx.make_current(display.display, glx_window, glx_context);

        if display.turn(conf, &mut *event_handler) {
            event_handler.update();
            event_handler.draw();

            glx.swap_buffers(display.display, glx_window);
            (display.libx11.XFlush)(display.display);
        }
    }

    glx.destroy_context(display.display, glx_window, glx_context);
    // The clipboard holds the connection about to be closed: nothing
    // may reach it afterwards (`window::clipboard_*` then do nothing).
    crate::drop_clipboard();
    (display.libx11.XUnmapWindow)(display.display, display.window);
    (display.libx11.XDestroyWindow)(display.display, display.window);
    (display.libx11.XCloseDisplay)(display.display);

    Ok(())
}

/// Runs the window on EGL until it closes. An error before a window was
/// made, when EGL cannot be used here: the caller may try GLX.
unsafe fn egl_main_loop<F>(
    display: &mut X11Display,
    conf: &crate::conf::Conf,
    f: &mut Option<F>,
) -> Result<(), X11Error>
where
    F: 'static + FnOnce() -> Box<dyn EventHandler>,
{
    let mut egl_lib = egl::LibEgl::try_load()?;
    // libEGL stays loaded for the life of the process, as libGL does
    // (`Glx::init`): it may leave hooks on the display, which is closed
    // after this function returns when it gives up.
    std::mem::forget(egl::LibEgl::try_load());

    // The context first: a failure leaves no window behind.
    let (context, config, egl_display) = egl::create_egl_context(
        &mut egl_lib,
        display.display as *mut _,
        conf.platform.framebuffer_alpha,
        conf.sample_count,
    )
    .map_err(|e| X11Error::EGLError(e.to_string()))?;

    display.window = match display.libx11.create_window(display.root, display.display, std::ptr::null_mut(), 0, conf) {
        Ok(window) => window,
        Err(e) => {
            (egl_lib.eglDestroyContext)(egl_display, context);
            return Err(e);
        }
    };

    // A surface that cannot be made, or made current, is an error with the
    // window and the context gone, so that GLX may be tried (upstream
    // panicked).
    let egl_surface = (egl_lib.eglCreateWindowSurface)(egl_display, config, display.window, std::ptr::null_mut());
    let failed = if egl_surface.is_null() {
        // == EGL_NO_SURFACE
        Some(format!("no surface for the window (error {:#x})", (egl_lib.eglGetError)()))
    } else if (egl_lib.eglMakeCurrent)(egl_display, egl_surface, egl_surface, context) == 0 {
        let error = (egl_lib.eglGetError)();
        (egl_lib.eglDestroySurface)(egl_display, egl_surface);
        Some(format!("the context cannot be made current (error {error:#x})"))
    } else {
        None
    };
    if let Some(failed) = failed {
        (egl_lib.eglDestroyContext)(egl_display, context);
        (display.libx11.XDestroyWindow)(display.display, display.window);
        display.window = 0;
        return Err(X11Error::EGLError(failed));
    }

    if (egl_lib.eglSwapInterval)(egl_display, conf.platform.swap_interval.unwrap_or(1)) == 0 {
        eprintln!("eglSwapInterval failed");
    }

    crate::native::gl::load_gl_funcs(|proc| {
        let name = std::ffi::CString::new(proc).unwrap();
        (egl_lib.eglGetProcAddress)(name.as_ptr() as _)
    });

    display.libx11.show_window(display.display, display.window);
    let (w, h) = display.libx11.query_window_size(display.display, display.window);

    let (tx, rx) = std::sync::mpsc::channel();
    let clipboard = Box::new(clipboard::X11Clipboard::new(display.libx11.clone(), display.display, display.window));
    crate::set_display(NativeDisplayData {
        high_dpi: conf.high_dpi,
        dpi_scale: display.libx11.update_system_dpi(display.display, display.root).unwrap_or(1.0),
        blocking_event_loop: conf.platform.blocking_event_loop,
        ..NativeDisplayData::new(w, h, tx, clipboard)
    });
    if conf.fullscreen {
        display.set_fullscreen(display.window, true)
    }

    (display.libx11.XFlush)(display.display);

    super::wake::init();
    let mut event_handler = (f.take().unwrap())();

    loop {
        // First: what a wake stands for is looked at after (`wake::drain`).
        super::wake::drain();
        if crate::native_display().lock().unwrap().quit_ordered {
            break;
        }
        while let Ok(request) = rx.try_recv() {
            display.process_request(request);
        }

        if display.turn(conf, &mut *event_handler) {
            event_handler.update();
            event_handler.draw();

            (egl_lib.eglSwapBuffers)(egl_display, egl_surface);
            (display.libx11.XFlush)(display.display);
        }
    }

    // The clipboard holds the connection about to be closed: nothing
    // may reach it afterwards (`window::clipboard_*` then do nothing).
    crate::drop_clipboard();
    (display.libx11.XUnmapWindow)(display.display, display.window);
    (display.libx11.XDestroyWindow)(display.display, display.window);
    (display.libx11.XCloseDisplay)(display.display);

    Ok(())
}

pub fn run<F>(conf: &crate::conf::Conf, f: &mut Option<F>) -> Result<(), X11Error>
where
    F: 'static + FnOnce() -> Box<dyn EventHandler>,
{
    // SAFETY: Xlib is used as its manual says: XInitThreads first, then a
    // display that is checked for null, used by the loops below on this
    // thread and closed by them, or here when neither ran.
    unsafe {
        let mut libx11 = LibX11::try_load()?;
        let libxkbcommon = LibXkbCommon::try_load()?;

        (libx11.XInitThreads)();
        (libx11.XrmInitialize)();

        let x11_display = (libx11.XOpenDisplay)(std::ptr::null());
        if x11_display.is_null() {
            // An error, so that Wayland is tried where the caller asked for
            // that (upstream panicked here, fallback or not).
            return Err(X11Error::NoDisplay);
        }
        crate::set_window_system(crate::WindowSystem::X11);
        libx11.ignore_errors();

        // screen selection process. The place to do something about
        // proper multi-monitor support
        let x11_screen = (*(x11_display as _XPrivDisplay)).default_screen;
        let x11_root = (*(*(x11_display as _XPrivDisplay)).screens.offset(x11_screen as isize)).root;

        // https://linux.die.net/man/3/xkbsetdetectableautorepeat
        // TLDR: Xkb allows clients to request detectable auto-repeat.
        // If a client requests and the server supports DetectableAutoRepeat,
        // Xkb generates KeyRelease events only when the key is physically
        // released. If DetectableAutoRepeat is not supported or has not been
        // requested, the server synthesizes a KeyRelease event for each
        // repeating KeyPress event it generates.
        (libx11.XkbSetDetectableAutoRepeat)(x11_display, true as _, std::ptr::null_mut());

        libx11.load_extensions(x11_display);
        // The root window's property changes: `RESOURCE_MANAGER`, where
        // `Xft.dpi` is (`scale_changed`).
        (libx11.XSelectInput)(x11_display, x11_root, PropertyChangeMask);
        let mut display = X11Display {
            empty_cursor: x_cursor::create_empty_cursor(x11_display, x11_root, &mut libx11),
            display: x11_display,
            root: x11_root,
            window: 0,
            libx11,
            libxkbcommon,
            repeated_keycodes: [false; 256],
            compose: super::compose::Compose::new(),
            cursor_cache: HashMap::new(),
            update_requested: true,
            focus: Default::default(),
            cursor_icon: CursorIcon::Default,
            cursor_visible: true,
            sends: Default::default(),
        };

        // An error of either loop comes before it has made a window, so
        // the other can be tried, and with neither the caller hears why
        // (upstream unwrapped the second: a panic where Wayland, or a
        // message, could have followed).
        let display = &mut display;
        let ran = match conf.platform.linux_x11_gl {
            crate::conf::LinuxX11Gl::GLXOnly => glx_main_loop(display, conf, f, x11_screen),
            crate::conf::LinuxX11Gl::EGLOnly => egl_main_loop(display, conf, f),
            crate::conf::LinuxX11Gl::GLXWithEGLFallback => match glx_main_loop(display, conf, f, x11_screen) {
                Err(glx) => egl_main_loop(display, conf, f).map_err(|egl| X11Error::NoContext(format!("{glx}; {egl}"))),
                ran => ran,
            },
            crate::conf::LinuxX11Gl::EGLWithGLXFallback => match egl_main_loop(display, conf, f) {
                Err(egl) => glx_main_loop(display, conf, f, x11_screen)
                    .map_err(|glx| X11Error::NoContext(format!("{egl}; {glx}"))),
                ran => ran,
            },
        };
        if ran.is_err() {
            // The loops close the connection when they end; here none ran.
            (display.libx11.XCloseDisplay)(display.display);
        }
        ran
    }
}

#[cfg(test)]
mod focus_tests {
    use super::x11_focus;

    #[test]
    fn a_keyboard_grab_is_no_change_of_focus() {
        // NotifyNormal (0) and NotifyWhileGrabbed (3) are real changes.
        assert_eq!(x11_focus(9, 0), Some(true));
        assert_eq!(x11_focus(10, 0), Some(false));
        assert_eq!(x11_focus(9, 3), Some(true));
        assert_eq!(x11_focus(10, 3), Some(false));
        // NotifyGrab (1) and NotifyUngrab (2) are not.
        for mode in [1, 2] {
            assert_eq!(x11_focus(9, mode), None);
            assert_eq!(x11_focus(10, mode), None);
        }
    }
}
