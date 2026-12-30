//! Picking what a screenshot shows, and marking it: the screen stands
//! still and dark, the part under the pointer (a window, or the area
//! dragged) is bright, and once chosen it is edited in place — boxes,
//! arrows, a pen, highlights, mosaic, text — then copied and kept.
//! A long screenshot scrolls the page to its bottom by itself and joins
//! the frames where they overlap (`stitch`).

use std::sync::Once;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::time::{Duration, Instant};

use windows::Foundation::Numerics::Vector2;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::Ime::{
    GCS_COMPSTR, GCS_RESULTSTR, IME_COMPOSITION_STRING, ISC_SHOWUICOMPOSITIONWINDOW, ImmGetCompositionStringW, ImmGetContext,
    ImmReleaseContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_WHEEL, MOUSEINPUT, SendInput, SetFocus, VK_CONTROL, VK_ESCAPE, VK_RETURN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, CreateWindowExW, DefWindowProcW, DestroyWindow, GWL_EXSTYLE, GWLP_USERDATA, GetCursorPos, GetForegroundWindow, GetWindowLongPtrW, HWND_TOPMOST, IDC_CROSS,
    KBDLLHOOKSTRUCT, KillTimer, LoadCursorW, PostMessageW, RegisterClassExW, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, SetForegroundWindow, SetTimer,
    SetCursorPos, SetWindowLongPtrW, SetWindowPos, ShowWindow, WA_INACTIVE, WM_ACTIVATE, WM_CHAR, WM_IME_COMPOSITION, WM_IME_ENDCOMPOSITION, WM_IME_SETCONTEXT,
    WM_IME_STARTCOMPOSITION, WM_KEYDOWN, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCDESTROY, WM_RBUTTONUP, WM_SYSKEYDOWN, WM_TIMER, WNDCLASSEXW,
    WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{PCWSTR, Result, w};

use super::capture::{Shot, windows as open_windows};
use super::shot_editor::{self, Action, Anno, COLORS, Editor, HIGHLIGHT_ALPHA, Shape, TextDraft, Tool};
use super::stitch::{Step, Stitcher, frames_match};
use crate::config::{Backdrop, Rgba, Theme};
use crate::events::WM_APP_PICKER;
use crate::i18n::{tr, trf};
use crate::layout::{RectF, RectI};
use crate::monitors::{self, MonitorInfo};
use crate::render::device::RenderDevice;
use crate::render::image::upload_pbgra;
use crate::render::island::IslandVisual;
use crate::ui::painter::{self, Align, Painter, TextCache, TextStyle, draw_on};
use crate::window::keyhook::KeyHook;

const CLASS: PCWSTR = w!("MoonIslandPicker");
const HINT: &str = k!("Drag over an area, or click a window  ·  Enter takes everything  ·  Esc");

/// Less movement than this (px) is a click, not an area.
const CLICK: i32 = 4;
const SHADE: Rgba = Rgba(0, 0, 0, 0x73);
const PILL: Rgba = Rgba(0x1C, 0x1C, 0x1E, 0xE6);
const WHITE: Rgba = Rgba(0xFF, 0xFF, 0xFF, 0xFF);
/// Sizes in DIP.
const LINE: f32 = 1.5;
const PILL_H: f32 = 32.0;
const LABEL_H: f32 = 24.0;

/// The long screenshot: a look every this many ms after a wheel turn.
const TIMER_LONG: usize = 1;
const LONG_POLL_MS: u32 = 120;
/// Let the overlay leave the screen and the page come back to the front
/// before the first wheel turn and the first capture.
const LONG_WARMUP_MS: u32 = 300;
/// Wheel notches sent each time. The frames must overlap for `stitch` to
/// find the seam, so this starts small and is adapted to what the page
/// actually scrolls.
const LONG_NOTCHES: i32 = 1;
const WHEEL_DELTA: i32 = 120;
/// Polls in a row the picture must stay the same to count as come to rest.
const LONG_CALM: u32 = 2;
/// The longest to wait for a page to come to rest (about 2.4 s): smooth
/// scrolling in some apps keeps moving for a while after the wheel.
const LONG_PATIENCE: u32 = 20;
/// Settled frames in a row that add nothing: the page is at its bottom.
const LONG_STILL: u32 = 2;
/// A guard against a page that never stops (an infinite feed).
const MAX_LONG_FRAMES: u32 = 300;
/// The hook tells the window about Enter and Esc heard anywhere.
const WM_LONG_KEY: u32 = 0x8000 + 33;

/// What the picker tells the island's window: it ended, with `result`.
pub const FINISHED: usize = 1;
/// The finished shot should also be pinned to the desktop.
pub const PINNED: usize = 2;

/// Who the long screenshot's hook tells; one capture at a time.
static LONG_TARGET: AtomicIsize = AtomicIsize::new(0);

/// How picking ended.
pub enum Picked {
    Nothing,
    Part(Shot),
}

/// What the pointer is over, to redraw only when it changes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Hover {
    Nothing,
    Action(Action),
    Handle(shot_editor::Handle),
    Inside,
}

enum Phase {
    Select { from: Option<(i32, i32)>, at: (i32, i32) },
    Edit { ed: Editor, resizing: Option<(shot_editor::Handle, RectI)> },
    Long(Box<Long>),
}

struct Long {
    sel: RectI,
    st: Stitcher,
    still: u32,
    frames: u32,
    /// Wheel notches per step, adapted so consecutive frames overlap.
    notches: i32,
    /// Where the pointer was before we borrowed it, to put it back.
    cursor: POINT,
    /// Where the wheel goes: the middle of the area being captured.
    scroll_at: POINT,
    /// The first wheel turn has gone to the page.
    scrolled: bool,
    /// The last frame seen after the wheel, and how many polls it has
    /// stayed the same.
    last: Vec<u8>,
    calm: u32,
    /// Polls since the last wheel turn: a stop to endless waiting.
    polls: u32,
    /// How many more times a missing seam may be retried with a fresh frame.
    retry: u8,
    /// When the overlay was cleared from the page.
    warmup: Instant,
    _hook: Option<KeyHook>,
}

pub struct Picker {
    hwnd: HWND,
    island: HWND,
    dev: RenderDevice,
    text: TextCache,
    theme: Theme,
    visual: IslandVisual,
    shot: Shot,
    picture: ID2D1Bitmap1,
    windows: Vec<RectI>,
    screens: Vec<MonitorInfo>,
    /// The monitor scale the chosen part is on.
    s: f32,
    phase: Phase,
    /// The window that had the keyboard before.
    prev: HWND,
    /// For the hover redraws.
    hover: Hover,
    /// The frozen picture came out all black: Windows let nothing through
    /// (a locked desktop, or a session that is elsewhere).
    blank: bool,
    /// The shot is to be pinned to the desktop once saved.
    pin_after: bool,
    /// The long screenshot starts when the button comes up, so the click
    /// does not land on the page under the overlay.
    long_pending: bool,
    /// Set once it ended: what to hand over.
    pub result: Option<Picked>,
}

impl Picker {
    pub fn open(shot: Shot, island: HWND, dev: &RenderDevice, theme: &Theme) -> Result<Picker> {
        register_class();
        let all = shot.at;
        let windows = open_windows();
        let picture = upload_pbgra(dev, all.width() as u32, all.height() as u32, &shot.px)?;
        let (w, h) = (all.width(), all.height());
        unsafe {
            let mut pt = POINT::default();
            GetCursorPos(&mut pt)?;
            let ex = WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP;
            let instance = GetModuleHandleW(None)?.into();
            let hwnd = CreateWindowExW(ex, CLASS, w!("MoonIsland screenshot"), WS_POPUP, all.left, all.top, w, h, None, None, Some(instance), None)?;
            let visual = IslandVisual::new(dev, hwnd).inspect_err(|_| {
                let _ = DestroyWindow(hwnd);
            })?;
            let prev = GetForegroundWindow();
            let blank = shot_blank(&shot.px);
            // From here on dropping it destroys the window.
            let mut p = Picker {
                hwnd,
                island,
                dev: dev.clone(),
                text: TextCache::default(),
                theme: theme.clone(),
                visual,
                shot,
                picture,
                windows,
                screens: monitors::enumerate(),
                s: 1.0,
                phase: Phase::Select { from: None, at: (pt.x, pt.y) },
                prev,
                hover: Hover::Nothing,
                blank,
                pin_after: false,
                long_pending: false,
                result: None,
            };
            let size = Vector2 { x: w as f32, y: h as f32 };
            dbg(&format!("open shot_at={:?} {}x{} blank={}", p.shot.at, w, h, p.blank));
            p.visual.set_theme(&Theme { backdrop: Backdrop::Solid, tint: Rgba(0, 0, 0, 0xFF), ..theme.clone() })?;
            p.visual.resize_content(dev, size.x, size.y)?;
            p.visual.set_shape(size, Vector2 { x: 0.0, y: 0.0 }, 0.0, None, 0.0, false)?;
            p.redraw();
            SetWindowPos(hwnd, Some(HWND_TOPMOST), all.left, all.top, w, h, SWP_SHOWWINDOW)?;
            let _ = SetForegroundWindow(hwnd);
            let _ = SetFocus(Some(hwnd));
            Ok(p)
        }
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    /// Lets the window's procedure reach this state.
    pub fn attach(&mut self) {
        unsafe {
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, self as *mut Picker as isize);
        }
    }

    /// The monitor scale where the point is.
    fn scale_at(&self, (x, y): (i32, i32)) -> f32 {
        self.screens.iter().find(|m| m.rect.contains(x, y)).map_or(1.0, |m| m.scale)
    }

    /// The mouse position in pixels.
    fn dip(&self, lp: LPARAM) -> (i32, i32) {
        let x = (lp.0 & 0xFFFF) as i16 as i32;
        let y = ((lp.0 >> 16) & 0xFFFF) as i16 as i32;
        (x, y)
    }

    /// The chosen part in window pixels.
    fn sel(&self) -> RectI {
        match &self.phase {
            Phase::Edit { ed, .. } => ed.sel,
            Phase::Long(l) => l.sel,
            Phase::Select { .. } => self.shot.at,
        }
    }

fn handle(&mut self, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        let mut again = false;
        match msg {
            WM_MOUSEMOVE => {
                let at = self.dip(lp);
                let (screen, s) = (self.screen_f(), self.s);
                enum Say {
                    Redraw,
                    Hover(Hover),
                }
                let mut say = None;
                match &mut self.phase {
                    Phase::Select { at: cur, .. } => {
                        *cur = at;
                        say = Some(Say::Redraw);
                    }
                    Phase::Edit { ed, resizing } => {
                        if let Some((h, orig)) = *resizing {
                            ed.sel = h.resize(orig, at);
                            say = Some(Say::Redraw);
                        } else if ed.drag.is_some() {
                            ed.drag_to(at);
                            say = Some(Say::Redraw);
                        } else {
                            say = Some(Say::Hover(hover_at(ed, screen, s, at)));
                        }
                    }
                    Phase::Long(_) => {}
                }
                match say {
                    Some(Say::Redraw) => again = true,
                    Some(Say::Hover(h)) if h != self.hover => {
                        self.hover = h;
                        again = true;
                    }
                    _ => {}
                }
            }
            WM_LBUTTONDOWN => {
                let at = self.dip(lp);
                dbg(&format!("down at {at:?} phase={}", phase_name(&self.phase)));
                let (screen, s) = (self.screen_f(), self.s);
                enum Then {
                    Nothing,
                    Action(Action),
                    Resize(shot_editor::Handle, RectI),
                    Draw,
                    Text,
                }
                let mut then = Then::Nothing;
                match &mut self.phase {
                    Phase::Select { from, at: cur } => {
                        *from = Some(at);
                        *cur = at;
                        again = true;
                    }
                    Phase::Edit { ed, resizing } => {
                        if ed.text.is_some() {
                            ed.finish_text();
                            again = true;
                        }
                        let sel = ed.sel;
                        let tb = shot_editor::toolbar(rect_f(sel), screen, s);
                        if let Some(a) = tb.hit((at.0 as f32, at.1 as f32)) {
                            then = Then::Action(a);
                        } else if let Some(h) = shot_editor::handle_at(sel, at, (12.0 * s) as i32) {
                            then = Then::Resize(h, sel);
                        } else if sel.contains(at.0, at.1) {
                            then = if ed.tool == Tool::Text { Then::Text } else { Then::Draw };
                        }
                        let _ = resizing;
                    }
                    Phase::Long(_) => {}
                }
                match then {
                    Then::Action(a) => self.do_action(a),
                    Then::Resize(h, sel) => {
                        if let Phase::Edit { resizing, .. } = &mut self.phase {
                            *resizing = Some((h, sel));
                        }
                    }
                    Then::Draw => {
                        if let Phase::Edit { ed, .. } = &mut self.phase {
                            ed.begin(at);
                        }
                        again = true;
                    }
                    Then::Text => {
                        if let Phase::Edit { ed, .. } = &mut self.phase {
                            ed.text = Some(TextDraft::new((at.0 - ed.sel.left, at.1 - ed.sel.top), 16.0 * s));
                        }
                        again = true;
                    }
                    Then::Nothing => {}
                }
            }
            WM_LBUTTONUP => {
                if std::mem::take(&mut self.long_pending) {
                    self.start_long();
                    return Some(LRESULT(0));
                }
                let up_at = self.dip(lp);
                dbg(&format!("up at {:?} phase={}", up_at, phase_name(&self.phase)));
                let mut made: Option<(RectI, f32)> = None;
                let mut moved = false;
                match &mut self.phase {
                    Phase::Select { from, at } => {
                        let sel = part(*from, *at, &self.windows, &screens(&self.screens), self.shot.at);
                        let c = ((sel.left + sel.right) / 2, (sel.top + sel.bottom) / 2);
                        let s = self.screens.iter().find(|m| m.rect.contains(c.0, c.1)).map_or(1.0, |m| m.scale);
                        made = Some((sel, s));
                    }
                    Phase::Edit { ed, resizing } => {
                        if resizing.take().is_some() {
                            moved = true;
                        } else {
                            // The release is the last point of the line.
                            if ed.drag.is_some() {
                                ed.drag_to(up_at);
                            }
                            if ed.drag.is_some() && ed.finish() {
                                moved = true;
                            }
                        }
                    }
                    Phase::Long(_) => {}
                }
                if let Some((sel, s)) = made {
                    dbg(&format!("made sel={sel:?} s={s}"));
                    self.s = s;
                    self.phase = Phase::Edit { ed: Editor::new(sel), resizing: None };
                    self.hover = Hover::Nothing;
                    again = true;
                }
                if moved {
                    again = true;
                }
            }
            WM_RBUTTONUP => self.end(Picked::Nothing),
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let vk = wp.0 as u16;
                let ctrl = unsafe { GetKeyState(i32::from(VK_CONTROL.0)) } < 0;
                let mut want_end = false;
                let mut want_finish = false;
                let mut want_long_finish = false;
                let mut enter_full = false;
                let mut set_tool = None;
                let mut undo = false;
                let mut redo = false;
                match &mut self.phase {
                    Phase::Select { .. } => {
                        if vk == VK_ESCAPE.0 {
                            want_end = true;
                        } else if vk == VK_RETURN.0 {
                            enter_full = true;
                        }
                    }
                    Phase::Edit { ed, .. } => {
                        if ed.text.is_some() {
                            if vk == VK_ESCAPE.0 || vk == VK_RETURN.0 {
                                ed.finish_text();
                                again = true;
                            }
                        } else if vk == VK_ESCAPE.0 {
                            want_end = true;
                        } else if vk == VK_RETURN.0 {
                            want_finish = true;
                        } else if vk == 0x5A && ctrl {
                            undo = true;
                        } else if vk == 0x59 && ctrl {
                            redo = true;
                        } else if let Some(t) = Tool::from_hotkey(char::from((vk & 0xFF) as u8)) {
                            set_tool = Some(t);
                        }
                    }
                    Phase::Long(_) => {
                        if vk == VK_ESCAPE.0 {
                            want_end = true;
                        } else if vk == VK_RETURN.0 {
                            want_long_finish = true;
                        }
                    }
                }
                if enter_full {
                    let sel = self.shot.at;
                    let c = ((sel.left + sel.right) / 2, (sel.top + sel.bottom) / 2);
                    self.s = self.screens.iter().find(|m| m.rect.contains(c.0, c.1)).map_or(1.0, |m| m.scale);
                    self.phase = Phase::Edit { ed: Editor::new(sel), resizing: None };
                    self.hover = Hover::Nothing;
                    again = true;
                }
                if let Some(t) = set_tool {
                    if let Phase::Edit { ed, .. } = &mut self.phase {
                        ed.tool = t;
                    }
                    again = true;
                }
                if undo && let Phase::Edit { ed, .. } = &mut self.phase {
                    ed.finish_text();
                    ed.undo();
                    again = true;
                }
                if redo && let Phase::Edit { ed, .. } = &mut self.phase {
                    ed.finish_text();
                    ed.redo();
                    again = true;
                }
                if want_end {
                    self.end(Picked::Nothing);
                } else if want_finish {
                    self.finish();
                } else if want_long_finish {
                    self.finish_long();
                }
            }
            WM_CHAR => {
                if let Phase::Edit { ed, .. } = &mut self.phase
                    && let Some(d) = &mut ed.text
                    && let Some(c) = char::from_u32(wp.0 as u32).filter(|c| !c.is_control() || *c == '\u{8}')
                {
                    d.type_char(c);
                    again = true;
                }
            }
            WM_IME_SETCONTEXT => {
                let lp = LPARAM(lp.0 & !(ISC_SHOWUICOMPOSITIONWINDOW as isize));
                return Some(unsafe { DefWindowProcW(self.hwnd, msg, wp, lp) });
            }
            WM_IME_STARTCOMPOSITION => {
                if let Phase::Edit { ed, .. } = &mut self.phase
                    && let Some(d) = &mut ed.text
                {
                    d.ime_show("");
                }
            }
            WM_IME_COMPOSITION => {
                let flags = lp.0 as u32;
                if let Phase::Edit { ed, .. } = &mut self.phase
                    && let Some(d) = &mut ed.text
                {
                    if flags & GCS_RESULTSTR.0 != 0 {
                        let done = ime_string(self.hwnd, GCS_RESULTSTR);
                        d.ime_commit(&done);
                    }
                    if flags & GCS_COMPSTR.0 != 0 {
                        let now = ime_string(self.hwnd, GCS_COMPSTR);
                        d.ime_show(&now);
                    } else if flags & GCS_RESULTSTR.0 != 0 {
                        d.ime_show("");
                    }
                    again = true;
                }
            }
            WM_IME_ENDCOMPOSITION => {
                if let Phase::Edit { ed, .. } = &mut self.phase
                    && let Some(d) = &mut ed.text
                {
                    d.ime_end();
                    again = true;
                }
            }
            WM_KILLFOCUS => {
                dbg("killfocus");
                if let Phase::Edit { ed, .. } = &mut self.phase
                    && ed.text.is_some()
                {
                    ed.finish_text();
                    again = true;
                }
            }
            WM_ACTIVATE => {
                // Windows may take the lead back right after opening (or a
                // window of ours gets it): not the user leaving. A long
                // screenshot scrolls on by itself. Otherwise the picking
                // stays: only Esc, the mouse's right button or the key
                // itself end it, as other screenshot tools do.
                if wp.0 as u32 & 0xFFFF == WA_INACTIVE {
                    let mut owner = 0u32;
                    let front = unsafe { GetForegroundWindow() };
                    if front.is_invalid() {
                        dbg("inactive: no foreground");
                    } else {
                        unsafe {
                            windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(front, Some(&mut owner));
                        }
                        dbg(&format!("inactive: fg owner pid {owner}, ours {}", std::process::id()));
                        if owner == std::process::id() {
                            // Our own island, taskbar or the like: nothing.
                        }
                    }
                }
            }
            // SetTimer has no callback: Windows posts WM_TIMER with the
            // timer's id in wParam. Matching the id as if it were the
            // message used to leave every tick unhandled, so the page never
            // scrolled and no frame was ever joined.
            m if is_long_tick(m, wp) => self.tick_long(),
            m if m == WM_LONG_KEY => {
                match wp.0 as u16 {
                    v if v == VK_ESCAPE.0 => self.end(Picked::Nothing),
                    v if v == VK_RETURN.0 => self.finish_long(),
                    _ => {}
                }
            }
            _ => return None,
        }
        if again {
            self.redraw();
        }
        Some(LRESULT(0))
    }
    fn screen_f(&self) -> RectF {
        RectF { x: 0.0, y: 0.0, w: self.shot.at.width() as f32, h: self.shot.at.height() as f32 }
    }

    fn do_action(&mut self, action: Action) {
        let Phase::Edit { ed, .. } = &mut self.phase else { return };
        match action {
            Action::Tool(t) => ed.tool = t,
            Action::Color(i) => ed.color = i,
            Action::Undo => {
                ed.finish_text();
                ed.undo();
            }
            Action::Redo => {
                ed.finish_text();
                ed.redo();
            }
            Action::Long => {
                self.long_pending = true;
                return;
            }
            Action::Pin => {
                self.pin_after = true;
                self.finish();
                return;
            }
            Action::Done => {
                self.finish();
                return;
            }
            Action::Cancel => {
                self.end(Picked::Nothing);
                return;
            }
        }
        self.redraw();
    }

    fn finish(&mut self) {
        let Phase::Edit { ed, .. } = &mut self.phase else { return };
        ed.finish_text();
        let sel = ed.sel;
        dbg(&format!("finish sel={sel:?} shapes={} shot_at={:?}", ed.shapes.len(), self.shot.at));
        let Some(base) = self.shot.cut(sel) else { return self.end(Picked::Nothing) };
        let s = self.s;
        let draft = ed.text.as_ref().map(|d| (d.at, d.shown(), d.size, ed.colour()));
        let out = compose(base.px, sel.width().max(1) as usize, sel.height().max(1) as usize, &ed.shapes, s, draft.as_ref());
        self.end(Picked::Part(Shot { at: sel, px: out }));
    }

    fn end(&mut self, picked: Picked) {
        if self.result.is_some() {
            return;
        }
        dbg(&format!("end {:?}", match &picked {
            Picked::Nothing => "nothing".to_string(),
            Picked::Part(s) => format!("part {:?} {} bytes", s.at, s.px.len()),
        }));
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_LONG);
            if let Phase::Long(l) = &self.phase {
                let _ = SetCursorPos(l.cursor.x, l.cursor.y);
            }
        }
        LONG_TARGET.store(0, Ordering::Relaxed);
        self.result = Some(picked);
        let code = match &self.result {
            Some(Picked::Part(_)) if self.pin_after => PINNED,
            Some(Picked::Part(_)) => FINISHED,
            _ => 0,
        };
        unsafe {
            let _ = PostMessageW(Some(self.island), WM_APP_PICKER, WPARAM(code), LPARAM(0));
        }
    }

    fn start_long(&mut self) {
        let Phase::Edit { ed, .. } = &self.phase else { return };
        let sel = ed.sel;
        let w = sel.width();
        let Some(first) = self.shot.cut(sel) else { return };
        // The frozen screen is the top of the picture: it is the page
        // before the overlay and nothing of the picker is on it.
        let mut st = Stitcher::new(w);
        st.feed(&first.px, first.at.height().max(0) as usize);
        let (pw, ph) = ((560.0 * self.s) as i32, (64.0 * self.s) as i32);
        // The small pill goes where it covers nothing being scrolled; when
        // the selection fills every screen it stays hidden (Esc and Enter
        // still reach us through the hook) rather than be captured.
        let spot = pill_spot(&self.screens, sel, (pw, ph), self.s);
        unsafe {
            // The page underneath must get the mouse wheel and keyboard focus:
            // without this the picker keeps them and nothing scrolls.
            let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
            let _ = SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, ex | WS_EX_NOACTIVATE.0 as isize | WS_EX_TRANSPARENT.0 as isize);
            match spot {
                Some(pill) => {
                    let _ = SetWindowPos(self.hwnd, None, pill.left, pill.top, pw, ph, SWP_SHOWWINDOW | SWP_NOACTIVATE | SWP_FRAMECHANGED);
                    let _ = self.visual.resize_content(&self.dev, pw as f32, ph as f32);
                    let _ = self.visual.set_shape(Vector2 { x: pw as f32, y: ph as f32 }, Vector2 { x: 0.0, y: 0.0 }, (ph as f32) / 2.0, None, 0.0, false);
                }
                None => {
                    let _ = ShowWindow(self.hwnd, SW_HIDE);
                }
            }
            let _ = SetForegroundWindow(self.prev);
        }
        crate::log::debug(&format!("long screenshot: started sel={sel:?} prev={:?} pill={spot:?}", self.prev));
        let mut cursor = POINT::default();
        unsafe { let _ = GetCursorPos(&mut cursor); }
        let scroll_at = POINT { x: sel.left + w / 2, y: sel.top + sel.height() / 2 };
        let mut long = Box::new(Long {
            sel,
            st,
            still: 0,
            frames: 1,
            notches: LONG_NOTCHES,
            cursor,
            scroll_at,
            scrolled: false,
            last: first.px,
            calm: 0,
            polls: 0,
            retry: 1,
            warmup: Instant::now(),
            _hook: None,
        });
        LONG_TARGET.store(self.hwnd.0 as isize, Ordering::Relaxed);
        long._hook = KeyHook::start("long-shot", long_hook).ok();
        self.phase = Phase::Long(long);
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_LONG, LONG_POLL_MS, None);
        }
        self.redraw();
    }

    fn tick_long(&mut self) {
        let mut finish = false;
        let mut redraw = false;
        'tick: {
            let Phase::Long(l) = &mut self.phase else { break 'tick };
            if !l.scrolled {
                // The overlay has gone: set the page moving once.
                if l.warmup.elapsed() < Duration::from_millis(LONG_WARMUP_MS as u64) {
                    break 'tick;
                }
                l.scrolled = true;
                l.calm = 0;
                l.polls = 0;
                wheel_down(l.scroll_at, l.notches);
                break 'tick;
            }
            let Ok(frame) = super::capture::grab(l.sel) else {
                l.polls += 1;
                if l.polls >= LONG_PATIENCE * 2 {
                    finish = true;
                }
                break 'tick;
            };
            let h = frame.at.height().max(0) as usize;
            if h == 0 {
                break 'tick;
            }
            l.polls += 1;
            if !frames_match(&l.last, &frame.px) {
                l.last = frame.px;
                l.calm = 0;
                if l.polls < LONG_PATIENCE {
                    break 'tick;
                }
            } else {
                l.calm += 1;
            }
            if l.calm < LONG_CALM && l.polls < LONG_PATIENCE {
                break 'tick;
            }
            // The page has come to rest: join what is new.
            let step = l.st.feed(&l.last, h);
            l.calm = 0;
            l.polls = 0;
            match step {
                Step::Added(n) => {
                    l.still = 0;
                    l.retry = 1;
                    l.frames += 1;
                    let sel_h = l.sel.height().max(1) as usize;
                    // The new rows are how far the page moved. Adapt the step
                    // so consecutive frames keep sharing rows for a seamless join.
                    l.notches = next_notches(n, sel_h, l.notches);
                    if l.frames % 5 == 1 {
                        crate::log::debug(&format!("long screenshot: frame {} added={n} notches={} height={}", l.frames, l.notches, l.st.height()));
                    }
                    if l.frames >= MAX_LONG_FRAMES {
                        finish = true;
                    } else {
                        wheel_down(l.scroll_at, l.notches);
                        redraw = true;
                    }
                }
                Step::Still => {
                    l.still += 1;
                    // Nothing moved after several wheel turns: the page is at
                    // its bottom, or cannot scroll at all. Stop either way so
                    // picking never hangs on a static page.
                    if l.still >= LONG_STILL {
                        finish = true;
                    } else {
                        wheel_down(l.scroll_at, l.notches);
                    }
                }
                Step::Lost => {
                    // 先重抓一次: 上一帧可能正好撞上动画、提示层或重绘到一半。
                    if l.retry > 0 {
                        l.retry -= 1;
                        l.calm = 0;
                        l.polls = 0;
                        l.last = Vec::new();
                        break 'tick;
                    }
                    crate::log::debug(&format!("long screenshot: no seam after wheel at frame {} (notches {})", l.frames, l.notches));
                    finish = true;
                }
                Step::Full => finish = true,
            }
        }
        if finish {
            self.finish_long();
        } else if redraw {
            self.redraw();
        }
    }

    fn finish_long(&mut self) {
        let taken = if let Phase::Long(l) = &mut self.phase {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_LONG);
            }
            LONG_TARGET.store(0, Ordering::Relaxed);
            let st = std::mem::replace(&mut l.st, Stitcher::new(l.sel.width()));
            crate::log::debug(&format!("long screenshot: finished {} px from {} frames", st.height(), l.frames));
            // A page that never scrolled still gives the one frame the user
            // picked, rather than nothing at all.
            Some(Picked::Part(st.into_shot(l.sel)))
        } else {
            return;
        };
        self.end(taken.unwrap_or(Picked::Nothing));
    }

    fn redraw(&mut self) {
        if self.result.is_some() {
            return;
        }
        let surface = self.visual.content_surface().clone();
        let dwrite = self.dev.dwrite.clone();
        let theme = self.theme.clone();
        let res = draw_on(&surface, &dwrite, &self.text, &theme, 1.0, |p| self.draw(p));
        if let Err(e) = res {
            dbg(&format!("draw failed: {e}"));
            crate::log::debug(&format!("picker draw failed: {e}"));
        }
    }

    fn draw(&self, p: &mut Painter) {
        match &self.phase {
            Phase::Select { from, at } => self.draw_select(p, *from, *at),
            Phase::Edit { ed, .. } => self.draw_edit(p, ed),
            Phase::Long(l) => self.draw_long(p, l),
        }
        if self.blank && !matches!(self.phase, Phase::Long(_)) {
            let s = self.s;
            let st = TextStyle { size: 14.0 * s, weight: 600, color: WHITE, align: Align::Center, ..TextStyle::default() };
            let text = tr("The screen can't be read right now — is the PC locked?");
            let w = p.text_width(text, &st) + 36.0 * s;
            let (all_w, all_h) = self.window_px();
            let r = RectF { x: (all_w - w) / 2.0, y: all_h * 0.46, w, h: 34.0 * s };
            p.round_rect(r, r.h / 2.0, PILL);
            p.text(text, r, &st);
        }
    }

    fn window_px(&self) -> (f32, f32) {
        match &self.phase {
            Phase::Long(_) => (560.0 * self.s, 64.0 * self.s),
            _ => (self.shot.at.width() as f32, self.shot.at.height() as f32),
        }
    }

    fn draw_select(&self, p: &mut Painter, from: Option<(i32, i32)>, at: (i32, i32)) {
        let all = self.shot.at;
        let local = |r: RectI| RectF { x: (r.left - all.left) as f32, y: (r.top - all.top) as f32, w: r.width() as f32, h: r.height() as f32 };
        let s = self.scale_at(at);
        let bright = local(part(from, at, &self.windows, &screens(&self.screens), all));
        p.scaled_image(&self.picture, local(all));
        p.round_rect(local(all), 0.0, SHADE);
        let line = (LINE * s).round().max(1.0);
        let edge = RectF { x: bright.x - line, y: bright.y - line, w: bright.w + 2.0 * line, h: bright.h + 2.0 * line };
        p.round_rect(edge, 0.0, p.theme.accent);
        p.push_clip(bright);
        p.scaled_image(&self.picture, local(all));
        p.pop_clip();
        self.draw_pill(p, bright, all, s, from.is_none());
    }

    fn draw_edit(&self, p: &mut Painter, ed: &Editor) {
        let all = self.shot.at;
        let local = |r: RectI| RectF { x: (r.left - all.left) as f32, y: (r.top - all.top) as f32, w: r.width() as f32, h: r.height() as f32 };
        let sel = local(ed.sel);
        let s = self.s;
        paint_marked(p, &self.picture, all, ed.sel, &ed.shapes, s, p.theme.accent);
        // What is being marked right now.
        let ox = (ed.sel.left - all.left) as f32;
        let oy = (ed.sel.top - all.top) as f32;
        p.push_clip(sel);
        if let Some(d) = &ed.drag
            && let Some(shape) = d.shape()
        {
            draw_annotation(p, &Anno { shape, color: ed.colour() }, ox, oy, s);
        }
        if let Some(d) = &ed.text {
            let colour = ed.colour();
            let st = TextStyle { size: d.size, weight: 600, color: colour, ..TextStyle::default() };
            let text = d.shown();
            let at = RectF { x: ox + d.at.0 as f32, y: oy + d.at.1 as f32 - 4.0, w: sel.w, h: d.size * 1.6 };
            p.text(&text, at, &st);
            let caret_x = ox + d.at.0 as f32 + p.text_width(&text, &st).ceil() + 1.0;
            p.round_rect(RectF { x: caret_x, y: at.y + 4.0, w: (1.5 * s).max(1.0), h: d.size * 1.15 }, 0.0, colour);
        }
        p.pop_clip();
        // The grips on the frame.
        let line = (LINE * s).round().max(1.0);
        let edge = RectF { x: sel.x - line, y: sel.y - line, w: sel.w + 2.0 * line, h: sel.h + 2.0 * line };
        let grip = (4.0 * s).max(3.0);
        for h in shot_editor::Handle::ALL {
            let (gx, gy) = h.spot(ed.sel);
            let c = RectF { x: (gx - all.left) as f32 - grip, y: (gy - all.top) as f32 - grip, w: 2.0 * grip, h: 2.0 * grip };
            p.round_rect(c, grip * 0.6, WHITE);
            p.round_rect_stroke(c, grip * 0.6, 1.0, p.theme.accent);
        }
        // The size, above its corner; the toolbar under it all.
        let st = TextStyle { size: 13.0 * s, weight: 600, color: WHITE, align: Align::Center, ..TextStyle::default() };
        let size = format!("{} × {}", ed.sel.width(), ed.sel.height());
        let w = p.text_width(&size, &st) + 20.0 * s;
        let shown = RectF { x: (edge.x + edge.w - w).min(self.screen_f().w - w - 8.0 * s).max(8.0 * s), y: edge.y - LABEL_H * s - 8.0 * s, w, h: LABEL_H * s };
        let shown = RectF { y: shown.y.max(8.0 * s), ..shown };
        p.round_rect(shown, shown.h / 2.0, PILL);
        p.text(&size, shown, &st);
        self.draw_toolbar(p, ed, s);
    }

    fn draw_toolbar(&self, p: &mut Painter, ed: &Editor, s: f32) {
        let tb = shot_editor::toolbar(rect_f(ed.sel), self.screen_f(), s);
        p.round_rect(tb.rect, (12.0 * s).min(tb.rect.h / 2.0), PILL);
        p.round_rect_stroke(tb.rect, (12.0 * s).min(tb.rect.h / 2.0), 1.0, faint(0x16));
        for (r, action) in &tb.items {
            let active = match action {
                Action::Tool(t) => ed.tool == *t,
                Action::Color(i) => ed.color == *i,
                _ => false,
            };
            let hovered = self.hover == Hover::Action(*action);
            if active {
                p.round_rect(*r, 6.0 * s, p.theme.accent);
            } else if hovered {
                p.round_rect(*r, 6.0 * s, faint(0x1A));
            }
            let icon = RectF { x: r.x + r.w / 2.0 - 9.0 * s, y: r.y + r.h / 2.0 - 9.0 * s, w: 18.0 * s, h: 18.0 * s };
            let col = WHITE;
            match action {
                Action::Tool(t) => draw_tool_icon(p, *t, icon, s, col),
                Action::Color(i) => {
                    let c = COLORS[*i];
                    let dot = RectF { x: r.x + r.w / 2.0 - 7.0 * s, y: r.y + r.h / 2.0 - 7.0 * s, w: 14.0 * s, h: 14.0 * s };
                    p.circle(dot.x + dot.w / 2.0, dot.y + dot.h / 2.0, 7.0 * s, c);
                    if ed.color == *i {
                        p.circle(dot.x + dot.w / 2.0, dot.y + dot.h / 2.0, 5.0 * s, PILL);
                        p.circle(dot.x + dot.w / 2.0, dot.y + dot.h / 2.0, 4.0 * s, c);
                    }
                }
                Action::Undo => p.icon('\u{E7A7}', *r, 16.0 * s, if ed.shapes.is_empty() { faint(0x50) } else { col }),
                Action::Redo => p.icon('\u{E7A6}', *r, 16.0 * s, col),
                Action::Long => draw_long_icon(p, icon, s, col),
                Action::Pin => p.icon('\u{E718}', *r, 17.0 * s, col),
                Action::Done => p.icon('\u{E73E}', *r, 17.0 * s, col),
                Action::Cancel => p.icon('\u{E711}', *r, 17.0 * s, col),
            }
        }
    }

    fn draw_long(&self, p: &mut Painter, l: &Long) {
        let (w, h) = self.window_px();
        let pill = RectF { x: 0.0, y: 0.0, w, h };
        p.round_rect(pill, h / 2.0, PILL);
        let s = self.s;
        let st = TextStyle { size: 13.0 * s, weight: 600, color: WHITE, align: Align::Center, ..TextStyle::default() };
        p.text(tr("Scrolling to the bottom, Enter finishes, Esc cancels"), RectF { x: pill.x + 16.0, y: pill.y + 8.0, w: w - 32.0, h: 20.0 * s }, &st);
        let done = trf("Stitched {} px", &[&l.st.height()]);
        let sub = TextStyle { size: 12.0 * s, color: faint(0xB0), align: Align::Center, ..TextStyle::default() };
        p.text(&done, RectF { x: pill.x + 16.0, y: pill.y + 8.0 + 22.0 * s, w: w - 32.0, h: 18.0 * s }, &sub);
    }

    /// The pill under the selection: its size, and how to use the picker.
    fn draw_pill(&self, p: &mut Painter, bright: RectF, all: RectI, s: f32, hinting: bool) {
        let st = TextStyle { size: 13.0 * s, weight: 600, color: WHITE, align: Align::Center, ..TextStyle::default() };
        let size = format!("{} × {}", bright.w as i32, bright.h as i32);
        let w = p.text_width(&size, &st) + 20.0 * s;
        let label = label_place(bright, (w, LABEL_H * s), 8.0 * s, RectF { x: 0.0, y: 0.0, w: all.width() as f32, h: all.height() as f32 });
        p.round_rect(label, label.h / 2.0, PILL);
        p.text(&size, label, &st);
        if hinting {
            let w = p.text_width(tr(HINT), &st) + 36.0 * s;
            let pill = RectF { x: (all.width() as f32 - w) / 2.0, y: all.height() as f32 * 0.82, w, h: PILL_H * s };
            p.round_rect(pill, pill.h / 2.0, PILL);
            p.text(tr(HINT), pill, &st);
        }
    }
}

impl Drop for Picker {
    fn drop(&mut self) {
        unsafe {
            // Nothing it says from now on counts.
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
            let _ = KillTimer(Some(self.hwnd), TIMER_LONG);
            LONG_TARGET.store(0, Ordering::Relaxed);
            // The keyboard goes back, unless the user has moved on.
            if GetForegroundWindow() == self.hwnd && !self.prev.is_invalid() {
                let _ = SetForegroundWindow(self.prev);
            }
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

/// The selection with everything marked on it, as the picture that is kept.
fn compose(base: Vec<u8>, w: usize, h: usize, shapes: &[Anno], s: f32, draft: Option<&((i32, i32), String, f32, Rgba)>) -> Vec<u8> {
    let mut px = base;
    for a in shapes {
        if let Shape::Mosaic(r) = a.shape {
            pixelate(&mut px, w, h, r);
        }
    }
    let dev = painter::device();
    let (wd, hd) = (w as u32, h as u32);
    painter::drawn(&dev, (wd, hd), 1.0, (0, 0), Rgba(0, 0, 0, 0), |p| {
        if let Some(bmp) = p.bitmap_of(wd, hd, &px) {
            p.scaled_image(&bmp, RectF { x: 0.0, y: 0.0, w: wd as f32, h: hd as f32 });
        }
        for a in shapes {
            draw_annotation(p, a, 0.0, 0.0, s);
        }
        if let Some((at, text, size, colour)) = draft
            && !text.is_empty()
        {
            let st = TextStyle { size: *size, weight: 600, color: *colour, ..TextStyle::default() };
            p.text(text, RectF { x: at.0 as f32, y: at.1 as f32 - 4.0, w: wd as f32, h: size * 1.6 }, &st);
        }
    })
}

fn phase_name(phase: &Phase) -> &'static str {
    match phase {
        Phase::Select { .. } => "select",
        Phase::Edit { .. } => "edit",
        Phase::Long(_) => "long",
    }
}

/// The frozen screen, dimmed outside the selection, the selection bright
/// with its marks on it, and its edge in the accent colour. The order of
/// the coats matters: the accent goes down before the picture, or the
/// picture would be hidden inside the selection.
fn paint_marked(p: &mut Painter, picture: &ID2D1Bitmap1, all: RectI, sel: RectI, shapes: &[Anno], s: f32, accent: Rgba) {
    let local = |r: RectI| RectF { x: (r.left - all.left) as f32, y: (r.top - all.top) as f32, w: r.width() as f32, h: r.height() as f32 };
    let sel_f = local(sel);
    p.scaled_image(picture, local(all));
    p.round_rect(local(all), 0.0, SHADE);
    let line = (LINE * s).round().max(1.0);
    let edge = RectF { x: sel_f.x - line, y: sel_f.y - line, w: sel_f.w + 2.0 * line, h: sel_f.h + 2.0 * line };
    p.round_rect(edge, 0.0, accent);
    p.push_clip(sel_f);
    p.scaled_image(picture, local(all));
    let (ox, oy) = ((sel.left - all.left) as f32, (sel.top - all.top) as f32);
    for a in shapes {
        draw_annotation(p, a, ox, oy, s);
    }
    p.pop_clip();
    p.round_rect_stroke(edge, 0.0, line, accent);
}

fn rect_f(r: RectI) -> RectF {
    RectF { x: r.left as f32, y: r.top as f32, w: r.width() as f32, h: r.height() as f32 }
}

/// What the pointer is over in the editor, for lighting it up.
fn hover_at(ed: &Editor, screen: RectF, s: f32, at: (i32, i32)) -> Hover {
    let tb = shot_editor::toolbar(rect_f(ed.sel), screen, s);
    if let Some(a) = tb.hit((at.0 as f32, at.1 as f32)) {
        return Hover::Action(a);
    }
    if let Some(h) = shot_editor::handle_at(ed.sel, at, (12.0 * s) as i32) {
        return Hover::Handle(h);
    }
    if ed.sel.contains(at.0, at.1) {
        return Hover::Inside;
    }
    Hover::Nothing
}

fn faint(alpha: u8) -> Rgba {
    Rgba(0xFF, 0xFF, 0xFF, alpha)
}

/// Temporary: what the picker went through, for checking it on a busy PC.
fn dbg(text: &str) {
    use std::io::Write;
    if std::env::var_os("NP_PICKER_LOG").is_none() {
        return;
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(std::env::temp_dir().join("pp_picker.log")) {
        let _ = writeln!(f, "{text}");
    }
}

fn overlaps(a: &RectI, b: RectI) -> bool {
    a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
}

/// Where the progress pill can sit without being captured: the top or
/// bottom edge of a screen, the selection's screen first. `None` when the
/// selection covers every screen; then it stays hidden.
fn pill_spot(screens: &[MonitorInfo], sel: RectI, size: (i32, i32), s: f32) -> Option<RectI> {
    let (pw, ph) = size;
    let cx = sel.left + sel.width() / 2;
    let cy = sel.top + sel.height() / 2;
    let margin = (16.0 * s) as i32;
    let mut order: Vec<&MonitorInfo> = screens.iter().collect();
    order.sort_by_key(|m| !m.rect.contains(cx, cy));
    for m in order {
        let r = m.rect;
        let x = r.left + (r.width() - pw) / 2;
        for top in [r.top + margin, r.bottom - margin - ph] {
            let pill = RectI { left: x, top, right: x + pw, bottom: top + ph };
            if pill.left >= r.left && pill.right <= r.right && pill.top >= r.top && pill.bottom <= r.bottom && !overlaps(&pill, sel) {
                return Some(pill);
            }
        }
    }
    None
}

/// All dark: Windows gave nothing (a locked or detached desktop does that).
fn shot_blank(px: &[u8]) -> bool {
    let step = 4 * 1021.max(1);
    let mut i = 0;
    let mut lit = 0u32;
    while i + 2 < px.len() {
        if px[i] > 3 || px[i + 1] > 3 || px[i + 2] > 3 {
            lit += 1;
            if lit > 8 {
                return false;
            }
        }
        i += step;
    }
    true
}

fn screens(list: &[MonitorInfo]) -> Vec<RectI> {
    list.iter().map(|m| m.rect).collect()
}

/// What would be taken with the pointer at `at`, pressed at `from`.
fn part(from: Option<(i32, i32)>, at: (i32, i32), windows: &[RectI], screens: &[RectI], all: RectI) -> RectI {
    if let Some(f) = from.filter(|f| (f.0 - at.0).abs() >= CLICK || (f.1 - at.1).abs() >= CLICK) {
        // Both ends are in it: the last row and column can be reached.
        return RectI { left: f.0.min(at.0), top: f.1.min(at.1), right: f.0.max(at.0) + 1, bottom: f.1.max(at.1) + 1 };
    }
    windows.iter().chain(screens).find(|r| r.contains(at.0, at.1)).copied().unwrap_or(all)
}

/// Where the size goes: under the part's right end, or inside it when there
/// is no room below.
fn label_place(part: RectF, size: (f32, f32), gap: f32, screen: RectF) -> RectF {
    let below = part.y + part.h + gap;
    let y = if below + size.1 <= screen.y + screen.h { below } else { part.y + part.h - gap - size.1 };
    let x = (part.x + part.w - size.0).min(screen.x + screen.w - gap - size.0).max(screen.x + gap);
    RectF { x, y: y.max(screen.y), w: size.0, h: size.1 }
}

/// The mosaic's pixels, in blocks.
fn pixelate(px: &mut [u8], w: usize, h: usize, r: RectI) {
    const BLOCK: usize = 8;
    let l = r.left.max(0) as usize;
    let t = r.top.max(0) as usize;
    let rr = (r.right.max(0) as usize).min(w);
    let bb = (r.bottom.max(0) as usize).min(h);
    for by in (t..bb).step_by(BLOCK) {
        for bx in (l..rr).step_by(BLOCK) {
            let src = (by * w + bx) * 4;
            for y in by..(by + BLOCK).min(bb) {
                for x in bx..(bx + BLOCK).min(rr) {
                    let dst = (y * w + x) * 4;
                    px.copy_within(src..src + 4, dst);
                }
            }
        }
    }
}

/// One marked thing, at `(ox, oy)` in the painter's space.
fn draw_annotation(p: &mut Painter, a: &Anno, ox: f32, oy: f32, s: f32) {
    let x = |v: i32| ox + v as f32;
    let y = |v: i32| oy + v as f32;
    let width = (2.0 * s).max(1.5);
    match &a.shape {
        Shape::Rect(r) => {
            let rf = RectF { x: x(r.left), y: y(r.top), w: r.width() as f32, h: r.height() as f32 };
            p.round_rect_stroke(rf, 1.0, width, a.color);
        }
        Shape::Ellipse(r) => {
            let (cx, cy) = (x(r.left) + r.width() as f32 / 2.0, y(r.top) + r.height() as f32 / 2.0);
            let (rx, ry) = (r.width() as f32 / 2.0, r.height() as f32 / 2.0);
            let pts: Vec<Vector2> = (0..=32)
                .map(|i| {
                    let t = i as f32 / 32.0 * std::f32::consts::TAU;
                    Vector2 { x: cx + rx * t.cos(), y: cy + ry * t.sin() }
                })
                .collect();
            p.stroke(&pts, width, a.color);
        }
        Shape::Arrow { from, to } => {
            let (fx, fy, tx, ty) = (x(from.0), y(from.1), x(to.0), y(to.1));
            p.stroke(&[Vector2 { x: fx, y: fy }, Vector2 { x: tx, y: ty }], width * 1.2, a.color);
            let ang = (ty - fy).atan2(tx - fx);
            let (head, half) = (12.0 * s, 5.0 * s);
            let back = Vector2 { x: tx - head * ang.cos(), y: ty - head * ang.sin() };
            let left = Vector2 { x: back.x - half * ang.sin(), y: back.y + half * ang.cos() };
            let right = Vector2 { x: back.x + half * ang.sin(), y: back.y - half * ang.cos() };
            p.fill_polygon(&[Vector2 { x: tx, y: ty }, left, right], a.color);
        }
        Shape::Stroke { pts, highlighter } => {
            let vs: Vec<Vector2> = pts.iter().map(|(px, py)| Vector2 { x: x(*px), y: y(*py) }).collect();
            let (w, c) = if *highlighter { (14.0 * s, Rgba(a.color.0, a.color.1, a.color.2, HIGHLIGHT_ALPHA)) } else { (width * 1.4, a.color) };
            p.stroke(&vs, w, c);
        }
        Shape::Mosaic(r) => {
            let rf = RectF { x: x(r.left), y: y(r.top), w: r.width() as f32, h: r.height() as f32 };
            p.round_rect(rf, 0.0, Rgba(0, 0, 0, 0x58));
            let step = 8.0 * s;
            let mut ly = rf.y;
            while ly < rf.y + rf.h {
                p.round_rect(RectF { x: rf.x, y: ly, w: rf.w, h: 1.0 }, 0.0, Rgba(0xFF, 0xFF, 0xFF, 0x20));
                ly += step;
            }
            let mut lx = rf.x;
            while lx < rf.x + rf.w {
                p.round_rect(RectF { x: lx, y: rf.y, w: 1.0, h: rf.h }, 0.0, Rgba(0xFF, 0xFF, 0xFF, 0x20));
                lx += step;
            }
        }
        Shape::Text { at, text, size } => {
            let st = TextStyle { size: *size, weight: 600, color: a.color, ..TextStyle::default() };
            p.text(text, RectF { x: x(at.0), y: y(at.1) - 4.0, w: 8000.0, h: size * 1.6 }, &st);
        }
    }
}

/// The toolbar's tool icons, drawn rather than set in a font.
fn draw_tool_icon(p: &mut Painter, tool: Tool, r: RectF, s: f32, c: Rgba) {
    let box_ = RectF { x: r.x + 2.0 * s, y: r.y + 3.5 * s, w: r.w - 4.0 * s, h: r.h - 7.0 * s };
    let width = (1.8 * s).max(1.0);
    match tool {
        Tool::Rect => p.round_rect_stroke(box_, 1.5 * s, width, c),
        Tool::Ellipse => {
            let (cx, cy) = (box_.x + box_.w / 2.0, box_.y + box_.h / 2.0);
            let (rx, ry) = (box_.w / 2.0, box_.h / 2.0);
            let pts: Vec<Vector2> = (0..=28)
                .map(|i| {
                    let t = i as f32 / 28.0 * std::f32::consts::TAU;
                    Vector2 { x: cx + rx * t.cos(), y: cy + ry * t.sin() }
                })
                .collect();
            p.stroke(&pts, width, c);
        }
        Tool::Arrow => {
            let a = Vector2 { x: box_.x, y: box_.y + box_.h };
            let b = Vector2 { x: box_.x + box_.w, y: box_.y };
            p.stroke(&[a, b], width * 1.2, c);
            p.fill_polygon(&[b, Vector2 { x: b.x - 9.0 * s, y: b.y + 2.0 * s }, Vector2 { x: b.x - 2.0 * s, y: b.y + 9.0 * s }], c);
        }
        Tool::Pen => {
            let pts = [
                Vector2 { x: box_.x + 2.0 * s, y: box_.y + box_.h - 3.0 * s },
                Vector2 { x: box_.x + box_.w * 0.35, y: box_.y + 3.0 * s },
                Vector2 { x: box_.x + box_.w * 0.6, y: box_.y + box_.h - 4.0 * s },
                Vector2 { x: box_.x + box_.w - 2.0 * s, y: box_.y + 4.0 * s },
            ];
            p.stroke(&pts, width, c);
        }
        Tool::Highlight => {
            let a = Vector2 { x: box_.x, y: box_.y + box_.h - 2.0 * s };
            let b = Vector2 { x: box_.x + box_.w, y: box_.y + 2.0 * s };
            p.stroke(&[a, b], 5.0 * s, Rgba(c.0, c.1, c.2, 0x70));
            p.stroke(&[a, b], width, c);
        }
        Tool::Mosaic => {
            let cell = box_.w / 2.0;
            for (i, j) in [(0, 0), (1, 1)] {
                p.round_rect(RectF { x: box_.x + i as f32 * cell, y: box_.y + j as f32 * cell, w: cell - 0.5, h: cell - 0.5 }, 0.0, Rgba(c.0, c.1, c.2, 0x40));
            }
            p.round_rect_stroke(box_, 1.0, 1.0, c);
        }
        Tool::Text => {
            let st = TextStyle { size: 15.0 * s, weight: 700, color: c, align: Align::Center, ..TextStyle::default() };
            p.text("T", r, &st);
        }
    }
}

/// The long screenshot's icon: a frame scrolling down.
fn draw_long_icon(p: &mut Painter, r: RectF, s: f32, c: Rgba) {
    let width = (1.6 * s).max(1.0);
    let mid = r.x + r.w / 2.0;
    p.stroke(&[Vector2 { x: mid, y: r.y + 2.0 * s }, Vector2 { x: mid, y: r.y + r.h - 4.0 * s }], width, c);
    let tip = Vector2 { x: mid, y: r.y + r.h - 1.0 * s };
    p.fill_polygon(&[tip, Vector2 { x: mid - 4.0 * s, y: tip.y - 5.0 * s }, Vector2 { x: mid + 4.0 * s, y: tip.y - 5.0 * s }], c);
    p.round_rect(RectF { x: r.x + 1.0 * s, y: r.y, w: r.w - 2.0 * s, h: 1.5 * s }, 0.0, c);
}

fn ime_string(hwnd: HWND, kind: IME_COMPOSITION_STRING) -> String {
    unsafe {
        let ctx = ImmGetContext(hwnd);
        if ctx.is_invalid() {
            return String::new();
        }
        let bytes = ImmGetCompositionStringW(ctx, kind, None, 0);
        let mut buf = vec![0u16; (bytes.max(0) as usize).div_ceil(2)];
        if !buf.is_empty() {
            ImmGetCompositionStringW(ctx, kind, Some(buf.as_mut_ptr().cast()), bytes as u32);
        }
        let _ = ImmReleaseContext(hwnd, ctx);
        String::from_utf16_lossy(&buf)
    }
}

/// One real wheel turn at `at`, as if the user had scrolled there. Real
/// input reaches browsers, Store apps and old programs alike; posting
/// `WM_MOUSEWHEEL` to a top-level window does not.
fn wheel_down(at: POINT, notches: i32) {
    unsafe {
        let _ = SetCursorPos(at.x, at.y);
        let mi = MOUSEINPUT {
            dx: 0,
            dy: 0,
            // A negative delta scrolls down; the field is the bit pattern.
            mouseData: (-(WHEEL_DELTA * notches)) as u32,
            dwFlags: MOUSEEVENTF_WHEEL,
            time: 0,
            dwExtraInfo: 0,
        };
        let inputs = [INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi } }];
        let _ = SendInput(&inputs, size_of::<INPUT>() as i32);
    }
}

/// Whether a message is the long screenshot's timer tick. `SetTimer` has
/// no callback, so the id arrives in `wParam` of a `WM_TIMER`.
fn is_long_tick(msg: u32, wp: WPARAM) -> bool {
    msg == WM_TIMER && wp.0 == TIMER_LONG
}

/// How many notches to turn next: each frame should share a good part of
/// the last one, so `stitch` finds one seam and the join has no gap.
fn next_notches(added: usize, sel_h: usize, current: i32) -> i32 {
    if added * 3 > sel_h * 2 {
        (current - 1).max(1)
    } else if added * 3 < sel_h {
        (current + 1).min(6)
    } else {
        current
    }
}

/// The hook for the long screenshot: it only tells the window about
/// Enter and Esc, and lets every key go on to whatever uses it.
unsafe extern "system" fn long_hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    const HC_ACTION: i32 = 0;
    if code == HC_ACTION && wp.0 as u32 == WM_KEYDOWN {
        let k = unsafe { &*(lp.0 as *const KBDLLHOOKSTRUCT) };
        if k.vkCode == u32::from(VK_RETURN.0) || k.vkCode == u32::from(VK_ESCAPE.0) {
            let target = LONG_TARGET.load(Ordering::Relaxed);
            if target != 0 {
                unsafe {
                    let _ = PostMessageW(Some(HWND(target as *mut _)), WM_LONG_KEY, WPARAM(k.vkCode as usize), LPARAM(0));
                }
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

fn register_class() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe {
        let Ok(instance) = GetModuleHandleW(None) else { return };
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_CROSS).unwrap_or_default(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassExW(&wc);
    });
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_NCDESTROY {
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        }
        return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
    }
    let p = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut Picker;
    if p.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
    }
    let handled = unsafe { (*p).handle(msg, wp, lp) };
    handled.unwrap_or_else(|| unsafe { DefWindowProcW(hwnd, msg, wp, lp) })
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn r(left: i32, top: i32, right: i32, bottom: i32) -> RectI {
        RectI { left, top, right, bottom }
    }
    const SCREEN: RectI = r(0, 0, 1920, 1080);

    #[test]
    fn the_long_screenshot_timer_is_heard() {
        assert!(is_long_tick(WM_TIMER, WPARAM(TIMER_LONG)));
        assert!(!is_long_tick(WM_TIMER, WPARAM(TIMER_LONG + 1)));
        assert!(!is_long_tick(WM_LONG_KEY, WPARAM(TIMER_LONG)));
    }

    #[test]
    fn auto_scroll_keeps_frames_overlapping() {
        // Nearly a whole frame of new rows: turn fewer notches next time.
        assert_eq!(next_notches(500, 600, 3), 2);
        // Barely moved: turn more.
        assert_eq!(next_notches(20, 600, 2), 3);
        // About half a frame is just right.
        assert_eq!(next_notches(300, 600, 2), 2);
        // Always between one and six notches.
        assert_eq!(next_notches(600, 600, 1), 1);
        assert_eq!(next_notches(0, 600, 6), 6);
    }

    #[test]
    fn the_progress_pill_never_sits_in_the_picture() {
        let screen = |rect: RectI, primary: bool| MonitorInfo { id: "x".into(), rect, scale: 1.0, primary };
        let one = [screen(SCREEN, true)];
        // A selection leaving the top edge free: the pill goes there.
        let sel = r(200, 100, 1200, 800);
        let spot = pill_spot(&one, sel, (560, 64), 1.0).unwrap();
        assert!(!overlaps(&spot, sel));
        // Covering the whole screen: no place at all, so it stays hidden.
        assert_eq!(pill_spot(&one, SCREEN, (560, 64), 1.0), None);
        // A second screen always gives the pill a place outside the first.
        let two = [screen(SCREEN, true), screen(r(1920, 0, 3840, 1080), false)];
        let spot = pill_spot(&two, SCREEN, (560, 64), 1.0).unwrap();
        assert!(spot.left >= 1920, "the other screen: {spot:?}");
    }

    #[test]
    fn a_click_takes_the_front_window_or_the_screen() {
        let windows = [r(100, 100, 500, 400), r(0, 0, 900, 900)];
        let at = |x, y| part(Some((x, y)), (x + 1, y), &windows, &[SCREEN], SCREEN);
        assert_eq!(at(200, 200), windows[0]);
        assert_eq!(at(50, 50), windows[1]);
        assert_eq!(at(1500, 50), SCREEN);
    }

    #[test]
    fn a_drag_takes_the_area_in_any_direction() {
        let drag = |a, b| part(Some(a), b, &[SCREEN], &[SCREEN], SCREEN);
        assert_eq!(drag((10, 20), (110, 70)), r(10, 20, 111, 71));
        assert_eq!(drag((110, 70), (10, 20)), r(10, 20, 111, 71));
        // To the very last pixel.
        assert_eq!(drag((0, 0), (1919, 1079)), SCREEN);
    }

    #[test]
    fn the_size_stays_on_the_screen() {
        let screen = RectF { x: 0.0, y: 0.0, w: 1920.0, h: 1080.0 };
        let l = label_place(RectF { x: 10.0, y: 10.0, w: 300.0, h: 200.0 }, (80.0, 24.0), 8.0, screen);
        assert_eq!((l.x, l.y), (230.0, 218.0));
        let l = label_place(screen, (80.0, 24.0), 8.0, screen);
        assert!(l.y + l.h <= 1080.0 && l.x + l.w <= 1920.0);
        let tiny = label_place(RectF { x: 0.0, y: 0.0, w: 5.0, h: 5.0 }, (80.0, 24.0), 8.0, screen);
        assert!(tiny.x >= 0.0);
    }

    #[test]
    fn the_picture_keeps_the_screen_and_puts_the_marks_on_it() {
        let (w, h) = (40usize, 30usize);
        let mut base = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            for x in 0..w {
                base.extend([(x * 5) as u8, (y * 7) as u8, 90, 0xFF]);
            }
        }
        let shapes = [Anno { shape: Shape::Rect(r(5, 5, 26, 16)), color: COLORS[0] }];
        let out = compose(base.clone(), w, h, &shapes, 1.0, None);
        assert_eq!(out.len(), w * h * 4, "the same size");
        let at = |px: &[u8], x: usize, y: usize| -> [u8; 4] {
            let i = (y * w + x) * 4;
            [px[i], px[i + 1], px[i + 2], px[i + 3]]
        };
        // Well away from the mark the screen shows through.
        assert_eq!(at(&out, 1, 1), at(&base, 1, 1), "screen kept");
        assert_eq!(at(&out, 35, 25), at(&base, 35, 25), "screen kept far away");
        // On the mark's edge the colour is red-ish and opaque.
        let edge = at(&out, 5, 10);
        assert!(edge[3] > 200 && edge[2] > 140 && edge[1] < 120, "the rectangle is drawn: {edge:?}");
    }

    #[test]
    fn the_edit_view_shows_the_picture_inside_the_selection() {
        // The frame's colour must go down before the picture, or the
        // selection would be a plain block (seen on 2026-12-17).
        let (w, h) = (40u32, 30u32);
        let mut base = Vec::new();
        for y in 0..30 {
            for x in 0..40 {
                base.extend([(x * 5) as u8, (y * 7) as u8, 90, 0xFF]);
            }
        }
        let shapes = [Anno { shape: Shape::Rect(r(12, 8, 20, 16)), color: COLORS[0] }];
        let accent = Rgba(0x3F, 0xC0, 0xF0, 0xFF);
        let out = painter::drawn(&painter::device(), (w, h), 1.0, (0, 0), Rgba(0, 0, 0, 0), |p| {
            if let Some(bmp) = p.bitmap_of(w, h, &base) {
                paint_marked(p, &bmp, r(0, 0, 40, 30), r(10, 5, 30, 20), &shapes, 1.0, accent);
            }
        });
        let at = |px: &[u8], x: usize, y: usize| -> [u8; 4] {
            let i = (y * 40 + x) * 4;
            [px[i], px[i + 1], px[i + 2], px[i + 3]]
        };
        assert_eq!(&at(&out, 15, 18)[..3], &at(&base, 15, 18)[..3], "the screen shows inside the selection");
        // The marks sit in the selection's own coordinates (here 10, 5 off).
        let reddish = |x: usize, y: usize| {
            let p = at(&out, x, y);
            p[2] > 140 && p[1] < 120
        };
        assert!((23..=25).any(|x| reddish(x, 14)), "the mark is on");
        let ring = at(&out, 9, 10);
        assert!(ring[0] > 150 && ring[1] > 140, "the edge is the accent (BGRA): {ring:?}");
    }

    #[test]
    fn the_mosaic_is_blocks_of_one_colour() {
        let (w, h) = (20usize, 10usize);
        let mut px = vec![0u8; w * h * 4];
        for (i, p) in px.chunks_exact_mut(4).enumerate() {
            p[0] = i as u8;
            p[3] = 0xFF;
        }
        pixelate(&mut px, w, h, r(3, 2, 14, 9));
        // The block's first pixel spread over it.
        let at = |x: usize, y: usize| px[(y * w + x) * 4];
        assert_eq!(at(3, 2), 3 + 2 * 20);
        assert_eq!(at(4, 2), at(3, 2));
        assert_eq!(at(10, 8), at(3, 2), "the same block");
        assert_eq!(at(15, 2), 15 + 2 * 20, "outside is untouched");
        assert_eq!(at(3, 1), 3 + 20, "above is untouched");
    }
}