//! Guitar chord shapes for any chord of any scale, like a guitarist would
//! choose them: open chords where possible (C = x32010, G = 320003),
//! barre chords otherwise (F = 133211, Bm = x24432).
//!
//! A shape is searched over all 4-fret windows of the neck. It must
//! * contain only chord tones and all of them (a 7th chord may drop its 5th),
//! * have the root in the bass and at least four sounding strings,
//! * be playable with four fingers, counting a barre on the lowest fret as one.
//!
//! The cheapest shape wins: low position, open strings, few muted strings,
//! small stretch, no barre if it can be avoided.

use super::engine::STRINGS;
use super::string::GUITAR_STRINGS;
use crate::music::Scale;

/// Fret per string, low E first; `None` = muted ("x").
pub type Shape = [Option<u8>; STRINGS];

/// Highest fret a finger key may reach.
pub const MAX_FRET: u8 = 19;

fn open(i: usize, capo: i32) -> i32 {
    GUITAR_STRINGS[i].open_midi + capo
}

/// Best shape for the pitch classes `pcs` (root first) with a capo.
/// Frets are counted from the capo.
pub fn voice(pcs: &[i32], capo: i32) -> Option<Shape> {
    let root = *pcs.first()?;
    let pcs: Vec<i32> = pcs.iter().map(|p| p.rem_euclid(12)).collect();
    let required: Vec<i32> = if pcs.len() >= 4 { vec![pcs[0], pcs[1], pcs[3]] } else { pcs.clone() };
    let mut best: Option<(f32, Shape)> = None;
    for p in 1u8..=10 {
        // per string: mute, open, or a fret in the window that is a chord tone
        let opts: Vec<Vec<Option<u8>>> = (0..STRINGS)
            .map(|i| {
                let mut v = vec![None];
                let o = open(i, capo);
                if pcs.contains(&o.rem_euclid(12)) {
                    v.push(Some(0));
                }
                for f in p..p + 4 {
                    if pcs.contains(&(o + f as i32).rem_euclid(12)) {
                        v.push(Some(f));
                    }
                }
                v
            })
            .collect();
        let mut shape: Shape = [None; STRINGS];
        search(0, &opts, &mut shape, &mut |s| {
            if let Some(c) = cost(s, root.rem_euclid(12), &required, capo) {
                if best.as_ref().is_none_or(|b| c < b.0 - 1e-6) {
                    best = Some((c, *s));
                }
            }
        });
    }
    best.map(|b| b.1)
}

fn search(i: usize, opts: &[Vec<Option<u8>>], shape: &mut Shape, f: &mut impl FnMut(&Shape)) {
    if i == STRINGS {
        f(shape);
        return;
    }
    for o in &opts[i] {
        shape[i] = *o;
        search(i + 1, opts, shape, f);
    }
}

/// Cost of a shape, or None when it is not a valid voicing.
fn cost(s: &Shape, root: i32, required: &[i32], capo: i32) -> Option<f32> {
    let sounding: Vec<(usize, u8)> = s.iter().enumerate().filter_map(|(i, f)| f.map(|f| (i, f))).collect();
    if sounding.len() < 4 {
        return None;
    }
    let pc = |(i, f): (usize, u8)| (open(i, capo) + f as i32).rem_euclid(12);
    if pc(sounding[0]) != root {
        return None;
    }
    if !required.iter().all(|r| sounding.iter().any(|&n| pc(n) == *r)) {
        return None;
    }
    let fretted: Vec<(usize, u8)> = sounding.iter().copied().filter(|n| n.1 > 0).collect();
    let (lo, hi) = fretted.iter().fold((u8::MAX, 0u8), |(lo, hi), n| (lo.min(n.1), hi.max(n.1)));
    let mut barre = false;
    if fretted.len() > 4 {
        // index finger across the lowest fret, from its lowest string up
        let first = fretted.iter().find(|n| n.1 == lo).unwrap().0;
        let covered = s[first..].iter().all(|f| f.is_some_and(|f| f >= lo));
        let fingers = fretted.iter().filter(|n| n.1 > lo).count() + 1;
        if !covered || fingers > 4 {
            return None;
        }
        barre = true;
    }
    // muted strings: below the bass is easy, at the top is harder, in between hardest
    let first = sounding[0].0;
    let last = sounding[sounding.len() - 1].0;
    let low_mutes = first as f32;
    let high_mutes = (STRINGS - 1 - last) as f32;
    let inner_mutes = (last - first + 1 - sounding.len()) as f32;
    let opens = sounding.len() - fretted.len();
    let position = if fretted.is_empty() { 0.0 } else { lo as f32 };
    let span = if fretted.is_empty() { 0.0 } else { (hi - lo) as f32 };
    Some(
        position + 1.5 * low_mutes + 2.0 * high_mutes + 3.0 * inner_mutes - 0.3 * opens as f32
            + 0.4 * span
            + 1.0 * (span - 2.0).max(0.0)
            + if barre { 1.5 } else { 0.0 },
    )
}

/// "x32010" style; frets above 9 are written in parentheses.
pub fn shape_string(s: &Shape) -> String {
    s.iter()
        .map(|f| match f {
            None => "x".to_string(),
            Some(f) if *f > 9 => format!("({f})"),
            Some(f) => f.to_string(),
        })
        .collect()
}

/// Fret (from the capo) of the `step`-th scale note above string `i`'s open pitch.
pub fn scale_fret(scale: &Scale, string: usize, step: u32, capo: i32) -> u8 {
    let o = open(string, capo);
    ((scale.step_above(o, step) - o) as u8).min(MAX_FRET)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape_of(root: i32, kind: usize, degree: usize, seventh: bool) -> String {
        let s = Scale { root, kind };
        shape_string(&voice(&s.chord(degree, seventh), 0).expect("no voicing"))
    }

    #[test]
    fn open_chords_in_c_major() {
        // C major: I C, ii Dm, iii Em, IV F, V G, vi Am
        assert_eq!(shape_of(0, 0, 0, false), "x32010");
        assert_eq!(shape_of(0, 0, 1, false), "xx0231");
        assert_eq!(shape_of(0, 0, 2, false), "022000");
        assert_eq!(shape_of(0, 0, 3, false), "133211");
        assert_eq!(shape_of(0, 0, 4, false), "320003");
        assert_eq!(shape_of(0, 0, 5, false), "x02210");
        assert_eq!(shape_of(0, 0, 4, true), "320001"); // G7
    }

    #[test]
    fn open_chords_in_g_and_e() {
        assert_eq!(shape_of(7, 0, 4, false), "xx0232"); // D in G major
        assert_eq!(shape_of(4, 0, 0, false), "022100"); // E
        assert_eq!(shape_of(4, 0, 3, false), "x02220"); // A in E major
        assert_eq!(shape_of(4, 0, 4, true), "x21202"); // B7
        // Bm in D major: the barre or the open voicing (both standard)
        assert!(["x24432", "x20402"].contains(&shape_of(2, 0, 5, false).as_str()));
        assert!(["355333", "310033"].contains(&shape_of(5, 0, 1, false).as_str())); // Gm in F major
    }

    #[test]
    fn every_diatonic_chord_in_every_key_is_playable() {
        for root in 0..12 {
            for kind in 0..9 {
                let s = Scale { root, kind };
                for degree in 0..7 {
                    for seventh in [false, true] {
                        let pcs = s.chord(degree, seventh);
                        let shape = voice(&pcs, 0).unwrap_or_else(|| panic!("{} {degree} {seventh}", s.name()));
                        let frets: Vec<u8> = shape.iter().flatten().copied().filter(|f| *f > 0).collect();
                        if let (Some(lo), Some(hi)) = (frets.iter().min(), frets.iter().max()) {
                            assert!(hi - lo <= 3, "{} {degree}: {}", s.name(), shape_string(&shape));
                        }
                        // bass note is the root
                        let (i, f) = shape.iter().enumerate().find_map(|(i, f)| f.map(|f| (i, f))).unwrap();
                        assert_eq!((open(i, 0) + f as i32).rem_euclid(12), pcs[0]);
                    }
                }
            }
        }
    }

    #[test]
    fn capo_moves_the_shapes() {
        // D major chord with capo 2 is played as a C shape
        assert_eq!(shape_string(&voice(&[2, 6, 9], 2).unwrap()), "x32010");
    }

    #[test]
    fn scale_frets_follow_the_scale() {
        let s = Scale { root: 0, kind: 0 }; // C major on the A string: B C D E F
        assert_eq!(scale_fret(&s, 1, 1, 0), 2);
        assert_eq!(scale_fret(&s, 1, 2, 0), 3);
        assert_eq!(scale_fret(&s, 1, 7, 0), 12);
    }
}
