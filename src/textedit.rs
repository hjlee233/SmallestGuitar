//! A one-line text field with the keyboard and mouse handling people expect:
//! a caret that moves (arrows, Home/End, Ctrl+arrows by word), a selection
//! (Shift, mouse drag, double-click = word, triple-click = all), Ctrl+A/C/X/V
//! with the system clipboard, and Backspace/Delete/arrows that repeat while
//! held. Text arrives as characters (so an IME's composed Hangul works).
//!
//! The editing itself ([`Caret`]) is plain string logic, tested without a
//! window; [`TextEdit`] adds the input and the drawing for macroquad.

use macroquad::prelude::*;

/// Caret and selection in a string, as char indices.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Caret {
    pub cursor: usize,
    /// Other end of the selection (== cursor: none).
    pub anchor: usize,
}

fn byte_at(s: &str, ci: usize) -> usize {
    s.char_indices().nth(ci).map_or(s.len(), |(b, _)| b)
}

fn len(s: &str) -> usize {
    s.chars().count()
}

/// Where a word starts or ends: runs of letters/digits, else of other
/// non-space characters, else of spaces.
fn class(c: char) -> u8 {
    if c.is_whitespace() {
        0
    } else if c.is_alphanumeric() || c == '_' {
        1
    } else {
        2
    }
}

impl Caret {
    pub fn at(i: usize) -> Self {
        Self { cursor: i, anchor: i }
    }

    pub fn all(s: &str) -> Self {
        Self { cursor: len(s), anchor: 0 }
    }

    /// Selected range (low, high).
    pub fn range(&self) -> (usize, usize) {
        (self.cursor.min(self.anchor), self.cursor.max(self.anchor))
    }

    pub fn has_selection(&self) -> bool {
        self.cursor != self.anchor
    }

    pub fn selected<'a>(&self, s: &'a str) -> &'a str {
        let (a, b) = self.range();
        &s[byte_at(s, a)..byte_at(s, b)]
    }

    fn clamp(&mut self, s: &str) {
        let n = len(s);
        self.cursor = self.cursor.min(n);
        self.anchor = self.anchor.min(n);
    }

    /// Delete the selection; true if there was one.
    fn cut_selection(&mut self, s: &mut String) -> bool {
        if !self.has_selection() {
            return false;
        }
        let (a, b) = self.range();
        s.replace_range(byte_at(s, a)..byte_at(s, b), "");
        *self = Self::at(a);
        true
    }

    /// Type or paste `text` over the selection, keeping `s` within `max`
    /// chars (the rest of `text` is dropped). True if `s` changed.
    pub fn insert(&mut self, s: &mut String, text: &str, max: usize) -> bool {
        self.clamp(s);
        let text: String = text.chars().map(|c| if c == '\n' || c == '\t' { ' ' } else { c }).filter(|c| !c.is_control()).collect();
        let mut changed = self.cut_selection(s);
        let room = max.saturating_sub(len(s));
        let text: String = text.chars().take(room).collect();
        if !text.is_empty() {
            let b = byte_at(s, self.cursor);
            s.insert_str(b, &text);
            *self = Self::at(self.cursor + len(&text));
            changed = true;
        }
        changed
    }

    /// Start of the word before / end of the word after char `i`.
    pub fn word_left(s: &str, i: usize) -> usize {
        let cs: Vec<char> = s.chars().collect();
        let mut i = i.min(cs.len());
        while i > 0 && cs[i - 1].is_whitespace() {
            i -= 1;
        }
        if i > 0 {
            let k = class(cs[i - 1]);
            while i > 0 && class(cs[i - 1]) == k {
                i -= 1;
            }
        }
        i
    }

    pub fn word_right(s: &str, i: usize) -> usize {
        let cs: Vec<char> = s.chars().collect();
        let mut i = i.min(cs.len());
        if i < cs.len() {
            let k = class(cs[i]);
            while i < cs.len() && class(cs[i]) == k {
                i += 1;
            }
        }
        while i < cs.len() && cs[i].is_whitespace() {
            i += 1;
        }
        i
    }

    /// The word (or run of spaces) at char `i`, for a double-click.
    pub fn word_at(s: &str, i: usize) -> (usize, usize) {
        let cs: Vec<char> = s.chars().collect();
        if cs.is_empty() {
            return (0, 0);
        }
        let i = i.min(cs.len() - 1);
        let k = class(cs[i]);
        let (mut a, mut b) = (i, i + 1);
        while a > 0 && class(cs[a - 1]) == k {
            a -= 1;
        }
        while b < cs.len() && class(cs[b]) == k {
            b += 1;
        }
        (a, b)
    }

    pub fn backspace(&mut self, s: &mut String, word: bool) -> bool {
        self.clamp(s);
        if self.cut_selection(s) {
            return true;
        }
        if self.cursor == 0 {
            return false;
        }
        let from = if word { Self::word_left(s, self.cursor) } else { self.cursor - 1 };
        s.replace_range(byte_at(s, from)..byte_at(s, self.cursor), "");
        *self = Self::at(from);
        true
    }

    pub fn delete(&mut self, s: &mut String, word: bool) -> bool {
        self.clamp(s);
        if self.cut_selection(s) {
            return true;
        }
        if self.cursor >= len(s) {
            return false;
        }
        let to = if word { Self::word_right(s, self.cursor) } else { self.cursor + 1 };
        s.replace_range(byte_at(s, self.cursor)..byte_at(s, to), "");
        true
    }

    /// Move the caret to `i`; `extend` keeps the anchor (Shift).
    pub fn move_to(&mut self, i: usize, extend: bool) {
        self.cursor = i;
        if !extend {
            self.anchor = i;
        }
    }

    /// Left / right by a char or a word. Without Shift, a selection
    /// collapses to its edge first, as in a text box.
    pub fn step(&mut self, s: &str, right: bool, word: bool, extend: bool) {
        self.clamp(s);
        if self.has_selection() && !extend && !word {
            let (a, b) = self.range();
            *self = Self::at(if right { b } else { a });
            return;
        }
        let i = match (right, word) {
            (false, false) => self.cursor.saturating_sub(1),
            (true, false) => (self.cursor + 1).min(len(s)),
            (false, true) => Self::word_left(s, self.cursor),
            (true, true) => Self::word_right(s, self.cursor),
        };
        self.move_to(i, extend);
    }
}

/// Char index nearest to `x` pixels into `s` (`measure` gives a width).
pub fn index_at(s: &str, x: f32, measure: &dyn Fn(&str) -> f32) -> usize {
    let mut prev = 0.0;
    for (k, (b, c)) in s.char_indices().enumerate() {
        let w = measure(&s[..b + c.len_utf8()]);
        if x < (prev + w) / 2.0 {
            return k;
        }
        prev = w;
    }
    len(s)
}

/// First char shown so that the caret stays inside a field `w` wide,
/// moving as little as possible from `start`.
pub fn scroll_start(s: &str, start: usize, cursor: usize, w: f32, measure: &dyn Fn(&str) -> f32) -> usize {
    let mut start = start.min(cursor);
    let cb = byte_at(s, cursor);
    while start < cursor && measure(&s[byte_at(s, start)..cb]) > w {
        start += 1;
    }
    start
}

/// What happened to the text this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EditResult {
    pub changed: bool,
    /// Enter or Escape: stop editing.
    pub done: bool,
}

/// Held keys repeat after this long, then this often (seconds).
const REPEAT_DELAY: f64 = 0.42;
const REPEAT_EVERY: f64 = 0.033;
/// Clicks closer than this (seconds, pixels) count as a double/triple click.
const MULTI_CLICK: f64 = 0.4;
const MULTI_CLICK_PX: f32 = 6.0;

/// An editing session on one text field.
#[derive(Clone, Debug, Default)]
pub struct TextEdit {
    pub caret: Caret,
    /// First char shown (long text scrolls to keep the caret in view).
    start: usize,
    /// Key repeating while held, and when it fires next.
    repeat: Option<(KeyCode, f64)>,
    /// Last click: time, x, and how many in a row.
    click: (f64, f32, u32),
    dragging: bool,
    /// Last change or move, so the caret shows solid while working.
    active: f64,
}

/// The field: its box and the text's left inset.
#[derive(Clone, Copy, Debug)]
pub struct Field {
    pub rect: Rect,
    pub pad: f32,
}

impl Field {
    pub fn new(rect: Rect, pad: f32) -> Self {
        Self { rect, pad }
    }
    fn text_x(&self) -> f32 {
        self.rect.x + self.pad
    }
    fn width(&self) -> f32 {
        self.rect.w - 2.0 * self.pad
    }
}

fn ctrl_down() -> bool {
    is_key_down(KeyCode::LeftControl) || is_key_down(KeyCode::RightControl)
}

fn shift_down() -> bool {
    is_key_down(KeyCode::LeftShift) || is_key_down(KeyCode::RightShift)
}

impl TextEdit {
    /// Start editing `s`. A click at `x` puts the caret there (and counts
    /// toward a double-click); `None` selects it all, to type over.
    pub fn begin(s: &str, f: Field, x: Option<f32>, measure: &dyn Fn(&str) -> f32) -> Self {
        let now = get_time();
        let mut e = Self { active: now, ..Self::default() };
        match x {
            Some(x) => {
                e.caret = Caret::at(index_at(s, x - f.text_x(), measure));
                e.click = (now, x, 1);
                e.dragging = true;
            }
            None => e.caret = Caret::all(s),
        }
        e.start = scroll_start(s, 0, e.caret.cursor, f.width(), measure);
        e
    }

    /// True once per press, then again while held (after a delay).
    fn fires(&mut self, key: KeyCode, now: f64) -> bool {
        if is_key_pressed(key) {
            self.repeat = Some((key, now + REPEAT_DELAY));
            return true;
        }
        match self.repeat {
            Some((k, at)) if k == key && is_key_down(key) && now >= at => {
                self.repeat = Some((key, now + REPEAT_EVERY));
                true
            }
            _ => false,
        }
    }

    /// Keys and mouse for this frame; `max` = most chars allowed.
    pub fn update(&mut self, s: &mut String, max: usize, f: Field, measure: &dyn Fn(&str) -> f32) -> EditResult {
        let now = get_time();
        let mut r = EditResult::default();
        let before = self.caret;
        let (ctrl, shift) = (ctrl_down(), shift_down());
        self.caret.clamp(s);

        // ---- typed text (also an IME's composed characters) ----
        while let Some(c) = get_char_pressed() {
            if !ctrl && !c.is_control() {
                r.changed |= self.caret.insert(s, c.encode_utf8(&mut [0; 4]), max);
            }
        }
        // ---- shortcuts ----
        if ctrl {
            if is_key_pressed(KeyCode::A) {
                self.caret = Caret::all(s);
            }
            if (is_key_pressed(KeyCode::C) || is_key_pressed(KeyCode::Insert)) && self.caret.has_selection() {
                macroquad::miniquad::window::clipboard_set(self.caret.selected(s));
            }
            if is_key_pressed(KeyCode::X) && self.caret.has_selection() {
                macroquad::miniquad::window::clipboard_set(self.caret.selected(s));
                r.changed |= self.caret.backspace(s, false);
            }
            if is_key_pressed(KeyCode::V) {
                if let Some(text) = macroquad::miniquad::window::clipboard_get() {
                    r.changed |= self.caret.insert(s, &text, max);
                }
            }
        } else if shift && is_key_pressed(KeyCode::Insert) {
            if let Some(text) = macroquad::miniquad::window::clipboard_get() {
                r.changed |= self.caret.insert(s, &text, max);
            }
        }
        if self.fires(KeyCode::Backspace, now) {
            r.changed |= self.caret.backspace(s, ctrl);
        }
        if self.fires(KeyCode::Delete, now) {
            r.changed |= self.caret.delete(s, ctrl);
        }
        if self.fires(KeyCode::Left, now) {
            self.caret.step(s, false, ctrl, shift);
        }
        if self.fires(KeyCode::Right, now) {
            self.caret.step(s, true, ctrl, shift);
        }
        if is_key_pressed(KeyCode::Home) {
            self.caret.move_to(0, shift);
        }
        if is_key_pressed(KeyCode::End) {
            self.caret.move_to(len(s), shift);
        }
        if is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::KpEnter) || is_key_pressed(KeyCode::Escape) {
            r.done = true;
        }

        // ---- mouse: click, shift-click, drag, double / triple click ----
        let (mx, my) = mouse_position();
        let at = |x: f32, start: usize| {
            let shown = &s[byte_at(s, start)..];
            start + index_at(shown, x - f.text_x(), measure)
        };
        if is_mouse_button_pressed(MouseButton::Left) && f.rect.contains(vec2(mx, my)) {
            let i = at(mx, self.start);
            let (t, x, n) = self.click;
            let n = if now - t < MULTI_CLICK && (mx - x).abs() < MULTI_CLICK_PX { n + 1 } else { 1 };
            self.click = (now, mx, n);
            match n {
                1 => {
                    self.caret.move_to(i, shift);
                    self.dragging = true;
                }
                2 => {
                    let (a, b) = Caret::word_at(s, i);
                    self.caret = Caret { cursor: b, anchor: a };
                    self.dragging = false;
                }
                _ => {
                    self.caret = Caret::all(s);
                    self.dragging = false;
                }
            }
        } else if self.dragging && is_mouse_button_down(MouseButton::Left) {
            let i = at(mx, self.start);
            self.caret.move_to(i, true);
        } else {
            self.dragging = false;
        }

        self.caret.clamp(s);
        if r.changed || self.caret != before {
            self.active = now;
        }
        self.start = scroll_start(s, self.start, self.caret.cursor, f.width(), measure);
        r
    }

    /// Draw `s` as edited: the selection, the text from the scroll point
    /// (as wide as the field), and a blinking caret. `text(s, x, y)` draws
    /// at a baseline `y`; `size` is the font size, for the caret's height.
    pub fn draw(&self, s: &str, f: Field, y: f32, size: f32, measure: &dyn Fn(&str) -> f32, text: &dyn Fn(&str, f32, f32), select: Color, caret: Color) {
        let start = self.start.min(len(s));
        let shown = &s[byte_at(s, start)..];
        // as many chars as fit
        let mut end = len(shown);
        while end > 0 && measure(&shown[..byte_at(shown, end)]) > f.width() {
            end -= 1;
        }
        let shown = &shown[..byte_at(shown, end)];
        let x0 = f.text_x();
        let px = |i: usize| x0 + measure(&shown[..byte_at(shown, i.saturating_sub(start).min(end))]);
        let (a, b) = self.caret.range();
        if a != b {
            let (xa, xb) = (px(a.max(start)), px(b));
            if xb > xa {
                draw_rectangle(xa, y - size * 0.85, xb - xa, size * 1.1, select);
            }
        }
        text(shown, x0, y);
        let now = get_time();
        if now - self.active < 0.6 || (now * 2.0).fract() < 0.5 {
            let cx = px(self.caret.cursor) + 1.0;
            draw_line(cx, y - size * 0.85, cx, y + size * 0.25, 2.0, caret);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 10 px per char.
    fn m(s: &str) -> f32 {
        s.chars().count() as f32 * 10.0
    }

    #[test]
    fn typing_replaces_the_selection_and_keeps_the_limit() {
        let mut s = "세트 491".to_string();
        let mut c = Caret::all(&s);
        assert!(c.insert(&mut s, "팝 G", 32));
        assert_eq!(s, "팝 G");
        assert_eq!(c, Caret::at(3));
        c = Caret::at(1);
        assert!(c.insert(&mut s, "송\n가", 5));
        assert_eq!(s, "팝송  G", "a newline pastes as a space, the rest is cut at the limit");
        assert!(!c.insert(&mut s, "x", 5));
    }

    #[test]
    fn backspace_and_delete_by_char_word_or_selection() {
        let mut s = "Pop G set".to_string();
        let mut c = Caret::at(9);
        assert!(c.backspace(&mut s, false));
        assert_eq!(s, "Pop G se");
        assert!(c.backspace(&mut s, true));
        assert_eq!(s, "Pop G ");
        c = Caret::at(0);
        assert!(c.delete(&mut s, true));
        assert_eq!(s, "G ");
        c = Caret { cursor: 2, anchor: 0 };
        assert!(c.backspace(&mut s, false));
        assert_eq!((s.as_str(), c), ("", Caret::at(0)));
        assert!(!c.backspace(&mut s, false));
        assert!(!c.delete(&mut s, false));
    }

    #[test]
    fn caret_moves_and_selects() {
        let s = "x32010 (10)";
        let mut c = Caret::at(0);
        c.step(s, true, true, false);
        assert_eq!(c.cursor, 7, "a word and the space after it");
        c.step(s, true, false, true);
        c.step(s, true, false, true);
        assert_eq!(c.selected(s), "(1");
        c.step(s, false, false, false);
        assert_eq!(c, Caret::at(7), "an arrow collapses the selection to its edge");
        c.step(s, false, true, true);
        assert_eq!(c.selected(s), "x32010 ");
        assert_eq!(Caret::all(s).selected(s), s);
    }

    #[test]
    fn double_click_finds_the_word() {
        let s = "Dsus4 / 발라드 Am";
        assert_eq!(Caret::word_at(s, 2), (0, 5));
        assert_eq!(Caret::word_at(s, 9), (8, 11));
        assert_eq!(Caret::word_at(s, 6), (6, 7));
        assert_eq!(Caret::word_at(s, 99), (12, 14));
        assert_eq!(Caret::word_at("", 0), (0, 0));
    }

    #[test]
    fn clicks_land_between_chars_and_long_text_scrolls() {
        assert_eq!(index_at("abcd", 0.0, &m), 0);
        assert_eq!(index_at("abcd", 14.0, &m), 1);
        assert_eq!(index_at("abcd", 16.0, &m), 2);
        assert_eq!(index_at("abcd", 99.0, &m), 4);
        let s = "abcdefghij";
        assert_eq!(scroll_start(s, 0, 10, 50.0, &m), 5);
        assert_eq!(scroll_start(s, 5, 2, 50.0, &m), 2, "moving left scrolls back");
        assert_eq!(scroll_start(s, 3, 6, 50.0, &m), 3, "no scrolling while the caret is in view");
    }
}
