//! Rebindable keys and the options screen that edits them.
//!
//! Guitar bindings are saved in keys_guitar.cfg beside the executable.
//! Help texts use `{id}` placeholders that [`Keymap::fill`] replaces with
//! the current key, so the on-screen help follows the bindings.
//!
//! `Esc` (close / quit) and `F10` (open the options) are fixed.

use std::path::PathBuf;

use macroquad::prelude::*;

use crate::i18n::Lang;

/// Key that opens the options screen (not rebindable).
pub const OPTIONS_KEY: KeyCode = KeyCode::F10;
pub const SLOTS: usize = 2;

pub struct Action {
    pub id: &'static str,
    pub group: (&'static str, &'static str),
    pub label: (&'static str, &'static str),
    pub default: [Option<KeyCode>; SLOTS],
}

fn act(id: &'static str, group: (&'static str, &'static str), en: &'static str, ko: &'static str, keys: [Option<KeyCode>; SLOTS]) -> Action {
    Action { id, group, label: (en, ko), default: keys }
}

use KeyCode as K;
fn k1(a: KeyCode) -> [Option<KeyCode>; SLOTS] {
    [Some(a), None]
}
fn k2(a: KeyCode, b: KeyCode) -> [Option<KeyCode>; SLOTS] {
    [Some(a), Some(b)]
}

const CHORDS: (&str, &str) = ("Chords", "코드");
const LEFT: (&str, &str) = ("Left hand: scale notes", "왼손: 스케일 음");
const RIGHT: (&str, &str) = ("Right hand", "오른손");
const SCALE: (&str, &str) = ("Scale", "스케일");
const SCORE: (&str, &str) = ("Score", "악보");
const EFFECTS: (&str, &str) = ("Effects", "이펙터");
const RHYTHM: (&str, &str) = ("Auto rhythm", "자동 리듬");
const GENERAL: (&str, &str) = ("General", "일반");

/// Ids for code that loops over them.
pub const CHORD_IDS: [&str; 7] = ["chord1", "chord2", "chord3", "chord4", "chord5", "chord6", "chord7"];
pub const LOW_IDS: [&str; 10] = ["low1", "low2", "low3", "low4", "low5", "low6", "low7", "low8", "low9", "low10"];
pub const HIGH_IDS: [&str; 10] = ["high1", "high2", "high3", "high4", "high5", "high6", "high7", "high8", "high9", "high10"];
pub const PEDAL_IDS: [&str; 7] = ["pedal1", "pedal2", "pedal3", "pedal4", "pedal5", "pedal6", "pedal7"];

fn common_chords() -> Vec<Action> {
    vec![
        act("chord1", CHORDS, "Chord I", "코드 I", k1(K::Key1)),
        act("chord2", CHORDS, "Chord II", "코드 II", k1(K::Key2)),
        act("chord3", CHORDS, "Chord III", "코드 III", k1(K::Key3)),
        act("chord4", CHORDS, "Chord IV", "코드 IV", k1(K::Key4)),
        act("chord5", CHORDS, "Chord V", "코드 V", k1(K::Key5)),
        act("chord6", CHORDS, "Chord VI", "코드 VI", k1(K::Key6)),
        act("chord7", CHORDS, "Chord VII", "코드 VII", k1(K::Key7)),
        act("seventh", CHORDS, "7th chords on/off", "7화음 켬/끔", k1(K::Key8)),
    ]
}

fn common_fingers() -> Vec<Action> {
    vec![
        act("low1", LEFT, "Scale note 1", "스케일 음 1", k1(K::A)),
        act("low2", LEFT, "Scale note 2", "스케일 음 2", k1(K::S)),
        act("low3", LEFT, "Scale note 3", "스케일 음 3", k1(K::D)),
        act("low4", LEFT, "Scale note 4", "스케일 음 4", k1(K::F)),
        act("low5", LEFT, "Scale note 5", "스케일 음 5", k1(K::G)),
        act("low6", LEFT, "Scale note 6", "스케일 음 6", k1(K::H)),
        act("low7", LEFT, "Scale note 7", "스케일 음 7", k1(K::J)),
        act("low8", LEFT, "Scale note 8", "스케일 음 8", k1(K::K)),
        act("low9", LEFT, "Scale note 9", "스케일 음 9", k1(K::L)),
        act("low10", LEFT, "Scale note 10", "스케일 음 10", k1(K::Semicolon)),
        act("high1", LEFT, "Note 1, octave up", "음 1, 옥타브 위", k1(K::Q)),
        act("high2", LEFT, "Note 2, octave up", "음 2, 옥타브 위", k1(K::W)),
        act("high3", LEFT, "Note 3, octave up", "음 3, 옥타브 위", k1(K::E)),
        act("high4", LEFT, "Note 4, octave up", "음 4, 옥타브 위", k1(K::R)),
        act("high5", LEFT, "Note 5, octave up", "음 5, 옥타브 위", k1(K::T)),
        act("high6", LEFT, "Note 6, octave up", "음 6, 옥타브 위", k1(K::Y)),
        act("high7", LEFT, "Note 7, octave up", "음 7, 옥타브 위", k1(K::U)),
        act("high8", LEFT, "Note 8, octave up", "음 8, 옥타브 위", k1(K::I)),
        act("high9", LEFT, "Note 9, octave up", "음 9, 옥타브 위", k1(K::O)),
        act("high10", LEFT, "Note 10, octave up", "음 10, 옥타브 위", k1(K::P)),
    ]
}

fn common_scale() -> Vec<Action> {
    vec![
        act("root_up", SCALE, "Root up", "근음 올리기", k1(K::Right)),
        act("root_down", SCALE, "Root down", "근음 내리기", k1(K::Left)),
        act("scale_next", SCALE, "Next scale type", "다음 스케일 종류", k1(K::Up)),
        act("scale_prev", SCALE, "Previous scale type", "이전 스케일 종류", k1(K::Down)),
    ]
}

/// Keyboard actions of the guitar, in options-screen order.
pub fn guitar() -> Vec<Action> {
    let mut v = common_chords();
    // in a chord set of the player's own, the chord keys play its slots 1-8
    const SLOT_LABELS: [(&str, &str); 8] = [
        ("Chord I / set slot 1", "코드 I / 세트 1번"),
        ("Chord II / set slot 2", "코드 II / 세트 2번"),
        ("Chord III / set slot 3", "코드 III / 세트 3번"),
        ("Chord IV / set slot 4", "코드 IV / 세트 4번"),
        ("Chord V / set slot 5", "코드 V / 세트 5번"),
        ("Chord VI / set slot 6", "코드 VI / 세트 6번"),
        ("Chord VII / set slot 7", "코드 VII / 세트 7번"),
        ("7th chords on/off / set slot 8", "7화음 켬/끔 / 세트 8번"),
    ];
    for (a, l) in v.iter_mut().zip(SLOT_LABELS) {
        a.label = l;
    }
    v.extend([
        act("chord_set_next", CHORDS, "Next chord set", "다음 코드 세트", k1(K::Key9)),
        act("chord_set_prev", CHORDS, "Previous chord set (also Shift + next set)", "이전 코드 세트 (Shift + 다음 세트 키도)", [None, None]),
        act("variation", CHORDS, "Variation pattern (hold with a chord key)", "변주 패턴 (코드 키와 함께 누름)", k2(K::LeftShift, K::RightShift)),
        act("chord_off", CHORDS, "Open strings (no chord)", "개방현 (코드 해제)", k2(K::Key0, K::GraveAccent)),
        act("capo_down", CHORDS, "Capo down", "카포 내리기", k1(K::LeftBracket)),
        act("capo_up", CHORDS, "Capo up", "카포 올리기", k1(K::RightBracket)),
        act("key_pick", LEFT, "Note keys also pick on/off", "운지 키로 피킹 켬/끔", k1(K::C)),
    ]);
    v.extend(common_fingers());
    v.extend([
        act("strum_down", RIGHT, "Down-strum", "다운 스트럼", k1(K::Space)),
        act("strum_up", RIGHT, "Up-strum", "업 스트럼", k1(K::B)),
    ]);
    v.extend(common_scale());
    v.extend([
        act("pedal1", EFFECTS, "Pedal 1 on/off (board order)", "1번 페달 켬/끔 (보드 순서)", k1(K::F1)),
        act("pedal2", EFFECTS, "Pedal 2 on/off", "2번 페달 켬/끔", k1(K::F2)),
        act("pedal3", EFFECTS, "Pedal 3 on/off", "3번 페달 켬/끔", k1(K::F3)),
        act("pedal4", EFFECTS, "Pedal 4 on/off", "4번 페달 켬/끔", k1(K::F4)),
        act("pedal5", EFFECTS, "Pedal 5 on/off", "5번 페달 켬/끔", k1(K::F5)),
        act("pedal6", EFFECTS, "Pedal 6 on/off", "6번 페달 켬/끔", k1(K::F6)),
        act("pedal7", EFFECTS, "Pedal 7 on/off", "7번 페달 켬/끔", k1(K::F7)),
        act("limiter", EFFECTS, "Limiter on/off", "리미터 켬/끔", k1(K::F12)),
        act("board_editor", EFFECTS, "Pedalboard editor (add / arrange devices)", "페달보드 편집 (장비 추가·배치)", k1(K::F11)),
        act("play", SCORE, "Play / pause score", "악보 재생/일시정지", k2(K::Enter, K::KpEnter)),
        act("open_score", SCORE, "Open score file...", "악보 파일 열기...", k1(K::F8)),
        act("next_score", SCORE, "Next score in scores/", "scores 폴더의 다음 악보", k1(K::N)),
        act("tempo_down", SCORE, "Tempo -5%", "템포 -5%", k1(K::Comma)),
        act("tempo_up", SCORE, "Tempo +5%", "템포 +5%", k1(K::Period)),
        act("rhythm_toggle", RHYTHM, "Start / stop auto rhythm", "자동 리듬 시작/정지", k1(K::V)),
        act("rhythm_editor", RHYTHM, "Rhythm templates (edit)", "리듬 템플릿 (편집)", k1(K::F9)),
        act("rhythm_next", RHYTHM, "Next rhythm template", "다음 리듬 템플릿", k1(K::Slash)),
        act("bpm_down", RHYTHM, "Rhythm tempo -5 BPM", "리듬 템포 -5 BPM", k1(K::Z)),
        act("bpm_up", RHYTHM, "Rhythm tempo +5 BPM", "리듬 템포 +5 BPM", k1(K::X)),
        act("preset_prev", RHYTHM, "Previous performance preset", "이전 연주 프리셋", k1(K::PageUp)),
        act("preset_next", RHYTHM, "Next performance preset", "다음 연주 프리셋", k1(K::PageDown)),
        act("reverb", EFFECTS, "Reverb on/off (2nd key)", "리버브 켬/끔 (두 번째 키)", k1(K::M)),
        act("vol_down", GENERAL, "Volume down", "볼륨 내리기", k1(K::Minus)),
        act("vol_up", GENERAL, "Volume up", "볼륨 올리기", k1(K::Equal)),
        act("lang", GENERAL, "Language (한국어 / English)", "언어 (한국어 / English)", k1(K::Tab)),
        act("help", GENERAL, "Help (keys and mouse)", "도움말 (키와 마우스)", k1(K::Home)),
    ]);
    v
}

/// Keys that can be bound: (key, name in the file, label on screen).
/// The numpad digit that also plays what a top-row digit is bound to.
/// (With Num Lock off the numpad sends Home, PgUp, the arrows ... instead.)
pub fn numpad_twin(k: KeyCode) -> Option<KeyCode> {
    use KeyCode as K;
    Some(match k {
        K::Key0 => K::Kp0,
        K::Key1 => K::Kp1,
        K::Key2 => K::Kp2,
        K::Key3 => K::Kp3,
        K::Key4 => K::Kp4,
        K::Key5 => K::Kp5,
        K::Key6 => K::Kp6,
        K::Key7 => K::Kp7,
        K::Key8 => K::Kp8,
        K::Key9 => K::Kp9,
        _ => return None,
    })
}

const KEY_NAMES: &[(KeyCode, &str, &str)] = &[
    (K::A, "A", "A"), (K::B, "B", "B"), (K::C, "C", "C"), (K::D, "D", "D"), (K::E, "E", "E"),
    (K::F, "F", "F"), (K::G, "G", "G"), (K::H, "H", "H"), (K::I, "I", "I"), (K::J, "J", "J"),
    (K::K, "K", "K"), (K::L, "L", "L"), (K::M, "M", "M"), (K::N, "N", "N"), (K::O, "O", "O"),
    (K::P, "P", "P"), (K::Q, "Q", "Q"), (K::R, "R", "R"), (K::S, "S", "S"), (K::T, "T", "T"),
    (K::U, "U", "U"), (K::V, "V", "V"), (K::W, "W", "W"), (K::X, "X", "X"), (K::Y, "Y", "Y"),
    (K::Z, "Z", "Z"),
    (K::Key0, "Key0", "0"), (K::Key1, "Key1", "1"), (K::Key2, "Key2", "2"), (K::Key3, "Key3", "3"),
    (K::Key4, "Key4", "4"), (K::Key5, "Key5", "5"), (K::Key6, "Key6", "6"), (K::Key7, "Key7", "7"),
    (K::Key8, "Key8", "8"), (K::Key9, "Key9", "9"),
    (K::F1, "F1", "F1"), (K::F2, "F2", "F2"), (K::F3, "F3", "F3"), (K::F4, "F4", "F4"),
    (K::F5, "F5", "F5"), (K::F6, "F6", "F6"), (K::F7, "F7", "F7"), (K::F8, "F8", "F8"),
    (K::F9, "F9", "F9"), (K::F11, "F11", "F11"), (K::F12, "F12", "F12"),
    (K::Space, "Space", "Space"), (K::Enter, "Enter", "Enter"), (K::Tab, "Tab", "Tab"),
    (K::Backspace, "Backspace", "Backspace"), (K::Insert, "Insert", "Ins"), (K::Delete, "Delete", "Del"),
    (K::Home, "Home", "Home"), (K::End, "End", "End"), (K::PageUp, "PageUp", "PgUp"), (K::PageDown, "PageDown", "PgDn"),
    (K::Left, "Left", "←"), (K::Right, "Right", "→"), (K::Up, "Up", "↑"), (K::Down, "Down", "↓"),
    (K::Minus, "Minus", "-"), (K::Equal, "Equal", "="), (K::LeftBracket, "LeftBracket", "["),
    (K::RightBracket, "RightBracket", "]"), (K::Backslash, "Backslash", "\\"), (K::Semicolon, "Semicolon", ";"),
    (K::Apostrophe, "Apostrophe", "'"), (K::Comma, "Comma", ","), (K::Period, "Period", "."),
    (K::Slash, "Slash", "/"), (K::GraveAccent, "GraveAccent", "`"), (K::CapsLock, "CapsLock", "Caps"),
    (K::LeftShift, "LeftShift", "L-Shift"), (K::RightShift, "RightShift", "R-Shift"),
    (K::LeftControl, "LeftControl", "L-Ctrl"), (K::RightControl, "RightControl", "R-Ctrl"),
    (K::LeftAlt, "LeftAlt", "L-Alt"), (K::RightAlt, "RightAlt", "R-Alt"),
    (K::Kp0, "Kp0", "Num0"), (K::Kp1, "Kp1", "Num1"), (K::Kp2, "Kp2", "Num2"), (K::Kp3, "Kp3", "Num3"),
    (K::Kp4, "Kp4", "Num4"), (K::Kp5, "Kp5", "Num5"), (K::Kp6, "Kp6", "Num6"), (K::Kp7, "Kp7", "Num7"),
    (K::Kp8, "Kp8", "Num8"), (K::Kp9, "Kp9", "Num9"), (K::KpDecimal, "KpDecimal", "Num."),
    (K::KpDivide, "KpDivide", "Num/"), (K::KpMultiply, "KpMultiply", "Num*"), (K::KpSubtract, "KpSubtract", "Num-"),
    (K::KpAdd, "KpAdd", "Num+"), (K::KpEnter, "KpEnter", "NumEnter"),
];

pub fn key_label(k: KeyCode) -> Option<&'static str> {
    KEY_NAMES.iter().find(|e| e.0 == k).map(|e| e.2)
}

fn key_file_name(k: KeyCode) -> Option<&'static str> {
    KEY_NAMES.iter().find(|e| e.0 == k).map(|e| e.1)
}

fn parse_key(name: &str) -> Option<KeyCode> {
    KEY_NAMES.iter().find(|e| e.1.eq_ignore_ascii_case(name.trim())).map(|e| e.0)
}

pub struct Keymap {
    app: &'static str,
    pub actions: Vec<Action>,
    pub keys: Vec<[Option<KeyCode>; SLOTS]>,
}

impl Keymap {
    /// Defaults for `actions`, overridden by `keys_<app>.cfg` if it exists.
    pub fn load(app: &'static str, actions: Vec<Action>) -> Self {
        let mut km = Self::defaults(app, actions);
        if let Some(text) = km.path().and_then(|p| std::fs::read_to_string(p).ok()) {
            km.apply(&text);
        }
        km
    }

    pub fn defaults(app: &'static str, actions: Vec<Action>) -> Self {
        let keys = actions.iter().map(|a| a.default).collect();
        Self { app, actions, keys }
    }

    fn path(&self) -> Option<PathBuf> {
        crate::portable::config_path(format!("keys_{}.cfg", self.app))
    }

    /// Read `id=Key,Key` lines (`-` = empty slot). Unknown ids and keys are skipped.
    pub fn apply(&mut self, text: &str) {
        for line in text.lines() {
            let Some((id, rest)) = line.split_once('=') else { continue };
            let Some(i) = self.actions.iter().position(|a| a.id == id.trim()) else { continue };
            let mut slots = [None; SLOTS];
            for (s, name) in rest.split(',').take(SLOTS).enumerate() {
                slots[s] = parse_key(name);
            }
            self.keys[i] = slots;
        }
    }

    pub fn serialize(&self) -> String {
        let mut out = String::from("# Smallest Guitar key bindings - edit in the app with F10\n");
        for (a, keys) in self.actions.iter().zip(&self.keys) {
            let names: Vec<&str> = keys.iter().map(|k| k.and_then(key_file_name).unwrap_or("-")).collect();
            out.push_str(&format!("{}={}\n", a.id, names.join(",")));
        }
        out
    }

    pub fn save(&self) {
        if let Some(p) = self.path() {
            let _ = std::fs::write(p, self.serialize());
        }
    }

    fn index(&self, id: &str) -> usize {
        match self.actions.iter().position(|a| a.id == id) {
            Some(i) => i,
            None => panic!("unknown key action '{id}'"),
        }
    }

    pub fn has(&self, id: &str) -> bool {
        self.actions.iter().any(|a| a.id == id)
    }

    /// Held down this frame.
    pub fn down(&self, id: &str) -> bool {
        self.keys_of(id).any(is_key_down)
    }

    /// Went down this frame.
    pub fn pressed(&self, id: &str) -> bool {
        self.keys_of(id).any(is_key_pressed)
    }

    /// The keys that play `id`: its own, plus the numpad twin of a top-row
    /// digit (`1` also answers to `Num1`) while that numpad key is free.
    pub fn keys_of(&self, id: &str) -> impl Iterator<Item = KeyCode> + '_ {
        let own = self.keys[self.index(id)].iter().flatten().copied();
        let twins = own.clone().filter_map(numpad_twin).filter(|t| !self.is_bound(*t));
        own.chain(twins)
    }

    /// Some action has `key` bound to it.
    pub fn is_bound(&self, key: KeyCode) -> bool {
        self.keys.iter().flatten().flatten().any(|k| *k == key)
    }

    /// Label of the first key bound to `id` ("—" if none).
    pub fn label(&self, id: &str) -> &'static str {
        self.keys[self.index(id)].iter().flatten().find_map(|k| key_label(*k)).unwrap_or("—")
    }

    /// Replace `{id}` placeholders with the bound keys.
    pub fn fill(&self, template: &str) -> String {
        let mut out = String::with_capacity(template.len() + 16);
        let mut rest = template;
        while let Some(open) = rest.find('{') {
            out.push_str(&rest[..open]);
            let after = &rest[open + 1..];
            match after.find('}') {
                Some(close) if self.has(&after[..close]) => {
                    out.push_str(self.label(&after[..close]));
                    rest = &after[close + 1..];
                }
                _ => {
                    out.push('{');
                    rest = after;
                }
            }
        }
        out.push_str(rest);
        out
    }

    /// Bind `key` to slot `slot` of action `i`. The key is taken away from
    /// any other action that had it; returns that action's index.
    pub fn assign(&mut self, i: usize, slot: usize, key: KeyCode) -> Option<usize> {
        let mut moved = None;
        for (j, keys) in self.keys.iter_mut().enumerate() {
            for (s, k) in keys.iter_mut().enumerate() {
                if *k == Some(key) && (j, s) != (i, slot) {
                    *k = None;
                    if j != i {
                        moved = Some(j);
                    }
                }
            }
        }
        self.keys[i][slot] = Some(key);
        moved
    }

    pub fn clear(&mut self, i: usize, slot: usize) {
        self.keys[i][slot] = None;
    }

    pub fn reset(&mut self) {
        self.keys = self.actions.iter().map(|a| a.default).collect();
    }
}

// ===========================================================================
// options screen
// ===========================================================================

fn pick(lang: Lang, s: (&'static str, &'static str)) -> &'static str {
    match lang {
        Lang::En => s.0,
        Lang::Ko => s.1,
    }
}

const T_TITLE: (&str, &str) = ("Options - key bindings", "옵션 - 키 설정");
const T_HINT: (&str, &str) = (
    "click a box, then press the new key  |  right-click = clear  |  Esc or F10 = close (saved automatically)",
    "칸을 클릭한 뒤 새 키를 누르세요  |  오른쪽 클릭 = 지우기  |  Esc 또는 F10 = 닫기 (자동 저장)",
);
const T_WAIT: (&str, &str) = ("press a key for", "새 키를 누르세요:");
const T_CANCEL: (&str, &str) = ("(Esc = cancel)", "(Esc = 취소)");
const T_RESET: (&str, &str) = ("Reset to defaults", "기본값으로 되돌리기");
const T_CLOSE: (&str, &str) = ("Close", "닫기");
const T_MOVED: (&str, &str) = ("was taken from", "키를 다음 동작에서 옮겼습니다:");
const T_BAD: (&str, &str) = ("that key can't be bound (Esc and F10 are fixed)", "이 키는 쓸 수 없습니다 (Esc와 F10은 고정)");
const T_DONE: (&str, &str) = ("defaults restored", "기본값으로 되돌렸습니다");
const T_KEY: (&str, &str) = ("key", "키");
const T_ALT: (&str, &str) = ("2nd key", "보조 키");

const ROW_H: f32 = 23.0;
const SLOT_W: f32 = 92.0;

enum Item {
    Header(usize),
    Row(usize),
}

struct Layout {
    panel: Rect,
    body: Rect,
    /// (item, x, y) before scrolling
    items: Vec<(Item, f32, f32)>,
    col_w: f32,
    content_h: f32,
    environment: [Rect; 3],
    reset: Rect,
    close: Rect,
}

#[derive(Default)]
pub struct OptionsScreen {
    scroll: f32,
    waiting: Option<(usize, usize)>,
    note: Option<(String, f32)>,
}

/// What the options screen asks the app to do after a frame.
#[derive(PartialEq, Eq, Debug)]
pub enum OptionsResult {
    Open,
    Backup,
    Restore,
    Package,
    Closed,
}

impl OptionsScreen {
    fn layout(km: &Keymap) -> Layout {
        let (w, h) = (screen_width(), screen_height());
        let panel = Rect::new(30.0, 24.0, (w - 60.0).max(300.0), (h - 48.0).max(200.0));
        let body = Rect::new(panel.x + 16.0, panel.y + 126.0, panel.w - 32.0, panel.h - 126.0 - 56.0);
        let cols = if body.w >= 900.0 { 2 } else { 1 };
        let col_w = body.w / cols as f32;
        // headers and rows in order
        let mut seq: Vec<Item> = Vec::new();
        for (i, a) in km.actions.iter().enumerate() {
            if i == 0 || km.actions[i - 1].group != a.group {
                seq.push(Item::Header(i));
            }
            seq.push(Item::Row(i));
        }
        // balanced columns: break in the middle; a group cut in two gets
        // its header again at the top of the second column
        let split = if cols == 1 {
            seq.len()
        } else {
            let mid = seq.len().div_ceil(2);
            if let Some(Item::Row(i)) = seq.get(mid) {
                let i = *i;
                seq.insert(mid, Item::Header(i));
            }
            mid
        };
        let mut items = Vec::with_capacity(seq.len());
        let (mut y, mut col, mut content_h) = (0.0f32, 0usize, 0.0f32);
        for (k, it) in seq.into_iter().enumerate() {
            if k == split && k > 0 {
                col += 1;
                y = 0.0;
            }
            if matches!(it, Item::Header(_)) && y > 0.0 {
                y += 8.0;
            }
            items.push((it, body.x + col as f32 * col_w, body.y + y));
            y += ROW_H;
            content_h = content_h.max(y);
        }
        let by = panel.bottom() - 44.0;
        Layout {
            panel,
            body,
            items,
            col_w,
            content_h,
            environment: std::array::from_fn(|i| {
                let w = ((body.w - 16.0) / 3.0).min(186.0);
                Rect::new(body.x + (w + 8.0) * i as f32, panel.y + 77.0, w, 32.0)
            }),
            reset: Rect::new(panel.right() - 380.0, by, 220.0, 32.0),
            close: Rect::new(panel.right() - 146.0, by, 130.0, 32.0),
        }
    }

    fn slot_rect(x: f32, y: f32, col_w: f32, slot: usize) -> Rect {
        Rect::new(x + col_w - 2.0 * (SLOT_W + 8.0) - 8.0 + slot as f32 * (SLOT_W + 8.0), y + 1.0, SLOT_W, ROW_H - 3.0)
    }

    fn max_scroll(l: &Layout) -> f32 {
        (l.content_h - l.body.h).max(0.0)
    }

    pub fn update(&mut self, km: &mut Keymap, lang: Lang) -> OptionsResult {
        if let Some((_, t)) = &mut self.note {
            *t -= get_frame_time();
            if *t <= 0.0 {
                self.note = None;
            }
        }
        let l = Self::layout(km);
        // ---- waiting for the new key ----
        if let Some((i, slot)) = self.waiting {
            if let Some(key) = get_last_key_pressed() {
                self.waiting = None;
                if key == KeyCode::Escape {
                    return OptionsResult::Open;
                }
                if key == OPTIONS_KEY || key_label(key).is_none() {
                    self.note = Some((pick(lang, T_BAD).to_string(), 3.0));
                    return OptionsResult::Open;
                }
                if let Some(j) = km.assign(i, slot, key) {
                    let msg = format!("'{}' {} {}", key_label(key).unwrap_or("?"), pick(lang, T_MOVED), pick(lang, km.actions[j].label));
                    self.note = Some((msg, 4.0));
                }
                km.save();
            }
            if is_mouse_button_pressed(MouseButton::Right) {
                self.waiting = None;
            }
            return OptionsResult::Open;
        }
        if is_key_pressed(KeyCode::Escape) || is_key_pressed(OPTIONS_KEY) {
            return OptionsResult::Closed;
        }
        // ---- mouse ----
        let wheel = mouse_wheel().1;
        if wheel != 0.0 {
            self.scroll = (self.scroll - wheel.signum() * 3.0 * ROW_H).clamp(0.0, Self::max_scroll(&l));
        }
        self.scroll = self.scroll.min(Self::max_scroll(&l));
        let m = Vec2::from(mouse_position());
        let left = is_mouse_button_pressed(MouseButton::Left);
        let right = is_mouse_button_pressed(MouseButton::Right);
        if left {
            for (r, action) in l.environment.iter().zip([OptionsResult::Backup, OptionsResult::Restore, OptionsResult::Package]) {
                if r.contains(m) { return action; }
            }
        }
        if left && l.close.contains(m) {
            return OptionsResult::Closed;
        }
        if left && l.reset.contains(m) {
            km.reset();
            km.save();
            self.note = Some((pick(lang, T_DONE).to_string(), 3.0));
            return OptionsResult::Open;
        }
        if (left || right) && l.body.contains(m) {
            for (it, x, y) in &l.items {
                let Item::Row(i) = *it else { continue };
                for slot in 0..SLOTS {
                    if Self::slot_rect(*x, *y - self.scroll, l.col_w, slot).contains(m) {
                        if left {
                            self.waiting = Some((i, slot));
                        } else {
                            km.clear(i, slot);
                            km.save();
                        }
                    }
                }
            }
        }
        OptionsResult::Open
    }

    /// Draw over the app. `text(s, x, y, size, color)` returns the width
    /// drawn; `measure(s, size)` the width a text would take.
    pub fn draw(&self, km: &Keymap, lang: Lang, text: &dyn Fn(&str, f32, f32, f32, Color) -> f32, measure: &dyn Fn(&str, u16) -> f32) {
        let l = Self::layout(km);
        draw_rectangle(0.0, 0.0, screen_width(), screen_height(), Color::new(0.0, 0.0, 0.0, 0.6));
        let p = l.panel;
        draw_rectangle(p.x, p.y, p.w, p.h, Color::from_rgba(32, 28, 26, 250));
        draw_rectangle_lines(p.x, p.y, p.w, p.h, 2.0, Color::from_rgba(240, 200, 130, 255));
        let title = if crate::portable::Home::current().is_ok_and(|home| home.portable()) {
            pick(lang, ("Options - key bindings  /  Portable", "옵션 - 키 설정  /  포터블 모드"))
        } else { pick(lang, T_TITLE) };
        text(title, p.x + 18.0, p.y + 36.0, 28.0, Color::from_rgba(240, 200, 130, 255));
        text(pick(lang, T_HINT), p.x + 18.0, p.y + 64.0, 17.0, Color::from_rgba(200, 190, 175, 255));

        let m = Vec2::from(mouse_position());
        let top = l.body.y - 4.0;
        let bottom = l.body.bottom();
        for (it, x, y) in &l.items {
            let y = *y - self.scroll;
            if y < top - 2.0 || y + ROW_H > bottom + 2.0 {
                continue;
            }
            match *it {
                Item::Header(i) => {
                    text(pick(lang, km.actions[i].group), x + 4.0, y + 17.0, 18.0, Color::from_rgba(150, 210, 255, 255));
                    for slot in 0..SLOTS {
                        let r = Self::slot_rect(*x, y, l.col_w, slot);
                        let s = pick(lang, if slot == 0 { T_KEY } else { T_ALT });
                        text(s, r.x + 4.0, y + 17.0, 14.0, GRAY);
                    }
                    draw_line(x + 4.0, y + ROW_H - 1.0, x + l.col_w - 12.0, y + ROW_H - 1.0, 1.0, Color::from_rgba(80, 72, 64, 255));
                }
                Item::Row(i) => {
                    text(pick(lang, km.actions[i].label), x + 14.0, y + 16.0, 16.0, WHITE);
                    for slot in 0..SLOTS {
                        let r = Self::slot_rect(*x, y, l.col_w, slot);
                        let waiting = self.waiting == Some((i, slot));
                        let changed = km.keys[i][slot] != km.actions[i].default[slot];
                        let bg = if waiting {
                            Color::from_rgba(120, 100, 30, 255)
                        } else if r.contains(m) {
                            Color::from_rgba(70, 64, 58, 255)
                        } else {
                            Color::from_rgba(48, 44, 40, 255)
                        };
                        draw_rectangle(r.x, r.y, r.w, r.h, bg);
                        draw_rectangle_lines(r.x, r.y, r.w, r.h, 1.0, if waiting { YELLOW } else { Color::from_rgba(90, 82, 74, 255) });
                        let s = if waiting { "..." } else { km.keys[i][slot].and_then(key_label).unwrap_or("") };
                        let col = if changed { Color::from_rgba(255, 210, 120, 255) } else { WHITE };
                        let tw = measure(s, 16);
                        text(s, r.x + (r.w - tw) * 0.5, r.y + 15.0, 16.0, col);
                    }
                }
            }
        }
        // scroll bar
        let max = Self::max_scroll(&l);
        if max > 0.0 {
            let frac = l.body.h / l.content_h;
            let bh = l.body.h * frac;
            let by = l.body.y + (l.body.h - bh) * (self.scroll / max);
            draw_rectangle(p.right() - 10.0, by, 5.0, bh, Color::from_rgba(120, 110, 100, 255));
        }

        // footer: what is happening, buttons
        let fy = p.bottom() - 22.0;
        if let Some((i, slot)) = self.waiting {
            let _ = slot;
            let s = format!("{} {}  {}", pick(lang, T_WAIT), pick(lang, km.actions[i].label), pick(lang, T_CANCEL));
            text(&s, p.x + 18.0, fy, 18.0, YELLOW);
        } else if let Some((msg, _)) = &self.note {
            text(msg, p.x + 18.0, fy, 18.0, Color::from_rgba(255, 170, 120, 255));
        }
        let labels = [("Backup", "환경 백업"), ("Restore", "환경 복원"), ("Portable ZIP", "포터블 ZIP")];
        let actions = l.environment.into_iter().zip(labels).map(|(r, label)| (r, pick(lang, label)));
        for (r, label) in actions.chain([(l.reset, pick(lang, T_RESET)), (l.close, pick(lang, T_CLOSE))]) {
            let hot = r.contains(m);
            draw_rectangle(r.x, r.y, r.w, r.h, if hot { Color::from_rgba(90, 80, 70, 255) } else { Color::from_rgba(60, 54, 48, 255) });
            draw_rectangle_lines(r.x, r.y, r.w, r.h, 1.5, Color::from_rgba(200, 180, 150, 255));
            let tw = measure(label, 18);
            text(label, r.x + (r.w - tw) * 0.5, r.y + 22.0, 18.0, WHITE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numpad_digits_play_the_top_row_digits() {
        let mut km = Keymap::defaults("t", guitar());
        let keys = |km: &Keymap, id: &str| km.keys_of(id).collect::<Vec<_>>();
        assert_eq!(keys(&km, "chord1"), [KeyCode::Key1, KeyCode::Kp1]);
        assert_eq!(keys(&km, "chord_off"), [KeyCode::Key0, KeyCode::GraveAccent, KeyCode::Kp0]);
        assert_eq!(keys(&km, "chord_set_next"), [KeyCode::Key9, KeyCode::Kp9]);
        // not a digit: no twin
        assert_eq!(keys(&km, "strum_down"), [KeyCode::Space]);
        // a numpad key bound to something else plays only that
        let i = km.index("strum_down");
        km.assign(i, 1, KeyCode::Kp5);
        assert_eq!(keys(&km, "chord5"), [KeyCode::Key5]);
        assert!(keys(&km, "strum_down").contains(&KeyCode::Kp5));
    }

    fn check_table(actions: &[Action]) {
        // ids unique, every default key has a name, no key used twice
        let mut seen_ids = std::collections::HashSet::new();
        let mut seen_keys = std::collections::HashSet::new();
        for a in actions {
            assert!(seen_ids.insert(a.id), "duplicate id {}", a.id);
            for k in a.default.iter().flatten() {
                assert!(key_label(*k).is_some(), "{}: key without a name", a.id);
                assert!(seen_keys.insert(*k as u32), "{}: key {:?} bound twice", a.id, k);
                assert!(*k != OPTIONS_KEY && *k != KeyCode::Escape);
            }
        }
        for id in CHORD_IDS.iter().chain(&LOW_IDS).chain(&HIGH_IDS) {
            assert!(actions.iter().any(|a| a.id == *id), "missing {id}");
        }
    }

    #[test]
    fn tables_are_consistent() {
        check_table(&guitar());
        for id in PEDAL_IDS {
            assert!(guitar().iter().any(|a| a.id == id));
        }
    }

    /// Every `keys.pressed("..")` / `keys.down("..")` / `{id}` in the app
    /// sources names an action that exists.
    #[test]
    fn ids_used_in_the_app_exist() {
        let scan = |src: &str, actions: &[Action]| {
            for pat in ["keys.pressed(\"", "keys.down(\"", "keys.label(\""] {
                for part in src.split(pat).skip(1) {
                    let id = &part[..part.find('"').unwrap()];
                    assert!(actions.iter().any(|a| a.id == id), "unknown id '{id}'");
                }
            }
        };
        scan(include_str!("main.rs"), &guitar());
        // the score keys exist in the app
        for id in ["play", "open_score", "next_score", "tempo_down", "tempo_up"] {
            assert!(guitar().iter().any(|a| a.id == id), "{id}");
        }
        let km_g = Keymap::defaults("t", guitar());
        let templates = |km: &Keymap, texts: &[&str]| {
            for t in texts {
                let filled = km.fill(t);
                assert!(!filled.contains('{'), "unfilled placeholder in: {filled}");
            }
        };
        for tr in [&crate::guitar::i18n::EN, &crate::guitar::i18n::KO] {
            let mut all: Vec<&str> = tr.help.iter().flat_map(|s| s.items.iter().copied()).collect();
            all.extend([tr.switch_to, tr.no_score, tr.auto_play, tr.help_close]);
            templates(&km_g, &all);
        }
    }

    #[test]
    fn save_and_load_round_trip() {
        let mut km = Keymap::defaults("t", guitar());
        let i = km.actions.iter().position(|a| a.id == "strum_down").unwrap();
        km.assign(i, 1, KeyCode::Kp5);
        km.clear(i, 0);
        let text = km.serialize();
        let mut back = Keymap::defaults("t", guitar());
        back.apply(&text);
        assert_eq!(back.keys, km.keys);
        assert_eq!(back.label("strum_down"), "Num5");
        // garbage lines are ignored
        back.apply("nonsense\nstrum_up=NoSuchKey\n=\nchord1=Z,");
        assert_eq!(back.keys[back.index("strum_up")], [None, None]);
        assert_eq!(back.label("chord1"), "Z");
    }

    #[test]
    fn assigning_a_used_key_moves_it() {
        let mut km = Keymap::defaults("t", guitar());
        let up = km.index("strum_up");
        // Space belongs to strum_down by default
        let moved = km.assign(up, 0, KeyCode::Space);
        assert_eq!(moved, Some(km.index("strum_down")));
        assert_eq!(km.label("strum_down"), "—");
        assert_eq!(km.label("strum_up"), "Space");
        // same key twice on one action keeps one copy
        km.assign(up, 1, KeyCode::Space);
        assert_eq!(km.keys[up], [None, Some(KeyCode::Space)]);
        km.reset();
        assert_eq!(km.label("strum_down"), "Space");
    }

    #[test]
    fn placeholders_follow_the_bindings() {
        let mut km = Keymap::defaults("t", guitar());
        assert_eq!(km.fill("{play} = play, {nope} stays, {"), "Enter = play, {nope} stays, {");
        let i = km.index("play");
        km.assign(i, 0, KeyCode::P);
        assert_eq!(km.fill("[{play}]"), "[P]");
    }
}
