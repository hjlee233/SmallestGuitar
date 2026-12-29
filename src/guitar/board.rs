//! The guitar's pedalboard: an editable chain of effect devices.
//!
//! The UI owns the layout - which devices, in what order - in
//! [`BoardShared`]: a list behind a mutex plus a version counter. Each
//! device's switch and knobs are atomics ([`Params`]), so turning a knob
//! never locks anything. The audio thread keeps its own [`Rack`] of DSP
//! units; when the version changes it fades out for a few milliseconds,
//! rebuilds the rack (reusing the units of devices that are still there, by
//! id, so a delay keeps its repeats when the board is rearranged) and fades
//! back in. Switching a device on or off crossfades too: no clicks.
//!
//! A device can also be a VST3 effect plugin ([`Kind::Plugin`], see
//! [`super::plugdev`]): its parameters ride on the same knob atomics, and
//! the rack runs it a block at a time.
//!
//! [`BoardBank`] holds the presets and keeps the board in `board_guitar.cfg`.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::plugdev::{PlugSlot, PluginDev, PluginState};
use crate::dsp::{AtomicF32, slew_coef};
use crate::fx::*;
use crate::i18n::Lang;
use crate::vsthost::PluginInfo;

/// Most knobs on one device (the graphic EQ: five bands and a level).
pub const MAX_KNOBS: usize = 6;
/// Longest chain the board takes.
pub const MAX_DEVICES: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Comp,
    Volume,
    Drive,
    Dist,
    Fuzz,
    Amp,
    Eq,
    Wah,
    Chorus,
    Phaser,
    Flanger,
    Tremolo,
    Delay,
    Reverb,
    /// A VST3 effect plugin (not in [`KINDS`]: the browser lists plugins apart).
    Plugin,
}

/// Every built-in device, in browser order.
pub const KINDS: [Kind; 14] = [
    Kind::Comp,
    Kind::Volume,
    Kind::Drive,
    Kind::Dist,
    Kind::Fuzz,
    Kind::Amp,
    Kind::Eq,
    Kind::Wah,
    Kind::Chorus,
    Kind::Phaser,
    Kind::Flanger,
    Kind::Tremolo,
    Kind::Delay,
    Kind::Reverb,
];

/// Device families (the browser's groups).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cat {
    Dynamics,
    Gain,
    Amp,
    Filter,
    Modulation,
    Ambience,
    Plugin,
    /// Not devices: what makes the sound (the string models or an instrument).
    Source,
}

pub const CATS: [Cat; 6] = [Cat::Dynamics, Cat::Gain, Cat::Amp, Cat::Filter, Cat::Modulation, Cat::Ambience];

impl Cat {
    pub fn name(self, lang: Lang) -> &'static str {
        let (en, ko) = match self {
            Cat::Dynamics => ("Dynamics", "다이내믹"),
            Cat::Gain => ("Drive", "드라이브"),
            Cat::Amp => ("Amp", "앰프"),
            Cat::Filter => ("Filter / EQ", "필터·EQ"),
            Cat::Modulation => ("Modulation", "모듈레이션"),
            Cat::Ambience => ("Ambience", "공간계"),
            Cat::Plugin => ("VST plugins", "VST 플러그인"),
            Cat::Source => ("Sound source", "음원 (기타 소리)"),
        };
        if lang == Lang::Ko { ko } else { en }
    }
}

/// How a knob's value is shown.
#[derive(Clone, Copy, Debug)]
pub enum Readout {
    /// 0.0 .. 10.0, like the numbers around a pedal knob.
    Ten,
    /// -12 .. +12 dB, 0 in the middle.
    Db,
    /// Percent.
    Pct,
    /// Exponential rate, Hz from .. to.
    Hz(f32, f32),
    /// Delay time.
    DelayMs,
}

pub struct KnobSpec {
    pub en: &'static str,
    pub ko: &'static str,
    pub default: f32,
    pub readout: Readout,
}

pub struct KindSpec {
    /// Name in the saved files.
    pub id: &'static str,
    pub en: &'static str,
    pub ko: &'static str,
    /// Short name for the small strip.
    pub short_en: &'static str,
    pub short_ko: &'static str,
    pub desc_en: &'static str,
    pub desc_ko: &'static str,
    pub cat: Cat,
    pub color: (u8, u8, u8),
    pub knobs: &'static [KnobSpec],
    /// Drawn as an expression pedal: knob 0 is the treadle.
    pub treadle: bool,
}

const fn knob(en: &'static str, ko: &'static str, default: f32, readout: Readout) -> KnobSpec {
    KnobSpec { en, ko, default, readout }
}

const T: Readout = Readout::Ten;
const DB: Readout = Readout::Db;

const SPECS: [KindSpec; 15] = [
    KindSpec {
        id: "comp",
        en: "Compressor",
        ko: "컴프레서",
        short_en: "COMP",
        short_ko: "컴프",
        desc_en: "Evens out loud and soft picking, adds sustain.",
        desc_ko: "센 피킹과 약한 피킹의 차이를 줄이고 서스테인을 늘립니다.",
        cat: Cat::Dynamics,
        color: (40, 92, 160),
        knobs: &[knob("Sustain", "서스테인", 0.5, T), knob("Level", "레벨", 0.5, DB)],
        treadle: false,
    },
    KindSpec {
        id: "volume",
        en: "Volume Pedal",
        ko: "볼륨 페달",
        short_en: "VOL",
        short_ko: "볼륨",
        desc_en: "Expression pedal: rock it for swells (drag the treadle or use the wheel).",
        desc_ko: "익스프레션 페달: 발판을 밟아 볼륨 스웰 (발판 드래그나 휠).",
        cat: Cat::Dynamics,
        color: (64, 66, 72),
        knobs: &[knob("Volume", "볼륨", 1.0, Readout::Pct)],
        treadle: true,
    },
    KindSpec {
        id: "drive",
        en: "Overdrive",
        ko: "오버드라이브",
        short_en: "DRIVE",
        short_ko: "드라이브",
        desc_en: "Warm, mid-heavy breakup, like a pushed tube amp.",
        desc_ko: "미드가 두툼한 따뜻한 찌그러짐 (밀어붙인 진공관 앰프 느낌).",
        cat: Cat::Gain,
        color: (46, 140, 70),
        knobs: &[knob("Drive", "드라이브", 0.5, T), knob("Tone", "톤", 0.5, T), knob("Level", "레벨", 0.5, DB)],
        treadle: false,
    },
    KindSpec {
        id: "dist",
        en: "Distortion",
        ko: "디스토션",
        short_en: "DIST",
        short_ko: "디스토션",
        desc_en: "Hard clipping for rock and metal rhythm.",
        desc_ko: "록·메탈 리듬용 강한 클리핑.",
        cat: Cat::Gain,
        color: (214, 120, 32),
        knobs: &[knob("Gain", "게인", 0.6, T), knob("Filter", "필터", 0.5, T), knob("Level", "레벨", 0.5, DB)],
        treadle: false,
    },
    KindSpec {
        id: "fuzz",
        en: "Fuzz",
        ko: "퍼즈",
        short_en: "FUZZ",
        short_ko: "퍼즈",
        desc_en: "Thick, woolly saturation with scooped mids.",
        desc_ko: "미드가 파인 두껍고 거친 새츄레이션.",
        cat: Cat::Gain,
        color: (150, 36, 92),
        knobs: &[knob("Fuzz", "퍼즈", 0.7, T), knob("Tone", "톤", 0.5, T), knob("Level", "레벨", 0.5, DB)],
        treadle: false,
    },
    KindSpec {
        id: "amp",
        en: "Amp + Cab",
        ko: "앰프 + 캐비닛",
        short_en: "AMP",
        short_ko: "앰프",
        desc_en: "Tube preamp, tone stack, power stage and a 1x12 cabinet.",
        desc_ko: "진공관 프리앰프, 톤 스택, 파워단, 1x12 캐비닛.",
        cat: Cat::Amp,
        color: (38, 34, 30),
        knobs: &[
            knob("Gain", "게인", 0.35, T),
            knob("Bass", "베이스", 0.5, T),
            knob("Mid", "미드", 0.5, T),
            knob("Treble", "트레블", 0.5, T),
            knob("Master", "마스터", 0.5, DB),
        ],
        treadle: false,
    },
    KindSpec {
        id: "eq",
        en: "Graphic EQ",
        ko: "그래픽 EQ",
        short_en: "EQ",
        short_ko: "EQ",
        desc_en: "Five bands, +-12 dB each, and an output level.",
        desc_ko: "5밴드 각 ±12 dB, 출력 레벨.",
        cat: Cat::Filter,
        color: (90, 96, 104),
        knobs: &[
            knob("100", "100", 0.5, DB),
            knob("400", "400", 0.5, DB),
            knob("1k", "1k", 0.5, DB),
            knob("2.5k", "2.5k", 0.5, DB),
            knob("6.4k", "6.4k", 0.5, DB),
            knob("Level", "레벨", 0.5, DB),
        ],
        treadle: false,
    },
    KindSpec {
        id: "wah",
        en: "Wah",
        ko: "와우",
        short_en: "WAH",
        short_ko: "와우",
        desc_en: "Rock the treadle to sweep; Auto follows your picking.",
        desc_ko: "발판으로 소리를 쓸어 올리고 내립니다. 오토는 피킹 세기를 따라갑니다.",
        cat: Cat::Filter,
        color: (52, 44, 40),
        knobs: &[knob("Pedal", "페달", 0.5, Readout::Pct), knob("Reso", "레조", 0.5, T), knob("Auto", "오토", 0.0, T)],
        treadle: true,
    },
    KindSpec {
        id: "chorus",
        en: "Chorus",
        ko: "코러스",
        short_en: "CHORUS",
        short_ko: "코러스",
        desc_en: "Shimmering stereo doubling.",
        desc_ko: "반짝이는 스테레오 더블링.",
        cat: Cat::Modulation,
        color: (70, 160, 190),
        knobs: &[knob("Rate", "속도", 0.35, Readout::Hz(0.1, 4.0)), knob("Depth", "깊이", 0.5, T), knob("Mix", "믹스", 0.5, T)],
        treadle: false,
    },
    KindSpec {
        id: "phaser",
        en: "Phaser",
        ko: "페이저",
        short_en: "PHASER",
        short_ko: "페이저",
        desc_en: "Swirling notches moving up and down.",
        desc_ko: "위아래로 움직이는 소용돌이 같은 노치.",
        cat: Cat::Modulation,
        color: (218, 178, 48),
        knobs: &[
            knob("Rate", "속도", 0.3, Readout::Hz(0.05, 6.0)),
            knob("Depth", "깊이", 0.7, T),
            knob("Feedback", "피드백", 0.4, T),
            knob("Mix", "믹스", 0.5, T),
        ],
        treadle: false,
    },
    KindSpec {
        id: "flanger",
        en: "Flanger",
        ko: "플랜저",
        short_en: "FLANGER",
        short_ko: "플랜저",
        desc_en: "Jet-plane sweep from a very short delay.",
        desc_ko: "아주 짧은 딜레이로 만드는 제트기 같은 스윕.",
        cat: Cat::Modulation,
        color: (120, 120, 190),
        knobs: &[
            knob("Rate", "속도", 0.25, Readout::Hz(0.04, 4.0)),
            knob("Depth", "깊이", 0.6, T),
            knob("Feedback", "피드백", 0.5, T),
            knob("Mix", "믹스", 0.5, T),
        ],
        treadle: false,
    },
    KindSpec {
        id: "tremolo",
        en: "Tremolo",
        ko: "트레몰로",
        short_en: "TREM",
        short_ko: "트레몰로",
        desc_en: "Pulsing volume, from smooth to choppy.",
        desc_ko: "볼륨이 출렁입니다 (부드럽게부터 뚝뚝 끊기게까지).",
        cat: Cat::Modulation,
        color: (40, 120, 110),
        knobs: &[knob("Rate", "속도", 0.45, Readout::Hz(0.8, 14.0)), knob("Depth", "깊이", 0.6, T), knob("Shape", "모양", 0.2, T)],
        treadle: false,
    },
    KindSpec {
        id: "delay",
        en: "Delay",
        ko: "딜레이",
        short_en: "DELAY",
        short_ko: "딜레이",
        desc_en: "Ping-pong echoes that darken as they repeat.",
        desc_ko: "좌우로 오가며 점점 어두워지는 메아리.",
        cat: Cat::Ambience,
        color: (150, 150, 140),
        knobs: &[knob("Time", "시간", 0.4, Readout::DelayMs), knob("Repeats", "반복", 0.35, T), knob("Mix", "믹스", 0.3, T)],
        treadle: false,
    },
    KindSpec {
        id: "reverb",
        en: "Reverb",
        ko: "리버브",
        short_en: "REVERB",
        short_ko: "리버브",
        desc_en: "A room around the guitar.",
        desc_ko: "기타를 감싸는 방의 울림.",
        cat: Cat::Ambience,
        color: (110, 70, 150),
        knobs: &[knob("Mix", "믹스", 0.33, T), knob("Decay", "잔향", 0.575, T), knob("Tone", "톤", 0.625, T)],
        treadle: false,
    },
    // names, knobs and colour come from the plugin (see Device)
    KindSpec {
        id: "vst",
        en: "VST plugin",
        ko: "VST 플러그인",
        short_en: "VST",
        short_ko: "VST",
        desc_en: "A VST3 effect plugin.",
        desc_ko: "VST3 이펙트 플러그인.",
        cat: Cat::Plugin,
        color: (60, 90, 130),
        knobs: &[
            knob("1", "1", 0.5, Readout::Pct),
            knob("2", "2", 0.5, Readout::Pct),
            knob("3", "3", 0.5, Readout::Pct),
            knob("4", "4", 0.5, Readout::Pct),
            knob("5", "5", 0.5, Readout::Pct),
            knob("6", "6", 0.5, Readout::Pct),
        ],
        treadle: false,
    },
];

/// Where a plugin usually goes in a chain, from its sub-categories.
fn plugin_rank(sub: &str) -> u8 {
    let s = sub.to_ascii_lowercase();
    let has = |w: &[&str]| w.iter().any(|x| s.contains(x));
    if has(&["dynamics", "compressor", "gate"]) {
        0
    } else if has(&["distortion", "drive", "fuzz"]) {
        3
    } else if has(&["amp"]) {
        4
    } else if has(&["eq", "filter"]) {
        5
    } else if has(&["delay"]) {
        8
    } else if has(&["reverb", "spatial"]) {
        9
    } else {
        7
    }
}

/// Plugin device colours, picked by name so each plugin keeps its own.
const PLUGIN_COLORS: [(u8, u8, u8); 6] = [(60, 90, 130), (40, 110, 110), (120, 80, 60), (90, 60, 120), (70, 100, 60), (130, 60, 80)];

impl Kind {
    pub fn spec(self) -> &'static KindSpec {
        &SPECS[self as usize]
    }
    pub fn from_id(id: &str) -> Option<Kind> {
        KINDS.iter().copied().find(|k| k.spec().id == id).or((id == "vst").then_some(Kind::Plugin))
    }
    pub fn name(self, lang: Lang) -> &'static str {
        if lang == Lang::Ko { self.spec().ko } else { self.spec().en }
    }
    pub fn short(self, lang: Lang) -> &'static str {
        if lang == Lang::Ko { self.spec().short_ko } else { self.spec().short_en }
    }
    pub fn desc(self, lang: Lang) -> &'static str {
        if lang == Lang::Ko { self.spec().desc_ko } else { self.spec().desc_en }
    }
    pub fn knob_count(self) -> usize {
        self.spec().knobs.len()
    }
    pub fn knob_name(self, k: usize, lang: Lang) -> &'static str {
        let s = &self.spec().knobs[k];
        if lang == Lang::Ko { s.ko } else { s.en }
    }
    pub fn defaults(self) -> [f32; MAX_KNOBS] {
        let mut d = [0.0; MAX_KNOBS];
        for (i, k) in self.spec().knobs.iter().enumerate() {
            d[i] = k.default;
        }
        d
    }
    /// Where the device usually sits in a chain (for "add" without a place).
    fn rank(self) -> u8 {
        match self {
            Kind::Comp => 0,
            Kind::Wah => 1,
            Kind::Fuzz => 2,
            Kind::Drive | Kind::Dist => 3,
            Kind::Amp => 4,
            Kind::Eq => 5,
            Kind::Volume => 6,
            Kind::Chorus | Kind::Phaser | Kind::Flanger | Kind::Tremolo => 7,
            Kind::Delay => 8,
            Kind::Reverb => 9,
            Kind::Plugin => 10,
        }
    }
    /// The value of knob `k` as shown to the player.
    pub fn readout(self, k: usize, v: f32) -> String {
        match self.spec().knobs[k].readout {
            Readout::Ten => format!("{:.1}", v * 10.0),
            Readout::Db => format!("{:+.1} dB", (v - 0.5) * 24.0),
            Readout::Pct => format!("{:.0}%", v * 100.0),
            Readout::Hz(lo, hi) => {
                let hz = rate_hz(v, lo, hi);
                if hz < 1.0 { format!("{hz:.2} Hz") } else { format!("{hz:.1} Hz") }
            }
            Readout::DelayMs => format!("{:.0} ms", Delay::seconds(v) * 1000.0),
        }
    }
}

// ===========================================================================
// shared state (UI <-> audio)
// ===========================================================================

/// One device's footswitch and knobs, plus its output level (audio -> UI).
pub struct Params {
    on: AtomicBool,
    knobs: [AtomicF32; MAX_KNOBS],
    pub level: AtomicF32,
}

impl Params {
    pub fn new(state: &DeviceState) -> Self {
        Self { on: AtomicBool::new(state.on), knobs: std::array::from_fn(|i| AtomicF32::new(state.knobs[i])), level: AtomicF32::new(0.0) }
    }
    pub fn on(&self) -> bool {
        self.on.load(Ordering::Relaxed)
    }
    pub fn set_on(&self, on: bool) {
        self.on.store(on, Ordering::Relaxed);
    }
    pub fn toggle(&self) {
        self.set_on(!self.on());
    }
    pub fn knob(&self, k: usize) -> f32 {
        self.knobs[k].get().clamp(0.0, 1.0)
    }
    pub fn set_knob(&self, k: usize, v: f32) {
        if k < MAX_KNOBS {
            self.knobs[k].set(v.clamp(0.0, 1.0));
        }
    }
    fn knobs(&self) -> [f32; MAX_KNOBS] {
        std::array::from_fn(|k| self.knob(k))
    }
}

/// A device on the board.
#[derive(Clone)]
pub struct Device {
    pub id: u32,
    pub kind: Kind,
    pub params: Arc<Params>,
    /// The plugin, for a [`Kind::Plugin`] device.
    pub plugin: Option<Arc<PluginDev>>,
}

impl Device {
    /// Settings with the plugin's full state (for saving and copying).
    pub fn state(&self) -> DeviceState {
        DeviceState { kind: self.kind, on: self.params.on(), knobs: self.params.knobs(), plugin: self.plugin.as_ref().map(|p| Box::new(p.state())) }
    }
    /// Settings without the plugin's state chunks (cheap, for comparing).
    pub fn setup(&self) -> DeviceState {
        DeviceState { kind: self.kind, on: self.params.on(), knobs: self.params.knobs(), plugin: self.plugin.as_ref().map(|p| Box::new(p.setup())) }
    }
    pub fn knob_count(&self) -> usize {
        self.plugin.as_ref().map_or_else(|| self.kind.knob_count(), |p| p.knob_count())
    }
    pub fn knob_name(&self, k: usize, lang: Lang) -> String {
        match &self.plugin {
            Some(p) => p.knob_label(k),
            None => self.kind.knob_name(k, lang).to_owned(),
        }
    }
    pub fn readout(&self, k: usize, v: f32) -> String {
        match &self.plugin {
            Some(p) => p.readout(k, v),
            None => self.kind.readout(k, v),
        }
    }
    pub fn name(&self, lang: Lang) -> String {
        match &self.plugin {
            Some(p) => p.name().to_owned(),
            None => self.kind.name(lang).to_owned(),
        }
    }
    pub fn short(&self, lang: Lang) -> String {
        match &self.plugin {
            Some(p) => p.name().chars().take(14).collect::<String>().to_uppercase(),
            None => self.kind.short(lang).to_owned(),
        }
    }
    pub fn desc(&self, lang: Lang) -> String {
        match &self.plugin {
            Some(p) => match p.error() {
                Some(e) => format!("{}: {e}", if lang == Lang::Ko { "불러오지 못함" } else { "not loaded" }),
                None => format!("VST3 · {}", p.vendor()),
            },
            None => self.kind.desc(lang).to_owned(),
        }
    }
    pub fn defaults(&self) -> [f32; MAX_KNOBS] {
        self.plugin.as_ref().map_or_else(|| self.kind.defaults(), |p| p.defaults())
    }
    pub fn treadle(&self) -> bool {
        self.plugin.is_none() && self.kind.spec().treadle
    }
    pub fn color(&self) -> (u8, u8, u8) {
        match &self.plugin {
            Some(p) => PLUGIN_COLORS[p.name().bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32)) as usize % PLUGIN_COLORS.len()],
            None => self.kind.spec().color,
        }
    }
}

/// A device's settings, without identity (presets, the saved board).
#[derive(Clone, Debug, PartialEq)]
pub struct DeviceState {
    pub kind: Kind,
    pub on: bool,
    pub knobs: [f32; MAX_KNOBS],
    /// Which plugin and its state, for a [`Kind::Plugin`] device.
    pub plugin: Option<Box<PluginState>>,
}

impl DeviceState {
    /// `kind` with its default knobs, the first ones replaced by `knobs`.
    pub fn new(kind: Kind, on: bool, knobs: &[f32]) -> Self {
        let mut k = kind.defaults();
        for (i, v) in knobs.iter().take(kind.knob_count()).enumerate() {
            k[i] = v.clamp(0.0, 1.0);
        }
        Self { kind, on, knobs: k, plugin: None }
    }
    /// A new plugin device (its knobs are set when the plugin loads).
    pub fn plugin(info: &PluginInfo) -> Self {
        Self { kind: Kind::Plugin, on: true, knobs: [0.5; MAX_KNOBS], plugin: Some(Box::new(PluginState::from_info(info))) }
    }
    pub fn knob_count(&self) -> usize {
        self.plugin.as_ref().map_or_else(|| self.kind.knob_count(), |p| p.map.len().min(MAX_KNOBS))
    }
    /// Same settings, give or take what a save rounds away (a plugin's own
    /// state chunk isn't compared).
    pub fn same(&self, o: &DeviceState) -> bool {
        let plugin = match (&self.plugin, &o.plugin) {
            (Some(a), Some(b)) => a.same_setup(b),
            (None, None) => true,
            _ => false,
        };
        self.kind == o.kind && self.on == o.on && plugin && (0..self.knob_count()).all(|k| (self.knobs[k] - o.knobs[k]).abs() < 0.002)
    }
}

/// The board as the UI and the audio thread share it.
pub struct BoardShared {
    chain: Mutex<Vec<Device>>,
    version: AtomicU32,
    next_id: AtomicU32,
    limiter_on: AtomicBool,
    limiter_push: AtomicF32,
    /// Limiter gain reduction in dB (audio -> UI), >= 0.
    pub reduction_db: AtomicF32,
    /// Peak level into and out of the chain (audio -> UI).
    pub in_level: AtomicF32,
    pub out_level: AtomicF32,
    /// The audio thread's sample rate (0 until it runs): plugins start then.
    pub sample_rate: AtomicF32,
    /// Plugins taken off the board, kept until the audio thread lets go.
    retired: Mutex<Vec<(Arc<PluginDev>, Instant)>>,
}

/// The board a new guitar starts with: the classic order, reverb on.
pub fn default_chain() -> Vec<DeviceState> {
    vec![
        DeviceState::new(Kind::Comp, false, &[]),
        DeviceState::new(Kind::Drive, false, &[]),
        DeviceState::new(Kind::Amp, false, &[]),
        DeviceState::new(Kind::Chorus, false, &[]),
        DeviceState::new(Kind::Delay, false, &[]),
        DeviceState::new(Kind::Reverb, true, &[]),
    ]
}

impl Default for BoardShared {
    fn default() -> Self {
        let b = Self {
            chain: Mutex::new(Vec::new()),
            version: AtomicU32::new(0),
            next_id: AtomicU32::new(1),
            limiter_on: AtomicBool::new(true),
            limiter_push: AtomicF32::new(0.0),
            reduction_db: AtomicF32::new(0.0),
            in_level: AtomicF32::new(0.0),
            out_level: AtomicF32::new(0.0),
            sample_rate: AtomicF32::new(0.0),
            retired: Mutex::new(Vec::new()),
        };
        b.load_states(&default_chain());
        b
    }
}

impl BoardShared {
    /// A device for `s` (a plugin device loads its plugin here, on the UI thread).
    fn make(&self, s: &DeviceState) -> Device {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        match (&s.plugin, s.kind) {
            (Some(ps), Kind::Plugin) => {
                let (dev, knobs) = PluginDev::new(ps, &s.knobs);
                let st = DeviceState { knobs, ..DeviceState::new(Kind::Plugin, s.on, &[]) };
                Device { id, kind: Kind::Plugin, params: Arc::new(Params::new(&st)), plugin: Some(Arc::new(dev)) }
            }
            _ => Device { id, kind: s.kind, params: Arc::new(Params::new(s)), plugin: None },
        }
    }

    fn edit<R>(&self, f: impl FnOnce(&mut Vec<Device>) -> R) -> R {
        let mut chain = self.chain.lock().unwrap_or_else(|e| e.into_inner());
        let before: Vec<Device> = chain.clone();
        let r = f(&mut chain);
        self.version.fetch_add(1, Ordering::AcqRel);
        // plugins taken off wait until the audio thread is done with them
        let gone: Vec<Arc<PluginDev>> = before.into_iter().filter(|d| !chain.iter().any(|x| x.id == d.id)).filter_map(|d| d.plugin).collect();
        drop(chain);
        if !gone.is_empty() {
            let now = Instant::now();
            self.retired.lock().unwrap_or_else(|e| e.into_inner()).extend(gone.into_iter().map(|p| (p, now)));
        }
        r
    }

    /// Put a VST3 plugin on the board at `at` (or where its kind usually
    /// goes). Fails when it won't load or the board is full.
    pub fn add_plugin(&self, info: &PluginInfo, at: Option<usize>) -> Result<u32, String> {
        let d = self.make(&DeviceState::plugin(info));
        if let Some(e) = d.plugin.as_ref().and_then(|p| p.error()) {
            return Err(e);
        }
        let id = d.id;
        let rank = plugin_rank(&info.sub);
        self.edit(|c| {
            if c.len() >= MAX_DEVICES {
                return Err("board full".to_owned());
            }
            let smart = c.iter().rposition(|x| x.kind != Kind::Plugin && x.kind.rank() <= rank).map_or(0, |i| i + 1);
            c.insert(at.unwrap_or(smart).min(c.len()), d);
            Ok(id)
        })
    }

    /// Once per UI frame: start plugins once the audio runs, keep their
    /// knobs and editors in step, let go of removed ones. True when a
    /// plugin's own editor changed something (worth saving).
    pub fn service(&self) -> bool {
        let sr = self.sample_rate.get();
        let mut changed = false;
        for d in self.devices() {
            if let Some(p) = &d.plugin {
                changed |= p.service(sr, &d.params);
            }
        }
        let now = Instant::now();
        let mut r = self.retired.lock().unwrap_or_else(|e| e.into_inner());
        // an audio thread that stopped (no sound card) never hands back: give up after a while
        r.retain(|(p, t)| {
            let age = now.duration_since(*t);
            !(age > Duration::from_millis(300) && p.idle()) && age < Duration::from_secs(30)
        });
        changed
    }

    /// The devices in signal order.
    pub fn devices(&self) -> Vec<Device> {
        self.chain.lock().map(|c| c.clone()).unwrap_or_default()
    }

    pub fn len(&self) -> usize {
        self.chain.lock().map(|c| c.len()).unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn find(&self, id: u32) -> Option<Device> {
        self.chain.lock().ok()?.iter().find(|d| d.id == id).cloned()
    }

    pub fn first(&self, kind: Kind) -> Option<Device> {
        self.chain.lock().ok()?.iter().find(|d| d.kind == kind).cloned()
    }

    /// Where `kind` goes when no place is given: after the devices that
    /// usually come before it.
    fn smart_index(chain: &[Device], kind: Kind) -> usize {
        chain.iter().rposition(|d| d.kind.rank() <= kind.rank()).map_or(0, |i| i + 1)
    }

    /// Add a device (switched on, default knobs) at `at`, or where it
    /// usually goes. None when the board is full.
    pub fn add(&self, kind: Kind, at: Option<usize>) -> Option<u32> {
        self.add_state(&DeviceState::new(kind, true, &[]), at)
    }

    pub fn add_state(&self, s: &DeviceState, at: Option<usize>) -> Option<u32> {
        if s.kind == Kind::Plugin && s.plugin.is_none() {
            return None;
        }
        let d = self.make(s);
        let id = d.id;
        self.edit(|c| {
            if c.len() >= MAX_DEVICES {
                return None;
            }
            let i = at.unwrap_or_else(|| Self::smart_index(c, s.kind)).min(c.len());
            c.insert(i, d);
            Some(id)
        })
    }

    pub fn remove(&self, id: u32) {
        self.edit(|c| c.retain(|d| d.id != id));
    }

    /// Move a device so it ends up at `index` (counted without it).
    pub fn move_to(&self, id: u32, index: usize) {
        self.edit(|c| {
            if let Some(i) = c.iter().position(|d| d.id == id) {
                let d = c.remove(i);
                let j = index.min(c.len());
                c.insert(j, d);
            }
        });
    }

    /// A copy right after the original.
    pub fn duplicate(&self, id: u32) -> Option<u32> {
        let d = self.find(id)?;
        let i = self.devices().iter().position(|x| x.id == id)?;
        self.add_state(&d.state(), Some(i + 1))
    }

    /// Back to the default knobs (the switch stays).
    pub fn reset(&self, id: u32) {
        if let Some(d) = self.find(id) {
            for (k, v) in d.defaults().iter().enumerate().take(d.knob_count()) {
                d.params.set_knob(k, *v);
            }
        }
    }

    /// Every device's settings, plugins with their full state.
    pub fn states(&self) -> Vec<DeviceState> {
        self.devices().iter().map(Device::state).collect()
    }

    /// Like [`Self::states`] without the plugins' state chunks.
    pub fn setups(&self) -> Vec<DeviceState> {
        self.devices().iter().map(Device::setup).collect()
    }

    /// Replace the whole board.
    pub fn load_states(&self, states: &[DeviceState]) {
        let devices: Vec<Device> = states.iter().take(MAX_DEVICES).map(|s| self.make(s)).collect();
        self.edit(|c| *c = devices);
    }

    // ---- by kind: the first device of that kind (demo, tests, keys) ----

    pub fn on(&self, kind: Kind) -> bool {
        self.first(kind).is_some_and(|d| d.params.on())
    }

    /// Switch the first `kind` on or off; switching on adds one if there is none.
    pub fn set_on(&self, kind: Kind, on: bool) {
        match self.first(kind) {
            Some(d) => d.params.set_on(on),
            None if on => {
                self.add(kind, None);
            }
            None => {}
        }
    }

    pub fn knob(&self, kind: Kind, k: usize) -> f32 {
        self.first(kind).map_or_else(|| kind.defaults()[k.min(MAX_KNOBS - 1)], |d| d.params.knob(k))
    }

    /// Set a knob of the first `kind` (one is added, switched off, if there is none).
    pub fn set_knob(&self, kind: Kind, k: usize, v: f32) {
        let d = match self.first(kind) {
            Some(d) => d,
            None => {
                let Some(id) = self.add_state(&DeviceState::new(kind, false, &[]), None) else { return };
                let Some(d) = self.find(id) else { return };
                d
            }
        };
        d.params.set_knob(k, v);
    }

    // ---- the limiter at the output (always last, not part of the chain) ----

    pub fn limiter_on(&self) -> bool {
        self.limiter_on.load(Ordering::Relaxed)
    }
    pub fn set_limiter(&self, on: bool) {
        self.limiter_on.store(on, Ordering::Relaxed);
    }
    /// Push into the limiter, 0..1 (0 .. +12 dB).
    pub fn limiter_push(&self) -> f32 {
        self.limiter_push.get().clamp(0.0, 1.0)
    }
    pub fn set_limiter_push(&self, v: f32) {
        self.limiter_push.set(v.clamp(0.0, 1.0));
    }
}

// ===========================================================================
// audio side
// ===========================================================================

enum Dsp {
    Comp(Compressor),
    Volume(VolumePedal),
    Drive(Overdrive),
    Dist(Distortion),
    Fuzz(Fuzz),
    Amp(Box<Amp>),
    Eq(Box<Eq5>),
    Wah(Wah),
    Chorus(Chorus),
    Phaser(Phaser),
    Flanger(Flanger),
    Tremolo(Tremolo),
    Delay(Delay),
    Reverb(RoomReverb),
    Plugin(Box<PlugSlot>),
    /// A plugin device without a plugin.
    Thru,
}

impl Dsp {
    fn new(kind: Kind, sr: f32) -> Self {
        match kind {
            Kind::Comp => Dsp::Comp(Compressor::new(sr)),
            Kind::Volume => Dsp::Volume(VolumePedal::new(sr)),
            Kind::Drive => Dsp::Drive(Overdrive::new(sr)),
            Kind::Dist => Dsp::Dist(Distortion::new(sr)),
            Kind::Fuzz => Dsp::Fuzz(Fuzz::new(sr)),
            Kind::Amp => Dsp::Amp(Box::new(Amp::new(sr))),
            Kind::Eq => Dsp::Eq(Box::new(Eq5::new(sr))),
            Kind::Wah => Dsp::Wah(Wah::new(sr)),
            Kind::Chorus => Dsp::Chorus(Chorus::new(sr)),
            Kind::Phaser => Dsp::Phaser(Phaser::new(sr)),
            Kind::Flanger => Dsp::Flanger(Flanger::new(sr)),
            Kind::Tremolo => Dsp::Tremolo(Tremolo::new(sr)),
            Kind::Delay => Dsp::Delay(Delay::new(sr)),
            Kind::Reverb => Dsp::Reverb(RoomReverb::new(sr)),
            Kind::Plugin => Dsp::Thru,
        }
    }

    /// Stereo in, stereo out. Drives and the amp are mono, as the real ones are.
    #[inline]
    fn tick(&mut self, l: f32, r: f32, k: &[f32; MAX_KNOBS]) -> (f32, f32) {
        let m = 0.5 * (l + r);
        match self {
            Dsp::Comp(u) => u.tick2(l, r, k[0], k[1]),
            Dsp::Volume(u) => u.tick2(l, r, k[0]),
            Dsp::Drive(u) => {
                let y = u.tick(m, k[0], k[1], k[2]);
                (y, y)
            }
            Dsp::Dist(u) => {
                let y = u.tick(m, k[0], k[1], k[2]);
                (y, y)
            }
            Dsp::Fuzz(u) => {
                let y = u.tick(m, k[0], k[1], k[2]);
                (y, y)
            }
            Dsp::Amp(u) => {
                let y = u.tick(m, k[0], k[1], k[2], k[3]) * level_gain(k[4]);
                (y, y)
            }
            Dsp::Eq(u) => u.tick2(l, r, k),
            Dsp::Wah(u) => u.tick2(l, r, k[0], k[1], k[2]),
            Dsp::Chorus(u) => u.tick2(l, r, k[0], k[1], k[2]),
            Dsp::Phaser(u) => u.tick2(l, r, k[0], k[1], k[2], k[3]),
            Dsp::Flanger(u) => u.tick2(l, r, k[0], k[1], k[2], k[3]),
            Dsp::Tremolo(u) => u.tick2(l, r, k[0], k[1], k[2]),
            Dsp::Delay(u) => u.tick2(l, r, k[0], k[1], k[2]),
            Dsp::Reverb(u) => u.tick2(l, r, k[0], k[1], k[2]),
            // plugins run a block at a time (see Rack::process)
            Dsp::Plugin(_) | Dsp::Thru => (l, r),
        }
    }
}

struct Slot {
    id: u32,
    params: Arc<Params>,
    dsp: Dsp,
    n: usize,
    on: bool,
    /// Wet share: glides to 1 (on) or 0 (bypassed).
    mix: f32,
    /// Knobs as used (smoothed) and as set.
    k: [f32; MAX_KNOBS],
    target: [f32; MAX_KNOBS],
    peak: f32,
}

/// The pedalboard on the audio thread.
pub struct Rack {
    sr: f32,
    slots: Vec<Slot>,
    seen: u32,
    built: bool,
    /// A new layout waits: fade out, then rebuild.
    pending: bool,
    fade: f32,
    fade_step: f32,
    bypass_step: f32,
    c_knob: f32,
    peak_decay: f32,
    in_peak: f32,
    out_peak: f32,
    /// The signal before a plugin, for its bypass crossfade.
    dry_l: Vec<f32>,
    dry_r: Vec<f32>,
}

impl Rack {
    pub fn new(sr: f32) -> Self {
        Self {
            sr,
            slots: Vec::with_capacity(MAX_DEVICES),
            seen: 0,
            built: false,
            pending: false,
            fade: 1.0,
            fade_step: 1.0 / (0.006 * sr),
            bypass_step: 1.0 / (0.012 * sr),
            c_knob: slew_coef(0.02, sr),
            peak_decay: slew_coef(0.3, sr),
            in_peak: 0.0,
            out_peak: 0.0,
            dry_l: vec![0.0; 8192],
            dry_r: vec![0.0; 8192],
        }
    }

    fn rebuild(&mut self, chain: &[Device]) {
        let mut old = std::mem::replace(&mut self.slots, Vec::with_capacity(MAX_DEVICES));
        for d in chain {
            let slot = match old.iter().position(|s| s.id == d.id) {
                Some(i) => old.swap_remove(i),
                None => {
                    let on = d.params.on();
                    let k = d.params.knobs();
                    Slot {
                        id: d.id,
                        params: d.params.clone(),
                        dsp: match &d.plugin {
                            Some(p) => Dsp::Plugin(Box::new(PlugSlot::new(p.clone()))),
                            None => Dsp::new(d.kind, self.sr),
                        },
                        n: if d.plugin.is_some() { 0 } else { d.kind.knob_count() },
                        on,
                        mix: if on { 1.0 } else { 0.0 },
                        k,
                        target: k,
                        peak: 0.0,
                    }
                }
            };
            self.slots.push(slot);
        }
    }

    /// Read the board once per audio block.
    pub fn begin(&mut self, b: &BoardShared) {
        if b.sample_rate.get() != self.sr {
            b.sample_rate.set(self.sr);
        }
        let v = b.version.load(Ordering::Acquire);
        if !self.built || (v != self.seen && self.fade <= 0.0) {
            if let Ok(chain) = b.chain.try_lock() {
                // read the version again under the lock: it can't move now
                self.seen = b.version.load(Ordering::Acquire);
                self.rebuild(&chain);
                self.built = true;
            }
        }
        self.pending = self.built && b.version.load(Ordering::Acquire) != self.seen;
        for s in &mut self.slots {
            s.on = s.params.on();
            s.target = s.params.knobs();
        }
    }

    /// One sample through the board: mono in, stereo out (tests; the
    /// engine uses [`Self::process`]).
    pub fn tick(&mut self, x: f32) -> (f32, f32) {
        let (mut l, mut r) = ([x], [x]);
        self.process(&mut l, &mut r);
        (l[0], r[0])
    }

    /// A block through the board: `l` and `r` come in holding the (mono)
    /// input and leave holding the board's stereo output.
    pub fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        let n = l.len().min(r.len());
        let (l, r) = (&mut l[..n], &mut r[..n]);
        for &x in l.iter() {
            self.in_peak = (self.in_peak * self.peak_decay).max(x.abs());
        }
        if self.dry_l.len() < n {
            self.dry_l.resize(n, 0.0);
            self.dry_r.resize(n, 0.0);
        }
        let (step, decay, c_knob) = (self.bypass_step, self.peak_decay, self.c_knob);
        for s in &mut self.slots {
            let want = if s.on { 1.0 } else { 0.0 };
            if s.mix <= 0.0 && want <= 0.0 {
                s.peak *= decay.powi(n as i32);
                continue;
            }
            let glide = |mix: f32| if mix < want { (mix + step).min(1.0) } else { (mix - step).max(0.0) };
            match &mut s.dsp {
                Dsp::Plugin(p) => {
                    let (dl, dr) = (&mut self.dry_l[..n], &mut self.dry_r[..n]);
                    dl.copy_from_slice(l);
                    dr.copy_from_slice(r);
                    s.k = s.target;
                    p.process(l, r, &s.k);
                    for i in 0..n {
                        if s.mix != want {
                            s.mix = glide(s.mix);
                        }
                        if s.mix < 1.0 {
                            l[i] = dl[i] + (l[i] - dl[i]) * s.mix;
                            r[i] = dr[i] + (r[i] - dr[i]) * s.mix;
                        }
                        s.peak = (s.peak * decay).max(l[i].abs().max(r[i].abs()));
                    }
                }
                dsp => {
                    for i in 0..n {
                        if s.mix != want {
                            s.mix = glide(s.mix);
                        }
                        if s.mix <= 0.0 {
                            s.peak *= decay;
                            continue;
                        }
                        for j in 0..s.n {
                            let d = s.target[j] - s.k[j];
                            s.k[j] = if d.abs() < 1e-4 { s.target[j] } else { s.target[j] - d * c_knob };
                        }
                        let (wl, wr) = dsp.tick(l[i], r[i], &s.k);
                        if s.mix >= 1.0 {
                            (l[i], r[i]) = (wl, wr);
                        } else {
                            l[i] += (wl - l[i]) * s.mix;
                            r[i] += (wr - r[i]) * s.mix;
                        }
                        s.peak = (s.peak * decay).max(l[i].abs().max(r[i].abs()));
                    }
                }
            }
        }
        // a new layout: fade out, rebuild at the next block, fade back in
        for i in 0..n {
            if self.pending {
                self.fade = (self.fade - self.fade_step).max(0.0);
            } else if self.fade < 1.0 {
                self.fade = (self.fade + self.fade_step).min(1.0);
            }
            l[i] *= self.fade;
            r[i] *= self.fade;
            self.out_peak = (self.out_peak * decay).max(l[i].abs().max(r[i].abs()));
        }
    }

    /// Meters back to the UI, once per block.
    pub fn end(&mut self, b: &BoardShared) {
        for s in &self.slots {
            s.params.level.set(s.peak);
        }
        b.in_level.set(self.in_peak);
        b.out_level.set(self.out_peak);
    }
}

// ===========================================================================
// presets and the saved board
// ===========================================================================

#[derive(Clone, Debug, PartialEq)]
pub struct Preset {
    pub name: String,
    pub devices: Vec<DeviceState>,
    /// Built in: can't be overwritten or deleted.
    pub factory: bool,
}

fn st(kind: Kind, knobs: &[f32]) -> DeviceState {
    DeviceState::new(kind, true, knobs)
}

pub fn factory_presets(lang: Lang) -> Vec<Preset> {
    use Kind::*;
    let ko = lang == Lang::Ko;
    let p = |en: &str, k: &str, devices: Vec<DeviceState>| Preset { name: (if ko { k } else { en }).to_owned(), devices, factory: true };
    vec![
        p("Default board", "기본 보드", default_chain()),
        p("Acoustic clean", "어쿠스틱 클린", vec![st(Comp, &[0.35, 0.55]), st(Eq, &[0.45, 0.42, 0.5, 0.58, 0.62, 0.5]), st(Reverb, &[0.35, 0.6, 0.6])]),
        p("Blues crunch", "블루스 크런치", vec![st(Comp, &[0.4, 0.5]), st(Drive, &[0.4, 0.55, 0.55]), st(Amp, &[0.5, 0.55, 0.6, 0.55, 0.5]), st(Reverb, &[0.25, 0.5, 0.55])]),
        p(
            "Rock distortion",
            "록 디스토션",
            vec![
                st(Dist, &[0.65, 0.55, 0.5]),
                st(Amp, &[0.55, 0.6, 0.45, 0.6, 0.5]),
                st(Eq, &[0.55, 0.45, 0.4, 0.55, 0.55, 0.5]),
                st(Delay, &[0.35, 0.25, 0.18]),
                st(Reverb, &[0.2, 0.5, 0.5]),
            ],
        ),
        p(
            "Fuzz psych",
            "퍼즈 사이키",
            vec![
                st(Fuzz, &[0.75, 0.45, 0.5]),
                st(Amp, &[0.3, 0.5, 0.5, 0.5, 0.5]),
                st(Phaser, &[0.25, 0.75, 0.5, 0.5]),
                st(Delay, &[0.5, 0.45, 0.3]),
                st(Reverb, &[0.35, 0.7, 0.5]),
            ],
        ),
        p("Funk wah", "펑크 와우", vec![st(Comp, &[0.6, 0.5]), st(Wah, &[0.15, 0.6, 0.8]), st(Amp, &[0.25, 0.45, 0.55, 0.6, 0.5]), st(Reverb, &[0.15, 0.45, 0.6])]),
        p("Surf tremolo", "서프 트레몰로", vec![st(Amp, &[0.3, 0.45, 0.5, 0.7, 0.5]), st(Tremolo, &[0.55, 0.65, 0.25]), st(Reverb, &[0.6, 0.8, 0.55])]),
        p(
            "Jet flanger",
            "제트 플랜저",
            vec![st(Drive, &[0.5, 0.6, 0.5]), st(Amp, &[0.45, 0.5, 0.5, 0.55, 0.5]), st(Flanger, &[0.2, 0.75, 0.65, 0.55]), st(Reverb, &[0.2, 0.5, 0.5])],
        ),
        p(
            "Ambient swell",
            "앰비언트 스웰",
            vec![st(Volume, &[1.0]), st(Chorus, &[0.25, 0.55, 0.45]), st(Delay, &[0.62, 0.62, 0.45]), st(Reverb, &[0.65, 0.9, 0.45])],
        ),
    ]
}

/// The presets (built-in first, then the player's) and which one is loaded.
pub struct BoardBank {
    pub presets: Vec<Preset>,
    pub selected: Option<usize>,
}

/// Escape what separates fields in a device line.
fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '%' | ';' | '|' | ',' | '=' | '\n' | '\r' => o += &format!("%{:02X}", c as u32),
            c => o.push(c),
        }
    }
    o
}

fn unesc(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            if let Some(v) = s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(s: &str) -> Vec<u8> {
    let s = s.trim();
    (0..s.len() / 2).filter_map(|i| u8::from_str_radix(s.get(2 * i..2 * i + 2)?, 16).ok()).collect()
}

/// `tag kind on knobs...`, and for a plugin ` ; key=value` fields after.
pub(crate) fn device_line(tag: &str, d: &DeviceState) -> String {
    let mut s = format!("{tag} {} {}", d.kind.spec().id, d.on as u8);
    for k in 0..d.knob_count() {
        s += &format!(" {:.3}", d.knobs[k]);
    }
    if let Some(p) = &d.plugin {
        let map: Vec<String> = p.map.iter().map(u32::to_string).collect();
        let labels: Vec<String> = p.labels.iter().map(|l| esc(l)).collect();
        s += &format!(" ; path={} ; cid={} ; name={} ; vendor={} ; map={}", esc(&p.path), p.cid, esc(&p.name), esc(&p.vendor), map.join(","));
        s += &format!(" ; labels={} ; comp={} ; ctrl={}", labels.join("|"), hex(&p.comp), hex(&p.ctrl));
    }
    s
}

pub(crate) fn parse_device(rest: &str) -> Option<DeviceState> {
    let mut parts = rest.split(" ; ");
    let mut it = parts.next()?.split_whitespace();
    let kind = Kind::from_id(it.next()?)?;
    let on = it.next()? == "1";
    let knobs: Vec<f32> = it.filter_map(|v| v.parse().ok()).collect();
    let mut d = DeviceState::new(kind, on, &knobs);
    if kind == Kind::Plugin {
        let mut p = PluginState::default();
        for kv in parts {
            let Some((k, v)) = kv.split_once('=') else { continue };
            match k.trim() {
                "path" => p.path = unesc(v),
                "cid" => p.cid = v.trim().to_owned(),
                "name" => p.name = unesc(v),
                "vendor" => p.vendor = unesc(v),
                "map" => p.map = v.split(',').filter_map(|x| x.trim().parse().ok()).take(MAX_KNOBS).collect(),
                "labels" => p.labels = if v.is_empty() { Vec::new() } else { v.split('|').map(unesc).collect() },
                "comp" => p.comp = unhex(v),
                "ctrl" => p.ctrl = unhex(v),
                _ => {}
            }
        }
        if p.cid.is_empty() || p.path.is_empty() {
            return None;
        }
        d.plugin = Some(Box::new(p));
    }
    Some(d)
}

/// What a saved board file holds.
#[derive(Debug, PartialEq)]
pub struct SavedBoard {
    pub devices: Vec<DeviceState>,
    pub limiter: (bool, f32),
    pub selected: Option<usize>,
    pub user: Vec<Preset>,
}

impl BoardBank {
    fn path() -> Option<PathBuf> {
        std::env::current_exe().ok().map(|p| p.with_file_name("board_guitar.cfg"))
    }

    pub fn new(lang: Lang) -> Self {
        Self { presets: factory_presets(lang), selected: Some(0) }
    }

    /// The saved board (put on `board`), or the defaults.
    pub fn load(lang: Lang, board: &BoardShared) -> Self {
        let mut bank = Self::new(lang);
        if let Some(saved) = Self::path().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| Self::parse(&t)) {
            board.load_states(&saved.devices);
            board.set_limiter(saved.limiter.0);
            board.set_limiter_push(saved.limiter.1);
            bank.presets.extend(saved.user);
            bank.selected = saved.selected.filter(|&i| i < bank.presets.len());
        }
        bank
    }

    pub fn save(&self, board: &BoardShared) {
        if let Some(p) = Self::path() {
            let _ = std::fs::write(p, self.serialize(board));
        }
    }

    pub fn serialize(&self, board: &BoardShared) -> String {
        let mut s = String::from("# Smallest Guitar pedalboard (devices in signal order, knobs 0..1)\n");
        s += &format!("limiter {} {:.3}\n", board.limiter_on() as u8, board.limiter_push());
        s += &format!("selected {}\n", self.selected.map_or(-1, |i| i as i64));
        for d in board.states() {
            s += &device_line("device", &d);
            s.push('\n');
        }
        for p in self.presets.iter().filter(|p| !p.factory) {
            s += &format!("preset {}\n", p.name);
            for d in &p.devices {
                s += &device_line("pdevice", d);
                s.push('\n');
            }
        }
        s
    }

    pub fn parse(text: &str) -> Option<SavedBoard> {
        let mut saved = SavedBoard { devices: Vec::new(), limiter: (true, 0.0), selected: None, user: Vec::new() };
        let mut any = false;
        for line in text.lines().map(str::trim) {
            let (tag, rest) = line.split_once(' ').unwrap_or((line, ""));
            match tag {
                "limiter" => {
                    let mut it = rest.split_whitespace();
                    let on = it.next() == Some("1");
                    let push = it.next().and_then(|v| v.parse().ok()).unwrap_or(0.0f32);
                    saved.limiter = (on, push.clamp(0.0, 1.0));
                    any = true;
                }
                "selected" => saved.selected = rest.trim().parse::<i64>().ok().filter(|&i| i >= 0).map(|i| i as usize),
                "device" => {
                    if let Some(d) = parse_device(rest) {
                        saved.devices.push(d);
                    }
                    any = true;
                }
                "preset" => saved.user.push(Preset { name: rest.trim().to_owned(), devices: Vec::new(), factory: false }),
                "pdevice" => {
                    if let (Some(p), Some(d)) = (saved.user.last_mut(), parse_device(rest)) {
                        p.devices.push(d);
                    }
                }
                _ => {}
            }
        }
        saved.devices.truncate(MAX_DEVICES);
        any.then_some(saved)
    }

    /// Load preset `i` onto the board.
    pub fn apply(&mut self, i: usize, board: &BoardShared) {
        if let Some(p) = self.presets.get(i) {
            board.load_states(&p.devices);
            self.selected = Some(i);
        }
    }

    /// The board differs from the loaded preset.
    pub fn modified(&self, board: &BoardShared) -> bool {
        let Some(p) = self.selected.and_then(|i| self.presets.get(i)) else { return true };
        let now = board.setups();
        now.len() != p.devices.len() || now.iter().zip(&p.devices).any(|(a, b)| !a.same(b))
    }

    /// Keep the board as a new user preset; returns its index.
    pub fn save_as(&mut self, name: &str, board: &BoardShared) -> usize {
        self.presets.push(Preset { name: name.to_owned(), devices: board.states(), factory: false });
        self.selected = Some(self.presets.len() - 1);
        self.presets.len() - 1
    }

    /// Store the board into user preset `i`.
    pub fn overwrite(&mut self, i: usize, board: &BoardShared) -> bool {
        match self.presets.get_mut(i) {
            Some(p) if !p.factory => {
                p.devices = board.states();
                true
            }
            _ => false,
        }
    }

    pub fn delete(&mut self, i: usize) -> bool {
        if self.presets.get(i).is_some_and(|p| !p.factory) {
            self.presets.remove(i);
            self.selected = match self.selected {
                Some(s) if s == i => None,
                Some(s) if s > i => Some(s - 1),
                s => s,
            };
            true
        } else {
            false
        }
    }

    /// Built-in preset names in the new language.
    pub fn relabel(&mut self, lang: Lang) {
        for (p, f) in self.presets.iter_mut().zip(factory_presets(lang)) {
            if p.factory {
                p.name = f.name;
            }
        }
    }

    /// A name for a new user preset that isn't taken yet.
    pub fn fresh_name(&self, base: &str) -> String {
        (1..).map(|n| format!("{base} {n}")).find(|n| !self.presets.iter().any(|p| &p.name == n)).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48000.0;

    fn run(rack: &mut Rack, b: &BoardShared, n: usize, f: impl Fn(usize) -> f32) -> Vec<(f32, f32)> {
        let mut out = Vec::with_capacity(n);
        for block in 0..n.div_ceil(256) {
            rack.begin(b);
            for i in block * 256..((block + 1) * 256).min(n) {
                out.push(rack.tick(f(i)));
            }
            rack.end(b);
        }
        out
    }

    #[test]
    fn specs_are_consistent() {
        for (i, k) in KINDS.iter().enumerate() {
            assert_eq!(*k as usize, i, "KINDS order");
            let s = k.spec();
            assert!(!s.knobs.is_empty() && s.knobs.len() <= MAX_KNOBS, "{}", s.id);
            assert_eq!(Kind::from_id(s.id), Some(*k));
            for (j, kn) in s.knobs.iter().enumerate() {
                assert!((0.0..=1.0).contains(&kn.default));
                assert!(!k.readout(j, kn.default).is_empty());
            }
        }
        assert_eq!(Kind::Delay.readout(0, 0.0), "80 ms");
        assert_eq!(Kind::Eq.readout(2, 0.75), "+6.0 dB");
    }

    #[test]
    fn editing_the_chain() {
        let b = BoardShared::default();
        let kinds = |b: &BoardShared| b.devices().iter().map(|d| d.kind).collect::<Vec<_>>();
        assert_eq!(kinds(&b), [Kind::Comp, Kind::Drive, Kind::Amp, Kind::Chorus, Kind::Delay, Kind::Reverb]);
        // a wah goes after the compressor, a second drive after the first
        let wah = b.add(Kind::Wah, None).unwrap();
        assert_eq!(kinds(&b)[1], Kind::Wah);
        let dist = b.add(Kind::Dist, None).unwrap();
        assert_eq!(kinds(&b)[3], Kind::Dist);
        b.move_to(dist, 0);
        assert_eq!(kinds(&b)[0], Kind::Dist);
        let copy = b.duplicate(wah).unwrap();
        let ids: Vec<u32> = b.devices().iter().map(|d| d.id).collect();
        assert_eq!(ids[ids.iter().position(|&i| i == wah).unwrap() + 1], copy);
        b.remove(wah);
        assert!(b.find(wah).is_none() && b.find(copy).is_some());
        // full board
        while b.len() < MAX_DEVICES {
            b.add(Kind::Tremolo, None);
        }
        assert!(b.add(Kind::Fuzz, None).is_none());
        // by kind: switching on adds what is missing
        let b = BoardShared::default();
        assert!(!b.on(Kind::Phaser));
        b.set_on(Kind::Phaser, true);
        assert!(b.on(Kind::Phaser));
        b.set_knob(Kind::Fuzz, 0, 0.9);
        assert!(!b.on(Kind::Fuzz) && (b.knob(Kind::Fuzz, 0) - 0.9).abs() < 1e-6);
    }

    #[test]
    fn rearranging_keeps_the_units_and_fades() {
        let b = BoardShared::default();
        b.load_states(&[DeviceState::new(Kind::Delay, true, &[0.1, 0.8, 1.0])]);
        let mut rack = Rack::new(SR);
        // an impulse, then silence: the delay repeats it
        let out = run(&mut rack, &b, 4800, |i| if i == 0 { 1.0 } else { 0.0 });
        assert!(out[0].0 > 0.9, "the first block plays at once");
        let id = b.devices()[0].id;
        // put a tremolo in front: the same delay unit keeps its echoes
        b.add_state(&DeviceState::new(Kind::Tremolo, true, &[0.5, 0.0, 0.0]), Some(0));
        let out = run(&mut rack, &b, 48000, |_| 0.0);
        assert_eq!(rack.slots.len(), 2);
        assert_eq!(rack.slots[1].id, id);
        let late = out[2000..].iter().fold(0.0f32, |m, s| m.max(s.0.abs()).max(s.1.abs()));
        assert!(late > 0.05, "echoes survive the rebuild ({late})");
        // the fade is short and complete
        assert!(rack.fade >= 1.0);
    }

    #[test]
    fn bypass_crossfades() {
        let b = BoardShared::default();
        b.load_states(&[DeviceState::new(Kind::Volume, true, &[0.0])]);
        let mut rack = Rack::new(SR);
        let out = run(&mut rack, &b, 2400, |_| 0.5);
        assert!(out[2399].0.abs() < 1e-3, "volume pedal at heel = silent");
        b.devices()[0].params.set_on(false);
        let out = run(&mut rack, &b, 2400, |_| 0.5);
        // no jump: rises over the crossfade
        assert!(out[0].0 < 0.1 && (out[2399].0 - 0.5).abs() < 1e-4);
        for w in out.windows(2) {
            assert!((w[1].0 - w[0].0).abs() < 0.01);
        }
    }

    #[test]
    fn every_device_on_stays_finite() {
        let b = BoardShared::default();
        b.load_states(&KINDS.iter().map(|&k| DeviceState::new(k, true, &[1.0; MAX_KNOBS])).collect::<Vec<_>>());
        let mut rack = Rack::new(SR);
        let out = run(&mut rack, &b, 96000, |i| if i < 48000 { (i as f32 * 0.0108).sin() } else { 0.0 });
        let worst = out.iter().fold(0.0f32, |m, (l, r)| if l.is_finite() && r.is_finite() { m.max(l.abs()).max(r.abs()) } else { f32::INFINITY });
        // every level knob at +12 dB stacks up; the limiter after the board takes it
        assert!(worst < 400.0, "peak {worst}");
        assert!(b.devices().iter().any(|d| d.params.level.get() > 0.0));
    }

    #[test]
    fn saving_and_loading_the_board() {
        let b = BoardShared::default();
        b.load_states(&[DeviceState::new(Kind::Fuzz, true, &[0.8, 0.3, 0.6]), DeviceState::new(Kind::Eq, false, &[0.1, 0.2, 0.3, 0.4, 0.5, 0.6])]);
        b.set_limiter(false);
        b.set_limiter_push(0.25);
        let mut bank = BoardBank::new(Lang::Ko);
        let i = bank.save_as("내 톤", &b);
        assert!(!bank.modified(&b));
        b.devices()[0].params.set_knob(0, 0.2);
        assert!(bank.modified(&b));
        let text = bank.serialize(&b);
        let saved = BoardBank::parse(&text).unwrap();
        assert_eq!(saved.limiter, (false, 0.25));
        assert_eq!(saved.selected, Some(i));
        assert_eq!(saved.devices.len(), 2);
        assert!(saved.devices[0].same(&DeviceState::new(Kind::Fuzz, true, &[0.2, 0.3, 0.6])));
        assert_eq!(saved.user.len(), 1);
        assert_eq!(saved.user[0].name, "내 톤");
        assert!(saved.user[0].devices[0].same(&DeviceState::new(Kind::Fuzz, true, &[0.8, 0.3, 0.6])));
        // factory presets stay; only user presets can go
        assert!(!bank.delete(0));
        assert!(bank.delete(i));
        assert_eq!(bank.selected, None);
        assert!(BoardBank::parse("nothing here").is_none());
    }

    fn fake_plugin() -> DeviceState {
        let info = PluginInfo {
            path: "C:/nowhere; really/Missing=Plugin.vst3".into(),
            cid: [7; 16],
            name: "Missing | plugin".into(),
            vendor: "Nobody, Inc.".into(),
            sub: "Fx|Delay".into(),
        };
        let mut d = DeviceState::plugin(&info);
        let p = d.plugin.as_mut().unwrap();
        p.map = vec![3, 1, 4];
        p.labels = vec!["Time".into(), "Mix=wet".into(), "Feed|back".into()];
        p.comp = vec![0, 1, 2, 250, 255];
        d.knobs[..3].copy_from_slice(&[0.25, 0.5, 0.75]);
        d
    }

    #[test]
    fn plugin_devices_save_and_survive_a_missing_plugin() {
        let d = fake_plugin();
        let line = device_line("device", &d);
        let back = parse_device(line.strip_prefix("device ").unwrap()).unwrap();
        assert_eq!(back, d, "{line}");
        // a plugin that can't be found: the device stays, passes the sound
        // through and keeps its settings for when the plugin is back
        let b = BoardShared::default();
        b.load_states(std::slice::from_ref(&d));
        let dev = &b.devices()[0];
        let p = dev.plugin.as_ref().unwrap();
        assert!(!p.loaded() && p.error().is_some());
        assert_eq!(dev.knob_count(), 3);
        assert_eq!(dev.knob_name(2, Lang::En), "Feed|back");
        assert_eq!(b.states()[0], d);
        let mut rack = Rack::new(SR);
        let out = run(&mut rack, &b, 4800, |_| 0.25);
        assert!((out[4799].0 - 0.25).abs() < 1e-6 && (out[4799].1 - 0.25).abs() < 1e-6);
        b.service();
        // taking it off: kept until the audio thread lets go
        b.remove(dev.id);
        assert_eq!(b.retired.lock().unwrap().len(), 1);
        run(&mut rack, &b, 4800, |_| 0.0);
        b.retired.lock().unwrap()[0].1 -= Duration::from_secs(1);
        b.service();
        assert!(b.retired.lock().unwrap().is_empty());
    }

    /// Runs with the plugins in `plugins/` (see the README); skipped without.
    #[test]
    fn a_real_plugin_on_the_board() {
        let (found, _) = crate::vsthost::scan(&crate::vsthost::default_dirs());
        let Some(info) = found.iter().find(|i| i.name == "TubeScreamer").or(found.first()) else {
            eprintln!("no VST3 plugins found: skipped");
            return;
        };
        let b = BoardShared::default();
        b.load_states(&[]);
        let id = b.add_plugin(info, None).unwrap();
        let dev = b.find(id).unwrap();
        assert!(dev.knob_count() > 0);
        let mut rack = Rack::new(SR);
        let tone = |i: usize| 0.3 * (i as f32 * std::f32::consts::TAU * 220.0 / SR).sin();
        // not active until the UI's service sees the sample rate
        let dry = run(&mut rack, &b, 512, tone);
        assert!((dry[100].0 - tone(100)).abs() < 1e-6);
        assert!(b.sample_rate.get() == SR);
        b.service();
        let wet = run(&mut rack, &b, 48000, tone);
        let diff: f32 = wet[24000..].iter().enumerate().map(|(i, s)| (s.0 - tone(24000 + i)).abs()).sum::<f32>() / 24000.0;
        assert!(wet.iter().all(|s| s.0.is_finite() && s.1.is_finite()));
        assert!(diff > 1e-3, "{} changes the sound ({diff})", info.name);
        // a knob turn reaches the plugin's controller
        dev.params.set_knob(0, 0.9);
        b.service();
        let p = dev.plugin.as_ref().unwrap();
        let id0 = p.map()[0];
        assert!((p.with_plugin(|pl| pl.value(id0).unwrap()).unwrap() - 0.9).abs() < 1e-6);
        // saved and loaded back, with its state
        let mut bank = BoardBank::new(Lang::En);
        bank.selected = None;
        let saved = BoardBank::parse(&bank.serialize(&b)).unwrap();
        let st = saved.devices[0].plugin.as_ref().unwrap();
        assert!(!st.comp.is_empty());
        let b2 = BoardShared::default();
        b2.load_states(&saved.devices);
        let d2 = &b2.devices()[0];
        assert!(d2.plugin.as_ref().unwrap().loaded());
        assert!((d2.params.knob(0) - 0.9).abs() < 0.002);
        assert!(d2.setup().same(&dev.setup()));
    }

    #[test]
    fn factory_presets_load() {
        let b = BoardShared::default();
        let mut bank = BoardBank::new(Lang::En);
        let n = bank.presets.len();
        assert_eq!(n, factory_presets(Lang::Ko).len());
        for i in 0..n {
            bank.apply(i, &b);
            assert!(!bank.modified(&b), "{}", bank.presets[i].name);
            assert!(b.len() >= 3);
        }
        bank.relabel(Lang::Ko);
        assert_eq!(bank.presets[0].name, "기본 보드");
        assert_eq!(bank.fresh_name("My board"), "My board 1");
    }
}
