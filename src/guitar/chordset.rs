//! Chord sets: the player's own chords on the number keys.
//!
//! The left hand normally plays the diatonic chords of the scale (keys 1-7,
//! voiced by [`super::chords::voice`]). A chord set replaces them with up to
//! eight chosen voicings - "G Cadd9 D Em" as a guitarist would finger them,
//! muted strings included - each with an optional rhythm template that the
//! auto-rhythm switches to when the chord is played.
//!
//! A slot may also name a variation template: the one the variation key
//! (Shift) plays with that chord instead of the rhythm bank's.
//!
//! Shapes are written "x32010" (low E first, frets above 9 in parentheses,
//! as [`super::chords::shape_string`] prints them) and counted from the capo.
//! The sets are saved next to the executable in `chords_guitar.cfg`.

use std::path::PathBuf;

use super::chords::{MAX_FRET, Shape};
use super::engine::STRINGS;
use super::rhythm::{DOUBLE, FACTORY_VERSION, MEDLEY, PINCH, WALK};
use super::string::GUITAR_STRINGS;
use crate::i18n::Lang;
use crate::music::NOTE_NAMES;

/// Most chords in one set (the number keys 1-8).
pub const MAX_SLOTS: usize = 8;

/// One chord of a set.
#[derive(Clone, Debug, PartialEq)]
pub struct ChordSlot {
    /// What the player calls it ("Cadd9"); shown on the slot strip.
    pub name: String,
    pub shape: Shape,
    /// Rhythm template (by name) the auto-rhythm switches to with this
    /// chord; `None` keeps the one playing.
    pub template: Option<String>,
    /// Template the variation key (Shift) plays with this chord; `None`
    /// uses the rhythm bank's variation.
    pub variation: Option<String>,
}

impl ChordSlot {
    /// A slot named after its shape.
    pub fn new(shape: Shape) -> Self {
        Self { name: guess_name(&shape), shape, template: None, variation: None }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChordSet {
    pub name: String,
    pub slots: Vec<ChordSlot>,
}

/// Parse "x32010", "X 3 2 0 1 0", "3-2-0-0-0-3" or "x(10)(12)(12)(11)x".
/// `None` unless it gives exactly one fret or mute per string.
pub fn parse_shape(text: &str) -> Option<Shape> {
    let text = text.trim();
    let mut frets: Vec<Option<u8>> = Vec::new();
    let fret = |s: &str| -> Option<Option<u8>> {
        match s {
            "x" | "X" => Some(None),
            _ => s.parse::<u8>().ok().filter(|f| *f <= MAX_FRET).map(Some),
        }
    };
    if text.contains([' ', ',', '-', '\t']) {
        for tok in text.split([' ', ',', '-', '\t']).filter(|t| !t.is_empty()) {
            frets.push(fret(tok.trim_matches(['(', ')']))?);
        }
    } else {
        let mut chars = text.chars();
        while let Some(c) = chars.next() {
            if c == '(' {
                let inner: String = chars.by_ref().take_while(|c| *c != ')').collect();
                frets.push(fret(&inner)?);
            } else {
                frets.push(fret(c.encode_utf8(&mut [0; 4]))?);
            }
        }
    }
    (frets.len() == STRINGS).then(|| std::array::from_fn(|i| frets[i]))
}

/// Chord qualities by their intervals above the root, most common first.
const QUALITIES: &[(&str, &[i32])] = &[
    ("", &[0, 4, 7]),
    ("m", &[0, 3, 7]),
    ("7", &[0, 4, 7, 10]),
    ("m7", &[0, 3, 7, 10]),
    ("maj7", &[0, 4, 7, 11]),
    ("sus4", &[0, 5, 7]),
    ("sus2", &[0, 2, 7]),
    ("add9", &[0, 2, 4, 7]),
    ("madd9", &[0, 2, 3, 7]),
    ("add4", &[0, 4, 5, 7]),
    ("madd4", &[0, 3, 5, 7]),
    ("6", &[0, 4, 7, 9]),
    ("m6", &[0, 3, 7, 9]),
    ("7sus4", &[0, 5, 7, 10]),
    ("9", &[0, 2, 4, 7, 10]),
    ("maj9", &[0, 2, 4, 7, 11]),
    ("m9", &[0, 2, 3, 7, 10]),
    ("6/9", &[0, 2, 4, 7, 9]),
    ("dim", &[0, 3, 6]),
    ("m7b5", &[0, 3, 6, 10]),
    ("dim7", &[0, 3, 6, 9]),
    ("aug", &[0, 4, 8]),
    ("mMaj7", &[0, 3, 7, 11]),
    ("5", &[0, 7]),
];

/// The chord a shape plays (without a capo), e.g. "Cadd9", "D/F#", "Am7";
/// the bass note is preferred as the root, then the shape may leave out
/// the fifth. "?" when nothing fits, "-" when every string is muted.
pub fn guess_name(shape: &Shape) -> String {
    let notes: Vec<i32> = (0..STRINGS).filter_map(|i| shape[i].map(|f| GUITAR_STRINGS[i].open_midi + f as i32)).collect();
    let Some(&bass) = notes.first() else { return "-".into() };
    let bass = bass.rem_euclid(12);
    let mut pcs: Vec<i32> = notes.iter().map(|n| n.rem_euclid(12)).collect();
    pcs.sort();
    pcs.dedup();
    // roots to try: the bass first, then the others
    let roots: Vec<i32> = std::iter::once(bass).chain(pcs.iter().copied().filter(|p| *p != bass)).collect();
    let fits = |root: i32, ivs: &[i32], drop_fifth: bool| {
        let mut want: Vec<i32> = ivs.iter().copied().filter(|i| !(drop_fifth && *i == 7)).collect();
        want.sort();
        let mut have: Vec<i32> = pcs.iter().map(|p| (p - root).rem_euclid(12)).collect();
        have.sort();
        have == want
    };
    for drop_fifth in [false, true] {
        for &root in &roots {
            for (q, ivs) in QUALITIES {
                // a bare root and third or root alone isn't worth naming without the fifth
                if drop_fifth && (ivs.len() < 4 || !ivs.contains(&7)) {
                    continue;
                }
                if fits(root, ivs, drop_fifth) {
                    let mut name = format!("{}{q}", NOTE_NAMES[root as usize]);
                    if root != bass {
                        name += &format!("/{}", NOTE_NAMES[bass as usize]);
                    }
                    return name;
                }
            }
        }
    }
    if pcs.len() == 1 {
        return NOTE_NAMES[bass as usize].to_string();
    }
    "?".into()
}

/// Where a dragged slot lands when dropped in gap `gap` (0 = before the
/// first slot, `n` = after the last).
pub fn drop_target(from: usize, gap: usize) -> usize {
    if gap > from { gap - 1 } else { gap }
}

/// Where slot `i` is after the slot at `from` moved to `to` (the others
/// close up behind it and make room in front of it).
pub fn moved_index(i: usize, from: usize, to: usize) -> usize {
    if i == from {
        to
    } else if from < i && i <= to {
        i - 1
    } else if to <= i && i < from {
        i + 1
    } else {
        i
    }
}

impl ChordSet {
    /// Move the slot at `from` to `to`; false if either is out of range.
    pub fn move_slot(&mut self, from: usize, to: usize) -> bool {
        if from >= self.slots.len() || to >= self.slots.len() || from == to {
            return false;
        }
        let s = self.slots.remove(from);
        self.slots.insert(to, s);
        true
    }
}

fn set(name: &str, slots: &[(&str, &str)]) -> ChordSet {
    ChordSet {
        name: name.to_owned(),
        slots: slots
            .iter()
            .map(|(n, s)| ChordSlot { name: (*n).to_owned(), shape: parse_shape(s).expect(s), template: None, variation: None })
            .collect(),
    }
}

fn medley_set() -> ChordSet {
    // Video labels and voicings. Slot 5 triggers the walk; 6..8 are
    // also playable by hand. Only Am and F need the alternate picking.
    let mut s = set(MEDLEY, &[
        ("Am", "x02210"), ("Em", "022000"), ("F", "133211"), ("G", "3x0000"),
        ("C/E", "xx2010"), ("C/D", "xx0010"), ("C", "x3x010"), ("C/B", "x2x010"),
    ]);
    for (i, slot) in s.slots.iter_mut().enumerate() {
        slot.template = Some(if i == 4 { WALK } else { PINCH }.into());
        if matches!(i, 0 | 2) {
            slot.variation = Some(DOUBLE.into());
        }
    }
    s
}

/// The sets a new install starts with.
pub fn default_sets(lang: Lang) -> Vec<ChordSet> {
    let ko = lang == Lang::Ko;
    let n = |k: &'static str, e: &'static str| if ko { k } else { e };
    vec![
        set(
            n("팝 G", "Pop G"),
            &[
                ("G", "320003"),
                ("Cadd9", "x32033"),
                ("D", "xx0232"),
                ("Em", "022000"),
                ("Dsus4", "xx0233"),
                ("C", "x32010"),
                ("Am7", "x02010"),
                ("D/F#", "200232"),
            ],
        ),
        set(
            n("포크 D", "Folk D"),
            &[
                ("D", "xx0232"),
                ("G", "320003"),
                ("A", "x02220"),
                ("Bm", "x24432"),
                ("Em", "022000"),
                ("Dsus2", "xx0230"),
                ("Asus4", "x02230"),
                ("A7", "x02020"),
            ],
        ),
        set(
            n("발라드 Am", "Ballad Am"),
            &[
                ("Am", "x02210"),
                ("Fmaj7", "xx3210"),
                ("C", "x32010"),
                ("G", "320003"),
                ("Dm", "xx0231"),
                ("E", "022100"),
                ("Am7", "x02010"),
                ("Esus4", "022200"),
            ],
        ),
        medley_set(),
    ]
}

/// All chord sets and which one plays.
#[derive(Clone, Debug, PartialEq)]
pub struct ChordBank {
    pub sets: Vec<ChordSet>,
    /// `None` = the scale's diatonic chords (the automatic set).
    pub selected: Option<usize>,
}

const HEADER: &str = "# Smallest Guitar chord sets (edit in the app: F9)";

impl ChordBank {
    pub fn defaults(lang: Lang) -> Self {
        Self { sets: default_sets(lang), selected: None }
    }

    fn path() -> Option<PathBuf> {
        std::env::current_exe().ok().map(|p| p.with_file_name("chords_guitar.cfg"))
    }

    /// The saved sets, or the defaults when there is no file yet.
    pub fn load(lang: Lang) -> Self {
        Self::path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map(|t| Self::from_saved(&t))
            .unwrap_or_else(|| Self::defaults(lang))
    }

    fn from_saved(text: &str) -> Self {
        let mut bank = Self::parse(text);
        if !text.lines().any(|line| line.trim() == FACTORY_VERSION) && bank.index_of(MEDLEY).is_none() {
            bank.sets.push(medley_set());
        }
        bank
    }

    pub fn save(&self) {
        if let Some(p) = Self::path() {
            let _ = std::fs::write(p, self.serialize());
        }
    }

    /// The playing set; `None` while the diatonic chords play.
    pub fn current(&self) -> Option<&ChordSet> {
        self.selected.and_then(|i| self.sets.get(i))
    }

    pub fn current_mut(&mut self) -> Option<&mut ChordSet> {
        self.selected.and_then(|i| self.sets.get_mut(i))
    }

    /// Step through the automatic set and the player's sets (`d` = ±1).
    pub fn cycle(&mut self, d: i32) {
        let n = self.sets.len() as i32 + 1; // 0 = automatic
        let at = self.selected.map_or(0, |i| i as i32 + 1);
        let next = (at + d).rem_euclid(n);
        self.selected = (next > 0).then(|| next as usize - 1);
    }

    /// A rhythm template was renamed: the chords that ask for it (as
    /// their rhythm or their variation) follow. True if any did.
    pub fn rename_template(&mut self, old: &str, new: &str) -> bool {
        let mut any = false;
        for slot in self.sets.iter_mut().flat_map(|s| s.slots.iter_mut()) {
            for t in [&mut slot.template, &mut slot.variation] {
                if t.as_deref() == Some(old) {
                    *t = Some(new.to_owned());
                    any = true;
                }
            }
        }
        any
    }

    /// The set called `name`.
    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.sets.iter().position(|s| s.name == name)
    }

    pub fn serialize(&self) -> String {
        let clean = |s: &str| s.replace(['\n', '\r', '|'], " ").trim().to_owned();
        let sel = self.selected.map_or("auto".to_string(), |i| i.to_string());
        let mut s = format!("{HEADER}\n{FACTORY_VERSION}\n# slot = name | shape (low E first, x = muted, (10) above 9) | rhythm template | variation (Shift)\nselected={sel}\n");
        for set in &self.sets {
            s += &format!("\n[set]\nname={}\n", clean(&set.name));
            for slot in &set.slots {
                let opt = |t: &Option<String>| t.as_deref().map(clean).unwrap_or_default();
                s += &format!("slot={} | {} | {}", clean(&slot.name), super::chords::shape_string(&slot.shape), opt(&slot.template));
                if slot.variation.is_some() {
                    s += &format!(" | {}", opt(&slot.variation));
                }
                s.push('\n');
            }
        }
        s
    }

    /// Never fails: unreadable lines are skipped.
    pub fn parse(text: &str) -> Self {
        let mut bank = Self { sets: Vec::new(), selected: None };
        let mut sel: Option<usize> = None;
        let mut cur: Option<ChordSet> = None;
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('#') || line.is_empty() {
                continue;
            }
            if line == "[set]" {
                bank.sets.extend(cur.take());
                cur = Some(ChordSet { name: String::new(), slots: Vec::new() });
                continue;
            }
            let Some((k, v)) = line.split_once('=') else { continue };
            let v = v.trim();
            match (&mut cur, k.trim()) {
                (None, "selected") => sel = v.parse().ok(),
                (Some(c), "name") => c.name = v.to_owned(),
                (Some(c), "slot") if c.slots.len() < MAX_SLOTS => {
                    let mut parts = v.split('|').map(str::trim);
                    let name = parts.next().unwrap_or("");
                    let Some(shape) = parts.next().and_then(parse_shape) else { continue };
                    let mut opt = || parts.next().filter(|t| !t.is_empty()).map(str::to_owned);
                    let (template, variation) = (opt(), opt());
                    let name = if name.is_empty() { guess_name(&shape) } else { name.to_owned() };
                    c.slots.push(ChordSlot { name, shape, template, variation });
                }
                _ => {}
            }
        }
        bank.sets.extend(cur.take());
        bank.sets.retain(|s| !s.slots.is_empty());
        for (i, s) in bank.sets.iter_mut().enumerate() {
            if s.name.is_empty() {
                s.name = format!("#{}", i + 1);
            }
        }
        bank.selected = sel.filter(|i| *i < bank.sets.len());
        bank
    }
}

#[cfg(test)]
mod tests {
    use super::super::chords::shape_string;
    use super::*;

    fn name(s: &str) -> String {
        guess_name(&parse_shape(s).unwrap())
    }

    #[test]
    fn shapes_read_back_as_written() {
        for s in ["x32010", "320003", "xx0232", "x(10)(12)(12)(11)x", "(12)(14)(14)(13)(12)(12)"] {
            assert_eq!(shape_string(&parse_shape(s).unwrap()), s);
        }
        assert_eq!(parse_shape("X 3 2 0 1 0"), parse_shape("x32010"));
        assert_eq!(parse_shape("3-2-0-0-0-3"), parse_shape("320003"));
        assert_eq!(parse_shape("x,10,12,12,11,x"), parse_shape("x(10)(12)(12)(11)x"));
        for bad in ["", "x3201", "x320100", "x3201a", "x(30)2010", "x(1"] {
            assert_eq!(parse_shape(bad), None, "{bad}");
        }
    }

    #[test]
    fn shapes_are_named_like_a_guitarist_would() {
        let cases = [
            ("x32010", "C"),
            ("320003", "G"),
            ("xx0232", "D"),
            ("022000", "Em"),
            ("x02210", "Am"),
            ("x32033", "Cadd9"),
            ("xx0233", "Dsus4"),
            ("xx0230", "Dsus2"),
            ("x02010", "Am7"),
            ("320001", "G7"),
            ("xx3210", "Fmaj7"),
            ("200232", "D/F#"),
            ("x20003", "G/B"),
            ("133211", "F"),
            ("x24432", "Bm"),
            ("x21202", "B7"),
            ("022200", "Esus4"),
            ("x02020", "A7"),
            ("x02220", "A"),
            ("355xxx", "G5"),
            ("320013", "Gadd4"),
            ("xxxxxx", "-"),
        ];
        for (s, n) in cases {
            assert_eq!(name(s), n, "{s}");
        }
    }

    #[test]
    fn factory_sets_name_their_chords_as_their_shapes_do() {
        for lang in [Lang::Ko, Lang::En] {
            for set in default_sets(lang) {
                assert!(!set.slots.is_empty() && set.slots.len() <= MAX_SLOTS);
                for slot in &set.slots {
                    // The clip labels the underlying harmonies even when
                    // the open top string adds a sixth, ninth or seventh.
                    let expected = match (set.name.as_str(), slot.name.as_str()) {
                        (MEDLEY, "G") => "G6",
                        (MEDLEY, "C/D") => "Cadd9/D",
                        (MEDLEY, "C/B") => "Cmaj7/B",
                        _ => &slot.name,
                    };
                    assert_eq!(guess_name(&slot.shape), expected, "{}", set.name);
                }
            }
        }
    }

    #[test]
    fn upgrading_preserves_the_selected_set_and_respects_deletion() {
        let mut bank = ChordBank::from_saved("selected=0\n[set]\nname=mine\nslot=G | 320003");
        assert_eq!(bank.current().unwrap().name, "mine");
        assert_eq!(bank.sets.pop().unwrap().name, MEDLEY);
        assert_eq!(ChordBank::from_saved(&bank.serialize()), bank);
    }

    #[test]
    fn the_bank_survives_a_save() {
        let mut bank = ChordBank::defaults(Lang::Ko);
        bank.selected = Some(1);
        bank.sets[0].slots[2].template = Some("트래비스 피킹".into());
        bank.sets[0].slots[3].variation = Some("16비트 팝".into());
        bank.sets[2].slots[0].template = Some("왈츠 3/4".into());
        bank.sets[2].slots[0].variation = Some("왈츠 아르페지오".into());
        bank.sets[1].name = "a | b".into();
        let back = ChordBank::parse(&bank.serialize());
        bank.sets[1].name = "a   b".into();
        assert_eq!(back, bank);
    }

    #[test]
    fn broken_lines_are_skipped() {
        let text = "selected=7\n[set]\nname=x\nslot=C | x3201 |\nslot= | 320003 |\n[set]\nname=empty\n";
        let bank = ChordBank::parse(text);
        assert_eq!(bank.sets.len(), 1);
        assert_eq!(bank.sets[0].slots, vec![ChordSlot::new(parse_shape("320003").unwrap())]);
        assert_eq!(bank.selected, None);
    }

    #[test]
    fn chords_follow_a_renamed_template() {
        let mut bank = ChordBank::defaults(Lang::En);
        bank.sets[0].slots[1].template = Some("Folk strum".into());
        bank.sets[2].slots[0].template = Some("Folk strum".into());
        bank.sets[2].slots[1].template = Some("Waltz 3/4".into());
        bank.sets[1].slots[4].variation = Some("Folk strum".into());
        assert!(bank.rename_template("Folk strum", "Folk"));
        assert_eq!(bank.sets[1].slots[4].variation.as_deref(), Some("Folk"));
        assert_eq!(bank.index_of("Folk D"), Some(1));
        assert_eq!(bank.sets[0].slots[1].template.as_deref(), Some("Folk"));
        assert_eq!(bank.sets[2].slots[0].template.as_deref(), Some("Folk"));
        assert_eq!(bank.sets[2].slots[1].template.as_deref(), Some("Waltz 3/4"));
        assert!(!bank.rename_template("Folk strum", "x"));
    }

    #[test]
    fn a_dragged_chord_lands_in_the_gap_and_the_others_make_room() {
        let mut set = default_sets(Lang::En).remove(0); // G Cadd9 D Em Dsus4 C Am7 D/F#
        let names = |s: &ChordSet| s.slots.iter().map(|s| s.name.clone()).collect::<Vec<_>>().join(" ");
        // drag Em (3) into the gap before Cadd9 (gap 1)
        let to = drop_target(3, 1);
        assert!(set.move_slot(3, to));
        assert_eq!(names(&set), "G Em Cadd9 D Dsus4 C Am7 D/F#");
        // drag G (0) past the end (gap 8)
        assert!(set.move_slot(0, drop_target(0, 8)));
        assert_eq!(names(&set), "Em Cadd9 D Dsus4 C Am7 D/F# G");
        // dropping next to itself changes nothing
        assert_eq!(drop_target(2, 2), 2);
        assert_eq!(drop_target(2, 3), 2);
        assert!(!set.move_slot(2, 2));
        assert!(!set.move_slot(9, 0));
        // the chord playing follows its slot
        for (from, to) in [(3, 1), (0, 7), (5, 2), (6, 6)] {
            let mut order: Vec<usize> = (0..8).collect();
            let v = order.remove(from);
            order.insert(to, v);
            for i in 0..8 {
                assert_eq!(order[moved_index(i, from, to)], i, "{from}->{to}: slot {i}");
            }
        }
    }

    #[test]
    fn cycling_passes_the_automatic_set() {
        let mut bank = ChordBank::defaults(Lang::En);
        let n = bank.sets.len();
        bank.cycle(1);
        assert_eq!(bank.selected, Some(0));
        bank.cycle(-1);
        assert_eq!(bank.selected, None);
        bank.cycle(-1);
        assert_eq!(bank.selected, Some(n - 1));
        bank.cycle(1);
        assert_eq!(bank.selected, None);
    }
}
