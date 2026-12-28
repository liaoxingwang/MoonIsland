//! A one-line text field in the island: what is typed, and the keyboard,
//! which it takes when clicked and hands back when done.
//!
//! The caret can go anywhere in the text, so an earlier letter can be fixed
//! without deleting everything after it.

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VIRTUAL_KEY, VK_CONTROL, VK_DELETE, VK_END, VK_HOME, VK_LEFT, VK_RIGHT, VK_SHIFT};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, SetForegroundWindow};

use crate::layout::RectF;
use crate::ui::painter::{Painter, TextStyle};

pub const MAX_TEXT: usize = 64;
/// What Windows types for Ctrl+A.
const CTRL_A: char = '\u{1}';
/// What Windows types for Ctrl+Backspace and Ctrl+Z.
const CTRL_BACKSPACE: char = '\u{7f}';
const CTRL_Z: char = '\u{1a}';
const CARET_H: f32 = 14.0;
/// A key is held when its high bit is set.
fn held(k: VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(k.0 as i32) as u16 & 0x8000 != 0 }
}

/// The keyboard while something in the island is typed into.
#[derive(Default)]
pub struct Keyboard {
    active: bool,
    /// The window that had the keyboard before, and the island's own.
    prev: Option<isize>,
    own: isize,
}

impl Keyboard {
    pub fn active(&self) -> bool {
        self.active
    }

    /// Takes the keyboard for the island's window.
    pub fn focus(&mut self, hwnd: HWND) {
        if self.has_keyboard() {
            return;
        }
        self.active = true;
        self.own = hwnd.0 as isize;
        let prev = unsafe { GetForegroundWindow() };
        if prev != hwnd {
            self.prev = Some(prev.0 as isize);
        }
        unsafe {
            let _ = SetForegroundWindow(hwnd);
        }
    }

    /// Whether what is typed comes here: the user may have clicked into
    /// another window since.
    pub fn has_keyboard(&self) -> bool {
        self.active && unsafe { GetForegroundWindow() }.0 as isize == self.own
    }

    /// Done, with the keyboard about to go elsewhere by itself.
    pub fn let_go(&mut self) {
        self.active = false;
        self.prev = None;
    }

    /// Gives the keyboard back to the window that had it, unless the user
    /// has already moved on to another.
    pub fn release(&mut self) {
        let ours = self.has_keyboard();
        self.active = false;
        if let Some(h) = self.prev.take().filter(|_| ours) {
            unsafe {
                let _ = SetForegroundWindow(HWND(h as *mut _));
            }
        }
    }
}

#[derive(Default)]
pub struct Field {
    pub text: String,
    keys: Keyboard,
    /// Ctrl+A chose all of it: the next key replaces it (#39).
    selected: bool,
    /// Where the next character goes (a byte offset into `text`).
    caret: usize,
    /// Where a Shift+arrow selection began.
    anchor: Option<usize>,
    /// The text before the last change, for Ctrl+Z.
    undo: Option<(String, usize)>,
}

impl Field {
    /// Being typed into, for a picture: without a window.
    #[cfg(test)]
    pub fn typed(text: &str) -> Field {
        Field { text: text.into(), keys: Keyboard { active: true, ..Keyboard::default() }, caret: text.len(), ..Field::default() }
    }

    pub fn active(&self) -> bool {
        self.keys.active()
    }

    pub fn focus(&mut self, hwnd: HWND) {
        self.keys.focus(hwnd);
    }

    pub fn has_keyboard(&self) -> bool {
        self.keys.has_keyboard()
    }

    pub fn let_go(&mut self) {
        self.keys.let_go();
    }

    pub fn release(&mut self) {
        self.keys.release();
    }

    /// Where the caret is, kept on a whole character even when the caller
    /// changed `text` directly.
    fn clamp(&mut self) {
        self.caret = whole(&self.text, self.caret.min(self.text.len()));
        self.anchor = self.anchor.map(|a| whole(&self.text, a.min(self.text.len())));
    }

    /// The chosen part, if any.
    fn choice(&self) -> Option<(usize, usize)> {
        if self.selected {
            return Some((0, self.text.len()));
        }
        self.anchor.map(|a| (a.min(self.caret), a.max(self.caret))).filter(|(a, b)| a != b)
    }

    fn remember(&mut self) {
        self.undo = Some((self.text.clone(), self.caret));
    }

    /// Puts the caret at `at` (on a whole character), optionally selecting.
    fn go_to(&mut self, at: usize, select: bool) {
        self.caret = whole(&self.text, at.min(self.text.len()));
        self.selected = false;
        self.anchor = select.then_some(self.anchor.unwrap_or(self.caret));
        if !select {
            self.anchor = None;
        }
    }

    fn left(&mut self, word: bool) {
        self.go_to(if word { word_start(&self.text, self.caret) } else { before(&self.text, self.caret) }, held(VK_SHIFT));
    }

    fn right(&mut self, word: bool) {
        self.go_to(if word { word_end(&self.text, self.caret) } else { after(&self.text, self.caret) }, held(VK_SHIFT));
    }

    fn replace(&mut self, from: usize, to: usize, with: &str) {
        if from == to && with.is_empty() {
            return;
        }
        self.remember();
        self.text.replace_range(from..to, with);
        self.caret = from + with.len();
        self.anchor = None;
        self.selected = false;
        self.clamp();
    }

    pub fn type_char(&mut self, c: char) {
        self.clamp();
        if c == CTRL_A {
            self.selected = !self.text.is_empty();
            self.caret = self.text.len();
            self.anchor = Some(0);
            return;
        }
        if c == CTRL_Z {
            if let Some((text, caret)) = self.undo.take() {
                self.text = text;
                self.caret = caret;
                self.anchor = None;
                self.selected = false;
                self.clamp();
            }
            return;
        }
        if let Some((a, b)) = self.choice() {
            if c == '\u{8}' || c == CTRL_BACKSPACE || c.is_control() {
                self.replace(a, b, "");
            } else {
                let mut buf = [0u8; 4];
                self.replace(a, b, c.encode_utf8(&mut buf));
            }
            return;
        }
        match c {
            '\u{8}' => {
                let from = if held(VK_CONTROL) { word_start(&self.text, self.caret) } else { before(&self.text, self.caret) };
                self.replace(from, self.caret, "");
            }
            '\u{1b}' => {
                self.remember();
                self.text.clear();
                self.caret = 0;
                self.anchor = None;
                self.selected = false;
            }
            c if c.is_control() => {}
            _c if self.text.chars().count() >= MAX_TEXT => {}
            c => {
                let mut buf = [0u8; 4];
                self.replace(self.caret, self.caret, c.encode_utf8(&mut buf));
            }
        }
    }

    /// A key that moves the caret or deletes forward. `true`: the field used it.
    pub fn on_key(&mut self, key: VIRTUAL_KEY) -> bool {
        if !self.active() {
            return false;
        }
        self.clamp();
        let word = held(VK_CONTROL);
        match key {
            VK_LEFT => self.left(word),
            VK_RIGHT => self.right(word),
            VK_HOME => self.go_to(0, held(VK_SHIFT)),
            VK_END => self.go_to(self.text.len(), held(VK_SHIFT)),
            VK_DELETE => {
                if let Some((a, b)) = self.choice() {
                    self.replace(a, b, "");
                } else {
                    let to = if word { word_end(&self.text, self.caret) } else { after(&self.text, self.caret) };
                    self.replace(self.caret, to, "");
                }
            }
            _ => return false,
        }
        true
    }

    /// Whether Ctrl+A chose all of the text.
    pub fn all_selected(&self) -> bool {
        self.selected && !self.text.is_empty()
    }

    /// The text (or `hint` while empty and unused) in `r`, with a caret.
    pub fn draw(&self, p: &mut Painter, r: RectF, hint: &str, size: f32) {
        let hinting = self.text.is_empty() && !self.active();
        let (text, color) = if hinting { (hint, p.theme.subtext) } else { (self.text.as_str(), p.theme.text) };
        let st = TextStyle { size, color, ..TextStyle::default() };
        let tw = p.text_width(text, &st).ceil();
        // Too long while typing: the caret stays in view.
        let caret_w = p.text_width(&self.text[..self.caret.min(self.text.len())], &st).ceil();
        let over = if self.active() { (caret_w + 3.0 - r.w).max(0.0) } else { 0.0 };
        if self.active() {
            if let Some((a, b)) = self.choice() {
                let x = p.text_width(&self.text[..a], &st).ceil();
                let w = p.text_width(&self.text[a..b], &st).ceil();
                let c = p.theme.accent;
                p.round_rect(RectF { x: r.x + x - over, y: r.y + (r.h - CARET_H - 4.0) / 2.0, w, h: CARET_H + 4.0 }, 3.0, crate::config::Rgba(c.0, c.1, c.2, 0x70));
            }
        }
        if over > 0.0 {
            p.push_clip(r);
            p.text(text, RectF { x: r.x - over, w: tw + 2.0, ..r }, &st);
            p.pop_clip();
        } else {
            p.text(text, r, &st);
        }
        if self.active() {
            // A drawn caret, centred in the box (a typed "|" sits low).
            let x = (r.x + caret_w - over + 1.0).clamp(r.x, r.x + r.w - 2.0);
            let caret = RectF { x, y: r.y + (r.h - CARET_H) / 2.0, w: 1.5, h: CARET_H };
            let c = p.theme.text;
            p.round_rect(caret, 0.75, c);
        }
    }
}

/// Moves `at` back to the start of a whole character.
fn whole(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while at > 0 && !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}
fn before(text: &str, at: usize) -> usize {
    text[..at].char_indices().next_back().map_or(0, |(i, _)| i)
}
fn after(text: &str, at: usize) -> usize {
    text[at..].char_indices().nth(1).map_or(text.len(), |(i, _)| at + i)
}
fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}
fn word_start(text: &str, at: usize) -> usize {
    let chars: Vec<(usize, char)> = text[..at].char_indices().collect();
    let mut i = chars.len();
    while i > 0 && !is_word(chars[i - 1].1) {
        i -= 1;
    }
    while i > 0 && is_word(chars[i - 1].1) {
        i -= 1;
    }
    if i == 0 { 0 } else { chars[i].0 }
}
fn word_end(text: &str, at: usize) -> usize {
    let chars: Vec<(usize, char)> = text[at..].char_indices().collect();
    let mut i = 0;
    while i < chars.len() && !is_word(chars[i].1) {
        i += 1;
    }
    while i < chars.len() && is_word(chars[i].1) {
        i += 1;
    }
    if i >= chars.len() { text.len() } else { at + chars[i].0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_edits_at_the_caret_instead_of_only_at_the_end() {
        let mut f = Field::typed("hello");
        f.go_to(2, false);
        f.type_char('X');
        assert_eq!(f.text, "heXllo");
        f.type_char('\u{8}');
        assert_eq!(f.text, "hello");
        f.go_to(0, false);
        f.type_char('A');
        assert_eq!(f.text, "Ahello");
    }

    #[test]
    fn arrows_home_end_and_delete_move_or_take_from_there() {
        let mut f = Field::typed("abc def");
        f.on_key(VK_HOME);
        f.type_char('X');
        assert_eq!(f.text, "Xabc def");
        f.on_key(VK_END);
        f.type_char('!');
        assert_eq!(f.text, "Xabc def!");
        f.on_key(VK_HOME);
        f.on_key(VK_DELETE);
        assert_eq!(f.text, "abc def!");
        f.on_key(VK_END);
        f.on_key(VK_LEFT);
        f.type_char('z');
        assert_eq!(f.text, "abc defz!");
    }

    #[test]
    fn ctrl_a_replaces_and_ctrl_z_undoes() {
        let mut f = Field::typed("chrome");
        f.type_char(CTRL_A);
        assert!(f.all_selected());
        f.type_char('x');
        assert_eq!(f.text, "x");
        f.type_char(CTRL_Z);
        assert_eq!(f.text, "chrome");
    }

    #[test]
    fn ctrl_left_and_word_delete() {
        let mut f = Field::typed("one two three");
        f.on_key(VK_END);
        f.left(true);
        f.type_char('X');
        assert_eq!(f.text, "one two Xthree");
        f.on_key(VK_HOME);
        // Ctrl+Right from the start lands after the first word.
        f.right(true);
        f.type_char('Y');
        assert_eq!(f.text, "oneY two Xthree");
    }

    #[test]
    fn caret_stays_on_whole_characters_with_utf8() {
        let mut f = Field::typed("aé中");
        f.on_key(VK_LEFT);
        f.type_char('!');
        assert_eq!(f.text, "aé!中");
    }

    #[test]
    fn an_externally_changed_text_never_leaves_the_caret_outside() {
        let mut f = Field::typed("long text");
        f.text.clear();
        f.type_char('q');
        assert_eq!(f.text, "q");
    }
}
