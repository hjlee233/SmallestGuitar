//! Rhythm templates for the auto-strummer / auto-picker.
//!
//! A [`Template`] is a bar on a grid of `beats x subdiv` steps. In strum mode
//! each step is a down stroke, an up stroke or a rest; in arpeggio mode each
//! step names the strings to pick (several at once = a pinch), where "bass"
//! means the lowest string the current chord sounds and "alt bass" the next
//! one up, so one pattern fits every chord shape. Any step can be accented.
//!
//! The audio thread asks [`Template::plucks`] what to play at each step,
//! with the left hand's muted strings, so it follows chord changes at once.
//! The templates, tempo, click, [`Trigger`] and [`ChangeAt`] settings are
//! kept in `rhythm_guitar.cfg`.

use std::path::PathBuf;

use super::chordset::MAX_SLOTS;
use super::engine::STRINGS;
use crate::i18n::Lang;

pub const MIN_BEATS: u8 = 2;
pub const MAX_BEATS: u8 = 7;
/// Steps per beat the editor offers: eighths, triplets, sixteenths.
pub const SUBDIVS: [u8; 3] = [2, 3, 4];
pub const MIN_BPM: f32 = 40.0;
pub const MAX_BPM: f32 = 240.0;

/// How the chord keys drive the auto-rhythm.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Trigger {
    /// Started and stopped by its own key (V); chord keys only change chords.
    #[default]
    Continuous,
    /// Plays while a chord key is held; letting go stops it and damps the strings.
    Hold,
    /// A chord key starts it; the same chord's key again stops it on the next
    /// change point (see [`ChangeAt`]).
    OneShot,
}

impl Trigger {
    pub const ALL: [Trigger; 3] = [Trigger::Continuous, Trigger::Hold, Trigger::OneShot];

    pub fn key(self) -> &'static str {
        match self {
            Trigger::Continuous => "continuous",
            Trigger::Hold => "hold",
            Trigger::OneShot => "oneshot",
        }
    }

    pub fn from_key(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.key() == s)
    }

    pub fn next(self, d: i32) -> Self {
        let i = Self::ALL.iter().position(|t| *t == self).unwrap_or(0) as i32;
        Self::ALL[(i + d).rem_euclid(Self::ALL.len() as i32) as usize]
    }
}

/// What a chord key press does, by the [`Trigger`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyPress {
    /// Make it the chord (the rhythm goes on, or stays off).
    Select,
    /// Make it the chord and start the rhythm.
    Start,
    /// Stop the rhythm on its next change point (the chord stays).
    Stop,
}

impl Trigger {
    /// Chord key `key` is pressed; the rhythm is `running`, `current` the
    /// chord asked for last. `swap`: the press changes the pattern (the
    /// variation key is held, or a variation plays and this goes back), so
    /// even the chord playing is a change, never the one-shot stop.
    pub fn on_press(self, running: bool, current: Option<usize>, key: usize, swap: bool) -> KeyPress {
        match self {
            Trigger::Continuous => KeyPress::Select,
            Trigger::Hold if running => KeyPress::Select,
            Trigger::Hold => KeyPress::Start,
            Trigger::OneShot if !running => KeyPress::Start,
            Trigger::OneShot if current == Some(key) && !swap => KeyPress::Stop,
            Trigger::OneShot => KeyPress::Select,
        }
    }
}

/// The template to play after a chord key: `selected` plays now, `base` is
/// the player's own template while a variation plays (else None),
/// `slot_main` the chord's own template, `variation` the variation template
/// when the variation key is held. Returns the template to play and the
/// base to go back to while that is a variation.
pub fn pick_template(selected: usize, base: Option<usize>, slot_main: Option<usize>, variation: Option<usize>) -> (usize, Option<usize>) {
    let main = slot_main.unwrap_or(base.unwrap_or(selected));
    match variation {
        Some(v) if v != main => (v, Some(main)),
        _ => (main, None),
    }
}

/// "While held": the chord keys held down, oldest first. Letting go of the
/// newest goes back to the one held before it; letting go of the last stops.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HeldKeys(Vec<usize>);

/// What letting go of chord keys does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Release {
    /// Back to this chord, still held.
    Back(usize),
    /// None held any more: stop and damp.
    Stop,
}

impl HeldKeys {
    pub fn press(&mut self, key: usize) {
        self.0.retain(|&k| k != key);
        self.0.push(key);
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Forget the keys no longer `down`: what that does, with `current`
    /// the chord asked for last (None: nothing to do).
    pub fn release(&mut self, down: impl Fn(usize) -> bool, current: Option<usize>) -> Option<Release> {
        if self.0.is_empty() {
            return None;
        }
        self.0.retain(|&k| down(k));
        match self.0.last() {
            None => Some(Release::Stop),
            Some(&k) if current != Some(k) => Some(Release::Back(k)),
            Some(_) => None,
        }
    }
}

/// When a new chord reaches the strings while the rhythm plays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChangeAt {
    /// At once (the next step plays it).
    #[default]
    Now,
    /// On the next beat.
    Beat,
    /// On the next bar's first beat.
    Bar,
}

impl ChangeAt {
    pub const ALL: [ChangeAt; 3] = [ChangeAt::Now, ChangeAt::Beat, ChangeAt::Bar];

    pub fn key(self) -> &'static str {
        match self {
            ChangeAt::Now => "now",
            ChangeAt::Beat => "beat",
            ChangeAt::Bar => "bar",
        }
    }

    pub fn from_key(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.key() == s)
    }

    pub fn next(self, d: i32) -> Self {
        let i = Self::ALL.iter().position(|t| *t == self).unwrap_or(0) as i32;
        Self::ALL[(i + d).rem_euclid(Self::ALL.len() as i32) as usize]
    }

    /// As the audio thread keeps it (an atomic).
    pub fn to_u32(self) -> u32 {
        self as u32
    }

    pub fn from_u32(v: u32) -> Self {
        Self::ALL.get(v as usize).copied().unwrap_or_default()
    }

    /// Is `step` of a bar of `subdiv` steps per beat a change point?
    pub fn is_point(self, step: usize, subdiv: usize) -> bool {
        match self {
            ChangeAt::Now => true,
            ChangeAt::Beat => step % subdiv.max(1) == 0,
            ChangeAt::Bar => step == 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Strum,
    Arpeggio,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stroke {
    #[default]
    Rest,
    Down,
    Up,
}

/// Bits of [`Step::bass`].
pub const BASS: u8 = 1;
pub const ALT_BASS: u8 = 2;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Step {
    /// Strum mode.
    pub stroke: Stroke,
    /// Arpeggio mode: bit `i` = string `i` (0 = low E .. 5 = high e).
    pub strings: u8,
    /// Arpeggio mode: [`BASS`] / [`ALT_BASS`], resolved per chord.
    pub bass: u8,
    pub accent: bool,
}

impl Step {
    pub fn is_rest(&self, mode: Mode) -> bool {
        match mode {
            Mode::Strum => self.stroke == Stroke::Rest,
            Mode::Arpeggio => self.strings == 0 && self.bass == 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Template {
    pub name: String,
    pub mode: Mode,
    pub beats: u8,
    pub subdiv: u8,
    /// Always `beats * subdiv` long.
    pub steps: Vec<Step>,
    /// One zero-based chord-set slot per beat. None uses the player's chord.
    /// The slot supplies only its shape, never its own rhythm or variation.
    pub slots: Vec<Option<usize>>,
}

/// One string to pluck: when (seconds after the step) and how hard.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pluck {
    pub string: usize,
    pub amp: f32,
    pub delay: f32,
}

/// Up to six plucks, without allocating (the audio thread uses this).
#[derive(Clone, Copy, Debug, Default)]
pub struct Plucks {
    pub list: [Pluck; STRINGS],
    pub len: usize,
}

impl Plucks {
    fn push(&mut self, p: Pluck) {
        if self.len < STRINGS {
            self.list[self.len] = p;
            self.len += 1;
        }
    }
    pub fn as_slice(&self) -> &[Pluck] {
        &self.list[..self.len]
    }
}

/// Longest time a full strum takes to cross the strings.
const STRUM_SPREAD: f32 = 0.032;

impl Template {
    pub fn new(name: &str, mode: Mode, beats: u8, subdiv: u8) -> Self {
        let beats = beats.clamp(MIN_BEATS, MAX_BEATS);
        let subdiv = if SUBDIVS.contains(&subdiv) { subdiv } else { 2 };
        Self { name: name.to_owned(), mode, beats, subdiv, steps: vec![Step::default(); (beats * subdiv) as usize], slots: vec![None; beats as usize] }
    }

    pub fn len(&self) -> usize {
        self.steps.len()
    }

    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    /// Change the grid. Steps keep their place in time; steps that no longer
    /// land on the grid are dropped, new ones are rests.
    pub fn set_grid(&mut self, beats: u8, subdiv: u8) {
        let beats = beats.clamp(MIN_BEATS, MAX_BEATS);
        let subdiv = if SUBDIVS.contains(&subdiv) { subdiv } else { self.subdiv };
        let mut steps = vec![Step::default(); (beats * subdiv) as usize];
        for (k, s) in self.steps.iter().enumerate() {
            // position in beats as a fraction k / old_subdiv
            let num = k * subdiv as usize;
            if num % self.subdiv as usize == 0 {
                let j = num / self.subdiv as usize;
                if j < steps.len() {
                    steps[j] = *s;
                }
            }
        }
        self.slots.resize(beats as usize, None);
        self.beats = beats;
        self.subdiv = subdiv;
        self.steps = steps;
    }

    pub fn slot_at(&self, step: usize) -> Option<usize> {
        self.slots.get(step / self.subdiv.max(1) as usize).copied().flatten()
    }

    /// The file and editor use 1..8; '-' or an invalid token means manual.
    pub fn set_slots(&mut self, text: &str) {
        let mut tokens = text.split_whitespace();
        for slot in &mut self.slots {
            *slot = tokens.next().and_then(|s| s.parse::<usize>().ok())
                .filter(|n| (1..=MAX_SLOTS).contains(n)).map(|n| n - 1);
        }
    }

    /// What to pluck at step `i`, given the strings the left hand mutes.
    /// `step_secs` is the step length (a strum never runs into the next step).
    pub fn plucks(&self, i: usize, dead: &[bool; STRINGS], step_secs: f32) -> Plucks {
        let mut out = Plucks::default();
        let Some(step) = self.steps.get(i % self.len().max(1)) else { return out };
        let boost = if step.accent { 1.3 } else { 1.0 };
        match self.mode {
            Mode::Strum => {
                let spread = STRUM_SPREAD.min(step_secs * 0.45);
                match step.stroke {
                    Stroke::Rest => {}
                    Stroke::Down => {
                        let n = (0..STRINGS).filter(|&s| !dead[s]).count();
                        let gap = spread / (n.max(2) - 1) as f32;
                        for (k, s) in (0..STRINGS).filter(|&s| !dead[s]).enumerate() {
                            out.push(Pluck { string: s, amp: 0.72 * boost, delay: k as f32 * gap });
                        }
                    }
                    Stroke::Up => {
                        // up-strokes catch the treble strings, lighter toward the bass
                        let gap = spread / 3.0;
                        for (k, s) in (0..STRINGS).rev().filter(|&s| !dead[s]).take(4).enumerate() {
                            out.push(Pluck { string: s, amp: (0.55 - 0.07 * k as f32) * boost, delay: k as f32 * gap });
                        }
                    }
                }
            }
            Mode::Arpeggio => {
                let mut sounding = (0..STRINGS).filter(|&s| !dead[s]);
                let bass = sounding.next();
                let alt = sounding.next();
                let mut mask = step.strings;
                let mut bass_mask = 0u8;
                if step.bass & BASS != 0 {
                    if let Some(b) = bass {
                        bass_mask |= 1 << b;
                    }
                }
                if step.bass & ALT_BASS != 0 {
                    if let Some(b) = alt {
                        bass_mask |= 1 << b;
                    }
                }
                mask |= bass_mask;
                for s in 0..STRINGS {
                    if mask & (1 << s) != 0 && !dead[s] {
                        let amp = if bass_mask & (1 << s) != 0 { 0.68 } else { 0.55 };
                        out.push(Pluck { string: s, amp: amp * boost, delay: 0.0 });
                    }
                }
            }
        }
        out
    }

    // ----- text form (one line of steps) -----

    /// Steps as text: strum `D U -`, arpeggio string numbers (1 = high e)
    /// plus `b` bass / `a` alt bass, `-` rest; `>` marks an accent.
    pub fn steps_text(&self) -> String {
        let tokens: Vec<String> = self
            .steps
            .iter()
            .map(|s| {
                let mut t = String::new();
                match self.mode {
                    Mode::Strum => t.push(match s.stroke {
                        Stroke::Rest => '-',
                        Stroke::Down => 'D',
                        Stroke::Up => 'U',
                    }),
                    Mode::Arpeggio => {
                        if s.bass & BASS != 0 {
                            t.push('b');
                        }
                        if s.bass & ALT_BASS != 0 {
                            t.push('a');
                        }
                        for i in (0..STRINGS).rev() {
                            if s.strings & (1 << i) != 0 {
                                t.push(char::from(b'0' + (STRINGS - i) as u8));
                            }
                        }
                        if t.is_empty() {
                            t.push('-');
                        }
                    }
                }
                if s.accent {
                    t.push('>');
                }
                t
            })
            .collect();
        tokens.join(" ")
    }

    pub fn parse_steps(mode: Mode, text: &str) -> Vec<Step> {
        text.split_whitespace()
            .map(|tok| {
                let mut s = Step { accent: tok.contains('>'), ..Default::default() };
                for c in tok.chars() {
                    match (mode, c) {
                        (Mode::Strum, 'D' | 'd') => s.stroke = Stroke::Down,
                        (Mode::Strum, 'U' | 'u') => s.stroke = Stroke::Up,
                        (Mode::Arpeggio, 'b') => s.bass |= BASS,
                        (Mode::Arpeggio, 'a') => s.bass |= ALT_BASS,
                        (Mode::Arpeggio, '1'..='6') => s.strings |= 1 << (STRINGS - (c as u8 - b'0') as usize),
                        _ => {}
                    }
                }
                s
            })
            .collect()
    }

    fn build(name: &str, mode: Mode, beats: u8, subdiv: u8, steps: &str) -> Self {
        let mut t = Self::new(name, mode, beats, subdiv);
        for (k, s) in Self::parse_steps(mode, steps).into_iter().enumerate().take(t.len()) {
            t.steps[k] = s;
        }
        t
    }
}

/// Count label above step `k`: "1 & 2 &", "1 + a", "1 e & a".
pub fn count_label(k: usize, subdiv: u8) -> String {
    let sub = k % subdiv as usize;
    if sub == 0 {
        return (k / subdiv as usize + 1).to_string();
    }
    let names: &[&str] = match subdiv {
        2 => &["", "&"],
        3 => &["", "+", "a"],
        _ => &["", "e", "&", "a"],
    };
    names[sub.min(names.len() - 1)].to_owned()
}

// Use stable names for links across settings files, even after a language change.
pub(super) const MEDLEY: &str = "Love Story → Golden Brown";
pub(super) const PINCH: &str = "LSGB - Pinch";
pub(super) const DOUBLE: &str = "LSGB - Double bass";
pub(super) const WALK: &str = "LSGB - Bass walk";
// Written on the next normal save. An older bank gets the example once,
// without re-adding anything the player later deletes or renames.
pub(super) const FACTORY_VERSION: &str = "factory=2";

fn medley_templates() -> [Template; 3] {
    let mut walk = Template::build(WALK, Mode::Arpeggio, 4, 2, "b> 23 b 23 b 23 b 23");
    walk.set_slots("5 6 7 8");
    [
        Template::build(PINCH, Mode::Arpeggio, 3, 2, "b> - 234 - 234 -"),
        Template::build(DOUBLE, Mode::Arpeggio, 3, 2, "b> 234 - b 234 -"),
        walk,
    ]
}

/// The patterns a new install starts with.
pub fn default_templates(lang: Lang) -> Vec<Template> {
    let ko = lang == Lang::Ko;
    let n = |k: &str, e: &str| if ko { k.to_owned() } else { e.to_owned() };
    use Mode::*;
    let mut templates = vec![
        Template::build(&n("포크 스트럼", "Folk strum"), Strum, 4, 2, "D> - D U - U D U"),
        Template::build(&n("다운업 8비트", "Down-up eighths"), Strum, 4, 2, "D> U D U D U D U"),
        Template::build(&n("다운 4비트", "Quarter downs"), Strum, 4, 2, "D> - D - D - D -"),
        Template::build(&n("16비트 팝", "16th pop"), Strum, 4, 4, "D> - U - - U D U D - U - - U D U"),
        Template::build(&n("왈츠 3/4", "Waltz 3/4"), Strum, 3, 2, "D> - D U D U"),
        Template::build(&n("셔플 6/8", "Shuffle 6/8"), Strum, 2, 3, "D> - U D - U"),
        Template::build(&n("아르페지오 8분", "Arpeggio eighths"), Arpeggio, 4, 2, "b> 3 2 1 a 3 2 3"),
        Template::build(&n("트래비스 피킹", "Travis picking"), Arpeggio, 4, 2, "b1> 2 a 3 b 1 a 2"),
        Template::build(&n("왈츠 아르페지오", "Waltz arpeggio"), Arpeggio, 3, 2, "b> 3 2 1 2 3"),
        Template::build(&n("발라드 6/8", "Ballad 6/8"), Arpeggio, 2, 3, "b> 3 2 a 1 2"),
    ];
    templates.extend(medley_templates());
    templates
}

/// All templates plus the player settings, as saved.
#[derive(Clone, Debug, PartialEq)]
pub struct RhythmBank {
    pub templates: Vec<Template>,
    pub selected: usize,
    pub bpm: f32,
    pub click: bool,
    pub trigger: Trigger,
    pub change: ChangeAt,
    /// The template the variation key (Shift) plays with a chord whose
    /// slot names none (by name).
    pub variation: Option<String>,
}

const HEADER: &str = "# Smallest Guitar rhythm templates (edit in the app: F9)";

impl RhythmBank {
    pub fn defaults(lang: Lang) -> Self {
        Self { templates: default_templates(lang), selected: 0, bpm: 90.0, click: true, trigger: Trigger::default(), change: ChangeAt::default(), variation: None }
    }

    fn path() -> Option<PathBuf> {
        std::env::current_exe().ok().map(|p| p.with_file_name("rhythm_guitar.cfg"))
    }

    /// The saved bank, or the defaults when there is none (or it is unusable).
    pub fn load(lang: Lang) -> Self {
        Self::path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| Self::from_saved(&t))
            .unwrap_or_else(|| Self::defaults(lang))
    }

    fn from_saved(text: &str) -> Option<Self> {
        let mut bank = Self::parse(text)?;
        if !text.lines().any(|line| line.trim() == FACTORY_VERSION) {
            for t in medley_templates() {
                if bank.index_of(&t.name).is_none() {
                    bank.templates.push(t);
                }
            }
        }
        Some(bank)
    }

    pub fn save(&self) {
        if let Some(p) = Self::path() {
            let _ = std::fs::write(p, self.serialize());
        }
    }

    pub fn current(&self) -> Option<&Template> {
        self.templates.get(self.selected)
    }

    pub fn current_mut(&mut self) -> Option<&mut Template> {
        self.templates.get_mut(self.selected)
    }

    pub fn set_bpm(&mut self, bpm: f32) {
        self.bpm = bpm.round().clamp(MIN_BPM, MAX_BPM);
    }

    /// The template called `name`.
    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.templates.iter().position(|t| t.name == name)
    }

    /// A template was renamed: the variation that names it follows.
    pub fn rename_template(&mut self, old: &str, new: &str) -> bool {
        if self.variation.as_deref() == Some(old) {
            self.variation = Some(new.to_owned());
            return true;
        }
        false
    }

    pub fn serialize(&self) -> String {
        let mut s = format!(
            "{HEADER}\n{FACTORY_VERSION}\nselected={}\nbpm={}\nclick={}\ntrigger={}\nchange={}\nvariation={}\n",
            self.selected,
            self.bpm,
            self.click as u8,
            self.trigger.key(),
            self.change.key(),
            self.variation.as_deref().unwrap_or("").replace(['\n', '\r'], " ")
        );
        for t in &self.templates {
            let mode = if t.mode == Mode::Strum { "strum" } else { "arpeggio" };
            s += &format!(
                "\n[template]\nname={}\nmode={mode}\ngrid={}/{}\nsteps={}\n",
                t.name.replace(['\n', '\r'], " "),
                t.beats,
                t.subdiv,
                t.steps_text()
            );
            if t.slots.iter().any(Option::is_some) {
                let slots: Vec<_> = t.slots.iter().map(|slot| slot.map_or("-".into(), |i| (i + 1).to_string())).collect();
                s += &format!("slots={}\n", slots.join(" "));
            }
        }
        s
    }

    pub fn parse(text: &str) -> Option<Self> {
        let mut bank = Self { templates: Vec::new(), ..Self::defaults(Lang::En) };
        // fields of the template being read
        struct Fields {
            name: String, mode: Mode, beats: u8, subdiv: u8, steps: String, slots: String,
        }
        let mut cur: Option<Fields> = None;
        let finish = |cur: &mut Option<Fields>, out: &mut Vec<Template>| {
            if let Some(c) = cur.take() {
                let mut t = Template::build(if c.name.is_empty() { "?" } else { &c.name }, c.mode, c.beats, c.subdiv, &c.steps);
                t.set_slots(&c.slots);
                out.push(t);
            }
        };
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('#') || line.is_empty() {
                continue;
            }
            if line == "[template]" {
                finish(&mut cur, &mut bank.templates);
                cur = Some(Fields { name: String::new(), mode: Mode::Strum, beats: 4, subdiv: 2, steps: String::new(), slots: String::new() });
                continue;
            }
            let Some((k, v)) = line.split_once('=') else { continue };
            let v = v.trim();
            match (&mut cur, k.trim()) {
                (None, "selected") => bank.selected = v.parse().unwrap_or(0),
                (None, "bpm") => bank.set_bpm(v.parse().unwrap_or(90.0)),
                (None, "click") => bank.click = v != "0",
                (None, "trigger") => bank.trigger = Trigger::from_key(v).unwrap_or_default(),
                (None, "change") => bank.change = ChangeAt::from_key(v).unwrap_or_default(),
                (None, "variation") => bank.variation = (!v.is_empty()).then(|| v.to_owned()),
                (Some(c), "name") => c.name = v.to_owned(),
                (Some(c), "mode") => c.mode = if v.starts_with('a') { Mode::Arpeggio } else { Mode::Strum },
                (Some(c), "grid") => {
                    if let Some((b, d)) = v.split_once('/') {
                        c.beats = b.trim().parse().unwrap_or(4);
                        c.subdiv = d.trim().parse().unwrap_or(2);
                    }
                }
                (Some(c), "steps") => c.steps = v.to_owned(),
                (Some(c), "slots") => c.slots = v.to_owned(),
                _ => {}
            }
        }
        finish(&mut cur, &mut bank.templates);
        if bank.templates.is_empty() {
            return None;
        }
        bank.selected = bank.selected.min(bank.templates.len() - 1);
        Some(bank)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE_DEAD: [bool; STRINGS] = [false; STRINGS];
    /// C shape x32010: low E muted.
    const C_SHAPE: [bool; STRINGS] = [true, false, false, false, false, false];

    #[test]
    fn defaults_are_whole_bars() {
        for t in default_templates(Lang::Ko).iter().chain(&default_templates(Lang::En)) {
            assert_eq!(t.len(), (t.beats * t.subdiv) as usize, "{}", t.name);
            assert!(!t.steps[0].is_rest(t.mode), "{} starts on the beat", t.name);
            assert!(t.steps[0].accent, "{} accents beat one", t.name);
        }
    }

    #[test]
    fn text_round_trip() {
        for t in default_templates(Lang::En) {
            let back = Template::parse_steps(t.mode, &t.steps_text());
            assert_eq!(back, t.steps, "{}", t.name);
        }
        let travis = &default_templates(Lang::En)[7];
        assert_eq!(travis.steps_text(), "b1> 2 a 3 b 1 a 2");
    }

    #[test]
    fn bank_saves_and_loads() {
        let mut bank = RhythmBank::defaults(Lang::Ko);
        bank.selected = 3;
        bank.set_bpm(132.4);
        bank.click = false;
        bank.trigger = Trigger::OneShot;
        bank.change = ChangeAt::Bar;
        bank.templates[1].name = "내 패턴".into();
        bank.variation = Some("트래비스 피킹".into());
        let back = RhythmBank::parse(&bank.serialize()).unwrap();
        assert_eq!(back, bank);
        assert_eq!(back.bpm, 132.0);
        // garbage is ignored, an empty file gives no bank
        assert!(RhythmBank::parse("nonsense\n").is_none());
        let odd = RhythmBank::parse("bpm=999\nselected=50\n[template]\nname=x\nmode=strum\ngrid=9/5\nsteps=D U\n").unwrap();
        assert_eq!(odd.bpm, MAX_BPM);
        assert_eq!(odd.selected, 0);
        // an older file (no trigger / change) keeps today's behaviour
        assert_eq!((odd.trigger, odd.change, odd.variation.as_deref()), (Trigger::Continuous, ChangeAt::Now, None));
        let bad = RhythmBank::parse("trigger=sideways\nchange=hold\n[template]\nname=x\nsteps=D\n").unwrap();
        assert_eq!((bad.trigger, bad.change), (Trigger::Continuous, ChangeAt::Now));
        let t = &odd.templates[0];
        assert_eq!((t.beats, t.subdiv, t.len()), (MAX_BEATS, 2, 14));
        assert_eq!(t.steps[1].stroke, Stroke::Up);
    }

    #[test]
    fn strums_cross_the_sounding_strings_in_order() {
        let t = Template::build("t", Mode::Strum, 4, 2, "D U - -");
        let down = t.plucks(0, &C_SHAPE, 0.3);
        let strings: Vec<usize> = down.as_slice().iter().map(|p| p.string).collect();
        assert_eq!(strings, vec![1, 2, 3, 4, 5], "C shape: the muted low E is skipped");
        assert!(down.as_slice().windows(2).all(|w| w[1].delay > w[0].delay));
        assert!(down.as_slice().last().unwrap().delay <= STRUM_SPREAD + 1e-6);
        let up = t.plucks(1, &NONE_DEAD, 0.3);
        let strings: Vec<usize> = up.as_slice().iter().map(|p| p.string).collect();
        assert_eq!(strings, vec![5, 4, 3, 2], "up-strokes: treble first");
        assert!(up.as_slice()[0].amp < down.as_slice()[0].amp + 0.01);
        assert_eq!(t.plucks(2, &NONE_DEAD, 0.3).len, 0);
        // a fast step squeezes the strum to fit
        let fast = t.plucks(0, &NONE_DEAD, 0.04);
        assert!(fast.as_slice().last().unwrap().delay < 0.04 * 0.5);
        // accent
        let acc = Template::build("t", Mode::Strum, 4, 2, "D>");
        assert!(acc.plucks(0, &NONE_DEAD, 0.3).list[0].amp > down.list[0].amp);
    }

    #[test]
    fn bass_follows_the_chord() {
        let t = Template::build("t", Mode::Arpeggio, 4, 2, "b a 1 b3");
        let one = |i: usize, dead: &[bool; STRINGS]| -> Vec<usize> { t.plucks(i, dead, 0.3).as_slice().iter().map(|p| p.string).collect() };
        // open strings: bass = low E, alt = A
        assert_eq!(one(0, &NONE_DEAD), vec![0]);
        assert_eq!(one(1, &NONE_DEAD), vec![1]);
        // C shape: bass = A, alt = D
        assert_eq!(one(0, &C_SHAPE), vec![1]);
        assert_eq!(one(1, &C_SHAPE), vec![2]);
        // string 1 = high e; a pinch plays together
        assert_eq!(one(2, &C_SHAPE), vec![5]);
        let pinch = t.plucks(3, &C_SHAPE, 0.3);
        assert_eq!(pinch.as_slice().iter().map(|p| p.string).collect::<Vec<_>>(), vec![1, 3]);
        assert!(pinch.as_slice().iter().all(|p| p.delay == 0.0));
        // a muted string is not picked
        let d_shape = [true, true, false, false, false, false];
        let t2 = Template::build("t", Mode::Arpeggio, 4, 2, "5");
        assert_eq!(t2.plucks(0, &d_shape, 0.3).len, 0);
    }

    #[test]
    fn old_banks_get_examples_once_and_keep_custom_patterns() {
        let old = "selected=1\nbpm=83\n[template]\nname=my song\nsteps=U\n[template]\nname=LSGB - Pinch\nsteps=D";
        let mut bank = RhythmBank::from_saved(old).unwrap();
        assert_eq!((bank.templates.len(), bank.selected, bank.bpm), (4, 1, 83.0));
        assert_eq!(bank.templates[0].steps[0].stroke, Stroke::Up);
        assert_eq!(bank.templates[1].mode, Mode::Strum);
        assert_eq!(bank.templates.pop().unwrap().name, WALK);
        assert_eq!(RhythmBank::from_saved(&bank.serialize()).unwrap(), bank);
    }

    #[test]
    fn beat_slots_survive_subdivision_and_save() {
        let mut bank = RhythmBank::parse("[template]\nslots=5 - 8 0 10 ? 1 2\ngrid=7/2\nsteps=D U").unwrap();
        let t = bank.current_mut().unwrap();
        assert_eq!(t.slots, [Some(4), None, Some(7), None, None, None, Some(0)]);
        t.set_grid(3, 4);
        assert_eq!(t.slot_at(3), Some(4));
        assert_eq!(t.slot_at(4), None);
        assert_eq!(t.slot_at(10), Some(7));
        t.set_grid(4, 3);
        assert_eq!(t.slots, [Some(4), None, Some(7), None]);
        assert_eq!(RhythmBank::parse(&bank.serialize()).unwrap(), bank);
    }

    #[test]
    fn regridding_keeps_steps_in_time() {
        let mut t = Template::build("t", Mode::Strum, 4, 2, "D U D U D U D U");
        t.set_grid(4, 4);
        assert_eq!(t.len(), 16);
        assert_eq!(t.steps_text(), "D - U - D - U - D - U - D - U -");
        t.set_grid(4, 2);
        assert_eq!(t.steps_text(), "D U D U D U D U");
        t.set_grid(3, 2);
        assert_eq!(t.steps_text(), "D U D U D U");
        t.set_grid(4, 3); // eighths -> triplets: only the beats line up
        assert_eq!(t.steps_text(), "D - - D - - D - - - - -");
    }

    #[test]
    fn counts() {
        let labels: Vec<String> = (0..8).map(|k| count_label(k, 4)).collect();
        assert_eq!(labels.join(" "), "1 e & a 2 e & a");
        assert_eq!(count_label(3, 3), "2");
        assert_eq!(count_label(5, 2), "&");
    }

    #[test]
    fn change_points_and_settings_cycle() {
        // 4/4 in eighths: beats on 0 2 4 6, the bar on 0
        let beats: Vec<usize> = (0..8).filter(|&k| ChangeAt::Beat.is_point(k, 2)).collect();
        assert_eq!(beats, vec![0, 2, 4, 6]);
        let bars: Vec<usize> = (0..8).filter(|&k| ChangeAt::Bar.is_point(k, 2)).collect();
        assert_eq!(bars, vec![0]);
        assert!((0..8).all(|k| ChangeAt::Now.is_point(k, 2)));
        for c in ChangeAt::ALL {
            assert_eq!(ChangeAt::from_u32(c.to_u32()), c);
        }
        assert_eq!(ChangeAt::from_u32(99), ChangeAt::Now);
        assert_eq!(Trigger::Continuous.next(1), Trigger::Hold);
        assert_eq!(Trigger::Continuous.next(-1), Trigger::OneShot);
        assert_eq!(ChangeAt::Bar.next(1), ChangeAt::Now);
    }

    #[test]
    fn chord_keys_by_trigger() {
        use KeyPress::*;
        // keep playing: keys only choose chords
        assert_eq!(Trigger::Continuous.on_press(false, None, 0, false), Select);
        assert_eq!(Trigger::Continuous.on_press(true, Some(0), 0, false), Select);
        // while held: the first key starts it
        assert_eq!(Trigger::Hold.on_press(false, Some(2), 2, false), Start);
        assert_eq!(Trigger::Hold.on_press(true, Some(2), 3, false), Select);
        // one-shot: a key starts it, another changes, the same one stops
        assert_eq!(Trigger::OneShot.on_press(false, Some(1), 1, false), Start);
        assert_eq!(Trigger::OneShot.on_press(true, Some(1), 4, false), Select);
        assert_eq!(Trigger::OneShot.on_press(true, Some(1), 1, false), Stop);
        // the same chord with the variation key, or back from a variation: no stop
        assert_eq!(Trigger::OneShot.on_press(true, Some(1), 1, true), Select);
        assert_eq!(Trigger::Hold.on_press(false, Some(1), 1, true), Start);
    }

    #[test]
    fn held_keys_go_back_then_stop() {
        let mut held = HeldKeys::default();
        assert_eq!(held.release(|_| false, None), None, "nothing held: nothing to do");
        held.press(0);
        held.press(3);
        assert_eq!(held.release(|_| true, Some(3)), None, "both still down");
        // the newest let go: back to the older one still held
        assert_eq!(held.release(|k| k == 0, Some(3)), Some(Release::Back(0)));
        assert_eq!(held.release(|k| k == 0, Some(0)), None);
        // pressed again: it is the newest once more
        held.press(3);
        held.press(0);
        assert_eq!(held.release(|k| k == 3, Some(0)), Some(Release::Back(3)));
        assert_eq!(held.release(|_| false, Some(3)), Some(Release::Stop));
        assert!(held.is_empty());
        assert_eq!(held.release(|_| false, Some(3)), None, "stopped once");
    }

    #[test]
    fn the_variation_key_swaps_the_pattern_and_back() {
        // plain key: the chord's own template, else the one chosen
        assert_eq!(pick_template(2, None, None, None), (2, None));
        assert_eq!(pick_template(2, None, Some(5), None), (5, None));
        // variation key: the variation, remembering what to go back to
        assert_eq!(pick_template(2, None, None, Some(7)), (7, Some(2)));
        assert_eq!(pick_template(2, None, Some(5), Some(7)), (7, Some(5)));
        // while it plays: another chord with the key keeps the same base
        assert_eq!(pick_template(7, Some(2), None, Some(7)), (7, Some(2)));
        // a plain key goes back
        assert_eq!(pick_template(7, Some(2), None, None), (2, None));
        assert_eq!(pick_template(7, Some(2), Some(4), None), (4, None));
        // a variation that is the main pattern itself is no variation
        assert_eq!(pick_template(2, None, None, Some(2)), (2, None));
    }

    #[test]
    fn a_renamed_template_keeps_the_variation() {
        let mut bank = RhythmBank::defaults(Lang::En);
        bank.variation = Some("Folk strum".into());
        assert_eq!(bank.index_of("Folk strum"), Some(0));
        assert!(bank.rename_template("Folk strum", "Folk"));
        assert_eq!(bank.variation.as_deref(), Some("Folk"));
        assert!(!bank.rename_template("Folk strum", "x"));
        assert_eq!(bank.index_of("nope"), None);
    }
}
