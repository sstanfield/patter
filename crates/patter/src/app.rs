//! The window's application: events in, frames out (`PLAN.md` 5, 11.1).

use std::sync::Arc;
use std::time::{Duration, Instant};

use patter_font::Fonts;
use patter_platform::{App, ClipboardKind, CursorIcon, Gpu, Mods, MouseButton, Platform, PlatformEvent};
use patter_pty::{Pty, WinSize};
use patter_render::{FrameBuilder, FrameOptions, Insets, Overlays, Size, Span, StatusLine, WindowRenderer, render};
use patter_vt::input::{
    Key, MouseButton as VtButton, MouseEvent, MouseEventKind, encode_focus, encode_key, encode_mouse, encode_paste,
};
use patter_vt::{GridSize, MouseTracking, ScrollDelta, Terminal};

use crate::config::{Action, Bell, Config};
use crate::fonts::{FontSet, pixel_size};
use crate::popups::{Popups, Theme};
use patter_session::gestures::{AUTOSCROLL, Gestures, Outcome as GestureOutcome, Pointer};
use patter_session::io::Shared;
use patter_session::io::{FrameWaker, SharedLock, Timers, Writer};
use patter_session::keys::{Keyboard, Outcome};

pub(crate) mod ui;
use crate::mouse::{GridPos, grid_pos};

/// How long synchronized output (mode 2026) may hold the screen.
const SYNC_TIMEOUT: Duration = Duration::from_millis(150);
/// How long updates that follow each other without a frame in between may
/// hold it together (a program that is always inside an update still gets
/// drawn).
const SYNC_LIMIT: Duration = Duration::from_millis(500);
/// Visual bell length.
const BELL: Duration = Duration::from_millis(100);
/// Cursor blink half-period.
const BLINK: Duration = Duration::from_millis(500);
/// The shortest time between frames for output (120 Hz; where the swap
/// waits for vsync, that sets the pace instead).
const FRAME_INTERVAL: Duration = Duration::from_micros(8_333);

/// A configuration reload was asked for (SIGUSR1); the main thread
/// reloads at its next frame.
static RELOAD_REQUESTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Wakes the main thread for it, once the window exists.
static RELOAD_WAKER: std::sync::OnceLock<FrameWaker> = std::sync::OnceLock::new();

/// SIGUSR1 reloads the configuration (st's convention). Installed first
/// thing, before the child starts: a signal before the window exists would
/// otherwise end patter (the default action). The signal's thread only
/// sets a flag and wakes the main thread.
pub fn handle_sigusr1() {
    let _ = patter_pty::on_sigusr1(|| {
        RELOAD_REQUESTED.store(true, std::sync::atomic::Ordering::Release);
        if let Some(w) = RELOAD_WAKER.get() {
            w.wake();
        }
    });
}

/// Everything `main` prepared before the window opened.
pub struct Setup {
    /// The configuration.
    pub cfg: Config,
    /// The font faces.
    pub fontset: FontSet,
    /// The font size in points.
    pub points: f32,
    /// The terminal, shared with its parser thread.
    pub shared: Arc<SharedLock>,
    /// The child.
    pub pty: Pty,
    /// Keep the window after the child exits.
    pub hold: bool,
    /// Print statistics.
    pub stats: bool,
    /// A fixed title from `-t` (the initial one; applications may change it).
    pub title: String,
    /// The grid size the PTY was started with (and the window was sized for).
    pub grid: (u16, u16),
    /// Problems in the configuration file (its name, one line each), shown
    /// in a message window.
    pub config_problems: Option<(String, Vec<String>)>,
    /// The configuration file given with `--config` (else the default
    /// places are searched), for reloading.
    pub config_path: Option<std::path::PathBuf>,
    /// The configuration file that was read, if one was found.
    pub config_file: Option<std::path::PathBuf>,
    /// What the About window says that `main` knows.
    pub about: crate::about::Fixed,
    /// `-f` and `-s`: they keep winning over the file after a reload.
    pub cli_font: Option<String>,
    /// See `cli_font`.
    pub cli_size: Option<f32>,
    /// `-c` and `-g`, for new windows (they start like this one).
    pub cli_class: Option<String>,
    /// See `cli_class`.
    pub cli_geometry: Option<(u16, u16)>,
    /// The child is a program given with `-e`, not a shell: while it runs,
    /// closing the window interrupts it (`confirm_close`).
    pub child_is_program: bool,
}

/// The popups' colours, from the terminal's.
fn popup_theme(cfg: &Config) -> Theme {
    Theme { background: cfg.colors.background, foreground: cfg.colors.foreground, accent: cfg.colors.selection }
}

#[derive(Default)]
struct Stats {
    since: Option<Instant>,
    frames: u32,
    built: u32,
    worst: Duration,
    over_budget: u32,
    parsed_at_start: u64,
}

/// The terminal window.
pub struct Term {
    cfg: Config,
    hold: bool,
    shared: Arc<SharedLock>,
    waker: FrameWaker,
    writer: Writer,
    timers: Timers,
    pty: Pty,
    fontset: FontSet,
    fonts: Fonts,
    points: f32,
    /// The size at start (`-s` or the configuration), for "font reset".
    base_points: f32,
    scale: f32,
    builder: FrameBuilder,
    renderer: Box<dyn WindowRenderer>,
    viewport: Size,
    grid: (u16, u16),
    keyboard: Keyboard,
    /// Recompute the grid at the next frame (resize, font change).
    relayout: bool,
    /// Rebuild the frame even without terminal damage.
    dirty: bool,
    sync: SyncHold,
    /// The viewport of the last frame built.
    drawn_viewport: Size,
    bell_until: Option<Instant>,
    blink_epoch: Instant,
    eof_seen: bool,
    exit_shown: bool,
    /// The grid the window should have, until the first layout checks it.
    want_grid: Option<(u16, u16)>,
    pointer: (f32, f32),
    /// The link under the pointer while the link modifier is held (Cmd on
    /// macOS, Ctrl elsewhere): underlined, opened by a click.
    hover: Option<patter_vt::links::Link>,
    /// What an input method is composing (drawn at the cursor).
    preedit: String,
    /// The cursor cell last given to the platform for input methods.
    ime_area: Option<(i32, i32, u32, u32)>,
    wheel: WheelAcc,
    title: String,
    stats: Option<Stats>,
    /// The mouse: the selection (`PLAN.md` 10.4), drags, reports to the
    /// program (`patter_session::gestures`, shared with pitter).
    gestures: Gestures,
    /// When a drag outside the grid scrolls next.
    next_autoscroll: Option<Instant>,
    /// When `--hold` next checks whether the child exited.
    exit_poll_at: Option<Instant>,
    /// The title before programs changed it (`-t`, or "patter"): what an
    /// empty title restores.
    default_title: String,
    /// The text area in pixels last given to the PTY.
    pty_px: (u32, u32),
    /// The mouse cursor shown: the I-beam where a drag selects, the arrow
    /// where the program has the mouse.
    icon: CursorIcon,
    /// Modifiers last seen (key and mouse events).
    mods: Mods,
    /// The popups (always present since they take the loaded fonts; still
    /// an `Option` from when they read the font file again).
    popups: Option<Popups>,
    search: patter_vt::search::Search,
    /// OSC 52 reads allowed for this window (asked once).
    osc52_allowed: Option<bool>,
    /// OSC 52 reads waiting for that answer.
    pending_queries: Vec<(patter_vt::ClipboardKind, &'static [u8])>,
    /// A paste waiting for confirmation.
    pending_paste: Option<String>,
    /// The hyperlink the context menu was opened on.
    menu_link: Option<String>,
    /// Where the hovered link leads, for the status line (D-81), and
    /// whether the line goes over the top row (the pointer is in the lower
    /// half of the grid: it covers neither the link nor, mostly, a menu).
    hover_status: Option<(String, bool)>,
    /// The same for the link the context menu was opened on (placed by
    /// where it was opened).
    menu_status: Option<(String, bool)>,
    /// The configuration file in use (the last one read), for About.
    config_file: Option<std::path::PathBuf>,
    about: crate::about::Fixed,
    /// The window system the window is on, as it says, for About (it was
    /// guessed from the environment before the window was open, and a
    /// display named there may not have been there).
    window_system: &'static str,
    /// For a configuration reload: `--config`, `-f`, `-s`.
    config_path: Option<std::path::PathBuf>,
    cli_font: Option<String>,
    cli_size: Option<f32>,
    cli_class: Option<String>,
    cli_geometry: Option<(u16, u16)>,
    child_is_program: bool,
}

/// The renderer that goes with the window's backend.
fn renderer_for(gpu: Gpu) -> Box<dyn WindowRenderer> {
    match gpu {
        #[cfg(target_os = "linux")]
        Gpu::Gl(ctx) => Box::new(patter_render_miniquad::MiniquadRenderer::new(ctx)),
        #[cfg(target_os = "macos")]
        Gpu::Metal(surface) => match patter_render_metal::MetalRenderer::new(surface) {
            Ok(r) => Box::new(r),
            Err(e) => {
                eprintln!("patter: cannot draw with Metal: {e}");
                std::process::exit(1);
            }
        },
    }
}

impl Term {
    /// Opens the terminal in the new window.
    pub fn new(platform: &mut dyn Platform, gpu: Gpu, s: Setup) -> Term {
        let started = Instant::now();
        let renderer = renderer_for(gpu);
        let renderer_ready = started.elapsed();
        // A scale nothing can draw at (a bad `Xft.dpi` once gave 0 or
        // infinity) is taken as 1, as a resize ignores it.
        let scale = Some(platform.dpi_scale()).filter(|s| s.is_finite() && *s > 0.0).unwrap_or(1.0);
        let fonts = Fonts::new(s.fontset.config(pixel_size(s.points, scale), &s.cfg));
        let (w, h) = platform.framebuffer_size();
        let builder = FrameBuilder::new(frame_options(&s.cfg, scale));
        let raw = platform.waker();
        let waker = FrameWaker::new(std::sync::Arc::new(move || raw.wake()), FRAME_INTERVAL);
        let timers = Timers::spawn(waker.raw());
        waker.set_timers(timers.clone());
        let wake = waker.clone();
        let writer: Writer = patter_session::io::start(&s.pty, s.shared.clone(), move || wake.wake())
            .expect("the terminal's I/O threads");
        platform.set_title(&s.title);
        platform.set_cursor_icon(CursorIcon::Text);
        if s.stats {
            let m = fonts.metrics();
            eprintln!(
                "patter: {} (ready in {:.1} ms), scale {scale}, font {} at {} px (cell {}x{}), {} fallback fonts",
                renderer.info(),
                renderer_ready.as_secs_f64() * 1000.0,
                s.fontset.regular_path.display(),
                pixel_size(s.points, scale),
                m.width,
                m.height,
                s.fontset.fallback.len()
            );
        }
        let theme = popup_theme(&s.cfg);
        // The UI uses the terminal's own fonts (Turbo Ferret reads the first
        // face of a collection: for a regular face further in, the UI shows
        // the file's first face).
        let popups = Some(Popups::new(s.fontset.regular.clone(), s.fontset.fallback.clone(), theme, scale, (w, h)));
        let mut term = Term {
            keyboard: Keyboard::new(s.cfg.option_as_alt()),
            cfg: s.cfg,
            hold: s.hold,
            shared: s.shared,
            waker,
            writer,
            timers,
            pty: s.pty,
            fontset: s.fontset,
            fonts,
            points: s.points,
            base_points: s.points,
            scale,
            builder,
            renderer,
            viewport: Size::new(w, h),
            grid: s.grid,
            relayout: true,
            dirty: true,
            sync: SyncHold::default(),
            drawn_viewport: Size::default(),
            bell_until: None,
            blink_epoch: Instant::now(),
            eof_seen: false,
            exit_shown: false,
            want_grid: Some(s.grid),
            pointer: (0.0, 0.0),
            hover: None,
            preedit: String::new(),
            ime_area: None,
            wheel: WheelAcc::default(),
            default_title: s.title.clone(),
            title: s.title,
            stats: s.stats.then(Stats::default),
            gestures: Gestures::default(),
            next_autoscroll: None,
            exit_poll_at: None,
            pty_px: (0, 0),
            icon: CursorIcon::Text,
            mods: Mods::default(),
            popups,
            search: ui::new_search(),
            osc52_allowed: None,
            pending_queries: Vec::new(),
            pending_paste: None,
            menu_link: None,
            hover_status: None,
            menu_status: None,
            config_file: s.config_file,
            about: s.about,
            window_system: platform.window_system(),
            config_path: s.config_path,
            cli_font: s.cli_font,
            cli_size: s.cli_size,
            cli_class: s.cli_class,
            cli_geometry: s.cli_geometry,
            child_is_program: s.child_is_program,
        };
        if let Some((file, problems)) = s.config_problems {
            term.show_config_problems(&file, &problems);
        }
        // Debugging aid, with `PATTER_SCREENSHOT`: the About or the Help
        // window open from the start (they need a real window's state).
        match crate::debug_var("PATTER_SHOW").as_deref().and_then(std::ffi::OsStr::to_str) {
            Some("about") => term.show_about(),
            Some("help") => term.show_help(),
            _ => {}
        }
        let _ = RELOAD_WAKER.set(term.waker.clone());
        term
    }

    fn request_frame(&self) {
        self.waker.wake();
    }

    /// The cursor's cell in framebuffer pixels (where input methods show
    /// their candidates), if it is on screen.
    fn cursor_cell(&self, term: &patter_vt::Terminal) -> Option<(i32, i32, u32, u32)> {
        let c = term.cursor();
        let row = c.row + term.display_offset();
        let (cols, rows) = (term.size().cols as usize, term.size().rows as usize);
        if row >= rows || c.col >= cols {
            return None;
        }
        let (m, p) = (self.fonts.metrics(), self.builder.options().padding);
        let x = p.left + c.col as u32 * m.width;
        let y = p.top + row as u32 * m.height;
        Some((x as i32, y as i32, m.width, m.height))
    }

    /// New fonts for the size and scale; the grid follows at the next frame.
    fn reload_fonts(&mut self) {
        self.fonts = Fonts::new(self.fontset.config(pixel_size(self.points, self.scale), &self.cfg));
        let old = *self.builder.options();
        let opts =
            FrameOptions { focused: old.focused, cursor_on: old.cursor_on, ..frame_options(&self.cfg, self.scale) };
        self.builder.set_options(opts);
        self.relayout = true;
        self.dirty = true;
    }

    fn relayout(&mut self, platform: &mut dyn Platform) {
        self.relayout = false;
        self.dirty = true;
        let m = self.fonts.metrics();
        let (cols, rows) = self.builder.grid_size(self.viewport, m);
        // Once: if the window did not come out at the requested grid (the
        // scale was not known before it opened), resize it.
        if let Some(want) = self.want_grid.take()
            && want != (cols, rows)
        {
            let p = self.builder.options().padding;
            let (w, h) = (want.0 as u32 * m.width + p.left + p.right, want.1 as u32 * m.height + p.top + p.bottom);
            platform.set_content_size(w, h);
        }
        let px = (cols as u32 * m.width, rows as u32 * m.height);
        {
            let mut g = self.shared.lock_main();
            g.host.size_px = Some(px);
            if (cols, rows) != self.grid {
                g.term.resize(GridSize::new(cols, rows));
            }
        }
        // The PTY learns the cell grid and the text area in pixels (which
        // changes with the font size even when the grid does not).
        if (cols, rows) != self.grid || px != self.pty_px {
            self.grid = (cols, rows);
            self.pty_px = px;
            let ws =
                WinSize { cols, rows, px_w: px.0.min(u16::MAX as u32) as u16, px_h: px.1.min(u16::MAX as u32) as u16 };
            let _ = self.pty.resize(ws);
        }
    }

    /// Sends input to the child; the view returns to the live screen.
    fn send_input(&mut self, bytes: Vec<u8>) {
        if bytes.is_empty() {
            return;
        }
        self.writer.send(bytes);
        let mut g = self.shared.lock_main();
        if g.term.display_offset() != 0 {
            g.term.scroll_display(ScrollDelta::Bottom);
            drop(g);
            self.request_frame();
        }
        // Typing shows the cursor (blink restarts in the visible phase).
        self.blink_epoch = Instant::now();
    }

    /// Under key pass-through (D-91): a chord bound to a session action
    /// goes to the program instead (copy only when there is nothing to copy
    /// here), and so does a Cmd chord bound to nothing.
    fn passes(&self, bound: Option<Action>, mods: Mods) -> bool {
        // (The selection is looked at only for copy: it locks the terminal.)
        let selected = bound == Some(Action::Copy) && !self.selection_text().is_empty();
        crate::config::passes_through(bound, mods.logo, selected)
    }

    fn scroll(&mut self, delta: ScrollDelta) {
        self.shared.lock_main().term.scroll_display(delta);
        self.request_frame();
    }

    fn action(&mut self, a: Action, platform: &mut dyn Platform) {
        match a {
            Action::None => {}
            Action::Copy => {
                let text = self.selection_text();
                if !text.is_empty() {
                    platform.clipboard().set(ClipboardKind::Clipboard, &text);
                }
            }
            Action::Paste => self.paste(ClipboardKind::Clipboard, platform),
            Action::Find => self.open_search(),
            Action::PastePrimary => self.paste(ClipboardKind::Primary, platform),
            Action::SelectAll => {
                if !self.gestures.select_all(&self.shared.lock_main().term) {
                    return;
                }
                self.selection_changed();
                self.finish_selection(platform);
            }
            Action::FontBigger | Action::FontSmaller | Action::FontReset => {
                self.set_points(next_points(a, self.points, self.base_points))
            }
            Action::ScrollPageUp => self.scroll(ScrollDelta::PageUp),
            Action::ScrollPageDown => self.scroll(ScrollDelta::PageDown),
            Action::ScrollLineUp => self.scroll(ScrollDelta::Lines(1)),
            Action::ScrollLineDown => self.scroll(ScrollDelta::Lines(-1)),
            Action::ScrollTop => self.scroll(ScrollDelta::Top),
            Action::ScrollBottom => self.scroll(ScrollDelta::Bottom),
            Action::NewWindow => self.new_window(),
            Action::PreviousPrompt => self.jump_to_prompt(true),
            Action::NextPrompt => self.jump_to_prompt(false),
            Action::ReloadConfig => self.reload_config(),
            Action::Help => self.show_help(),
            Action::About => self.show_about(),
        }
    }

    /// What the About window says about this window now.
    pub(crate) fn about_state(&self) -> crate::about::State {
        let m = self.fonts.metrics();
        let scrollback = {
            let g = self.shared.lock_main();
            // The terminal's own size: a reload's applies to new windows.
            (g.term.line_count().saturating_sub(g.term.size().rows as usize), g.term.scrollback_lines())
        };
        crate::about::State {
            renderer: self.renderer.info(),
            window_system: self.window_system.to_string(),
            miniquad: self.about.miniquad,
            grid: self.grid,
            pixels: (self.viewport.w, self.viewport.h),
            scale: self.scale,
            font: self.fontset.regular.family().to_string(),
            points: self.points,
            font_px: pixel_size(self.points, self.scale),
            cell: (m.width, m.height),
            fallbacks: self.fontset.fallback.len(),
            term: self.about.term.clone(),
            program: self.about.program.clone(),
            pid: self.pty.pid(),
            scrollback,
            config: self.config_file.clone(),
            home: std::env::var_os("HOME").filter(|h| !h.is_empty()).map(std::path::PathBuf::from),
        }
    }

    /// Reads the configuration again (`PLAN.md` 11.2): fonts, colors,
    /// padding, key bindings and the rest apply now; colors and the cursor
    /// shape a program set stay (`Terminal::set_options`); the scrollback
    /// size and the shell need a new window. `-f` and `-s` keep winning.
    /// Problems are shown as at start; an unreadable file changes nothing.
    fn reload_config(&mut self) {
        let (cfg, problems) = match crate::config::reload(self.config_path.as_deref(), Some(&self.cfg)) {
            Ok((cfg, file, problems)) => {
                self.config_file = file;
                (cfg, problems)
            }
            Err(e) => {
                self.show_config_problems("the configuration", &[e]);
                return;
            }
        };
        let mut cfg = cfg;
        let mut font_problem = None;
        let fonts_changed = !same_fonts(&cfg, &self.cfg);
        if fonts_changed {
            match crate::fonts::load_set(&cfg, self.cli_font.as_deref()) {
                Ok(set) => self.fontset = set,
                Err(e) => {
                    // The fonts in use stay, and so do their settings: the
                    // next reload tries the file's fonts again.
                    keep_fonts(&mut cfg, &self.cfg);
                    font_problem = Some(format!("{e} (the font in use stays)"));
                }
            }
        }
        (self.points, self.base_points) =
            reloaded_size(self.cfg.font_size, cfg.font_size, self.cli_size, self.points, self.base_points);
        self.shared.lock_main().term.set_options(cfg.term_options());
        self.keyboard.set_option_as_alt(cfg.option_as_alt());
        self.cfg = cfg;
        self.reload_fonts();
        // The popups take the new fonts and colours (D-136).
        let theme = popup_theme(&self.cfg);
        let (font, fallback) = (self.fontset.regular.clone(), self.fontset.fallback.clone());
        if let Some(p) = &mut self.popups
            && (fonts_changed || p.theme() != theme)
        {
            p.restyle(font, fallback, theme);
        }
        self.request_frame();
        match (problems, font_problem) {
            (Some((file, mut lines)), f) => {
                lines.extend(f);
                self.show_config_problems(&file, &lines);
            }
            (None, Some(f)) => self.show_config_problems("the configuration", &[f]),
            (None, None) => {}
        }
    }

    /// Scrolls to the prompt (OSC 133) before or after the top of the view;
    /// past the last one, back to the live screen.
    fn jump_to_prompt(&mut self, up: bool) {
        let mut g = self.shared.lock_main();
        let top = g.term.view_top();
        match g.term.prompt_line(top, up) {
            Some(line) => g.term.scroll_to_line(line),
            None if !up => g.term.scroll_display(ScrollDelta::Bottom),
            None => return,
        }
        drop(g);
        self.request_frame();
    }

    /// Pastes a clipboard (`PLAN.md` 10.5: newlines as CR, bracketed paste
    /// stripped of ESC, controls removed without it).
    fn paste(&mut self, kind: ClipboardKind, platform: &mut dyn Platform) {
        if let Some(text) = platform.clipboard().get(kind)
            && self.paste_allowed(&text)
        {
            self.send_paste(&text);
        }
    }

    fn send_paste(&mut self, text: &str) {
        let mut out = Vec::new();
        {
            let g = self.shared.lock_main();
            encode_paste(text, g.term.modes(), self.cfg.paste_sanitize, &mut out);
        }
        self.send_input(out);
    }

    fn selection_text(&self) -> String {
        self.gestures.text(&self.shared.lock_main().term, &self.cfg.word_separators)
    }

    fn selection_changed(&mut self) {
        self.dirty = true;
        self.request_frame();
    }

    /// A selection was made: it becomes the primary selection (and the
    /// clipboard with `copy_on_select`).
    fn finish_selection(&mut self, platform: &mut dyn Platform) {
        let text = self.selection_text();
        if text.is_empty() {
            return;
        }
        platform.clipboard().set(ClipboardKind::Primary, &text);
        if self.cfg.copy_on_select {
            platform.clipboard().set(ClipboardKind::Clipboard, &text);
        }
    }

    fn grid_pos(&self, x: f32, y: f32) -> GridPos {
        grid_pos(x, y, self.builder.options().padding, self.fonts.metrics(), self.grid)
    }

    /// The pointer for the gestures: in cells, with the boundary the
    /// pixels say is nearer.
    fn pointer_at(&self, x: f32, y: f32) -> Pointer {
        let p = self.grid_pos(x, y);
        Pointer { row: p.row, col: p.col, boundary: Some(p.boundary), px: p.px, py: p.py, outside: p.outside }
    }

    /// Acts on what a mouse event asked for.
    fn gesture(&mut self, out: GestureOutcome, platform: &mut dyn Platform) {
        if !out.to_program.is_empty() {
            self.writer.send(out.to_program);
        }
        if out.redraw {
            self.selection_changed();
        }
        if out.selected {
            self.finish_selection(platform);
        }
        if out.paste_primary {
            self.paste(ClipboardKind::Primary, platform);
        }
        if out.autoscroll && self.next_autoscroll.is_none() {
            let at = Instant::now() + AUTOSCROLL;
            self.next_autoscroll = Some(at);
            self.timers.at(at);
        }
    }

    fn mouse_down(&mut self, button: MouseButton, x: f32, y: f32, mods: Mods, platform: &mut dyn Platform) {
        self.pointer = (x, y);
        self.mods = mods;
        // A click with the link modifier on a link opens it (before the
        // program's mouse reporting: the modifier says what is meant).
        if button == MouseButton::Left
            && Self::link_modifier(mods)
            && let Some(link) = self.link_at((x, y))
        {
            self.open_link(&link.uri, platform);
            return;
        }
        let p = self.pointer_at(x, y);
        let out = self.gestures.press(&self.shared.lock_main().term, button, p, mods, Instant::now());
        self.gesture(out, platform);
    }

    fn mouse_up(&mut self, button: MouseButton, x: f32, y: f32, mods: Mods, platform: &mut dyn Platform) {
        self.pointer = (x, y);
        self.mods = mods;
        let p = self.pointer_at(x, y);
        let out = self.gestures.release(&self.shared.lock_main().term, button, p, mods);
        self.gesture(out, platform);
    }

    fn mouse_move(&mut self, x: f32, y: f32, mods: Mods, platform: &mut dyn Platform) {
        self.pointer = (x, y);
        self.mods = mods;
        self.update_icon(platform);
        let p = self.pointer_at(x, y);
        let out = self.gestures.motion(&self.shared.lock_main().term, p, mods);
        self.gesture(out, platform);
    }

    /// Dragging a selection above or below the grid scrolls: one step every
    /// `AUTOSCROLL`, more lines the further away, and nothing (no redraw)
    /// when the view cannot scroll further.
    fn autoscroll(&mut self, now: Instant) {
        if !self.gestures.selecting() {
            self.next_autoscroll = None;
            return;
        }
        if self.next_autoscroll.is_some_and(|t| now < t) {
            return; // its timer is armed
        }
        let p = self.pointer_at(self.pointer.0, self.pointer.1);
        let out = self.gestures.autoscroll(&mut self.shared.lock_main().term, p);
        if out.redraw {
            self.dirty = true;
        }
        self.next_autoscroll = None;
        if out.autoscroll {
            let at = now + AUTOSCROLL;
            self.next_autoscroll = Some(at);
            self.timers.at(at);
        }
    }

    /// The I-beam where a drag selects; the arrow where the program has
    /// the mouse (Shift takes it back: the I-beam again, unless the
    /// program has Shift too: XTSHIFTESCAPE).
    fn update_icon(&mut self, platform: &mut dyn Platform) {
        self.update_hover();
        let modes = *self.shared.lock_main().term.modes();
        let reporting = modes.mouse != MouseTracking::None;
        let want = if self.hover.is_some() {
            CursorIcon::Pointer
        } else if reporting && (!self.mods.shift || modes.shift_escape) {
            CursorIcon::Default
        } else {
            CursorIcon::Text
        };
        if want != self.icon {
            self.icon = want;
            platform.set_cursor_icon(want);
        }
    }

    /// The link modifier: Cmd on macOS, Ctrl elsewhere (`PLAN.md` 11.4).
    fn link_modifier(mods: Mods) -> bool {
        if cfg!(target_os = "macos") { mods.logo } else { mods.ctrl && !mods.alt }
    }

    /// Looks for a link under the pointer while the link modifier is held.
    fn update_hover(&mut self) {
        // A menu or a question over the terminal; the search bar is beside it.
        let popup = self.popups.as_ref().is_some_and(Popups::is_modal);
        let hover = if Self::link_modifier(self.mods) && !popup && !self.gestures.selecting() {
            self.link_at(self.pointer)
        } else {
            None
        };
        let top = self.status_top(self.pointer);
        if hover != self.hover {
            self.hover_status = hover.as_ref().map(|l| (Self::link_status(&l.uri), top));
            self.hover = hover;
            self.dirty = true;
            self.request_frame();
        } else if let Some((_, old)) = &mut self.hover_status
            && *old != top
        {
            // The pointer crossed the middle on the same link.
            *old = top;
            self.dirty = true;
            self.request_frame();
        }
    }

    /// What the status line says about a link (`links::describe`).
    pub(super) fn link_status(uri: &str) -> String {
        crate::links::describe(uri, patter_pty::hostname().as_deref())
    }

    /// Whether the status line for a link at `at` goes over the top row.
    pub(super) fn status_top(&self, at: (f32, f32)) -> bool {
        status_on_top(self.grid_pos(at.0, at.1).row, self.grid.1 as usize)
    }

    /// The hovered link's cells in view rows, for the frame.
    fn hover_spans(&self, term: &Terminal) -> Vec<Span> {
        let Some(l) = &self.hover else { return Vec::new() };
        let (cols, rows) = (term.size().cols as usize, term.size().rows as usize);
        let top = term.view_top();
        (0..rows)
            .filter_map(|v| {
                let (c0, c1) = l.range.columns(top + v, cols)?;
                Some(Span { row: v as u16, col0: c0 as u16, col1: c1 as u16 })
            })
            .collect()
    }

    fn set_points(&mut self, p: f32) {
        if p != self.points {
            self.points = p;
            self.reload_fonts();
            self.request_frame();
        }
    }

    /// Starts another patter in the shell's directory (`PLAN.md` 11.1).
    fn new_window(&mut self) {
        let Ok(exe) = std::env::current_exe() else { return };
        let dir = self.pty.foreground_cwd().or_else(|| self.osc7_dir());
        let args = new_window_args(
            self.config_path.as_deref(),
            self.cli_font.as_deref(),
            self.cli_size,
            self.cli_class.as_deref(),
            self.cli_geometry,
            dir.as_deref(),
        );
        let child = new_window_command(&exe, args).spawn();
        // Reaped when it exits (no zombie while this window lives on).
        if let Ok(mut child) = child {
            let _ = std::thread::Builder::new().name("patter-new-window".into()).spawn(move || child.wait());
        }
    }

    fn osc7_dir(&self) -> Option<std::path::PathBuf> {
        let g = self.shared.lock_main();
        osc7_dir(g.host.cwd.as_deref()?, patter_pty::hostname().as_deref())
    }

    /// `dy` in notches (the platform converts its units).
    fn wheel(&mut self, dy: f32, mods: Mods) {
        let per_notch = self.cfg.wheel_lines;
        let Some((n, notches)) = wheel_step(&mut self.wheel, dy, per_notch) else { return };
        let up = dy > 0.0;
        let mut g = self.shared.lock_main();
        let modes = *g.term.modes();
        let mut out = Vec::new();
        // Shift takes the wheel back, unless the program has Shift too.
        let shift_takes = mods.shift && !modes.shift_escape;
        if modes.mouse != MouseTracking::None && !shift_takes {
            // One wheel event per notch, at the pointer.
            let p = self.grid_pos(self.pointer.0, self.pointer.1);
            let button = if up { VtButton::WheelUp } else { VtButton::WheelDown };
            for _ in 0..notches {
                let ev = MouseEvent {
                    kind: MouseEventKind::Press,
                    button,
                    col: p.col as u16,
                    row: p.row as u16,
                    px: p.px,
                    py: p.py,
                    mods: patter_session::mouse::vt_mods(mods),
                };
                encode_mouse(ev, &modes, &mut out);
            }
        } else if modes.alt_screen && !shift_takes {
            // Alternate scroll: arrows, so less and vim scroll.
            let key = if n > 0 { Key::Up } else { Key::Down };
            for _ in 0..n.unsigned_abs() {
                encode_key(key, Default::default(), &modes, &mut out);
            }
        } else if n != 0 {
            g.term.scroll_display(ScrollDelta::Lines(n as isize));
            drop(g);
            self.request_frame();
            return;
        }
        drop(g);
        if !out.is_empty() {
            self.writer.send(out);
        }
    }

    /// Host side effects collected by the parser thread.
    fn host_effects(&mut self, platform: &mut dyn Platform, now: Instant) {
        let (title, bell, clips, queries, eof) = {
            let mut g = self.shared.lock_main();
            let h = &mut g.host;
            let queries = std::mem::take(&mut h.clipboard_queries);
            (h.title.take(), std::mem::take(&mut h.bell), std::mem::take(&mut h.clipboard), queries, g.eof)
        };

        if let Some(t) = title {
            let t = if t.is_empty() { self.default_title.clone() } else { t };
            platform.set_title(&t);
            self.title = t;
        }
        if bell && self.cfg.bell == Bell::Visual {
            let until = now + BELL;
            self.bell_until = Some(until);
            self.timers.at(until);
            let fg = self.cfg.colors.foreground;
            self.renderer.set_flash(Some([fg.r, fg.g, fg.b, 0x40]));
        }
        // Only the last store per clipboard matters.
        let last = |k| clips.iter().rposition(|(kind, _)| *kind == k);
        let keep = [last(patter_vt::ClipboardKind::Clipboard), last(patter_vt::ClipboardKind::Primary)];
        for (i, (kind, data)) in clips.into_iter().enumerate() {
            if !keep.contains(&Some(i)) {
                continue;
            }
            if let Ok(text) = String::from_utf8(data) {
                platform.clipboard().set(clipboard_kind(kind), &text);
            }
        }
        // OSC 52 reads (`osc52 = "copy-paste"`), after the stores, which
        // came first in the output; asked once per window.
        self.clipboard_queries(queries, platform);
        if eof && !self.eof_seen {
            self.eof_seen = true;
            if let Some(path) = crate::debug_var("PATTER_SCREENSHOT") {
                self.screenshot(std::path::Path::new(&path), platform);
            }
            if !self.hold {
                platform.quit();
            }
        }
        // --hold: show the exit status once the child has exited. The end of
        // output does not mean that (the child may have closed the terminal
        // and kept running), and waiting would freeze the window: poll.
        if self.eof_seen && self.hold && !self.exit_shown && self.exit_poll_at.is_none_or(|t| now >= t) {
            match exit_title(&self.title, &self.pty) {
                Some(t) => {
                    platform.set_title(&t);
                    self.exit_shown = true;
                }
                None => {
                    // One timer at a time (each draw once added another).
                    let at = now + Duration::from_millis(100);
                    self.exit_poll_at = Some(at);
                    self.timers.at(at);
                }
            }
        }
    }

    /// Debugging aid (`PATTER_SCREENSHOT=file.ppm`): the final screen,
    /// drawn offscreen by the real pipeline, as a binary PPM.
    fn screenshot(&mut self, path: &std::path::Path, platform: &mut dyn Platform) {
        if self.relayout {
            self.relayout(platform);
        }
        self.renderer.set_offscreen(Some(self.viewport));
        {
            // With the popups as they are (they belong to the screen too).
            let ui_active = self.popups.as_ref().is_some_and(Popups::active);
            if ui_active && let Some(p) = &mut self.popups {
                p.paint();
            }
            let g = self.shared.lock_main();
            let mut frame = self.builder.build(&g.term, &mut self.fonts, self.viewport, &Overlays::default());
            frame.ui = self.popups.as_ref().filter(|_| ui_active).map(Popups::frame);
            drop(g);
            render(&frame, &mut *self.renderer);
            if ui_active && let Some(p) = &mut self.popups {
                p.ops_applied();
            }
        }
        let pixels = self.renderer.read_offscreen();
        self.renderer.set_offscreen(None);
        let Some(pixels) = pixels else {
            eprintln!("patter: {}: the renderer could not read the screen back", path.display());
            return;
        };
        let mut out = format!("P6\n{} {}\n255\n", self.viewport.w, self.viewport.h).into_bytes();
        for p in pixels.as_chunks::<4>().0 {
            out.extend_from_slice(&p[..3]);
        }
        if let Err(e) = std::fs::write(path, out) {
            eprintln!("patter: {}: {e}", path.display());
        }
    }

    fn print_stats(&mut self, build: Duration, built: bool, now: Instant) {
        let Some(st) = &mut self.stats else { return };
        let since = *st.since.get_or_insert(now);
        st.frames += 1;
        st.built += built as u32;
        st.worst = st.worst.max(build);
        if build > Duration::from_micros(16_600) {
            st.over_budget += 1;
        }
        let elapsed = now - since;
        if elapsed >= Duration::from_secs(1) {
            let parsed = self.shared.parsed.load(std::sync::atomic::Ordering::Relaxed);
            let mb = (parsed - st.parsed_at_start) as f64 / elapsed.as_secs_f64() / 1e6;
            let b = self.builder.stats();
            eprintln!(
                "patter: {} frames ({} built), worst {:.2} ms, {} over 16.6 ms; parsed {:.1} MB/s; last build: {:?}",
                st.frames,
                st.built,
                st.worst.as_secs_f64() * 1e3,
                st.over_budget,
                mb,
                b
            );
            *st = Stats { since: Some(now), parsed_at_start: parsed, ..Stats::default() };
        }
    }
}

/// The platform's clipboard for the core's.
fn clipboard_kind(k: patter_vt::ClipboardKind) -> ClipboardKind {
    match k {
        patter_vt::ClipboardKind::Clipboard => ClipboardKind::Clipboard,
        patter_vt::ClipboardKind::Primary => ClipboardKind::Primary,
    }
}

/// Synchronized output (mode 2026): each update may hold the screen for
/// `SYNC_TIMEOUT` from when a frame first sees it, and back-to-back updates
/// together for at most `SYNC_LIMIT`.
#[derive(Default)]
struct SyncHold {
    /// When the screen began to be held, continuously.
    began: Option<Instant>,
    since: Option<Instant>,
    /// `Terminal::sync_updates` when `since` was set.
    update: u64,
}

impl SyncHold {
    /// Whether the screen is held now, and a deadline to wake at if a new
    /// hold started.
    fn held(&mut self, now: Instant, synchronized: bool, updates: u64) -> (bool, Option<Instant>) {
        if !synchronized {
            self.since = None;
            self.began = None;
            return (false, None);
        }
        let began = *self.began.get_or_insert(now);
        let mut deadline = None;
        if self.since.is_none() || updates != self.update {
            // A new update (the previous one ended between two frames).
            self.since = Some(now);
            self.update = updates;
            deadline = Some((now + SYNC_TIMEOUT).min(began + SYNC_LIMIT));
        }
        let held = now < self.since.unwrap_or(now) + SYNC_TIMEOUT && now < began + SYNC_LIMIT;
        if !held {
            // Drawn now; the next update gets a fresh allowance.
            self.began = None;
        }
        (held, deadline)
    }
}

/// The window's size in logical pixels for a grid: the content in
/// framebuffer pixels (cells and padding, with `m` the metrics at `scale`)
/// divided by the scale, rounded up so the grid always fits.
pub fn window_size(m: patter_font::CellMetrics, grid: (u16, u16), padding: u32, scale: f32) -> (u32, u32) {
    let pad = (padding as f32 * scale).round() as u32;
    let fb = (grid.0 as u32 * m.width + 2 * pad, grid.1 as u32 * m.height + 2 * pad);
    let s = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    ((fb.0 as f32 / s).ceil() as u32, (fb.1 as f32 / s).ceil() as u32)
}

/// The title once the child has exited (`--hold`); `None` while it runs.
/// Never blocks.
fn exit_title(title: &str, pty: &Pty) -> Option<String> {
    pty.child_exited().map(|status| format!("{title} [exited: {status}]"))
}

/// The font size after a size action: one point steps within the range the
/// configuration and `-s` accept (1 to 500).
/// The font settings that need the fonts loaded again are the same.
fn same_fonts(a: &Config, b: &Config) -> bool {
    (&a.font, &a.bold_font, &a.italic_font, &a.bold_italic_font, &a.fallback_fonts)
        == (&b.font, &b.bold_font, &b.italic_font, &b.bold_italic_font, &b.fallback_fonts)
}

/// Keeps `old`'s font settings in `new` (its fonts could not be loaded).
fn keep_fonts(new: &mut Config, old: &Config) {
    new.font = old.font.clone();
    new.bold_font = old.bold_font.clone();
    new.italic_font = old.italic_font.clone();
    new.bold_italic_font = old.bold_italic_font.clone();
    new.fallback_fonts = old.fallback_fonts.clone();
}

/// The size in points and the one Cmd/Ctrl+0 returns to, after a reload
/// changed `font_size` from `old` to `new`: both move to it (a zoom is
/// dropped) unless `-s` fixed the size.
fn reloaded_size(old: f32, new: f32, cli_size: Option<f32>, points: f32, base: f32) -> (f32, f32) {
    if cli_size.is_none() && new != old { (new, new) } else { (points, base) }
}

/// The status line goes over the top row when the pointer is in the lower
/// half of the grid's `rows`, else over the bottom row.
fn status_on_top(pointer_row: usize, rows: usize) -> bool {
    pointer_row * 2 >= rows
}

/// The command line of a new window: the same configuration file, `-f`,
/// `-s`, `-c` (so the windows group together) and `-g`, starting in `dir`.
fn new_window_args(
    config: Option<&std::path::Path>,
    font: Option<&str>,
    size: Option<f32>,
    class: Option<&str>,
    geometry: Option<(u16, u16)>,
    dir: Option<&std::path::Path>,
) -> Vec<std::ffi::OsString> {
    let mut a: Vec<std::ffi::OsString> = Vec::new();
    if let Some(c) = config {
        a.extend(["--config".into(), c.into()]);
    }
    if let Some(f) = font {
        a.extend(["-f".into(), f.into()]);
    }
    if let Some(s) = size {
        a.extend(["-s".into(), s.to_string().into()]);
    }
    if let Some(c) = class {
        a.extend(["-c".into(), c.into()]);
    }
    if let Some((cols, rows)) = geometry {
        a.extend(["-g".into(), format!("{cols}x{rows}").into()]);
    }
    if let Some(d) = dir {
        a.extend(["-d".into(), d.into()]);
    }
    a
}

/// The command that starts a new window: patter itself (`exe`) with
/// `args`, nothing of this window's input or output, and without the
/// debugging variables, which are this window's (the new one would write
/// the same screenshot file, or open About too).
fn new_window_command(exe: &std::path::Path, args: Vec<std::ffi::OsString>) -> std::process::Command {
    let mut cmd = std::process::Command::new(exe);
    cmd.args(args);
    for name in crate::DEBUG_VARS {
        cmd.env_remove(name);
    }
    cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    cmd
}

/// True if `program` (as given with `-e`) is a shell: by its name, or
/// because it is the user's own (`$SHELL`). A shell at its prompt is
/// closed without asking; any other program is running.
pub fn is_shell(program: &str, user_shell: &str) -> bool {
    const SHELLS: [&str; 14] =
        ["sh", "bash", "zsh", "fish", "dash", "ksh", "mksh", "tcsh", "csh", "nu", "elvish", "xonsh", "pwsh", "ash"];
    let name = |p: &str| p.rsplit('/').next().unwrap_or(p).trim_start_matches('-').to_string();
    let n = name(program);
    !n.is_empty() && (SHELLS.contains(&n.as_str()) || n == name(user_shell))
}

fn next_points(a: Action, current: f32, base: f32) -> f32 {
    match a {
        Action::FontBigger => (current + 1.0).min(500.0).max(current),
        Action::FontSmaller => (current - 1.0).max(1.0).min(current),
        _ => base,
    }
}

fn frame_options(cfg: &Config, scale: f32) -> FrameOptions {
    let pad = (cfg.padding as f32 * scale).round() as u32;
    FrameOptions {
        padding: Insets::all(pad),
        selection_bg: cfg.colors.selection,
        bold_is_bright: cfg.bold_is_bright,
        font_gamma: cfg.font_gamma,
        ligatures: cfg.font_ligatures,
        focused: true,
        cursor_on: true,
        ..FrameOptions::default()
    }
}

/// The directory an OSC 7 URI (`file://host/path`) names, if it is on this
/// machine: over ssh the shell reports a directory of the other one.
fn osc7_dir(uri: &str, local_host: Option<&str>) -> Option<std::path::PathBuf> {
    let (host, path) = crate::links::file_uri(uri)?;
    let path = String::from_utf8(path).ok()?;
    crate::links::is_local(host, local_host).then(|| std::path::PathBuf::from(path))
}

impl App for Term {
    fn event(&mut self, ev: PlatformEvent, platform: &mut dyn Platform) -> bool {
        let mut used = false;
        match ev {
            PlatformEvent::Resize { width, height } => {
                self.viewport = Size::new(width.max(1), height.max(1));
                let scale = platform.dpi_scale();
                if scale != self.scale && scale.is_finite() && scale > 0.0 {
                    self.scale = scale;
                    self.reload_fonts();
                }
                if let Some(p) = &mut self.popups {
                    p.resize((self.viewport.w, self.viewport.h), self.scale);
                }
                self.relayout = true;
                self.request_frame();
            }
            PlatformEvent::Key { key, mods, repeat } => {
                self.mods = mods;
                self.update_icon(platform);
                // An open popup takes keys first (they never reach the
                // child: M6 acceptance).
                if let Some(used) = self.popup_key(key, mods, platform) {
                    return used;
                }
                let modes = *self.shared.lock_main().term.modes();
                let bound = self.cfg.bound(key, mods);
                let passing = crate::config::passthrough_in_force(modes.key_passthrough, self.eof_seen);
                if passing && self.passes(bound, mods) {
                    let out = patter_session::keys::passthrough(key, mods);
                    if !out.is_empty() {
                        self.send_input(out);
                        return true;
                    }
                }
                let out = self.keyboard.key(key, mods, repeat, bound, &modes);
                used = out.used();
                match out {
                    Outcome::Action(a) => self.action(a, platform),
                    Outcome::Send(b) => self.send_input(b),
                    Outcome::Nothing => {}
                }
            }
            PlatformEvent::Text { ch, mods } => {
                if self.popup_text(ch, mods, platform) {
                    return false;
                }
                let modes = *self.shared.lock_main().term.modes();
                let out = self.keyboard.text(ch, mods, &modes);
                self.send_input(out);
            }
            PlatformEvent::Wheel { dy, mods, .. } => {
                if self.popup_modal() {
                    self.popup_wheel(dy);
                } else {
                    self.wheel(dy, mods);
                }
            }
            PlatformEvent::MouseMove { x, y, mods } => {
                if !self.popup_move((x, y), mods) {
                    self.mouse_move(x, y, mods, platform);
                }
            }
            PlatformEvent::MouseDown { button, x, y, mods } => {
                if !self.popup_mouse(button, true, (x, y), mods, platform) {
                    self.mouse_down(button, x, y, mods, platform);
                }
            }
            PlatformEvent::MouseUp { button, x, y, mods } => {
                // Also when a popup takes it: `mouse_up` only ends what a
                // press began before the popup opened (a drag selecting, a
                // button reported to the program), which would stay stuck.
                self.popup_mouse(button, false, (x, y), mods, platform);
                self.mouse_up(button, x, y, mods, platform);
            }
            PlatformEvent::KeyUp { key, mods } => {
                self.mods = mods;
                self.update_icon(platform);
                // Also while a popup is open: only a key whose press the
                // program got has a release to send (`Keyboard::key_up`),
                // and that one must not stay down for the program.
                let modes = *self.shared.lock_main().term.modes();
                let out = self.keyboard.key_up(key, mods, &modes);
                if !out.is_empty() {
                    // Not `send_input`: a release must not move the view.
                    self.writer.send(out);
                }
            }
            PlatformEvent::QuitRequested => self.quit_requested(platform),
            PlatformEvent::Focus(focused) => {
                let mut opts = *self.builder.options();
                if opts.focused != focused {
                    opts.focused = focused;
                    self.builder.set_options(opts);
                    self.dirty = true;
                    let modes = *self.shared.lock_main().term.modes();
                    let mut out = Vec::new();
                    encode_focus(focused, &modes, &mut out);
                    // Not `send_input`: a focus report must not move the
                    // view back to the live screen.
                    self.writer.send(out);
                    // The button's release may go to another window.
                    if !focused && self.gestures.end_drag() {
                        self.finish_selection(platform);
                    }
                    if !focused {
                        // So may the modifiers' (Cmd+Tab away): no link
                        // stays underlined under a pointer that left.
                        self.mods = Mods::default();
                        self.update_icon(platform);
                    }
                    self.request_frame();
                }
            }
            PlatformEvent::Preedit(text) => {
                if text != self.preedit {
                    self.preedit = text;
                    self.dirty = true;
                    self.request_frame();
                }
            }
        }
        used
    }

    fn draw(&mut self, platform: &mut dyn Platform) {
        let start = Instant::now();
        self.waker.frame_started();
        if RELOAD_REQUESTED.swap(false, std::sync::atomic::Ordering::AcqRel) {
            self.reload_config();
        }
        self.host_effects(platform, start);
        if self.bell_until.is_some_and(|t| start >= t) {
            self.bell_until = None;
            self.renderer.set_flash(None);
        }
        if self.relayout {
            self.relayout(platform);
        }
        self.autoscroll(start);
        self.update_icon(platform);

        let mut g = self.shared.lock_main();
        // Synchronized output: hold the screen until the application ends
        // the update, at most SYNC_TIMEOUT per update. A new size is drawn
        // regardless (the last frame would be the wrong size).
        let (held, deadline) = self.sync.held(start, g.term.is_synchronized(), g.term.sync_updates());
        if let Some(d) = deadline {
            self.timers.at(d);
        }
        let resized = self.drawn_viewport != self.viewport;
        let held = held && !resized;

        // Cursor blink (when configured and asked for).
        let c = g.term.cursor();
        // An unfocused (hollow) cursor does not blink: no wakes for it.
        let blinking = self.cfg.cursor_blink && c.blinking && c.visible && self.builder.options().focused;
        let cursor_on = if blinking {
            let n = (start - self.blink_epoch).as_millis() / BLINK.as_millis();
            self.timers.at(self.blink_epoch + BLINK * (n as u32 + 1));
            n.is_multiple_of(2)
        } else {
            true
        };
        let cursor_changed = self.builder.options().cursor_on != cursor_on;

        let damaged = !held && !g.term.take_damage().is_empty();
        // The UI paints every frame while it shows (animations, the caret);
        // the frame is rebuilt then (rows are cached, so this is cheap).
        let ui_active = self.popups.as_ref().is_some_and(Popups::active);
        if ui_active {
            self.dirty = true;
        }
        if damaged && !self.search.text().is_empty() {
            drop(g);
            self.refresh_search();
            g = self.shared.lock_main();
        }
        let rebuild = !held && (damaged || self.dirty || cursor_changed || resized);
        let mut built = false;
        if rebuild {
            if cursor_changed {
                // Only here: a blink change while held is drawn when the hold ends.
                let mut opts = *self.builder.options();
                opts.cursor_on = cursor_on;
                self.builder.set_options(opts);
            }
            self.dirty = false;
            self.drawn_viewport = self.viewport;
            let area = self.cursor_cell(&g.term);
            let spans: Vec<Span> = self
                .gestures
                .spans(&g.term, &self.cfg.word_separators)
                .into_iter()
                .map(|(row, c0, c1)| Span { row: row as u16, col0: c0 as u16, col1: c1 as u16 })
                .collect();
            let (search, search_current) = self.search_spans(&g.term);
            let link = self.hover_spans(&g.term);
            // Where the link under the pointer leads, or the one the open
            // context menu is for.
            let menu = self.popups.as_ref().is_some_and(Popups::menu_open);
            let status = if menu { self.menu_status.as_ref() } else { self.hover_status.as_ref() };
            let overlays = Overlays {
                selection: &spans,
                search: &search,
                search_current,
                preedit: Some(self.preedit.as_str()).filter(|p| !p.is_empty()),
                link: &link,
                status: status.map(|(text, top)| StatusLine { text, top: *top }),
            };
            if ui_active && let Some(p) = &mut self.popups {
                p.paint();
                if let Some(at) = p.next_wake() {
                    self.timers.at(at.max(start + Duration::from_millis(1)));
                }
            }
            let mut frame = self.builder.build(&g.term, &mut self.fonts, self.viewport, &overlays);
            frame.ui = self.popups.as_ref().filter(|_| ui_active).map(Popups::frame);
            drop(g);
            render(&frame, &mut *self.renderer);
            if ui_active && let Some(p) = &mut self.popups {
                p.ops_applied();
            }
            built = true;
            if area != self.ime_area {
                self.ime_area = area;
                if let Some((x, y, w, h)) = area {
                    platform.set_ime_area(x, y, w, h);
                }
            }
        } else {
            drop(g);
            self.renderer.redraw_last();
        }
        self.print_stats(start.elapsed(), built, start);
    }
}

/// What the wheel has turned and not yet given: lines, notches.
#[derive(Clone, Copy, Debug, Default)]
struct WheelAcc {
    lines: f32,
    notches: f32,
}

/// The wheel turned `dy` notches with `per_notch` lines to each (the
/// `wheel_lines` setting): the whole lines to scroll now (positive towards
/// the top), and how many wheel events a program that has the mouse gets
/// now (one a whole notch, whatever `per_notch`, and however the platform
/// cuts a notch: counted from the notches, not the lines of each turn,
/// which made every turn of a trackpad's fractions an event; the review of
/// 2026-12-04). What is not whole yet stays in `acc` for the next turn.
/// `None` if there is neither.
fn wheel_step(acc: &mut WheelAcc, dy: f32, per_notch: f32) -> Option<(i32, u32)> {
    // A turn the other way starts over (what was left of the other way is
    // not taken off this one).
    if acc.notches * dy < 0.0 {
        *acc = WheelAcc::default();
    }
    acc.lines += dy * per_notch;
    acc.notches += dy;
    let (lines, notches) = (acc.lines.trunc(), acc.notches.trunc());
    acc.lines -= lines;
    acc.notches -= notches;
    (lines != 0.0 || notches != 0.0).then_some((lines as i32, notches.abs() as u32))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `wheel_lines`: lines per notch, fractions kept for the next turn; a
    /// program with the mouse gets one event per notch at any setting (the
    /// setting was a constant, 3).
    #[test]
    fn the_wheel_scrolls_as_set() {
        let mut acc = WheelAcc::default();
        assert_eq!(wheel_step(&mut acc, 1.0, 3.0), Some((3, 1)));
        assert_eq!(wheel_step(&mut acc, -2.0, 5.0), Some((-10, 2)));
        assert_eq!(wheel_step(&mut acc, 1.0, 1.0), Some((1, 1)));
        // A trackpad's quarter notches at 1.5 lines a notch: a line every
        // turn or so, nothing lost.
        let mut lines = 0;
        for _ in 0..8 {
            lines += wheel_step(&mut acc, 0.25, 1.5).map_or(0, |(n, _)| n);
        }
        assert_eq!(lines, 3);
        let (c, p) = crate::config::Config::from_text("wheel_lines = 7.5\n");
        assert!(p.is_empty() && c.wheel_lines == 7.5, "{p:?}");
        let (c, p) = crate::config::Config::from_text("wheel_lines = 0\n");
        assert_eq!((p.len(), c.wheel_lines), (1, 3.0));
    }

    /// Review (app, D-146): a program that has the mouse gets one wheel
    /// event per notch "whatever `wheel_lines` is" (the manual and the
    /// default file say so). But the events are counted from the whole
    /// lines of each turn, at least one per turn that yields a line: when
    /// the wheel comes in fractions of a notch (a trackpad, a smooth wheel:
    /// the platforms give fractions), each such turn is an event. Two
    /// notches in quarters at `wheel_lines = 10` send vim eight wheel
    /// events, four times what two clicks of a wheel send; at the default
    /// 3, a notch in small steps is three events (one a line). (Fails on
    /// main: 8, not 2.)
    #[test]
    fn a_program_gets_one_wheel_event_a_notch_from_fractions_too() {
        let mut acc = WheelAcc::default();
        let mut events = 0;
        for _ in 0..8 {
            events += wheel_step(&mut acc, 0.25, 10.0).map_or(0, |(_, e)| e);
        }
        assert_eq!(events, 2, "two notches, in quarters");
    }

    /// `font_ligatures` (D-149): off unless set, read from the file, and
    /// a reload turns it on and off (`reload_fonts` takes the frame options
    /// from the configuration again).
    #[test]
    fn ligatures_follow_the_file_and_its_reload() {
        assert!(!frame_options(&Config::default(), 1.0).ligatures, "off by default");
        let (on, p) = Config::from_text("font_ligatures = true\n");
        assert!(p.is_empty() && frame_options(&on, 1.0).ligatures, "{p:?}");
        let (off, p) = Config::reloaded("font_ligatures = false\n", Some(&on));
        assert!(p.is_empty() && !frame_options(&off, 2.0).ligatures);
        let (again, _) = Config::reloaded("font_ligatures = true\n", Some(&off));
        assert!(frame_options(&again, 2.0).ligatures);
        // A mistake keeps the value in use.
        let (kept, p) = Config::reloaded("font_ligatures = 3\n", Some(&again));
        assert!(!p.is_empty() && kept.font_ligatures);
    }

    /// A reload that changes `font_size` moves Cmd/Ctrl+0's size too, and
    /// `-s` keeps winning (review, after M9).
    #[test]
    fn a_reloaded_font_size_is_the_new_reset_size() {
        // Started at 13, zoomed to 15; the file now says 16.
        assert_eq!(reloaded_size(13.0, 16.0, None, 15.0, 13.0), (16.0, 16.0));
        assert_eq!(next_points(Action::FontReset, 16.0, 16.0), 16.0);
        // Unchanged in the file: the zoom stays.
        assert_eq!(reloaded_size(13.0, 13.0, None, 15.0, 13.0), (15.0, 13.0));
        assert_eq!(reloaded_size(13.0, 16.0, Some(12.0), 12.0, 12.0), (12.0, 12.0));
    }

    /// Fonts that failed to load leave the old font settings in place, so
    /// the next reload tries the file's fonts again (review, after M9).
    #[test]
    fn fonts_that_failed_are_tried_again() {
        let old = Config { font: Some("Menlo".into()), ..Config::default() };
        let mut new = Config { font: Some("Not Installed Yet".into()), ..Config::default() };
        let file = new.clone();
        keep_fonts(&mut new, &old);
        assert!(same_fonts(&new, &old));
        assert!(!same_fonts(&file, &new), "the next reload sees a change");
    }

    /// The status line is over the row farthest from the pointer.
    #[test]
    fn the_status_line_keeps_away_from_the_pointer() {
        assert!(!status_on_top(0, 24) && !status_on_top(11, 24), "upper half: over the bottom row");
        assert!(status_on_top(12, 24) && status_on_top(23, 24), "lower half: over the top row");
        assert!(!status_on_top(0, 1) && !status_on_top(0, 2) && status_on_top(1, 2));
    }

    /// A new window gets the same configuration file, `-f` and `-s`
    /// (review, after M9), and `-c` and `-g` (they were dropped: the new
    /// window did not group with this one and came up 80x24).
    #[test]
    fn a_new_window_keeps_the_command_line() {
        use std::path::Path;
        let a = new_window_args(
            Some(Path::new("/c/p.conf")),
            Some("Menlo"),
            Some(14.5),
            Some("work"),
            Some((120, 40)),
            Some(Path::new("/src")),
        );
        let a: Vec<&str> = a.iter().map(|s| s.to_str().unwrap()).collect();
        let want = ["--config", "/c/p.conf", "-f", "Menlo", "-s", "14.5", "-c", "work", "-g", "120x40", "-d", "/src"];
        assert_eq!(a, want);
        assert!(new_window_args(None, None, None, None, None, None).is_empty());
        // What it writes is what the command line reads.
        let cli = crate::cli::parse(a.iter().map(std::ffi::OsString::from)).unwrap();
        assert_eq!((cli.class.as_deref(), cli.geometry), (Some("work"), Some((120, 40))));
    }

    /// A new window is patter with the arguments, and without this
    /// window's debugging variables: started from a patter run with
    /// `PATTER_SCREENSHOT`, the new window wrote the same file when its
    /// shell ended, and with `PATTER_SHOW=about` it opened About too.
    #[test]
    fn a_new_window_does_not_get_the_debugging_variables() {
        use std::ffi::OsStr;
        let cmd = new_window_command(std::path::Path::new("/opt/patter"), vec!["-d".into(), "/src".into()]);
        assert_eq!(cmd.get_program(), "/opt/patter");
        assert_eq!(cmd.get_args().collect::<Vec<_>>(), ["-d", "/src"]);
        // (A variable with no value is one the command removes.)
        let removed: Vec<&OsStr> = cmd.get_envs().filter(|(_, v)| v.is_none()).map(|(k, _)| k).collect();
        assert_eq!(removed, ["PATTER_SCREENSHOT", "PATTER_SHOW"]);
        assert_eq!(cmd.get_envs().filter(|(_, v)| v.is_some()).count(), 0, "nothing else is changed");
    }

    /// `-e program`: a shell is closed without asking, as the default
    /// shell is; anything else is a running program (`patter -e vim`
    /// closed with unsaved work and no question).
    #[test]
    fn programs_and_shells_given_with_e() {
        for sh in ["zsh", "/bin/bash", "-zsh", "/usr/local/bin/fish", "sh"] {
            assert!(is_shell(sh, "/bin/zsh"), "{sh}");
        }
        assert!(is_shell("/home/s/bin/slosh", "/usr/local/bin/slosh"), "the user's own shell");
        for program in ["vim", "/usr/bin/ssh", "htop", "bashtop", ""] {
            assert!(!is_shell(program, "/bin/zsh"), "{program}");
        }
    }

    /// Steps never jump to a clamp outside the accepted range, and reset
    /// returns to the size patter started with.
    #[test]
    fn font_size_steps() {
        assert_eq!(next_points(Action::FontBigger, 300.0, 300.0), 301.0);
        assert_eq!(next_points(Action::FontBigger, 500.0, 300.0), 500.0);
        assert_eq!(next_points(Action::FontSmaller, 1.5, 12.0), 1.0);
        assert_eq!(next_points(Action::FontSmaller, 0.5, 12.0), 0.5);
        assert_eq!(next_points(Action::FontReset, 20.0, 7.5), 7.5);
    }

    /// The end of output does not mean the child exited (on Linux a child
    /// that closes the terminal and keeps running gives EOF): the window must
    /// not wait for it (`--hold` once called the blocking `wait`).
    #[test]
    fn exit_title_does_not_wait_for_the_child() {
        use std::io::Read;
        let cfg = patter_pty::PtyConfig::command("sh", ["-c", "echo up; sleep 2"], WinSize::new(20, 5));
        let pty = Pty::spawn(&cfg).unwrap();
        let mut r = pty.reader().unwrap();
        let mut buf = [0u8; 256];
        let _ = r.read(&mut buf);
        let reader = std::thread::spawn(move || while matches!(r.read(&mut buf), Ok(n) if n > 0) {});
        let t = Instant::now();
        assert_eq!(exit_title("x", &pty), None);
        assert!(t.elapsed() < Duration::from_millis(500), "blocked {:?}", t.elapsed());
        let deadline = Instant::now() + Duration::from_secs(10);
        let title = loop {
            if let Some(t) = exit_title("x", &pty) {
                break t;
            }
            assert!(Instant::now() < deadline, "child never exited");
            std::thread::sleep(Duration::from_millis(50));
        };
        assert!(title.starts_with("x [exited: "), "{title}");
        reader.join().unwrap();
    }

    /// Every frame of an application that wraps each update in mode 2026
    /// may land inside an update; each update still gets its own timeout
    /// (once the first one's ran for all of them, then torn frames showed).
    #[test]
    fn each_synchronized_update_gets_its_own_timeout() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let mut h = SyncHold::default();
        assert_eq!(h.held(ms(0), true, 1), (true, Some(ms(150))));
        assert_eq!(h.held(ms(140), true, 1), (true, None));
        // Update 1 ended and update 2 began between frames.
        assert_eq!(h.held(ms(160), true, 2), (true, Some(ms(310))));
        // An update that never ends is released after its timeout.
        assert_eq!(h.held(ms(320), true, 2), (false, None));
        assert_eq!(h.held(ms(330), false, 2), (false, None));
        assert_eq!(h.held(ms(340), true, 3), (true, Some(ms(490))));
    }

    /// Updates that follow each other with no frame in between (the program
    /// is always inside one) hold the screen for at most SYNC_LIMIT in all;
    /// then a frame is drawn and the allowance starts again.
    #[test]
    fn back_to_back_updates_are_drawn_eventually() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let mut h = SyncHold::default();
        let mut update = 0;
        let mut last_held = ms(0);
        for step in 0..100u64 {
            update += 1;
            let (held, _) = h.held(ms(step * 100), true, update);
            if !held {
                break;
            }
            last_held = ms(step * 100);
        }
        assert!(last_held < ms(500), "held until {:?}", last_held - t0);
        // After the frame, a new update is held again.
        assert!(h.held(ms(1000), true, update + 1).0);
    }

    /// A window sized for 80x24 at scale 2 holds 80x24 at every font size
    /// (it was sized from scale-1 metrics: 11 pt gave 86x24, 9 pt 72x25).
    #[test]
    fn the_window_holds_the_requested_grid() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fonts");
        let font = patter_font::FontData::load(dir.join("DejaVuSansMono.ttf")).unwrap();
        for scale in [1.0f32, 1.5, 2.0] {
            for tenths in (60..=240).step_by(5) {
                let pt = tenths as f32 / 10.0;
                let m = Fonts::new(patter_font::FontConfig::new(font.clone(), pixel_size(pt, scale))).metrics();
                let (w, h) = window_size(m, (80, 24), 2, scale);
                // The framebuffer: the logical size times the scale, rounded.
                let fb = Size::new((w as f32 * scale).round() as u32, (h as f32 * scale).round() as u32);
                let cfg = Config { padding: 2, ..Config::default() };
                let b = FrameBuilder::new(frame_options(&cfg, scale));
                assert_eq!(b.grid_size(fb, m), (80, 24), "{pt} pt at scale {scale}");
            }
        }
    }

    /// The shell's directory from OSC 7, for a new window: decoded, and
    /// only if the URI names this machine (over ssh it names the other
    /// one, and the same path here is another directory).
    #[test]
    fn the_osc7_directory_must_be_on_this_machine() {
        let dir = |uri: &str| osc7_dir(uri, Some("box")).map(|p| p.display().to_string());
        assert_eq!(dir("file:///home/a%20b/%E4%B8%AD").as_deref(), Some("/home/a b/中"));
        assert_eq!(dir("file://box/src").as_deref(), Some("/src"));
        assert_eq!(dir("file://localhost/src").as_deref(), Some("/src"));
        assert_eq!(dir("file:///x%2").as_deref(), Some("/x%2"));
        assert_eq!(dir("file:///x%zz").as_deref(), Some("/x%zz"));
        assert_eq!(dir("file://remote.example.com/src"), None);
        assert_eq!(dir("file:///a%00b"), None);
        assert_eq!(dir("/src"), None);
    }
}
