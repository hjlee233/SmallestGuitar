//! Turns a score into a guitar performance: which string and fret plays
//! every note, and the timed actions (fret, pluck, damp) the engine plays.
//!
//! Fingering is a Viterbi search over the notes. Each note (or chord) can be
//! played in several places on the neck; the cost of a place is how high
//! up the neck it sits and how wide the hand has to stretch, and the cost of
//! moving between places is the jump of the hand. The cheapest path keeps
//! the hand in one position and uses open strings where they help, the way
//! a guitarist reads a melody in first position.
//!
//! Slurred notes on the same string are played as hammer-ons / pull-offs
//! (the fret changes, the string is not plucked again). A note is damped
//! when its written length ends, unless the next note on that string
//! starts right then.

use std::sync::Arc;

use super::engine::STRINGS;
use super::string::GUITAR_STRINGS;
use crate::score::Score;

/// Highest fret used when reading a score.
pub const MAX_FRET: u8 = 17;
/// Chords spread over this time per string (a quick strum).
const STRUM_GAP: f64 = 0.012;
/// The finger frets the string just before the pick hits it.
const FRET_LEAD: f64 = 0.004;
/// Candidate placements kept per note.
const BEAM: usize = 48;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    /// Fret `fret` on `string` (0 = open).
    Fret { string: usize, fret: u8 },
    Pluck { string: usize, amp: f32, pos: f32, hardness: f32 },
    Damp { string: usize },
}

#[derive(Clone, Copy, Debug)]
pub struct Timed {
    pub t: f64,
    pub action: Action,
}

/// One note as played: on which string and fret, from when to when.
#[derive(Clone, Copy, Debug)]
pub struct Played {
    pub t0: f64,
    pub t1: f64,
    pub string: usize,
    pub fret: u8,
    pub midi: i32,
    /// Hammer-on / pull-off: sounded by the fretting hand, not plucked.
    pub legato: bool,
    pub measure: usize,
}

pub struct GuitarPerformance {
    pub title: String,
    pub duration: f64,
    /// Sorted by time.
    pub actions: Vec<Timed>,
    /// Sorted by onset.
    pub notes: Vec<Played>,
    /// Note indices per string, in time order.
    by_string: [Vec<usize>; STRINGS],
    /// (time, measure number) at every note onset.
    measures: Vec<(f64, usize)>,
    /// Start time of every measure (for bar lines).
    pub bar_lines: Vec<(f64, usize)>,
    /// Notes moved by octaves into the guitar's range.
    pub transposed: usize,
    /// Chord notes left out (more than six, or unplayable together).
    pub dropped: usize,
}

/// What the guitar is doing at a moment of the performance (for drawing).
#[derive(Clone, Copy, Debug, Default)]
pub struct GuitarPlayState {
    /// Fret held on each sounding string.
    pub frets: [Option<u8>; STRINGS],
    /// Seconds since each string was last plucked (infinite if never).
    pub since_pluck: [f32; STRINGS],
    pub measure: usize,
}

fn open_midi(s: usize) -> i32 {
    GUITAR_STRINGS[s].open_midi
}

const LOWEST: i32 = 40; // E2
fn highest() -> i32 {
    open_midi(STRINGS - 1) + MAX_FRET as i32
}

/// One way to play a note or chord: a fret (or nothing) per string.
#[derive(Clone, Debug)]
struct Placement {
    frets: [Option<u8>; STRINGS],
    /// Lowest fretted position (None = all open strings).
    pos: Option<u8>,
    cost: f32,
}

/// All placements of `pitches` (ascending): every pitch on its own string,
/// higher pitches on higher strings, within a hand's reach.
fn placements(pitches: &[i32]) -> Vec<Placement> {
    let mut out = Vec::new();
    let mut frets = [None; STRINGS];
    fn rec(pitches: &[i32], k: usize, min_string: usize, frets: &mut [Option<u8>; STRINGS], out: &mut Vec<Placement>) {
        if k == pitches.len() {
            let fretted: Vec<u8> = frets.iter().flatten().copied().filter(|f| *f > 0).collect();
            let lo = fretted.iter().min().copied();
            let hi = fretted.iter().max().copied();
            let span = match (lo, hi) {
                (Some(a), Some(b)) => (b - a) as f32,
                _ => 0.0,
            };
            if span > 4.0 {
                return;
            }
            let opens = frets.iter().flatten().filter(|f| **f == 0).count() as f32;
            let pos = lo.map(|f| f as f32).unwrap_or(0.0);
            // low positions are easier to read and reach; wide stretches hurt
            let cost = 0.12 * pos + 0.6 * (span - 2.0).max(0.0) - 0.15 * opens + if pos > 12.0 { 1.0 } else { 0.0 };
            out.push(Placement { frets: *frets, pos: lo, cost });
            return;
        }
        for s in min_string..STRINGS {
            let f = pitches[k] - open_midi(s);
            if (0..=MAX_FRET as i32).contains(&f) {
                frets[s] = Some(f as u8);
                rec(pitches, k + 1, s + 1, frets, out);
                frets[s] = None;
            }
        }
    }
    rec(pitches, 0, 0, &mut frets, &mut out);
    out.sort_by(|a, b| a.cost.total_cmp(&b.cost));
    out.truncate(BEAM);
    out
}

/// Hand movement between two placements.
fn move_cost(a: &Placement, b: &Placement, gap: f64) -> f32 {
    let jump = match (a.pos, b.pos) {
        (Some(x), Some(y)) => (x as f32 - y as f32).abs(),
        _ => 0.0,
    };
    // a shift is easier when there is time for it
    let ease = if gap > 0.25 { 0.5 } else { 1.0 };
    ease * (0.5 * jump + if jump > 4.0 { 1.5 } else { 0.0 })
}

/// Fold a pitch into the guitar's range by octaves.
fn fold(p: i32) -> (i32, bool) {
    let mut q = p;
    while q < LOWEST {
        q += 12;
    }
    while q > highest() {
        q -= 12;
    }
    (q, q != p)
}

impl GuitarPerformance {
    pub fn build(score: &Score, tempo_scale: f64) -> Result<Self, String> {
        let scale = tempo_scale.max(0.05);
        let secs = |q: f64| score.seconds_at(q) / scale;
        // ---- notes with pitches, folded into range ----
        struct Ev {
            t0: f64,
            t1: f64,
            pitches: Vec<i32>,
            amp: f32,
            slurred: bool,
            measure: usize,
        }
        let mut evs: Vec<Ev> = Vec::new();
        let (mut transposed, mut dropped) = (0usize, 0usize);
        let mut in_slur = false;
        for n in &score.notes {
            if n.is_rest() {
                in_slur = in_slur && !n.slur_stop;
                continue;
            }
            let slurred = in_slur;
            if n.slur_start {
                in_slur = true;
            }
            if n.slur_stop {
                in_slur = false;
            }
            let mut ps: Vec<i32> = n
                .pitches
                .iter()
                .map(|&p| {
                    let (q, moved) = fold(p);
                    transposed += moved as usize;
                    q
                })
                .collect();
            ps.sort();
            ps.dedup();
            while ps.len() > STRINGS {
                ps.remove(0);
                dropped += 1;
            }
            let t0 = secs(n.start);
            let mut t1 = secs(n.start + n.dur);
            if n.staccato {
                t1 = t0 + (t1 - t0) * 0.5;
            }
            let amp = (0.45 + 0.55 * n.dynamic + if n.accent { 0.15 } else { 0.0 }).clamp(0.2, 1.1);
            evs.push(Ev { t0, t1, pitches: ps, amp, slurred, measure: n.measure });
        }
        if evs.is_empty() {
            return Err("the score has no notes".into());
        }

        // ---- candidates; chords that do not fit lose their lowest notes ----
        let mut cands: Vec<Vec<Placement>> = Vec::with_capacity(evs.len());
        for e in &mut evs {
            let mut c = placements(&e.pitches);
            while c.is_empty() && e.pitches.len() > 1 {
                e.pitches.remove(0);
                dropped += 1;
                c = placements(&e.pitches);
            }
            if c.is_empty() {
                return Err(format!("cannot place pitch {:?} on the guitar", e.pitches));
            }
            cands.push(c);
        }

        // ---- Viterbi over the placements ----
        let n = evs.len();
        let mut cost: Vec<Vec<f32>> = vec![cands[0].iter().map(|p| p.cost).collect()];
        let mut back: Vec<Vec<usize>> = vec![vec![0; cands[0].len()]];
        for i in 1..n {
            let gap = evs[i].t0 - evs[i - 1].t1;
            let mut ci = Vec::with_capacity(cands[i].len());
            let mut bi = Vec::with_capacity(cands[i].len());
            for b in &cands[i] {
                let (best, arg) = cands[i - 1]
                    .iter()
                    .enumerate()
                    .map(|(j, a)| (cost[i - 1][j] + move_cost(a, b, gap), j))
                    .min_by(|x, y| x.0.total_cmp(&y.0))
                    .unwrap();
                ci.push(best + b.cost);
                bi.push(arg);
            }
            cost.push(ci);
            back.push(bi);
        }
        let mut choice = vec![0usize; n];
        choice[n - 1] = (0..cands[n - 1].len()).min_by(|&a, &b| cost[n - 1][a].total_cmp(&cost[n - 1][b])).unwrap();
        for i in (1..n).rev() {
            choice[i - 1] = back[i][choice[i]];
        }

        // ---- notes as played ----
        let mut notes: Vec<Played> = Vec::new();
        let mut last_on: [Option<usize>; STRINGS] = [None; STRINGS];
        let mut plucks: Vec<(usize, f32)> = Vec::new(); // (note index, amp)
        for (i, e) in evs.iter().enumerate() {
            let pl = &cands[i][choice[i]];
            let strings: Vec<usize> = (0..STRINGS).filter(|s| pl.frets[*s].is_some()).collect();
            let chord = strings.len() >= 3;
            for (k, &s) in strings.iter().enumerate() {
                let fret = pl.frets[s].unwrap();
                let midi = open_midi(s) + fret as i32;
                // hammer-on / pull-off: a slurred single note right after
                // another one on the same string
                let legato = e.slurred
                    && strings.len() == 1
                    && last_on[s].is_some_and(|j: usize| (notes[j].t1 - e.t0).abs() < 0.01 && notes[j].fret != fret);
                let t0 = e.t0 + if chord { k as f64 * STRUM_GAP } else { 0.0 };
                let idx = notes.len();
                notes.push(Played { t0, t1: e.t1.max(t0 + 0.03), string: s, fret, midi, legato, measure: e.measure });
                if !legato {
                    plucks.push((idx, e.amp * if chord { 0.85 } else { 1.0 }));
                }
                last_on[s] = Some(idx);
            }
        }

        // ---- actions ----
        let mut by_string: [Vec<usize>; STRINGS] = Default::default();
        for (i, p) in notes.iter().enumerate() {
            by_string[p.string].push(i);
        }
        let mut actions: Vec<Timed> = Vec::new();
        for &(i, amp) in &plucks {
            let p = notes[i];
            actions.push(Timed { t: (p.t0 - FRET_LEAD).max(0.0), action: Action::Fret { string: p.string, fret: p.fret } });
            actions.push(Timed { t: p.t0, action: Action::Pluck { string: p.string, amp, pos: 0.16, hardness: 0.75 } });
        }
        for p in notes.iter().filter(|p| p.legato) {
            actions.push(Timed { t: p.t0, action: Action::Fret { string: p.string, fret: p.fret } });
        }
        for list in &by_string {
            for (k, &i) in list.iter().enumerate() {
                let p = notes[i];
                let next_starts = list.get(k + 1).map(|&j| notes[j].t0);
                // keep ringing if the string is played again right away
                if next_starts.is_none_or(|t| t > p.t1 + 0.002) {
                    actions.push(Timed { t: p.t1, action: Action::Damp { string: p.string } });
                }
            }
        }
        // stable: at equal times, the order above (fret, pluck, damp) is kept
        actions.sort_by(|a, b| a.t.total_cmp(&b.t));

        let duration = notes.iter().map(|p| p.t1).fold(0.0, f64::max);
        let measures: Vec<(f64, usize)> = notes.iter().map(|p| (p.t0, p.measure)).collect();
        let mut bar_lines: Vec<(f64, usize)> = Vec::new();
        for n in &score.notes {
            if n.downbeat && bar_lines.last().is_none_or(|b| b.1 != n.measure) {
                bar_lines.push((secs(n.start), n.measure));
            }
        }
        let title = if score.title.is_empty() { "untitled".to_string() } else { score.title.clone() };
        Ok(Self { title, duration, actions, notes, by_string, measures, bar_lines, transposed, dropped })
    }

    pub fn shared(self) -> Arc<Self> {
        Arc::new(self)
    }

    /// Index of the first action at or after `t`.
    pub fn action_index(&self, t: f64) -> usize {
        self.actions.partition_point(|a| a.t < t)
    }

    pub fn state_at(&self, t: f64) -> GuitarPlayState {
        let mut st = GuitarPlayState { since_pluck: [f32::INFINITY; STRINGS], ..Default::default() };
        for s in 0..STRINGS {
            let list = &self.by_string[s];
            let k = list.partition_point(|&i| self.notes[i].t0 <= t);
            if k == 0 {
                continue;
            }
            let p = self.notes[list[k - 1]];
            if t < p.t1 + 0.03 {
                st.frets[s] = Some(p.fret);
            }
            // last real pluck on this string
            if let Some(&i) = list[..k].iter().rev().find(|&&i| !self.notes[i].legato) {
                st.since_pluck[s] = (t - self.notes[i].t0) as f32;
            }
        }
        let k = self.measures.partition_point(|m| m.0 <= t);
        st.measure = if k == 0 { self.measures.first().map_or(1, |m| m.1) } else { self.measures[k - 1].1 };
        st
    }

    /// Notes whose time span touches [t0, t1] (for the tab view).
    pub fn notes_between(&self, t0: f64, t1: f64) -> impl Iterator<Item = &Played> {
        let start = self.notes.partition_point(|p| p.t0 < t0 - 8.0);
        self.notes[start..].iter().take_while(move |p| p.t0 <= t1).filter(move |p| p.t1 >= t0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::score::{Note, Score};

    fn score(notes: &[(f64, f64, &[i32])], bpm: f64) -> Score {
        let notes = notes
            .iter()
            .enumerate()
            .map(|(k, &(start, dur, p))| Note { start, dur, pitches: p.to_vec(), dynamic: 0.6, measure: 1 + k / 4, downbeat: k % 4 == 0, ..Default::default() })
            .collect();
        Score { title: "t".into(), part_name: String::new(), notes, tempo: vec![(0.0, bpm)], length: 0.0 }
    }

    fn check(perf: &GuitarPerformance) {
        for p in &perf.notes {
            assert_eq!(open_midi(p.string) + p.fret as i32, p.midi);
            assert!(p.fret <= MAX_FRET && p.t1 > p.t0);
        }
        assert!(perf.actions.windows(2).all(|w| w[0].t <= w[1].t));
    }

    #[test]
    fn c_major_scale_stays_in_first_position() {
        let c: [i32; 8] = [48, 50, 52, 53, 55, 57, 59, 60];
        let notes: Vec<(f64, f64, &[i32])> = c.iter().enumerate().map(|(k, p)| (k as f64, 1.0, std::slice::from_ref(p))).collect();
        let perf = GuitarPerformance::build(&score(&notes, 120.0), 1.0).unwrap();
        check(&perf);
        assert_eq!(perf.notes.len(), 8);
        assert!(perf.notes.iter().all(|p| p.fret <= 3), "{:?}", perf.notes.iter().map(|p| (p.string, p.fret)).collect::<Vec<_>>());
        // every note is plucked once and damped when it ends
        let plucks = perf.actions.iter().filter(|a| matches!(a.action, Action::Pluck { .. })).count();
        assert_eq!(plucks, 8);
    }

    #[test]
    fn chords_use_one_string_per_note_within_reach() {
        let perf = GuitarPerformance::build(&score(&[(0.0, 4.0, &[48, 52, 55, 60, 64]), (4.0, 4.0, &[43, 47, 50, 55, 59, 67])], 90.0), 1.0).unwrap();
        check(&perf);
        assert_eq!(perf.notes.len(), 11);
        assert_eq!(perf.dropped, 0);
        // the C chord is strummed low to high
        let c: Vec<&Played> = perf.notes.iter().filter(|p| p.t0 < 1.0).collect();
        assert!(c.windows(2).all(|w| w[0].string < w[1].string && w[0].t0 < w[1].t0));
        for chord in [&perf.notes[..5], &perf.notes[5..]] {
            let fretted: Vec<u8> = chord.iter().map(|p| p.fret).filter(|f| *f > 0).collect();
            let span = fretted.iter().max().unwrap() - fretted.iter().min().unwrap();
            assert!(span <= 4);
        }
    }

    #[test]
    fn out_of_range_notes_move_by_octaves() {
        let perf = GuitarPerformance::build(&score(&[(0.0, 1.0, &[30]), (1.0, 1.0, &[100])], 120.0), 1.0).unwrap();
        check(&perf);
        assert_eq!(perf.transposed, 2);
    }

    #[test]
    fn slurred_notes_on_one_string_are_hammered() {
        let mut s = score(&[(0.0, 1.0, &[64]), (1.0, 1.0, &[66]), (2.0, 1.0, &[67])], 100.0);
        s.notes[0].slur_start = true;
        s.notes[2].slur_stop = true;
        let perf = GuitarPerformance::build(&s, 1.0).unwrap();
        check(&perf);
        let legato = perf.notes.iter().filter(|p| p.legato).count();
        assert!(legato >= 1, "{:?}", perf.notes);
        let plucks = perf.actions.iter().filter(|a| matches!(a.action, Action::Pluck { .. })).count();
        assert_eq!(plucks + legato, 3);
    }

    #[test]
    fn state_follows_the_notes() {
        let perf = GuitarPerformance::build(&score(&[(0.0, 1.0, &[45]), (1.0, 1.0, &[57])], 60.0), 1.0).unwrap();
        let s = perf.state_at(0.5);
        let held: Vec<usize> = (0..STRINGS).filter(|&i| s.frets[i].is_some()).collect();
        assert_eq!(held.len(), 1);
        assert!(s.since_pluck[held[0]] > 0.4 && s.since_pluck[held[0]] < 0.6);
        let later = perf.state_at(1.5);
        assert!((0..STRINGS).filter(|&i| later.frets[i].is_some()).count() == 1);
        assert_eq!(perf.state_at(5.0).frets, [None; STRINGS]);
    }

    #[test]
    fn the_bundled_scores_play() {
        for f in ["scores/ode_to_joy.musicxml", "scores/mountain_king.musicxml", "scores/turkish_march.musicxml"] {
            let sc = crate::score::load(std::path::Path::new(f)).unwrap();
            let perf = GuitarPerformance::build(&sc, 1.0).unwrap();
            check(&perf);
            assert!(perf.notes.len() > 20 && perf.duration > 5.0, "{f}");
            // tempo scaling stretches time
            let slow = GuitarPerformance::build(&sc, 0.5).unwrap();
            assert!((slow.duration / perf.duration - 2.0).abs() < 0.05);
        }
    }

    /// Rondo alla turca: the melody comes out in order, on time, all of it
    /// on the guitar (nothing moved or left out), in a playable hand.
    #[test]
    fn turkish_march_melody() {
        let sc = crate::score::load(std::path::Path::new("scores/turkish_march.musicxml")).unwrap();
        let perf = GuitarPerformance::build(&sc, 1.0).unwrap();
        assert_eq!((perf.transposed, perf.dropped), (0, 0));
        // top note of every onset in the first period (pickup .. bar 8)
        let mut onsets: Vec<(f64, i32, usize, u8)> = Vec::new();
        for p in &perf.notes {
            match onsets.last_mut() {
                Some(o) if (o.0 - p.t0).abs() < 0.03 => {
                    if p.midi > o.1 {
                        *o = (o.0, p.midi, p.string, p.fret);
                    }
                }
                _ => onsets.push((p.t0, p.midi, p.string, p.fret)),
            }
        }
        let names: Vec<String> = onsets.iter().take(33).map(|o| crate::music::note_name(o.1)).collect();
        eprintln!("{}", names.join(" "));
        for o in onsets.iter().take(33) {
            eprint!("{}:{} ", ["E", "A", "D", "G", "B", "e"][o.2], o.3);
        }
        eprintln!();
        let expect = "B3 A3 Ab3 A3 C4 D4 C4 B3 C4 E4 F4 E4 Eb4 E4 B4 A4 Ab4 A4 B4 A4 Ab4 A4 C5 A4 B4 C5 B4 A4 Ab4 A4 E4 F4 D4"; // (G# = Ab, D# = Eb)
        assert_eq!(names.join(" "), expect);
        // pickup of four 16ths at q = 112: bar 1 starts one beat in
        let q = 60.0 / 112.0;
        assert!((onsets[4].0 - q).abs() < 0.03, "{}", onsets[4].0);
        // the melody stays low on the neck
        assert!(perf.notes.iter().all(|p| p.fret <= 8));
    }
}
