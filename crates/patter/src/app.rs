//! The window's application: events in, frames out (`PLAN.md` 5, 11.1).

use std::sync::Arc;
use std::time::{Duration, Instant};

use patter_font::Fonts;
use patter_platform::{App, ClipboardKind, CursorIcon, Gpu, Platform, PlatformEvent};
use patter_pty::{Pty, WinSize};
use patter_render::{FrameBuilder, FrameOptions, Insets, Overlays, Size, render};
use patter_render_miniquad::MiniquadRenderer;
use patter_vt::input::{
    Key, MouseButton as VtButton, MouseEvent, MouseEventKind, encode_key, encode_mouse, encode_paste,
};
use patter_vt::{GridSize, ScrollDelta};

use crate::config::{Action, Bell, Config};
use crate::fonts::{FontSet, pixel_size};
use crate::io::{FrameWaker, SharedLock, Timers, Writer, spawn_reader};
use crate::keys::{Keyboard, Outcome};

/// How long synchronized output (mode 2026) may hold the screen.
const SYNC_TIMEOUT: Duration = Duration::from_millis(150);
/// Visual bell length.
const BELL: Duration = Duration::from_millis(100);
/// Cursor blink half-period.
const BLINK: Duration = Duration::from_millis(500);
/// The shortest time between frames for output (120 Hz; where the swap
/// waits for vsync, that sets the pace instead).
const FRAME_INTERVAL: Duration = Duration::from_micros(8_333);
/// Lines per wheel notch.
const WHEEL_LINES: f32 = 3.0;

/// Everything `main` prepared before the window opened.
pub struct Setup {
    /// The configuration.
    pub cfg: Config,
    /// The font faces.
    pub fontset: FontSet,
    /// The font size in points.
    pub points: f32,
    /// The terminal, shared with the reader thread.
    pub shared: Arc<SharedLock>,
    /// The child.
    pub pty: Pty,
    /// Keep the window after the child exits.
    pub hold: bool,
    /// Print statistics.
    pub stats: bool,
    /// A fixed title from `-t` (the initial one; applications may change it).
    pub title: String,
    /// The grid size the PTY was started with.
    pub grid: (u16, u16),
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
    scale: f32,
    builder: FrameBuilder,
    renderer: MiniquadRenderer,
    viewport: Size,
    grid: (u16, u16),
    keyboard: Keyboard,
    /// Recompute the grid at the next frame (resize, font change).
    relayout: bool,
    /// Rebuild the frame even without terminal damage.
    dirty: bool,
    minimized: bool,
    sync_since: Option<Instant>,
    bell_until: Option<Instant>,
    blink_epoch: Instant,
    eof_seen: bool,
    pointer: (f32, f32),
    wheel: f32,
    title: String,
    stats: Option<Stats>,
}

impl Term {
    /// Opens the terminal in the new window.
    pub fn new(platform: &mut dyn Platform, gpu: Gpu, s: Setup) -> Term {
        let renderer = MiniquadRenderer::new(gpu);
        let scale = platform.dpi_scale();
        let fonts = Fonts::new(s.fontset.config(pixel_size(s.points, scale), &s.cfg));
        let (w, h) = platform.framebuffer_size();
        let builder = FrameBuilder::new(frame_options(&s.cfg, scale));
        let waker = FrameWaker::new(platform.waker(), FRAME_INTERVAL);
        let timers = Timers::spawn(waker.raw());
        waker.set_timers(timers.clone());
        let writer = Writer::spawn(s.pty.writer().expect("PTY writer"));
        spawn_reader(s.pty.reader().expect("PTY reader"), s.shared.clone(), writer.clone(), waker.clone());
        platform.set_title(&s.title);
        platform.set_cursor_icon(CursorIcon::Text);
        if s.stats {
            let m = fonts.metrics();
            eprintln!(
                "patter: {}, scale {scale}, font {} at {} px (cell {}x{}), {} fallback fonts",
                renderer.info(),
                s.fontset.regular_path.display(),
                pixel_size(s.points, scale),
                m.width,
                m.height,
                s.fontset.fallback.len()
            );
        }
        Term {
            keyboard: Keyboard::new(&s.cfg),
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
            scale,
            builder,
            renderer,
            viewport: Size::new(w, h),
            grid: s.grid,
            relayout: true,
            dirty: true,
            minimized: false,
            sync_since: None,
            bell_until: None,
            blink_epoch: Instant::now(),
            eof_seen: false,
            pointer: (0.0, 0.0),
            wheel: 0.0,
            title: s.title,
            stats: s.stats.then(Stats::default),
        }
    }

    fn request_frame(&self) {
        self.waker.wake();
    }

    /// New fonts for the size and scale; the grid follows at the next frame.
    fn reload_fonts(&mut self) {
        self.fonts = Fonts::new(self.fontset.config(pixel_size(self.points, self.scale), &self.cfg));
        self.builder.set_options(frame_options(&self.cfg, self.scale));
        self.relayout = true;
        self.dirty = true;
    }

    fn relayout(&mut self) {
        self.relayout = false;
        self.dirty = true;
        let m = self.fonts.metrics();
        let (cols, rows) = self.builder.grid_size(self.viewport, m);
        let px = (cols as u32 * m.width, rows as u32 * m.height);
        {
            let mut g = self.shared.lock_main();
            g.host.size_px = Some(px);
            if (cols, rows) != self.grid {
                g.term.resize(GridSize::new(cols, rows));
            }
        }
        if (cols, rows) != self.grid {
            self.grid = (cols, rows);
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

    fn scroll(&mut self, delta: ScrollDelta) {
        self.shared.lock_main().term.scroll_display(delta);
        self.request_frame();
    }

    fn action(&mut self, a: Action, platform: &mut dyn Platform) {
        match a {
            Action::Copy | Action::None => {} // selection: M5
            Action::Paste => {
                if let Some(text) = platform.clipboard().get(ClipboardKind::Clipboard) {
                    let mut out = Vec::new();
                    {
                        let g = self.shared.lock_main();
                        encode_paste(&text, g.term.modes(), self.cfg.paste_sanitize, &mut out);
                    }
                    self.send_input(out);
                }
            }
            Action::FontBigger => self.set_points(self.points + 1.0),
            Action::FontSmaller => self.set_points(self.points - 1.0),
            Action::FontReset => self.set_points(self.cfg.font_size),
            Action::ScrollPageUp => self.scroll(ScrollDelta::PageUp),
            Action::ScrollPageDown => self.scroll(ScrollDelta::PageDown),
            Action::ScrollLineUp => self.scroll(ScrollDelta::Lines(1)),
            Action::ScrollLineDown => self.scroll(ScrollDelta::Lines(-1)),
            Action::ScrollTop => self.scroll(ScrollDelta::Top),
            Action::ScrollBottom => self.scroll(ScrollDelta::Bottom),
            Action::NewWindow => self.new_window(),
        }
    }

    fn set_points(&mut self, p: f32) {
        let p = p.clamp(4.0, 200.0);
        if p != self.points {
            self.points = p;
            self.reload_fonts();
            self.request_frame();
        }
    }

    /// Starts another patter in the shell's directory (`PLAN.md` 11.1).
    fn new_window(&mut self) {
        let Ok(exe) = std::env::current_exe() else { return };
        let mut cmd = std::process::Command::new(exe);
        if let Some(dir) = self.pty.foreground_cwd().or_else(|| self.osc7_dir()) {
            cmd.arg("-d").arg(dir);
        }
        let _ = cmd
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }

    fn osc7_dir(&self) -> Option<std::path::PathBuf> {
        let g = self.shared.lock_main();
        let uri = g.host.cwd.as_deref()?;
        let rest = uri.strip_prefix("file://")?;
        let path = &rest[rest.find('/')?..];
        Some(std::path::PathBuf::from(percent_decode(path)))
    }

    fn wheel(&mut self, dy: f32) {
        // Raw units per notch: miniquad scales a macOS notch to 10 (trackpads
        // send points); Wayland sends about 10; X11 sends 1.
        let per_notch =
            if cfg!(target_os = "macos") || self.cfg.backend == crate::config::Backend::Wayland { 10.0 } else { 1.0 };
        self.wheel += dy / per_notch * WHEEL_LINES;
        let lines = self.wheel.trunc();
        if lines == 0.0 {
            return;
        }
        self.wheel -= lines;
        let n = lines as i32;
        let mut g = self.shared.lock_main();
        let modes = *g.term.modes();
        let mut out = Vec::new();
        if modes.mouse != patter_vt::MouseTracking::None {
            // One wheel event per notch, at the pointer.
            let m = self.fonts.metrics();
            let p = self.builder.options().padding;
            let px = (self.pointer.0 - p.left as f32).max(0.0) as u32;
            let py = (self.pointer.1 - p.top as f32).max(0.0) as u32;
            let col = (px / m.width.max(1)).min(self.grid.0.saturating_sub(1) as u32) as u16;
            let row = (py / m.height.max(1)).min(self.grid.1.saturating_sub(1) as u32) as u16;
            let button = if n > 0 { VtButton::WheelUp } else { VtButton::WheelDown };
            let notches = (n.unsigned_abs() as f32 / WHEEL_LINES).ceil() as u32;
            for _ in 0..notches {
                let ev = MouseEvent { kind: MouseEventKind::Press, button, col, row, px, py, mods: Default::default() };
                encode_mouse(ev, &modes, &mut out);
            }
        } else if modes.alt_screen {
            // Alternate scroll: arrows, so less and vim scroll.
            let key = if n > 0 { Key::Up } else { Key::Down };
            for _ in 0..n.unsigned_abs() {
                encode_key(key, Default::default(), &modes, &mut out);
            }
        } else {
            g.term.scroll_display(ScrollDelta::Lines(n as isize));
            drop(g);
            self.request_frame();
            return;
        }
        drop(g);
        self.writer.send(out);
    }

    /// Host side effects collected by the reader thread.
    fn host_effects(&mut self, platform: &mut dyn Platform, now: Instant) {
        let (title, bell, clips, eof) = {
            let mut g = self.shared.lock_main();
            let h = &mut g.host;
            (h.title.take(), std::mem::take(&mut h.bell), std::mem::take(&mut h.clipboard), g.eof)
        };
        if let Some(t) = title {
            let t = if t.is_empty() { String::from("patter") } else { t };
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
        for (kind, data) in clips {
            if let Ok(text) = String::from_utf8(data) {
                let k = match kind {
                    patter_vt::ClipboardKind::Clipboard => ClipboardKind::Clipboard,
                    patter_vt::ClipboardKind::Primary => ClipboardKind::Primary,
                };
                platform.clipboard().set(k, &text);
            }
        }
        if eof && !self.eof_seen {
            self.eof_seen = true;
            if let Some(path) = std::env::var_os("PATTER_SCREENSHOT") {
                self.screenshot(std::path::Path::new(&path));
            }
            if self.hold {
                let status = self.pty.wait().map(|s| format!("{s}")).unwrap_or_default();
                let t = format!("{} [exited{}{}]", self.title, if status.is_empty() { "" } else { ": " }, status);
                platform.set_title(&t);
            } else {
                platform.quit();
            }
        }
    }

    /// Debugging aid (`PATTER_SCREENSHOT=file.ppm`): the final screen,
    /// drawn offscreen by the real pipeline, as a binary PPM.
    fn screenshot(&mut self, path: &std::path::Path) {
        if self.relayout {
            self.relayout();
        }
        self.renderer.set_offscreen(Some(self.viewport));
        {
            let g = self.shared.lock_main();
            let frame = self.builder.build(&g.term, &mut self.fonts, self.viewport, &Overlays::default());
            drop(g);
            render(&frame, &mut self.renderer);
        }
        let pixels = self.renderer.read_offscreen().unwrap_or_default();
        self.renderer.set_offscreen(None);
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

fn frame_options(cfg: &Config, scale: f32) -> FrameOptions {
    let pad = (cfg.padding as f32 * scale).round() as u32;
    FrameOptions {
        padding: Insets::all(pad),
        selection_bg: cfg.colors.selection,
        bold_is_bright: cfg.bold_is_bright,
        font_gamma: cfg.font_gamma,
        focused: true,
        cursor_on: true,
        ..FrameOptions::default()
    }
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && let Some(v) = s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

impl App for Term {
    fn event(&mut self, ev: PlatformEvent, platform: &mut dyn Platform) {
        match ev {
            PlatformEvent::Resize { width, height } => {
                self.viewport = Size::new(width.max(1), height.max(1));
                let scale = platform.dpi_scale();
                if scale != self.scale && scale.is_finite() && scale > 0.0 {
                    self.scale = scale;
                    self.reload_fonts();
                }
                self.relayout = true;
                self.request_frame();
            }
            PlatformEvent::Key { key, mods, .. } => {
                let out = {
                    let g = self.shared.lock_main();
                    let modes = *g.term.modes();
                    drop(g);
                    self.keyboard.key(key, mods, &self.cfg, &modes)
                };
                match out {
                    Outcome::Action(a) => self.action(a, platform),
                    Outcome::Send(b) => self.send_input(b),
                    Outcome::Nothing => {}
                }
            }
            PlatformEvent::Text { ch, mods } => {
                let modes = *self.shared.lock_main().term.modes();
                let out = self.keyboard.text(ch, mods, &modes);
                self.send_input(out);
            }
            PlatformEvent::Wheel { dy, .. } => self.wheel(dy),
            PlatformEvent::MouseMove { x, y } => self.pointer = (x, y),
            PlatformEvent::Minimized(m) => {
                self.minimized = m;
                if !m {
                    self.dirty = true;
                    self.request_frame();
                }
            }
            PlatformEvent::QuitRequested => platform.quit(),
            PlatformEvent::KeyUp { .. } | PlatformEvent::MouseDown { .. } | PlatformEvent::MouseUp { .. } => {}
        }
    }

    fn draw(&mut self, platform: &mut dyn Platform) {
        let start = Instant::now();
        self.waker.frame_started();
        self.host_effects(platform, start);
        if self.bell_until.is_some_and(|t| start >= t) {
            self.bell_until = None;
            self.renderer.set_flash(None);
        }
        if self.minimized {
            self.renderer.redraw_last();
            return;
        }
        if self.relayout {
            self.relayout();
        }

        let g = self.shared.lock_main();
        // Synchronized output: hold the screen until the application ends
        // the update, at most SYNC_TIMEOUT.
        let held = if g.term.is_synchronized() {
            let since = *self.sync_since.get_or_insert_with(|| {
                self.timers.at(start + SYNC_TIMEOUT);
                start
            });
            start < since + SYNC_TIMEOUT
        } else {
            self.sync_since = None;
            false
        };

        // Cursor blink (when configured and asked for).
        let c = g.term.cursor();
        let blinking = self.cfg.cursor_blink && c.blinking && c.visible;
        let cursor_on = if blinking {
            let n = (start - self.blink_epoch).as_millis() / BLINK.as_millis();
            self.timers.at(self.blink_epoch + BLINK * (n as u32 + 1));
            n.is_multiple_of(2)
        } else {
            true
        };
        let mut opts = *self.builder.options();
        let cursor_changed = opts.cursor_on != cursor_on;
        if cursor_changed {
            opts.cursor_on = cursor_on;
            self.builder.set_options(opts);
        }

        let mut g = g;
        let damaged = !held && !g.term.take_damage().is_empty();
        let rebuild = !held && (damaged || self.dirty || cursor_changed);
        let mut built = false;
        if rebuild {
            self.dirty = false;
            let frame = self.builder.build(&g.term, &mut self.fonts, self.viewport, &Overlays::default());
            drop(g);
            render(&frame, &mut self.renderer);
            built = true;
        } else {
            drop(g);
            self.renderer.redraw_last();
        }
        self.print_stats(start.elapsed(), built, start);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_decoding() {
        assert_eq!(percent_decode("/home/a%20b/%E4%B8%AD"), "/home/a b/中");
        assert_eq!(percent_decode("/x%2"), "/x%2");
        assert_eq!(percent_decode("/x%zz"), "/x%zz");
    }
}
