//! Scales, chords and the left-hand mapping (keys -> stopped pitches).

pub fn midi_to_hz(m: f32) -> f32 {
    440.0 * 2f32.powf((m - 69.0) / 12.0)
}

pub const NOTE_NAMES: [&str; 12] = ["C", "C#", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B"];

pub struct ScaleKind {
    pub name: &'static str,
    pub intervals: &'static [i32],
    /// Seven-note scale used to build chords when the melody scale has
    /// fewer/more than seven notes (pentatonics, blues, chromatic).
    pub harmony: &'static [i32],
}

const MAJOR: &[i32] = &[0, 2, 4, 5, 7, 9, 11];
const NAT_MINOR: &[i32] = &[0, 2, 3, 5, 7, 8, 10];
const HARM_MINOR: &[i32] = &[0, 2, 3, 5, 7, 8, 11];
const MEL_MINOR: &[i32] = &[0, 2, 3, 5, 7, 9, 11];
const DORIAN: &[i32] = &[0, 2, 3, 5, 7, 9, 10];
const PHRYGIAN: &[i32] = &[0, 1, 3, 5, 7, 8, 10];
const LYDIAN: &[i32] = &[0, 2, 4, 6, 7, 9, 11];
const MIXOLYDIAN: &[i32] = &[0, 2, 4, 5, 7, 9, 10];
const HUNGARIAN_MINOR: &[i32] = &[0, 2, 3, 6, 7, 8, 11];

pub const SCALES: &[ScaleKind] = &[
    ScaleKind { name: "Major", intervals: MAJOR, harmony: MAJOR },
    ScaleKind { name: "Natural Minor", intervals: NAT_MINOR, harmony: NAT_MINOR },
    ScaleKind { name: "Harmonic Minor", intervals: HARM_MINOR, harmony: HARM_MINOR },
    ScaleKind { name: "Melodic Minor", intervals: MEL_MINOR, harmony: MEL_MINOR },
    ScaleKind { name: "Dorian", intervals: DORIAN, harmony: DORIAN },
    ScaleKind { name: "Phrygian", intervals: PHRYGIAN, harmony: PHRYGIAN },
    ScaleKind { name: "Lydian", intervals: LYDIAN, harmony: LYDIAN },
    ScaleKind { name: "Mixolydian", intervals: MIXOLYDIAN, harmony: MIXOLYDIAN },
    ScaleKind { name: "Hungarian Minor", intervals: HUNGARIAN_MINOR, harmony: HUNGARIAN_MINOR },
    ScaleKind { name: "Major Pentatonic", intervals: &[0, 2, 4, 7, 9], harmony: MAJOR },
    ScaleKind { name: "Minor Pentatonic", intervals: &[0, 3, 5, 7, 10], harmony: NAT_MINOR },
    ScaleKind { name: "Blues", intervals: &[0, 3, 5, 6, 7, 10], harmony: NAT_MINOR },
    ScaleKind { name: "Chromatic", intervals: &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11], harmony: MAJOR },
];

pub fn note_name(midi: i32) -> String {
    format!("{}{}", NOTE_NAMES[midi.rem_euclid(12) as usize], midi.div_euclid(12) - 1)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scale {
    pub root: i32,
    pub kind: usize,
}

impl Scale {
    pub fn kind(&self) -> &'static ScaleKind {
        &SCALES[self.kind]
    }

    pub fn name(&self) -> String {
        format!("{} {}", NOTE_NAMES[self.root as usize], self.kind().name)
    }

    pub fn len(&self) -> usize {
        self.kind().intervals.len()
    }

    pub fn contains(&self, midi: i32) -> bool {
        let pc = (midi - self.root).rem_euclid(12);
        self.kind().intervals.contains(&pc)
    }

    pub fn is_root(&self, midi: i32) -> bool {
        (midi - self.root).rem_euclid(12) == 0
    }

    /// Pitch of the `step`-th scale note strictly above `open` (step 0 = open string).
    pub fn step_above(&self, open: i32, step: u32) -> i32 {
        let mut m = open;
        let mut n = 0;
        while n < step {
            m += 1;
            if self.contains(m) {
                n += 1;
            }
        }
        m
    }

    /// Pitch classes of the chord built on scale degree `degree` (0-based).
    pub fn chord(&self, degree: usize, seventh: bool) -> Vec<i32> {
        let h = self.kind().harmony;
        let n = h.len();
        let count = if seventh { 4 } else { 3 };
        (0..count)
            .map(|k| {
                let idx = degree + 2 * k;
                (self.root + h[idx % n] + 12 * (idx / n) as i32).rem_euclid(12)
            })
            .collect()
    }

    /// e.g. "V7  E7" or "ii  F#m".
    pub fn chord_name(&self, degree: usize, seventh: bool) -> String {
        let pcs = self.chord(degree, seventh);
        let iv = |k: usize| (pcs[k] - pcs[0]).rem_euclid(12);
        let (third, fifth) = (iv(1), iv(2));
        let triad = match (third, fifth) {
            (4, 7) => "",
            (3, 7) => "m",
            (3, 6) => "dim",
            (4, 8) => "aug",
            (5, 7) => "sus4",
            (2, 7) => "sus2",
            _ => "?",
        };
        let quality = if seventh {
            match (triad, iv(3)) {
                ("", 11) => "maj7".to_string(),
                ("", 10) => "7".to_string(),
                ("m", 10) => "m7".to_string(),
                ("m", 11) => "mMaj7".to_string(),
                ("dim", 10) => "m7b5".to_string(),
                ("dim", 9) => "dim7".to_string(),
                ("aug", 11) => "+maj7".to_string(),
                ("aug", 10) => "+7".to_string(),
                (t, s) => format!("{t}({s})"),
            }
        } else {
            triad.to_string()
        };
        const ROMAN: [&str; 7] = ["I", "II", "III", "IV", "V", "VI", "VII"];
        let mut roman = ROMAN[degree % 7].to_string();
        if third == 3 {
            roman = roman.to_lowercase();
        }
        if triad == "dim" {
            roman.push('o');
        } else if triad == "aug" {
            roman.push('+');
        }
        if seventh {
            roman.push('7');
        }
        format!("{roman}  {}{quality}", NOTE_NAMES[pcs[0] as usize])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn g_major_steps_on_a_string() {
        let s = Scale { root: 7, kind: 0 }; // G major
        // A string: A(69) B C D E F# G A
        assert_eq!(s.step_above(69, 0), 69);
        assert_eq!(s.step_above(69, 1), 71);
        assert_eq!(s.step_above(69, 2), 72);
        assert_eq!(s.step_above(69, 5), 78); // F#
        assert_eq!(s.step_above(69, 7), 81); // octave
    }

    #[test]
    fn diatonic_chords_in_c_major() {
        let s = Scale { root: 0, kind: 0 };
        assert_eq!(s.chord(0, false), vec![0, 4, 7]);
        assert_eq!(s.chord(4, true), vec![7, 11, 2, 5]);
        assert_eq!(s.chord_name(4, true), "V7  G7");
        assert_eq!(s.chord_name(1, false), "ii  Dm");
        assert_eq!(s.chord_name(6, false), "viio  Bdim");
    }

    #[test]
    fn pentatonic_borrows_major_harmony() {
        let s = Scale { root: 2, kind: 9 }; // D major pentatonic
        assert_eq!(s.chord_name(4, false), "V  A");
    }
}
