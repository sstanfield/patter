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
use turbo_ferret::layout::size::Gravity;
use turbo_ferret::layout::stack::LayoutDistribution;
use turbo_ferret::render::Renderer as TfRenderer;
use turbo_ferret::services::{Clipboard as TfClipboard, LoadError, MemLoader, ResourceLoader, Services};
use turbo_ferret::ui::Ctx;
use turbo_ferret::widget::Widget;
use turbo_ferret::widgets::select_item::{SelectItemSource, SourceChanges, create_default_item_widget};
use turbo_ferret::widgets::{
    EditField, Layout, MenuWindow, MessageButtons, MessageSettings, PopupAlignment, SelectList, TextAlign, TextField,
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
    /// The keys and the mouse, in a window.
    Help,
    /// What this patter is, in a window.
    About,
    /// A line between groups.
    Separator,
}

impl MenuItem {
    const ALL: [(MenuItem, &'static str); 15] = [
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
        (MenuItem::Help, "Help"),
        (MenuItem::About, "About patter"),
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
            MenuItem::Help => tbid!("m.help"),
            MenuItem::About => tbid!("m.about"),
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

/// A context-menu entry as the menu shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuEntry {
    /// What it does.
    pub item: MenuItem,
    /// The key that does the same (`Ctrl+Shift+C`), shown at the right.
    pub shortcut: Option<String>,
    /// Shown, but it cannot be chosen now (Copy with nothing selected).
    pub disabled: bool,
}

impl From<MenuItem> for MenuEntry {
    fn from(item: MenuItem) -> MenuEntry {
        MenuEntry { item, shortcut: None, disabled: false }
    }
}

/// The context menu's entries for Turbo Ferret's list: a [`MenuRow`] each
/// (the default item widget is one text).
struct MenuSource {
    entries: Vec<MenuEntry>,
    /// The least space between a label and its shortcut, in pixels.
    gap: i32,
    changes: SourceChanges,
}

impl SelectItemSource for MenuSource {
    fn num_items(&self) -> usize {
        self.entries.len()
    }

    fn item_string(&self, index: usize) -> &str {
        self.entries.get(index).map_or("", |e| e.item.label())
    }

    fn item_id(&self, index: usize) -> TbId {
        self.entries.get(index).map_or(TbId::NONE, |e| e.item.id())
    }

    fn create_item_widget(&self, ui: &mut Ui, index: usize, _viewer: WidgetId) -> Option<WidgetId> {
        let e = self.entries.get(index)?;
        if e.item == MenuItem::Separator {
            return Some(create_default_item_widget(ui, "-", TbId::NONE, None));
        }
        let row = MenuRow {
            label: e.item.label().to_string(),
            shortcut: e.shortcut.clone().unwrap_or_default(),
            gap: self.gap,
            layout: None,
        };
        let w = ui.create(row);
        ui.set_id(w, e.item.id());
        // Dimmed, not hovered, skipped by the arrow keys, and a click on
        // it does nothing.
        ui.set_disabled(w, e.disabled);
        Some(w)
    }

    fn changes(&self) -> &SourceChanges {
        &self.changes
    }
}

/// A menu entry: its label at the left, its shortcut (dimmer) at the
/// right. After Turbo Ferret's `SelectItemWidget`: a layout inside that
/// takes no input, so the row itself is hovered and clicked.
struct MenuRow {
    label: String,
    shortcut: String,
    gap: i32,
    layout: Option<WidgetId>,
}

impl MenuRow {
    fn place(&self, cx: &mut Ctx) {
        if let Some(l) = self.layout {
            let inside = cx.padding_rect(cx.this());
            cx.set_rect(l, inside);
        }
    }
}

impl Widget for MenuRow {
    fn type_name(&self) -> &'static str {
        "MenuRow"
    }

    fn on_create(&mut self, cx: &mut Ctx) {
        let me = cx.this();
        cx.set_skin_quiet(me, tbid!("TBSelectItem"));
        let mut layout = Layout::default();
        // Both texts may grow: the label's stays at the left of its part,
        // the shortcut's at the right of its own.
        layout.distribution = LayoutDistribution::Available;
        layout.paint_overflow_fadeout = false;
        layout.spacing = Some(self.gap);
        let layout = cx.add(me, layout);
        cx.set_gravity(layout, Gravity::ALL);
        cx.set_ignore_input(layout, true);
        cx.add(layout, TextField { text: self.label.clone(), align: TextAlign::Left, squeezable: false });
        if !self.shortcut.is_empty() {
            let key =
                cx.add(layout, TextField { text: self.shortcut.clone(), align: TextAlign::Right, squeezable: false });
            cx.set_opacity(key, 0.6);
        }
        self.layout = Some(layout);
    }

    fn arrange(&mut self, cx: &mut Ctx, _old: Size, _new: Size) {
        self.place(cx);
    }

    fn on_skin_changed(&mut self, cx: &mut Ctx) {
        self.place(cx);
    }

    fn text(&self) -> Option<&str> {
        Some(&self.label)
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
    /// What this patter is (information; its second button copies it).
    About,
    /// The keys and the mouse (information only).
    Help,
}

impl Dialog {
    fn id(self) -> TbId {
        match self {
            Dialog::CloseRunning => tbid!("d.close"),
            Dialog::MultilinePaste => tbid!("d.paste"),
            Dialog::ClipboardRead => tbid!("d.clipboard"),
            Dialog::ConfigProblems => tbid!("d.config"),
            Dialog::LinkElsewhere => tbid!("d.link"),
            Dialog::About => tbid!("d.about"),
            Dialog::Help => tbid!("d.help"),
        }
    }

    const ALL: [Dialog; 7] = [
        Dialog::CloseRunning,
        Dialog::MultilinePaste,
        Dialog::ClipboardRead,
        Dialog::ConfigProblems,
        Dialog::LinkElsewhere,
        Dialog::About,
        Dialog::Help,
    ];

    /// A window to read, not a question: the wheel and the arrow keys
    /// scroll its text when the window is too small for all of it.
    fn is_text(self) -> bool {
        matches!(self, Dialog::About | Dialog::Help)
    }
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
    /// The About window's Copy button: its text is wanted on the clipboard.
    CopyAbout,
}

/// Colors for the skin, from the terminal's.
#[derive(Clone, Copy, Debug, PartialEq)]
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
            // About's second button is Copy (Escape still only closes).
            let copy = d == Dialog::About && ev.ref_id == TbId::new("TBMessageWindow.cancel");
            self.0.borrow_mut().push_back(if copy { UiEvent::CopyAbout } else { UiEvent::Answer(d, yes) });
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
    /// Beside the search bar: which match is current, of how many.
    search_count: Option<WidgetId>,
    /// The search bar has the keys; a click on the terminal gives them back
    /// to it (the bar stays, its matches shown), a click on the bar takes
    /// them again.
    search_focus: bool,
    dialog: Option<(WidgetId, Dialog)>,
    /// The open dialog's title and text, to fit it again when the window
    /// is resized.
    shown: (String, String),
    /// Questions waiting for the open one to be answered.
    queued: VecDeque<Question>,
    scale: f32,
    start: Instant,
    /// When the open question was shown (milliseconds since `start`).
    shown_ms: u64,
    /// The main button's press is not the open question's: it began before
    /// the question appeared or too soon after ([`too_soon`]). Its release
    /// is not the question's either.
    press_ignored: bool,
    /// The last paint drew something (one more frame erases it).
    drawn: bool,
    /// Open popups without animation (tests, golden images).
    animate: bool,
    /// The main font and the fallbacks (as the loader has them).
    main: FontData,
    fallback: Rc<Vec<Fallback>>,
    /// Which fallbacks were added to the UI.
    added: Vec<bool>,
    /// The colours the skin was made with.
    theme: Theme,
    /// New fonts and colours from a reload, waiting for the open menu or
    /// message window to close ([`Popups::restyle`]).
    restyled: Option<(FontData, Vec<Fallback>, Theme)>,
}

/// How long after it appears a question that a program caused takes no
/// click (what browsers and macOS do for their permission prompts).
const CLICK_GRACE_MS: u64 = 500;

/// True if a press at `now_ms` comes too soon to answer question `d`, shown
/// at `shown_ms`. Only the question a program causes (reading the clipboard
/// with OSC 52): its window appears in the middle of the terminal whenever
/// the program likes, "Allow" always at the same place, and a click that
/// was on its way to the program (the second of a double click, with mouse
/// reporting telling the program where the pointer is) would allow it
/// before the user has seen a question. The user's own questions (closing,
/// pasting) follow what they just did and are answered at once.
fn too_soon(d: Dialog, shown_ms: u64, now_ms: u64) -> bool {
    d == Dialog::ClipboardRead && now_ms.saturating_sub(shown_ms) < CLICK_GRACE_MS
}

/// The text field of message window `id`.
fn message_text(ui: &Ui, id: WidgetId) -> Option<WidgetId> {
    let node = ui.node(id)?;
    for &c in node.children() {
        if ui.node(c).is_some_and(|n| n.is::<EditField>()) {
            return Some(c);
        }
        if let Some(t) = message_text(ui, c) {
            return Some(t);
        }
    }
    None
}

/// Where a menu of `size` opened at `at` goes in a `window` (all in
/// pixels; the result is its top left corner): below and right of the
/// pointer if it fits there; else above it, ending at the pointer, if it
/// fits there; else moved up just as far as it must (it ends at the
/// window's bottom). Moved left to fit likewise. Only a menu bigger than
/// the window is cut: it starts at the top (and at the left).
fn menu_origin(at: (i32, i32), size: (i32, i32), window: (i32, i32)) -> (i32, i32) {
    let x = at.0.clamp(0, (window.0 - size.0).max(0));
    let y = at.1.clamp(0, window.1.max(0));
    let y = if y + size.1 <= window.1 {
        y
    } else if y - size.1 >= 0 {
        y - size.1
    } else {
        (window.1 - size.1).max(0)
    };
    (x, y)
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
\tPatterCount\n\t\tbackground-color {line}\n\t\tpadding 4 8\n\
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
            search_count: None,
            search_focus: false,
            dialog: None,
            shown: (String::new(), String::new()),
            queued: VecDeque::new(),
            scale: 0.0,
            start: Instant::now(),
            shown_ms: 0,
            press_ignored: false,
            drawn: false,
            animate: true,
            main: font,
            fallback,
            added,
            theme,
            restyled: None,
        };
        p.resize(size, scale);
        p
    }

    /// New fonts or colours (a configuration reload): the UI is made again
    /// with them (they were the ones from the start, D-136). An open menu or
    /// message window is left as it is and the change waits for it to close
    /// (made again, it would vanish under the user); an open search bar is
    /// opened again with its text.
    pub fn restyle(&mut self, font: FontData, fallback: Vec<Fallback>, theme: Theme) {
        self.restyled = Some((font, fallback, theme));
        self.apply_restyle();
    }

    fn apply_restyle(&mut self) {
        if self.menu.is_some() || self.dialog.is_some() {
            return;
        }
        let Some((font, fallback, theme)) = self.restyled.take() else { return };
        let vp = self.ui.viewport();
        let mut new = Popups::new(font, fallback, theme, self.scale, (vp.w.max(0) as u32, vp.h.max(0) as u32));
        new.animate = self.animate;
        if self.search.is_some() {
            let text = std::mem::take(&mut self.search_text);
            new.open_search(&text);
            new.search_focus = self.search_focus;
            if let Some(c) = self.search_count.and_then(|c| self.ui.get::<TextField>(c)) {
                let count = c.text.clone();
                new.set_search_count(&count);
            }
        }
        *self = new;
    }

    /// The colours the popups are drawn in.
    pub fn theme(&self) -> Theme {
        self.theme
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
        // An open dialog fits the new size (About and Help kept their first
        // size and place: cut off by a smaller window, D-137).
        if let Some((w, d)) = self.dialog
            && self.ui.exists(w)
        {
            let (title, message) = std::mem::take(&mut self.shown);
            self.widen_message(w, d, &title, &message);
            self.shown = (title, message);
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

    /// Opens the context menu at `at` (framebuffer pixels) with `entries`.
    pub fn open_menu(&mut self, at: (f32, f32), entries: &[MenuEntry]) {
        self.close_menu();
        // A question is modal: no menu over it (its entries acted with
        // the question still open: Paste under "Paste 3 lines?").
        if self.dialog.is_some() {
            return;
        }
        for e in entries {
            self.cover(e.item.label());
            self.cover(e.shortcut.as_deref().unwrap_or_default());
        }
        let gap = (UI_FONT_PX * 2.0 * self.scale).round() as i32;
        let src =
            Rc::new(RefCell::new(MenuSource { entries: entries.to_vec(), gap, changes: SourceChanges::default() }));
        let root = self.ui.root();
        let p = Point::new(at.0 as i32, at.1 as i32);
        self.menu = self.open(|ui| ui.show_menu(root, tbid!("ctx"), src, &PopupAlignment::at(p, Align::Bottom), -1));
        // Turbo Ferret puts a menu that does not fit below the pointer
        // above it, also where that cuts its top off (tf-updates.md U-9):
        // place it so that all of it shows whenever the window has room.
        if let Some(menu) = self.menu {
            let (r, window) = (self.ui.rect(menu), self.ui.viewport());
            let (x, y) = menu_origin((p.x, p.y), (r.w, r.h), (window.w, window.h));
            self.ui.set_rect(menu, Rect::new(x, y, r.w, r.h));
        }
    }

    fn close_menu(&mut self) {
        if let Some(m) = self.menu.take() {
            self.ui.close_window(m);
        }
    }

    /// Opens (or focuses) the search bar at the bottom, with `text`.
    pub fn open_search(&mut self, text: &str) {
        self.search_focus = true;
        if let Some(f) = self.search {
            self.ui.set_focus(f);
            return;
        }
        let root = self.ui.root();
        let count =
            self.open(|ui| ui.add(root, TextField { text: String::new(), align: TextAlign::Right, squeezable: false }));
        self.ui.set_skin(count, tbid!("PatterCount"));
        self.search_count = Some(count);
        let f = self.open(|ui| ui.add(root, EditField::default()));
        self.ui.with_widget::<EditField, _>(f, |e, cx| e.set_placeholder(cx, "Find in scrollback"));
        self.cover(text);
        // The caret after the text: typing goes on from it (it was before
        // it, and typing went in front).
        self.ui
            .with_widget::<EditField, _>(f, |e, cx| e.set_text_and_caret(cx, text, turbo_ferret::edit::CaretPos::End));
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
        // The count to its left, as wide as its text (nothing without one).
        if let Some(c) = self.search_count {
            let has = self.ui.get::<TextField>(c).is_some_and(|t| !t.text.is_empty());
            let cw = if has { self.ui.preferred_size(c, SizeConstraints::NONE).pref.w.min(w - width) } else { 0 };
            self.ui.set_rect(c, Rect::new(w - width - cw, h - ph, cw, ph));
        }
    }

    /// What the search bar's count says: `3/7`, `no matches`, or nothing.
    pub fn set_search_count(&mut self, text: &str) {
        let Some(c) = self.search_count else { return };
        if self.ui.get::<TextField>(c).is_some_and(|t| t.text == text) {
            return;
        }
        self.ui.set_text(c, text);
        if let Some(f) = self.search {
            self.place_search(f);
        }
    }

    /// Closes the search bar.
    pub fn close_search(&mut self) {
        if let Some(f) = self.search.take() {
            self.ui.remove(f);
        }
        if let Some(c) = self.search_count.take() {
            self.ui.remove(c);
        }
        self.search_focus = false;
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
            self.widen_message(w, d, title, message);
        }
        self.dialog = w.map(|w| (w, d));
        self.shown = (title.to_string(), message.to_string());
        // A press under way now is not an answer to this (see `too_soon`).
        self.shown_ms = self.now_ms();
        self.press_ignored = d == Dialog::ClipboardRead;
    }

    /// Turbo Ferret sizes a message window from its text field's default
    /// width (narrow: every line wrapped). Make the text as wide as its
    /// longest line (up to most of the window), then fit as it does. A
    /// text to read (`d`) that is taller than the window says in its title
    /// that it scrolls.
    fn widen_message(&mut self, win: WidgetId, d: Dialog, title: &str, message: &str) {
        let Some(text) = message_text(&self.ui, win) else { return };
        // Fitted with its own title (a resize may find "scroll for more").
        self.ui.set_text(win, title);
        // The longest line as the UI's font draws it (with its fallbacks:
        // CJK is two cells), and two widths of a character to spare. It was
        // an estimate from the number of characters, too narrow for wide
        // ones and too wide for a narrow font.
        let font = self.ui.default_font();
        let measured = message.lines().chain([title]).map(|l| self.ui.text_width(font, l)).max().unwrap_or(0);
        let spare = 2 * self.ui.text_width(font, "M");
        let vp = self.ui.viewport();
        let width = measured + spare;
        let width = width.min(vp.w * 9 / 10);
        let lp = turbo_ferret::LayoutParams { pref_w: Some(width), min_w: Some(width), ..Default::default() };
        self.ui.set_layout_params(text, Some(lp));
        self.ui.resize_to_fit_content(win, turbo_ferret::widgets::ResizeFit::Preferred);
        let mut r = self.ui.rect(win);
        r.h += self.ui.get::<EditField>(text).map_or(0, |e| e.overflow_y());
        let bounds = Rect::from_size(vp);
        if d.is_text() && r.h > bounds.h {
            self.ui.set_text(win, &format!("{title} (scroll for more)"));
        }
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

    /// Shows `text` to read in a window (About, Help), with a Close button
    /// and, with `second`, another one (About's Copy: [`UiEvent::CopyAbout`]).
    /// Open already, it gets the new text.
    pub fn show_text(&mut self, d: Dialog, title: &str, text: &str, second: Option<&str>) {
        self.ask(d, title, text, "Close", second);
    }

    /// Scrolls the text of an open About or Help window by `lines` (down
    /// if positive), when the window is too small to show all of it. True
    /// if such a window is open.
    pub fn scroll_text(&mut self, lines: f32) -> bool {
        let Some((win, d)) = self.dialog else { return false };
        if !d.is_text() {
            return false;
        }
        if let Some(text) = message_text(&self.ui, win) {
            let line = UI_FONT_PX * self.scale * 1.25;
            self.ui.scroll_by(text, Point::new(0, (lines * line).round() as i32));
        }
        true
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
        // A window to read scrolls by the keys that scroll.
        if self.dialog().is_some_and(Dialog::is_text) {
            let lines = match key {
                KeyCode::Up => Some(-1.0),
                KeyCode::Down => Some(1.0),
                KeyCode::PageUp => Some(-10.0),
                KeyCode::PageDown | KeyCode::Char(' ') => Some(10.0),
                KeyCode::Home => Some(-10_000.0),
                KeyCode::End => Some(10_000.0),
                _ => None,
            };
            if let Some(lines) = lines {
                self.scroll_text(lines);
                return Some(true);
            }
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
        // The search bar without the keys (the terminal was clicked): they
        // are the terminal's.
        if self.dialog.is_none() && self.search.is_some() && !self.search_focus {
            return None;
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
        if self.dialog.is_none() && self.search.is_some() && !self.search_focus {
            return false;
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
        let now = self.now_ms();
        self.pointer_down_at(at, clicks, m, now)
    }

    /// [`pointer_down`](Self::pointer_down) at a given time (milliseconds
    /// since start).
    pub fn pointer_down_at(&mut self, at: (f32, f32), clicks: u8, m: Mods, now_ms: u64) -> bool {
        if !self.is_open() {
            return false;
        }
        if let Some((_, d)) = self.dialog
            && too_soon(d, self.shown_ms, now_ms)
        {
            // The question's all the same (it is modal), not the terminal's.
            self.press_ignored = true;
            return true;
        }
        self.press_ignored = false;
        let was_modal = self.is_modal();
        self.ui.set_time(now_ms);
        let hit = self.ui.pointer_down(Point::new(at.0 as i32, at.1 as i32), u32::from(clicks.max(1)), mods(m));
        self.after_input();
        // A click on the search bar gives it the keys; one on the terminal
        // gives them to the terminal (Turbo Ferret keeps the field focused:
        // which way keys go is decided here, in `key` and `text`).
        if self.search.is_some() && !was_modal {
            self.search_focus = hit;
            if let Some(f) = self.search.filter(|_| hit) {
                self.ui.set_focus(f);
            }
        }
        hit || was_modal
    }

    /// The main button went up; true if the UI had the press.
    pub fn pointer_up(&mut self, at: (f32, f32), m: Mods) -> bool {
        let now = self.now_ms();
        self.pointer_up_at(at, m, now)
    }

    /// [`pointer_up`](Self::pointer_up) at a given time (milliseconds since
    /// start).
    pub fn pointer_up_at(&mut self, at: (f32, f32), m: Mods, now_ms: u64) -> bool {
        if !self.is_open() && self.ui.captured().is_none() {
            return false;
        }
        if self.press_ignored && self.dialog.is_some() {
            return true;
        }
        self.ui.set_time(now_ms);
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
                UiEvent::Answer(..) | UiEvent::CopyAbout => self.dialog = None,
                UiEvent::SearchClosed => self.close_search(),
                _ => {}
            }
        }
        if self.dialog.is_none()
            && let Some(q) = self.queued.pop_front()
        {
            self.show(&q);
        }
        self.apply_restyle();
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

    /// The popups for a window of `grid` cells as [`golden_at`] draws it.
    fn popups_for(grid: (u16, u16)) -> Popups {
        let fonts = patter_font::Fonts::new(patter_font::FontConfig::new(font(), 16.0));
        let m = fonts.metrics();
        let mut p = popups();
        p.resize((grid.0 as u32 * m.width + 8, grid.1 as u32 * m.height + 8), 1.0);
        p
    }

    /// Entries without shortcuts, all enabled.
    fn plain(items: &[MenuItem]) -> Vec<MenuEntry> {
        items.iter().map(|&i| i.into()).collect()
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

    /// D-136: a reload's colours and fonts reach the popups (they kept the
    /// ones from the start). An open menu is left alone until it closes;
    /// an open search bar comes back with its text and keys.
    #[test]
    fn a_reload_restyles_the_popups() {
        let none = Mods::default();
        let other =
            Theme { background: Rgb::new(1, 2, 3), foreground: Rgb::new(200, 200, 200), accent: Rgb::new(9, 9, 99) };
        let mut p = popups();
        assert_eq!(p.theme(), theme());
        p.restyle(font(), Vec::new(), other);
        assert_eq!(p.theme(), other, "nothing open: at once");
        // The search bar, open: again, with its text, and typing goes on.
        p.open_search("ab");
        p.restyle(font(), Vec::new(), theme());
        assert_eq!(p.theme(), theme());
        assert!(p.is_open());
        assert_eq!(p.key(KeyCode::Char('c'), none, None), Some(false));
        assert!(p.text('c', none));
        let ev = p.take_events();
        assert!(ev.contains(&UiEvent::SearchText("abc".into())), "{ev:?}");
        p.close_search();
        // A menu open: the change waits for it to close.
        p.open_menu((20.0, 20.0), &plain(&[MenuItem::Copy, MenuItem::Paste]));
        p.paint_at(0);
        p.restyle(font(), Vec::new(), other);
        assert_eq!(p.theme(), theme(), "the open menu stays as it is");
        p.key(KeyCode::Down, none, None);
        p.key(KeyCode::Enter, none, None);
        assert!(!p.take_events().is_empty());
        assert_eq!(p.theme(), other, "applied once it closed");
    }

    /// D-137: a click on the terminal gives it the keys while the search
    /// bar stays open (with its count); a click on the bar takes them back.
    #[test]
    fn a_click_on_the_terminal_takes_the_keys_from_the_search_bar() {
        let none = Mods::default();
        let mut p = popups();
        p.open_search("");
        p.set_search_count("2/5");
        let count = p.search_count.unwrap();
        let field = p.search.unwrap();
        let (c, f) = (p.ui.rect(count), p.ui.rect(field));
        assert!(c.w > 0 && c.x + c.w == f.x && c.y == f.y, "the count left of the field: {c:?} {f:?}");
        assert_eq!(p.key(KeyCode::Char('a'), none, None), Some(false), "the bar's");
        assert!(p.text('a', none));
        // The terminal, above the bar.
        assert!(!p.pointer_down((50.0, 50.0), 1, none), "the terminal's click");
        p.pointer_up((50.0, 50.0), none);
        assert!(p.is_open(), "the bar stays");
        assert_eq!(p.key(KeyCode::Char('b'), none, None), None, "keys are the terminal's");
        assert!(!p.text('b', none));
        assert_eq!(p.key(KeyCode::Escape, none, None), None, "Escape too");
        // The bar again.
        let at = ((f.x + 10) as f32, (f.y + f.h / 2) as f32);
        assert!(p.pointer_down(at, 1, none));
        p.pointer_up(at, none);
        assert_eq!(p.key(KeyCode::Char('c'), none, None), Some(false));
        assert!(p.text('c', none));
        let ev = p.take_events();
        assert!(ev.contains(&UiEvent::SearchText("ac".into())), "{ev:?}");
        // No count: no room taken.
        p.set_search_count("");
        assert_eq!(p.ui.rect(count).w, 0);
    }

    /// D-137: a message window is as wide as its text drawn, not as an
    /// estimate from its number of characters: wide characters (two cells
    /// each) get a window twice as wide.
    #[test]
    fn a_message_window_is_as_wide_as_its_text() {
        let width = |message: &str| {
            let mut p = Popups::new(font(), vec![test_font("PatterTestCJK.ttf").into()], theme(), 1.0, (1600, 600));
            p.set_animate(false);
            p.ask(Dialog::CloseRunning, "t", message, "OK", None);
            let (w, _) = p.dialog.unwrap();
            let text = message_text(&p.ui, w).unwrap();
            p.ui.rect(text).w
        };
        let narrow = width("abcdefghijklmnop");
        let wide = width("漢字漢字漢字漢字漢字漢字漢字漢字");
        assert!(wide > narrow * 3 / 2, "wide characters take their room: {wide} vs {narrow}");
    }

    /// D-137: About and Help fit the window again when it is resized: in it
    /// when it shrinks (they kept their first size and place), saying they
    /// scroll only while they do.
    #[test]
    fn a_text_window_follows_the_window_size() {
        let mut p = popups();
        p.resize((1200, 900), 1.0);
        let text: String = (0..30).map(|i| format!("line {i} of the help\n")).collect();
        p.show_text(Dialog::Help, "Help", &text, None);
        let (w, _) = p.dialog.unwrap();
        let title = |p: &Popups| p.ui.text(w).map(str::to_string);
        let big = p.ui.rect(w);
        assert_eq!(title(&p).as_deref(), Some("Help"));
        p.resize((400, 300), 1.0);
        let small = p.ui.rect(w);
        assert!(small.x >= 0 && small.y >= 0 && small.x + small.w <= 400 && small.y + small.h <= 300, "{small:?}");
        assert!(small.h < big.h);
        assert_eq!(title(&p).as_deref(), Some("Help (scroll for more)"));
        p.resize((1200, 900), 1.0);
        assert_eq!(p.ui.rect(w), big, "back as it was");
        assert_eq!(title(&p).as_deref(), Some("Help"));
    }

    /// The context menu: arrows and Enter choose; a press outside closes it
    /// and is not passed on.
    #[test]
    fn context_menu_by_keyboard_and_outside_click() {
        let mut p = popups();
        let none = Mods::default();
        p.open_menu((20.0, 20.0), &plain(&[MenuItem::Copy, MenuItem::Separator, MenuItem::Paste]));
        p.paint_at(0);
        assert!(p.is_modal());
        assert!(p.text('a', none), "modal: text does not reach the terminal");
        p.key(KeyCode::Down, none, None);
        p.key(KeyCode::Down, none, None);
        p.key(KeyCode::Enter, none, None);
        let ev = p.take_events();
        assert!(matches!(ev.as_slice(), [UiEvent::Menu(MenuItem::Paste)] | [UiEvent::Menu(MenuItem::Copy)]), "{ev:?}");
        p.open_menu((20.0, 20.0), &plain(&[MenuItem::Copy]));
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
        golden_at(name, p, (40, 15));
    }

    /// [`golden`] in a terminal of `grid` cells.
    fn golden_at(name: &str, p: &mut Popups, grid: (u16, u16)) {
        use patter_render::{FrameBuilder, FrameOptions, Overlays, render};
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests");
        let data = patter_font::FontData::load(dir.join("fonts/DejaVuSansMono.ttf")).unwrap();
        let mut fonts = patter_font::Fonts::new(patter_font::FontConfig::new(data, 16.0));
        let (cols, rows) = grid;
        let mut term =
            patter_vt::Terminal::new(patter_vt::GridSize::new(cols, rows), patter_vt::TermOptions::default());
        term.advance(b"$ ls\r\nCargo.toml  crates  design  docs\r\n$ ", &mut patter_vt::NoHost);
        let m = fonts.metrics();
        let viewport = patter_render::Size::new(cols as u32 * m.width + 8, rows as u32 * m.height + 8);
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
        let key = |item, key: &str| MenuEntry { item, shortcut: Some(key.to_string()), disabled: false };
        p.open_menu(
            (60.0, 40.0),
            &[
                MenuEntry { disabled: true, ..key(MenuItem::Copy, "Ctrl+Shift+C") },
                key(MenuItem::Paste, "Ctrl+Shift+V"),
                key(MenuItem::SelectAll, "Ctrl+Shift+A"),
                MenuItem::Separator.into(),
                key(MenuItem::Find, "Ctrl+Shift+F"),
                MenuItem::ClearScrollback.into(),
                MenuItem::Separator.into(),
                MenuItem::Help.into(),
                MenuItem::About.into(),
            ],
        );
        golden("ui_context_menu", &mut p);
        let mut p = popups();
        p.open_search("crates");
        p.set_search_count("1/1");
        golden("ui_search_bar", &mut p);
        let mut p = popups();
        p.ask(Dialog::CloseRunning, "Close patter?", "A program is still running.", "Close", Some("Cancel"));
        golden("ui_message", &mut p);
    }

    /// Where menu entry `index` is (its rectangle in the window).
    fn menu_row(p: &Popups, index: i32) -> Rect {
        let list = p.ui.get::<MenuWindow>(p.menu.unwrap()).and_then(|w| w.list()).unwrap();
        let row = p.ui.get::<SelectList>(list).and_then(|l| l.item_widget(&p.ui, index)).unwrap();
        let at = p.ui.to_root(row, Point::ZERO);
        let size = p.ui.rect(row).size();
        Rect::new(at.x, at.y, size.w, size.h)
    }

    /// The whole menu as the application builds it, with the default keys
    /// (without macOS's own, so the image is the same everywhere), over a
    /// link, in a window of the default size: all of it fits.
    #[test]
    fn golden_whole_context_menu() {
        use crate::app::ui::{menu_entries, menu_items};
        let mut cfg = crate::config::Config::default();
        cfg.keybindings.retain(|(c, _)| !c.mods.logo);
        let entries = menu_entries(&menu_items(true, false), &cfg, false, false);
        let mut p = popups_for((80, 24));
        p.open_menu((300.0, 30.0), &entries);
        p.paint_at(0);
        let (first, last) = (menu_row(&p, 0), menu_row(&p, entries.len() as i32 - 1));
        let viewport = p.ui.viewport();
        assert!(first.y >= 0 && last.y + last.h <= viewport.h, "{first:?} to {last:?} in {viewport:?}");
        golden_at("ui_context_menu_whole", &mut p, (80, 24));
    }

    /// The menu is whole wherever it is opened, as long as the window is
    /// big enough for it: opened too low to fit below the pointer it goes
    /// above it, and where neither fits (most of an 80×24 window) it moves
    /// up just as far as it must. Its top was cut off (Steve, 2026-12-02).
    /// Only a window smaller than the menu cuts it: then it starts at the
    /// top and its list scrolls.
    #[test]
    fn the_menu_fits_wherever_it_is_opened() {
        use crate::app::ui::{menu_entries, menu_items};
        // (The keys without macOS's own, so the image is the same everywhere.)
        let mut cfg = crate::config::Config::default();
        cfg.keybindings.retain(|(c, _)| !c.mods.logo);
        let entries = menu_entries(&menu_items(true, false), &cfg, false, false);
        let last = entries.len() as i32 - 1;
        let open = |p: &mut Popups, at: (f32, f32)| {
            p.open_menu(at, &entries);
            p.paint_at(0);
            p.ui.rect(p.menu.unwrap())
        };
        let mut p = popups_for((80, 24));
        let vp = p.ui.viewport();
        let size = open(&mut p, (0.0, 0.0)).size();
        assert!(size.h < vp.h && size.h > vp.h / 2, "the menu fits this window, but not twice: {size:?} in {vp:?}");
        // Down the window, and each side of where the rule changes.
        let edges = [vp.h - size.h, vp.h - size.h + 1, size.h - 1, size.h];
        for y in (0..=vp.h).step_by(31).chain(edges) {
            for x in [0, vp.w / 2, vp.w - 1] {
                let r = open(&mut p, (x as f32, y as f32));
                assert_eq!(r.size(), size, "at {x},{y}");
                assert!(r.x >= 0 && r.x + r.w <= vp.w && r.y >= 0 && r.y + r.h <= vp.h, "at {x},{y}: {r:?} in {vp:?}");
                let (top, bottom) = (menu_row(&p, 0), menu_row(&p, last));
                assert!(top.y >= 0 && bottom.y + bottom.h <= vp.h, "at {x},{y}: rows {top:?} to {bottom:?}");
                // At the pointer where it fits below, or above; else as
                // near below it as it can be.
                let want = match y {
                    y if y + size.h <= vp.h => y,
                    y if y - size.h >= 0 => y - size.h,
                    _ => vp.h - size.h,
                };
                assert_eq!(r.y, want, "at {x},{y}");
            }
        }
        // A tall window: too low for below, the menu goes above the pointer.
        let mut p = popups_for((80, 60));
        let vp = p.ui.viewport();
        let r = open(&mut p, (40.0, (vp.h - 20) as f32));
        assert_eq!(r.y + r.h, vp.h - 20, "its bottom at the pointer");
        // A window too small for the menu: from the top, as much as fits.
        let mut p = popups_for((80, 8));
        let vp = p.ui.viewport();
        let r = open(&mut p, (40.0, 100.0));
        assert_eq!((r.y, r.h), (0, vp.h));

        let mut p = popups_for((80, 24));
        let vp = p.ui.viewport();
        open(&mut p, (300.0, (vp.h - 40) as f32));
        golden_at("ui_context_menu_low", &mut p, (80, 24));
    }

    #[test]
    fn where_a_menu_goes() {
        let window = (800, 460);
        assert_eq!(menu_origin((300, 30), (270, 330), window), (300, 30), "below and right of the pointer");
        assert_eq!(menu_origin((300, 130), (270, 330), window), (300, 130), "it just fits");
        assert_eq!(menu_origin((300, 131), (270, 330), window), (300, 130), "one pixel too low: moved up by one");
        assert_eq!(menu_origin((300, 329), (270, 330), window), (300, 130), "no room above either: as low as fits");
        assert_eq!(menu_origin((300, 330), (270, 330), window), (300, 0), "room above: it ends at the pointer");
        assert_eq!(menu_origin((300, 420), (270, 100), window), (300, 320));
        assert_eq!(menu_origin((700, 30), (270, 330), window), (530, 30), "moved left to fit");
        assert_eq!(menu_origin((300, 200), (270, 460), window), (300, 0), "as tall as the window");
        assert_eq!(menu_origin((300, 200), (900, 600), window), (0, 0), "bigger than the window");
        assert_eq!(menu_origin((-5, -5), (270, 330), window), (0, 0));
        assert_eq!(menu_origin((900, 900), (270, 330), window), (530, 130));
    }

    /// An entry that is not available now (Copy with nothing selected) is
    /// in the menu, but the arrow keys pass it and a click on it chooses
    /// nothing. An entry is chosen by a click anywhere in its row: on its
    /// shortcut at the right too.
    #[test]
    fn a_dimmed_menu_entry_cannot_be_chosen() {
        let none = Mods::default();
        let key = |item, key: &str| MenuEntry { item, shortcut: Some(key.to_string()), disabled: false };
        let entries = [
            MenuEntry { disabled: true, ..key(MenuItem::Copy, "Ctrl+Shift+C") },
            key(MenuItem::Paste, "Ctrl+Shift+V"),
            MenuItem::SelectAll.into(),
        ];
        let mut p = popups();
        p.open_menu((20.0, 20.0), &entries);
        p.paint_at(0);
        p.key(KeyCode::Down, none, None);
        p.key(KeyCode::Enter, none, None);
        assert_eq!(p.take_events(), [UiEvent::Menu(MenuItem::Paste)], "Down from nothing passes Copy");

        let click = |p: &mut Popups, at: (f32, f32), t: u64| {
            p.pointer_move(at, none);
            p.pointer_down(at, 1, none);
            p.pointer_up(at, none);
            p.paint_at(t);
            p.take_events()
        };
        let mut p = popups();
        p.open_menu((20.0, 20.0), &entries);
        p.paint_at(0);
        let (copy, paste) = (menu_row(&p, 0), menu_row(&p, 1));
        assert_eq!((copy.w, copy.x), (paste.w, paste.x), "rows are as wide as the menu");
        let middle = |r: Rect| ((r.x + r.w / 2) as f32, (r.y + r.h / 2) as f32);
        assert_eq!(click(&mut p, middle(copy), 10), [], "a click on the dimmed entry");
        // The right end of the row, where the shortcut is.
        let shortcut = ((paste.x + paste.w - 6) as f32, (paste.y + paste.h / 2) as f32);
        if !p.menu_open() {
            p.open_menu((20.0, 20.0), &entries);
            p.paint_at(20);
        }
        assert_eq!(click(&mut p, shortcut, 30), [UiEvent::Menu(MenuItem::Paste)]);
    }

    /// The About window as it looks (sample text: the real one has the
    /// build's time in it), and its buttons: Copy asks for the text,
    /// Close and Escape only close.
    #[test]
    fn the_about_window_and_its_copy_button() {
        let none = Mods::default();
        let text = "patter 0.2.0\nA small, fast GPU terminal emulator.\n\n\
                    Built from     main 6bfc18e\n\
                    Build          release, aarch64-apple-darwin\n\
                    Built          2026-12-01 18:05 UTC\n\
                    Compiler       1.100.0\n\
                    Unicode        17.0.0\n\
                    Turbo Ferret   7c44927\n\n\
                    Renderer       Metal Apple M2\n\
                    Window         AppKit, 1296 x 760 pixels, scale 2\n\
                    Grid           80 x 24 cells of 16 x 31 pixels\n\
                    Font           Menlo 13 pt (26 px), 9 fallback fonts\n\
                    Scrollback     12,345 of 100,000 lines\n\
                    Program        /bin/zsh (pid 4242)\n\
                    TERM           patter\n\
                    Configuration  ~/.config/patter/patter.conf";
        let about = |p: &mut Popups| {
            p.show_text(Dialog::About, "About patter", text, Some("Copy"));
            p.paint_at(0);
        };
        let mut p = popups_for((80, 24));
        about(&mut p);
        golden_at("ui_about", &mut p, (80, 24));
        // Tab goes to the second button.
        p.key(KeyCode::Tab, none, None);
        p.key(KeyCode::Enter, none, None);
        assert_eq!(p.take_events(), [UiEvent::CopyAbout]);
        assert_eq!(p.dialog(), None, "closed");
        let mut p = popups();
        about(&mut p);
        p.key(KeyCode::Enter, none, None);
        assert_eq!(p.take_events(), [UiEvent::Answer(Dialog::About, true)], "Close is the focused button");
        about(&mut p);
        p.key(KeyCode::Escape, none, None);
        assert_eq!(p.take_events(), [UiEvent::Answer(Dialog::About, false)], "Escape does not copy");
    }

    /// The Help window (the default keys, without macOS's own so the image
    /// is the same everywhere): in a window too small for all of it the
    /// arrow keys, Page Up and Down, Home and End and the wheel scroll the
    /// text instead of going to the terminal or pressing the button.
    #[test]
    fn the_help_window_scrolls_in_a_small_window() {
        let none = Mods::default();
        let mut cfg = crate::config::Config::default();
        cfg.keybindings.retain(|(c, _)| !c.mods.logo);
        let text = crate::about::help_text(&cfg, false);
        let mut p = popups_for((80, 40));
        p.show_text(Dialog::Help, "patter: keys and mouse", &text, None);
        golden_at("ui_help", &mut p, (80, 40));
        let title = p.ui.text(p.dialog.unwrap().0).map(|t| t.to_string());
        assert_eq!(title.as_deref(), Some("patter: keys and mouse"), "all of it shows: nothing to scroll");

        let mut p = popups_for((80, 24));
        p.show_text(Dialog::Help, "patter: keys and mouse", &text, None);
        golden_at("ui_help_small", &mut p, (80, 24));
        let (window, _) = p.dialog.unwrap();
        assert_eq!(p.ui.text(window), Some("patter: keys and mouse (scroll for more)"));
        let field = message_text(&p.ui, window).unwrap();
        let pos = |p: &Popups| p.ui.scroll_info(field).unwrap().pos.y;
        assert_eq!(pos(&p), 0);
        assert_eq!(p.key(KeyCode::Down, none, None), Some(true));
        let one = pos(&p);
        assert!(one > 0, "Down scrolls a line");
        assert_eq!(p.key(KeyCode::PageDown, none, None), Some(true));
        assert!(pos(&p) > one * 5, "Page Down more");
        assert_eq!(p.key(KeyCode::Up, none, None), Some(true));
        assert!(p.scroll_text(3.0), "the wheel");
        assert_eq!(p.key(KeyCode::End, none, None), Some(true));
        let end = pos(&p);
        assert_eq!(p.key(KeyCode::Down, none, None), Some(true));
        assert_eq!(pos(&p), end, "the end is the end");
        golden_at("ui_help_small_end", &mut p, (80, 24));
        assert_eq!(p.key(KeyCode::Home, none, None), Some(true));
        assert_eq!(pos(&p), 0);
        assert_eq!(p.take_events(), [], "none of these answered the window");
        assert_eq!(p.dialog(), Some(Dialog::Help));
        p.key(KeyCode::Enter, none, None);
        assert_eq!(p.take_events(), [UiEvent::Answer(Dialog::Help, true)]);
        // A question does not scroll: its keys are its own.
        p.ask(Dialog::CloseRunning, "Close?", "A program is running.", "Close", Some("Cancel"));
        p.paint_at(0);
        assert!(!p.scroll_text(1.0));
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

    /// The question a program causes (OSC 52 reading with `osc52 =
    /// copy-paste`) is not answered by typing (third review), and not by a
    /// click that was already under way either: the window appears in the
    /// middle of the terminal, "Allow" always at the same place, and took
    /// a press the instant it was there. A program with mouse reporting on
    /// sees the pointer rest there and the first click of a double click,
    /// sends the query, and the second click (the user's own, meant for the
    /// program) landed on "Allow": the clipboard was sent. As browsers and
    /// macOS do for their permission prompts, clicks are ignored for half a
    /// second after the question appears; then a click answers.
    #[test]
    fn a_click_under_way_does_not_allow_clipboard_reading() {
        let none = Mods::default();
        let asked = || {
            let mut p = popups();
            p.ask(Dialog::ClipboardRead, "Allow clipboard reading?", "A program asks.", "Allow", Some("Deny"));
            let t0 = p.shown_ms;
            p.paint_at(t0);
            let (win, _) = p.dialog.unwrap();
            let allow = p.ui.find(win, tbid!("TBMessageWindow.ok")).unwrap();
            let (at, size) = (p.ui.to_root(allow, Point::ZERO), p.ui.rect(allow).size());
            (p, t0, ((at.x + size.w / 2) as f32, (at.y + size.h / 2) as f32))
        };
        // The second click of a double click: as the question appears, and
        // just before the half second is over.
        for after in [0, 499] {
            let (mut p, t0, allow) = asked();
            assert!(p.pointer_down_at(allow, 2, none, t0 + after), "modal: the press is not the terminal's");
            assert!(p.pointer_up_at(allow, none, t0 + after + 5));
            p.paint_at(t0 + after + 10);
            assert_eq!(p.take_events(), [], "a click {after} ms after the question appeared");
            assert_eq!(p.dialog(), Some(Dialog::ClipboardRead), "still asking");
        }
        // A press that began too soon and is let go later is no answer, and
        // neither is the release of a button held since before the question.
        let (mut p, t0, allow) = asked();
        p.pointer_down_at(allow, 1, none, t0 + 400);
        assert!(p.pointer_up_at(allow, none, t0 + 900));
        p.paint_at(t0 + 910);
        assert_eq!(p.take_events(), [], "pressed too soon, released late");
        let (mut p, t0, allow) = asked();
        assert!(p.pointer_up_at(allow, none, t0 + 900));
        p.paint_at(t0 + 910);
        assert_eq!(p.take_events(), [], "held since before the question");
        // Half a second on, a click is the user's answer; and after an
        // ignored click the next one counts.
        let (mut p, t0, allow) = asked();
        p.pointer_down_at(allow, 1, none, t0 + 100);
        p.pointer_up_at(allow, none, t0 + 150);
        p.pointer_down_at(allow, 1, none, t0 + 500);
        p.pointer_up_at(allow, none, t0 + 560);
        p.paint_at(t0 + 570);
        assert_eq!(p.take_events(), [UiEvent::Answer(Dialog::ClipboardRead, true)]);
        // The user's own questions are answered at once, as before.
        let mut p = popups();
        p.ask(Dialog::CloseRunning, "Close?", "A program is running.", "Close", Some("Cancel"));
        let t0 = p.shown_ms;
        p.paint_at(t0);
        let (win, _) = p.dialog.unwrap();
        let close = p.ui.find(win, tbid!("TBMessageWindow.ok")).unwrap();
        let (at, size) = (p.ui.to_root(close, Point::ZERO), p.ui.rect(close).size());
        let close = ((at.x + size.w / 2) as f32, (at.y + size.h / 2) as f32);
        p.pointer_down_at(close, 1, none, t0);
        p.pointer_up_at(close, none, t0 + 5);
        p.paint_at(t0 + 10);
        assert_eq!(p.take_events(), [UiEvent::Answer(Dialog::CloseRunning, true)]);
    }

    /// A question is modal: the context menu does not open over it (its
    /// entries acted with the question still open).
    #[test]
    fn no_context_menu_over_a_question() {
        let mut p = popups();
        p.ask(Dialog::CloseRunning, "Close?", "A program is running.", "Close", Some("Cancel"));
        p.paint_at(0);
        p.open_menu((20.0, 20.0), &plain(&[MenuItem::Paste]));
        p.paint_at(10);
        p.key(KeyCode::Down, Mods::default(), None);
        p.key(KeyCode::Enter, Mods::default(), None);
        p.paint_at(20);
        let ev = p.take_events();
        assert!(!ev.contains(&UiEvent::Menu(MenuItem::Paste)), "{ev:?}");
    }
}
