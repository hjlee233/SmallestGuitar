//! Performance presets: one name for everything a song needs from the
//! auto-rhythm side, loaded at once.
//!
//! A preset holds the chord set (by name, or the scale's diatonic chords),
//! the rhythm template and the variation template (by name), the tempo, the
//! trigger and chord change timing, the right hand's touch (pick hardness
//! and where the auto-rhythm plucks) and the scale, 7ths and capo. The
//! templates a chord set's slots ask for come with the set.
//!
//! Saved next to the executable in `presets_guitar.cfg`.

use std::path::PathBuf;

use super::rhythm::{DOUBLE, FACTORY_VERSION, MEDLEY, PINCH, ChangeAt, MAX_BPM, MIN_BPM, Trigger};
use crate::i18n::Lang;
use crate::music::{NOTE_NAMES, SCALES, Scale};

/// Highest capo a preset can set.
pub const MAX_CAPO: i32 = 9;

#[derive(Clone, Debug, PartialEq)]
pub struct Preset {
    pub name: String,
    /// The chord set by name; `None` = the scale's diatonic chords.
    pub chords: Option<String>,
    /// Rhythm template by name.
    pub template: String,
    /// Variation template (Shift + chord key) by name.
    pub variation: Option<String>,
    pub bpm: f32,
    pub trigger: Trigger,
    pub change: ChangeAt,
    /// Right-hand touch: 0 finger .. 1 pick.
    pub hardness: f32,
    /// Where the auto-rhythm plucks (fraction of the string from the bridge).
    pub pluck: f32,
    pub scale: Scale,
    pub seventh: bool,
    pub capo: i32,
}

impl Preset {
    /// The same settings, whatever the names.
    pub fn same_settings(&self, other: &Preset) -> bool {
        Preset { name: other.name.clone(), ..self.clone() } == *other
    }

    /// Touch values as kept: two decimals.
    pub fn round_touch(v: f32) -> f32 {
        (v * 100.0).round() / 100.0
    }

    fn blank() -> Self {
        Self {
            name: String::new(),
            chords: None,
            template: String::new(),
            variation: None,
            bpm: 90.0,
            trigger: Trigger::default(),
            change: ChangeAt::default(),
            hardness: 0.85,
            pluck: 0.2,
            scale: Scale { root: 0, kind: 0 },
            seventh: false,
            capo: 0,
        }
    }
}

/// "G Major" -> the scale.
fn parse_key(text: &str) -> Option<Scale> {
    let (note, kind) = text.trim().split_once(' ')?;
    let root = NOTE_NAMES.iter().position(|n| n.eq_ignore_ascii_case(note.trim()))?;
    let kind = SCALES.iter().position(|s| s.name.eq_ignore_ascii_case(kind.trim()))?;
    Some(Scale { root: root as i32, kind })
}

fn key_text(s: &Scale) -> String {
    format!("{} {}", NOTE_NAMES[s.root.rem_euclid(12) as usize], SCALES[s.kind.min(SCALES.len() - 1)].name)
}

/// The presets a new install starts with: one per factory chord set.
pub fn default_presets(lang: Lang) -> Vec<Preset> {
    let ko = lang == Lang::Ko;
    let n = |k: &str, e: &str| if ko { k.to_owned() } else { e.to_owned() };
    let key = |s: &str| parse_key(s).expect(s);
    vec![
        Preset {
            name: n("팝 G 스트럼", "Pop G strum"),
            chords: Some(n("팝 G", "Pop G")),
            template: n("포크 스트럼", "Folk strum"),
            variation: Some(n("16비트 팝", "16th pop")),
            bpm: 96.0,
            trigger: Trigger::Continuous,
            change: ChangeAt::Beat,
            hardness: 0.85,
            pluck: 0.2,
            scale: key("G Major"),
            ..Preset::blank()
        },
        Preset {
            name: n("포크 D 누르는 동안", "Folk D while held"),
            chords: Some(n("포크 D", "Folk D")),
            template: n("다운업 8비트", "Down-up eighths"),
            variation: Some(n("다운 4비트", "Quarter downs")),
            bpm: 110.0,
            trigger: Trigger::Hold,
            change: ChangeAt::Beat,
            hardness: 0.9,
            pluck: 0.15,
            scale: key("D Major"),
            ..Preset::blank()
        },
        Preset {
            name: n("발라드 Am 아르페지오", "Ballad Am picking"),
            chords: Some(n("발라드 Am", "Ballad Am")),
            template: n("아르페지오 8분", "Arpeggio eighths"),
            variation: Some(n("트래비스 피킹", "Travis picking")),
            bpm: 72.0,
            trigger: Trigger::OneShot,
            change: ChangeAt::Bar,
            hardness: 0.3,
            pluck: 0.28,
            scale: key("A Natural Minor"),
            ..Preset::blank()
        },
        medley_preset(),
    ]
}

fn medley_preset() -> Preset {
    Preset {
        name: MEDLEY.into(),
        chords: Some(MEDLEY.into()),
        template: PINCH.into(),
        variation: Some(DOUBLE.into()),
        bpm: 176.0,
        trigger: Trigger::OneShot,
        // A single key should always get the complete 3- or 4-beat phrase.
        change: ChangeAt::Bar,
        hardness: 0.30,
        pluck: 0.28,
        scale: parse_key("A Natural Minor").unwrap(),
        capo: 1,
        seventh: false,
    }
}

/// All presets and the one loaded last.
#[derive(Clone, Debug, PartialEq)]
pub struct PresetBank {
    pub presets: Vec<Preset>,
    pub selected: Option<usize>,
}

const HEADER: &str = "# Smallest Guitar performance presets (edit in the app: F9)";

impl PresetBank {
    pub fn defaults(lang: Lang) -> Self {
        Self { presets: default_presets(lang), selected: None }
    }

    fn path() -> Option<PathBuf> {
        std::env::current_exe().ok().map(|p| p.with_file_name("presets_guitar.cfg"))
    }

    /// The saved presets, or the defaults when there is no file yet.
    pub fn load(lang: Lang) -> Self {
        Self::path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map(|t| Self::from_saved(&t))
            .unwrap_or_else(|| Self::defaults(lang))
    }

    fn from_saved(text: &str) -> Self {
        let mut bank = Self::parse(text);
        if !text.lines().any(|line| line.trim() == FACTORY_VERSION) && !bank.presets.iter().any(|p| p.name == MEDLEY) {
            bank.presets.push(medley_preset());
        }
        bank
    }

    pub fn save(&self) {
        if let Some(p) = Self::path() {
            let _ = std::fs::write(p, self.serialize());
        }
    }

    pub fn current(&self) -> Option<&Preset> {
        self.selected.and_then(|i| self.presets.get(i))
    }

    /// The next (`d` = 1) or previous (-1) preset, wrapping; none if empty.
    pub fn cycle(&mut self, d: i32) -> Option<usize> {
        let n = self.presets.len() as i32;
        if n == 0 {
            return None;
        }
        let next = match self.selected {
            Some(i) => (i as i32 + d).rem_euclid(n),
            None if d > 0 => 0,
            None => n - 1,
        };
        self.selected = Some(next as usize);
        self.selected
    }

    /// A rhythm template was renamed: the presets naming it follow.
    pub fn rename_template(&mut self, old: &str, new: &str) -> bool {
        let mut any = false;
        for p in &mut self.presets {
            if p.template == old {
                p.template = new.to_owned();
                any = true;
            }
            if p.variation.as_deref() == Some(old) {
                p.variation = Some(new.to_owned());
                any = true;
            }
        }
        any
    }

    /// A chord set was renamed: the presets naming it follow.
    pub fn rename_set(&mut self, old: &str, new: &str) -> bool {
        let mut any = false;
        for p in &mut self.presets {
            if p.chords.as_deref() == Some(old) {
                p.chords = Some(new.to_owned());
                any = true;
            }
        }
        any
    }

    pub fn serialize(&self) -> String {
        let clean = |s: &str| s.replace(['\n', '\r'], " ").trim().to_owned();
        let sel = self.selected.map_or("none".to_string(), |i| i.to_string());
        let mut s = format!("{HEADER}\n{FACTORY_VERSION}\n# chords = a chord set's name (empty: the scale's chords); touch = hardness pluck point\nselected={sel}\n");
        for p in &self.presets {
            s += &format!(
                "\n[preset]\nname={}\nchords={}\ntemplate={}\nvariation={}\nbpm={}\ntrigger={}\nchange={}\ntouch={:.2} {:.2}\nkey={}\nseventh={}\ncapo={}\n",
                clean(&p.name),
                p.chords.as_deref().map(clean).unwrap_or_default(),
                clean(&p.template),
                p.variation.as_deref().map(clean).unwrap_or_default(),
                p.bpm,
                p.trigger.key(),
                p.change.key(),
                p.hardness,
                p.pluck,
                key_text(&p.scale),
                p.seventh as u8,
                p.capo
            );
        }
        s
    }

    /// Never fails: unreadable lines are skipped.
    pub fn parse(text: &str) -> Self {
        let mut bank = Self { presets: Vec::new(), selected: None };
        let mut sel: Option<usize> = None;
        let mut cur: Option<Preset> = None;
        let opt = |v: &str| (!v.is_empty()).then(|| v.to_owned());
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('#') || line.is_empty() {
                continue;
            }
            if line == "[preset]" {
                bank.presets.extend(cur.take());
                cur = Some(Preset::blank());
                continue;
            }
            let Some((k, v)) = line.split_once('=') else { continue };
            let v = v.trim();
            let Some(p) = &mut cur else {
                if k.trim() == "selected" {
                    sel = v.parse().ok();
                }
                continue;
            };
            match k.trim() {
                "name" => p.name = v.to_owned(),
                "chords" => p.chords = opt(v),
                "template" => p.template = v.to_owned(),
                "variation" => p.variation = opt(v),
                "bpm" => p.bpm = v.parse::<f32>().map_or(90.0, |b| b.round().clamp(MIN_BPM, MAX_BPM)),
                "trigger" => p.trigger = Trigger::from_key(v).unwrap_or_default(),
                "change" => p.change = ChangeAt::from_key(v).unwrap_or_default(),
                "touch" => {
                    let mut it = v.split_whitespace().filter_map(|x| x.parse::<f32>().ok());
                    if let Some(h) = it.next() {
                        p.hardness = Preset::round_touch(h.clamp(0.0, 1.0));
                    }
                    if let Some(b) = it.next() {
                        p.pluck = Preset::round_touch(b.clamp(0.03, 0.45));
                    }
                }
                "key" => p.scale = parse_key(v).unwrap_or(p.scale),
                "seventh" => p.seventh = v == "1",
                "capo" => p.capo = v.parse::<i32>().unwrap_or(0).clamp(0, MAX_CAPO),
                _ => {}
            }
        }
        bank.presets.extend(cur.take());
        for (i, p) in bank.presets.iter_mut().enumerate() {
            if p.name.is_empty() {
                p.name = format!("#{}", i + 1);
            }
        }
        bank.selected = sel.filter(|i| *i < bank.presets.len());
        bank
    }
}

#[cfg(test)]
mod tests {
    use super::super::chordset::default_sets;
    use super::super::rhythm::default_templates;
    use super::*;

    #[test]
    fn factory_presets_name_factory_sets_and_templates() {
        for lang in [Lang::Ko, Lang::En] {
            let sets = default_sets(lang);
            let templates = default_templates(lang);
            let has_template = |n: &str| templates.iter().any(|t| t.name == n);
            for p in default_presets(lang) {
                let set = p.chords.as_deref().unwrap();
                assert!(sets.iter().any(|s| s.name == set), "{}: set {set}", p.name);
                assert!(has_template(&p.template), "{}: {}", p.name, p.template);
                assert!(has_template(p.variation.as_deref().unwrap()), "{}: variation", p.name);
            }
        }
    }

    #[test]
    fn upgrading_preserves_the_selected_preset_and_respects_renames() {
        let mut bank = PresetBank::from_saved("selected=0\n[preset]\nname=mine\nbpm=108");
        assert_eq!(bank.current().unwrap().name, "mine");
        assert_eq!(bank.presets[1], medley_preset());
        bank.presets[1].name = "renamed".into();
        assert_eq!(PresetBank::from_saved(&bank.serialize()), bank);
    }

    #[test]
    fn presets_survive_a_save() {
        let mut bank = PresetBank::defaults(Lang::Ko);
        bank.selected = Some(2);
        bank.presets[0].chords = None;
        bank.presets[0].variation = None;
        bank.presets[1].seventh = true;
        bank.presets[1].capo = 3;
        bank.presets[1].name = "곡\n이름".into();
        let back = PresetBank::parse(&bank.serialize());
        bank.presets[1].name = "곡 이름".into();
        assert_eq!(back, bank);
        assert_eq!(back.presets[2].scale, Scale { root: 9, kind: 1 }, "A Natural Minor");
    }

    #[test]
    fn broken_lines_get_safe_values() {
        let text = "selected=9\n[preset]\nbpm=999\ntouch=7 x\nkey=H Major\ncapo=40\ntrigger=?\n[preset]\nname=b\ntouch=0.5 0.01\n";
        let bank = PresetBank::parse(text);
        assert_eq!(bank.presets.len(), 2);
        assert_eq!(bank.selected, None);
        let p = &bank.presets[0];
        assert_eq!(p.name, "#1");
        assert_eq!((p.bpm, p.hardness, p.capo, p.trigger), (MAX_BPM, 1.0, MAX_CAPO, Trigger::Continuous));
        assert_eq!(p.scale, Scale { root: 0, kind: 0 });
        assert_eq!((bank.presets[1].hardness, bank.presets[1].pluck), (0.5, 0.03));
    }

    #[test]
    fn presets_follow_renames_and_cycle() {
        let mut bank = PresetBank::defaults(Lang::En);
        assert!(bank.rename_template("Folk strum", "Folk"));
        assert!(bank.rename_template("Travis picking", "Travis"));
        assert_eq!(bank.presets[0].template, "Folk");
        assert_eq!(bank.presets[2].variation.as_deref(), Some("Travis"));
        assert!(bank.rename_set("Folk D", "My D"));
        assert_eq!(bank.presets[1].chords.as_deref(), Some("My D"));
        assert!(!bank.rename_set("Folk D", "x"));
        // cycling wraps both ways, starting from either end
        assert_eq!(bank.cycle(-1), Some(bank.presets.len() - 1));
        assert_eq!(bank.cycle(1), Some(0));
        bank.selected = None;
        assert_eq!(bank.cycle(1), Some(0));
        assert_eq!(PresetBank { presets: vec![], selected: None }.cycle(1), None);
    }

    #[test]
    fn same_settings_ignores_the_name() {
        let a = default_presets(Lang::En).remove(0);
        let mut b = a.clone();
        b.name = "other".into();
        assert!(a.same_settings(&b));
        b.bpm += 1.0;
        assert!(!a.same_settings(&b));
    }
}
