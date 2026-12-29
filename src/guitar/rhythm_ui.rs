//! Auto-rhythm screens: the template editor popup and the rhythm bar on the
//! main screen (start / stop, template, tempo, tap, click, step display).
//! Like the options screen they draw through the app's text functions and
//! report what the user did; the app owns the [`RhythmBank`] and the engine.

use macroquad::prelude::*;

use super::chordset::{ChordSet, MAX_SLOTS};
use super::engine::{STRINGS, tab_row};
use super::rhythm::{ALT_BASS, BASS, ChangeAt, MAX_BEATS, MIN_BEATS, Mode, RhythmBank, SUBDIVS, Stroke, Template, Trigger, count_label};
use crate::i18n::Lang;
use crate::textedit::{Field as TextBox, TextEdit};

pub struct RText {
    pub title: &'static str,
    pub close: &'static str,
    pub strum: &'static str,
    pub arpeggio: &'static str,
    pub beats: &'static str,
    pub subdivs: [&'static str; 3],
    pub new_strum: &'static str,
    pub new_arp: &'static str,
    pub duplicate: &'static str,
    pub delete: &'static str,
    pub reset: &'static str,
    pub reset_confirm: &'static str,
    pub preview: &'static str,
    pub stop: &'static str,
    pub name: &'static str,
    pub stroke_row: &'static str,
    pub slot_row: &'static str,
    pub slot_help: &'static str,
    pub accent_row: &'static str,
    pub bass: &'static str,
    pub alt_bass: &'static str,
    pub help_strum: [&'static str; 2],
    pub help_arp: [&'static str; 2],
    pub start: &'static str,
    pub edit: &'static str,
    pub tap: &'static str,
    pub click: &'static str,
    pub tab_score: &'static str,
    pub tab_rhythm: &'static str,
    pub copy_suffix: &'static str,
    pub running: &'static str,
    /// The popup's second tab.
    pub chord_sets: &'static str,
    /// [`Trigger`] names, in its order.
    pub triggers: [&'static str; 3],
    /// [`ChangeAt`] names, in its order.
    pub changes: [&'static str; 3],
    /// The popup's third tab.
    pub presets: &'static str,
    /// The variation template (Shift + chord key).
    pub variation: &'static str,
    pub no_variation: &'static str,
    /// On the rhythm bar while a variation plays.
    pub variation_badge: &'static str,
}

pub const EN: RText = RText {
    title: "RHYTHM TEMPLATES",
    close: "Close (Esc)",
    strum: "Strum",
    arpeggio: "Arpeggio",
    beats: "beats",
    subdivs: ["8ths", "triplets", "16ths"],
    new_strum: "+ Strum",
    new_arp: "+ Arpeggio",
    duplicate: "Duplicate",
    delete: "Delete",
    reset: "Restore defaults",
    reset_confirm: "Click again: restore",
    preview: "Play",
    stop: "Stop",
    name: "Name",
    stroke_row: "stroke",
    slot_row: "Chord slot",
    slot_help: "Chord slot · Click or scroll to cycle, right-click for manual (-).",
    accent_row: "accent",
    bass: "bass",
    alt_bass: "alt bass",
    help_strum: [
        "Click a step: down -> up -> rest.  Right-click: rest.  Accent row: play that step harder.",
        "Down-strokes sweep all the strings the chord sounds, up-strokes catch the top four.",
    ],
    help_arp: [
        "Click a cell: pick that string on that step (several in one step = together).  Right-click: clear the step.",
        "bass = the lowest string the current chord sounds, alt bass = the next one up (so one pattern fits every chord).",
    ],
    start: "Start",
    edit: "Edit",
    tap: "Tap",
    click: "Click",
    tab_score: "Score",
    tab_rhythm: "Rhythm",
    copy_suffix: " copy",
    running: "AUTO RHYTHM",
    chord_sets: "CHORD SETS",
    triggers: ["Keep playing", "While held", "One-shot"],
    changes: ["Change now", "Next beat", "Next bar"],
    presets: "PRESETS",
    variation: "Variation (Shift)",
    no_variation: "(none)",
    variation_badge: "variation",
};

pub const KO: RText = RText {
    title: "리듬 템플릿",
    close: "닫기 (Esc)",
    strum: "스트로크",
    arpeggio: "아르페지오",
    beats: "박",
    subdivs: ["8분", "셋잇단", "16분"],
    new_strum: "+ 스트로크",
    new_arp: "+ 아르페지오",
    duplicate: "복제",
    delete: "삭제",
    reset: "기본값 복원",
    reset_confirm: "한 번 더: 복원",
    preview: "재생",
    stop: "정지",
    name: "이름",
    stroke_row: "스트로크",
    slot_row: "코드 번호",
    slot_help: "코드 번호 · 클릭이나 휠로 변경, 오른쪽 클릭으로 직접 연주(-)",
    accent_row: "악센트",
    bass: "베이스",
    alt_bass: "교대 베이스",
    help_strum: [
        "칸 클릭: 다운 -> 업 -> 쉼.  오른쪽 클릭: 쉼.  악센트 줄: 그 칸을 더 세게.",
        "다운 스트로크는 코드가 울리는 현을 모두 쓸고, 업 스트로크는 위쪽 네 줄을 칩니다.",
    ],
    help_arp: [
        "칸 클릭: 그 박에 그 현을 튕김 (한 칸에 여러 현 = 동시에).  오른쪽 클릭: 그 칸(세로줄) 비우기.",
        "베이스 = 지금 코드에서 가장 낮게 울리는 현, 교대 베이스 = 그다음 현 (그래서 한 패턴이 모든 코드에 맞습니다).",
    ],
    start: "시작",
    edit: "편집",
    tap: "탭",
    click: "클릭",
    tab_score: "악보",
    tab_rhythm: "리듬",
    copy_suffix: " 복사본",
    running: "자동 리듬",
    chord_sets: "코드 세트",
    triggers: ["계속 재생", "누르는 동안", "원샷"],
    changes: ["즉시 전환", "다음 박", "다음 마디"],
    presets: "연주 프리셋",
    variation: "변주 (Shift)",
    no_variation: "(없음)",
    variation_badge: "변주",
};

pub fn rtext(lang: Lang) -> &'static RText {
    match lang {
        Lang::En => &EN,
        Lang::Ko => &KO,
    }
}

/// The app's text drawing and measuring.
pub struct Ui<'a> {
    pub text: &'a dyn Fn(&str, f32, f32, f32, Color) -> f32,
    pub measure: &'a dyn Fn(&str, u16) -> f32,
}

pub(crate) const ACCENT: Color = Color::new(0.94, 0.67, 0.27, 1.0);
pub(crate) const GOLD: Color = Color::new(0.94, 0.78, 0.51, 1.0);
pub(crate) const DIM: Color = Color::new(0.47, 0.44, 0.41, 1.0);
pub(crate) const STRING_NAMES: [&str; STRINGS] = ["E", "A", "D", "G", "B", "e"];

pub(crate) fn mouse() -> Vec2 {
    mouse_position().into()
}

pub(crate) fn button(ui: &Ui, r: Rect, label: &str, selected: bool, enabled: bool, size: f32) {
    let hot = enabled && r.contains(mouse());
    let fill = if selected {
        Color::from_rgba(150, 92, 36, 255)
    } else if hot {
        Color::from_rgba(72, 64, 56, 255)
    } else {
        Color::from_rgba(46, 41, 37, 255)
    };
    draw_rectangle(r.x, r.y, r.w, r.h, fill);
    let edge = if selected { ACCENT } else { Color::from_rgba(255, 255, 255, if hot { 80 } else { 36 }) };
    draw_rectangle_lines(r.x, r.y, r.w, r.h, 1.0, edge);
    let w = (ui.measure)(label, size as u16);
    let c = if enabled { WHITE } else { DIM };
    (ui.text)(label, r.x + (r.w - w) / 2.0, r.y + r.h / 2.0 + size * 0.36, size, c);
}

/// A strum arrow centred at (x, y), `h` tall.
fn arrow(x: f32, y: f32, h: f32, down: bool, c: Color) {
    let (top, bottom) = (y - h / 2.0, y + h / 2.0);
    let head = (h * 0.38).min(10.0);
    let w = head * 0.8;
    if down {
        draw_line(x, top, x, bottom - head + 1.0, 2.5, c);
        draw_triangle(vec2(x - w, bottom - head), vec2(x + w, bottom - head), vec2(x, bottom), c);
    } else {
        draw_line(x, top + head - 1.0, x, bottom, 2.5, c);
        draw_triangle(vec2(x - w, top + head), vec2(x + w, top + head), vec2(x, top), c);
    }
}

/// `>` accent mark.
fn accent_mark(x: f32, y: f32, c: Color) {
    draw_line(x - 6.0, y - 4.0, x + 5.0, y, 2.0, c);
    draw_line(x - 6.0, y + 4.0, x + 5.0, y, 2.0, c);
}

/// Inset of the text in a text field.
pub(crate) const FIELD_PAD: f32 = 8.0;

pub(crate) fn text_box(r: Rect) -> TextBox {
    TextBox::new(r, FIELD_PAD)
}

/// A text field's contents: as being edited (selection, caret, scrolled to
/// the caret), or fitted to the box with an ellipsis.
pub(crate) fn draw_field_text(ui: &Ui, r: Rect, text: &str, size: f32, edit: Option<&TextEdit>) {
    let y = r.y + r.h / 2.0 + size * 0.36;
    match edit {
        Some(e) => {
            let measure = |s: &str| (ui.measure)(s, size as u16);
            let draw = |s: &str, x: f32, y: f32| {
                (ui.text)(s, x, y, size, WHITE);
            };
            e.draw(text, text_box(r), y, size, &measure, &draw, Color::from_rgba(60, 110, 180, 210), ACCENT);
        }
        None => {
            let shown = fit(ui, text, size as u16, r.w - 2.0 * FIELD_PAD);
            (ui.text)(&shown, r.x + FIELD_PAD, y, size, WHITE);
        }
    }
}

pub(crate) fn fit(ui: &Ui, s: &str, size: u16, w: f32) -> String {
    let mut out = s.to_owned();
    if (ui.measure)(&out, size) <= w {
        return out;
    }
    while !out.is_empty() && (ui.measure)(&format!("{out}…"), size) > w {
        out.pop();
    }
    format!("{out}…")
}

/// A template choice "< name >": `None` first, then the bank's templates.
/// The next (`d` = 1) or previous (-1) choice after `cur`.
pub(crate) fn cycle_template_choice(cur: Option<&str>, bank: &RhythmBank, d: i32) -> Option<String> {
    let count = bank.templates.len() as i32 + 1;
    let at = cur.and_then(|n| bank.index_of(n)).map_or(0, |i| i as i32 + 1);
    let next = (at + d).rem_euclid(count);
    (next > 0).then(|| bank.templates[next as usize - 1].name.clone())
}

/// What a template choice shows: `none` when empty, "name (?)" when the
/// name is no template's any more.
pub(crate) fn template_choice_label(cur: Option<&str>, bank: &RhythmBank, none: &str) -> String {
    match cur {
        None => none.to_owned(),
        Some(n) if bank.index_of(n).is_none() => format!("{n} (?)"),
        Some(n) => n.to_owned(),
    }
}

pub fn grid_label(t: &Template, lang: Lang) -> String {
    let tx = rtext(lang);
    let sub = SUBDIVS.iter().position(|&s| s == t.subdiv).unwrap_or(0);
    format!("{}{}·{}", t.beats, tx.beats, tx.subdivs[sub])
}

// =========================================================================
// the F9 popup: "Rhythm templates | Chord sets | Presets" tabs
// =========================================================================

/// The popup's panel, centred and as large as the screen allows.
pub(crate) fn popup_panel() -> Rect {
    let (sw, sh) = (screen_width(), screen_height());
    let pw = (sw - 40.0).min(1180.0);
    let ph = (sh - 40.0).min(700.0);
    Rect::new((sw - pw) / 2.0, (sh - ph) / 2.0, pw, ph)
}

pub(crate) fn popup_close(panel: Rect) -> Rect {
    Rect::new(panel.right() - 134.0, panel.y + 12.0, 120.0, 30.0)
}

/// The tabs at the top of the popup: rhythm templates, chord sets, presets.
pub const TAB_RHYTHM: usize = 0;
pub const TAB_CHORDS: usize = 1;
pub const TAB_PRESETS: usize = 2;

pub fn popup_tabs() -> [Rect; 3] {
    let p = popup_panel();
    // left of the close button
    let w = ((p.w - 170.0) / 3.0 - 6.0).min(236.0);
    std::array::from_fn(|k| Rect::new(p.x + 14.0 + k as f32 * (w + 6.0), p.y + 10.0, w, 36.0))
}

/// The tab of the popup under the mouse, if a click landed on one.
pub fn popup_tab_clicked() -> Option<usize> {
    if !is_mouse_button_pressed(MouseButton::Left) {
        return None;
    }
    popup_tabs().iter().position(|r| r.contains(mouse()))
}

/// Dim the screen, draw the panel, its tabs (`tab` lit) and the close button.
pub(crate) fn draw_popup(ui: &Ui, lang: Lang, tab: usize) {
    let tx = rtext(lang);
    draw_rectangle(0.0, 0.0, screen_width(), screen_height(), Color::from_rgba(0, 0, 0, 170));
    let p = popup_panel();
    draw_rectangle(p.x, p.y, p.w, p.h, Color::from_rgba(30, 26, 23, 255));
    draw_rectangle_lines(p.x, p.y, p.w, p.h, 2.0, GOLD);
    let m = mouse();
    for (k, (r, label)) in popup_tabs().into_iter().zip([tx.title, tx.chord_sets, tx.presets]).enumerate() {
        let on = k == tab;
        let fill = if on {
            Color::from_rgba(70, 52, 34, 255)
        } else if r.contains(m) {
            Color::from_rgba(52, 46, 40, 255)
        } else {
            Color::from_rgba(36, 32, 28, 255)
        };
        draw_rectangle(r.x, r.y, r.w, r.h, fill);
        if on {
            draw_rectangle(r.x, r.bottom() - 3.0, r.w, 3.0, ACCENT);
        }
        let size = if (ui.measure)(label, 22) <= r.w - 16.0 { 22.0 } else { 18.0 };
        let w = (ui.measure)(label, size as u16);
        (ui.text)(label, r.x + (r.w - w) / 2.0, r.y + 26.0, size, if on { GOLD } else { DIM });
    }
    button(ui, popup_close(p), tx.close, false, true, 17.0);
}

// =========================================================================
// editor popup
// =========================================================================

#[derive(Clone, Copy, Debug, PartialEq)]
enum Row {
    Stroke,
    Bass,
    AltBass,
    Str(usize),
    Accent,
}

fn rows(mode: Mode) -> Vec<(Row, f32)> {
    match mode {
        Mode::Strum => vec![(Row::Stroke, 58.0), (Row::Accent, 28.0)],
        Mode::Arpeggio => {
            // as in tab: high e on top, then the bass rows below the low E
            let mut v: Vec<(Row, f32)> = (0..STRINGS).rev().map(|s| (Row::Str(s), 26.0)).collect();
            v.extend([(Row::AltBass, 28.0), (Row::Bass, 28.0), (Row::Accent, 28.0)]);
            v
        }
    }
}

struct EdLayout {
    panel: Rect,
    close: Rect,
    list: Rect,
    row_h: f32,
    visible: usize,
    new_strum: Rect,
    new_arp: Rect,
    dup: Rect,
    del: Rect,
    reset: Rect,
    name: Rect,
    mode: [Rect; 2],
    beats_minus: Rect,
    beats_x: f32,
    beats_plus: Rect,
    subdiv: [Rect; 3],
    label_x: f32,
    cells_x: f32,
    cell_w: f32,
    head_y: f32,
    grid_top: f32,
    slot_y: f32,
    help_y: f32,
    preview: Rect,
    bpm_minus: Rect,
    bpm_x: f32,
    bpm_plus: Rect,
    var_x: f32,
    var_prev: Rect,
    var_label: Rect,
    var_next: Rect,
}

fn ed_layout(t: Option<&Template>) -> EdLayout {
    let panel = popup_panel();
    let ph = panel.h;
    let close = popup_close(panel);
    let lx = panel.x + 16.0;
    let list_top = panel.y + 60.0;
    let row_h = 30.0;
    let btn_h = 30.0;
    let list_h = (ph - 60.0 - 2.0 * (btn_h + 8.0) - 24.0).max(row_h * 3.0);
    let visible = (list_h / row_h).floor() as usize;
    let list = Rect::new(lx, list_top, 280.0, visible as f32 * row_h);
    let by = list.bottom() + 10.0;
    let new_strum = Rect::new(lx, by, 136.0, btn_h);
    let new_arp = Rect::new(lx + 144.0, by, 136.0, btn_h);
    let by2 = by + btn_h + 8.0;
    let dup = Rect::new(lx, by2, 84.0, btn_h);
    let del = Rect::new(lx + 90.0, by2, 72.0, btn_h);
    let reset = Rect::new(lx + 168.0, by2, 112.0, btn_h);

    let x0 = list.right() + 26.0;
    let right = panel.right() - 18.0;
    let name = Rect::new(x0 + 60.0, list_top, 300.0, 32.0);
    let ry = list_top + 48.0;
    let mode = [Rect::new(x0, ry, 110.0, 32.0), Rect::new(x0 + 114.0, ry, 110.0, 32.0)];
    let beats_minus = Rect::new(x0 + 250.0, ry + 2.0, 28.0, 28.0);
    let beats_x = beats_minus.right() + 6.0;
    let beats_plus = Rect::new(beats_x + 58.0, ry + 2.0, 28.0, 28.0);
    let sx = beats_plus.right() + 22.0;
    let subdiv = [Rect::new(sx, ry, 76.0, 32.0), Rect::new(sx + 80.0, ry, 76.0, 32.0), Rect::new(sx + 160.0, ry, 76.0, 32.0)];

    let label_x = x0;
    let cells_x = x0 + 104.0;
    let n = t.map_or(8, |t| t.len()).max(1);
    let cell_w = ((right - cells_x) / n as f32).min(64.0);
    let head_y = ry + 66.0;
    let grid_top = head_y + 8.0;
    let grid_h: f32 = t.map_or(0.0, |t| rows(t.mode).iter().map(|r| r.1).sum());
    let slot_y = grid_top + grid_h + 8.0;
    let help_y = slot_y + 52.0;
    let py = panel.bottom() - 48.0;
    let preview = Rect::new(x0, py, 120.0, 34.0);
    let bpm_minus = Rect::new(x0 + 140.0, py + 3.0, 28.0, 28.0);
    let bpm_x = bpm_minus.right() + 8.0;
    let bpm_plus = Rect::new(bpm_x + 90.0, py + 3.0, 28.0, 28.0);
    let var_x = bpm_plus.right() + 36.0;
    let var_prev = Rect::new(var_x + 140.0, py + 1.0, 32.0, 32.0);
    let var_label = Rect::new(var_prev.right() + 6.0, py + 1.0, (right - var_prev.right() - 50.0).clamp(80.0, 240.0), 32.0);
    let var_next = Rect::new(var_label.right() + 6.0, py + 1.0, 32.0, 32.0);
    EdLayout {
        panel,
        close,
        list,
        row_h,
        visible,
        new_strum,
        new_arp,
        dup,
        del,
        reset,
        name,
        mode,
        beats_minus,
        beats_x,
        beats_plus,
        subdiv,
        label_x,
        cells_x,
        cell_w,
        head_y,
        grid_top,
        slot_y,
        help_y,
        preview,
        bpm_minus,
        bpm_x,
        bpm_plus,
        var_x,
        var_prev,
        var_label,
        var_next,
    }
}

fn slot_cell(l: &EdLayout, t: &Template, beat: usize) -> Rect {
    let width = l.cell_w * t.subdiv as f32;
    Rect::new(l.cells_x + width * beat as f32 + 1.0, l.slot_y, width - 2.0, 28.0)
}

fn cycle_slot(slot: Option<usize>, direction: i32) -> Option<usize> {
    let n = slot.map_or(0, |i| i as i32 + 1);
    let next = (n + direction).rem_euclid(MAX_SLOTS as i32 + 1);
    (next as usize).checked_sub(1)
}

/// What happened in the editor this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EditorOutcome {
    pub closed: bool,
    /// The bank changed (save it, hand the template to the player).
    pub changed: bool,
    /// Play / stop pressed.
    pub preview: bool,
}

#[derive(Default)]
pub struct RhythmEditor {
    editing_name: bool,
    /// The caret and selection while the name is edited.
    edit: TextEdit,
    scroll: usize,
    confirm_reset: bool,
}

/// Fill an empty arpeggio: bass on the beats, the top strings in between.
fn seed_arpeggio(t: &mut Template) {
    if t.steps.iter().any(|s| s.strings != 0 || s.bass != 0) {
        return;
    }
    let sub = t.subdiv as usize;
    let cycle = [3usize, 4, 5, 4];
    let mut k = 0;
    for (i, s) in t.steps.iter_mut().enumerate() {
        if i % sub == 0 {
            s.bass = if (i / sub) % 2 == 0 { BASS } else { ALT_BASS };
        } else {
            s.strings = 1 << cycle[k % cycle.len()];
            k += 1;
        }
    }
}

/// Fill an empty strum with down-strokes on the beats.
fn seed_strum(t: &mut Template) {
    if t.steps.iter().any(|s| s.stroke != Stroke::Rest) {
        return;
    }
    let sub = t.subdiv as usize;
    for (i, s) in t.steps.iter_mut().enumerate() {
        if i % sub == 0 {
            s.stroke = Stroke::Down;
        }
    }
}

impl RhythmEditor {
    /// True while typing a name (the app should not read its keys then).
    pub fn typing(&self) -> bool {
        self.editing_name
    }

    fn hit_cell(l: &EdLayout, t: &Template, m: Vec2) -> Option<(Row, usize)> {
        if m.x < l.cells_x || m.x >= l.cells_x + l.cell_w * t.len() as f32 {
            return None;
        }
        let col = ((m.x - l.cells_x) / l.cell_w) as usize;
        let mut y = l.grid_top;
        for (row, h) in rows(t.mode) {
            if m.y >= y && m.y < y + h {
                return Some((row, col));
            }
            y += h;
        }
        None
    }

    /// Start editing the name: caret at a click's `x`, or all selected.
    fn begin_name(&mut self, name: &str, r: Rect, x: Option<f32>, measure: &dyn Fn(&str, u16) -> f32) {
        if !self.editing_name {
            self.editing_name = true;
            self.edit = TextEdit::begin(name, text_box(r), x, &|s| measure(s, 19));
        }
    }

    /// `measure(text, size)`: the app's text width.
    pub fn update(&mut self, bank: &mut RhythmBank, lang: Lang, measure: &dyn Fn(&str, u16) -> f32) -> EditorOutcome {
        let tx = rtext(lang);
        let mut o = EditorOutcome::default();
        let l = ed_layout(bank.current());
        let m = mouse();

        // ---- typing a name ----
        if self.editing_name {
            let mut done = true;
            if let Some(t) = bank.current_mut() {
                let r = self.edit.update(&mut t.name, 32, text_box(l.name), &|s| measure(s, 19));
                (o.changed, done) = (r.changed, r.done);
            }
            if done {
                self.editing_name = false;
                return o;
            }
        } else if is_key_pressed(KeyCode::Escape) {
            o.closed = true;
            return o;
        }

        // ---- list scrolling ----
        let n = bank.templates.len();
        let wheel = mouse_wheel().1;
        if wheel != 0.0 && l.list.contains(m) {
            if wheel > 0.0 {
                self.scroll = self.scroll.saturating_sub(1);
            } else {
                self.scroll += 1;
            }
        }
        self.scroll = self.scroll.min(n.saturating_sub(l.visible));
        if wheel != 0.0 && (l.bpm_minus.x..l.bpm_plus.right()).contains(&m.x) && (l.bpm_minus.y..l.bpm_minus.bottom()).contains(&m.y) {
            bank.set_bpm(bank.bpm + wheel.signum());
            o.changed = true;
        }

        let left = is_mouse_button_pressed(MouseButton::Left);
        let right = is_mouse_button_pressed(MouseButton::Right);
        if (left || right || wheel != 0.0) && !self.editing_name {
            if let Some(t) = bank.current_mut() {
                for beat in 0..t.slots.len() {
                    if slot_cell(&l, t, beat).contains(m) {
                        let direction = if wheel < 0.0 { -1 } else { 1 };
                        t.slots[beat] = if right { None } else { cycle_slot(t.slots[beat], direction) };
                        o.changed = true;
                        return o;
                    }
                }
            }
        }
        if !left && !right {
            return o;
        }
        if left {
            if !l.name.contains(m) {
                self.editing_name = false;
            }
            if !l.reset.contains(m) {
                self.confirm_reset = false;
            }
            if l.close.contains(m) || !l.panel.contains(m) {
                o.closed = true;
                return o;
            }
            // list
            if l.list.contains(m) {
                let i = self.scroll + ((m.y - l.list.y) / l.row_h) as usize;
                if i < n {
                    bank.selected = i;
                    o.changed = true;
                }
                return o;
            }
            if l.new_strum.contains(m) || l.new_arp.contains(m) {
                let arp = l.new_arp.contains(m);
                let base = if arp { tx.new_arp } else { tx.new_strum };
                let name = format!("{} {}", base.trim_start_matches("+ "), n + 1);
                let mut t = Template::new(&name, if arp { Mode::Arpeggio } else { Mode::Strum }, 4, 2);
                if arp {
                    seed_arpeggio(&mut t);
                } else {
                    seed_strum(&mut t);
                }
                if let Some(s) = t.steps.first_mut() {
                    s.accent = true;
                }
                bank.templates.push(t);
                bank.selected = bank.templates.len() - 1;
                self.scroll = bank.selected.saturating_sub(l.visible.saturating_sub(1));
                self.editing_name = false;
                let name = bank.templates[bank.selected].name.clone();
                self.begin_name(&name, l.name, None, measure);
                o.changed = true;
                return o;
            }
            if l.dup.contains(m) {
                if let Some(t) = bank.current().cloned() {
                    let mut copy = t;
                    copy.name.push_str(tx.copy_suffix);
                    bank.templates.insert(bank.selected + 1, copy);
                    bank.selected += 1;
                    o.changed = true;
                }
                return o;
            }
            if l.del.contains(m) {
                if n > 1 {
                    bank.templates.remove(bank.selected);
                    bank.selected = bank.selected.min(bank.templates.len() - 1);
                    o.changed = true;
                }
                return o;
            }
            if l.reset.contains(m) {
                if self.confirm_reset {
                    let keep = (bank.bpm, bank.click);
                    *bank = RhythmBank::defaults(lang);
                    (bank.bpm, bank.click) = keep;
                    self.scroll = 0;
                    self.confirm_reset = false;
                    o.changed = true;
                } else {
                    self.confirm_reset = true;
                }
                return o;
            }
            if l.preview.contains(m) {
                o.preview = true;
                return o;
            }
            if l.bpm_minus.contains(m) || l.bpm_plus.contains(m) {
                let d = if l.bpm_plus.contains(m) { 5.0 } else { -5.0 };
                bank.set_bpm(bank.bpm + d);
                o.changed = true;
                return o;
            }
        }
        // the variation template: left click forward, right click (or <) back
        if l.var_prev.contains(m) || l.var_next.contains(m) || l.var_label.contains(m) {
            let d = if l.var_prev.contains(m) || right { -1 } else { 1 };
            bank.variation = cycle_template_choice(bank.variation.as_deref(), bank, d);
            o.changed = true;
            return o;
        }
        let Some(t) = bank.current_mut() else { return o };
        if left {
            if l.name.contains(m) {
                let name = t.name.clone();
                self.begin_name(&name, l.name, Some(m.x), measure);
                return o;
            }
            for (k, r) in l.mode.iter().enumerate() {
                if r.contains(m) {
                    t.mode = if k == 0 { Mode::Strum } else { Mode::Arpeggio };
                    // both modes keep their own steps; fill a fresh one
                    if t.mode == Mode::Arpeggio {
                        seed_arpeggio(t);
                    } else {
                        seed_strum(t);
                    }
                    o.changed = true;
                    return o;
                }
            }
            if l.beats_minus.contains(m) && t.beats > MIN_BEATS {
                t.set_grid(t.beats - 1, t.subdiv);
                o.changed = true;
                return o;
            }
            if l.beats_plus.contains(m) && t.beats < MAX_BEATS {
                t.set_grid(t.beats + 1, t.subdiv);
                o.changed = true;
                return o;
            }
            for (k, r) in l.subdiv.iter().enumerate() {
                if r.contains(m) && t.subdiv != SUBDIVS[k] {
                    t.set_grid(t.beats, SUBDIVS[k]);
                    o.changed = true;
                    return o;
                }
            }
        }
        if let Some((row, col)) = Self::hit_cell(&l, t, m) {
            let s = &mut t.steps[col];
            match (row, left) {
                (Row::Stroke, true) => {
                    s.stroke = match s.stroke {
                        Stroke::Rest => Stroke::Down,
                        Stroke::Down => Stroke::Up,
                        Stroke::Up => Stroke::Rest,
                    }
                }
                (Row::Stroke, false) => s.stroke = Stroke::Rest,
                (Row::Accent, true) => s.accent = !s.accent,
                (Row::Accent, false) => s.accent = false,
                (Row::Bass, true) => s.bass ^= BASS,
                (Row::AltBass, true) => s.bass ^= ALT_BASS,
                (Row::Str(i), true) => s.strings ^= 1 << i,
                (_, false) => {
                    s.strings = 0;
                    s.bass = 0;
                }
            }
            o.changed = true;
        }
        o
    }

    pub fn draw(&self, bank: &RhythmBank, set: Option<&ChordSet>, lang: Lang, ui: &Ui, running: bool, step: Option<usize>) {
        let tx = rtext(lang);
        let t = bank.current();
        let l = ed_layout(t);
        let m = mouse();
        draw_popup(ui, lang, TAB_RHYTHM);

        // ---- list ----
        draw_rectangle(l.list.x, l.list.y, l.list.w, l.list.h, Color::from_rgba(22, 19, 17, 255));
        for (k, tpl) in bank.templates.iter().enumerate().skip(self.scroll).take(l.visible) {
            let y = l.list.y + (k - self.scroll) as f32 * l.row_h;
            let r = Rect::new(l.list.x, y, l.list.w, l.row_h);
            if k == bank.selected {
                draw_rectangle(r.x, r.y, r.w, r.h, Color::from_rgba(120, 76, 34, 255));
            } else if r.contains(m) {
                draw_rectangle(r.x, r.y, r.w, r.h, Color::from_rgba(56, 50, 44, 255));
            }
            // mode icon: an arrow pair for strums, dots for arpeggios
            let ix = r.x + 14.0;
            let cy = y + l.row_h / 2.0;
            if tpl.mode == Mode::Strum {
                arrow(ix - 4.0, cy, 16.0, true, GOLD);
                arrow(ix + 5.0, cy, 16.0, false, GOLD);
            } else {
                for d in 0..3 {
                    draw_circle(ix - 5.0 + d as f32 * 5.0, cy + 5.0 - d as f32 * 5.0, 2.5, GOLD);
                }
            }
            let gl = grid_label(tpl, lang);
            let gw = (ui.measure)(&gl, 14);
            let name = fit(ui, &tpl.name, 17, r.w - 40.0 - gw - 14.0);
            (ui.text)(&name, r.x + 30.0, y + 21.0, 17.0, WHITE);
            (ui.text)(&gl, r.right() - gw - 8.0, y + 20.0, 14.0, Color::from_rgba(190, 175, 155, 255));
        }
        if bank.templates.len() > l.visible {
            let frac = l.visible as f32 / bank.templates.len() as f32;
            let off = self.scroll as f32 / bank.templates.len() as f32;
            draw_rectangle(l.list.right() - 4.0, l.list.y + off * l.list.h, 3.0, frac * l.list.h, DIM);
        }
        button(ui, l.new_strum, tx.new_strum, false, true, 16.0);
        button(ui, l.new_arp, tx.new_arp, false, true, 16.0);
        button(ui, l.dup, tx.duplicate, false, true, 16.0);
        button(ui, l.del, tx.delete, false, bank.templates.len() > 1, 16.0);
        button(ui, l.reset, if self.confirm_reset { tx.reset_confirm } else { tx.reset }, self.confirm_reset, true, 15.0);

        let Some(t) = t else { return };
        // ---- name, mode, grid size ----
        (ui.text)(tx.name, l.label_x, l.name.y + 22.0, 18.0, GRAY);
        draw_rectangle(l.name.x, l.name.y, l.name.w, l.name.h, Color::from_rgba(16, 14, 12, 255));
        draw_rectangle_lines(l.name.x, l.name.y, l.name.w, l.name.h, 1.5, if self.editing_name { ACCENT } else { DIM });
        draw_field_text(ui, l.name, &t.name, 19.0, self.editing_name.then_some(&self.edit));
        button(ui, l.mode[0], tx.strum, t.mode == Mode::Strum, true, 17.0);
        button(ui, l.mode[1], tx.arpeggio, t.mode == Mode::Arpeggio, true, 17.0);
        button(ui, l.beats_minus, "-", false, t.beats > MIN_BEATS, 20.0);
        let bl = format!("{} {}", t.beats, tx.beats);
        let bw = (ui.measure)(&bl, 18);
        (ui.text)(&bl, l.beats_x + (58.0 - bw) / 2.0, l.beats_minus.y + 21.0, 18.0, WHITE);
        button(ui, l.beats_plus, "+", false, t.beats < MAX_BEATS, 20.0);
        for (k, r) in l.subdiv.iter().enumerate() {
            button(ui, *r, tx.subdivs[k], t.subdiv == SUBDIVS[k], true, 16.0);
        }

        // ---- grid ----
        let n = t.len();
        let sub = t.subdiv as usize;
        let grid_h: f32 = rows(t.mode).iter().map(|r| r.1).sum();
        let gx1 = l.cells_x + l.cell_w * n as f32;
        draw_rectangle(l.cells_x, l.grid_top, gx1 - l.cells_x, grid_h, Color::from_rgba(20, 17, 15, 255));
        for k in 0..n {
            let x = l.cells_x + k as f32 * l.cell_w;
            let lab = count_label(k, t.subdiv);
            let lw = (ui.measure)(&lab, 15);
            let col = if k % sub == 0 { WHITE } else { DIM };
            (ui.text)(&lab, x + (l.cell_w - lw) / 2.0, l.head_y, 15.0, col);
            if running && step == Some(k) {
                draw_rectangle(x, l.grid_top, l.cell_w, grid_h, Color::new(0.94, 0.67, 0.27, 0.22));
            }
        }
        let mut y = l.grid_top;
        for (row, h) in rows(t.mode) {
            let label = match row {
                Row::Stroke => tx.stroke_row.to_owned(),
                Row::Accent => tx.accent_row.to_owned(),
                Row::Bass => tx.bass.to_owned(),
                Row::AltBass => tx.alt_bass.to_owned(),
                Row::Str(i) => format!("{}  ({})", STRING_NAMES[i], STRINGS - i),
            };
            (ui.text)(&label, l.label_x, y + h / 2.0 + 6.0, 16.0, GRAY);
            draw_line(l.cells_x, y, gx1, y, 1.0, Color::from_rgba(255, 255, 255, 22));
            for k in 0..n {
                let x = l.cells_x + k as f32 * l.cell_w;
                let s = t.steps[k];
                let cx = x + l.cell_w / 2.0;
                let cy = y + h / 2.0;
                let cell = Rect::new(x, y, l.cell_w, h);
                if cell.contains(m) {
                    draw_rectangle(x + 1.0, y + 1.0, l.cell_w - 2.0, h - 2.0, Color::from_rgba(255, 255, 255, 18));
                }
                match row {
                    Row::Stroke => match s.stroke {
                        Stroke::Down => arrow(cx, cy, h - 18.0, true, if s.accent { ACCENT } else { WHITE }),
                        Stroke::Up => arrow(cx, cy, h - 18.0, false, if s.accent { ACCENT } else { Color::from_rgba(150, 200, 255, 255) }),
                        Stroke::Rest => draw_circle(cx, cy, 2.0, DIM),
                    },
                    Row::Accent => {
                        if s.accent {
                            accent_mark(cx, cy, ACCENT);
                        } else {
                            draw_circle(cx, cy, 1.5, DIM);
                        }
                    }
                    Row::Bass | Row::AltBass => {
                        let bit = if row == Row::Bass { BASS } else { ALT_BASS };
                        if s.bass & bit != 0 {
                            draw_circle(cx, cy, (l.cell_w * 0.28).min(9.0), Color::from_rgba(240, 150, 90, 255));
                        } else {
                            draw_circle(cx, cy, 1.5, DIM);
                        }
                    }
                    Row::Str(i) => {
                        draw_line(x, cy, x + l.cell_w, cy, 1.0, Color::from_rgba(150, 140, 120, 90));
                        if s.strings & (1 << i) != 0 {
                            draw_circle(cx, cy, (l.cell_w * 0.26).min(8.5), Color::from_rgba(150, 200, 255, 255));
                        }
                    }
                }
            }
            y += h;
        }
        // beat lines
        for k in (0..=n).step_by(sub) {
            let x = l.cells_x + k as f32 * l.cell_w;
            draw_line(x, l.grid_top, x, l.grid_top + grid_h, if k % n == 0 { 2.0 } else { 1.5 }, Color::from_rgba(200, 180, 150, 110));
        }
        // This row spans whole beats, independent of the picking grid.
        (ui.text)(tx.slot_row, l.label_x, l.slot_y + 20.0, 16.0, GOLD);
        for (beat, slot) in t.slots.iter().enumerate() {
            let cell = slot_cell(&l, t, beat);
            let label = match slot {
                None => "-".to_string(),
                Some(i) => match set.and_then(|s| s.slots.get(*i)) {
                    Some(s) => format!("{}  {}", i + 1, s.name),
                    None => format!("{}  ?", i + 1),
                },
            };
            let active = running && step.is_some_and(|k| k / sub == beat);
            button(ui, cell, &fit(ui, &label, 15, cell.w - 6.0), active, true, 15.0);
        }
        let hint_x = l.name.right() + 16.0;
        let hint = fit(ui, tx.slot_help, 14, l.panel.right() - hint_x - 12.0);
        (ui.text)(&hint, hint_x, l.name.y + 21.0, 14.0, GOLD);
        let help = if t.mode == Mode::Strum { tx.help_strum } else { tx.help_arp };
        for (k, line) in help.iter().enumerate() {
            let y = l.help_y + k as f32 * 22.0;
            if y < l.preview.y - 5.0 {
                (ui.text)(line, l.label_x, y, 15.0, Color::from_rgba(200, 188, 170, 255));
            }
        }

        // ---- preview and tempo ----
        let label = if running { tx.stop } else { tx.preview };
        button(ui, l.preview, "", running, true, 18.0);
        let ic = Vec2::new(l.preview.x + 22.0, l.preview.y + l.preview.h / 2.0);
        if running {
            draw_rectangle(ic.x - 6.0, ic.y - 6.0, 12.0, 12.0, WHITE);
        } else {
            draw_triangle(vec2(ic.x - 6.0, ic.y - 8.0), vec2(ic.x - 6.0, ic.y + 8.0), vec2(ic.x + 8.0, ic.y), WHITE);
        }
        (ui.text)(label, l.preview.x + 40.0, l.preview.y + 23.0, 18.0, WHITE);
        button(ui, l.bpm_minus, "-", false, true, 20.0);
        let bpm = format!("{:.0} BPM", bank.bpm);
        let bw = (ui.measure)(&bpm, 19);
        (ui.text)(&bpm, l.bpm_x + (90.0 - bw) / 2.0, l.bpm_minus.y + 21.0, 19.0, WHITE);
        button(ui, l.bpm_plus, "+", false, true, 20.0);
        // the variation (Shift + chord key)
        (ui.text)(tx.variation, l.var_x, l.var_prev.y + 22.0, 17.0, GRAY);
        button(ui, l.var_prev, "<", false, true, 20.0);
        button(ui, l.var_next, ">", false, true, 20.0);
        let label = template_choice_label(bank.variation.as_deref(), bank, tx.no_variation);
        button(ui, l.var_label, &fit(ui, &label, 17, l.var_label.w - 16.0), bank.variation.is_some(), true, 17.0);
    }
}

// =========================================================================
// tabs and the rhythm bar on the main screen
// =========================================================================

/// The "Score | Rhythm" switch at the left of the bar row, and the rest.
pub fn tab_rects(rect: Rect) -> (Rect, Rect, Rect) {
    let w = 62.0;
    let h = rect.h - 8.0;
    let score = Rect::new(rect.x, rect.y + 4.0, w, h);
    let rhythm = Rect::new(rect.x + w + 2.0, rect.y + 4.0, w, h);
    (score, rhythm, Rect::new(rhythm.right() + 6.0, rect.y, rect.right() - rhythm.right() - 6.0, rect.h))
}

/// Which tab was clicked, if any.
pub fn tab_clicked(rect: Rect) -> Option<bool> {
    if !is_mouse_button_pressed(MouseButton::Left) {
        return None;
    }
    let (s, r, _) = tab_rects(rect);
    let m = mouse();
    if s.contains(m) {
        Some(false)
    } else if r.contains(m) {
        Some(true)
    } else {
        None
    }
}

pub fn draw_tabs(rect: Rect, rhythm: bool, lang: Lang, ui: &Ui, rhythm_running: bool) {
    let tx = rtext(lang);
    let (s, r, _) = tab_rects(rect);
    draw_rectangle(rect.x, rect.y, s.w + r.w + 4.0, rect.h, Color::from_rgba(18, 16, 14, 240));
    button(ui, s, tx.tab_score, !rhythm, true, 16.0);
    button(ui, r, tx.tab_rhythm, rhythm, true, 16.0);
    if rhythm_running && !rhythm {
        // the rhythm keeps going behind the score tab
        draw_circle(r.right() - 7.0, r.y + 7.0, 4.0, Color::from_rgba(255, 90, 60, 255));
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BarAction {
    Toggle,
    Prev,
    Next,
    Edit,
    Bpm(f32),
    Tap,
    Click,
    /// Next (+1) / previous (-1) trigger mode.
    Trigger(i32),
    /// Next / previous chord change timing.
    Change(i32),
}

struct BarLayout {
    toggle: Rect,
    prev: Rect,
    name: Rect,
    next: Rect,
    edit: Rect,
    bpm_minus: Rect,
    bpm_x: f32,
    bpm_plus: Rect,
    tap: Rect,
    click: Rect,
    /// Trigger mode over chord change timing, half height each.
    trigger: Rect,
    change: Rect,
    steps: Rect,
}

fn bar_layout(rect: Rect) -> BarLayout {
    let h = 34.0;
    let y = rect.y + (rect.h - h) / 2.0;
    let toggle = Rect::new(rect.x + 4.0, y, 92.0, h);
    let prev = Rect::new(toggle.right() + 10.0, y, 26.0, h);
    let name = Rect::new(prev.right() + 2.0, y, 180.0, h);
    let next = Rect::new(name.right() + 2.0, y, 26.0, h);
    let edit = Rect::new(next.right() + 6.0, y, 84.0, h);
    let bpm_minus = Rect::new(edit.right() + 14.0, y + 4.0, 26.0, 26.0);
    let bpm_x = bpm_minus.right() + 4.0;
    let bpm_plus = Rect::new(bpm_x + 76.0, y + 4.0, 26.0, 26.0);
    let tap = Rect::new(bpm_plus.right() + 8.0, y, 52.0, h);
    let click = Rect::new(tap.right() + 6.0, y, 70.0, h);
    let half = (h - 2.0) / 2.0;
    let trigger = Rect::new(click.right() + 6.0, y, 96.0, half);
    let change = Rect::new(trigger.x, y + half + 2.0, 96.0, half);
    let sx = trigger.right() + 12.0;
    let steps = Rect::new(sx, rect.y + 3.0, (rect.right() - 8.0 - sx).max(60.0), rect.h - 6.0);
    BarLayout { toggle, prev, name, next, edit, bpm_minus, bpm_x, bpm_plus, tap, click, trigger, change, steps }
}

#[derive(Default)]
pub struct RhythmBar;

impl RhythmBar {
    pub fn update(&mut self, rect: Rect) -> Option<BarAction> {
        let l = bar_layout(rect);
        let m = mouse();
        let wheel = mouse_wheel().1;
        if wheel != 0.0 && (l.bpm_minus.x..l.bpm_plus.right()).contains(&m.x) && (rect.y..rect.bottom()).contains(&m.y) {
            return Some(BarAction::Bpm(wheel.signum()));
        }
        // the two settings cycle: left click forward, right click back
        if is_mouse_button_pressed(MouseButton::Right) {
            if l.trigger.contains(m) {
                return Some(BarAction::Trigger(-1));
            }
            if l.change.contains(m) {
                return Some(BarAction::Change(-1));
            }
        }
        if !is_mouse_button_pressed(MouseButton::Left) {
            return None;
        }
        [
            (l.trigger, BarAction::Trigger(1)),
            (l.change, BarAction::Change(1)),
            (l.toggle, BarAction::Toggle),
            (l.prev, BarAction::Prev),
            (l.next, BarAction::Next),
            (l.name, BarAction::Edit),
            (l.edit, BarAction::Edit),
            (l.steps, BarAction::Edit),
            (l.bpm_minus, BarAction::Bpm(-5.0)),
            (l.bpm_plus, BarAction::Bpm(5.0)),
            (l.tap, BarAction::Tap),
            (l.click, BarAction::Click),
        ]
        .into_iter()
        .find(|(r, _)| r.contains(m))
        .map(|(_, a)| a)
    }

    /// `variation`: the template playing is the variation (Shift).
    pub fn draw(&self, rect: Rect, bank: &RhythmBank, lang: Lang, ui: &Ui, running: bool, step: Option<usize>, keys: (&str, &str), variation: bool) {
        let tx = rtext(lang);
        let l = bar_layout(rect);
        draw_rectangle(rect.x, rect.y, rect.w, rect.h, Color::from_rgba(18, 16, 14, 240));
        draw_line(rect.x, rect.y, rect.right(), rect.y, 1.0, Color::from_rgba(255, 255, 255, 30));
        // start / stop
        button(ui, l.toggle, "", running, true, 18.0);
        let c = Vec2::new(l.toggle.x + 20.0, l.toggle.y + l.toggle.h / 2.0);
        if running {
            draw_rectangle(c.x - 6.0, c.y - 6.0, 12.0, 12.0, WHITE);
        } else {
            draw_triangle(vec2(c.x - 6.0, c.y - 8.0), vec2(c.x - 6.0, c.y + 8.0), vec2(c.x + 8.0, c.y), Color::from_rgba(120, 230, 120, 255));
        }
        (ui.text)(if running { tx.stop } else { tx.start }, l.toggle.x + 36.0, l.toggle.y + 23.0, 18.0, WHITE);
        // template
        button(ui, l.prev, "<", false, true, 18.0);
        button(ui, l.next, ">", false, true, 18.0);
        let hot = l.name.contains(mouse());
        let fill = if variation {
            Color::from_rgba(110, 66, 28, 255)
        } else if hot {
            Color::from_rgba(56, 50, 44, 255)
        } else {
            Color::from_rgba(30, 27, 24, 255)
        };
        draw_rectangle(l.name.x, l.name.y, l.name.w, l.name.h, fill);
        let edge = if variation { ACCENT } else { Color::from_rgba(255, 255, 255, 40) };
        draw_rectangle_lines(l.name.x, l.name.y, l.name.w, l.name.h, 1.0, edge);
        if let Some(t) = bank.current() {
            // the grid, or "variation" while the Shift pattern plays
            let (gl, gc) = if variation { (tx.variation_badge.to_owned(), GOLD) } else { (grid_label(t, lang), Color::from_rgba(190, 175, 155, 255)) };
            let gw = (ui.measure)(&gl, 13);
            let name = fit(ui, &t.name, 17, l.name.w - gw - 20.0);
            (ui.text)(&name, l.name.x + 8.0, l.name.y + 23.0, 17.0, WHITE);
            (ui.text)(&gl, l.name.right() - gw - 6.0, l.name.y + 22.0, 13.0, gc);
        }
        button(ui, l.edit, &format!("{} {}", tx.edit, keys.1), false, true, 16.0);
        // tempo
        button(ui, l.bpm_minus, "-", false, true, 20.0);
        let bpm = format!("{:.0} BPM", bank.bpm);
        let bw = (ui.measure)(&bpm, 18);
        (ui.text)(&bpm, l.bpm_x + (76.0 - bw) / 2.0, l.bpm_minus.y + 19.0, 18.0, WHITE);
        button(ui, l.bpm_plus, "+", false, true, 20.0);
        button(ui, l.tap, tx.tap, false, true, 16.0);
        button(ui, l.click, &format!("{} {}", tx.click, if bank.click { "on" } else { "off" }), bank.click, true, 15.0);
        // how the chord keys drive it, and when a chord change lands
        let ti = Trigger::ALL.iter().position(|t| *t == bank.trigger).unwrap_or(0);
        let ci = ChangeAt::ALL.iter().position(|c| *c == bank.change).unwrap_or(0);
        button(ui, l.trigger, tx.triggers[ti], bank.trigger != Trigger::Continuous, true, 13.0);
        button(ui, l.change, tx.changes[ci], bank.change != ChangeAt::Now, true, 13.0);
        let _ = keys.0;

        // the bar of steps, with the playhead
        let Some(t) = bank.current() else { return };
        let n = t.len();
        let sub = t.subdiv as usize;
        let s = l.steps;
        let cw = s.w / n as f32;
        draw_rectangle(s.x, s.y, s.w, s.h, Color::from_rgba(26, 23, 20, 255));
        for k in 0..n {
            let x = s.x + k as f32 * cw;
            let st = t.steps[k];
            let now = running && step == Some(k);
            if now {
                draw_rectangle(x, s.y, cw, s.h, Color::new(0.94, 0.67, 0.27, 0.45));
            }
            if k % sub == 0 {
                draw_line(x, s.y, x, s.bottom(), 1.0, Color::from_rgba(200, 180, 150, 90));
                if cw * sub as f32 > 18.0 {
                    (ui.text)(&(k / sub + 1).to_string(), x + 3.0, s.y + 12.0, 12.0, DIM);
                }
            }
            let cx = x + cw / 2.0;
            let cy = s.y + s.h / 2.0 + 4.0;
            let col = if st.accent { ACCENT } else { WHITE };
            match t.mode {
                Mode::Strum => match st.stroke {
                    Stroke::Down => arrow(cx, cy, (s.h - 16.0).min(22.0), true, col),
                    Stroke::Up => arrow(cx, cy, (s.h - 16.0).min(22.0), false, if st.accent { ACCENT } else { Color::from_rgba(150, 200, 255, 255) }),
                    Stroke::Rest => draw_circle(cx, cy, 1.5, DIM),
                },
                Mode::Arpeggio => {
                    // a dot per string, high e on top as in tab
                    let top = s.y + 13.0;
                    let gap = (s.h - 17.0) / STRINGS as f32;
                    let mut any = false;
                    for i in 0..STRINGS {
                        if st.strings & (1 << i) != 0 {
                            draw_circle(cx, top + gap * (tab_row(i) as f32 + 0.5), 2.6, Color::from_rgba(150, 200, 255, 255));
                            any = true;
                        }
                    }
                    if st.bass != 0 {
                        let i = if st.bass & BASS != 0 { 5.5 } else { 4.5 };
                        draw_circle(cx, top + gap * i, 3.2, Color::from_rgba(240, 150, 90, 255));
                        any = true;
                    }
                    if !any {
                        draw_circle(cx, cy, 1.5, DIM);
                    }
                    if st.accent {
                        draw_line(x + 2.0, s.bottom() - 2.0, x + cw - 2.0, s.bottom() - 2.0, 2.0, ACCENT);
                    }
                }
            }
        }
    }
}

/// Tempo from taps: the average gap of the recent taps (needs two).
pub fn tap_tempo(taps: &mut Vec<f64>, now: f64) -> Option<f32> {
    if taps.last().is_some_and(|&t| now - t > 2.0) {
        taps.clear();
    }
    taps.push(now);
    if taps.len() > 6 {
        taps.remove(0);
    }
    if taps.len() < 2 {
        return None;
    }
    let span = taps[taps.len() - 1] - taps[0];
    Some((60.0 * (taps.len() - 1) as f64 / span) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_picker_wraps_through_manual() {
        assert_eq!(cycle_slot(None, 1), Some(0));
        assert_eq!(cycle_slot(None, -1), Some(MAX_SLOTS - 1));
        assert_eq!(cycle_slot(Some(MAX_SLOTS - 1), 1), None);
        assert_eq!(cycle_slot(Some(0), -1), None);
    }

    #[test]
    fn tapping_sets_the_tempo() {
        let mut taps = Vec::new();
        assert_eq!(tap_tempo(&mut taps, 10.0), None);
        let bpm = tap_tempo(&mut taps, 10.5).unwrap();
        assert!((bpm - 120.0).abs() < 0.01);
        tap_tempo(&mut taps, 11.0);
        assert!((tap_tempo(&mut taps, 11.5).unwrap() - 120.0).abs() < 0.01);
        // a pause starts over
        assert_eq!(tap_tempo(&mut taps, 20.0), None);
    }

    #[test]
    fn seeding_fills_only_empty_patterns() {
        let mut t = Template::new("t", Mode::Arpeggio, 3, 2);
        seed_arpeggio(&mut t);
        assert_eq!(t.steps_text(), "b 3 a 2 b 1");
        let before = t.steps.clone();
        seed_arpeggio(&mut t);
        assert_eq!(t.steps, before);
        let mut s = Template::new("s", Mode::Strum, 4, 4);
        seed_strum(&mut s);
        assert_eq!(s.steps.iter().filter(|x| x.stroke == Stroke::Down).count(), 4);
    }
}
