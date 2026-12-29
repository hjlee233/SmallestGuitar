//! Offline render of a short guitar piece (no window, no audio device):
//! strummed chords, finger-picked arpeggios, palm-muted chugs, a melody with
//! hammer-ons and a let-ring chord - then the same guitar through the
//! pedalboard: crunchy amp with chorus and delay, and a lead tone.

use super::chords::{Shape, voice};
use super::engine::{Event, GuitarEngine, GuitarShared, STRINGS};
use super::board::Kind::{Amp as AMP, Chorus as CHORUS, Comp as COMP, Delay as DELAY, Drive as DRIVE};
use crate::music::Scale;

const SR: f32 = 48000.0;

struct Take {
    shared: GuitarShared,
    engine: GuitarEngine,
    out: Vec<f32>,
    shape: Shape,
}

impl Take {
    fn new() -> Self {
        Self { shared: GuitarShared::default(), engine: GuitarEngine::new(SR), out: Vec::new(), shape: [Some(0); STRINGS] }
    }

    fn chord(&mut self, shape: Shape) {
        for i in 0..STRINGS {
            if shape[i] != self.shape[i] {
                self.shared.send(Event::Damp { string: i, delay: 0.0 });
            }
            self.shared.semis[i].set(shape[i].unwrap_or(0) as f32);
            self.shared.dead[i].store(shape[i].is_none(), std::sync::atomic::Ordering::Relaxed);
        }
        self.shape = shape;
    }

    fn fret(&mut self, string: usize, fret: u8) {
        self.shared.semis[string].set(fret as f32);
        self.shared.dead[string].store(false, std::sync::atomic::Ordering::Relaxed);
    }

    /// Strum across the strings, 9 ms apart. Up-strokes mostly catch the top strings.
    fn strum(&mut self, down: bool, amp: f32) {
        let order: Vec<usize> = if down { (0..STRINGS).collect() } else { (0..STRINGS).rev().collect() };
        for (k, &i) in order.iter().enumerate() {
            let a = if down { amp } else { amp * (1.0 - 0.18 * k as f32).max(0.2) };
            self.shared.send(Event::Pluck { string: i, amp: a, pos: 0.15, hardness: 0.9, delay: k as f32 * 0.009 });
        }
    }

    fn pick(&mut self, string: usize, amp: f32) {
        self.shared.send(Event::Pluck { string, amp, pos: 0.15, hardness: 0.45, delay: 0.0 });
    }

    fn wait(&mut self, seconds: f32) {
        let mut buf = vec![0.0f32; 128 * 2];
        let blocks = (seconds * SR / 128.0).round() as usize;
        for _ in 0..blocks {
            self.engine.render(&self.shared, &mut buf, 2);
            self.out.extend_from_slice(&buf);
        }
    }
}

pub fn render_guitar_demo(path: &str) -> std::io::Result<f32> {
    let key = Scale { root: 0, kind: 0 }; // C major
    let shape = |deg: usize, seventh: bool| voice(&key.chord(deg, seventh), 0).unwrap();
    let e8 = 60.0 / 96.0 / 2.0; // eighth note at 96 bpm
    let mut t = Take::new();

    // 1) strumming: C - Am - F - G7, "D . D U . U D U"
    for (deg, seventh) in [(0, false), (5, false), (3, false), (4, true)] {
        t.chord(shape(deg, seventh));
        for (k, stroke) in ['D', '.', 'D', 'U', '.', 'U', 'D', 'U'].iter().enumerate() {
            match stroke {
                'D' => t.strum(true, if k == 0 { 0.9 } else { 0.7 }),
                'U' => t.strum(false, 0.5),
                _ => {}
            }
            t.wait(e8);
        }
    }

    // 2) finger-picking: bass, then i-m-a-m-i on the top strings
    for deg in [5usize, 0, 3, 4] {
        let s = shape(deg, false);
        t.chord(s);
        let bass = s.iter().position(|f| f.is_some()).unwrap_or(0);
        for (k, string) in [bass, 3, 4, 5, 4, 3, bass + 1, 4].iter().enumerate() {
            t.pick(*string, if k == 0 { 0.95 } else { 0.7 });
            t.wait(e8);
        }
    }

    // 3) palm-muted chugs on a G power shape, then let it open up
    t.chord([Some(3), Some(5), Some(5), None, None, None]);
    t.shared.palm.set(1.0);
    for _ in 0..8 {
        for i in 0..3 {
            t.shared.send(Event::Pluck { string: i, amp: 0.75, pos: 0.08, hardness: 1.0, delay: i as f32 * 0.006 });
        }
        t.wait(e8);
    }
    t.shared.palm.set(0.0);

    // 4) melody on the B and e strings with hammer-ons
    t.chord([None, None, None, None, Some(0), Some(0)]);
    let melody: [(usize, u8, bool); 10] = [
        (5, 0, true), (5, 1, false), (5, 3, true), (4, 1, true), (4, 3, false),
        (5, 0, true), (5, 3, true), (5, 5, false), (5, 3, true), (5, 1, true),
    ];
    for (string, fret, plucked) in melody {
        t.fret(string, fret);
        if plucked {
            t.pick(string, 0.7);
        }
        t.wait(e8);
    }

    // 5) C chord, slow strum, let ring
    t.chord(shape(0, false));
    for i in 0..STRINGS {
        t.shared.send(Event::Pluck { string: i, amp: 0.85, pos: 0.18, hardness: 0.65, delay: i as f32 * 0.035 });
    }
    t.wait(3.0);

    // 6) into the amp: crunch with chorus and delay, the C - Am - F - G7 strums again
    let fx = &t.shared.board;
    fx.set_on(AMP, true);
    for (k, v) in [0.5, 0.55, 0.6, 0.55].iter().enumerate() {
        fx.set_knob(AMP, k, *v);
    }
    fx.set_on(CHORUS, true);
    fx.set_on(DELAY, true);
    for (deg, seventh) in [(0, false), (5, false), (3, false), (4, true)] {
        t.chord(shape(deg, seventh));
        for (k, stroke) in ['D', '.', 'D', 'U', '.', 'U', 'D', 'U'].iter().enumerate() {
            match stroke {
                'D' => t.strum(true, if k == 0 { 0.9 } else { 0.7 }),
                'U' => t.strum(false, 0.5),
                _ => {}
            }
            t.wait(e8);
        }
    }

    // 7) lead tone: compressor + overdrive + high gain, melody on the e string
    let fx = &t.shared.board;
    fx.set_on(CHORUS, false);
    fx.set_on(COMP, true);
    fx.set_on(DRIVE, true);
    fx.set_knob(AMP, 0, 0.8);
    fx.set_knob(DELAY, 2, 0.4);
    t.chord([None, None, None, None, None, Some(0)]);
    let lead: [(u8, f32); 8] = [(8, 1.0), (10, 1.0), (12, 2.0), (10, 1.0), (8, 1.0), (7, 1.0), (5, 1.0), (8, 4.0)];
    for (fret, beats) in lead {
        t.fret(5, fret);
        t.pick(5, 0.8);
        t.wait(e8 * beats);
    }
    t.wait(2.5);

    crate::wav::write_wav(path, &t.out, 2, SR as u32)?;
    Ok(t.out.len() as f32 / 2.0 / SR)
}

/// One note of a single-line riff: (string, fret, length in eighth notes).
type RiffNote = (usize, u8, f32);

// Grieg, "In the Hall of the Mountain King" (Peer Gynt, 1875 - public domain),
// in B minor around the 2nd position, low strings for a heavy riff.
// Strings: 1 = A, 2 = D, 3 = G.
const MOUNTAIN_KING_1: [RiffNote; 25] = [
    // B C# D E F# D F#(q)
    (1, 2, 1.0), (1, 4, 1.0), (1, 5, 1.0), (2, 2, 1.0), (2, 4, 1.0), (2, 0, 1.0), (2, 4, 2.0),
    // E# C# E#(q)  E C E(q)
    (2, 3, 1.0), (1, 4, 1.0), (2, 3, 2.0), (2, 2, 1.0), (1, 3, 1.0), (2, 2, 2.0),
    // B C# D E F# D F# B
    (1, 2, 1.0), (1, 4, 1.0), (1, 5, 1.0), (2, 2, 1.0), (2, 4, 1.0), (2, 0, 1.0), (2, 4, 1.0), (3, 4, 1.0),
    // A F# D F# A(h)
    (3, 2, 1.0), (2, 4, 1.0), (2, 0, 1.0), (2, 4, 1.0),
];
const MOUNTAIN_KING_1_END: RiffNote = (3, 2, 4.0);

// the same phrase a fifth higher (F#), around the 4th position
const MOUNTAIN_KING_2: [RiffNote; 25] = [
    // F# G# A B C# A C#(q)
    (2, 4, 1.0), (2, 6, 1.0), (2, 7, 1.0), (3, 4, 1.0), (3, 6, 1.0), (3, 2, 1.0), (3, 6, 2.0),
    // C G# C(q)  B G B(q)
    (3, 5, 1.0), (2, 6, 1.0), (3, 5, 2.0), (3, 4, 1.0), (2, 5, 1.0), (3, 4, 2.0),
    // F# G# A B C# A C# F#
    (2, 4, 1.0), (2, 6, 1.0), (2, 7, 1.0), (3, 4, 1.0), (3, 6, 1.0), (3, 2, 1.0), (3, 6, 1.0), (4, 7, 1.0),
    // E C# A C# E(h)
    (4, 5, 1.0), (3, 6, 1.0), (3, 2, 1.0), (3, 6, 1.0),
];
const MOUNTAIN_KING_2_END: RiffNote = (4, 5, 4.0);

impl Take {
    /// Play a single-note line: the string that just sounded is damped
    /// when the next note moves to another string (no muddy overlap).
    fn riff(&mut self, notes: &[RiffNote], eighth: f32, amp: f32, last: &mut Option<usize>) {
        for (k, &(string, fret, len)) in notes.iter().enumerate() {
            if let Some(prev) = *last {
                if prev != string {
                    self.shared.send(Event::Damp { string: prev, delay: 0.0 });
                }
            }
            self.fret(string, fret);
            // accent the first note of every group
            let a = if k == 0 { amp * 1.15 } else { amp };
            self.shared.send(Event::Pluck { string, amp: a, pos: 0.1, hardness: 1.0, delay: 0.0 });
            *last = Some(string);
            self.wait(eighth * len);
        }
    }
}

/// A famous public-domain riff through the amp: Grieg's "In the Hall of
/// the Mountain King", once with a crunchy amp and light palm muting, then
/// faster with overdrive and a lead tone, ending on a B5 power chord.
pub fn render_riff(path: &str) -> std::io::Result<f32> {
    let mut t = Take::new();
    // nothing rings but the line
    t.chord([None; STRINGS]);
    let fx = &t.shared.board;
    fx.set_on(AMP, true);
    for (k, v) in [0.55, 0.6, 0.45, 0.6].iter().enumerate() {
        fx.set_knob(AMP, k, *v);
    }
    fx.set_on(DELAY, true);
    fx.set_knob(DELAY, 0, 0.25);
    fx.set_knob(DELAY, 1, 0.2);
    fx.set_knob(DELAY, 2, 0.15);
    // louder: push into the limiter (+7 dB), it keeps the peaks at -1 dBFS
    fx.set_limiter_push(0.6);
    t.shared.palm.set(0.35);
    t.wait(0.3);

    let mut last = None;
    let slow = 60.0 / 112.0 / 2.0;
    t.riff(&MOUNTAIN_KING_1, slow, 0.8, &mut last);
    t.riff(&[MOUNTAIN_KING_1_END], slow, 0.8, &mut last);
    t.riff(&MOUNTAIN_KING_2, slow, 0.8, &mut last);
    t.riff(&[MOUNTAIN_KING_2_END], slow, 0.8, &mut last);

    // faster, heavier
    let fx = &t.shared.board;
    fx.set_on(DRIVE, true);
    fx.set_knob(DRIVE, 0, 0.55);
    fx.set_knob(AMP, 0, 0.75);
    t.shared.palm.set(0.5);
    let fast = 60.0 / 150.0 / 2.0;
    t.riff(&MOUNTAIN_KING_1, fast, 0.9, &mut last);
    t.riff(&[MOUNTAIN_KING_1_END], fast, 0.9, &mut last);
    t.riff(&MOUNTAIN_KING_2, fast, 0.9, &mut last);
    t.riff(&[MOUNTAIN_KING_2_END], fast, 0.9, &mut last);

    // B5 power chord, let ring
    if let Some(prev) = last {
        t.shared.send(Event::Damp { string: prev, delay: 0.0 });
    }
    t.shared.palm.set(0.0);
    t.chord([None, Some(2), Some(4), Some(4), None, None]);
    for (k, i) in [1usize, 2, 3].iter().enumerate() {
        t.shared.send(Event::Pluck { string: *i, amp: 1.0, pos: 0.1, hardness: 1.0, delay: k as f32 * 0.008 });
    }
    t.wait(3.5);

    crate::wav::write_wav(path, &t.out, 2, SR as u32)?;
    Ok(t.out.len() as f32 / 2.0 / SR)
}

/// Render a MusicXML score on the guitar through the same playback path the
/// app's play bar uses (fingering plan -> sample-exact events).
pub fn render_score(score_path: &str, out_path: &str, tempo_scale: f64) -> Result<String, String> {
    use super::perform::GuitarPerformance;
    let score = crate::score::load(std::path::Path::new(score_path))?;
    let perf = std::sync::Arc::new(GuitarPerformance::build(&score, tempo_scale)?);
    let info = format!(
        "\"{}\": {} notes, {:.1}s{}{}",
        perf.title,
        perf.notes.len(),
        perf.duration,
        if perf.transposed > 0 { format!(", {} notes moved by octaves", perf.transposed) } else { String::new() },
        if perf.dropped > 0 { format!(", {} chord notes dropped", perf.dropped) } else { String::new() },
    );
    let shared = GuitarShared::default();
    let mut engine = GuitarEngine::new(SR);
    shared.play_from(perf, 0.0);
    let mut out: Vec<f32> = Vec::new();
    let mut buf = vec![0.0f32; 512 * 2];
    // the engine clears `playing` once the piece and its tail are done
    while shared.is_playing() && out.len() < (SR as usize) * 2 * 60 * 20 {
        engine.render(&shared, &mut buf, 2);
        out.extend_from_slice(&buf);
    }
    crate::wav::write_wav(out_path, &out, 2, SR as u32).map_err(|e| e.to_string())?;
    Ok(info)
}
