//! Popups with Turbo Ferret (`PLAN.md` 11.3, M6): the context menu, the
//! search bar and message windows. Turbo Ferret is host-driven: this module
//! owns its `Ui`, feeds it input and time, and paints it into a
//! [`UiLayer`], which the frame carries to patter's own renderer.
//!
//! Input goes to the UI first while a popup is open ([`Popups::key`] and
//! friends return true when the UI used the event); the application then
//! keeps it from the terminal. What the user chose comes back as
//! [`UiEvent`]s ([`Popups::take_events`]), handled by the application after
//! the UI call returned (Turbo Ferret must not be re-entered from its own
//! handlers).
//!
//! UI text uses the terminal's font, with the terminal's fallback fonts
//! added to the UI as its text needs them ([`Popups::cover`]): a CJK font is
//! tens of megabytes, copied into the UI only once a search or a message
//! has a character the main font lacks.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::{Duration, Instant};

use patter_font::{Fallback, FontData};
use patter_platform::{KeyCode, Mods};
use patter_render::{UiFrame, UiLayer};
use patter_vt::Rgb;
use turbo_ferret::render::Renderer as TfRenderer;
use turbo_ferret::services::{Clipboard as TfClipboard, LoadError, MemLoader, ResourceLoader, Services};
use turbo_ferret::widgets::{
    EditField, MenuWindow, MessageButtons, MessageSettings, PopupAlignment, SelectList, StringItem, StringItemSource,
};
use turbo_ferret::{
    Align, Config, EventKind, FontDesc, Modifiers, Point, Rect, Size, SizeConstraints, SpecialKey, TbId, Ui,
    UiListener, WidgetId, tbid,
};

/// A context-menu entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MenuItem {
    /// Copy the selection.
    Copy,
    /// Paste the clipboard.
    Paste,
    /// Paste the primary selection.
    PastePrimary,
    /// Select everything.
    SelectAll,
    /// Open the search bar.
    Find,
    /// Forget the scrollback.
    ClearScrollback,
    /// Reset the terminal (RIS).
    Reset,
    /// Bigger font.
    FontBigger,
    /// Smaller font.
    FontSmaller,
    /// The configured size.
    FontReset,
    /// Open the hyperlink under the pointer.
    OpenLink,
    /// Another window.
    NewWindow,
    /// Read the configuration file again.
    ReloadConfig,
    /// A line between groups.
    Separator,
}

impl MenuItem {
    const ALL: [(MenuItem, &'static str); 13] = [
        (MenuItem::Copy, "Copy"),
        (MenuItem::Paste, "Paste"),
        (MenuItem::PastePrimary, "Paste Selection"),
        (MenuItem::SelectAll, "Select All"),
        (MenuItem::Find, "Find…"),
        (MenuItem::ClearScrollback, "Clear Scrollback"),
        (MenuItem::Reset, "Reset Terminal"),
        (MenuItem::FontBigger, "Bigger Font"),
        (MenuItem::FontSmaller, "Smaller Font"),
        (MenuItem::FontReset, "Reset Font Size"),
        (MenuItem::OpenLink, "Open Link"),
        (MenuItem::NewWindow, "New Window"),
        (MenuItem::ReloadConfig, "Reload Configuration"),
    ];

    fn id(self) -> TbId {
        match self {
            MenuItem::Copy => tbid!("m.copy"),
            MenuItem::Paste => tbid!("m.paste"),
            MenuItem::PastePrimary => tbid!("m.paste_primary"),
            MenuItem::SelectAll => tbid!("m.select_all"),
            MenuItem::Find => tbid!("m.find"),
            MenuItem::ClearScrollback => tbid!("m.clear"),
            MenuItem::Reset => tbid!("m.reset"),
            MenuItem::FontBigger => tbid!("m.bigger"),
            MenuItem::FontSmaller => tbid!("m.smaller"),
            MenuItem::FontReset => tbid!("m.font_reset"),
            MenuItem::OpenLink => tbid!("m.open_link"),
            MenuItem::NewWindow => tbid!("m.new_window"),
            MenuItem::ReloadConfig => tbid!("m.reload_config"),
            MenuItem::Separator => TbId::NONE,
        }
    }

    fn label(self) -> &'static str {
        MenuItem::ALL.iter().find(|(m, _)| *m == self).map_or("-", |(_, l)| l)
    }

    fn from_id(id: TbId) -> Option<MenuItem> {
        MenuItem::ALL.iter().map(|(m, _)| *m).find(|m| m.id() == id)
    }
}

/// Questions a message window asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dialog {
    /// Close the window while a program runs?
    CloseRunning,
    /// Paste several lines into a program without bracketed paste?
    MultilinePaste,
    /// Let programs read the clipboard (OSC 52) for this session?
    ClipboardRead,
    /// Problems in the configuration file (information only).
    ConfigProblems,
    /// A clicked link names a file on another machine (information only).
    LinkElsewhere,
}

impl Dialog {
    fn id(self) -> TbId {
        match self {
            Dialog::CloseRunning => tbid!("d.close"),
            Dialog::MultilinePaste => tbid!("d.paste"),
            Dialog::ClipboardRead => tbid!("d.clipboard"),
            Dialog::ConfigProblems => tbid!("d.config"),
            Dialog::LinkElsewhere => tbid!("d.link"),
        }
    }

    const ALL: [Dialog; 5] = [
        Dialog::CloseRunning,
        Dialog::MultilinePaste,
        Dialog::ClipboardRead,
        Dialog::ConfigProblems,
        Dialog::LinkElsewhere,
    ];
}

/// What the user did in a popup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UiEvent {
    /// A context-menu entry was chosen.
    Menu(MenuItem),
    /// The search text changed.
    SearchText(String),
    /// Enter in the search bar (Shift: the other way).
    SearchNext {
        /// Towards newer lines (Shift+Enter).
        newer: bool,
    },
    /// The search bar was closed (Escape).
    SearchClosed,
    /// A message window was answered (`yes`: the first button).
    Answer(Dialog, bool),
}

/// Colors for the skin, from the terminal's.
#[derive(Clone, Copy, Debug)]
pub struct Theme {
    /// The terminal's background.
    pub background: Rgb,
    /// Its foreground (text).
    pub foreground: Rgb,
    /// The selection color (hovered items, selected text).
    pub accent: Rgb,
}

/// The clipboard as Turbo Ferret sees it: the application copies the system
/// clipboard in before input and takes what was set out after (the system
/// clipboard is reached through the platform, which the UI cannot hold).
#[derive(Default)]
struct ClipBridge {
    text: Option<String>,
    set: Option<String>,
}

struct ClipService(Rc<RefCell<ClipBridge>>);

impl TfClipboard for ClipService {
    fn set_text(&mut self, text: &str) {
        let mut b = self.0.borrow_mut();
        b.text = Some(text.to_string());
        b.set = Some(text.to_string());
    }

    fn text(&mut self) -> Option<String> {
        self.0.borrow().text.clone()
    }
}

/// Turns the Click a menu or message window sends into a [`UiEvent`].
struct Answers(Rc<RefCell<VecDeque<UiEvent>>>);

impl UiListener for Answers {
    fn on_event(&mut self, ui: &mut Ui, _target: WidgetId, ev: &turbo_ferret::Event) -> bool {
        if ev.kind != EventKind::Click {
            return false;
        }
        let Some(owner) = ui.node(ev.target).map(|n| n.id()) else { return false };
        if owner == tbid!("ctx") {
            if let Some(item) = MenuItem::from_id(ev.ref_id) {
                self.0.borrow_mut().push_back(UiEvent::Menu(item));
            }
            return false; // the menu closes itself on its Click
        }
        if let Some(d) = Dialog::ALL.into_iter().find(|d| d.id() == owner) {
            let yes = ev.ref_id == TbId::new("TBMessageWindow.ok") || ev.ref_id == TbId::new("TBMessageWindow.yes");
            self.0.borrow_mut().push_back(UiEvent::Answer(d, yes));
        }
        false
    }
}

const SKIN_PATH: &str = "patter-skin.tb.txt";
const FONT_PATH: &str = "patter-ui.ttf";
/// Fallback font `n` is loaded from this path followed by `n`.
const FALLBACK_PATH: &str = "patter-fallback-";

/// The UI's resources: the skin from memory, fonts from the terminal's
/// [`FontData`] (copied when the UI loads them, not kept twice here).
struct Loader {
    mem: MemLoader,
    main: FontData,
    fallback: Rc<Vec<Fallback>>,
}

impl ResourceLoader for Loader {
    fn load(&mut self, path: &str) -> Result<std::borrow::Cow<'static, [u8]>, LoadError> {
        let font = match path.strip_prefix(FALLBACK_PATH) {
            Some(n) => n.parse::<usize>().ok().and_then(|n| self.fallback.get(n)).and_then(Fallback::get),
            None if path == FONT_PATH => Some(self.main.clone()),
            None => return self.mem.load(path),
        };
        font.map(|f| f.file_bytes().to_vec().into()).ok_or_else(|| LoadError::NotFound(path.to_string()))
    }
}
/// UI text size in logical pixels.
const UI_FONT_PX: f32 = 13.0;

/// A question for a message window.
#[derive(Clone, Debug)]
struct Question {
    dialog: Dialog,
    title: String,
    message: String,
    ok: String,
    cancel: Option<String>,
}

/// The popups (see the module docs).
pub struct Popups {
    ui: Ui,
    layer: UiLayer,
    events: Rc<RefCell<VecDeque<UiEvent>>>,
    clip: Rc<RefCell<ClipBridge>>,
    menu: Option<WidgetId>,
    search: Option<WidgetId>,
    search_text: String,
    dialog: Option<(WidgetId, Dialog)>,
    /// Questions waiting for the open one to be answered.
    queued: VecDeque<Question>,
    scale: f32,
    start: Instant,
    /// The last paint drew something (one more frame erases it).
    drawn: bool,
    /// Open popups without animation (tests, golden images).
    animate: bool,
    /// The main font and the fallbacks (as the loader has them).
    main: FontData,
    fallback: Rc<Vec<Fallback>>,
    /// Which fallbacks were added to the UI.
    added: Vec<bool>,
}

fn hex(c: Rgb, a: u8) -> String {
    format!("#{:02x}{:02x}{:02x}{a:02x}", c.r, c.g, c.b)
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Rgb::new(m(a.r, b.r), m(a.g, b.g), m(a.b, b.b))
}

/// A flat dark skin from the terminal's colors (no images: Turbo Ferret is
/// built without its image decoder).
fn skin(t: Theme) -> String {
    let panel = mix(t.background, t.foreground, 0.10);
    let field = mix(t.background, t.foreground, 0.04);
    let button = mix(t.background, t.foreground, 0.20);
    let pressed = mix(t.background, t.foreground, 0.32);
    let line = mix(t.background, t.foreground, 0.25);
    let accent = t.accent;
    format!(
        "description\n\tbase-dpi 96\n\tsupported-dpi 96\n\
defaults\n\ttext-color {fg}\n\tspacing 4\n\
elements\n\
\tTBButton\n\t\tbackground-color {button}\n\t\tpadding 4 12\n\t\toverrides\n\t\t\telement TBButton.pressed\n\t\t\t\tstate pressed\n\t\t\telement TBButton.focused\n\t\t\t\tstate focused\n\
\tTBButton.pressed\n\t\tbackground-color {pressed}\n\t\tpadding 4 12\n\
\tTBButton.focused\n\t\tbackground-color {accent}\n\t\tpadding 4 12\n\
\tTBEditField\n\t\tbackground-color {field}\n\t\tpadding 4 6\n\
\tTBEditField.selection\n\t\tbackground-color {accent}\n\
\tTBWindow\n\t\tbackground-color {panel}\n\t\tpadding 10\n\
\tTBWindow.mover\n\t\tbackground-color {line}\n\t\tpadding 3 8\n\
\tTBPopupWindow\n\t\tbackground-color {panel}\n\t\tpadding 3\n\
\tTBMenuWindow\n\t\tbackground-color {panel}\n\t\tpadding 3\n\
\tTBSelectItem\n\t\tpadding 3 12\n\t\tchildren\n\t\t\telement TBSelectItem.hovered\n\t\t\t\tstate hovered\n\t\t\telement TBSelectItem.selected\n\t\t\t\tstate selected\n\
\tTBSelectItem.hovered\n\t\tbackground-color {accent}\n\
\tTBSelectItem.selected\n\t\tbackground-color {accent}\n\
\tTBSeparator\n\t\tbackground-color {line}\n\t\tmin-height 1\n\t\tmax-height 1\n\
\tTBSelectItem.separator\n\t\tbackground-color {line}\n\t\tmin-height 1\n\t\tmax-height 1\n\
\tTBDimmer\n\t\tbackground-color #00000070\n",
        fg = hex(t.foreground, 0xff),
        button = hex(button, 0xff),
        pressed = hex(pressed, 0xff),
        accent = hex(accent, 0xff),
        field = hex(field, 0xff),
        panel = hex(panel, 0xf4),
        line = hex(line, 0xff),
    )
}

fn mods(m: Mods) -> Modifiers {
    let mut v = Modifiers::NONE;
    if m.shift {
        v |= Modifiers::SHIFT;
    }
    if m.ctrl {
        v |= Modifiers::CTRL;
    }
    if m.alt {
        v |= Modifiers::ALT;
    }
    if m.logo {
        v |= Modifiers::SUPER;
    }
    v
}

fn special(k: KeyCode) -> Option<SpecialKey> {
    Some(match k {
        KeyCode::Up => SpecialKey::Up,
        KeyCode::Down => SpecialKey::Down,
        KeyCode::Left => SpecialKey::Left,
        KeyCode::Right => SpecialKey::Right,
        KeyCode::PageUp => SpecialKey::PageUp,
        KeyCode::PageDown => SpecialKey::PageDown,
        KeyCode::Home => SpecialKey::Home,
        KeyCode::End => SpecialKey::End,
        KeyCode::Tab => SpecialKey::Tab,
        KeyCode::Backspace => SpecialKey::Backspace,
        KeyCode::Insert => SpecialKey::Insert,
        KeyCode::Delete => SpecialKey::Delete,
        KeyCode::Enter | KeyCode::KpEnter => SpecialKey::Enter,
        KeyCode::Escape => SpecialKey::Esc,
        _ => return None,
    })
}

impl Popups {
    /// The UI with `font` (the terminal's own font) and its `fallback`
    /// fonts at `scale`, for a window of `size` framebuffer pixels.
    pub fn new(font: FontData, fallback: Vec<Fallback>, theme: Theme, scale: f32, size: (u32, u32)) -> Popups {
        let added = vec![false; fallback.len()];
        let fallback = Rc::new(fallback);
        let mut mem = MemLoader::new();
        mem.add_owned(SKIN_PATH, skin(theme).into_bytes());
        let loader = Loader { mem, main: font.clone(), fallback: fallback.clone() };
        let clip = Rc::new(RefCell::new(ClipBridge::default()));
        let mut services = Services::with_loader(loader);
        services.clipboard = Box::new(ClipService(clip.clone()));
        let mut ui = Ui::new(Config::for_dpi((96.0 * scale).round() as i32), services);
        ui.fonts_mut().add_backend(Box::new(turbo_ferret_ttf::TtfBackend::new()));
        ui.add_font("UI", FONT_PATH);
        for (k, v) in [
            ("TBMessageWindow.ok", "OK"),
            ("TBMessageWindow.cancel", "Cancel"),
            ("TBMessageWindow.yes", "Yes"),
            ("TBMessageWindow.no", "No"),
            ("cut", "Cut"),
            ("copy", "Copy"),
            ("paste", "Paste"),
            ("delete", "Delete"),
            ("selectall", "Select All"),
        ] {
            ui.lang_mut().set(k, v);
        }
        let events: Rc<RefCell<VecDeque<UiEvent>>> = Rc::default();
        // Menus and message windows answer with a Click from the window,
        // which per-widget listeners on the root would not see (they hear
        // only their own widget's events): a global listener does.
        ui.add_listener(Box::new(Answers(events.clone())));
        let mut p = Popups {
            ui,
            layer: UiLayer::new(),
            events,
            clip,
            menu: None,
            search: None,
            search_text: String::new(),
            dialog: None,
            queued: VecDeque::new(),
            scale: 0.0,
            start: Instant::now(),
            drawn: false,
            animate: true,
            main: font,
            fallback,
            added,
        };
        p.resize(size, scale);
        p
    }

    /// The window's size (framebuffer pixels) or scale changed.
    pub fn resize(&mut self, size: (u32, u32), scale: f32) {
        if scale != self.scale && scale.is_finite() && scale > 0.0 {
            self.scale = scale;
            self.ui.set_config(Config::for_dpi((96.0 * scale).round() as i32));
            let _ = self.ui.load_skin(SKIN_PATH, None);
            let px = (UI_FONT_PX * scale).round().clamp(6.0, 200.0) as u16;
            self.ui.set_default_font(FontDesc::new(tbid!("UI"), px));
        }
        self.ui.set_viewport(Size::new(size.0 as i32, size.1 as i32));
        if let Some(f) = self.search {
            self.place_search(f);
        }
    }

    /// Opens popups without their fade (tests and golden images).
    #[cfg(test)]
    pub fn set_animate(&mut self, on: bool) {
        self.animate = on;
    }

    fn open<R>(&mut self, f: impl FnOnce(&mut Ui) -> R) -> R {
        if self.animate { f(&mut self.ui) } else { self.ui.block_animations(f) }
    }

    /// Something is open: input goes to the UI first.
    pub fn is_open(&self) -> bool {
        self.menu.is_some() || self.search.is_some() || self.dialog.is_some()
    }

    /// The context menu is open.
    pub fn menu_open(&self) -> bool {
        self.menu.is_some()
    }

    /// A modal popup (menu or message window) is open: nothing reaches the
    /// terminal until it closes.
    pub fn is_modal(&self) -> bool {
        self.menu.is_some() || self.dialog.is_some()
    }

    /// Opens the context menu at `at` (framebuffer pixels) with `items`.
    pub fn open_menu(&mut self, at: (f32, f32), items: &[MenuItem]) {
        self.close_menu();
        // A question is modal: no menu over it (its entries acted with
        // the question still open: Paste under "Paste 3 lines?").
        if self.dialog.is_some() {
            return;
        }
        let src = StringItemSource::shared();
        for &item in items {
            let entry = if item == MenuItem::Separator {
                StringItem::new("-")
            } else {
                StringItem::with_id(item.label(), item.id())
            };
            src.borrow_mut().add(entry);
        }
        let root = self.ui.root();
        let p = Point::new(at.0 as i32, at.1 as i32);
        self.menu = self.open(|ui| ui.show_menu(root, tbid!("ctx"), src, &PopupAlignment::at(p, Align::Bottom), -1));
    }

    fn close_menu(&mut self) {
        if let Some(m) = self.menu.take() {
            self.ui.close_window(m);
        }
    }

    /// Opens (or focuses) the search bar at the bottom, with `text`.
    pub fn open_search(&mut self, text: &str) {
        if let Some(f) = self.search {
            self.ui.set_focus(f);
            return;
        }
        let root = self.ui.root();
        let f = self.open(|ui| ui.add(root, EditField::default()));
        self.ui.with_widget::<EditField, _>(f, |e, cx| e.set_placeholder(cx, "Find in scrollback"));
        self.cover(text);
        self.ui.set_text(f, text);
        self.search_text = text.to_string();
        let q = self.events.clone();
        self.ui.on_event(f, move |_, ev| match (ev.kind, ev.special) {
            (EventKind::KeyDown, SpecialKey::Enter) => {
                q.borrow_mut().push_back(UiEvent::SearchNext { newer: ev.mods.contains(Modifiers::SHIFT) });
                true
            }
            (EventKind::KeyDown, SpecialKey::Esc) => {
                q.borrow_mut().push_back(UiEvent::SearchClosed);
                true
            }
            _ => false,
        });
        self.place_search(f);
        self.ui.set_focus(f);
        self.search = Some(f);
    }

    fn place_search(&mut self, f: WidgetId) {
        let (w, h) = {
            let vp = self.ui.viewport();
            (vp.w, vp.h)
        };
        let ph = self.ui.preferred_size(f, SizeConstraints::NONE).pref.h;
        let width = (w / 2).max((320.0 * self.scale) as i32).min(w);
        self.ui.set_rect(f, Rect::new(w - width, h - ph, width, ph));
    }

    /// Closes the search bar.
    pub fn close_search(&mut self) {
        if let Some(f) = self.search.take() {
            self.ui.remove(f);
        }
    }

    /// Asks `d` in a message window: `ok` and `cancel` are the button labels
    /// (`cancel` `None`: one button).
    /// While another question is open, this one waits for its answer (a
    /// replaced question was never answered: a program reading the
    /// clipboard waited for ever); the same question asked again replaces
    /// its earlier text.
    pub fn ask(&mut self, d: Dialog, title: &str, message: &str, ok: &str, cancel: Option<&str>) {
        let q = Question {
            dialog: d,
            title: title.to_string(),
            message: message.to_string(),
            ok: ok.to_string(),
            cancel: cancel.map(str::to_string),
        };
        match self.dialog {
            Some((_, open)) if open != d => match self.queued.iter_mut().find(|w| w.dialog == d) {
                Some(w) => *w = q,
                None => self.queued.push_back(q),
            },
            _ => self.show(&q),
        }
    }

    /// True if question `d` is open or waiting.
    pub fn asks(&self, d: Dialog) -> bool {
        self.dialog() == Some(d) || self.queued.iter().any(|q| q.dialog == d)
    }

    fn show(&mut self, q: &Question) {
        let (d, title, message, ok, cancel) =
            (q.dialog, q.title.as_str(), q.message.as_str(), q.ok.as_str(), q.cancel.as_deref());
        if let Some((w, _)) = self.dialog.take() {
            self.ui.close_window(w);
        }
        self.close_menu();
        self.ui.lang_mut().set("TBMessageWindow.ok", ok);
        self.ui.lang_mut().set("TBMessageWindow.cancel", cancel.unwrap_or("Cancel"));
        let buttons = if cancel.is_some() { MessageButtons::OkCancel } else { MessageButtons::Ok };
        let settings = MessageSettings { dimmer: true, ..MessageSettings::new(buttons, TbId::NONE) };
        self.cover(title);
        self.cover(message);
        let root = self.ui.root();
        let w = self.open(|ui| ui.show_message(root, d.id(), title, message, &settings));
        if let Some(w) = w {
            self.widen_message(w, title, message);
        }
        self.dialog = w.map(|w| (w, d));
    }

    /// Turbo Ferret sizes a message window from its text field's default
    /// width (narrow: every line wrapped). Make the text as wide as its
    /// longest line (up to most of the window), then fit as it does.
    fn widen_message(&mut self, win: WidgetId, title: &str, message: &str) {
        fn find_text(ui: &Ui, id: WidgetId) -> Option<WidgetId> {
            let node = ui.node(id)?;
            for &c in node.children() {
                if ui.node(c).is_some_and(|n| n.is::<EditField>()) {
                    return Some(c);
                }
                if let Some(t) = find_text(ui, c) {
                    return Some(t);
                }
            }
            None
        }
        let Some(text) = find_text(&self.ui, win) else { return };
        let px = UI_FONT_PX * self.scale;
        let chars = message.lines().chain([title]).map(|l| l.chars().count()).max().unwrap_or(0);
        let vp = self.ui.viewport();
        let width = ((chars as f32 + 2.0) * px * 0.62).round() as i32;
        let width = width.min(vp.w * 4 / 5);
        let lp = turbo_ferret::LayoutParams { pref_w: Some(width), min_w: Some(width), ..Default::default() };
        self.ui.set_layout_params(text, Some(lp));
        self.ui.resize_to_fit_content(win, turbo_ferret::widgets::ResizeFit::Preferred);
        let mut r = self.ui.rect(win);
        r.h += self.ui.get::<EditField>(text).map_or(0, |e| e.overflow_y());
        let bounds = Rect::from_size(vp);
        self.ui.set_rect(win, r.center_in(&bounds).move_in(&bounds).clip(&bounds));
    }

    /// Adds to the UI the fallback fonts `text` needs (U-7): for each
    /// character neither the main font nor an added fallback has, the first
    /// fallback that has it. Turbo Ferret then measures every widget again.
    pub fn cover(&mut self, text: &str) {
        let fallback = self.fallback.clone();
        for c in text.chars().filter(|c| !c.is_control() && !c.is_whitespace()) {
            // A lazy fallback is loaded here as the terminal would load it.
            // Color fonts too: Turbo Ferret draws their images (Noto Color
            // Emoji has no outlines at all).
            let has = |i: usize| fallback[i].get().is_some_and(|f| f.can_draw(c));
            if self.main.has_glyph(c) || (0..fallback.len()).any(|i| self.added[i] && has(i)) {
                continue;
            }
            let Some(i) = (0..fallback.len()).find(|&i| has(i)) else { continue };
            self.added[i] = true;
            let name = format!("UI fallback {i}");
            let id = self.ui.add_font(&name, &format!("{FALLBACK_PATH}{i}"));
            self.ui.add_font_fallback(tbid!("UI"), id);
        }
    }

    /// The dialog that is open, if any (see also [`asks`](Self::asks)).
    pub fn dialog(&self) -> Option<Dialog> {
        self.dialog.map(|(_, d)| d)
    }

    fn now_ms(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }

    /// A key while something is open. `None`: not the UI's (it goes to the
    /// terminal). `Some(used)`: the UI's, never the terminal's; `used` false
    /// means the UI wants the key's text too (typing into the search field:
    /// the platform must deliver it as text, so the key must not be reported
    /// used). `clipboard` is the system clipboard's text, for pasting into
    /// the search bar.
    pub fn key(&mut self, key: KeyCode, m: Mods, clipboard: Option<String>) -> Option<bool> {
        if !self.is_open() {
            return None;
        }
        self.ui.set_time(self.now_ms());
        // A program makes this question appear when it likes: while the
        // user types, their next Enter or Space would press "Allow" and
        // hand over the clipboard. Keys do not answer it (Escape denies);
        // the mouse does.
        if self.dialog() == Some(Dialog::ClipboardRead) && key != KeyCode::Escape {
            return Some(true);
        }
        let tm = mods(m);
        // The menu's list never has the focus: the keys that drive it are
        // forwarded (Turbo Ferret's own adapter does the same).
        if let Some(menu) = self.menu {
            let list = self.ui.get::<MenuWindow>(menu).and_then(|w| w.list());
            match (key, list) {
                (KeyCode::Escape, _) => self.close_menu(),
                (KeyCode::Up | KeyCode::Down, Some(list)) => {
                    let k = if key == KeyCode::Up { SpecialKey::Up } else { SpecialKey::Down };
                    self.ui.with_widget::<SelectList, _>(list, |l, cx| l.change_value(cx, k));
                }
                (KeyCode::Enter | KeyCode::KpEnter, Some(list)) => {
                    let item = self.ui.get::<SelectList>(list).and_then(|l| l.item_widget(&self.ui, l.selected()));
                    if let Some(item) = item {
                        self.ui.send(item, EventKind::Click);
                    }
                }
                _ => {}
            }
            self.after_input();
            return Some(true); // modal
        }
        // Shortcuts in the search field: Cmd (macOS) or Ctrl with a letter.
        let chord = if cfg!(target_os = "macos") { m.logo } else { m.ctrl };
        if chord && let KeyCode::Char(c) = key {
            let id = match c {
                'c' => Some(tbid!("copy")),
                'v' => Some(tbid!("paste")),
                'x' => Some(tbid!("cut")),
                'a' => Some(tbid!("selectall")),
                'z' if m.shift => Some(tbid!("redo")),
                'z' => Some(tbid!("undo")),
                _ => None,
            };
            if let Some(id) = id {
                self.clip.borrow_mut().text = clipboard;
                self.ui.shortcut(id, tm);
                self.after_input();
                return Some(true);
            }
        }
        // Whose key it is is decided before the UI handles it (Escape closes
        // the window or field it went to: it was still theirs).
        let takes = self.dialog.is_some() || self.ui.focused().is_some();
        let used = match special(key) {
            Some(sk) => {
                let down = self.ui.key(None, sk, tm, true);
                self.ui.key(None, sk, tm, false);
                down
            }
            None => false,
        };
        self.after_input();
        // Everything goes to a message window or a focused search field;
        // a key the UI did not use there brings its text next.
        takes.then_some(used)
    }

    /// Typed text while something is open; true if the UI took it.
    pub fn text(&mut self, ch: char, m: Mods) -> bool {
        if !self.is_open() {
            return false;
        }
        if self.dialog() == Some(Dialog::ClipboardRead) {
            return true; // see `key`: typing does not answer this one
        }
        if self.ui.focused().is_some() && self.menu.is_none() {
            self.ui.set_time(self.now_ms());
            self.ui.key(Some(ch), SpecialKey::None, mods(m), true);
            self.ui.key(Some(ch), SpecialKey::None, mods(m), false);
            self.after_input();
            return true;
        }
        self.is_modal()
    }

    /// A press of the main button at `at`; true if the UI took it (a press
    /// outside a menu closes it and is taken too).
    pub fn pointer_down(&mut self, at: (f32, f32), clicks: u8, m: Mods) -> bool {
        if !self.is_open() {
            return false;
        }
        let was_modal = self.is_modal();
        self.ui.set_time(self.now_ms());
        let hit = self.ui.pointer_down(Point::new(at.0 as i32, at.1 as i32), u32::from(clicks.max(1)), mods(m));
        self.after_input();
        hit || was_modal
    }

    /// The main button went up; true if the UI had the press.
    pub fn pointer_up(&mut self, at: (f32, f32), m: Mods) -> bool {
        if !self.is_open() && self.ui.captured().is_none() {
            return false;
        }
        self.ui.set_time(self.now_ms());
        let used = self.ui.pointer_up(Point::new(at.0 as i32, at.1 as i32), mods(m));
        self.after_input();
        used || self.is_modal()
    }

    /// The pointer moved (hover in menus).
    pub fn pointer_move(&mut self, at: (f32, f32), m: Mods) {
        if self.is_open() {
            self.ui.pointer_move(Point::new(at.0 as i32, at.1 as i32), mods(m));
        }
    }

    /// Clipboard text the UI set (cut or copy in the search field), for the
    /// system clipboard.
    pub fn take_clipboard(&mut self) -> Option<String> {
        self.clip.borrow_mut().set.take()
    }

    /// After input: popups that closed are forgotten, and a change of the
    /// search text becomes an event.
    fn after_input(&mut self) {
        // A window that is closing (fading out) is not open any more.
        let gone = |ui: &Ui, w: WidgetId| !ui.exists(w) || ui.is_dying(w);
        if let Some(m) = self.menu
            && gone(&self.ui, m)
        {
            self.menu = None;
        }
        if let Some((w, _)) = self.dialog
            && gone(&self.ui, w)
        {
            self.dialog = None;
        }
        if let Some(f) = self.search
            && let Some(t) = self.ui.text(f)
            && t != self.search_text
        {
            let t = t.to_string();
            self.cover(&t);
            self.search_text = t.clone();
            self.events.borrow_mut().push_back(UiEvent::SearchText(t));
        }
    }

    /// What the user did since the last call. Popups that were answered are
    /// closed; the search bar closes on `SearchClosed`.
    pub fn take_events(&mut self) -> Vec<UiEvent> {
        let events: Vec<UiEvent> = self.events.borrow_mut().drain(..).collect();
        for e in &events {
            match e {
                UiEvent::Menu(_) => self.menu = None,
                UiEvent::Answer(..) => self.dialog = None,
                UiEvent::SearchClosed => self.close_search(),
                _ => {}
            }
        }
        if self.dialog.is_none()
            && let Some(q) = self.queued.pop_front()
        {
            self.show(&q);
        }
        events
    }

    /// Something must be painted: a popup is open or was drawn last time.
    pub fn active(&self) -> bool {
        self.is_open() || self.drawn || !self.layer.frame().ops.is_empty()
    }

    /// Updates and paints the UI; the result is [`frame`](Self::frame).
    pub fn paint(&mut self) {
        let now = self.now_ms();
        self.paint_at(now);
    }

    /// [`paint`](Self::paint) at a given time (milliseconds since start).
    pub fn paint_at(&mut self, now_ms: u64) {
        self.ui.set_time(now_ms);
        self.ui.update();
        self.after_input();
        let vp = self.ui.viewport();
        self.layer.begin_frame(vp);
        self.ui.paint(&mut self.layer);
        self.drawn = !self.layer.frame().is_empty();
    }

    /// The UI as painted last.
    pub fn frame(&self) -> &UiFrame {
        self.layer.frame()
    }

    /// The renderer took the bitmap changes.
    pub fn ops_applied(&mut self) {
        self.layer.ops_applied();
    }

    /// When the UI wants to be painted again (animations, the caret), if
    /// it does.
    pub fn next_wake(&self) -> Option<Instant> {
        self.ui.next_wake_time().map(|ms| self.start + Duration::from_millis(ms))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_font(name: &str) -> FontData {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fonts");
        FontData::load(dir.join(name)).unwrap()
    }

    fn font() -> FontData {
        test_font("DejaVuSansMono.ttf")
    }

    fn theme() -> Theme {
        Theme {
            background: Rgb::new(0, 0, 0),
            foreground: Rgb::new(0xe5, 0xe5, 0xe5),
            accent: Rgb::new(0x44, 0x5a, 0x80),
        }
    }

    fn popups() -> Popups {
        let mut p = Popups::new(font(), vec![test_font("PatterTestCJK.ttf").into()], theme(), 1.0, (400, 300));
        p.set_animate(false);
        p
    }

    /// M6 acceptance: keys typed into the search field do not reach the
    /// terminal (the UI reports them used), and land in the field.
    #[test]
    fn search_field_keeps_its_keys() {
        let mut p = popups();
        p.open_search("");
        let none = Mods::default();
        for ch in "ls".chars() {
            // The UI's key, but not used: the platform must still deliver
            // its text (reporting it used once dropped every letter).
            assert_eq!(p.key(KeyCode::Char(ch), none, None), Some(false), "key {ch}");
            assert!(p.text(ch, none), "text {ch}");
        }
        assert_eq!(p.key(KeyCode::Backspace, none, None), Some(true));
        assert!(p.key(KeyCode::Char('x'), Mods { ctrl: true, ..none }, None).is_some());
        let ev = p.take_events();
        assert!(ev.contains(&UiEvent::SearchText("ls".into())), "{ev:?}");
        assert!(ev.contains(&UiEvent::SearchText("l".into())), "{ev:?}");
        assert_eq!(p.key(KeyCode::Enter, Mods { shift: true, ..none }, None), Some(true));
        assert_eq!(p.key(KeyCode::Escape, none, None), Some(true));
        let ev = p.take_events();
        assert_eq!(ev, [UiEvent::SearchNext { newer: true }, UiEvent::SearchClosed]);
        assert!(!p.is_open());
        assert_eq!(p.key(KeyCode::Char('q'), none, None), None, "closed: keys go to the terminal again");
    }

    /// The context menu: arrows and Enter choose; a press outside closes it
    /// and is not passed on.
    #[test]
    fn context_menu_by_keyboard_and_outside_click() {
        let mut p = popups();
        let none = Mods::default();
        p.open_menu((20.0, 20.0), &[MenuItem::Copy, MenuItem::Separator, MenuItem::Paste]);
        p.paint_at(0);
        assert!(p.is_modal());
        assert!(p.text('a', none), "modal: text does not reach the terminal");
        p.key(KeyCode::Down, none, None);
        p.key(KeyCode::Down, none, None);
        p.key(KeyCode::Enter, none, None);
        let ev = p.take_events();
        assert!(matches!(ev.as_slice(), [UiEvent::Menu(MenuItem::Paste)] | [UiEvent::Menu(MenuItem::Copy)]), "{ev:?}");
        p.open_menu((20.0, 20.0), &[MenuItem::Copy]);
        p.paint_at(10);
        assert!(p.pointer_down((390.0, 290.0), 1, none), "the press that closes the menu is taken");
        p.pointer_up((390.0, 290.0), none);
        p.paint_at(20);
        assert!(!p.is_modal());
    }

    /// Terminal text with the UI over it, drawn by the soft renderer and
    /// compared with `tests/golden-ui/<name>.png` (`BLESS=1` rewrites; look at
    /// the result).
    fn golden(name: &str, p: &mut Popups) {
        use patter_render::{FrameBuilder, FrameOptions, Overlays, render};
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests");
        let data = patter_font::FontData::load(dir.join("fonts/DejaVuSansMono.ttf")).unwrap();
        let mut fonts = patter_font::Fonts::new(patter_font::FontConfig::new(data, 16.0));
        let mut term = patter_vt::Terminal::new(patter_vt::GridSize::new(40, 15), patter_vt::TermOptions::default());
        term.advance(b"$ ls\r\nCargo.toml  crates  design  docs\r\n$ ", &mut patter_vt::NoHost);
        let m = fonts.metrics();
        let viewport = patter_render::Size::new(40 * m.width + 8, 15 * m.height + 8);
        p.resize((viewport.w, viewport.h), 1.0);
        p.paint_at(1_000);
        let mut b = FrameBuilder::new(FrameOptions { cursor_on: false, ..FrameOptions::default() });
        let mut frame = b.build(&term, &mut fonts, viewport, &Overlays::default());
        frame.ui = Some(p.frame());
        let mut r = patter_render_soft::SoftRenderer::new();
        render(&frame, &mut r);
        let path = dir.join(format!("golden-ui/{name}.png"));
        let got = r.pixels().to_vec();
        if std::env::var_os("BLESS").is_some() {
            let file = std::fs::File::create(&path).unwrap();
            let mut enc = png::Encoder::new(std::io::BufWriter::new(file), viewport.w, viewport.h);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.write_header().unwrap().write_image_data(&got).unwrap();
            return;
        }
        let dec =
            png::Decoder::new(std::io::BufReader::new(std::fs::File::open(&path).expect("golden image (BLESS=1)")));
        let mut reader = dec.read_info().unwrap();
        let mut want = vec![0; reader.output_buffer_size()];
        reader.next_frame(&mut want).unwrap();
        assert!(got == want, "{name} differs from {} (BLESS=1 to rewrite, then look at it)", path.display());
    }

    /// M6 acceptance: golden images of the context menu and the search bar.
    #[test]
    fn golden_context_menu_and_search_bar() {
        let mut p = popups();
        p.open_menu(
            (60.0, 40.0),
            &[MenuItem::Copy, MenuItem::Paste, MenuItem::SelectAll, MenuItem::Separator, MenuItem::Find],
        );
        golden("ui_context_menu", &mut p);
        let mut p = popups();
        p.open_search("crates");
        golden("ui_search_bar", &mut p);
        let mut p = popups();
        p.ask(Dialog::CloseRunning, "Close patter?", "A program is still running.", "Close", Some("Cancel"));
        golden("ui_message", &mut p);
    }

    /// U-7: UI text the terminal's font lacks is drawn from the terminal's
    /// fallbacks, each added to the UI only once some text needs it (typed,
    /// or in the initial search text or a message). Golden image: CJK in the
    /// search bar (without the fallback it was left out).
    #[test]
    fn ui_text_uses_the_fallback_fonts_when_needed() {
        let mut p = popups();
        p.open_search("crates");
        p.ask(Dialog::CloseRunning, "Close?", "A program is running.", "Close", Some("Cancel"));
        assert_eq!(p.added, [false], "Latin text needs no fallback");
        let mut p = popups();
        p.open_search("ls");
        p.text('中', Mods::default());
        assert_eq!(p.added, [true], "typed CJK");
        let mut p = popups();
        p.ask(Dialog::CloseRunning, "日本語", "A program is running.", "Close", Some("Cancel"));
        assert_eq!(p.added, [true], "a message's title");
        let mut p = popups();
        p.open_search("中文 字符");
        assert_eq!(p.added, [true]);
        golden("ui_search_cjk", &mut p);
    }

    /// U-7 with an emoji font of bitmaps only (Noto Color Emoji on Linux):
    /// it is added to the UI for an emoji (it was passed over: no outlines).
    #[test]
    fn ui_emoji_from_a_bitmap_color_fallback() {
        for name in ["TFTestEmojiCBDT.ttf", "TFTestEmojiSbix.ttf"] {
            let mut p = Popups::new(font(), vec![test_font(name).into()], theme(), 1.0, (400, 300));
            p.set_animate(false);
            p.open_search("\u{1F600}");
            assert_eq!(p.added, [true], "{name}: the emoji's font is added to the UI");
        }
    }

    /// A question asked while another is open waits for it instead of
    /// replacing it unanswered (a program reading the clipboard waited for
    /// ever); asked again, it replaces its own earlier text.
    #[test]
    fn a_question_waits_for_the_open_one() {
        let mut p = popups();
        let none = Mods::default();
        p.ask(Dialog::ClipboardRead, "Allow clipboard reading?", "A program asks.", "Allow", Some("Deny"));
        p.paint_at(0);
        p.ask(Dialog::MultilinePaste, "Paste 2 lines?", "a\nb", "Paste", Some("Cancel"));
        p.ask(Dialog::MultilinePaste, "Paste 3 lines?", "a\nb\nc", "Paste", Some("Cancel"));
        assert_eq!(p.dialog(), Some(Dialog::ClipboardRead));
        assert!(p.asks(Dialog::MultilinePaste));
        p.paint_at(10);
        p.key(KeyCode::Escape, none, None);
        assert_eq!(p.take_events(), [UiEvent::Answer(Dialog::ClipboardRead, false)]);
        // The paste question comes next, once.
        assert_eq!(p.dialog(), Some(Dialog::MultilinePaste));
        p.paint_at(20);
        p.key(KeyCode::Enter, none, None);
        assert_eq!(p.take_events(), [UiEvent::Answer(Dialog::MultilinePaste, true)]);
        assert_eq!(p.dialog(), None);
        assert!(!p.asks(Dialog::MultilinePaste));
    }

    /// A message window answers with the button pressed (Enter: the first,
    /// focused one; Escape: no).
    #[test]
    fn message_window_answers() {
        let mut p = popups();
        let none = Mods::default();
        p.ask(Dialog::CloseRunning, "Close?", "A program is running.", "Close", Some("Cancel"));
        p.paint_at(0);
        assert!(p.is_modal());
        assert_eq!(p.key(KeyCode::Escape, none, None), Some(true));
        let ev = p.take_events();
        assert_eq!(ev, [UiEvent::Answer(Dialog::CloseRunning, false)]);
        p.ask(Dialog::CloseRunning, "Close?", "A program is running.", "Close", Some("Cancel"));
        p.paint_at(10);
        p.key(KeyCode::Enter, none, None);
        assert_eq!(p.take_events(), [UiEvent::Answer(Dialog::CloseRunning, true)]);
    }

    /// The question a program can make appear (OSC 52 clipboard reading)
    /// is not answered by what the user happens to be typing: Enter and
    /// Space pressed "Allow" (the focused button) and the clipboard was
    /// sent at once. Escape still denies.
    #[test]
    fn typing_does_not_allow_clipboard_reading() {
        let none = Mods::default();
        let ask = |p: &mut Popups| {
            p.ask(Dialog::ClipboardRead, "Allow clipboard reading?", "A program asks.", "Allow", Some("Deny"));
            p.paint_at(0);
        };
        for key in [KeyCode::Enter, KeyCode::KpEnter, KeyCode::Char(' '), KeyCode::Char('y'), KeyCode::Tab] {
            let mut p = popups();
            ask(&mut p);
            assert_eq!(p.key(key, none, None), Some(true), "{key:?} is swallowed, not the terminal's");
            if let KeyCode::Char(c) = key {
                assert!(p.text(c, none));
            }
            p.paint_at(5);
            assert_eq!(p.take_events(), [], "{key:?}");
            assert_eq!(p.dialog(), Some(Dialog::ClipboardRead), "still asking after {key:?}");
        }
        let mut p = popups();
        ask(&mut p);
        p.key(KeyCode::Escape, none, None);
        p.paint_at(5);
        assert_eq!(p.take_events(), [UiEvent::Answer(Dialog::ClipboardRead, false)]);
        // Other questions (the user's own doing) keep their keys.
        let mut p = popups();
        p.ask(Dialog::CloseRunning, "Close?", "A program is running.", "Close", Some("Cancel"));
        p.paint_at(0);
        p.key(KeyCode::Enter, none, None);
        p.paint_at(5);
        assert_eq!(p.take_events(), [UiEvent::Answer(Dialog::CloseRunning, true)]);
    }

    /// A question is modal: the context menu does not open over it (its
    /// entries acted with the question still open).
    #[test]
    fn no_context_menu_over_a_question() {
        let mut p = popups();
        p.ask(Dialog::CloseRunning, "Close?", "A program is running.", "Close", Some("Cancel"));
        p.paint_at(0);
        p.open_menu((20.0, 20.0), &[MenuItem::Paste]);
        p.paint_at(10);
        p.key(KeyCode::Down, Mods::default(), None);
        p.key(KeyCode::Enter, Mods::default(), None);
        p.paint_at(20);
        let ev = p.take_events();
        assert!(!ev.contains(&UiEvent::Menu(MenuItem::Paste)), "{ev:?}");
    }
}
