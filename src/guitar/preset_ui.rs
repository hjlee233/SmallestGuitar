//! The "Presets" tab of the F9 popup: the performance presets on the left,
//! the chosen one beside what plays now, setting by setting. A preset is
//! made or overwritten from the settings playing; clicking one loads it.
//! Like the other tabs it draws through the app's text functions and
//! reports what the user did; the app applies a preset.

use macroquad::prelude::*;

use super::chordset::ChordBank;
use super::preset::{Preset, PresetBank};
use super::rhythm::{ChangeAt, RhythmBank, Trigger};
use super::rhythm_ui::{ACCENT, DIM, GOLD, TAB_PRESETS, Ui, button, draw_field_text, draw_popup, fit, mouse, popup_close, popup_panel, rtext, text_box};
use crate::i18n::Lang;
use crate::textedit::TextEdit;

pub struct PText {
    pub new_preset: &'static str,
    pub overwrite: &'static str,
    pub duplicate: &'static str,
    pub delete: &'static str,
    pub reset: &'static str,
    pub reset_confirm: &'static str,
    pub preset: &'static str,
    pub copy_suffix: &'static str,
    pub name: &'static str,
    pub load: &'static str,
    pub same: &'static str,
    pub differs: &'static str,
    pub saved: &'static str,
    pub col_preset: &'static str,
    pub col_now: &'static str,
    /// Row labels: chord set, template, variation, tempo, trigger, change,
    /// attack, pluck point, scale, capo / 7ths.
    pub rows: [&'static str; 10],
    pub diatonic: &'static str,
    pub pick: &'static str,
    pub finger: &'static str,
    pub capo: &'static str,
    pub seventh: &'static str,
    pub empty: [&'static str; 2],
    /// Presets there, none chosen yet.
    pub choose: &'static str,
    pub help: [&'static str; 3],
    /// Shown when a preset names a set or template that is gone.
    pub missing: &'static str,
}

pub const EN: PText = PText {
    new_preset: "+ From now",
    overwrite: "Overwrite",
    duplicate: "Duplicate",
    delete: "Delete",
    reset: "Restore defaults",
    reset_confirm: "Click again: restore",
    preset: "Preset",
    copy_suffix: " copy",
    name: "Name",
    load: "Load again",
    same: "Plays as saved.",
    differs: "Changed since: \"Overwrite\" keeps the settings playing now.",
    saved: "Saved.",
    col_preset: "preset",
    col_now: "playing now",
    rows: ["Chord set", "Rhythm", "Variation (Shift)", "Tempo", "Trigger", "Chord change", "Attack", "Pluck point", "Scale", "Capo / 7ths"],
    diatonic: "Diatonic (auto)",
    pick: "pick",
    finger: "finger",
    capo: "capo",
    seventh: "7ths",
    empty: ["No presets yet.", "\"+ From now\" keeps what plays now: chord set, rhythm, tempo, trigger, touch, scale."],
    choose: "Click a preset on the left to load it.",
    help: [
        "Click a preset to load it.  \"+ From now\" / \"Overwrite\" keep the settings playing now.",
        "A chord set's own rhythm and variation per chord come with the set.  Touch: wheel = attack, Shift + wheel = pluck point.",
        "{prev} / {next} = previous / next preset while playing.",
    ],
    missing: "not found",
};

pub const KO: PText = PText {
    new_preset: "+ 지금 설정으로",
    overwrite: "덮어쓰기",
    duplicate: "복제",
    delete: "삭제",
    reset: "기본값 복원",
    reset_confirm: "한 번 더: 복원",
    preset: "프리셋",
    copy_suffix: " 복사본",
    name: "이름",
    load: "다시 불러오기",
    same: "저장한 그대로입니다.",
    differs: "불러온 뒤 바뀌었습니다. \"덮어쓰기\"는 지금 설정을 이 프리셋에 저장합니다.",
    saved: "저장했습니다.",
    col_preset: "프리셋",
    col_now: "지금",
    rows: ["코드 세트", "리듬", "변주 (Shift)", "템포", "트리거", "코드 바꾸는 시점", "어택", "튕기는 위치", "스케일", "카포 / 7화음"],
    diatonic: "다이어토닉 (자동)",
    pick: "피크",
    finger: "손가락",
    capo: "카포",
    seventh: "7화음",
    empty: ["프리셋이 없습니다.", "\"+ 지금 설정으로\"는 지금 연주 설정(코드 세트, 리듬, 템포, 트리거, 터치, 스케일)을 저장합니다."],
    choose: "왼쪽에서 프리셋을 클릭하면 불러옵니다.",
    help: [
        "프리셋을 클릭하면 불러옵니다.  \"+ 지금 설정으로\" / \"덮어쓰기\"는 지금 연주 중인 설정을 저장합니다.",
        "코드 세트의 코드별 리듬과 변주는 세트와 함께 옵니다.  터치: 휠 = 어택, Shift + 휠 = 튕기는 위치.",
        "연주 중 {prev} / {next} = 이전 / 다음 프리셋.",
    ],
    missing: "없음",
};

pub fn ptext(lang: Lang) -> &'static PText {
    match lang {
        Lang::En => &EN,
        Lang::Ko => &KO,
    }
}

/// Font size in the name field.
const FIELD_SIZE: u16 = 19;

/// What happened in the presets tab this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PresetOutcome {
    pub closed: bool,
    /// The bank changed: save it.
    pub changed: bool,
    /// Load this preset.
    pub load: Option<usize>,
}

#[derive(Default)]
pub struct PresetEditor {
    editing: bool,
    edit: TextEdit,
    scroll: usize,
    confirm_reset: bool,
    /// A short message under the load button, and until when.
    note: Option<(String, f64)>,
}

struct PsLayout {
    panel: Rect,
    close: Rect,
    list: Rect,
    row_h: f32,
    visible: usize,
    new_preset: Rect,
    overwrite: Rect,
    dup: Rect,
    del: Rect,
    reset: Rect,
    x0: f32,
    right: f32,
    name: Rect,
    load: Rect,
    table_y: f32,
    col_preset: f32,
    col_now: f32,
    help_y: f32,
}

fn ps_layout() -> PsLayout {
    let panel = popup_panel();
    let close = popup_close(panel);
    let lx = panel.x + 16.0;
    let top = panel.y + 60.0;
    let (row_h, btn_h) = (30.0, 30.0);
    let list_h = (panel.h - 60.0 - 2.0 * (btn_h + 8.0) - 24.0).max(row_h * 3.0);
    let visible = (list_h / row_h).floor() as usize;
    let list = Rect::new(lx, top, 280.0, visible as f32 * row_h);
    let by = list.bottom() + 10.0;
    let new_preset = Rect::new(lx, by, 150.0, btn_h);
    let overwrite = Rect::new(lx + 156.0, by, 124.0, btn_h);
    let by2 = by + btn_h + 8.0;
    let dup = Rect::new(lx, by2, 84.0, btn_h);
    let del = Rect::new(lx + 90.0, by2, 72.0, btn_h);
    let reset = Rect::new(lx + 168.0, by2, 112.0, btn_h);
    let x0 = list.right() + 26.0;
    let right = panel.right() - 18.0;
    let name = Rect::new(x0 + 60.0, top, 340.0, 32.0);
    let load = Rect::new(x0, top + 48.0, 170.0, 34.0);
    let table_y = load.bottom() + 40.0;
    let col_preset = x0 + 180.0;
    let col_now = col_preset + ((right - col_preset) / 2.0).max(200.0);
    let help_y = table_y + 34.0 + 10.0 * 30.0 + 26.0;
    PsLayout { panel, close, list, row_h, visible, new_preset, overwrite, dup, del, reset, x0, right, name, load, table_y, col_preset, col_now, help_y }
}

/// One preset's settings as shown in the table, row by row; `true` marks a
/// name that no set or template has any more.
fn rows(p: &Preset, chords: &ChordBank, rhythm: &RhythmBank, lang: Lang) -> [(String, bool); 10] {
    let tx = ptext(lang);
    let rt = rtext(lang);
    let ti = Trigger::ALL.iter().position(|t| *t == p.trigger).unwrap_or(0);
    let ci = ChangeAt::ALL.iter().position(|c| *c == p.change).unwrap_or(0);
    let tpl = |n: &str| (n.to_owned(), rhythm.index_of(n).is_none());
    let set = match &p.chords {
        None => (tx.diatonic.to_owned(), false),
        Some(n) => (n.clone(), chords.index_of(n).is_none()),
    };
    let var = match &p.variation {
        None => (rt.no_variation.to_owned(), false),
        Some(n) => tpl(n),
    };
    let kind = if p.hardness >= 0.4 { tx.pick } else { tx.finger };
    let mut capo = if p.capo > 0 { format!("{} {}", tx.capo, p.capo) } else { "-".to_owned() };
    if p.seventh {
        capo += &format!("  ·  {}", tx.seventh);
    }
    [
        set,
        tpl(&p.template),
        var,
        (format!("{:.0} BPM", p.bpm), false),
        (rt.triggers[ti].to_owned(), false),
        (rt.changes[ci].to_owned(), false),
        (format!("{:.2}  ({kind})", p.hardness), false),
        (format!("{:.2}", p.pluck), false),
        (p.scale.name(), false),
        (capo, false),
    ]
}

impl PresetEditor {
    /// True while typing (the app should not read its keys then).
    pub fn typing(&self) -> bool {
        self.editing
    }

    /// Show `msg` under the load button for a few seconds.
    pub fn flash(&mut self, msg: &str) {
        self.note = Some((msg.to_owned(), get_time() + 4.0));
    }

    fn begin(&mut self, text: &str, r: Rect, x: Option<f32>, measure: &dyn Fn(&str, u16) -> f32) {
        if !self.editing {
            self.editing = true;
            self.edit = TextEdit::begin(text, text_box(r), x, &|s| measure(s, FIELD_SIZE));
        }
    }

    /// `current`: the settings playing now (what "+ From now" and
    /// "Overwrite" keep). `measure(text, size)`: the app's text width.
    pub fn update(&mut self, bank: &mut PresetBank, current: &Preset, lang: Lang, measure: &dyn Fn(&str, u16) -> f32) -> PresetOutcome {
        let tx = ptext(lang);
        let mut o = PresetOutcome::default();
        let l = ps_layout();
        let m = mouse();

        // ---- typing the name ----
        if self.editing {
            let mut done = true;
            if let Some(p) = bank.selected.and_then(|i| bank.presets.get_mut(i)) {
                let r = self.edit.update(&mut p.name, 32, text_box(l.name), &|s| measure(s, FIELD_SIZE));
                (o.changed, done) = (r.changed, r.done);
            }
            if done {
                self.editing = false;
                return o;
            }
        } else if is_key_pressed(KeyCode::Escape) {
            o.closed = true;
            return o;
        }

        // ---- list scrolling ----
        let n = bank.presets.len();
        let wheel = mouse_wheel().1;
        if wheel != 0.0 && l.list.contains(m) {
            if wheel > 0.0 {
                self.scroll = self.scroll.saturating_sub(1);
            } else {
                self.scroll += 1;
            }
        }
        self.scroll = self.scroll.min(n.saturating_sub(l.visible));

        if !is_mouse_button_pressed(MouseButton::Left) {
            return o;
        }
        if self.editing && !l.name.contains(m) {
            self.editing = false;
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
            if i < n {
                bank.selected = Some(i);
                self.editing = false;
                o.load = Some(i);
            }
            return o;
        }
        if l.new_preset.contains(m) {
            let mut p = current.clone();
            p.name = format!("{} {}", tx.preset, n + 1);
            bank.presets.push(p);
            bank.selected = Some(n);
            self.scroll = (n + 1).saturating_sub(l.visible);
            self.editing = false;
            let name = bank.presets[n].name.clone();
            self.begin(&name, l.name, None, measure);
            o.changed = true;
            return o;
        }
        if l.overwrite.contains(m) {
            if let Some(p) = bank.selected.and_then(|i| bank.presets.get_mut(i)) {
                *p = Preset { name: p.name.clone(), ..current.clone() };
                self.flash(tx.saved);
                o.changed = true;
            }
            return o;
        }
        if l.dup.contains(m) {
            if let Some(i) = bank.selected.filter(|i| *i < n) {
                let mut copy = bank.presets[i].clone();
                copy.name.push_str(tx.copy_suffix);
                bank.presets.insert(i + 1, copy);
                bank.selected = Some(i + 1);
                o.changed = true;
            }
            return o;
        }
        if l.del.contains(m) {
            if let Some(i) = bank.selected.filter(|i| *i < n) {
                bank.presets.remove(i);
                bank.selected = if bank.presets.is_empty() { None } else { Some(i.min(bank.presets.len() - 1)) };
                o.changed = true;
            }
            return o;
        }
        if l.reset.contains(m) {
            if self.confirm_reset {
                *bank = PresetBank::defaults(lang);
                self.scroll = 0;
                self.confirm_reset = false;
                o.changed = true;
            } else {
                self.confirm_reset = true;
            }
            return o;
        }
        let Some(p) = bank.selected.and_then(|i| bank.presets.get(i)) else { return o };
        if l.name.contains(m) {
            let name = p.name.clone();
            self.begin(&name, l.name, Some(m.x), measure);
            return o;
        }
        if l.load.contains(m) {
            o.load = bank.selected;
        }
        o
    }

    /// `keys`: the previous / next preset keys' labels.
    pub fn draw(&self, bank: &PresetBank, current: &Preset, chords: &ChordBank, rhythm: &RhythmBank, lang: Lang, ui: &Ui, keys: (&str, &str)) {
        let tx = ptext(lang);
        let l = ps_layout();
        let m = mouse();
        draw_popup(ui, lang, TAB_PRESETS);
        let light = Color::from_rgba(200, 188, 170, 255);

        // ---- list ----
        draw_rectangle(l.list.x, l.list.y, l.list.w, l.list.h, Color::from_rgba(22, 19, 17, 255));
        for (k, p) in bank.presets.iter().enumerate().skip(self.scroll).take(l.visible) {
            let y = l.list.y + (k - self.scroll) as f32 * l.row_h;
            let r = Rect::new(l.list.x, y, l.list.w, l.row_h);
            if bank.selected == Some(k) {
                draw_rectangle(r.x, r.y, r.w, r.h, Color::from_rgba(120, 76, 34, 255));
            } else if r.contains(m) {
                draw_rectangle(r.x, r.y, r.w, r.h, Color::from_rgba(56, 50, 44, 255));
            }
            let bpm = format!("{:.0}", p.bpm);
            let bw = (ui.measure)(&bpm, 14);
            let shown = fit(ui, &p.name, 17, r.w - 24.0 - bw - 10.0);
            (ui.text)(&shown, r.x + 12.0, y + 21.0, 17.0, WHITE);
            (ui.text)(&bpm, r.right() - bw - 8.0, y + 20.0, 14.0, Color::from_rgba(190, 175, 155, 255));
        }
        if bank.presets.len() > l.visible {
            let frac = l.visible as f32 / bank.presets.len() as f32;
            let off = self.scroll as f32 / bank.presets.len() as f32;
            draw_rectangle(l.list.right() - 4.0, l.list.y + off * l.list.h, 3.0, frac * l.list.h, DIM);
        }
        let chosen = bank.current();
        button(ui, l.new_preset, tx.new_preset, false, true, 16.0);
        button(ui, l.overwrite, tx.overwrite, false, chosen.is_some(), 16.0);
        button(ui, l.dup, tx.duplicate, false, chosen.is_some(), 16.0);
        button(ui, l.del, tx.delete, false, chosen.is_some(), 16.0);
        button(ui, l.reset, if self.confirm_reset { tx.reset_confirm } else { tx.reset }, self.confirm_reset, true, 15.0);

        let fill = |s: &str| s.replace("{prev}", keys.0).replace("{next}", keys.1);
        let help = |y: f32| {
            for (k, line) in tx.help.iter().enumerate() {
                (ui.text)(&fill(line), l.x0, y + k as f32 * 22.0, 15.0, light);
            }
        };
        if bank.presets.is_empty() {
            for (k, line) in tx.empty.iter().enumerate() {
                (ui.text)(line, l.x0, l.list.y + 24.0 + k as f32 * 28.0, 17.0, light);
            }
        }
        let Some(p) = chosen else {
            if !bank.presets.is_empty() {
                (ui.text)(tx.choose, l.x0, l.list.y + 24.0, 17.0, light);
            }
            // what plays now, to keep with "+ From now"
            self.draw_table(&l, None, current, chords, rhythm, lang, ui);
            help(l.help_y);
            return;
        };

        // ---- name, load, saved or changed ----
        (ui.text)(tx.name, l.x0, l.name.y + 22.0, 17.0, GRAY);
        draw_rectangle(l.name.x, l.name.y, l.name.w, l.name.h, Color::from_rgba(16, 14, 12, 255));
        draw_rectangle_lines(l.name.x, l.name.y, l.name.w, l.name.h, 1.5, if self.editing { ACCENT } else { DIM });
        draw_field_text(ui, l.name, &p.name, FIELD_SIZE as f32, self.editing.then_some(&self.edit));
        button(ui, l.load, tx.load, false, true, 17.0);
        let same = p.same_settings(current);
        let note = self.note.as_ref().filter(|(_, until)| get_time() < *until).map(|(s, _)| s.as_str());
        let (msg, col) = match note {
            Some(s) => (s, Color::from_rgba(150, 220, 150, 255)),
            None if same => (tx.same, Color::from_rgba(150, 220, 150, 255)),
            None => (tx.differs, ACCENT),
        };
        let msg = fit(ui, msg, 16, l.right - l.load.right() - 20.0);
        (ui.text)(&msg, l.load.right() + 16.0, l.load.y + 23.0, 16.0, col);

        self.draw_table(&l, Some(p), current, chords, rhythm, lang, ui);
        help(l.help_y);
    }

    /// The preset (if one is chosen) beside what plays now, row by row;
    /// what plays now is lit where it differs.
    #[allow(clippy::too_many_arguments)]
    fn draw_table(&self, l: &PsLayout, p: Option<&Preset>, current: &Preset, chords: &ChordBank, rhythm: &RhythmBank, lang: Lang, ui: &Ui) {
        let tx = ptext(lang);
        let y0 = l.table_y;
        if p.is_some() {
            (ui.text)(tx.col_preset, l.col_preset, y0, 15.0, GOLD);
        }
        (ui.text)(tx.col_now, l.col_now, y0, 15.0, GOLD);
        draw_line(l.x0, y0 + 10.0, l.right, y0 + 10.0, 1.0, Color::from_rgba(255, 255, 255, 30));
        let saved = p.map(|p| rows(p, chords, rhythm, lang));
        let now = rows(current, chords, rhythm, lang);
        let col_w = l.col_now - l.col_preset - 16.0;
        for (k, (label, (b, _))) in tx.rows.iter().zip(now).enumerate() {
            let y = y0 + 34.0 + k as f32 * 30.0;
            if k % 2 == 1 {
                draw_rectangle(l.x0, y - 20.0, l.right - l.x0, 30.0, Color::from_rgba(255, 255, 255, 8));
            }
            (ui.text)(label, l.x0, y, 16.0, GRAY);
            let mut differs = false;
            if let Some((a, gone)) = saved.as_ref().map(|r| r[k].clone()) {
                differs = !gone && a != b;
                let a = if gone { format!("{a} ({})", tx.missing) } else { a };
                let ac = if gone { Color::from_rgba(240, 120, 100, 255) } else { WHITE };
                (ui.text)(&fit(ui, &a, 17, col_w), l.col_preset, y, 17.0, ac);
            }
            let bc = if differs { ACCENT } else if p.is_some() { DIM } else { WHITE };
            (ui.text)(&fit(ui, &b, 17, l.right - l.col_now), l.col_now, y, 17.0, bc);
        }
    }
}
