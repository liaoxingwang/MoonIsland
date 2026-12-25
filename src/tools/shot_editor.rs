//! What the editor over a screenshot does: the tools, their shapes, undo,
//! the selection's handles, and where the toolbar goes. Pure decisions,
//! kept testable apart from the window that draws them.

use crate::config::Rgba;
use crate::layout::{RectF, RectI};

/// The colours a shape can be drawn in.
pub const COLORS: [Rgba; 6] = [
    Rgba(0xE8, 0x3B, 0x3B, 0xFF),
    Rgba(0xF2, 0xB0, 0x1F, 0xFF),
    Rgba(0x2E, 0xAD, 0x5B, 0xFF),
    Rgba(0x2F, 0x7F, 0xEA, 0xFF),
    Rgba(0xFF, 0xFF, 0xFF, 0xFF),
    Rgba(0x11, 0x11, 0x11, 0xFF),
];

pub const HIGHLIGHT_ALPHA: u8 = 0x80;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Rect = 0,
    Ellipse,
    Arrow,
    Pen,
    Highlight,
    Mosaic,
    Text,
}

pub const TOOLS: [Tool; 7] = [Tool::Rect, Tool::Ellipse, Tool::Arrow, Tool::Pen, Tool::Highlight, Tool::Mosaic, Tool::Text];

impl Tool {
    pub fn from_hotkey(ch: char) -> Option<Tool> {
        let i = ch.to_digit(10)? as usize;
        (1..=TOOLS.len()).contains(&i).then(|| TOOLS[i - 1])
    }
}

/// A drawn thing, in pixels of the selection.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Rect(RectI),
    Ellipse(RectI),
    Arrow { from: (i32, i32), to: (i32, i32) },
    /// A pen or highlighter line.
    Stroke { pts: Vec<(i32, i32)>, highlighter: bool },
    Mosaic(RectI),
    Text { at: (i32, i32), text: String, size: f32 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Anno {
    pub shape: Shape,
    pub color: Rgba,
}

/// The eight grips of a chosen area.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Handle {
    Nw,
    N,
    Ne,
    E,
    Se,
    S,
    Sw,
    W,
}

impl Handle {
    pub const ALL: [Handle; 8] = [Handle::Nw, Handle::N, Handle::Ne, Handle::E, Handle::Se, Handle::S, Handle::Sw, Handle::W];

    /// Where its grip sits on `sel`.
    pub fn spot(self, sel: RectI) -> (i32, i32) {
        let (l, t, r, b) = (sel.left, sel.top, sel.right, sel.bottom);
        let (cx, cy) = ((l + r) / 2, (t + b) / 2);
        match self {
            Handle::Nw => (l, t),
            Handle::N => (cx, t),
            Handle::Ne => (r, t),
            Handle::E => (r, cy),
            Handle::Se => (r, b),
            Handle::S => (cx, b),
            Handle::Sw => (l, b),
            Handle::W => (l, cy),
        }
    }

    /// The sel after dragging it to `to`; the other sides stay.
    pub fn resize(self, sel: RectI, to: (i32, i32)) -> RectI {
        const LEAST: i32 = 8;
        let (mut l, mut t, mut r, mut b) = (sel.left, sel.top, sel.right, sel.bottom);
        match self {
            Handle::Nw => (l, t) = (to.0.min(r - LEAST), to.1.min(b - LEAST)),
            Handle::N => t = to.1.min(b - LEAST),
            Handle::Ne => (r, t) = (to.0.max(l + LEAST), to.1.min(b - LEAST)),
            Handle::E => r = to.0.max(l + LEAST),
            Handle::Se => (r, b) = (to.0.max(l + LEAST), to.1.max(t + LEAST)),
            Handle::S => b = to.1.max(t + LEAST),
            Handle::Sw => (l, b) = (to.0.min(r - LEAST), to.1.max(t + LEAST)),
            Handle::W => l = to.0.min(r - LEAST),
        }
        RectI { left: l, top: t, right: r, bottom: b }
    }
}

/// The grip near `at`, if the pointer is on one.
pub fn handle_at(sel: RectI, at: (i32, i32), reach: i32) -> Option<Handle> {
    Handle::ALL.into_iter().find(|h| {
        let (x, y) = h.spot(sel);
        (x - at.0).abs() <= reach && (y - at.1).abs() <= reach
    })
}

/// A line being drawn now.
pub struct Drag {
    pub tool: Tool,
    pub start: (i32, i32),
    pub to: (i32, i32),
    pub pts: Vec<(i32, i32)>,
}

impl Drag {
    /// The shape it would make: not yet one if it is too small.
    pub fn shape(&self) -> Option<Shape> {
        let (w, h) = ((self.to.0 - self.start.0).abs(), (self.to.1 - self.start.1).abs());
        match self.tool {
            Tool::Rect | Tool::Ellipse if w >= 3 && h >= 3 => {
                let r = RectI { left: self.start.0.min(self.to.0), top: self.start.1.min(self.to.1), right: self.start.0.max(self.to.0) + 1, bottom: self.start.1.max(self.to.1) + 1 };
                Some(if self.tool == Tool::Rect { Shape::Rect(r) } else { Shape::Ellipse(r) })
            }
            Tool::Mosaic if w >= 3 && h >= 3 => Some(Shape::Mosaic(RectI {
                left: self.start.0.min(self.to.0),
                top: self.start.1.min(self.to.1),
                right: self.start.0.max(self.to.0) + 1,
                bottom: self.start.1.max(self.to.1) + 1,
            })),
            Tool::Arrow if (w * w + h * h) >= 64 => Some(Shape::Arrow { from: self.start, to: self.to }),
            Tool::Pen | Tool::Highlight if self.pts.len() >= 2 => {
                Some(Shape::Stroke { pts: self.pts.clone(), highlighter: self.tool == Tool::Highlight })
            }
            _ => None,
        }
    }
}

/// A text being typed.
pub struct TextDraft {
    pub at: (i32, i32),
    pub text: String,
    pub size: f32,
    /// What the IME shows while it composes; not part of the text yet.
    ime: Option<String>,
}

impl TextDraft {
    pub fn new(at: (i32, i32), size: f32) -> TextDraft {
        TextDraft { at, text: String::new(), size, ime: None }
    }

    pub fn type_char(&mut self, c: char) {
        match c {
            '\u{8}' => {
                self.text.pop();
            }
            c if !c.is_control() => self.text.push(c),
            _ => {}
        }
    }

    /// The IME's composing text, shown after what is typed.
    pub fn ime_show(&mut self, composing: &str) {
        self.ime = (!composing.is_empty()).then(|| composing.to_string());
    }

    /// The IME chose: the composing text becomes text.
    pub fn ime_commit(&mut self, done: &str) {
        self.ime = None;
        self.text.push_str(done);
    }

    pub fn ime_end(&mut self) {
        self.ime = None;
    }

    /// All of it as it shows, composing text included.
    pub fn shown(&self) -> String {
        let mut s = self.text.clone();
        if let Some(i) = &self.ime {
            s.push_str(i);
        }
        s
    }

    /// Ends it: the shape of the text typed (the composing part is dropped).
    pub fn take(&mut self) -> Option<Shape> {
        let text = std::mem::take(&mut self.text);
        (self.ime.take(), !text.is_empty()).1.then(|| Shape::Text { at: self.at, text, size: self.size })
    }
}

pub struct Editor {
    pub sel: RectI,
    pub tool: Tool,
    pub color: usize,
    pub shapes: Vec<Anno>,
    redo: Vec<Anno>,
    pub drag: Option<Drag>,
    pub text: Option<TextDraft>,
}

impl Editor {
    pub fn new(sel: RectI) -> Editor {
        Editor { sel, tool: Tool::Rect, color: 0, shapes: Vec::new(), redo: Vec::new(), drag: None, text: None }
    }

    pub fn colour(&self) -> Rgba {
        COLORS[self.color.min(COLORS.len() - 1)]
    }

    /// Starts the active tool at `at` (in the window's pixels; kept local to
    /// the selection).
    pub fn begin(&mut self, at: (i32, i32)) {
        let p = (at.0 - self.sel.left, at.1 - self.sel.top);
        self.drag = Some(Drag { tool: self.tool, start: p, to: p, pts: vec![p] });
    }

    /// Moves the line being drawn, in the same window pixels as `begin`.
    pub fn drag_to(&mut self, at: (i32, i32)) {
        let at = (at.0 - self.sel.left, at.1 - self.sel.top);
        if let Some(d) = &mut self.drag {
            d.to = at;
            if matches!(d.tool, Tool::Pen | Tool::Highlight) && d.pts.last() != Some(&at) {
                d.pts.push(at);
            }
        }
    }

    /// Ends the line: keeps it when it is big enough.
    pub fn finish(&mut self) -> bool {
        let Some(d) = self.drag.take() else { return false };
        let Some(shape) = d.shape() else { return false };
        self.push(Anno { shape, color: self.colour() });
        true
    }

    pub fn push(&mut self, a: Anno) {
        self.shapes.push(a);
        self.redo.clear();
    }

    pub fn undo(&mut self) -> bool {
        let Some(a) = self.shapes.pop() else { return false };
        self.redo.push(a);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(a) = self.redo.pop() else { return false };
        self.shapes.push(a);
        true
    }

    /// Ends the text being typed, if any.
    pub fn finish_text(&mut self) -> bool {
        let Some(d) = &mut self.text else { return false };
        let shape = d.take();
        self.text = None;
        if let Some(shape) = shape {
            self.push(Anno { shape, color: self.colour() });
            true
        } else {
            false
        }
    }
}

/// What a toolbar button does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Tool(Tool),
    Color(usize),
    Undo,
    Redo,
    Long,
    /// Pin this shot to the desktop.
    Pin,
    Done,
    Cancel,
}

pub struct Toolbar {
    pub rect: RectF,
    pub items: Vec<(RectF, Action)>,
}

const BTN: f32 = 36.0;
const GAP: f32 = 2.0;
const GROUP: f32 = 8.0;
const PAD: f32 = 6.0;
const DOT: f32 = 26.0;

fn put(items: &mut Vec<(f32, f32, Action)>, x: &mut f32, width: f32, gap_after: f32, action: Action) {
    items.push((*x, width, action));
    *x += width + gap_after;
}

/// The toolbar under the selection (or over it), clamped on the screen.
/// `s` is the monitor scale.
pub fn toolbar(sel: RectF, screen: RectF, s: f32) -> Toolbar {
    let (btn, gap, group, pad, dot) = (BTN * s, GAP * s, GROUP * s, PAD * s, DOT * s);
    let mut x = 0.0;
    let mut items: Vec<(f32, f32, Action)> = Vec::new();
    for t in TOOLS {
        put(&mut items, &mut x, btn, gap, Action::Tool(t));
    }
    x += group - gap;
    for i in 0..COLORS.len() {
        put(&mut items, &mut x, dot, gap, Action::Color(i));
    }
    x += group - gap;
    put(&mut items, &mut x, btn, gap, Action::Undo);
    put(&mut items, &mut x, btn, gap, Action::Redo);
    x += group - gap;
    put(&mut items, &mut x, btn, gap * 2.0, Action::Long);
    put(&mut items, &mut x, btn, gap, Action::Pin);
    put(&mut items, &mut x, btn, gap, Action::Done);
    put(&mut items, &mut x, btn, 0.0, Action::Cancel);
    let w = x + 2.0 * pad - gap;
    let h = btn + 2.0 * pad;
    let left = (sel.x + sel.w - w).min(screen.x + screen.w - w - group).max(screen.x + group);
    let below = sel.y + sel.h + group;
    let top = if below + h <= screen.y + screen.h - group { below } else { (sel.y - group - h).max(screen.y + group) };
    let rect = RectF { x: left, y: top, w, h };
    let items = items.into_iter().map(|(ix, iw, a)| (RectF { x: rect.x + pad + ix, y: rect.y + pad, w: iw, h: btn }, a)).collect();
    Toolbar { rect, items }
}

impl Toolbar {
    pub fn hit(&self, at: (f32, f32)) -> Option<Action> {
        self.items.iter().find(|(r, _)| at.0 >= r.x && at.0 <= r.x + r.w && at.1 >= r.y && at.1 <= r.y + r.h).map(|(_, a)| *a)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn r(l: i32, t: i32, rr: i32, b: i32) -> RectI {
        RectI { left: l, top: t, right: rr, bottom: b }
    }

    #[test]
    fn a_dragged_rectangle_is_kept_and_can_be_undone_and_redone() {
        let mut e = Editor::new(r(0, 0, 500, 400));
        e.begin((10, 10));
        e.drag_to((110, 60));
        assert!(e.finish());
        assert_eq!(e.shapes, [Anno { shape: Shape::Rect(r(10, 10, 111, 61)), color: COLORS[0] }]);
        assert!(e.undo());
        assert!(e.shapes.is_empty());
        assert!(e.redo());
        assert_eq!(e.shapes.len(), 1);
        // A new shape forgets the removed ones.
        assert!(e.undo());
        e.begin((0, 0));
        e.drag_to((50, 50));
        e.finish();
        assert!(!e.redo(), "the way back was cleared");
    }

    #[test]
    fn a_too_small_gesture_is_no_shape() {
        let mut e = Editor::new(r(0, 0, 500, 400));
        e.begin((10, 10));
        e.drag_to((12, 12));
        assert!(!e.finish());
        e.tool = Tool::Arrow;
        e.begin((10, 10));
        e.drag_to((14, 13));
        assert!(!e.finish(), "an arrow needs a length");
        e.begin((10, 10));
        e.drag_to((30, 30));
        assert!(e.finish());
    }

    #[test]
    fn the_pen_keeps_the_way_it_went() {
        let mut e = Editor::new(r(0, 0, 500, 400));
        e.tool = Tool::Pen;
        e.begin((1, 1));
        e.drag_to((5, 5));
        e.drag_to((9, 3));
        assert!(e.finish());
        assert_eq!(e.shapes[0].shape, Shape::Stroke { pts: vec![(1, 1), (5, 5), (9, 3)], highlighter: false });
    }

    #[test]
    fn a_drag_is_read_in_the_windows_pixels_all_the_way() {
        // Begin and drag_to speak the window's coordinates; the shape is
        // stored from the selection's corner (the 2026-12-17 slant).
        let mut e = Editor::new(r(100, 200, 300, 300));
        e.begin((150, 230));
        e.drag_to((200, 260));
        assert!(e.finish());
        assert_eq!(e.shapes[0].shape, Shape::Rect(r(50, 30, 101, 61)));
        e.tool = Tool::Arrow;
        e.begin((120, 220));
        e.drag_to((220, 220));
        assert!(e.finish());
        assert_eq!(e.shapes[1].shape, Shape::Arrow { from: (20, 20), to: (120, 20) });
    }

    #[test]
    fn handles_move_one_side_with_the_others_staying() {
        let sel = r(100, 100, 200, 200);
        assert_eq!(Handle::Nw.resize(sel, (120, 130)), r(120, 130, 200, 200));
        assert_eq!(Handle::W.resize(sel, (90, 150)), r(90, 100, 200, 200));
        assert_eq!(Handle::Se.resize(sel, (260, 260)), r(100, 100, 260, 260));
        assert_eq!(Handle::N.resize(sel, (150, 150)), r(100, 150, 200, 200));
        // Dragged past the other side: it stops at the least size.
        assert_eq!(Handle::E.resize(sel, (50, 150)), r(100, 100, 108, 200));
        assert_eq!(Handle::Nw.resize(sel, (250, 250)), r(192, 192, 200, 200));
    }

    #[test]
    fn a_grip_is_found_under_the_pointer() {
        let sel = r(100, 100, 200, 200);
        assert_eq!(handle_at(sel, (100, 100), 6), Some(Handle::Nw));
        assert_eq!(handle_at(sel, (198, 70), 6), None, "far above the edge");
        assert_eq!(handle_at(sel, (200, 150), 6), Some(Handle::E));
        assert_eq!(handle_at(sel, (150, 120), 6), None, "in the middle");
    }

    #[test]
    fn text_takes_typing_and_the_ime_around_it() {
        let mut d = TextDraft::new((10, 20), 16.0);
        d.type_char('a');
        d.type_char('b');
        d.type_char('b');
        d.type_char('\u{8}');
        d.type_char('\r');
        assert_eq!(d.text, "ab", "backspace takes one; control keys are not text");
        d.ime_show("nihao");
        assert_eq!(d.shown(), "abnihao");
        d.ime_commit("你好");
        assert_eq!(d.shown(), "ab你好");
        d.type_char('\u{8}');
        assert_eq!(d.text, "ab你");
        let shape = d.take().unwrap();
        assert!(matches!(shape, Shape::Text { text: _, .. }));
        if let Shape::Text { text, .. } = shape {
            assert_eq!(text, "ab你");
        }
    }

    #[test]
    fn the_toolbar_hangs_below_or_over_the_selection_and_stays_on_screen() {
        let screen = RectF { x: 0.0, y: 0.0, w: 1920.0, h: 1080.0 };
        let mid = RectF { x: 400.0, y: 300.0, w: 300.0, h: 200.0 };
        let tb = toolbar(mid, screen, 1.0);
        assert!(tb.rect.y > mid.y + mid.h, "room below: it goes below");
        assert!(tb.rect.x + tb.rect.w <= 1920.0 && tb.rect.x >= 0.0);
        let low = RectF { x: 400.0, y: 900.0, w: 300.0, h: 170.0 };
        let tb = toolbar(low, screen, 1.0);
        assert!(tb.rect.y + tb.rect.h < low.y, "no room below: it goes over");
        let wide = RectF { x: 0.0, y: 0.0, w: 1920.0, h: 300.0 };
        let tb = toolbar(wide, screen, 1.0);
        assert!(tb.rect.x >= 0.0 && tb.rect.x + tb.rect.w <= 1920.0, "clamped on the screen");
    }

    #[test]
    fn each_button_is_where_it_is_drawn() {
        let screen = RectF { x: 0.0, y: 0.0, w: 1920.0, h: 1080.0 };
        let tb = toolbar(RectF { x: 400.0, y: 300.0, w: 300.0, h: 200.0 }, screen, 1.0);
        assert_eq!(tb.items.len(), TOOLS.len() + COLORS.len() + 6, "tools, colours, undo, redo, long, pin, done, cancel");
        let at = |a: Action| tb.items.iter().find(|(_, x)| *x == a).map(|(r, _)| (r.x + r.w / 2.0, r.y + r.h / 2.0)).unwrap();
        assert_eq!(tb.hit(at(Action::Done)), Some(Action::Done));
        assert_eq!(tb.hit(at(Action::Color(4))), Some(Action::Color(4)));
        assert_eq!(tb.hit((tb.rect.x - 5.0, tb.rect.y - 5.0)), None);
        for &t in &TOOLS {
            assert_eq!(tb.hit(at(Action::Tool(t))), Some(Action::Tool(t)));
        }
    }
}