//! Chord set screens: the "Chord sets" tab of the F9 popup and the slot
//! strip on the main screen. Like the rhythm editor they draw through the
//! app's text functions and report what the user did; the app owns the
//! [`ChordBank`] and plays the chords.

use macroquad::prelude::*;

use super::chords::{Shape, shape_string};
use super::chordset::{ChordBank, ChordSet, ChordSlot, MAX_SLOTS, drop_target, guess_name, parse_shape};
use super::engine::{STRINGS, tab_row};
use super::rhythm::RhythmBank;
use super::rhythm_ui::{ACCENT, DIM, GOLD, STRING_NAMES, TAB_CHORDS, Ui, button, cycle_template_choice, draw_field_text, draw_popup, fit, mouse, popup_close, popup_panel, rtext, template_choice_label, text_box};
use crate::textedit::TextEdit;
use crate::i18n::Lang;
use crate::music::NOTE_NAMES;
use super::string::GUITAR_STRINGS;

pub struct CText {
    pub auto_set: &'static str,
    pub auto_help: [&'static str; 3],
    pub new_set: &'static str,
    pub from_scale: &'static str,
    pub duplicate: &'static str,
    pub delete: &'static str,
    pub reset: &'static str,
    pub reset_confirm: &'static str,
    pub set: &'static str,
    pub copy_suffix: &'static str,
    pub name: &'static str,
    pub chord: &'static str,
    pub shape: &'static str,
    pub guess: &'static str,
    pub rhythm: &'static str,
    pub keep_rhythm: &'static str,
    /// A chord without its own variation: the rhythm tab's.
    pub bank_variation: &'static str,
    pub play: &'static str,
    pub earlier: &'static str,
    pub later: &'static str,
    pub remove: &'static str,
    pub help: [&'static str; 3],
    pub slots: &'static str,
    pub next_set: &'static str,
    /// "Shift+9 previous": the slot strip's second hint.
    pub prev_set: &'static str,
}

pub const EN: CText = CText {
    auto_set: "Diatonic (auto)",
    auto_help: [
        "The chord keys play the chords of the scale (I-VII, 8 = 7th on/off), voiced for the capo.",
        "Pick a set of your own on the left, or make one: \"+ From scale\" starts from the scale's chords.",
        "{next} = next set while playing.",
    ],
    new_set: "+ New set",
    from_scale: "+ From scale",
    duplicate: "Duplicate",
    delete: "Delete",
    reset: "Restore defaults",
    reset_confirm: "Click again: restore",
    set: "Set",
    copy_suffix: " copy",
    name: "Name",
    chord: "Chord",
    shape: "Shape",
    guess: "Name it",
    rhythm: "Rhythm",
    keep_rhythm: "(keep the one playing)",
    bank_variation: "(the rhythm tab's)",
    play: "Play",
    earlier: "< Earlier",
    later: "Later >",
    remove: "Remove",
    help: [
        "Click a fret: a finger there (again: lift it).  The x/o column mutes or opens a string.  Right-click: mute.",
        "Or type the shape: x32010 (low E first, (10) above fret 9).  Frets count from the capo.",
        "A chord's rhythm: the auto rhythm switches to it with the chord.  Variation: what Shift + this chord's key plays.  {next} = next set.",
    ],
    slots: "chords",
    next_set: "next",
    prev_set: "previous set",
};

pub const KO: CText = CText {
    auto_set: "다이어토닉 (자동)",
    auto_help: [
        "코드 키가 스케일의 코드를 칩니다 (I~VII, 8 = 7화음 켬/끔). 운지는 카포에 맞춰 자동으로 고릅니다.",
        "왼쪽에서 내 코드 세트를 고르거나 새로 만드세요. \"+ 스케일에서\"는 지금 스케일의 코드로 시작합니다.",
        "연주 중 {next} = 다음 세트.",
    ],
    new_set: "+ 새 세트",
    from_scale: "+ 스케일에서",
    duplicate: "복제",
    delete: "삭제",
    reset: "기본값 복원",
    reset_confirm: "한 번 더: 복원",
    set: "세트",
    copy_suffix: " 복사본",
    name: "이름",
    chord: "코드",
    shape: "운지",
    guess: "이름 추정",
    rhythm: "리듬",
    keep_rhythm: "(지금 템플릿 유지)",
    bank_variation: "(리듬 탭의 변주)",
    play: "들어보기",
    earlier: "< 앞으로",
    later: "뒤로 >",
    remove: "빼기",
    help: [
        "프렛 클릭: 그 자리를 누름 (다시 클릭: 뗌).  x/o 칸: 현을 막거나 개방.  오른쪽 클릭: 막기.",
        "운지를 직접 입력해도 됩니다: x32010 (낮은 E부터, 9프렛 위는 (10)).  프렛은 카포부터 셉니다.",
        "코드별 리듬: 그 코드를 칠 때 자동 리듬이 그 템플릿으로 바뀝니다.  변주: Shift + 이 코드 키로 칠 패턴.  {next} = 다음 세트.",
    ],
    slots: "코드",
    next_set: "다음",
    prev_set: "이전 세트",
};

pub fn ctext(lang: Lang) -> &'static CText {
    match lang {
        Lang::En => &EN,
        Lang::Ko => &KO,
    }
}

/// Font size in the text fields.
const FIELD_SIZE: u16 = 19;

/// Frets the editor's fretboard shows.
const FRETS_SHOWN: u8 = 15;

/// A small chord diagram in `r`: strings across (high e on top, as in tab
/// and on the main screen's neck), "x"/"o" at the nut, a dot per fretted
/// string.
pub fn draw_shape_mini(ui: &Ui, r: Rect, shape: &Shape, c: Color) {
    let fretted: Vec<u8> = shape.iter().flatten().copied().filter(|f| *f > 0).collect();
    let (lo, hi) = (fretted.iter().copied().min().unwrap_or(1), fretted.iter().copied().max().unwrap_or(1));
    let start = if hi <= 4 { 1 } else { lo };
    let frets = 4.max(hi + 1 - start) as f32;
    let left = r.x + 12.0;
    let fw = (r.right() - left) / frets;
    let sh = r.h / STRINGS as f32;
    let line = Color::new(c.r, c.g, c.b, 0.35);
    for i in 0..STRINGS {
        let y = r.y + (tab_row(i) as f32 + 0.5) * sh;
        draw_line(left, y, r.right(), y, 1.0, line);
        match shape[i] {
            None => {
                let d = (sh * 0.32).min(3.5);
                let x = r.x + 5.0;
                draw_line(x - d, y - d, x + d, y + d, 1.5, Color::from_rgba(230, 120, 100, 255));
                draw_line(x - d, y + d, x + d, y - d, 1.5, Color::from_rgba(230, 120, 100, 255));
            }
            Some(0) => draw_circle_lines(r.x + 5.0, y, (sh * 0.32).min(3.5), 1.2, c),
            Some(f) => {
                let x = left + (f as f32 - start as f32 + 0.5) * fw;
                if x < r.right() {
                    draw_circle(x, y, (sh * 0.42).min(fw * 0.4).min(5.0), c);
                }
            }
        }
    }
    for k in 0..=frets as usize {
        let x = left + k as f32 * fw;
        let w = if k == 0 && start == 1 { 3.0 } else { 1.0 };
        draw_line(x, r.y + sh * 0.5, x, r.bottom() - sh * 0.5, w, line);
    }
    if start > 1 {
        (ui.text)(&start.to_string(), left - 2.0, r.bottom() + 11.0, 12.0, c);
    }
}

/// The playing set on the main screen: its name, then a chip per chord
/// with its key, name and shape; the chord playing is lit. `keys` as for
/// [`ChordSetEditor::draw`].
/// `playing`: the chord the strings hold; `next`: one waiting for the
/// rhythm's next beat or bar (outlined, pulsing).
pub fn draw_slot_strip(ui: &Ui, r: Rect, set: &ChordSet, playing: Option<usize>, next: Option<usize>, lang: Lang, keys: &[&str; MAX_SLOTS + 1]) {
    let tx = ctext(lang);
    let ink = Color::from_rgba(70, 46, 28, 255);
    let name = fit(ui, &set.name, 18, 150.0);
    let nw = (ui.text)(&name, r.x, r.y + 18.0, 18.0, ink);
    // L1 / R1: the next set, Shift for the one before
    let hint = format!("{} {} · Shift+{} {}", keys[MAX_SLOTS], tx.next_set, keys[MAX_SLOTS], tx.prev_set);
    let hw = (ui.text)(&hint, r.x, r.bottom() - 3.0, 13.0, Color::from_rgba(110, 80, 50, 255));
    let x0 = r.x + nw.max(hw) + 16.0;
    let gap = 6.0;
    let w = ((r.right() - x0 - gap * (MAX_SLOTS - 1) as f32) / MAX_SLOTS as f32).min(110.0);
    for (k, s) in set.slots.iter().enumerate() {
        let c = Rect::new(x0 + k as f32 * (w + gap), r.y, w, r.h);
        let on = playing == Some(k);
        let (bg, fg, sub) = if on {
            (ACCENT, Color::from_rgba(40, 24, 12, 255), Color::from_rgba(70, 40, 16, 255))
        } else {
            (Color::from_rgba(60, 40, 26, 215), WHITE, Color::from_rgba(200, 180, 150, 255))
        };
        draw_rectangle(c.x, c.y, c.w, c.h, bg);
        if on {
            draw_rectangle_lines(c.x - 1.0, c.y - 1.0, c.w + 2.0, c.h + 2.0, 2.0, Color::from_rgba(120, 60, 20, 255));
        }
        (ui.text)(keys[k], c.x + 5.0, c.y + 15.0, 13.0, if on { fg } else { GOLD });
        let kw = (ui.measure)(keys[k], 13) + 10.0;
        let shown = fit(ui, &s.name, 17, c.w - kw - 4.0);
        (ui.text)(&shown, c.x + kw, c.y + 18.0, 17.0, fg);
        let st = shape_string(&s.shape);
        let st = fit(ui, &st, 13, c.w - 8.0);
        (ui.text)(&st, c.x + 5.0, c.bottom() - 5.0, 13.0, sub);
        if s.template.is_some() {
            draw_circle(c.right() - 6.0, c.y + 6.0, 3.0, Color::from_rgba(150, 200, 255, 255));
        }
        if s.variation.is_some() {
            draw_circle(c.right() - 14.0, c.y + 6.0, 3.0, GOLD);
        }
        if next == Some(k) {
            let pulse = 0.55 + 0.45 * (get_time() as f32 * 9.0).sin();
            let col = Color::new(ACCENT.r, ACCENT.g, ACCENT.b, pulse);
            draw_rectangle_lines(c.x - 2.0, c.y - 2.0, c.w + 4.0, c.h + 4.0, 3.0, col);
        }
    }
}

// =========================================================================
// editor tab
// =========================================================================

#[derive(Clone, Copy, Debug, PartialEq)]
enum Field {
    SetName,
    SlotName,
    Shape,
}

/// What happened in the chord set tab this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ChordEdOutcome {
    pub closed: bool,
    /// The bank changed (save it, re-voice the chord playing).
    pub changed: bool,
    /// Play this slot of the set: make it the chord and strum it.
    pub play: Option<usize>,
    /// Make a new set from the scale's chords (the app voices them).
    pub from_scale: bool,
    /// A slot moved (from, to): the chord playing follows it.
    pub moved: Option<(usize, usize)>,
}

/// A chord card held by the mouse.
#[derive(Clone, Copy, Debug)]
struct Drag {
    from: usize,
    /// Where the press was, and where on the card.
    start: Vec2,
    grab: Vec2,
    /// Moved far enough to be a drag rather than a click.
    active: bool,
}

/// How far the mouse moves before a press on a card becomes a drag (px).
const DRAG_START: f32 = 6.0;

#[derive(Default)]
pub struct ChordSetEditor {
    editing: Option<Field>,
    /// The caret and selection in the field being edited.
    edit: TextEdit,
    /// The slot being edited.
    slot: usize,
    /// The shape as typed; applied whenever it reads as a shape.
    shape_text: String,
    scroll: usize,
    confirm_reset: bool,
    drag: Option<Drag>,
}

struct CsLayout {
    panel: Rect,
    close: Rect,
    list: Rect,
    row_h: f32,
    visible: usize,
    new_set: Rect,
    from_scale: Rect,
    dup: Rect,
    del: Rect,
    reset: Rect,
    x0: f32,
    right: f32,
    set_name: Rect,
    card_y: f32,
    card_w: f32,
    card_h: f32,
    slot_name: Rect,
    shape: Rect,
    guess: Rect,
    head_y: f32,
    board_top: f32,
    string_h: f32,
    mute_x: f32,
    frets_x: f32,
    fret_w: f32,
    tpl_prev: Rect,
    tpl_label: Rect,
    tpl_next: Rect,
    var_x: f32,
    var_prev: Rect,
    var_label: Rect,
    var_next: Rect,
    help_y: f32,
    play: Rect,
    earlier: Rect,
    later: Rect,
    remove: Rect,
}

impl CsLayout {
    fn card(&self, k: usize) -> Rect {
        Rect::new(self.x0 + k as f32 * (self.card_w + 8.0), self.card_y, self.card_w, self.card_h)
    }

    /// The gap between cards nearest to `x` (0 = before the first, `n` =
    /// after the last of `n` cards).
    fn gap_at(&self, x: f32, n: usize) -> usize {
        (0..n).filter(|&k| self.card(k).center().x < x).count()
    }

    /// x of the line marking gap `g`.
    fn gap_x(&self, g: usize) -> f32 {
        self.card(g).x - 4.0
    }

    fn board(&self) -> Rect {
        Rect::new(self.mute_x, self.board_top, self.frets_x + self.fret_w * FRETS_SHOWN as f32 - self.mute_x, self.string_h * STRINGS as f32)
    }
}

fn cs_layout() -> CsLayout {
    let panel = popup_panel();
    let close = popup_close(panel);
    let lx = panel.x + 16.0;
    let top = panel.y + 60.0;
    let (row_h, btn_h) = (30.0, 30.0);
    let list_h = (panel.h - 60.0 - 2.0 * (btn_h + 8.0) - 24.0).max(row_h * 3.0);
    let visible = (list_h / row_h).floor() as usize;
    let list = Rect::new(lx, top, 280.0, visible as f32 * row_h);
    let by = list.bottom() + 10.0;
    let new_set = Rect::new(lx, by, 136.0, btn_h);
    let from_scale = Rect::new(lx + 144.0, by, 136.0, btn_h);
    let by2 = by + btn_h + 8.0;
    let dup = Rect::new(lx, by2, 84.0, btn_h);
    let del = Rect::new(lx + 90.0, by2, 72.0, btn_h);
    let reset = Rect::new(lx + 168.0, by2, 112.0, btn_h);

    let x0 = list.right() + 26.0;
    let right = panel.right() - 18.0;
    let set_name = Rect::new(x0 + 60.0, top, 300.0, 32.0);
    let card_y = top + 46.0;
    let card_w = ((right - x0 - 7.0 * 8.0) / MAX_SLOTS as f32).min(112.0);
    let card_h = 100.0;
    let fy = card_y + card_h + 18.0;
    let slot_name = Rect::new(x0 + 60.0, fy, 190.0, 32.0);
    let shape = Rect::new(slot_name.right() + 74.0, fy, 190.0, 32.0);
    let guess = Rect::new(shape.right() + 12.0, fy, 120.0, 32.0);
    let head_y = fy + 60.0;
    let board_top = head_y + 8.0;
    let string_h = 28.0;
    let mute_x = x0 + 60.0;
    let frets_x = mute_x + 40.0;
    let fret_w = ((right - frets_x) / FRETS_SHOWN as f32).min(52.0);
    let ty = board_top + string_h * STRINGS as f32 + 16.0;
    let tpl_prev = Rect::new(x0 + 60.0, ty, 32.0, 32.0);
    let choice_w = ((right - x0 - 60.0 - 140.0 - 4.0 * 38.0) / 2.0 - 20.0).clamp(120.0, 260.0);
    let tpl_label = Rect::new(tpl_prev.right() + 6.0, ty, choice_w, 32.0);
    let tpl_next = Rect::new(tpl_label.right() + 6.0, ty, 32.0, 32.0);
    let var_x = tpl_next.right() + 24.0;
    let var_prev = Rect::new(var_x + 132.0, ty, 32.0, 32.0);
    let var_label = Rect::new(var_prev.right() + 6.0, ty, choice_w, 32.0);
    let var_next = Rect::new(var_label.right() + 6.0, ty, 32.0, 32.0);
    let help_y = ty + 60.0;
    let py = panel.bottom() - 48.0;
    let play = Rect::new(x0, py, 140.0, 34.0);
    let earlier = Rect::new(x0 + 160.0, py, 110.0, 34.0);
    let later = Rect::new(earlier.right() + 8.0, py, 110.0, 34.0);
    let remove = Rect::new(later.right() + 20.0, py, 90.0, 34.0);
    CsLayout {
        panel,
        close,
        list,
        row_h,
        visible,
        new_set,
        from_scale,
        dup,
        del,
        reset,
        x0,
        right,
        set_name,
        card_y,
        card_w,
        card_h,
        slot_name,
        shape,
        guess,
        head_y,
        board_top,
        string_h,
        mute_x,
        frets_x,
        fret_w,
        tpl_prev,
        tpl_label,
        tpl_next,
        var_x,
        var_prev,
        var_label,
        var_next,
        help_y,
        play,
        earlier,
        later,
        remove,
    }
}

/// Change a slot's shape; a name that was the old shape's guess follows.
fn set_shape(slot: &mut ChordSlot, shape: Shape) {
    if slot.name == guess_name(&slot.shape) || slot.name.is_empty() {
        slot.name = guess_name(&shape);
    }
    slot.shape = shape;
}

impl ChordSetEditor {
    /// True while typing (the app should not read its keys then).
    pub fn typing(&self) -> bool {
        self.editing.is_some()
    }

    /// Start on the slot playing, if any.
    pub fn at_slot(slot: Option<usize>) -> Self {
        Self { slot: slot.unwrap_or(0), ..Self::default() }
    }

    /// Start typing in `field` (holding `text`): a click at `x` puts the
    /// caret there, `None` selects it all.
    fn begin(&mut self, field: Field, text: &str, r: Rect, x: Option<f32>, measure: &dyn Fn(&str, u16) -> f32) {
        if self.editing != Some(field) {
            self.editing = Some(field);
            self.edit = TextEdit::begin(text, text_box(r), x, &|s| measure(s, FIELD_SIZE));
        }
    }

    fn stop_typing(&mut self, bank: &ChordBank) {
        self.editing = None;
        if let Some(s) = bank.current().and_then(|s| s.slots.get(self.slot)) {
            self.shape_text = shape_string(&s.shape);
        }
    }

    /// `measure(text, size)`: the app's text width.
    pub fn update(&mut self, bank: &mut ChordBank, rhythm: &RhythmBank, lang: Lang, measure: &dyn Fn(&str, u16) -> f32) -> ChordEdOutcome {
        let tx = ctext(lang);
        let mut o = ChordEdOutcome::default();
        let l = cs_layout();
        let m = mouse();
        if let Some(set) = bank.current() {
            self.slot = self.slot.min(set.slots.len().saturating_sub(1));
        }

        // ---- a chord card held by the mouse ----
        if let Some(mut d) = self.drag {
            if is_key_pressed(KeyCode::Escape) {
                self.drag = None;
                return o;
            }
            if is_mouse_button_down(MouseButton::Left) {
                d.active |= m.distance(d.start) > DRAG_START;
                self.drag = Some(d);
                if d.active {
                    return o;
                }
            } else {
                self.drag = None;
                if d.active {
                    // dropped near the cards: the gap under the mouse
                    let near = (l.card_y - 60.0..l.card_y + l.card_h + 60.0).contains(&m.y);
                    if let (true, Some(set)) = (near, bank.current_mut()) {
                        let to = drop_target(d.from, l.gap_at(m.x, set.slots.len()));
                        if set.move_slot(d.from, to) {
                            self.slot = to;
                            self.shape_text = shape_string(&set.slots[to].shape);
                            o.changed = true;
                            o.moved = Some((d.from, to));
                        }
                    }
                    return o;
                }
            }
        }

        // ---- typing ----
        if let Some(field) = self.editing {
            let slot = self.slot;
            let m19 = |s: &str| measure(s, FIELD_SIZE);
            let mut done = true;
            if let Some(set) = bank.current_mut() {
                match field {
                    Field::SetName => {
                        let r = self.edit.update(&mut set.name, 32, text_box(l.set_name), &m19);
                        (o.changed, done) = (r.changed, r.done);
                    }
                    Field::SlotName => {
                        if let Some(s) = set.slots.get_mut(slot) {
                            let r = self.edit.update(&mut s.name, 16, text_box(l.slot_name), &m19);
                            (o.changed, done) = (r.changed, r.done);
                        }
                    }
                    Field::Shape => {
                        let r = self.edit.update(&mut self.shape_text, 30, text_box(l.shape), &m19);
                        done = r.done;
                        if let (true, Some(shape), Some(s)) = (r.changed, parse_shape(&self.shape_text), set.slots.get_mut(slot)) {
                            if shape != s.shape {
                                set_shape(s, shape);
                                o.changed = true;
                            }
                        }
                    }
                }
            }
            if done {
                self.stop_typing(bank);
                return o;
            }
        } else if is_key_pressed(KeyCode::Escape) {
            o.closed = true;
            return o;
        }

        // ---- list scrolling ----
        let rows = bank.sets.len() + 1;
        let wheel = mouse_wheel().1;
        if wheel != 0.0 && l.list.contains(m) {
            if wheel > 0.0 {
                self.scroll = self.scroll.saturating_sub(1);
            } else {
                self.scroll += 1;
            }
        }
        self.scroll = self.scroll.min(rows.saturating_sub(l.visible));

        let left = is_mouse_button_pressed(MouseButton::Left);
        let right = is_mouse_button_pressed(MouseButton::Right);
        if !left && !right {
            return o;
        }
        if left {
            let field_rect = match self.editing {
                Some(Field::SetName) => l.set_name,
                Some(Field::SlotName) => l.slot_name,
                Some(Field::Shape) => l.shape,
                None => Rect::default(),
            };
            if self.editing.is_some() && !field_rect.contains(m) {
                self.stop_typing(bank);
            }
            if !l.reset.contains(m) {
                self.confirm_reset = false;
            }
            if l.close.contains(m) || !l.panel.contains(m) {
                o.closed = true;
                return o;
            }
            if l.list.contains(m) {
                let i = self.scroll + ((m.y - l.list.y) / l.row_h) as usize;
                if i < rows {
                    bank.selected = i.checked_sub(1);
                    self.slot = 0;
                    self.stop_typing(bank);
                    o.changed = true;
                }
                return o;
            }
            if l.new_set.contains(m) {
                let shape = parse_shape("x32010").unwrap_or([Some(0); STRINGS]);
                bank.sets.push(ChordSet { name: format!("{} {}", tx.set, bank.sets.len() + 1), slots: vec![ChordSlot::new(shape)] });
                bank.selected = Some(bank.sets.len() - 1);
                self.slot = 0;
                self.scroll = bank.sets.len().saturating_sub(l.visible.saturating_sub(1));
                let name = bank.sets[bank.sets.len() - 1].name.clone();
                self.begin(Field::SetName, &name, l.set_name, None, measure);
                o.changed = true;
                return o;
            }
            if l.from_scale.contains(m) {
                o.from_scale = true;
                self.slot = 0;
                return o;
            }
            if l.dup.contains(m) {
                if let (Some(i), Some(set)) = (bank.selected, bank.current().cloned()) {
                    let mut copy = set;
                    copy.name.push_str(tx.copy_suffix);
                    bank.sets.insert(i + 1, copy);
                    bank.selected = Some(i + 1);
                    o.changed = true;
                }
                return o;
            }
            if l.del.contains(m) {
                if let Some(i) = bank.selected {
                    bank.sets.remove(i);
                    bank.selected = if bank.sets.is_empty() { None } else { Some(i.min(bank.sets.len() - 1)) };
                    self.slot = 0;
                    o.changed = true;
                }
                return o;
            }
            if l.reset.contains(m) {
                if self.confirm_reset {
                    *bank = ChordBank::defaults(lang);
                    self.scroll = 0;
                    self.slot = 0;
                    self.confirm_reset = false;
                    o.changed = true;
                } else {
                    self.confirm_reset = true;
                }
                return o;
            }
        }
        let slot = self.slot;
        let Some(set) = bank.current_mut() else { return o };
        let n = set.slots.len();
        if left {
            if l.set_name.contains(m) {
                let name = set.name.clone();
                self.begin(Field::SetName, &name, l.set_name, Some(m.x), measure);
                return o;
            }
            for k in 0..=n.min(MAX_SLOTS - 1) {
                if !l.card(k).contains(m) {
                    continue;
                }
                if k == n {
                    // "+": a copy of the chord being edited, to change
                    let copy = set.slots[slot].clone();
                    set.slots.push(copy);
                    o.changed = true;
                } else {
                    // pick it up: a drag moves it, a click just selects it
                    let r = l.card(k);
                    self.drag = Some(Drag { from: k, start: m, grab: m - vec2(r.x, r.y), active: false });
                }
                self.slot = k;
                self.shape_text = shape_string(&set.slots[k].shape);
                return o;
            }
            let s = &mut set.slots[slot];
            if l.slot_name.contains(m) {
                let name = s.name.clone();
                self.begin(Field::SlotName, &name, l.slot_name, Some(m.x), measure);
                return o;
            }
            if l.shape.contains(m) {
                if self.editing != Some(Field::Shape) {
                    self.shape_text = shape_string(&s.shape);
                    let text = self.shape_text.clone();
                    self.begin(Field::Shape, &text, l.shape, Some(m.x), measure);
                }
                return o;
            }
            if l.guess.contains(m) {
                s.name = guess_name(&s.shape);
                o.changed = true;
                return o;
            }
            if l.tpl_prev.contains(m) || l.tpl_next.contains(m) || l.tpl_label.contains(m) {
                let d = if l.tpl_prev.contains(m) { -1 } else { 1 };
                s.template = cycle_template_choice(s.template.as_deref(), rhythm, d);
                o.changed = true;
                return o;
            }
            if l.var_prev.contains(m) || l.var_next.contains(m) || l.var_label.contains(m) {
                let d = if l.var_prev.contains(m) { -1 } else { 1 };
                s.variation = cycle_template_choice(s.variation.as_deref(), rhythm, d);
                o.changed = true;
                return o;
            }
            if l.play.contains(m) {
                o.play = Some(slot);
                return o;
            }
            if l.earlier.contains(m) && slot > 0 {
                set.slots.swap(slot, slot - 1);
                self.slot -= 1;
                o.changed = true;
                o.moved = Some((slot, slot - 1));
                return o;
            }
            if l.later.contains(m) && slot + 1 < n {
                set.slots.swap(slot, slot + 1);
                self.slot += 1;
                o.changed = true;
                o.moved = Some((slot, slot + 1));
                return o;
            }
            if l.remove.contains(m) && n > 1 {
                set.slots.remove(slot);
                self.slot = slot.min(n - 2);
                o.changed = true;
                return o;
            }
        }
        // ---- the fretboard ----
        let b = l.board();
        if b.contains(m) {
            let i = tab_row((((m.y - b.y) / l.string_h) as usize).min(STRINGS - 1));
            let s = &mut set.slots[slot];
            let mut shape = s.shape;
            if right {
                shape[i] = None;
            } else if m.x < l.frets_x {
                shape[i] = if shape[i].is_none() { Some(0) } else { None };
            } else {
                let f = 1 + ((m.x - l.frets_x) / l.fret_w) as u8;
                shape[i] = if shape[i] == Some(f) { Some(0) } else { Some(f) };
            }
            if shape != s.shape {
                set_shape(s, shape);
                self.shape_text = shape_string(&shape);
                o.changed = true;
            }
        }
        o
    }

    /// `keys`: the chord keys' labels for slots 1-8, then "next set".
    pub fn draw(&self, bank: &ChordBank, rhythm: &RhythmBank, lang: Lang, ui: &Ui, keys: &[&str; MAX_SLOTS + 1]) {
        let tx = ctext(lang);
        let l = cs_layout();
        let m = mouse();
        draw_popup(ui, lang, TAB_CHORDS);
        let next_key = keys[MAX_SLOTS];
        let fill = |s: &str| s.replace("{next}", next_key);

        // ---- list: the automatic set, then the player's ----
        draw_rectangle(l.list.x, l.list.y, l.list.w, l.list.h, Color::from_rgba(22, 19, 17, 255));
        let rows = bank.sets.len() + 1;
        for k in (self.scroll..rows).take(l.visible) {
            let y = l.list.y + (k - self.scroll) as f32 * l.row_h;
            let r = Rect::new(l.list.x, y, l.list.w, l.row_h);
            if k == bank.selected.map_or(0, |i| i + 1) {
                draw_rectangle(r.x, r.y, r.w, r.h, Color::from_rgba(120, 76, 34, 255));
            } else if r.contains(m) {
                draw_rectangle(r.x, r.y, r.w, r.h, Color::from_rgba(56, 50, 44, 255));
            }
            let (name, count, col) = match k.checked_sub(1).and_then(|i| bank.sets.get(i)) {
                Some(set) => (set.name.as_str(), format!("{} {}", set.slots.len(), tx.slots), WHITE),
                None => (tx.auto_set, String::new(), Color::from_rgba(190, 210, 235, 255)),
            };
            let cw = (ui.measure)(&count, 14);
            let shown = fit(ui, name, 17, r.w - 24.0 - cw - 10.0);
            (ui.text)(&shown, r.x + 12.0, y + 21.0, 17.0, col);
            (ui.text)(&count, r.right() - cw - 8.0, y + 20.0, 14.0, Color::from_rgba(190, 175, 155, 255));
        }
        if rows > l.visible {
            let frac = l.visible as f32 / rows as f32;
            let off = self.scroll as f32 / rows as f32;
            draw_rectangle(l.list.right() - 4.0, l.list.y + off * l.list.h, 3.0, frac * l.list.h, DIM);
        }
        let own = bank.current().is_some();
        button(ui, l.new_set, tx.new_set, false, true, 16.0);
        button(ui, l.from_scale, tx.from_scale, false, true, 16.0);
        button(ui, l.dup, tx.duplicate, false, own, 16.0);
        button(ui, l.del, tx.delete, false, own, 16.0);
        button(ui, l.reset, if self.confirm_reset { tx.reset_confirm } else { tx.reset }, self.confirm_reset, true, 15.0);

        let Some(set) = bank.current() else {
            for (k, line) in tx.auto_help.iter().enumerate() {
                (ui.text)(&fill(line), l.x0, l.list.y + 24.0 + k as f32 * 28.0, 17.0, Color::from_rgba(200, 188, 170, 255));
            }
            return;
        };
        let slot = self.slot.min(set.slots.len().saturating_sub(1));
        let field = |r: Rect, label: &str, text: &str, on: bool, bad: bool| {
            (ui.text)(label, r.x - 60.0, r.y + 22.0, 17.0, GRAY);
            draw_rectangle(r.x, r.y, r.w, r.h, Color::from_rgba(16, 14, 12, 255));
            let edge = if bad {
                Color::from_rgba(230, 90, 80, 255)
            } else if on {
                ACCENT
            } else {
                DIM
            };
            draw_rectangle_lines(r.x, r.y, r.w, r.h, 1.5, edge);
            draw_field_text(ui, r, text, FIELD_SIZE as f32, on.then_some(&self.edit));
        };
        field(l.set_name, tx.name, &set.name, self.editing == Some(Field::SetName), false);

        // ---- slot cards ----
        let card = |r: Rect, key: &str, s: &ChordSlot, sel: bool, hot: bool| {
            let bg = if sel {
                Color::from_rgba(70, 52, 34, 255)
            } else if hot {
                Color::from_rgba(48, 43, 38, 255)
            } else {
                Color::from_rgba(24, 21, 19, 255)
            };
            draw_rectangle(r.x, r.y, r.w, r.h, bg);
            draw_rectangle_lines(r.x, r.y, r.w, r.h, if sel { 2.0 } else { 1.0 }, if sel { ACCENT } else { Color::from_rgba(255, 255, 255, 36) });
            (ui.text)(key, r.x + 6.0, r.y + 17.0, 14.0, GOLD);
            let kw = (ui.measure)(key, 14) + 12.0;
            let name = fit(ui, &s.name, 17, r.w - kw - 8.0);
            (ui.text)(&name, r.x + kw, r.y + 18.0, 17.0, WHITE);
            if s.template.is_some() {
                draw_circle(r.right() - 8.0, r.y + 8.0, 3.5, Color::from_rgba(150, 200, 255, 255));
            }
            if s.variation.is_some() {
                draw_circle(r.right() - 17.0, r.y + 8.0, 3.5, GOLD);
            }
            draw_shape_mini(ui, Rect::new(r.x + 8.0, r.y + 28.0, r.w - 16.0, 42.0), &s.shape, Color::from_rgba(235, 225, 205, 255));
            let st = shape_string(&s.shape);
            let sw = (ui.measure)(&st, 14);
            (ui.text)(&st, r.x + (r.w - sw) / 2.0, r.bottom() - 8.0, 14.0, Color::from_rgba(190, 175, 155, 255));
        };
        let n = set.slots.len();
        let drag = self.drag.filter(|d| d.active && d.from < n);
        for (k, s) in set.slots.iter().enumerate() {
            let r = l.card(k);
            if drag.is_some_and(|d| d.from == k) {
                // the empty place it was lifted from
                draw_rectangle_lines(r.x + 2.0, r.y + 2.0, r.w - 4.0, r.h - 4.0, 1.5, Color::from_rgba(255, 255, 255, 50));
                continue;
            }
            card(r, keys[k], s, k == slot && drag.is_none(), drag.is_none() && r.contains(m));
        }
        if n < MAX_SLOTS && drag.is_none() {
            let r = l.card(n);
            button(ui, r, "+", false, true, 30.0);
        }
        if let Some(d) = drag {
            // where it would land, then the card itself under the mouse
            let near = (l.card_y - 60.0..l.card_y + l.card_h + 60.0).contains(&m.y);
            let gap = l.gap_at(m.x, n);
            let to = drop_target(d.from, gap);
            if near && to != d.from {
                let x = l.gap_x(gap);
                draw_rectangle(x - 2.0, l.card_y - 6.0, 4.0, l.card_h + 12.0, ACCENT);
                draw_triangle(vec2(x - 7.0, l.card_y - 12.0), vec2(x + 7.0, l.card_y - 12.0), vec2(x, l.card_y - 4.0), ACCENT);
            }
        }

        // ---- the chord being edited ----
        let Some(s) = set.slots.get(slot) else { return };
        let typing_shape = self.editing == Some(Field::Shape);
        field(l.slot_name, tx.chord, &s.name, self.editing == Some(Field::SlotName), false);
        let shape_text = if typing_shape { self.shape_text.clone() } else { shape_string(&s.shape) };
        field(l.shape, tx.shape, &shape_text, typing_shape, typing_shape && parse_shape(&self.shape_text).is_none());
        button(ui, l.guess, tx.guess, false, s.name != guess_name(&s.shape), 16.0);

        // fret numbers
        for f in 1..=FRETS_SHOWN {
            let x = l.frets_x + (f as f32 - 0.5) * l.fret_w;
            let lab = f.to_string();
            let w = (ui.measure)(&lab, 14);
            let col = if [3, 5, 7, 9, 12, 15].contains(&f) { WHITE } else { DIM };
            (ui.text)(&lab, x - w / 2.0, l.head_y, 14.0, col);
        }
        let b = l.board();
        draw_rectangle(l.frets_x, b.y, b.right() - l.frets_x, b.h, Color::from_rgba(52, 34, 26, 255));
        draw_rectangle(l.mute_x, b.y, l.frets_x - l.mute_x, b.h, Color::from_rgba(20, 17, 15, 255));
        for f in 1..=FRETS_SHOWN {
            let x = l.frets_x + f as f32 * l.fret_w;
            draw_line(x, b.y, x, b.bottom(), 2.0, Color::from_rgba(170, 170, 165, 200));
        }
        draw_rectangle(l.frets_x - 4.0, b.y, 5.0, b.h, Color::from_rgba(235, 228, 210, 255));
        for i in 0..STRINGS {
            let y = b.y + (tab_row(i) as f32 + 0.5) * l.string_h;
            let label = format!("{}  ({})", STRING_NAMES[i], STRINGS - i);
            (ui.text)(&label, l.x0, y + 6.0, 16.0, GRAY);
            let row = Rect::new(b.x, y - l.string_h / 2.0, b.w, l.string_h);
            if row.contains(m) {
                let cell = if m.x < l.frets_x {
                    Rect::new(l.mute_x, row.y, l.frets_x - l.mute_x, row.h)
                } else {
                    let f = ((m.x - l.frets_x) / l.fret_w).floor();
                    Rect::new(l.frets_x + f * l.fret_w, row.y, l.fret_w, row.h)
                };
                draw_rectangle(cell.x + 1.0, cell.y + 1.0, cell.w - 2.0, cell.h - 2.0, Color::from_rgba(255, 255, 255, 26));
            }
            let thick = 1.0 + (STRINGS - 1 - i) as f32 * 0.35;
            let sounding = s.shape[i].is_some();
            let sc = if sounding { Color::from_rgba(215, 205, 185, 255) } else { Color::from_rgba(120, 110, 100, 200) };
            draw_line(l.frets_x, y, b.right(), y, thick, sc);
            let mx = l.mute_x + (l.frets_x - l.mute_x) / 2.0 - 2.0;
            match s.shape[i] {
                None => {
                    let d = 6.0;
                    let c = Color::from_rgba(240, 120, 100, 255);
                    draw_line(mx - d, y - d, mx + d, y + d, 2.5, c);
                    draw_line(mx - d, y + d, mx + d, y - d, 2.5, c);
                }
                Some(0) => draw_circle_lines(mx, y, 7.0, 2.0, WHITE),
                Some(f) => {
                    if f <= FRETS_SHOWN {
                        // the note under the finger (as the shape is written, without the capo)
                        let x = l.frets_x + (f as f32 - 0.5) * l.fret_w;
                        draw_circle(x, y, (l.string_h * 0.46).min(l.fret_w * 0.46), ACCENT);
                        let name = NOTE_NAMES[(GUITAR_STRINGS[i].open_midi + f as i32).rem_euclid(12) as usize];
                        let size = if name.len() > 1 { 13.0 } else { 15.0 };
                        let w = (ui.measure)(name, size as u16);
                        (ui.text)(name, x - w / 2.0, y + size * 0.36, size, Color::from_rgba(40, 28, 14, 255));
                    }
                }
            }
        }

        // ---- rhythm template ----
        (ui.text)(tx.rhythm, l.x0, l.tpl_prev.y + 22.0, 17.0, GRAY);
        button(ui, l.tpl_prev, "<", false, true, 20.0);
        button(ui, l.tpl_next, ">", false, true, 20.0);
        let label = template_choice_label(s.template.as_deref(), rhythm, tx.keep_rhythm);
        button(ui, l.tpl_label, &fit(ui, &label, 17, l.tpl_label.w - 16.0), s.template.is_some(), true, 17.0);
        // its variation (Shift + its key); none = the rhythm tab's
        let rt = rtext(lang);
        (ui.text)(rt.variation, l.var_x, l.var_prev.y + 22.0, 17.0, GRAY);
        button(ui, l.var_prev, "<", false, true, 20.0);
        button(ui, l.var_next, ">", false, true, 20.0);
        let label = template_choice_label(s.variation.as_deref(), rhythm, tx.bank_variation);
        button(ui, l.var_label, &fit(ui, &label, 17, l.var_label.w - 16.0), s.variation.is_some(), true, 17.0);

        for (k, line) in tx.help.iter().enumerate() {
            (ui.text)(&fill(line), l.x0, l.help_y + k as f32 * 22.0, 15.0, Color::from_rgba(200, 188, 170, 255));
        }

        // ---- play, order ----
        button(ui, l.play, "", false, true, 18.0);
        let ic = vec2(l.play.x + 22.0, l.play.y + l.play.h / 2.0);
        draw_triangle(vec2(ic.x - 6.0, ic.y - 8.0), vec2(ic.x - 6.0, ic.y + 8.0), vec2(ic.x + 8.0, ic.y), WHITE);
        (ui.text)(tx.play, l.play.x + 40.0, l.play.y + 23.0, 18.0, WHITE);
        button(ui, l.earlier, tx.earlier, false, slot > 0, 16.0);
        button(ui, l.later, tx.later, false, slot + 1 < set.slots.len(), 16.0);
        button(ui, l.remove, tx.remove, false, set.slots.len() > 1, 16.0);
        let _ = l.right;

        // the card being dragged, over everything else
        if let Some(d) = drag {
            let near = (l.card_y - 60.0..l.card_y + l.card_h + 60.0).contains(&m.y);
            let to = drop_target(d.from, l.gap_at(m.x, n));
            let r = Rect::new(m.x - d.grab.x, m.y - d.grab.y, l.card_w, l.card_h);
            draw_rectangle(r.x + 5.0, r.y + 6.0, r.w, r.h, Color::new(0.0, 0.0, 0.0, 0.45));
            card(r, keys[if near { to } else { d.from }], &set.slots[d.from], true, false);
        }
    }
}
