//! Pedalboard UI: the strip of pedals on the main screen and the large
//! board editor - a device browser, the board with its cables, presets.
//!
//! Both views share the pedal faces (knobs, treadle, LED, footswitch) and
//! the hand gestures: drag a knob (Shift = fine), wheel it, double-click it
//! for its default, drag a treadle, drag a pedal to move it in the chain.
//!
//! VST3 plugins are listed in the editor's browser; a plugin pedal gets two
//! more actions: its own editor window and the knob-assignment list.

use macroquad::prelude::*;

use super::board::{BoardBank, BoardShared, CATS, Cat, Device, KINDS, Kind, MAX_DEVICES, MAX_KNOBS};
use super::plugdev::{add_known_plugin, known_instruments, known_plugins, rescan_plugins};
use super::rhythm_ui::{ACCENT, Ui, button, draw_field_text, fit, text_box};
use crate::textedit::TextEdit;
use crate::i18n::Lang;
use crate::vsthost::PluginInfo;

// ===========================================================================
// text
// ===========================================================================

pub struct BText {
    pub title: &'static str,
    pub add: &'static str,
    pub edit: &'static str,
    pub input: &'static str,
    pub output: &'static str,
    pub limiter: &'static str,
    pub push: &'static str,
    pub save: &'static str,
    pub save_as: &'static str,
    pub delete: &'static str,
    pub confirm_delete: &'static str,
    pub close: &'static str,
    pub devices: &'static str,
    pub browser_hint: &'static str,
    pub earlier: &'static str,
    pub later: &'static str,
    pub duplicate: &'static str,
    pub remove: &'static str,
    pub reset: &'static str,
    pub turn_on: &'static str,
    pub turn_off: &'static str,
    pub full: &'static str,
    pub empty: &'static str,
    pub new_name: &'static str,
    pub no_select: &'static str,
    pub saved: &'static str,
    pub off: &'static str,
    pub rename: &'static str,
    pub custom: &'static str,
    pub vst_rescan: &'static str,
    pub vst_open: &'static str,
    pub vst_none: &'static str,
    pub vst_found: &'static str,
    pub plugin_ui: &'static str,
    pub params: &'static str,
    pub params_hint: &'static str,
    pub missing: &'static str,
    pub model: &'static str,
    pub model_desc: &'static str,
    pub source_ui: &'static str,
    pub inst_desc: &'static str,
    pub inst_added: &'static str,
    pub help: [&'static str; 2],
}

pub const EN: BText = BText {
    title: "PEDALBOARD",
    add: "+ Add",
    edit: "Board",
    input: "IN",
    output: "OUT",
    limiter: "LIMITER",
    push: "Push",
    save: "Save",
    save_as: "Save as new",
    delete: "Delete",
    confirm_delete: "Click again",
    close: "Close",
    devices: "DEVICES",
    browser_hint: "click = add, or drag onto the board",
    earlier: "Earlier",
    later: "Later",
    duplicate: "Duplicate",
    remove: "Remove",
    reset: "Reset knobs",
    turn_on: "Turn on",
    turn_off: "Turn off",
    full: "The board is full (16 devices)",
    empty: "Empty board - add devices from the list on the left.",
    new_name: "My board",
    no_select: "Click a pedal to select it.",
    saved: "Saved",
    off: "off",
    rename: "click to rename",
    custom: "Custom board",
    vst_rescan: "Search again",
    vst_open: "Open .vst3 file...",
    vst_none: "Put .vst3 plugins in plugins/",
    vst_found: "VST3 effects found",
    plugin_ui: "Plugin window",
    params: "Knobs...",
    params_hint: "1-6 = put the parameter on that knob, click a lit number again = take it off. Esc = close",
    missing: "plugin missing",
    model: "Physical model (built in)",
    model_desc: "Six waveguide strings on one bridge and a modal body: the guitar's own sound",
    source_ui: "Instrument window",
    inst_desc: "VST3 instrument: what you play goes to it as MIDI notes",
    inst_added: "added to the sound sources",
    help: [
        "KNOBS drag (Shift = fine) | wheel | double-click = default    PEDALS drag = move in the chain | LED / footswitch = on/off | right-click = menu",
        "The keyboard still plays (chords, strums, auto rhythm) while the board is open | Del = remove the selected pedal | Esc / {board_editor} = close",
    ],
};

pub const KO: BText = BText {
    title: "페달보드",
    add: "+ 장비",
    edit: "보드 편집",
    input: "입력",
    output: "출력",
    limiter: "리미터",
    push: "푸시",
    save: "저장",
    save_as: "새로 저장",
    delete: "삭제",
    confirm_delete: "한 번 더 클릭",
    close: "닫기",
    devices: "장비 목록",
    browser_hint: "클릭 = 추가, 보드로 끌어다 놓기도 됩니다",
    earlier: "앞으로",
    later: "뒤로",
    duplicate: "복제",
    remove: "제거",
    reset: "노브 초기화",
    turn_on: "켜기",
    turn_off: "끄기",
    full: "보드가 꽉 찼습니다 (최대 16개)",
    empty: "빈 보드입니다. 왼쪽 목록에서 장비를 추가하세요.",
    new_name: "내 보드",
    no_select: "페달을 클릭해 선택하세요.",
    saved: "저장했습니다",
    off: "꺼짐",
    rename: "클릭해서 이름 바꾸기",
    custom: "사용자 보드",
    vst_rescan: "다시 검색",
    vst_open: ".vst3 파일 열기...",
    vst_none: "plugins 폴더에 .vst3를 넣으세요",
    vst_found: "개의 VST3 이펙트를 찾았습니다",
    plugin_ui: "플러그인 화면",
    params: "노브 지정...",
    params_hint: "1~6 = 그 노브에 파라미터 지정 · 켜진 번호 다시 클릭 = 빼기 · Esc = 닫기",
    missing: "플러그인 없음",
    model: "물리 모델 (내장)",
    model_desc: "한 브리지에 걸린 웨이브가이드 현 6개 + 몸통 공명: 기본 소리",
    source_ui: "음원 화면",
    inst_desc: "VST3 가상악기: 연주가 MIDI 노트로 전달됩니다",
    inst_added: "음원 목록에 추가했습니다",
    help: [
        "노브: 드래그 (Shift = 미세 조정) · 휠 · 더블클릭 = 기본값    페달: 끌어서 순서 바꾸기 · LED/풋스위치 = 켬/끔 · 오른쪽 클릭 = 메뉴",
        "보드를 연 채로도 키보드 연주 (코드 · 스트럼 · 자동 리듬) 그대로 | Del = 선택한 페달 제거 | Esc / {board_editor} = 닫기",
    ],
};

pub fn btext(lang: Lang) -> &'static BText {
    match lang {
        Lang::En => &EN,
        Lang::Ko => &KO,
    }
}

// ===========================================================================
// pedal faces
// ===========================================================================

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Size {
    Small,
    Large,
}

/// Height of a pedal in the editor.
pub const LARGE_H: f32 = 236.0;
const GOLD: Color = Color::new(0.94, 0.78, 0.51, 1.0);
const DIM: Color = Color::new(0.47, 0.44, 0.41, 1.0);
const PANEL: Color = Color::new(0.11, 0.095, 0.085, 0.985);

/// Where the parts of one pedal are.
#[derive(Clone, Debug)]
pub struct Face {
    pub rect: Rect,
    /// (knob index, centre, radius)
    pub knobs: Vec<(usize, Vec2, f32)>,
    /// The expression treadle (knob index, area).
    pub treadle: Option<(usize, Rect)>,
    pub led: Vec2,
    /// The big footswitch (editor, pedals without a treadle).
    pub switch: Option<(Vec2, f32)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    Knob(usize),
    Treadle(usize),
    Switch,
    Body,
}

fn large_cols(n: usize) -> usize {
    match n {
        0..=3 => n.max(1),
        4 => 2,
        _ => 3,
    }
}

/// What decides a pedal's face: knobs, treadle, and wide knob spacing
/// (plugins: their parameter names are longer than a pedal's).
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub n: usize,
    pub treadle: bool,
    pub wide: bool,
}

impl Look {
    pub fn of(d: &Device) -> Self {
        Self { n: d.knob_count(), treadle: d.treadle(), wide: d.plugin.is_some() }
    }
    pub fn kind(k: Kind) -> Self {
        Self { n: k.knob_count(), treadle: k.spec().treadle, wide: false }
    }
    fn small_step(self) -> f32 {
        if self.wide { 50.0 } else { 38.0 }
    }
    fn large_step(self) -> f32 {
        if self.wide { 84.0 } else { 64.0 }
    }
}

pub fn pedal_width(d: &Device, size: Size) -> f32 {
    width_for(Look::of(d), size)
}

pub fn width_for(look: Look, size: Size) -> f32 {
    let n = look.n;
    match (size, look.treadle) {
        (Size::Small, false) => (16.0 + look.small_step() * n as f32).max(72.0),
        (Size::Small, true) => (50.0 + 40.0 * (n - 1) as f32).max(70.0),
        (Size::Large, false) => (56.0 + look.large_step() * large_cols(n) as f32).max(132.0),
        (Size::Large, true) => (56.0 + 60.0 * (n - 1) as f32).max(132.0),
    }
}

pub fn face(d: &Device, r: Rect, size: Size) -> Face {
    face_for(Look::of(d), r, size)
}

pub fn face_for(look: Look, r: Rect, size: Size) -> Face {
    let (n, treadle) = (look.n, look.treadle);
    let mut knobs = Vec::new();
    let mut tr = None;
    let mut switch = None;
    match size {
        Size::Small => {
            let cy = r.y + 50.0;
            let rad = 12.5;
            if treadle {
                let tw = if n == 1 { r.w - 28.0 } else { 26.0 };
                tr = Some((0, Rect::new(r.x + 12.0, r.y + 24.0, tw, r.h - 32.0)));
                let x0 = r.x + 12.0 + tw + 4.0;
                let sp = (r.right() - 6.0 - x0) / (n - 1).max(1) as f32;
                for k in 1..n {
                    knobs.push((k, vec2(x0 + sp * (k as f32 - 0.5), cy), rad));
                }
            } else {
                let sp = (r.w - 16.0) / n as f32;
                for k in 0..n {
                    knobs.push((k, vec2(r.x + 8.0 + sp * (k as f32 + 0.5), cy), rad));
                }
            }
        }
        Size::Large => {
            let cx = r.x + r.w / 2.0;
            if treadle {
                let extra = n - 1;
                for k in 1..n {
                    let off = (k as f32 - 1.0) - (extra as f32 - 1.0) / 2.0;
                    knobs.push((k, vec2(cx + off * 60.0, r.y + 66.0), 16.0));
                }
                let top = if extra > 0 { r.y + 124.0 } else { r.y + 40.0 };
                tr = Some((0, Rect::new(r.x + 20.0, top, r.w - 40.0, r.bottom() - 12.0 - top)));
            } else {
                let cols = large_cols(n);
                let rows = n.div_ceil(cols);
                for k in 0..n {
                    let row = k / cols;
                    let in_row = if row + 1 == rows { n - row * cols } else { cols };
                    let col = k % cols;
                    let off = col as f32 - (in_row as f32 - 1.0) / 2.0;
                    knobs.push((k, vec2(cx + off * look.large_step(), r.y + 66.0 + row as f32 * 78.0), 19.0));
                }
                switch = Some((vec2(cx, r.bottom() - 24.0), 14.0));
            }
        }
    }
    let led = match size {
        Size::Small => vec2(r.right() - 10.0, r.y + 11.0),
        Size::Large => vec2(r.right() - 16.0, r.y + 16.0),
    };
    Face { rect: r, knobs, treadle: tr, led, switch }
}

impl Face {
    pub fn part_at(&self, m: Vec2) -> Option<Part> {
        if !self.rect.contains(m) {
            return None;
        }
        if let Some(&(k, _, _)) = self.knobs.iter().find(|(_, c, r)| c.distance(m) <= r + 5.0) {
            return Some(Part::Knob(k));
        }
        if let Some((k, r)) = self.treadle {
            if r.contains(m) {
                return Some(Part::Treadle(k));
            }
        }
        if self.led.distance(m) <= 11.0 || self.switch.is_some_and(|(c, r)| c.distance(m) <= r + 6.0) {
            return Some(Part::Switch);
        }
        Some(Part::Body)
    }
}

fn mouse() -> Vec2 {
    mouse_position().into()
}

fn shift() -> bool {
    is_key_down(KeyCode::LeftShift) || is_key_down(KeyCode::RightShift)
}

fn rgb(c: (u8, u8, u8), k: f32) -> Color {
    Color::new(c.0 as f32 / 255.0 * k, c.1 as f32 / 255.0 * k, c.2 as f32 / 255.0 * k, 1.0)
}

/// Dark text on bright enclosures.
fn ink(c: (u8, u8, u8), on: bool) -> Color {
    let lum = (0.3 * c.0 as f32 + 0.59 * c.1 as f32 + 0.11 * c.2 as f32) / 255.0;
    match (lum > 0.55, on) {
        (true, true) => Color::from_rgba(24, 20, 18, 255),
        (true, false) => Color::from_rgba(40, 36, 32, 255),
        (false, true) => WHITE,
        (false, false) => Color::from_rgba(170, 160, 150, 255),
    }
}

fn clip(r: Option<Rect>) {
    let gl = unsafe { get_internal_gl() };
    gl.quad_gl.scissor(r.map(|r| (r.x.max(0.0) as i32, r.y.max(0.0) as i32, r.w.max(0.0) as i32, r.h.max(0.0) as i32)));
}

fn arc(c: Vec2, r: f32, a0: f32, a1: f32, thick: f32, col: Color) {
    let n = (((a1 - a0).abs() / 9.0).ceil() as usize).max(1);
    for i in 0..n {
        let t0 = (a0 + (a1 - a0) * i as f32 / n as f32).to_radians();
        let t1 = (a0 + (a1 - a0) * (i + 1) as f32 / n as f32).to_radians();
        draw_line(c.x + r * t0.cos(), c.y + r * t0.sin(), c.x + r * t1.cos(), c.y + r * t1.sin(), thick, col);
    }
}

/// A knob: value ring from 7 o'clock to 5 o'clock, pointer, label under it.
fn draw_knob(ui: &Ui, c: Vec2, rad: f32, v: f32, active: bool, accent: Color, label: &str, value: Option<&str>, label_col: Color, size: Size) {
    let a = 135.0 + 270.0 * v;
    arc(c, rad + 4.0, 135.0, 405.0, 2.0, Color::new(0.0, 0.0, 0.0, 0.45));
    if v > 0.004 {
        arc(c, rad + 4.0, 135.0, a, 2.5, accent);
    }
    draw_circle(c.x, c.y + 1.5, rad + 1.0, Color::from_rgba(8, 7, 6, 200));
    let cap = if active { Color::from_rgba(104, 98, 92, 255) } else { Color::from_rgba(54, 50, 46, 255) };
    draw_circle(c.x, c.y, rad, cap);
    draw_circle(c.x, c.y, rad * 0.62, Color::from_rgba(74, 70, 64, 255));
    let t = a.to_radians();
    draw_line(c.x + rad * 0.25 * t.cos(), c.y + rad * 0.25 * t.sin(), c.x + rad * 0.92 * t.cos(), c.y + rad * 0.92 * t.sin(), 3.0, Color::from_rgba(250, 240, 220, 255));
    let (ls, ly) = match size {
        Size::Small => (11.0, c.y + rad + 17.0),
        Size::Large => (14.0, c.y + rad + 19.0),
    };
    let lw = (ui.measure)(label, ls as u16);
    (ui.text)(label, c.x - lw / 2.0, ly, ls, label_col);
    if let Some(s) = value {
        let vs = ls - 1.0;
        let vw = (ui.measure)(s, vs as u16);
        let y = match size {
            Size::Small => c.y - rad - 4.0,
            Size::Large => ly + 14.0,
        };
        if size == Size::Small {
            draw_rectangle(c.x - vw / 2.0 - 3.0, y - vs + 1.0, vw + 6.0, vs + 3.0, Color::from_rgba(20, 18, 16, 230));
        }
        (ui.text)(s, c.x - vw / 2.0, y, vs, if active { YELLOW } else { Color::new(label_col.r, label_col.g, label_col.b, 0.8) });
    }
}

/// An expression treadle: rubber plate, filled up to the position.
fn draw_treadle(ui: &Ui, r: Rect, v: f32, active: bool, on: bool, value: &str, size: Size) {
    draw_rectangle(r.x - 2.0, r.y - 2.0, r.w + 4.0, r.h + 4.0, Color::from_rgba(10, 9, 8, 255));
    draw_rectangle(r.x, r.y, r.w, r.h, Color::from_rgba(30, 28, 26, 255));
    let fill = r.h * v;
    let col = if on { Color::from_rgba(78, 74, 70, 255) } else { Color::from_rgba(52, 50, 48, 255) };
    draw_rectangle(r.x, r.bottom() - fill, r.w, fill, col);
    // rubber grip lines
    let mut y = r.y + 6.0;
    while y < r.bottom() - 3.0 {
        draw_line(r.x + 4.0, y, r.right() - 4.0, y, 1.0, Color::from_rgba(0, 0, 0, 90));
        y += 7.0;
    }
    let ty = r.bottom() - fill;
    draw_line(r.x, ty, r.right(), ty, if active { 3.0 } else { 2.0 }, if active { YELLOW } else { GOLD });
    let s = if size == Size::Large { 14.0 } else { 11.0 };
    let w = (ui.measure)(value, s as u16);
    if r.w >= w + 4.0 {
        (ui.text)(value, r.x + (r.w - w) / 2.0, r.bottom() - 5.0, s, Color::from_rgba(230, 220, 200, 230));
    }
}

/// What is being touched on a pedal (for highlighting).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Hot {
    pub id: u32,
    pub part: Part,
    pub grabbed: bool,
}

fn level_bar(x: f32, y: f32, w: f32, h: f32, level: f32) {
    draw_rectangle(x, y, w, h, Color::from_rgba(18, 16, 14, 255));
    let db = 20.0 * level.max(1e-5).log10();
    let f = ((db + 48.0) / 48.0).clamp(0.0, 1.0);
    let col = if db > -1.0 {
        RED
    } else if db > -9.0 {
        Color::from_rgba(240, 200, 60, 255)
    } else {
        Color::from_rgba(90, 200, 100, 255)
    };
    if w >= h {
        draw_rectangle(x, y, w * f, h, col);
    } else {
        draw_rectangle(x, y + h * (1.0 - f), w, h * f, col);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_pedal(ui: &Ui, d: &Device, f: &Face, size: Size, lang: Lang, hot: Option<Hot>, key: Option<&str>, selected: bool) {
    let color = d.color();
    let on = d.params.on();
    let r = f.rect;
    let body = rgb(color, if on { 1.0 } else { 0.5 });
    // shadow, enclosure, bevel
    draw_rectangle(r.x + 3.0, r.y + 4.0, r.w, r.h, Color::from_rgba(0, 0, 0, 110));
    draw_rectangle(r.x, r.y, r.w, r.h, body);
    draw_rectangle(r.x, r.y, r.w, 3.0, Color::new(1.0, 1.0, 1.0, if on { 0.18 } else { 0.08 }));
    let edge = if selected {
        GOLD
    } else if on {
        Color::from_rgba(230, 220, 200, 200)
    } else {
        Color::from_rgba(70, 64, 58, 255)
    };
    draw_rectangle_lines(r.x, r.y, r.w, r.h, if selected { 3.0 } else { 2.0 }, edge);
    let text_col = ink(color, on);
    // name (and the slot's key)
    let (ns, ny, name) = match size {
        Size::Small => (14.0, r.y + 17.0, d.short(lang)),
        Size::Large => (17.0, r.y + 24.0, d.name(lang)),
    };
    let avail = r.w - 30.0;
    let name = fit(ui, &name, ns as u16, avail);
    let nw = (ui.text)(&name, r.x + 8.0, ny, ns, text_col);
    if let Some(k) = key {
        if nw + (ui.measure)(k, 11) + 14.0 < avail + 6.0 {
            (ui.text)(k, r.x + 13.0 + nw, ny - 1.0, 11.0, Color::new(text_col.r, text_col.g, text_col.b, 0.55));
        }
    }
    // LED: lit when on, brighter with the signal
    let lv = d.params.level.get();
    let glow = (0.55 + 0.45 * (lv * 3.0).min(1.0)) * if on { 1.0 } else { 0.0 };
    let led = if on { Color::new(1.0, 0.24 + 0.2 * glow, 0.2, 1.0) } else { Color::from_rgba(70, 30, 28, 255) };
    let lr = if size == Size::Large { 6.0 } else { 4.5 };
    if on {
        draw_circle(f.led.x, f.led.y, lr + 4.0 * glow, Color::new(1.0, 0.3, 0.2, 0.25));
    }
    draw_circle(f.led.x, f.led.y, lr, led);
    let accent = if on { Color::from_rgba(255, 196, 90, 255) } else { Color::from_rgba(140, 120, 90, 255) };
    for &(k, c, rad) in &f.knobs {
        let v = d.params.knob(k);
        let active = hot.is_some_and(|h| h.id == d.id && h.part == Part::Knob(k));
        let show = size == Size::Large || active;
        let readout = if show { d.readout(k, v) } else { String::new() };
        let look = Look::of(d);
        let room = match size {
            Size::Large => look.large_step() - 4.0,
            Size::Small => look.small_step() - 4.0,
        };
        let label = fit(ui, &d.knob_name(k, lang), if size == Size::Large { 14 } else { 11 }, room);
        draw_knob(ui, c, rad, v, active, accent, &label, show.then_some(readout.as_str()), text_col, size);
    }
    if let Some((k, tr)) = f.treadle {
        let v = d.params.knob(k);
        let active = hot.is_some_and(|h| h.id == d.id && h.part == Part::Treadle(k));
        draw_treadle(ui, tr, v, active, on, &d.readout(k, v), size);
    }
    // a plugin that couldn't be loaded
    if d.plugin.as_ref().is_some_and(|p| !p.loaded()) {
        let s = btext(lang).missing;
        let fs = if size == Size::Large { 14.0 } else { 11.0 };
        let y = if size == Size::Large { r.y + 50.0 } else { r.y + 34.0 };
        (ui.text)(&fit(ui, s, fs as u16, r.w - 12.0), r.x + 8.0, y, fs, Color::from_rgba(255, 150, 120, 255));
    }
    if let Some((c, rad)) = f.switch {
        let active = hot.is_some_and(|h| h.id == d.id && h.part == Part::Switch);
        draw_circle(c.x, c.y + 2.0, rad + 3.0, Color::from_rgba(0, 0, 0, 120));
        draw_circle(c.x, c.y, rad + 2.0, Color::from_rgba(150, 146, 140, 255));
        draw_circle(c.x, c.y, rad, if active { Color::from_rgba(225, 222, 215, 255) } else { Color::from_rgba(190, 186, 180, 255) });
        draw_circle_lines(c.x, c.y, rad * 0.6, 1.5, Color::from_rgba(120, 116, 110, 255));
    }
}

/// A patch cable from `a` to `b`. Changing rows, it runs down the gap
/// between them, then back to the start of the next row.
fn draw_cable(a: Vec2, b: Vec2, col: Color) {
    let pts: Vec<Vec2> = if (a.y - b.y).abs() < 1.0 {
        vec![a, b]
    } else {
        let gy = a.y + 0.45 * LARGE_H + ROW_GAP / 2.0;
        vec![a, vec2(a.x + 12.0, a.y), vec2(a.x + 12.0, gy), vec2(b.x - 14.0, gy), vec2(b.x - 14.0, b.y), b]
    };
    for w in pts.windows(2) {
        draw_line(w[0].x, w[0].y + 2.0, w[1].x, w[1].y + 2.0, 6.0, Color::from_rgba(0, 0, 0, 90));
    }
    for w in pts.windows(2) {
        draw_line(w[0].x, w[0].y, w[1].x, w[1].y, 5.0, col);
    }
    for p in &pts[1..pts.len() - 1] {
        draw_circle(p.x, p.y, 2.5, col);
    }
    for p in [a, b] {
        draw_rectangle(p.x - 5.0, p.y - 4.0, 10.0, 8.0, Color::from_rgba(190, 180, 160, 255));
    }
}

const CABLE: Color = Color::new(0.16, 0.15, 0.14, 1.0);
const CABLE_HI: Color = Color::new(0.55, 0.42, 0.22, 1.0);

// ===========================================================================
// gestures shared by both views
// ===========================================================================

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Target {
    Dev(u32),
    Limiter,
}

#[derive(Clone, Copy, Debug)]
enum Grab {
    Knob { t: Target, k: usize, y: f32 },
    Treadle { id: u32, k: usize, rect: Rect },
    /// A pedal being dragged to a new place (`moved` once it left its spot).
    Move { id: u32, start: Vec2, grip: Vec2, moved: bool },
    /// A device from the browser being dragged onto the board.
    New { item: Item, start: Vec2, moved: bool },
}

/// A line in the editor's device list.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Item {
    Kind(Kind),
    /// A VST3 effect (index into the editor's plugin list).
    Plugin(usize),
    Rescan,
    OpenFile,
    /// The sound source: None = the string models, Some(i) = an instrument.
    Source(Option<usize>),
    /// The source instrument's own window.
    SourceUi,
}

#[derive(Default)]
struct Hands {
    grab: Option<Grab>,
    last_click: Option<(f64, Target, usize)>,
}

fn value(board: &BoardShared, t: Target, k: usize) -> f32 {
    match t {
        Target::Dev(id) => board.find(id).map_or(0.0, |d| d.params.knob(k)),
        Target::Limiter => board.limiter_push(),
    }
}

fn set_value(board: &BoardShared, t: Target, k: usize, v: f32) {
    match t {
        Target::Dev(id) => {
            if let Some(d) = board.find(id) {
                d.params.set_knob(k, v);
            }
        }
        Target::Limiter => board.set_limiter_push(v),
    }
}

fn default_value(board: &BoardShared, t: Target, k: usize) -> f32 {
    match t {
        Target::Dev(id) => board.find(id).map_or(0.5, |d| d.defaults()[k.min(MAX_KNOBS - 1)]),
        Target::Limiter => 0.0,
    }
}

impl Hands {
    /// A knob was pressed: start dragging it (a double-click resets it).
    fn press_knob(&mut self, board: &BoardShared, t: Target, k: usize) {
        let now = get_time();
        if let Some((t0, lt, lk)) = self.last_click {
            if lt == t && lk == k && now - t0 < 0.35 {
                set_value(board, t, k, default_value(board, t, k));
                self.last_click = None;
                self.grab = None;
                return;
            }
        }
        self.last_click = Some((now, t, k));
        self.grab = Some(Grab::Knob { t, k, y: mouse().y });
    }

    /// Follow the mouse while a knob or treadle is held. True when something changed.
    fn drag(&mut self, board: &BoardShared) -> bool {
        let m = mouse();
        match &mut self.grab {
            Some(Grab::Knob { t, k, y }) => {
                let dy = *y - m.y;
                *y = m.y;
                if dy != 0.0 {
                    let scale = if shift() { 900.0 } else { 180.0 };
                    set_value(board, *t, *k, value(board, *t, *k) + dy / scale);
                    return true;
                }
                false
            }
            Some(Grab::Treadle { id, k, rect }) => {
                if let Some(d) = board.find(*id) {
                    let v = ((rect.bottom() - m.y) / rect.h).clamp(0.0, 1.0);
                    if (d.params.knob(*k) - v).abs() > 1e-4 {
                        d.params.set_knob(*k, v);
                        return true;
                    }
                }
                false
            }
            _ => false,
        }
    }

    fn wheel(board: &BoardShared, t: Target, k: usize, wheel: f32) {
        let step = if shift() { 0.01 } else { 0.05 };
        set_value(board, t, k, value(board, t, k) + step * wheel.signum());
    }

    fn hot(&self) -> Option<(Target, Part)> {
        match self.grab {
            Some(Grab::Knob { t, k, .. }) => Some((t, Part::Knob(k))),
            Some(Grab::Treadle { id, k, .. }) => Some((Target::Dev(id), Part::Treadle(k))),
            _ => None,
        }
    }
}

/// Pedal context menu (right-click).
#[derive(Clone, Debug)]
struct Menu {
    id: u32,
    at: Vec2,
    items: Vec<MenuItem>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum MenuItem {
    Toggle,
    Duplicate,
    Reset,
    Remove,
    Edit,
    PluginUi,
    Params,
}

const MENU_W: f32 = 168.0;
const MENU_ROW: f32 = 28.0;

impl Menu {
    fn new(d: &Device, at: Vec2) -> Self {
        let mut items = vec![MenuItem::Toggle, MenuItem::Duplicate, MenuItem::Reset, MenuItem::Remove, MenuItem::Edit];
        if d.plugin.as_ref().is_some_and(|p| p.loaded()) {
            items.splice(0..0, [MenuItem::PluginUi, MenuItem::Params]);
        }
        Self { id: d.id, at, items }
    }
    fn rect(&self) -> Rect {
        let h = MENU_ROW * self.items.len() as f32 + 8.0;
        let x = self.at.x.min(screen_width() - MENU_W - 6.0);
        let y = if self.at.y + h > screen_height() - 6.0 { self.at.y - h } else { self.at.y };
        Rect::new(x, y, MENU_W, h)
    }
    fn item_at(&self, m: Vec2) -> Option<MenuItem> {
        let r = self.rect();
        if !r.contains(m) {
            return None;
        }
        self.items.get(((m.y - r.y - 4.0) / MENU_ROW).max(0.0) as usize).copied()
    }
    fn draw(&self, ui: &Ui, board: &BoardShared, lang: Lang) {
        let Some(d) = board.find(self.id) else { return };
        let t = btext(lang);
        let r = self.rect();
        draw_rectangle(r.x + 3.0, r.y + 4.0, r.w, r.h, Color::from_rgba(0, 0, 0, 120));
        draw_rectangle(r.x, r.y, r.w, r.h, Color::from_rgba(40, 35, 31, 252));
        draw_rectangle_lines(r.x, r.y, r.w, r.h, 1.0, Color::from_rgba(255, 255, 255, 60));
        let hot = self.item_at(mouse());
        for (i, it) in self.items.iter().enumerate() {
            let y = r.y + 4.0 + i as f32 * MENU_ROW;
            if hot == Some(*it) {
                draw_rectangle(r.x + 2.0, y, r.w - 4.0, MENU_ROW, Color::from_rgba(150, 92, 36, 255));
            }
            let label = match it {
                MenuItem::Toggle => {
                    if d.params.on() {
                        t.turn_off
                    } else {
                        t.turn_on
                    }
                }
                MenuItem::Duplicate => t.duplicate,
                MenuItem::Reset => t.reset,
                MenuItem::Remove => t.remove,
                MenuItem::Edit => t.edit,
                MenuItem::PluginUi => t.plugin_ui,
                MenuItem::Params => t.params,
            };
            (ui.text)(label, r.x + 12.0, y + 19.0, 15.0, WHITE);
        }
    }
}

/// What a menu item asks of the views around it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Act {
    None,
    Editor,
    PluginUi(u32),
    Params(u32),
}

/// Do a menu item.
fn menu_action(board: &BoardShared, id: u32, it: MenuItem) -> Act {
    match it {
        MenuItem::Toggle => {
            if let Some(d) = board.find(id) {
                d.params.toggle();
            }
        }
        MenuItem::Duplicate => {
            board.duplicate(id);
        }
        MenuItem::Reset => board.reset(id),
        MenuItem::Remove => board.remove(id),
        MenuItem::Edit => return Act::Editor,
        MenuItem::PluginUi => return Act::PluginUi(id),
        MenuItem::Params => return Act::Params(id),
    }
    Act::None
}

/// The limiter at the end of the chain, drawn as a fixed "pedal".
fn limiter_face(r: Rect, size: Size) -> Face {
    let (c, rad) = match size {
        Size::Small => (vec2(r.x + r.w / 2.0, r.y + 50.0), 12.5),
        Size::Large => (vec2(r.x + r.w / 2.0, r.y + 76.0), 19.0),
    };
    let switch = (size == Size::Large).then(|| (vec2(r.x + r.w / 2.0, r.bottom() - 24.0), 14.0));
    let led = match size {
        Size::Small => vec2(r.right() - 10.0, r.y + 11.0),
        Size::Large => vec2(r.right() - 16.0, r.y + 16.0),
    };
    Face { rect: r, knobs: vec![(0, c, rad)], treadle: None, led, switch }
}

fn draw_limiter(ui: &Ui, board: &BoardShared, f: &Face, size: Size, lang: Lang, active: bool, key: Option<&str>) {
    let t = btext(lang);
    let on = board.limiter_on();
    let r = f.rect;
    let color = (150, 44, 40);
    draw_rectangle(r.x + 3.0, r.y + 4.0, r.w, r.h, Color::from_rgba(0, 0, 0, 110));
    draw_rectangle(r.x, r.y, r.w, r.h, rgb(color, if on { 1.0 } else { 0.5 }));
    draw_rectangle_lines(r.x, r.y, r.w, r.h, 2.0, if on { Color::from_rgba(230, 220, 200, 200) } else { Color::from_rgba(70, 64, 58, 255) });
    let text_col = ink(color, on);
    let ns = if size == Size::Large { 17.0 } else { 14.0 };
    let ny = if size == Size::Large { r.y + 24.0 } else { r.y + 17.0 };
    let nw = (ui.text)(t.limiter, r.x + 8.0, ny, ns, text_col);
    if let Some(k) = key {
        if nw + (ui.measure)(k, 11) + 30.0 < r.w {
            (ui.text)(k, r.x + 13.0 + nw, ny - 1.0, 11.0, Color::new(text_col.r, text_col.g, text_col.b, 0.55));
        }
    }
    draw_circle(f.led.x, f.led.y, if size == Size::Large { 6.0 } else { 4.5 }, if on { Color::from_rgba(255, 60, 50, 255) } else { Color::from_rgba(70, 30, 28, 255) });
    let (_, c, rad) = f.knobs[0];
    let v = board.limiter_push();
    let readout = format!("+{:.1} dB", 12.0 * v);
    let show = size == Size::Large || active;
    let accent = if on { Color::from_rgba(255, 196, 90, 255) } else { Color::from_rgba(140, 120, 90, 255) };
    draw_knob(ui, c, rad, v, active, accent, t.push, show.then_some(readout.as_str()), text_col, size);
    // gain reduction (full = 12 dB)
    let gr = if on { board.reduction_db.get() } else { 0.0 };
    let (my, mh) = match size {
        Size::Small => (r.bottom() - 9.0, 5.0),
        Size::Large => (r.y + 160.0, 8.0),
    };
    draw_rectangle(r.x + 10.0, my, r.w - 20.0, mh, Color::from_rgba(40, 20, 18, 255));
    draw_rectangle(r.x + 10.0, my, (r.w - 20.0) * (gr / 12.0).min(1.0), mh, ORANGE);
    if size == Size::Large {
        let s = if on { format!("GR -{gr:.1} dB") } else { t.off.to_owned() };
        (ui.text)(&s, r.x + 10.0, my + 24.0, 13.0, text_col);
    }
    if let Some((c, rad)) = f.switch {
        draw_circle(c.x, c.y, rad + 2.0, Color::from_rgba(150, 146, 140, 255));
        draw_circle(c.x, c.y, rad, Color::from_rgba(190, 186, 180, 255));
    }
}

/// Shared handling of a press on a pedal part.
fn press_part(hands: &mut Hands, board: &BoardShared, d: &Device, f: &Face, part: Part, m: Vec2) -> bool {
    match part {
        Part::Knob(k) => {
            hands.press_knob(board, Target::Dev(d.id), k);
            false
        }
        Part::Treadle(k) => {
            let rect = f.treadle.map_or(f.rect, |t| t.1);
            hands.grab = Some(Grab::Treadle { id: d.id, k, rect });
            hands.drag(board);
            true
        }
        Part::Switch => {
            d.params.toggle();
            true
        }
        Part::Body => {
            hands.grab = Some(Grab::Move { id: d.id, start: m, grip: m - f.rect.point(), moved: false });
            false
        }
    }
}

// ===========================================================================
// the strip on the main screen
// ===========================================================================

/// What the strip did this frame.
#[derive(Default, Debug)]
pub struct StripOutcome {
    /// Something on the board changed (save it).
    pub changed: bool,
    /// Open the editor (true = with the device list in front).
    pub open_editor: Option<bool>,
    /// The mouse belongs to the strip this frame (don't strum or wheel).
    pub captured: bool,
    /// Open this plugin device's own editor window.
    pub plugin_ui: Option<u32>,
    /// Open the board editor with this plugin's knob assignment.
    pub params: Option<u32>,
}

struct StripLayout {
    input: Rect,
    view: Rect,
    pedals: Vec<(Device, Face)>,
    content_w: f32,
    limiter: Face,
    output: Rect,
    prev: Rect,
    name: Rect,
    next: Rect,
    add: Rect,
    edit: Rect,
}

const STRIP_GAP: f32 = 14.0;
const PANEL_W: f32 = 168.0;

fn strip_layout(r: Rect, devices: Vec<Device>, scroll: f32) -> StripLayout {
    let input = Rect::new(r.x, r.y, 34.0, r.h);
    let panel_x = r.right() - PANEL_W;
    let output = Rect::new(panel_x - 8.0 - 30.0, r.y, 30.0, r.h);
    let lim = Rect::new(output.x - 8.0 - 84.0, r.y, 84.0, r.h);
    let view = Rect::new(input.right() + 10.0, r.y - 14.0, (lim.x - 12.0 - input.right() - 10.0).max(40.0), r.h + 18.0);
    let mut x = view.x - scroll;
    let mut pedals = Vec::with_capacity(devices.len());
    for d in devices {
        let w = pedal_width(&d, Size::Small);
        let rect = Rect::new(x, r.y, w, r.h);
        pedals.push((d.clone(), face(&d, rect, Size::Small)));
        x += w + STRIP_GAP;
    }
    let content_w = (x + scroll - view.x - STRIP_GAP).max(0.0);
    let (bx, bw) = (panel_x, PANEL_W);
    let half = (bw - 6.0) / 2.0;
    StripLayout {
        input,
        view,
        pedals,
        content_w,
        limiter: limiter_face(lim, Size::Small),
        output,
        prev: Rect::new(bx, r.y + 4.0, 26.0, 30.0),
        name: Rect::new(bx + 28.0, r.y + 4.0, bw - 56.0, 30.0),
        next: Rect::new(bx + bw - 26.0, r.y + 4.0, 26.0, 30.0),
        add: Rect::new(bx, r.y + 40.0, half, 30.0),
        edit: Rect::new(bx + half + 6.0, r.y + 40.0, half, 30.0),
    }
}

fn arrow_button(ui: &Ui, r: Rect, left: bool) {
    button(ui, r, "", false, true, 14.0);
    let c = r.center();
    let s = 6.0;
    if left {
        draw_triangle(vec2(c.x - s, c.y), vec2(c.x + s * 0.6, c.y - s), vec2(c.x + s * 0.6, c.y + s), WHITE);
    } else {
        draw_triangle(vec2(c.x + s, c.y), vec2(c.x - s * 0.6, c.y - s), vec2(c.x - s * 0.6, c.y + s), WHITE);
    }
}

/// Cycle presets by `d`.
fn step_preset(bank: &mut BoardBank, board: &BoardShared, d: i32) {
    let n = bank.presets.len() as i32;
    if n > 0 {
        let cur = bank.selected.map_or(if d > 0 { -1 } else { 0 }, |i| i as i32);
        bank.apply((cur + d).rem_euclid(n) as usize, board);
    }
}

/// Index a dragged pedal lands on, from the centres of the others.
fn drop_index(centres: &[(u32, Vec2)], moving: Option<u32>, m: Vec2, wrap: bool) -> usize {
    let others: Vec<Vec2> = centres.iter().filter(|(id, _)| Some(*id) != moving).map(|c| c.1).collect();
    if !wrap {
        return others.iter().filter(|c| c.x < m.x).count();
    }
    // reading order over rows: before the first pedal whose row is below the
    // mouse's, or that sits on the mouse's row to its right
    others.iter().position(|c| c.y > m.y + LARGE_H / 2.0 || ((c.y - m.y).abs() <= LARGE_H / 2.0 && c.x > m.x)).unwrap_or(others.len())
}

#[derive(Default)]
pub struct BoardStrip {
    scroll: f32,
    hands: Hands,
    menu: Option<Menu>,
}

impl BoardStrip {
    /// A gesture or the menu is in progress.
    pub fn busy(&self) -> bool {
        self.hands.grab.is_some() || self.menu.is_some()
    }

    pub fn update(&mut self, rect: Rect, board: &BoardShared, bank: &mut BoardBank) -> StripOutcome {
        let mut o = StripOutcome::default();
        let m = mouse();
        let l = strip_layout(rect, board.devices(), self.scroll);
        let max_scroll = (l.content_w - l.view.w).max(0.0);
        let over = rect.contains(m) || l.view.contains(m);
        o.captured = over || self.busy();
        let left = is_mouse_button_pressed(MouseButton::Left);
        let right = is_mouse_button_pressed(MouseButton::Right);

        // ---- the context menu takes the next click ----
        if let Some(menu) = self.menu.clone() {
            o.captured = true;
            if left || right {
                if let Some(it) = menu.item_at(m) {
                    match menu_action(board, menu.id, it) {
                        Act::Editor => o.open_editor = Some(false),
                        Act::PluginUi(id) => o.plugin_ui = Some(id),
                        Act::Params(id) => o.params = Some(id),
                        Act::None => {}
                    }
                    o.changed = true;
                }
                self.menu = None;
            }
            if is_key_pressed(KeyCode::Escape) {
                self.menu = None;
            }
            return o;
        }

        // ---- gestures in progress ----
        if is_mouse_button_down(MouseButton::Left) {
            o.changed |= self.hands.drag(board);
            if let Some(Grab::Move { start, moved, .. }) = &mut self.hands.grab {
                if !*moved && start.distance(m) > 6.0 {
                    *moved = true;
                }
                // drag past the ends: scroll along
                if *moved {
                    let dt = get_frame_time();
                    if m.x < l.view.x + 30.0 {
                        self.scroll -= 400.0 * dt;
                    } else if m.x > l.view.right() - 30.0 {
                        self.scroll += 400.0 * dt;
                    }
                }
            }
        } else if let Some(g) = self.hands.grab.take() {
            if let Grab::Move { id, moved, .. } = g {
                if moved {
                    let centres: Vec<(u32, Vec2)> = l.pedals.iter().map(|(d, f)| (d.id, f.rect.center())).collect();
                    board.move_to(id, drop_index(&centres, Some(id), m, false));
                } else if let Some(d) = board.find(id) {
                    d.params.toggle();
                }
                o.changed = true;
            }
        }

        // ---- presses ----
        if left && self.hands.grab.is_none() {
            if l.prev.contains(m) {
                step_preset(bank, board, -1);
                o.changed = true;
            } else if l.next.contains(m) || l.name.contains(m) {
                step_preset(bank, board, 1);
                o.changed = true;
            } else if l.add.contains(m) {
                o.open_editor = Some(true);
            } else if l.edit.contains(m) {
                o.open_editor = Some(false);
            } else if let Some(part) = l.limiter.part_at(m) {
                match part {
                    Part::Knob(_) => self.hands.press_knob(board, Target::Limiter, 0),
                    _ => board.set_limiter(!board.limiter_on()),
                }
                o.changed = true;
            } else if l.view.contains(m) {
                if let Some((d, f, part)) = l.pedals.iter().find_map(|(d, f)| f.part_at(m).map(|p| (d, f, p))) {
                    // the whole small pedal is its footswitch (on release, unless dragged)
                    o.changed |= press_part(&mut self.hands, board, d, f, if part == Part::Switch { Part::Body } else { part }, m);
                }
            }
        }
        if right && l.view.contains(m) {
            if let Some((d, _)) = l.pedals.iter().find(|(_, f)| f.rect.contains(m)) {
                self.menu = Some(Menu::new(d, m));
            }
        }

        // ---- wheel: a knob, a treadle, or scroll the strip ----
        let wheel = mouse_wheel().1;
        if wheel != 0.0 && over {
            let hit = l.pedals.iter().find_map(|(d, f)| f.part_at(m).map(|p| (d.id, p)));
            match hit {
                Some((id, Part::Knob(k) | Part::Treadle(k))) => {
                    Hands::wheel(board, Target::Dev(id), k, wheel);
                    o.changed = true;
                }
                _ => {
                    if l.limiter.part_at(m).is_some() {
                        Hands::wheel(board, Target::Limiter, 0, wheel);
                        o.changed = true;
                    } else {
                        self.scroll -= 60.0 * wheel.signum();
                    }
                }
            }
        }
        self.scroll = self.scroll.clamp(0.0, max_scroll);
        o
    }

    pub fn draw(&self, rect: Rect, board: &BoardShared, bank: &BoardBank, lang: Lang, ui: &Ui, keys: &[String], limiter_key: Option<&str>) {
        let t = btext(lang);
        let m = mouse();
        let l = strip_layout(rect, board.devices(), self.scroll);
        let cy = rect.y + rect.h * 0.62;
        let max_scroll = (l.content_w - l.view.w).max(0.0);

        // input jack and meter
        let ir = l.input;
        draw_rectangle(ir.x, ir.y, ir.w, ir.h, Color::from_rgba(36, 32, 28, 255));
        (ui.text)(t.input, ir.x + 4.0, ir.y + 15.0, 12.0, DIM);
        level_bar(ir.x + 11.0, ir.y + 22.0, 12.0, ir.h - 30.0, board.in_level.get());

        // cables underneath: in -> pedals -> limiter -> out
        let mut x_prev = ir.right();
        let moving = match self.hands.grab {
            Some(Grab::Move { id, moved: true, .. }) => Some(id),
            _ => None,
        };
        clip(Some(Rect::new(ir.right(), rect.y - 20.0, l.limiter.rect.x - ir.right(), rect.h + 40.0)));
        for (d, f) in &l.pedals {
            if Some(d.id) == moving {
                continue;
            }
            draw_cable(vec2(x_prev, cy), vec2(f.rect.x, cy), if d.params.on() { CABLE_HI } else { CABLE });
            x_prev = f.rect.right();
        }
        draw_cable(vec2(x_prev.min(l.limiter.rect.x), cy), vec2(l.limiter.rect.x, cy), CABLE);
        clip(None);
        draw_cable(vec2(l.limiter.rect.right(), cy), vec2(l.output.x, cy), CABLE);

        // the pedals, clipped to the view
        let hot = self.hot(&l, m);
        clip(Some(l.view));
        for (i, (d, f)) in l.pedals.iter().enumerate() {
            if Some(d.id) == moving {
                draw_rectangle_lines(f.rect.x, f.rect.y, f.rect.w, f.rect.h, 2.0, Color::from_rgba(255, 255, 255, 50));
                continue;
            }
            let key = keys.get(i).map(String::as_str);
            draw_pedal(ui, d, f, Size::Small, lang, hot, key, false);
        }
        clip(None);
        // more to the sides
        let fade = |x: f32, left: bool| {
            let c = if left { vec2(x + 8.0, cy) } else { vec2(x - 8.0, cy) };
            let s = 9.0;
            draw_circle(c.x, c.y, 14.0, Color::from_rgba(20, 18, 16, 220));
            if left {
                draw_triangle(vec2(c.x - s, c.y), vec2(c.x + s * 0.6, c.y - s), vec2(c.x + s * 0.6, c.y + s), GOLD);
            } else {
                draw_triangle(vec2(c.x + s, c.y), vec2(c.x - s * 0.6, c.y - s), vec2(c.x - s * 0.6, c.y + s), GOLD);
            }
        };
        if self.scroll > 0.5 {
            fade(l.view.x, true);
        }
        if self.scroll < max_scroll - 0.5 {
            fade(l.view.right(), false);
        }
        if l.pedals.is_empty() {
            (ui.text)(t.empty, l.view.x + 10.0, cy - 14.0, 15.0, DIM);
        }

        // limiter, output
        let lim_active = matches!(self.hands.grab, Some(Grab::Knob { t: Target::Limiter, .. })) || l.limiter.knobs[0].1.distance(m) <= 17.0;
        draw_limiter(ui, board, &l.limiter, Size::Small, lang, lim_active, limiter_key);
        let or = l.output;
        draw_rectangle(or.x, or.y, or.w, or.h, Color::from_rgba(36, 32, 28, 255));
        (ui.text)(t.output, or.x + 3.0, or.y + 15.0, 12.0, DIM);
        level_bar(or.x + 9.0, or.y + 22.0, 12.0, or.h - 30.0, board.out_level.get());

        // preset and buttons
        arrow_button(ui, l.prev, true);
        arrow_button(ui, l.next, false);
        let label = match bank.selected.and_then(|i| bank.presets.get(i)) {
            Some(p) if bank.modified(board) => format!("{} *", p.name),
            Some(p) => p.name.clone(),
            None => t.custom.to_owned(),
        };
        let shown = fit(ui, &label, 14, l.name.w - 8.0);
        button(ui, l.name, &shown, false, true, 14.0);
        button(ui, l.add, t.add, false, board.len() < MAX_DEVICES, 14.0);
        button(ui, l.edit, t.edit, false, true, 14.0);
        let hint = format!("{} / {}", board.len(), MAX_DEVICES);
        (ui.text)(&hint, l.add.x + 2.0, rect.bottom() - 6.0, 12.0, DIM);

        // a pedal being dragged follows the mouse
        if let (Some(id), Some(Grab::Move { grip, .. })) = (moving, self.hands.grab) {
            if let Some((d, f)) = l.pedals.iter().find(|(d, _)| d.id == id) {
                let r = Rect::new(m.x - grip.x, f.rect.y - 6.0, f.rect.w, f.rect.h);
                let centres: Vec<(u32, Vec2)> = l.pedals.iter().map(|(d, f)| (d.id, f.rect.center())).collect();
                let at = drop_index(&centres, Some(id), m, false);
                let others: Vec<&Face> = l.pedals.iter().filter(|(d, _)| d.id != id).map(|p| &p.1).collect();
                let x = if at < others.len() { others[at].rect.x - STRIP_GAP / 2.0 } else { others.last().map_or(l.view.x, |f| f.rect.right() + STRIP_GAP / 2.0) };
                draw_line(x, rect.y - 4.0, x, rect.bottom() + 4.0, 3.0, GOLD);
                draw_pedal(ui, d, &face(d, r, Size::Small), Size::Small, lang, None, None, true);
            }
        }
        if let Some(menu) = &self.menu {
            menu.draw(ui, board, lang);
        }
    }

    fn hot(&self, l: &StripLayout, m: Vec2) -> Option<Hot> {
        if let Some((Target::Dev(id), part)) = self.hands.hot() {
            return Some(Hot { id, part, grabbed: true });
        }
        if self.hands.grab.is_some() || self.menu.is_some() || !l.view.contains(m) {
            return None;
        }
        l.pedals.iter().find_map(|(d, f)| f.part_at(m).map(|part| Hot { id: d.id, part, grabbed: false }))
    }
}

// ===========================================================================
// the board editor
// ===========================================================================

/// What the editor did this frame.
#[derive(Default, Debug)]
pub struct EditorOutcome {
    pub changed: bool,
    pub closed: bool,
    /// Open this plugin device's own editor window.
    pub plugin_ui: Option<u32>,
    /// Play through this instrument (Some(None): the string models).
    pub source: Option<Option<PluginInfo>>,
    /// Open the source instrument's window.
    pub source_ui: bool,
}

struct EdLayout {
    panel: Rect,
    close: Rect,
    prev: Rect,
    name: Rect,
    next: Rect,
    save: Rect,
    save_as: Rect,
    delete: Rect,
    browser: Rect,
    /// (line, button) and (category, y of its heading)
    items: Vec<(Item, Rect)>,
    heads: Vec<(Cat, f32)>,
    /// Under the VST heading when no plugins were found.
    vst_note: Option<f32>,
    board: Rect,
    input: Rect,
    pedals: Vec<(Device, Face)>,
    limiter: Face,
    output: Rect,
    content_h: f32,
    footer: Rect,
    tools: [Rect; 6],
    /// Plugin window, knob assignment (for a selected plugin pedal).
    plugin_tools: [Rect; 2],
}

const ROW_GAP: f32 = 48.0;
const PEDAL_GAP: f32 = 34.0;

fn ed_layout(devices: Vec<Device>, plugins: &[PluginInfo], instruments: &[PluginInfo], scroll: f32, browser_scroll: f32) -> EdLayout {
    let (w, h) = (screen_width(), screen_height());
    let panel = Rect::new(14.0, 14.0, w - 28.0, h - 28.0);
    let hy = panel.y + 10.0;
    let close = Rect::new(panel.right() - 92.0, hy, 80.0, 32.0);
    let px = panel.x + 200.0;
    let prev = Rect::new(px, hy, 30.0, 32.0);
    let name = Rect::new(px + 34.0, hy, 230.0, 32.0);
    let next = Rect::new(name.right() + 4.0, hy, 30.0, 32.0);
    let save = Rect::new(next.right() + 16.0, hy, 80.0, 32.0);
    let save_as = Rect::new(save.right() + 6.0, hy, 110.0, 32.0);
    let delete = Rect::new(save_as.right() + 6.0, hy, 110.0, 32.0);

    let top = panel.y + 54.0;
    let footer = Rect::new(panel.x + 10.0, panel.bottom() - 120.0, panel.w - 20.0, 110.0);
    let browser = Rect::new(panel.x + 10.0, top, 196.0, footer.y - 8.0 - top);
    let mut items = Vec::new();
    let mut heads = Vec::new();
    let mut y = browser.y + 34.0 - browser_scroll;
    // what makes the sound: the strings, or an instrument, and its window
    heads.push((Cat::Source, y + 14.0));
    y += 22.0;
    for i in std::iter::once(None).chain((0..instruments.len()).map(Some)) {
        items.push((Item::Source(i), Rect::new(browser.x + 8.0, y, browser.w - 16.0, 26.0)));
        y += 29.0;
    }
    items.push((Item::SourceUi, Rect::new(browser.x + 8.0, y + 2.0, browser.w - 16.0, 26.0)));
    y += 40.0;
    for cat in CATS.iter() {
        heads.push((*cat, y + 14.0));
        y += 22.0;
        for k in KINDS.iter().filter(|k| k.spec().cat == *cat) {
            items.push((Item::Kind(*k), Rect::new(browser.x + 8.0, y, browser.w - 16.0, 26.0)));
            y += 29.0;
        }
        y += 6.0;
    }
    // VST3 plugins, then the two actions
    heads.push((Cat::Plugin, y + 14.0));
    y += 22.0;
    let mut vst_note = None;
    if plugins.is_empty() {
        vst_note = Some(y + 14.0);
        y += 24.0;
    }
    for i in 0..plugins.len() {
        items.push((Item::Plugin(i), Rect::new(browser.x + 8.0, y, browser.w - 16.0, 26.0)));
        y += 29.0;
    }
    let half = (browser.w - 16.0 - 6.0) / 2.0;
    items.push((Item::Rescan, Rect::new(browser.x + 8.0, y + 2.0, half, 26.0)));
    items.push((Item::OpenFile, Rect::new(browser.x + 14.0 + half, y + 2.0, half, 26.0)));

    let board = Rect::new(browser.right() + 10.0, top, panel.right() - 10.0 - browser.right() - 10.0, footer.y - 8.0 - top);
    let x0 = board.x + 86.0;
    let mut x = x0;
    let mut y = board.y + 18.0 - scroll;
    let mut pedals = Vec::with_capacity(devices.len());
    let place = |pw: f32, x: &mut f32, y: &mut f32| -> Rect {
        if *x > x0 && *x + pw > board.right() - 12.0 {
            *x = board.x + 40.0;
            *y += LARGE_H + ROW_GAP;
        }
        let r = Rect::new(*x, *y, pw, LARGE_H);
        *x += pw + PEDAL_GAP;
        r
    };
    for d in devices {
        let r = place(pedal_width(&d, Size::Large), &mut x, &mut y);
        pedals.push((d.clone(), face(&d, r, Size::Large)));
    }
    let lim = place(132.0, &mut x, &mut y);
    let out = place(64.0, &mut x, &mut y);
    let input = Rect::new(board.x + 12.0, board.y + 18.0 - scroll + LARGE_H * 0.55 - 60.0, 50.0, 120.0);
    let content_h = out.bottom() + scroll - board.y + 18.0;
    let tw = 110.0;
    let ty = footer.y + 10.0;
    let tools: [Rect; 6] = std::array::from_fn(|i| Rect::new(footer.right() - 6.0 * (tw + 6.0) + i as f32 * (tw + 6.0), ty, tw, 34.0));
    let pw = 124.0;
    let plugin_tools = std::array::from_fn(|i| Rect::new(tools[0].x - 14.0 - 2.0 * (pw + 6.0) + i as f32 * (pw + 6.0), ty, pw, 34.0));
    EdLayout {
        panel,
        close,
        prev,
        name,
        next,
        save,
        save_as,
        delete,
        browser,
        items,
        heads,
        vst_note,
        board,
        input,
        pedals,
        limiter: limiter_face(lim, Size::Large),
        output: out,
        content_h,
        footer,
        tools,
        plugin_tools,
    }
}

/// The knob-assignment list of a plugin pedal.
struct ParamsLayout {
    panel: Rect,
    close: Rect,
    list: Rect,
    /// (parameter index, row)
    rows: Vec<(usize, Rect)>,
    content_h: f32,
}

const PARAM_ROW: f32 = 30.0;
/// x offset of the first knob-number button in a row.
const SLOT_X: f32 = 380.0;

fn params_layout(n: usize, scroll: f32) -> ParamsLayout {
    let (w, h) = (screen_width(), screen_height());
    let pw = 640.0f32.min(w - 60.0);
    let ph = (h - 120.0).min(140.0 + n as f32 * PARAM_ROW).max(240.0);
    let panel = Rect::new((w - pw) / 2.0, (h - ph) / 2.0, pw, ph);
    let close = Rect::new(panel.right() - 92.0, panel.y + 10.0, 80.0, 30.0);
    let list = Rect::new(panel.x + 12.0, panel.y + 74.0, panel.w - 24.0, panel.h - 86.0);
    let rows = (0..n).map(|i| (i, Rect::new(list.x, list.y + i as f32 * PARAM_ROW - scroll, list.w, PARAM_ROW - 2.0))).collect();
    ParamsLayout { panel, close, list, rows, content_h: n as f32 * PARAM_ROW }
}

fn slot_rect(row: Rect, k: usize) -> Rect {
    Rect::new(row.x + SLOT_X + k as f32 * 34.0, row.y + 3.0, 30.0, row.h - 6.0)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool {
    Earlier,
    Later,
    Toggle,
    Duplicate,
    Reset,
    Remove,
}

const TOOLS: [Tool; 6] = [Tool::Earlier, Tool::Later, Tool::Toggle, Tool::Duplicate, Tool::Reset, Tool::Remove];

/// Font size of the preset name.
const NAME_SIZE: u16 = 16;

#[derive(Default)]
pub struct BoardEditor {
    pub selected: Option<u32>,
    scroll: f32,
    browser_scroll: f32,
    hands: Hands,
    menu: Option<Menu>,
    editing_name: bool,
    /// The caret and selection while a preset name is edited.
    edit: TextEdit,
    confirm_delete: bool,
    note: Option<(String, f64)>,
    /// Open with the device list highlighted (came from "+ Add").
    pub browse: bool,
    /// The VST3 effects in the browser.
    plugins: Vec<PluginInfo>,
    /// The plugin pedal whose knob assignment is open.
    pub params_for: Option<u32>,
    params_scroll: f32,
    /// The VST3 instruments that can be the sound source.
    instruments: Vec<PluginInfo>,
    /// The instrument playing now (class id, name); None = the string models.
    /// The app keeps it current.
    pub source: Option<([u8; 16], String)>,
}

impl BoardEditor {
    pub fn new(browse: bool) -> Self {
        Self { browse, plugins: known_plugins(), instruments: known_instruments(), ..Default::default() }
    }

    fn is_source(&self, item: Option<usize>) -> bool {
        match item {
            None => self.source.is_none(),
            Some(i) => self.instruments.get(i).is_some_and(|p| self.source.as_ref().is_some_and(|s| s.0 == p.cid)),
        }
    }

    /// True while typing a preset name (the app should not read its keys).
    pub fn typing(&self) -> bool {
        self.editing_name
    }

    pub fn flash(&mut self, s: &str) {
        self.note = Some((s.to_owned(), get_time() + 2.5));
    }

    /// Start editing the selected preset's name (a user preset only): the
    /// caret at a click's `x`, or all of it selected.
    fn begin_name(&mut self, bank: &BoardBank, r: Rect, x: Option<f32>, measure: &dyn Fn(&str, u16) -> f32) {
        let Some(p) = bank.selected.and_then(|i| bank.presets.get(i)).filter(|p| !p.factory) else { return };
        if !self.editing_name {
            self.editing_name = true;
            self.edit = TextEdit::begin(&p.name, text_box(r), x, &|s| measure(s, NAME_SIZE));
        }
    }

    /// `measure(text, size)`: the app's text width.
    pub fn update(&mut self, board: &BoardShared, bank: &mut BoardBank, lang: Lang, measure: &dyn Fn(&str, u16) -> f32) -> EditorOutcome {
        let t = btext(lang);
        let mut o = EditorOutcome::default();
        let m = mouse();
        let l = ed_layout(board.devices(), &self.plugins, &self.instruments, self.scroll, self.browser_scroll);
        if self.selected.is_some_and(|id| board.find(id).is_none()) {
            self.selected = None;
        }
        if self.params_for.is_some() {
            self.update_params(board, &mut o);
            return o;
        }

        // ---- typing a preset name ----
        if self.editing_name {
            let mut done = true;
            if let Some(p) = bank.selected.and_then(|i| bank.presets.get_mut(i)).filter(|p| !p.factory) {
                let r = self.edit.update(&mut p.name, 28, text_box(l.name), &|s| measure(s, NAME_SIZE));
                (o.changed, done) = (r.changed, r.done);
            }
            if done {
                self.editing_name = false;
                return o;
            }
        } else if self.menu.is_none() && self.hands.grab.is_none() {
            if is_key_pressed(KeyCode::Escape) {
                o.closed = true;
                return o;
            }
            if is_key_pressed(KeyCode::Delete) {
                if let Some(id) = self.selected.take() {
                    board.remove(id);
                    o.changed = true;
                }
            }
        }

        let left = is_mouse_button_pressed(MouseButton::Left);
        let right = is_mouse_button_pressed(MouseButton::Right);

        // ---- the context menu ----
        if let Some(menu) = self.menu.clone() {
            if left || right {
                if let Some(it) = menu.item_at(m) {
                    match menu_action(board, menu.id, it) {
                        Act::PluginUi(id) => o.plugin_ui = Some(id),
                        Act::Params(id) => self.open_params(id),
                        Act::Editor | Act::None => {}
                    }
                    o.changed = true;
                }
                self.menu = None;
            }
            return o;
        }

        // ---- gestures ----
        if is_mouse_button_down(MouseButton::Left) {
            o.changed |= self.hands.drag(board);
            match &mut self.hands.grab {
                Some(Grab::Move { start, moved, .. } | Grab::New { start, moved, .. }) => {
                    if !*moved && start.distance(m) > 6.0 {
                        *moved = true;
                    }
                    if *moved {
                        let dt = get_frame_time();
                        if m.y < l.board.y + 30.0 {
                            self.scroll -= 500.0 * dt;
                        } else if m.y > l.board.bottom() - 30.0 {
                            self.scroll += 500.0 * dt;
                        }
                    }
                }
                _ => {}
            }
        } else if let Some(g) = self.hands.grab.take() {
            let centres: Vec<(u32, Vec2)> = l.pedals.iter().map(|(d, f)| (d.id, f.rect.center())).collect();
            match g {
                Grab::Move { id, moved: true, .. } => {
                    if l.board.contains(m) {
                        board.move_to(id, drop_index(&centres, Some(id), m, true));
                        o.changed = true;
                    }
                }
                Grab::New { item, moved, .. } => {
                    let at = if moved {
                        l.board.contains(m).then(|| drop_index(&centres, None, m, true))
                    } else {
                        // a click: after the selected pedal, or where it usually goes
                        self.selected.and_then(|id| centres.iter().position(|c| c.0 == id)).map(|i| i + 1)
                    };
                    if moved && at.is_none() {
                        // dropped outside the board: nothing
                    } else if board.len() >= MAX_DEVICES {
                        self.flash(t.full);
                    } else {
                        match item {
                            Item::Kind(kind) => {
                                if let Some(id) = board.add(kind, at) {
                                    self.selected = Some(id);
                                    o.changed = true;
                                }
                            }
                            Item::Plugin(i) => {
                                if let Some(info) = self.plugins.get(i).cloned() {
                                    self.add_plugin(board, &info, at, &mut o);
                                }
                            }
                            Item::Rescan | Item::OpenFile | Item::Source(_) | Item::SourceUi => {}
                        }
                    }
                }
                _ => {}
            }
        }

        // ---- wheel ----
        let wheel = mouse_wheel().1;
        if wheel != 0.0 {
            if l.browser.contains(m) {
                self.browser_scroll -= 40.0 * wheel.signum();
            } else if l.board.contains(m) {
                let hit = l.pedals.iter().find_map(|(d, f)| f.part_at(m).map(|p| (d.id, p)));
                match hit {
                    Some((id, Part::Knob(k) | Part::Treadle(k))) => {
                        Hands::wheel(board, Target::Dev(id), k, wheel);
                        o.changed = true;
                    }
                    _ if matches!(l.limiter.part_at(m), Some(Part::Knob(_))) => {
                        Hands::wheel(board, Target::Limiter, 0, wheel);
                        o.changed = true;
                    }
                    _ => self.scroll -= 60.0 * wheel.signum(),
                }
            }
        }
        let browser_h = l.items.last().map_or(0.0, |(_, r)| r.bottom() + self.browser_scroll - l.browser.y + 10.0);
        self.browser_scroll = self.browser_scroll.clamp(0.0, (browser_h - l.browser.h).max(0.0));
        self.scroll = self.scroll.clamp(0.0, (l.content_h - l.board.h).max(0.0));

        if right && l.board.contains(m) {
            if let Some((d, _)) = l.pedals.iter().find(|(_, f)| f.rect.contains(m)) {
                self.selected = Some(d.id);
                self.menu = Some(Menu::new(d, m));
            }
            return o;
        }
        if !left || self.hands.grab.is_some() {
            return o;
        }

        // ---- clicks ----
        if !l.name.contains(m) {
            self.editing_name = false;
        }
        if !l.delete.contains(m) {
            self.confirm_delete = false;
        }
        if l.close.contains(m) || !l.panel.contains(m) {
            o.closed = true;
            return o;
        }
        if l.prev.contains(m) || l.next.contains(m) {
            step_preset(bank, board, if l.prev.contains(m) { -1 } else { 1 });
            self.selected = None;
            o.changed = true;
            return o;
        }
        if l.name.contains(m) {
            self.begin_name(bank, l.name, Some(m.x), measure);
            return o;
        }
        let user_selected = bank.selected.filter(|&i| bank.presets.get(i).is_some_and(|p| !p.factory));
        if l.save.contains(m) {
            match user_selected {
                Some(i) => {
                    bank.overwrite(i, board);
                    self.flash(t.saved);
                }
                None => {
                    let name = bank.fresh_name(t.new_name);
                    bank.save_as(&name, board);
                    self.editing_name = false;
                    self.begin_name(bank, l.name, None, measure);
                }
            }
            o.changed = true;
            return o;
        }
        if l.save_as.contains(m) {
            let name = bank.fresh_name(t.new_name);
            bank.save_as(&name, board);
            self.editing_name = false;
            self.begin_name(bank, l.name, None, measure);
            o.changed = true;
            return o;
        }
        if l.delete.contains(m) {
            if let Some(i) = user_selected {
                if self.confirm_delete {
                    bank.delete(i);
                    self.confirm_delete = false;
                    o.changed = true;
                } else {
                    self.confirm_delete = true;
                }
            }
            return o;
        }
        // browser
        if l.browser.contains(m) {
            match l.items.iter().find(|(_, r)| r.contains(m)).map(|i| i.0) {
                Some(Item::Rescan) => {
                    self.plugins = rescan_plugins();
                    self.instruments = known_instruments();
                    self.flash(&format!("{} {}", self.plugins.len() + self.instruments.len(), t.vst_found));
                }
                Some(Item::OpenFile) => {
                    if let Some(path) = rfd::FileDialog::new().set_title(t.vst_open).add_filter("VST3", &["vst3"]).pick_file() {
                        match add_known_plugin(&path) {
                            Ok((fx, inst)) => {
                                self.plugins = known_plugins();
                                self.instruments = known_instruments();
                                if let Some(f) = fx.first() {
                                    let at = self.selected.and_then(|id| l.pedals.iter().position(|(d, _)| d.id == id)).map(|i| i + 1);
                                    self.add_plugin(board, f, at, &mut o);
                                } else if let Some(i) = inst.first() {
                                    // an instrument: it becomes the sound
                                    o.source = Some(Some(i.clone()));
                                    self.flash(&format!("{}: {}", i.name, t.inst_added));
                                }
                            }
                            Err(e) => self.flash(&e),
                        }
                    }
                }
                Some(Item::Source(i)) => {
                    if !self.is_source(i) {
                        o.source = Some(i.and_then(|i| self.instruments.get(i).cloned()));
                    }
                }
                Some(Item::SourceUi) => o.source_ui = self.source.is_some(),
                Some(item) => self.hands.grab = Some(Grab::New { item, start: m, moved: false }),
                None => {}
            }
            return o;
        }
        // plugin pedal: its window, its knobs
        let sel_plugin = self.selected.and_then(|id| board.find(id)).filter(|d| d.plugin.as_ref().is_some_and(|p| p.loaded()));
        if let Some(d) = &sel_plugin {
            if l.plugin_tools[0].contains(m) {
                o.plugin_ui = Some(d.id);
                return o;
            }
            if l.plugin_tools[1].contains(m) {
                self.open_params(d.id);
                return o;
            }
        }
        // toolbar
        if let Some(i) = l.tools.iter().position(|r| r.contains(m)) {
            if let Some(id) = self.selected {
                let pos = l.pedals.iter().position(|(d, _)| d.id == id).unwrap_or(0);
                match TOOLS[i] {
                    Tool::Earlier => board.move_to(id, pos.saturating_sub(1)),
                    Tool::Later => board.move_to(id, pos + 1),
                    Tool::Toggle => {
                        if let Some(d) = board.find(id) {
                            d.params.toggle();
                        }
                    }
                    Tool::Duplicate => match board.duplicate(id) {
                        Some(n) => self.selected = Some(n),
                        None => self.flash(t.full),
                    },
                    Tool::Reset => board.reset(id),
                    Tool::Remove => {
                        board.remove(id);
                        self.selected = None;
                    }
                }
                o.changed = true;
            }
            return o;
        }
        // the board
        if l.board.contains(m) {
            if let Some(part) = l.limiter.part_at(m) {
                match part {
                    Part::Knob(_) => self.hands.press_knob(board, Target::Limiter, 0),
                    Part::Switch => board.set_limiter(!board.limiter_on()),
                    _ => {}
                }
                o.changed = true;
                return o;
            }
            match l.pedals.iter().find_map(|(d, f)| f.part_at(m).map(|p| (d, f, p))) {
                Some((d, f, part)) => {
                    self.selected = Some(d.id);
                    o.changed |= press_part(&mut self.hands, board, d, f, part, m);
                }
                None => self.selected = None,
            }
        }
        o
    }

    pub fn draw(&self, board: &BoardShared, bank: &BoardBank, lang: Lang, ui: &Ui, close_key: &str) {
        let t = btext(lang);
        let m = mouse();
        let l = ed_layout(board.devices(), &self.plugins, &self.instruments, self.scroll, self.browser_scroll);
        draw_rectangle(0.0, 0.0, screen_width(), screen_height(), Color::new(0.0, 0.0, 0.0, 0.55));
        let p = l.panel;
        draw_rectangle(p.x, p.y, p.w, p.h, PANEL);
        draw_rectangle_lines(p.x, p.y, p.w, p.h, 2.0, Color::from_rgba(150, 92, 36, 255));

        // ---- header: title, preset, save ----
        (ui.text)(t.title, p.x + 16.0, p.y + 34.0, 24.0, GOLD);
        arrow_button(ui, l.prev, true);
        arrow_button(ui, l.next, false);
        let preset = bank.selected.and_then(|i| bank.presets.get(i));
        let name = preset.map_or(t.custom, |p| p.name.as_str());
        if self.editing_name {
            let r = l.name;
            draw_rectangle(r.x, r.y, r.w, r.h, Color::from_rgba(16, 14, 12, 255));
            draw_rectangle_lines(r.x, r.y, r.w, r.h, 1.5, ACCENT);
            draw_field_text(ui, r, name, NAME_SIZE as f32, Some(&self.edit));
        } else {
            let mut label = name.to_owned();
            if preset.is_some() && bank.modified(board) {
                label.push_str(" *");
            }
            let shown = fit(ui, &label, 16, l.name.w - 12.0);
            button(ui, l.name, &shown, false, true, 16.0);
        }
        let user = preset.is_some_and(|p| !p.factory);
        if user && l.name.contains(m) && !self.editing_name {
            (ui.text)(t.rename, l.name.x, l.name.bottom() + 13.0, 12.0, DIM);
        }
        button(ui, l.save, t.save, false, true, 15.0);
        button(ui, l.save_as, t.save_as, false, true, 15.0);
        button(ui, l.delete, if self.confirm_delete { t.confirm_delete } else { t.delete }, self.confirm_delete, user, 14.0);
        button(ui, l.close, &format!("{} ({close_key})", t.close), false, true, 14.0);
        if let Some((s, until)) = &self.note {
            if get_time() < *until {
                (ui.text)(s, l.delete.right() + 14.0, l.delete.y + 22.0, 15.0, YELLOW);
            }
        }

        // ---- browser ----
        let b = l.browser;
        draw_rectangle(b.x, b.y, b.w, b.h, Color::from_rgba(30, 26, 23, 255));
        let edge = if self.browse { GOLD } else { Color::from_rgba(255, 255, 255, 30) };
        draw_rectangle_lines(b.x, b.y, b.w, b.h, 1.0, edge);
        (ui.text)(t.devices, b.x + 10.0, b.y + 22.0, 16.0, GOLD);
        clip(Some(Rect::new(b.x, b.y + 30.0, b.w, b.h - 30.0)));
        for (cat, y) in &l.heads {
            (ui.text)(cat.name(lang), b.x + 10.0, *y, 13.0, if matches!(cat, Cat::Plugin | Cat::Source) { GOLD } else { DIM });
        }
        if let Some(y) = l.vst_note {
            (ui.text)(&fit(ui, t.vst_none, 12, b.w - 20.0), b.x + 10.0, y, 12.0, DIM);
        }
        let full = board.len() >= MAX_DEVICES;
        for (it, r) in &l.items {
            let hot = r.contains(m) && b.contains(m);
            match it {
                Item::Kind(k) => {
                    draw_rectangle(r.x, r.y, r.w, r.h, if hot && !full { Color::from_rgba(72, 64, 56, 255) } else { Color::from_rgba(44, 39, 35, 255) });
                    draw_rectangle(r.x, r.y, 8.0, r.h, rgb(k.spec().color, 1.0));
                    (ui.text)(k.name(lang), r.x + 16.0, r.y + 18.0, 15.0, if full { DIM } else { WHITE });
                }
                Item::Plugin(i) => {
                    let name = self.plugins.get(*i).map_or("", |p| p.name.as_str());
                    draw_rectangle(r.x, r.y, r.w, r.h, if hot && !full { Color::from_rgba(56, 66, 80, 255) } else { Color::from_rgba(36, 40, 46, 255) });
                    draw_rectangle(r.x, r.y, 8.0, r.h, Color::from_rgba(90, 140, 200, 255));
                    (ui.text)(&fit(ui, name, 14, r.w - 22.0), r.x + 16.0, r.y + 18.0, 14.0, if full { DIM } else { WHITE });
                }
                Item::Rescan | Item::OpenFile => {
                    let label = if *it == Item::Rescan { t.vst_rescan } else { t.vst_open };
                    button(ui, *r, &fit(ui, label, 12, r.w - 8.0), false, true, 12.0);
                }
                Item::Source(i) => {
                    let on = self.is_source(*i);
                    let name = match i {
                        None => t.model,
                        Some(i) => self.instruments.get(*i).map_or("", |p| p.name.as_str()),
                    };
                    let bg = match (on, hot) {
                        (true, _) => Color::from_rgba(88, 64, 30, 255),
                        (false, true) => Color::from_rgba(72, 64, 56, 255),
                        _ => Color::from_rgba(44, 39, 35, 255),
                    };
                    draw_rectangle(r.x, r.y, r.w, r.h, bg);
                    draw_rectangle(r.x, r.y, 8.0, r.h, if i.is_none() { Color::from_rgba(200, 160, 90, 255) } else { Color::from_rgba(150, 110, 200, 255) });
                    if on {
                        draw_rectangle_lines(r.x, r.y, r.w, r.h, 1.5, GOLD);
                    }
                    (ui.text)(&fit(ui, name, 14, r.w - 22.0), r.x + 16.0, r.y + 18.0, 14.0, if on { GOLD } else { WHITE });
                }
                Item::SourceUi => {
                    button(ui, *r, &fit(ui, t.source_ui, 12, r.w - 8.0), false, self.source.is_some(), 12.0);
                }
            }
        }
        clip(None);
        // the hint, or the hovered device's description
        let hovered = l.items.iter().find(|(_, r)| r.contains(m) && b.contains(m)).map(|i| i.0).filter(|i| matches!(i, Item::Kind(_) | Item::Plugin(_) | Item::Source(_)));

        // ---- board ----
        let br = l.board;
        draw_rectangle(br.x, br.y, br.w, br.h, Color::from_rgba(26, 24, 22, 255));
        // the board's slats
        let mut sy = br.y + 18.0 - self.scroll + LARGE_H + ROW_GAP / 2.0;
        while sy < br.bottom() {
            if sy > br.y {
                draw_line(br.x, sy, br.right(), sy, 2.0, Color::from_rgba(40, 37, 34, 255));
            }
            sy += LARGE_H + ROW_GAP;
        }
        clip(Some(br));
        let moving = match self.hands.grab {
            Some(Grab::Move { id, moved: true, .. }) => Some(id),
            _ => None,
        };
        // cables: input -> each pedal -> limiter -> output
        let jack = |r: Rect, out: bool| vec2(if out { r.right() } else { r.x }, r.y + r.h * 0.55);
        let mut prev = vec2(l.input.right(), l.input.center().y);
        for (d, f) in &l.pedals {
            if Some(d.id) == moving {
                continue;
            }
            draw_cable(prev, jack(f.rect, false), if d.params.on() { CABLE_HI } else { CABLE });
            prev = jack(f.rect, true);
        }
        draw_cable(prev, jack(l.limiter.rect, false), CABLE);
        draw_cable(jack(l.limiter.rect, true), jack(l.output, false), CABLE);
        // input jack
        let ir = l.input;
        draw_rectangle(ir.x, ir.y, ir.w, ir.h, Color::from_rgba(44, 40, 36, 255));
        draw_rectangle_lines(ir.x, ir.y, ir.w, ir.h, 1.0, Color::from_rgba(255, 255, 255, 40));
        (ui.text)(t.input, ir.x + 6.0, ir.y + 18.0, 13.0, DIM);
        // what plays into it
        let src = self.source.as_ref().map_or(t.model, |s| s.1.as_str());
        (ui.text)(&fit(ui, src, 11, 70.0), ir.x, ir.bottom() + 14.0, 11.0, GOLD);
        level_bar(ir.x + 17.0, ir.y + 26.0, 16.0, ir.h - 34.0, board.in_level.get());
        // pedals
        let hot = self.hot(&l, m);
        for (i, (d, f)) in l.pedals.iter().enumerate() {
            if Some(d.id) == moving {
                draw_rectangle_lines(f.rect.x, f.rect.y, f.rect.w, f.rect.h, 2.0, Color::from_rgba(255, 255, 255, 50));
                continue;
            }
            let n = format!("{}", i + 1);
            draw_pedal(ui, d, f, Size::Large, lang, hot, Some(&n), self.selected == Some(d.id));
        }
        let lim_active = matches!(self.hands.grab, Some(Grab::Knob { t: Target::Limiter, .. })) || l.limiter.knobs[0].1.distance(m) <= 24.0;
        draw_limiter(ui, board, &l.limiter, Size::Large, lang, lim_active, None);
        let or = l.output;
        draw_rectangle(or.x, or.y, or.w, or.h, Color::from_rgba(44, 40, 36, 255));
        draw_rectangle_lines(or.x, or.y, or.w, or.h, 1.0, Color::from_rgba(255, 255, 255, 40));
        (ui.text)(t.output, or.x + 8.0, or.y + 22.0, 14.0, DIM);
        level_bar(or.x + 22.0, or.y + 34.0, 20.0, or.h - 46.0, board.out_level.get());
        if l.pedals.is_empty() {
            (ui.text)(t.empty, br.x + 90.0, br.y + LARGE_H + 60.0, 17.0, DIM);
        }
        // drop marker for a pedal or a new device being dragged
        let dragging = match self.hands.grab {
            Some(Grab::Move { id, moved: true, .. }) => Some(Some(id)),
            Some(Grab::New { moved: true, .. }) => Some(None),
            _ => None,
        };
        if let Some(moving_id) = dragging {
            if br.contains(m) {
                let others: Vec<&Face> = l.pedals.iter().filter(|(d, _)| Some(d.id) != moving_id).map(|p| &p.1).collect();
                let centres: Vec<(u32, Vec2)> = l.pedals.iter().map(|(d, f)| (d.id, f.rect.center())).collect();
                let at = drop_index(&centres, moving_id, m, true);
                let r = if at < others.len() {
                    let f = others[at].rect;
                    Rect::new(f.x - PEDAL_GAP / 2.0 - 2.0, f.y - 6.0, 4.0, f.h + 12.0)
                } else {
                    let f = others.last().map_or(l.limiter.rect, |f| f.rect);
                    Rect::new(f.right() + PEDAL_GAP / 2.0 - 2.0, f.y - 6.0, 4.0, f.h + 12.0)
                };
                draw_rectangle(r.x, r.y, r.w, r.h, GOLD);
            }
        }
        clip(None);
        // more below / above
        let max = (l.content_h - br.h).max(0.0);
        if self.scroll < max - 0.5 {
            let c = vec2(br.center().x, br.bottom() - 14.0);
            draw_triangle(vec2(c.x - 12.0, c.y - 6.0), vec2(c.x + 12.0, c.y - 6.0), vec2(c.x, c.y + 6.0), GOLD);
        }
        if self.scroll > 0.5 {
            let c = vec2(br.center().x, br.y + 14.0);
            draw_triangle(vec2(c.x - 12.0, c.y + 6.0), vec2(c.x + 12.0, c.y + 6.0), vec2(c.x, c.y - 6.0), GOLD);
        }

        // ---- footer: the selected pedal, its tools, help ----
        let fr = l.footer;
        draw_rectangle(fr.x, fr.y, fr.w, fr.h, Color::from_rgba(32, 28, 25, 255));
        let sel = self.selected.and_then(|id| board.find(id));
        let sel_plugin = sel.as_ref().is_some_and(|d| d.plugin.as_ref().is_some_and(|p| p.loaded()));
        let desc_w = if sel_plugin { l.plugin_tools[0].x } else { l.tools[0].x } - fr.x - 24.0;
        match (&sel, hovered) {
            (_, Some(Item::Kind(k))) => {
                (ui.text)(k.name(lang), fr.x + 12.0, fr.y + 22.0, 17.0, GOLD);
                (ui.text)(&fit(ui, k.desc(lang), 15, desc_w), fr.x + 12.0, fr.y + 44.0, 15.0, WHITE);
            }
            (_, Some(Item::Plugin(i))) => {
                if let Some(p) = self.plugins.get(i) {
                    (ui.text)(&fit(ui, &p.name, 17, desc_w), fr.x + 12.0, fr.y + 22.0, 17.0, GOLD);
                    let desc = format!("VST3 · {} · {} · {}", p.vendor, p.sub, p.file_name());
                    (ui.text)(&fit(ui, &desc, 15, desc_w), fr.x + 12.0, fr.y + 44.0, 15.0, WHITE);
                }
            }
            (_, Some(Item::Source(None))) => {
                (ui.text)(t.model, fr.x + 12.0, fr.y + 22.0, 17.0, GOLD);
                (ui.text)(&fit(ui, t.model_desc, 15, desc_w), fr.x + 12.0, fr.y + 44.0, 15.0, WHITE);
            }
            (_, Some(Item::Source(Some(i)))) => {
                if let Some(p) = self.instruments.get(i) {
                    (ui.text)(&fit(ui, &p.name, 17, desc_w), fr.x + 12.0, fr.y + 22.0, 17.0, GOLD);
                    let desc = format!("{} · {} · {}", t.inst_desc, p.vendor, p.file_name());
                    (ui.text)(&fit(ui, &desc, 15, desc_w), fr.x + 12.0, fr.y + 44.0, 15.0, WHITE);
                }
            }
            (_, Some(_)) => {}
            (Some(d), None) => {
                let pos = l.pedals.iter().position(|(x, _)| x.id == d.id).map_or(0, |i| i + 1);
                (ui.text)(&fit(ui, &format!("{pos}. {}", d.name(lang)), 17, desc_w), fr.x + 12.0, fr.y + 22.0, 17.0, GOLD);
                (ui.text)(&fit(ui, &d.desc(lang), 15, desc_w), fr.x + 12.0, fr.y + 44.0, 15.0, WHITE);
            }
            (None, None) => {
                (ui.text)(t.no_select, fr.x + 12.0, fr.y + 22.0, 16.0, DIM);
                (ui.text)(&fit(ui, t.browser_hint, 15, desc_w), fr.x + 12.0, fr.y + 44.0, 15.0, DIM);
            }
        }
        for (i, r) in l.tools.iter().enumerate() {
            let label = match TOOLS[i] {
                Tool::Earlier => t.earlier,
                Tool::Later => t.later,
                Tool::Toggle => {
                    if sel.as_ref().is_some_and(|d| d.params.on()) {
                        t.turn_off
                    } else {
                        t.turn_on
                    }
                }
                Tool::Duplicate => t.duplicate,
                Tool::Reset => t.reset,
                Tool::Remove => t.remove,
            };
            button(ui, *r, label, false, sel.is_some(), 14.0);
        }
        if sel_plugin {
            button(ui, l.plugin_tools[0], t.plugin_ui, false, true, 14.0);
            button(ui, l.plugin_tools[1], t.params, false, true, 14.0);
        }
        for (k, line) in t.help.iter().enumerate() {
            let s = line.replace("{board_editor}", close_key);
            let s = fit(ui, &s, 13, fr.w - 24.0);
            (ui.text)(&s, fr.x + 12.0, fr.y + 78.0 + k as f32 * 19.0, 13.0, Color::from_rgba(200, 188, 168, 255));
        }

        // a pedal or new device under the mouse while dragging
        match self.hands.grab {
            Some(Grab::Move { id, grip, moved: true, .. }) => {
                if let Some((d, f)) = l.pedals.iter().find(|(d, _)| d.id == id) {
                    let r = Rect::new(m.x - grip.x, m.y - grip.y, f.rect.w, f.rect.h);
                    draw_pedal(ui, d, &face(d, r, Size::Large), Size::Large, lang, None, None, true);
                }
            }
            Some(Grab::New { item, moved: true, .. }) => {
                let (name, color, w) = match item {
                    Item::Kind(k) => (k.name(lang).to_owned(), k.spec().color, width_for(Look::kind(k), Size::Large)),
                    Item::Plugin(i) => (self.plugins.get(i).map_or_else(String::new, |p| p.name.clone()), (60, 90, 130), 200.0),
                    _ => (String::new(), (60, 60, 60), 132.0),
                };
                let w = w * 0.6;
                let r = Rect::new(m.x - w / 2.0, m.y - 30.0, w, 60.0);
                draw_rectangle(r.x, r.y, r.w, r.h, rgb(color, 0.9));
                draw_rectangle_lines(r.x, r.y, r.w, r.h, 2.0, GOLD);
                let s = fit(ui, &name, 15, r.w - 10.0);
                (ui.text)(&s, r.x + 6.0, r.y + 36.0, 15.0, ink(color, true));
            }
            _ => {}
        }
        if let Some(menu) = &self.menu {
            menu.draw(ui, board, lang);
        }
        if let Some(id) = self.params_for {
            self.draw_params(board, id, lang, ui);
        }
    }

    fn add_plugin(&mut self, board: &BoardShared, info: &PluginInfo, at: Option<usize>, o: &mut EditorOutcome) {
        match board.add_plugin(info, at) {
            Ok(id) => {
                self.selected = Some(id);
                o.changed = true;
            }
            Err(e) => self.flash(&e),
        }
    }

    pub fn open_params(&mut self, id: u32) {
        self.selected = Some(id);
        self.params_for = Some(id);
        self.params_scroll = 0.0;
        self.menu = None;
    }

    /// Parameters worth listing (not hidden), with their indices.
    fn param_list(board: &BoardShared, id: u32) -> Option<(Device, Vec<crate::vsthost::ParamInfo>)> {
        let d = board.find(id)?;
        let p = d.plugin.as_ref()?;
        let list = p.params().into_iter().filter(|q| q.flags as u32 & 16 == 0).collect();
        Some((d, list))
    }

    fn update_params(&mut self, board: &BoardShared, o: &mut EditorOutcome) {
        let Some(id) = self.params_for else { return };
        let Some((d, list)) = Self::param_list(board, id) else {
            self.params_for = None;
            return;
        };
        let m = mouse();
        let l = params_layout(list.len(), self.params_scroll);
        let wheel = mouse_wheel().1;
        if wheel != 0.0 {
            self.params_scroll -= 3.0 * PARAM_ROW * wheel.signum();
        }
        self.params_scroll = self.params_scroll.clamp(0.0, (l.content_h - l.list.h).max(0.0));
        if is_key_pressed(KeyCode::Escape) {
            self.params_for = None;
            return;
        }
        if !is_mouse_button_pressed(MouseButton::Left) {
            return;
        }
        if l.close.contains(m) || !l.panel.contains(m) {
            self.params_for = None;
            return;
        }
        let Some(p) = &d.plugin else { return };
        let map = p.map();
        for (i, row) in &l.rows {
            if !l.list.contains(m) || !row.contains(m) {
                continue;
            }
            let q = &list[*i];
            if !q.usable() {
                return;
            }
            for k in 0..MAX_KNOBS {
                if slot_rect(*row, k).contains(m) && k <= map.len() {
                    if map.get(k) == Some(&q.id) {
                        p.assign(k, None, &d.params);
                    } else {
                        p.assign(k, Some(q.id), &d.params);
                    }
                    o.changed = true;
                }
            }
        }
    }

    fn draw_params(&self, board: &BoardShared, id: u32, lang: Lang, ui: &Ui) {
        let Some((d, list)) = Self::param_list(board, id) else { return };
        let Some(p) = &d.plugin else { return };
        let t = btext(lang);
        let m = mouse();
        let l = params_layout(list.len(), self.params_scroll);
        draw_rectangle(0.0, 0.0, screen_width(), screen_height(), Color::new(0.0, 0.0, 0.0, 0.45));
        let r = l.panel;
        draw_rectangle(r.x + 4.0, r.y + 5.0, r.w, r.h, Color::from_rgba(0, 0, 0, 120));
        draw_rectangle(r.x, r.y, r.w, r.h, Color::from_rgba(30, 32, 38, 255));
        draw_rectangle_lines(r.x, r.y, r.w, r.h, 2.0, Color::from_rgba(90, 140, 200, 255));
        let title = format!("{} - {}", d.name(lang), t.params.trim_end_matches('.'));
        (ui.text)(&fit(ui, &title, 19, r.w - 120.0), r.x + 14.0, r.y + 32.0, 19.0, GOLD);
        (ui.text)(&fit(ui, t.params_hint, 13, r.w - 28.0), r.x + 14.0, r.y + 58.0, 13.0, Color::from_rgba(200, 188, 168, 255));
        button(ui, l.close, t.close, false, true, 14.0);
        let map = p.map();
        clip(Some(l.list));
        for (i, row) in &l.rows {
            if row.bottom() < l.list.y || row.y > l.list.bottom() {
                continue;
            }
            let q = &list[*i];
            let on_knob = map.iter().position(|&x| x == q.id);
            let hot = row.contains(m) && l.list.contains(m);
            let bg = if on_knob.is_some() {
                Color::from_rgba(52, 62, 78, 255)
            } else if hot {
                Color::from_rgba(44, 46, 54, 255)
            } else {
                Color::from_rgba(36, 38, 44, 255)
            };
            draw_rectangle(row.x, row.y, row.w, row.h, bg);
            let col = if q.usable() { WHITE } else { DIM };
            (ui.text)(&fit(ui, &q.title, 15, 200.0), row.x + 10.0, row.y + 19.0, 15.0, col);
            (ui.text)(&fit(ui, &p.param_text(q.id), 14, 150.0), row.x + 220.0, row.y + 19.0, 14.0, Color::from_rgba(200, 200, 210, 255));
            if q.usable() {
                for k in 0..MAX_KNOBS {
                    let sr = slot_rect(*row, k);
                    let lit = on_knob == Some(k);
                    let can = k <= map.len();
                    button(ui, sr, &format!("{}", k + 1), lit, can || lit, 13.0);
                }
            }
        }
        clip(None);
    }

    fn hot(&self, l: &EdLayout, m: Vec2) -> Option<Hot> {
        if let Some((Target::Dev(id), part)) = self.hands.hot() {
            return Some(Hot { id, part, grabbed: true });
        }
        if self.hands.grab.is_some() || self.menu.is_some() || !l.board.contains(m) {
            return None;
        }
        l.pedals.iter().find_map(|(d, f)| f.part_at(m).map(|part| Hot { id: d.id, part, grabbed: false }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn faces_fit_their_pedals() {
        for k in KINDS {
            // each pedal, and the same knob count laid out as a plugin (wide)
            for wide in [false, true] {
                let look = Look { wide: wide && !k.spec().treadle, ..Look::kind(k) };
                for size in [Size::Small, Size::Large] {
                    let h = if size == Size::Small { 100.0 } else { LARGE_H };
                    let r = Rect::new(0.0, 0.0, width_for(look, size), h);
                    let f = face_for(look, r, size);
                    let n = f.knobs.len() + f.treadle.is_some() as usize;
                    assert_eq!(n, k.knob_count(), "{k:?} {size:?}");
                    for &(_, c, rad) in &f.knobs {
                        assert!(c.x - rad >= r.x && c.x + rad <= r.right() && c.y - rad >= r.y && c.y + rad <= r.bottom(), "{k:?} {size:?}");
                    }
                    if let Some((_, t)) = f.treadle {
                        assert!(t.x >= r.x && t.right() <= r.right() && t.bottom() <= r.bottom());
                    }
                    // knobs don't overlap
                    for (i, a) in f.knobs.iter().enumerate() {
                        for b in &f.knobs[i + 1..] {
                            assert!(a.1.distance(b.1) > a.2 + b.2, "{k:?} {size:?}");
                        }
                    }
                    // every part can be hit
                    for &(kn, c, _) in &f.knobs {
                        assert_eq!(f.part_at(c), Some(Part::Knob(kn)));
                    }
                }
            }
        }
        // a plugin without knobs still gets a pedal
        let f = face_for(Look { n: 0, treadle: false, wide: true }, Rect::new(0.0, 0.0, width_for(Look { n: 0, treadle: false, wide: true }, Size::Large), LARGE_H), Size::Large);
        assert!(f.knobs.is_empty() && f.switch.is_some());
    }

    #[test]
    fn dropping_finds_the_slot() {
        let centres = [(1, vec2(100.0, 50.0)), (2, vec2(200.0, 50.0)), (3, vec2(300.0, 50.0))];
        assert_eq!(drop_index(&centres, None, vec2(10.0, 50.0), false), 0);
        assert_eq!(drop_index(&centres, None, vec2(250.0, 50.0), false), 2);
        // moving pedal 1 past pedal 2: lands after it
        assert_eq!(drop_index(&centres, Some(1), vec2(250.0, 50.0), false), 1);
        // two rows
        let rows = [(1, vec2(100.0, 100.0)), (2, vec2(300.0, 100.0)), (3, vec2(100.0, 400.0))];
        assert_eq!(drop_index(&rows, None, vec2(500.0, 100.0), true), 2);
        assert_eq!(drop_index(&rows, None, vec2(50.0, 400.0), true), 2);
        assert_eq!(drop_index(&rows, None, vec2(500.0, 400.0), true), 3);
    }
}
