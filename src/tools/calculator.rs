//! The calculator's keys and expression state, built on Search's evaluator.

use crate::search::calc::{eval, shown};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Key {
    Clear,
    Back,
    Percent,
    Divide,
    Seven,
    Eight,
    Nine,
    Multiply,
    Four,
    Five,
    Six,
    Minus,
    One,
    Two,
    Three,
    Plus,
    Zero,
    Dot,
    Equals,
}

impl Key {
    pub fn label(self) -> &'static str {
        match self {
            Key::Clear => "AC", Key::Back => "\u{2190}", Key::Percent => "%", Key::Divide => "\u{F7}",
            Key::Seven => "7", Key::Eight => "8", Key::Nine => "9", Key::Multiply => "\u{D7}",
            Key::Four => "4", Key::Five => "5", Key::Six => "6", Key::Minus => "\u{2212}",
            Key::One => "1", Key::Two => "2", Key::Three => "3", Key::Plus => "+",
            Key::Zero => "0", Key::Dot => ".", Key::Equals => "=",
        }
    }

    /// The expression character a key inserts, if any.
    fn text(self) -> Option<&'static str> {
        match self {
            Key::Zero => Some("0"), Key::One => Some("1"), Key::Two => Some("2"), Key::Three => Some("3"),
            Key::Four => Some("4"), Key::Five => Some("5"), Key::Six => Some("6"), Key::Seven => Some("7"),
            Key::Eight => Some("8"), Key::Nine => Some("9"), Key::Dot => Some("."),
            Key::Percent => Some("%"), Key::Divide => Some("/"), Key::Multiply => Some("*"),
            Key::Minus => Some("-"), Key::Plus => Some("+"),
            _ => None,
        }
    }
}

#[derive(Debug, Default)]
pub struct Calculator {
    expr: String,
    done: bool,
}

impl Calculator {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn expression(&self) -> &str {
        &self.expr
    }

    /// The live answer, or the last answer after `=`.
    pub fn result(&self) -> Option<String> {
        eval(&self.expr).map(shown)
    }

    pub fn press(&mut self, key: Key) {
        match key {
            Key::Clear => {
                self.expr.clear();
                self.done = false;
            }
            Key::Back => {
                self.expr.pop();
                self.done = false;
            }
            Key::Equals => {
                if let Some(v) = self.result() {
                    self.expr = v;
                    self.done = true;
                }
            }
            other => {
                if let Some(text) = other.text() {
                    // After `=`, an operator continues from the answer while a
                    // digit or decimal point starts a fresh expression.
                    let continues = self.done && matches!(other, Key::Plus | Key::Minus | Key::Multiply | Key::Divide | Key::Percent);
                    if self.done && !continues {
                        self.expr.clear();
                    }
                    self.done = false;
                    if self.expr.len() < 64 {
                        self.expr.push_str(text);
                    }
                }
            }
        }
    }

    /// A typed character, for when the island has the keyboard.
    pub fn type_char(&mut self, c: char) -> bool {
        let key = match c {
            '0' => Key::Zero, '1' => Key::One, '2' => Key::Two, '3' => Key::Three, '4' => Key::Four,
            '5' => Key::Five, '6' => Key::Six, '7' => Key::Seven, '8' => Key::Eight, '9' => Key::Nine,
            '.' => Key::Dot, '+' => Key::Plus, '-' | '\u{2212}' => Key::Minus,
            '*' | '×' | 'x' | 'X' => Key::Multiply, '/' | '\u{F7}' => Key::Divide,
            '%' => Key::Percent, '=' | '\r' | '\n' => Key::Equals,
            '\u{8}' => Key::Back,
            _ => return false,
        };
        self.press(key);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn works_out_a_sum_and_starts_fresh_after_equals() {
        let mut c = Calculator::new();
        for k in [Key::One, Key::Two, Key::Multiply, Key::Seven] { c.press(k); }
        assert_eq!(c.result().as_deref(), Some("84"));
        c.press(Key::Equals);
        assert_eq!(c.expression(), "84");
        c.press(Key::Plus);
        c.press(Key::Six);
        assert_eq!(c.result().as_deref(), Some("90"));
        c.press(Key::Equals);
        assert_eq!(c.expression(), "90");
    }

    #[test]
    fn every_key_has_a_label_the_ui_font_can_draw() {
        let keys = [
            Key::Clear, Key::Back, Key::Percent, Key::Divide, Key::Seven, Key::Eight, Key::Nine, Key::Multiply,
            Key::Four, Key::Five, Key::Six, Key::Minus, Key::One, Key::Two, Key::Three, Key::Plus, Key::Zero, Key::Dot, Key::Equals,
        ];
        for k in keys {
            let label = k.label();
            assert!(!label.is_empty(), "{k:?} has no label");
            // Private-use glyphs (Segoe Fluent Icons) are not in the text font
            // and showed up as empty boxes on the key.
            assert!(!label.chars().any(|c| ('\u{E000}'..='\u{F8FF}').contains(&c)), "{k:?} uses an icon glyph: {label:?}");
        }
    }

    #[test]
    fn clear_and_back_and_typing() {
        let mut c = Calculator::new();
        c.type_char('9');
        c.type_char('*');
        c.type_char('9');
        assert_eq!(c.result().as_deref(), Some("81"));
        c.press(Key::Back);
        assert_eq!(c.expression(), "9*");
        c.press(Key::Clear);
        assert_eq!(c.expression(), "");
        assert_eq!(c.result(), None);
    }
}
