// little helpers for LibX11
use super::*;

use std::sync::atomic::{AtomicPtr, AtomicU8, Ordering};

/// The display whose errors [`keep_x_error`] keeps (null: none).
static WATCHED: AtomicPtr<Display> = AtomicPtr::new(std::ptr::null_mut());
/// The first error code kept, 0 for none (no X error has code 0).
static WATCHED_ERROR: AtomicU8 = AtomicU8::new(0);

/// An X error handler that keeps the first error of the watched display
/// (`LibX11::watch_errors`) and otherwise only returns.
unsafe extern "C" fn keep_x_error(display: *mut Display, event: *mut XErrorEvent) -> libc::c_int {
    if display == WATCHED.load(Ordering::SeqCst) && !event.is_null() {
        // SAFETY (Xlib's): `event` is the error being reported, for the
        // call.
        let code = (*event).error_code;
        let _ = WATCHED_ERROR.compare_exchange(0, code, Ordering::SeqCst, Ordering::SeqCst);
    }
    0
}

/// An X error's name, by its code (X.h), for a message.
pub(crate) fn x_error_name(code: u8) -> String {
    let name = match code {
        2 => "BadValue",
        3 => "BadWindow",
        8 => "BadMatch",
        9 => "BadDrawable",
        10 => "BadAccess",
        11 => "BadAlloc",
        12 => "BadColor",
        14 => "BadIDChoice",
        16 => "BadLength",
        17 => "BadImplementation",
        _ => return format!("X error {code}"),
    };
    String::from(name)
}

impl LibX11 {
    /// The scale `Xft.dpi` says (its value over 96), 1 without one, `None`
    /// if it says something that is not a scale (anything but a number
    /// from 24 to 960: 0, a negative, `nan`, `1e40` made the scale 0,
    /// negative, NaN or infinite; any program may write it, the review of
    /// 2026-12-04). It is read from the root window's `RESOURCE_MANAGER`
    /// as it is now: desktops change it while windows are open (upstream
    /// read the copy Xlib keeps from when the display was opened, once).
    ///
    /// # Safety
    ///
    /// `display` is a live connection opened with this `LibX11`, used from
    /// the thread that opened it, and `root` is its root window.
    pub unsafe fn update_system_dpi(&mut self, display: *mut Display, root: Window) -> Option<f32> {
        let mut dpi_scale = Some(1.);
        if let Some(rms) = self.resources(display, root) {
            let db = (self.XrmGetStringDatabase)(rms.as_ptr());
            if !db.is_null() {
                let mut value = XrmValue { size: 0, addr: std::ptr::null_mut::<libc::c_char>() };
                let mut type_ = std::ptr::null_mut();
                if (self.XrmGetResource)(db, c"Xft.dpi".as_ptr() as _, c"Xft.Dpi".as_ptr() as _, &mut type_, &mut value)
                    != 0
                    && !type_.is_null()
                    && libc::strcmp(type_, c"String".as_ptr() as _) == 0
                {
                    let dpi = libc::atof(value.addr as *const _);
                    dpi_scale = (24.0..=960.0).contains(&dpi).then_some((dpi / 96.0) as f32);
                }
                (self.XrmDestroyDatabase)(db);
            }
        };
        dpi_scale
    }

    /// The root window's `RESOURCE_MANAGER` (what `xrdb` loads): text, at
    /// most a megabyte. `None` if there is none.
    unsafe fn resources(&mut self, display: *mut Display, root: Window) -> Option<std::ffi::CString> {
        const MOST: libc::c_long = 1 << 20;
        let (mut kind, mut format, mut items, mut after) = (0 as Atom, 0, 0, 0);
        let mut data = std::ptr::null_mut::<libc::c_uchar>();
        let status = (self.XGetWindowProperty)(
            display,
            root,
            self.extensions.resource_manager,
            0,
            MOST / 4,
            false as _,
            31, // STRING
            &mut kind,
            &mut format,
            &mut items,
            &mut after,
            &mut data,
        );
        let text = (status == 0 && format == 8 && !data.is_null()).then(|| {
            // SAFETY: Xlib returned `items` bytes (format 8) at `data`.
            let bytes = std::slice::from_raw_parts(data, items as usize);
            // A NUL inside ends it, as it ends the C string Xrm reads.
            let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
            std::ffi::CString::new(&bytes[..end]).unwrap_or_default()
        });
        if !data.is_null() {
            (self.XFree)(data as *mut libc::c_void);
        }
        text
    }

    /// Starts keeping the first X error of `display`'s requests from here
    /// on; [`Self::watched_error`] says what it was. A request's answer
    /// may be an error that comes later: what Xlib returns (a new window's
    /// id) says nothing of it. Errors of other connections (PRIMARY's in
    /// patter) are not kept, and none is printed.
    ///
    /// # Safety
    ///
    /// `display` is a live connection opened with this `LibX11`, used from
    /// the thread that opened it, and [`Self::watched_error`] is called
    /// for it before errors are watched on another display.
    pub unsafe fn watch_errors(&mut self, display: *mut Display) {
        // The errors of earlier requests go to the ignoring handler.
        (self.XSync)(display, false as _);
        WATCHED.store(display, Ordering::SeqCst);
        WATCHED_ERROR.store(0, Ordering::SeqCst);
        (self.XSetErrorHandler)(Some(keep_x_error));
    }

    /// Waits until the server has handled every request since
    /// [`Self::watch_errors`] and gives the first error's code, if one
    /// came; errors are ignored again from here on.
    ///
    /// # Safety
    ///
    /// `display` is a live connection opened with this `LibX11`, used from
    /// the thread that opened it, the one given to [`Self::watch_errors`].
    pub unsafe fn watched_error(&mut self, display: *mut Display) -> Option<u8> {
        (self.XSync)(display, false as _);
        // Back to the copy's own handler (upstream: to Xlib's, which ends
        // the process).
        self.ignore_errors();
        WATCHED.store(std::ptr::null_mut(), Ordering::SeqCst);
        std::num::NonZeroU8::new(WATCHED_ERROR.swap(0, Ordering::SeqCst)).map(|code| code.get())
    }

    /// X errors do not end the process (patter's). Xlib's own handler
    /// prints the error and calls `exit`, and the window sends requests
    /// that name other programs' windows (the answer to a request for the
    /// clipboard), which may be gone by the time the server sees them: a
    /// paste tool that exits early took the terminal and its shells with
    /// it. The handler is the process's, for every connection.
    ///
    /// # Safety
    ///
    /// libX11 is loaded (this `LibX11`); the handler stays the process's, so
    /// no other code may count on Xlib's or its own.
    pub unsafe fn ignore_errors(&mut self) {
        unsafe extern "C" fn ignore_x_error(_display: *mut Display, _event: *mut XErrorEvent) -> libc::c_int {
            0
        }
        (self.XSetErrorHandler)(Some(ignore_x_error));
    }

    /// The window's size in pixels, as the server has it.
    ///
    /// # Safety
    ///
    /// `display` is a live connection opened with this `LibX11`, used from
    /// the thread that opened it, and `window` is a window on it.
    pub unsafe fn query_window_size(&mut self, display: *mut Display, window: Window) -> (i32, i32) {
        let mut attribs: XWindowAttributes = std::mem::zeroed();
        (self.XGetWindowAttributes)(display, window, &mut attribs);
        (attribs.width, attribs.height)
    }

    /// Sets the window's title (cleaned of control characters).
    ///
    /// # Safety
    ///
    /// `display` is a live connection opened with this `LibX11`, used from
    /// the thread that opened it, and `window` is a window on it.
    pub unsafe fn update_window_title(&mut self, display: *mut Display, window: Window, title: &str) {
        let c_title = crate::title_c(title);

        (self.Xutf8SetWMProperties)(
            display,
            window,
            c_title.as_ptr(),
            c_title.as_ptr(),
            std::ptr::null_mut(),
            0 as libc::c_int,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
        (self.XChangeProperty)(
            display,
            window,
            self.extensions.net_wm_name,
            self.extensions.utf8_string,
            8,
            PropModeReplace,
            c_title.as_ptr() as *mut libc::c_uchar,
            c_title.as_bytes().len() as libc::c_int,
        );
        (self.XChangeProperty)(
            display,
            window,
            self.extensions.net_wm_icon_name,
            self.extensions.utf8_string,
            8 as libc::c_int,
            PropModeReplace,
            c_title.as_ptr() as *mut libc::c_uchar,
            c_title.as_bytes().len() as libc::c_int,
        );
        (self.XFlush)(display);
    }

    /// Sets the window's icon (`_NET_WM_ICON`).
    ///
    /// # Safety
    ///
    /// `display` is a live connection opened with this `LibX11`, used from
    /// the thread that opened it, and `window` is a window on it.
    pub unsafe fn update_window_icon(&mut self, display: *mut Display, window: Window, icon: &crate::conf::Icon) {
        let bytes_length = (icon.small.len() + icon.medium.len() + icon.big.len()) / 4 + 3 * 2;

        // "This is an array of 32bit packed CARDINAL ARGB" (c) freedesktop
        // While, in fact, X11 expect this to be 64bit on 64bit systems, which is proved
        // by quite a few "unsigned long icon[]" I've seen in quite a few real-life programs.
        // Leaving this comment nn case of icon-related bugs in the future.
        let mut icon_bytes: Vec<usize> = vec![0; bytes_length];
        let icons = [(16, &icon.small[..]), (32, &icon.medium[..]), (64, &icon.big[..])];

        {
            let mut target = icon_bytes.iter_mut();
            for (dim, pixels) in icons {
                *target.next().unwrap() = dim;
                *target.next().unwrap() = dim;
                for pixels in pixels.chunks(4) {
                    let r = pixels[0] as u32;
                    let g = pixels[1] as u32;
                    let b = pixels[2] as u32;
                    let a = pixels[3] as u32;

                    *target.next().unwrap() = ((r << 16) | (g << 8) | b | (a << 24)) as usize;
                }
            }
        }

        (self.XChangeProperty)(
            display,
            window,
            self.extensions.net_wm_icon,
            self.extensions.cardinal,
            32,
            PropModeReplace,
            icon_bytes.as_mut_ptr() as *mut _ as *mut _,
            icon_bytes.len() as _,
        );
    }

    /// Creates the window on `root` with a visual for `conf`'s context.
    ///
    /// # Safety
    ///
    /// `display` is a live connection opened with this `LibX11`, used from
    /// the thread that opened it, `root` is its root window, and `visual`
    /// (when not null) is a visual of that screen.
    pub unsafe fn create_window(
        &mut self,
        root: Window,
        display: *mut Display,
        visual: *mut Visual,
        depth: libc::c_int,
        conf: &crate::conf::Conf,
    ) -> Result<Window, X11Error> {
        let mut wa = XSetWindowAttributes {
            background_pixmap: 0,
            background_pixel: 0,
            border_pixmap: 0,
            border_pixel: 0,
            bit_gravity: 0,
            win_gravity: 0,
            backing_store: 0,
            backing_planes: 0,
            backing_pixel: 0,
            save_under: 0,
            event_mask: 0,
            do_not_propagate_mask: 0,
            override_redirect: 0,
            colormap: 0,
            cursor: 0,
        };
        libc::memset(
            &mut wa as *mut XSetWindowAttributes as *mut libc::c_void,
            0 as libc::c_int,
            ::std::mem::size_of::<XSetWindowAttributes>() as _,
        );
        let wamask = (CWBorderPixel | CWColormap | CWEventMask) as u32;

        // The colormap's errors are the window's too.
        self.watch_errors(display);
        if !visual.is_null() {
            let colormap = (self.XCreateColormap)(display, root, visual, AllocNone);
            wa.colormap = colormap;
        }
        wa.border_pixel = 0 as libc::c_int as libc::c_ulong;
        wa.event_mask = StructureNotifyMask
            | KeyPressMask
            | KeyReleaseMask
            | PointerMotionMask
            | ButtonPressMask
            | ButtonReleaseMask
            | ExposureMask
            | FocusChangeMask
            | VisibilityChangeMask
            | EnterWindowMask
            | LeaveWindowMask
            | PropertyChangeMask;

        let window = (self.XCreateWindow)(
            display,
            root,
            0 as libc::c_int,
            0 as libc::c_int,
            conf.window_width as _,
            conf.window_height as _,
            0 as libc::c_int as libc::c_uint,
            depth,
            InputOutput as libc::c_uint,
            visual,
            wamask as libc::c_ulong,
            &mut wa,
        );
        // The id comes from Xlib before the server has seen the request
        // (upstream asserted it was not 0, which it never is): the server's
        // refusal is an error, which comes later.
        if let Some(code) = self.watched_error(display) {
            if wa.colormap != 0 {
                (self.XFreeColormap)(display, wa.colormap);
            }
            return Err(X11Error::WindowRefused(x_error_name(code)));
        }

        let mut protocols: [Atom; 1] = [self.extensions.wm_delete_window];
        (self.XSetWMProtocols)(display, window, protocols.as_mut_ptr(), 1 as libc::c_int);
        let hints = (self.XAllocSizeHints)();
        (*hints).flags |= PWinGravity;
        if !conf.window_resizable {
            (*hints).flags |= PMinSize | PMaxSize;
            (*hints).min_width = conf.window_width;
            (*hints).min_height = conf.window_height;
            (*hints).max_width = conf.window_width;
            (*hints).max_height = conf.window_height;
        }
        (*hints).win_gravity = StaticGravity;
        (self.XSetWMNormalHints)(display, window, hints);
        (self.XFree)(hints as *mut libc::c_void);

        let class_hint = (self.XAllocClassHint)();
        let wm_class = std::ffi::CString::new(conf.platform.linux_wm_class).unwrap();
        (*class_hint).res_name = wm_class.as_ptr() as _;
        (*class_hint).res_class = wm_class.as_ptr() as _;
        (self.XSetClassHint)(display, window, class_hint);
        (self.XFree)(class_hint as *mut libc::c_void);

        if let Some(ref icon) = conf.icon {
            self.update_window_icon(display, window, icon);
        }
        // For an unknown reason, this should happen after update_window_icon,
        // otherwise X11 will skip ChangeProperty(WM_ICON)
        self.update_window_title(display, window, &conf.window_title);

        Ok(window)
    }

    /// Maps and raises the window.
    ///
    /// # Safety
    ///
    /// `display` is a live connection opened with this `LibX11`, used from
    /// the thread that opened it, and `window` is a window on it.
    pub unsafe fn show_window(&mut self, display: *mut Display, window: Window) {
        (self.XMapWindow)(display, window);
        (self.XRaiseWindow)(display, window);
        (self.XFlush)(display);
    }
}
