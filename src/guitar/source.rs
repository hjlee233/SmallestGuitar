//! A VST3 instrument as the guitar's sound source.
//!
//! The guitar keeps playing as before - mouse strums, chord keys, the
//! auto-rhythm and scores all make the same plucks, dampings and fret
//! changes - but instead of the string models they become MIDI notes, one
//! voice per string, for a sampled or synthesised guitar plugin:
//!
//! * a pluck ends what the string was playing and starts the note of its
//!   fret (velocity from the strength and the pick or finger)
//! * a damp ends the string's note
//! * a fret change under a ringing string (a score's hammer-on or pull-off)
//!   ends the old note and, unless a pluck follows right away, starts the
//!   new one softly; a chord change from the keyboard just lifts the note
//! * palm mute is done here, not by the instrument (whose samples ring on
//!   through a note-off's release, often a second long): the pick's attack
//!   goes through, then the sound is choked fast and darkened - see
//!   [`PalmMute`]
//! * the right hand's touch is done here too ([`Tone`]): the string model's
//!   contact width (pick .. fingertip) and pluck point (bridge .. neck)
//!   shape the instrument's output, the samples being picked at one spot
//! * a fret change from the keys under a ringing string keeps it sounding at
//!   the new pitch (as the string model glides), at the level it had decayed
//!   to; a pluck on a muted ("x") string is the string model's dead thud,
//!   mixed in by the engine
//!
//! [`InstSlot`] is the audio thread's side: it borrows the instrument's
//! processor from its [`PluginDev`] like a plugin pedal does.

use std::sync::Arc;

use super::board::{DeviceState, Kind, MAX_KNOBS, Params, device_line, parse_device};
use super::engine::{GuitarShared, STRINGS};
use super::plugdev::{PluginDev, PluginState};
use crate::vsthost::{PluginInfo, Processor};

/// MIDI notes of the open strings, low E to high e (E2 A2 D3 G3 B3 E4).
pub const OPEN_MIDI: [u8; STRINGS] = [40, 45, 50, 55, 59, 64];

/// A fret change on a ringing string waits this long for a pluck before it
/// sounds as a hammer-on (a score frets 4 ms ahead of its plucks).
const HAMMER_WAIT: f32 = 0.008;
/// Loudness of a hammer-on or pull-off against the note it follows.
const HAMMER_VEL: f32 = 0.6;

/// Palm mute: the attack that gets through before the hand chokes it (s),
const MUTE_HOLD: f32 = 0.015;
/// how fast the sound then dies (T60, s),
const MUTE_T60: f32 = 0.22;
/// and the low-pass that closes from bright to dull over the first moments
/// of the pluck (Hz, Hz, s), slightly resonant for the muted thump.
const MUTE_FC_HI: f32 = 2500.0;
const MUTE_FC_LO: f32 = 650.0;
const MUTE_GLIDE: f32 = 0.02;
const MUTE_Q: f32 = 0.9;
/// Plucks remembered within one block.
const MAX_MARKS: usize = 64;

/// Right-hand tone: the pluck point the samples sound like (fraction of the
/// string from the bridge; the string model's default under the mouse),
const POS_REF: f32 = 0.2;
/// a low fundamental, for where the pluck point's shelf sits (Hz) - fitted
/// so the mids and treble stay as the string model keeps them,
const POS_F0: f32 = 80.0;
/// the most the bass drops right at the bridge (the string model's ~-12 dB),
const POS_MIN_GAIN: f32 = 0.25;
/// and how much wider a fingertip touches than a pick (s) - the string
/// model's 1.2 ms against 0.05 ms.
const CONTACT_FINGER: f32 = 0.00115;
/// Longest contact filter (taps, a power of two).
const MAX_TAPS: usize = 128;
/// A hammer-on quieter than this (velocity) is left out: the string had died.
const HAMMER_MIN: f32 = 0.03;

/// The MIDI note for `semis` (fret + capo) above open string `string`.
pub fn note_of(string: usize, semis: f32) -> u8 {
    (OPEN_MIDI[string.min(STRINGS - 1)] as f32 + semis.max(0.0)).round().clamp(0.0, 127.0) as u8
}

/// Note velocity (0..1) for a pluck of strength `amp` (about 0..1.5). The
/// pick or finger changes the tone ([`Tone`]), not how hard the string is
/// played - as in the string model, and so a softer sample layer isn't
/// chosen just for playing with a fingertip.
pub fn velocity(amp: f32) -> f32 {
    (amp / 1.1).clamp(0.0, 1.0).powf(0.75).clamp(0.04, 1.0)
}

#[derive(Clone, Copy, Debug, Default)]
struct Voice {
    /// The note sounding on this string.
    note: Option<u8>,
    /// Sample time to let go (palm mute).
    off_at: Option<u64>,
    /// A pending hammer-on: (when, note, velocity).
    hammer: Option<(u64, u8, f32)>,
    /// How loud it still is (its velocity, decaying): the level meter and
    /// a hammer-on's velocity.
    env: f32,
}

/// The palm on the strings, done on the instrument's output (all strings
/// together, as a hand rests on all of them). After a palm-muted pluck the
/// attack goes through for [`MUTE_HOLD`], then the sound dies with
/// [`MUTE_T60`] while a low-pass closes - the short, dull "chug" a sampled
/// guitar without palm-mute samples can't make by itself.
///
/// How muted the sound is follows the latest pluck (a pluck without the palm
/// clears it) or the hand coming down on ringing strings; lifting the hand
/// alone doesn't bring back what it choked.
pub(crate) struct PalmMute {
    sr: f32,
    /// The palm now (0..1).
    palm: f32,
    /// How muted the sound is, and that smoothed per sample.
    amount: f32,
    smooth: f32,
    /// The choke envelope (1 = untouched), samples before it starts falling,
    /// and its fall per sample.
    env: f32,
    hold: u32,
    fall: f32,
    /// The gain applied, smoothed (no clicks when a pluck resets `env`).
    gain: f32,
    /// 1 at a pluck, falling: where the low-pass is between bright and dull.
    bright: f32,
    glide: f32,
    /// Low-pass (trapezoidal state-variable filter) state per channel.
    ic1: [f32; 2],
    ic2: [f32; 2],
    /// This block's plucks: (offset, palm).
    marks: [(u32, f32); MAX_MARKS],
    n_marks: usize,
}

impl PalmMute {
    pub fn new(sr: f32) -> Self {
        Self {
            sr,
            palm: 0.0,
            amount: 0.0,
            smooth: 0.0,
            env: 1.0,
            hold: 0,
            fall: (0.001f32.ln() / (MUTE_T60 * sr)).exp(),
            gain: 1.0,
            bright: 0.0,
            glide: (-1.0 / (MUTE_GLIDE * sr)).exp(),
            ic1: [0.0; 2],
            ic2: [0.0; 2],
            marks: [(0, 0.0); MAX_MARKS],
            n_marks: 0,
        }
    }

    /// The palm for this block. The hand coming down chokes what rings.
    pub fn set_palm(&mut self, palm: f32) {
        let palm = palm.clamp(0.0, 1.0);
        if palm > 0.01 && palm > self.amount {
            if self.palm <= 0.01 {
                // no attack to let through: it starts dying now
                self.hold = 0;
            }
            self.amount = palm;
        }
        self.palm = palm;
    }

    /// A pluck at `offset` in this block, with the palm at `palm`.
    pub fn mark(&mut self, offset: usize, palm: f32) {
        if self.n_marks < MAX_MARKS {
            self.marks[self.n_marks] = (offset as u32, palm.clamp(0.0, 1.0));
            self.n_marks += 1;
        }
    }

    /// The block through the hand (in place).
    pub fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        let n = l.len().min(r.len());
        let mut next = 0;
        let to_smooth = 1.0 - (-1.0 / (0.005 * self.sr)).exp();
        let to_gain = 1.0 - (-1.0 / (0.001 * self.sr)).exp();
        let k = 1.0 / MUTE_Q;
        for f in 0..n {
            while next < self.n_marks && self.marks[next].0 as usize <= f {
                let palm = self.marks[next].1;
                self.amount = palm;
                self.env = 1.0;
                if palm > 0.01 {
                    self.hold = (MUTE_HOLD * self.sr) as u32;
                    self.bright = 1.0;
                } else {
                    // a plain pluck: the hand is off
                    self.hold = 0;
                }
                next += 1;
            }
            if self.amount <= 0.0 && self.smooth < 1e-5 && (self.gain - 1.0).abs() < 1e-6 {
                // untouched: the sound goes through as it is
                self.smooth = 0.0;
                self.gain = 1.0;
                self.ic1 = [0.0; 2];
                self.ic2 = [0.0; 2];
                continue;
            }
            if self.hold > 0 {
                self.hold -= 1;
            } else {
                self.env *= self.fall;
            }
            self.bright *= self.glide;
            self.smooth += (self.amount - self.smooth) * to_smooth;
            let want = 1.0 - self.smooth * (1.0 - self.env);
            self.gain += (want - self.gain) * to_gain;
            let fc = MUTE_FC_LO + (MUTE_FC_HI - MUTE_FC_LO) * self.bright;
            let g = (std::f32::consts::PI * fc.min(0.45 * self.sr) / self.sr).tan();
            let a1 = 1.0 / (1.0 + g * (g + k));
            let a2 = g * a1;
            let a3 = g * a2;
            for (c, x) in [&mut l[f], &mut r[f]].into_iter().enumerate() {
                let v3 = *x - self.ic2[c];
                let v1 = a1 * self.ic1[c] + a2 * v3;
                let v2 = self.ic2[c] + a2 * self.ic1[c] + a3 * v3;
                self.ic1[c] = 2.0 * v1 - self.ic1[c];
                self.ic2[c] = 2.0 * v2 - self.ic2[c];
                *x = (*x + self.smooth * (v2 - *x)) * self.gain;
            }
        }
        self.n_marks = 0;
    }
}

/// The right hand's touch on the instrument's output, from the latest pluck,
/// as the string model shapes its excitation:
///
/// * contact: the pick or fingertip rounds the pluck over its width - a
///   raised-cosine smoothing 0 (pick, as the samples were played) to 1.15 ms
///   (fingertip) longer, so fingers sound warm and dark
/// * pluck point `β`: the low harmonics scale with `sin(πβ)` while the high
///   ones stay, so near the bridge the sound is thin and quiet in the bass,
///   near the neck full - a first-order shelf against the samples' [`POS_REF`],
///   its corner where the harmonics stop following (`f0 / 2β`)
pub(crate) struct Tone {
    sr: f32,
    /// (pluck point, hardness) wanted by the latest pluck, and in use.
    want: (f32, f32),
    have: (f32, f32),
    // the shelf
    b0: f32,
    b1: f32,
    a1: f32,
    x1: [f32; 2],
    y1: [f32; 2],
    // the contact: its kernel (0 taps = none), the one before for a crossfade
    kern: [f32; MAX_TAPS],
    taps: usize,
    old: [f32; MAX_TAPS],
    old_taps: usize,
    hist: [[f32; MAX_TAPS]; 2],
    at: usize,
}

impl Tone {
    pub fn new(sr: f32) -> Self {
        Self {
            sr,
            want: (POS_REF, 1.0),
            have: (POS_REF, 1.0),
            b0: 1.0,
            b1: 0.0,
            a1: 0.0,
            x1: [0.0; 2],
            y1: [0.0; 2],
            kern: [0.0; MAX_TAPS],
            taps: 0,
            old: [0.0; MAX_TAPS],
            old_taps: 0,
            hist: [[0.0; MAX_TAPS]; 2],
            at: 0,
        }
    }

    /// A pluck at point `pos` with `hardness` (0 finger .. 1 pick).
    pub fn set(&mut self, pos: f32, hardness: f32) {
        self.want = (pos.clamp(0.03, 0.45), hardness.clamp(0.0, 1.0));
    }

    /// The contact filter's length for `hardness`.
    fn taps_for(&self, hardness: f32) -> usize {
        let n = (CONTACT_FINGER * (1.0 - hardness) * self.sr).round() as usize;
        if n <= 1 { 0 } else { n.min(MAX_TAPS) }
    }

    fn redesign(&mut self) {
        let (pos, hardness) = self.want;
        let sr = self.sr;
        let pi = std::f32::consts::PI;
        // shelf: 0 dB up high, sin(πβ)/sin(πβref) down low
        let g = ((pi * pos).sin() / (pi * POS_REF).sin()).max(POS_MIN_GAIN);
        let fp = (POS_F0 / (2.0 * pos)).clamp(20.0, 0.45 * sr);
        let fz = (fp * g).clamp(10.0, 0.45 * sr);
        let (wp, wz) = ((pi * fp / sr).tan(), (pi * fz / sr).tan());
        self.b0 = (1.0 + wz) / (1.0 + wp);
        self.b1 = (wz - 1.0) / (1.0 + wp);
        self.a1 = (wp - 1.0) / (1.0 + wp);
        // contact: a raised cosine of the extra width, unit gain at DC
        self.old = self.kern;
        self.old_taps = self.taps;
        self.taps = self.taps_for(hardness);
        let n = self.taps;
        if n > 0 {
            let w: Vec<f32> = (0..n).map(|k| 0.5 - 0.5 * (2.0 * pi * (k as f32 + 0.5) / n as f32).cos()).collect();
            let sum: f32 = w.iter().sum();
            for (k, v) in w.iter().enumerate() {
                self.kern[k] = v / sum;
            }
        }
        self.have = self.want;
    }

    fn fir(hist: &[f32; MAX_TAPS], at: usize, kern: &[f32; MAX_TAPS], taps: usize) -> f32 {
        if taps == 0 {
            return hist[at];
        }
        let mut y = 0.0;
        for (k, c) in kern.iter().take(taps).enumerate() {
            y += c * hist[(at + MAX_TAPS - k) & (MAX_TAPS - 1)];
        }
        y
    }

    /// The block through the hand (in place).
    pub fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        let mut fading = false;
        if self.want != self.have {
            self.redesign();
            fading = self.taps != self.old_taps;
        }
        let n = l.len().min(r.len());
        for f in 0..n {
            let t = (f + 1) as f32 / n as f32;
            for (c, x) in [&mut l[f], &mut r[f]].into_iter().enumerate() {
                self.hist[c][self.at] = *x;
                let mut y = Self::fir(&self.hist[c], self.at, &self.kern, self.taps);
                if fading {
                    let y_old = Self::fir(&self.hist[c], self.at, &self.old, self.old_taps);
                    y = y_old + (y - y_old) * t;
                }
                let z = self.b0 * y + self.b1 * self.x1[c] - self.a1 * self.y1[c];
                self.x1[c] = y;
                self.y1[c] = z;
                *x = z;
            }
            self.at = (self.at + 1) & (MAX_TAPS - 1);
        }
    }
}

/// The instrument on the audio thread.
pub(crate) struct InstSlot {
    pub dev: Arc<PluginDev>,
    proc: Option<Box<Processor>>,
    voices: [Voice; STRINGS],
    tone: Tone,
    mute: PalmMute,
    sr: f32,
}

impl InstSlot {
    pub fn new(dev: Arc<PluginDev>, sr: f32) -> Self {
        let proc = dev.take_proc();
        Self { dev, proc, voices: [Voice::default(); STRINGS], tone: Tone::new(sr), mute: PalmMute::new(sr), sr }
    }

    fn send(&mut self, offset: usize, on: bool, note: u8, vel: f32) {
        if let Some(p) = self.proc.as_mut() {
            p.note(offset, on, note, vel);
        }
    }

    fn release(&mut self, offset: usize, string: usize) {
        let v = &mut self.voices[string];
        v.hammer = None;
        v.off_at = None;
        if let Some(n) = v.note.take() {
            v.env *= 0.3;
            self.send(offset, false, n, 0.0);
        }
    }

    /// Pluck `string` fretted at `semis`, at point `pos` (from the bridge)
    /// with `hardness` (0 finger .. 1 pick). `palm` 0..1 mutes it with the hand.
    #[allow(clippy::too_many_arguments)]
    pub fn pluck(&mut self, offset: usize, now: u64, string: usize, semis: f32, amp: f32, pos: f32, hardness: f32, palm: f32) {
        if string >= STRINGS {
            return;
        }
        self.release(offset, string);
        self.mute.mark(offset, palm);
        self.tone.set(pos, hardness);
        let mut vel = velocity(amp);
        let mut off_at = None;
        if palm > 0.01 {
            // the hand takes a little off the pick (the choke is PalmMute's)
            vel *= 1.0 - 0.1 * palm;
            // the note itself ends once the choke has done its work, freeing
            // the instrument's voice: 0.12 s (full mute) to 0.6 s
            off_at = Some(now + ((0.12 + 0.48 * (1.0 - palm)) * self.sr) as u64);
        }
        let note = note_of(string, semis);
        self.send(offset, true, note, vel);
        self.voices[string] = Voice { note: Some(note), off_at, hammer: None, env: vel };
    }

    /// The string is stopped.
    pub fn damp(&mut self, offset: usize, string: usize) {
        if string < STRINGS {
            self.release(offset, string);
        }
    }

    /// The left hand moved on `string` to `semis`. `legato`: the string keeps
    /// sounding at the new pitch (a hammer-on or pull-off, at the level it had
    /// decayed to) unless a pluck comes first; otherwise it just stops.
    pub fn refret(&mut self, offset: usize, now: u64, string: usize, semis: f32, legato: bool) {
        if string >= STRINGS {
            return;
        }
        let note = note_of(string, semis);
        let v = self.voices[string];
        let Some(old) = v.note else { return };
        if old == note {
            return;
        }
        self.release(offset, string);
        let vel = v.env * HAMMER_VEL;
        if legato && vel >= HAMMER_MIN {
            let at = now + (HAMMER_WAIT * self.sr) as u64;
            self.voices[string].hammer = Some((at, note, vel));
        }
    }

    /// The hand rests on the strings (`palm` 0..1): notes ringing without an
    /// end yet get one, as a palm-muted pluck would.
    pub fn palm_mute(&mut self, now: u64, palm: f32) {
        self.mute.set_palm(palm);
        if palm <= 0.01 {
            return;
        }
        let end = now + ((0.12 + 0.48 * (1.0 - palm)) * self.sr) as u64;
        for v in &mut self.voices {
            if v.note.is_some() && v.off_at.is_none() && v.hammer.is_none() {
                v.off_at = Some(end);
            }
        }
    }

    /// The note `string` is sounding, if any.
    pub fn sounding(&self, string: usize) -> Option<u8> {
        self.voices.get(string).and_then(|v| v.note)
    }

    /// Hammer-ons and palm-mute releases due at sample time `now`.
    pub fn tick(&mut self, offset: usize, now: u64) {
        for s in 0..STRINGS {
            let v = self.voices[s];
            if let Some((at, note, vel)) = v.hammer {
                if now >= at {
                    self.send(offset, true, note, vel);
                    // under the palm it is muted like a plucked note
                    let palm = self.mute.palm;
                    let off_at = (palm > 0.01).then(|| now + ((0.12 + 0.48 * (1.0 - palm)) * self.sr) as u64);
                    self.voices[s] = Voice { note: Some(note), off_at, hammer: None, env: vel };
                }
            } else if v.off_at.is_some_and(|t| now >= t) {
                self.release(offset, s);
            }
        }
    }

    /// Every string stops (playback ended, the source changes).
    pub fn all_off(&mut self, offset: usize) {
        for s in 0..STRINGS {
            self.release(offset, s);
        }
    }

    /// The instrument's sound for the block (silence until it is running).
    /// `l`, `r` are written over.
    pub fn render(&mut self, l: &mut [f32], r: &mut [f32]) {
        if self.proc.is_none() {
            self.proc = self.dev.take_proc();
        }
        let fall = (-(l.len() as f32) / (1.2 * self.sr)).exp();
        for v in &mut self.voices {
            v.env *= fall;
        }
        match self.proc.as_mut() {
            Some(p) => {
                l.fill(0.0);
                r.fill(0.0);
                p.process(l, r);
                self.tone.process(l, r);
                self.mute.process(l, r);
            }
            None => {
                l.fill(0.0);
                r.fill(0.0);
            }
        }
    }

    /// A rough level per string for the meters (the string model's scale).
    pub fn level(&self, string: usize) -> f32 {
        self.voices[string].env * 0.003
    }
}

impl Drop for InstSlot {
    fn drop(&mut self) {
        if let Some(mut p) = self.proc.take() {
            // let go of everything so a later return doesn't find hung notes
            for v in &self.voices {
                if let Some(n) = v.note {
                    p.note(0, false, n, 0.0);
                }
            }
            let (mut l, mut r) = ([0.0f32; 32], [0.0f32; 32]);
            p.process(&mut l, &mut r);
            self.dev.give_back(p);
        }
    }
}

// ---------------------------------------------------------------------------
// the UI side: which instrument, its state, its file
// ---------------------------------------------------------------------------

/// The chosen instrument on the UI thread: picks it, keeps it running and
/// following its editor, saves it to `source_guitar.cfg`, and lets the old
/// one go only once the audio thread has given it back.
pub struct SourceHost {
    // Keep the saved instrument for a later run if the destination PC
    // doesn't have the plugin or its sample library installed yet.
    unavailable: bool,
    dev: Option<Arc<PluginDev>>,
    /// Knob atomics for the device (an instrument shows no knobs, but the
    /// plugin device keeps its parameters there).
    params: Params,
    retired: Vec<Arc<PluginDev>>,
}

impl Default for SourceHost {
    fn default() -> Self {
        Self { unavailable: false, dev: None, params: Params::new(&DeviceState::new(Kind::Plugin, true, &[])), retired: Vec::new() }
    }
}

impl SourceHost {
    fn path() -> Option<std::path::PathBuf> {
        crate::portable::config_path("source_guitar.cfg")
    }

    /// The saved choice, put on `shared` (an instrument that can't be
    /// loaded leaves the string models playing; its reason is returned).
    pub fn load(shared: &GuitarShared) -> (Self, Option<String>) {
        let mut host = Self::default();
        let saved = Self::path().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| parse_source(&t));
        let err = match saved {
            Some((mut st, knobs)) => {
                let relocate = if st.name.eq_ignore_ascii_case("sfizz") {
                    crate::portable::Home::current()
                        .and_then(|home| crate::portable::relocate_sfizz(&home, &mut st.comp))
                        .map_err(|e| e.to_string())
                } else { Ok(()) };
                relocate.and_then(|()| host.start(shared, &st, &knobs)).err()
            }
            None => None,
        };
        host.unavailable = err.is_some();
        (host, err)
    }

    fn start(&mut self, shared: &GuitarShared, st: &PluginState, knobs: &[f32; MAX_KNOBS]) -> Result<(), String> {
        let (dev, start) = PluginDev::new(st, knobs);
        if !dev.loaded() {
            return Err(format!("{}: {}", st.name, dev.error().unwrap_or_default()));
        }
        for (k, v) in start.iter().enumerate() {
            self.params.set_knob(k, *v);
        }
        self.retire();
        let dev = Arc::new(dev);
        shared.set_source(Some(dev.clone()));
        self.dev = Some(dev);
        Ok(())
    }

    fn retire(&mut self) {
        if let Some(old) = self.dev.take() {
            self.retired.push(old);
        }
    }

    /// Play through `info` (None: the string models). The caller closes the
    /// old instrument's window first.
    pub fn set(&mut self, shared: &GuitarShared, info: Option<&PluginInfo>) -> Result<(), String> {
        match info {
            Some(info) => self.start(shared, &PluginState::from_info(info), &[0.5; MAX_KNOBS])?,
            None => {
                self.retire();
                shared.set_source(None);
            }
        }
        self.unavailable = false;
        self.save();
        Ok(())
    }

    /// The instrument playing, if one is.
    pub fn current(&self) -> Option<&Arc<PluginDev>> {
        self.dev.as_ref()
    }

    /// Once per UI frame. True when the instrument's editor changed something.
    pub fn service(&mut self, sr: f32) -> bool {
        // a replaced instrument goes once the audio thread is done with it
        self.retired.retain(|d| !(d.idle() && Arc::strong_count(d) == 1));
        match &self.dev {
            Some(d) => d.service(sr, &self.params),
            None => false,
        }
    }

    /// Write the choice (and the instrument's own state) to its file.
    pub fn save(&self) {
        let _ = self.try_save();
    }

    pub fn try_save(&self) -> std::io::Result<()> {
        if self.unavailable { return Ok(()); }
        let line = match &self.dev {
            Some(d) => source_line(&d.state(), &std::array::from_fn(|k| self.params.knob(k))),
            None => "source model".to_owned(),
        };
        let path = Self::path().ok_or_else(|| std::io::Error::other("Missing config directory"))?;
        std::fs::write(path, line + "\n")
    }
}

/// `source vst ...` for an instrument (the pedalboard's device line).
pub fn source_line(st: &PluginState, knobs: &[f32; MAX_KNOBS]) -> String {
    let d = DeviceState { kind: Kind::Plugin, on: true, knobs: *knobs, plugin: Some(Box::new(st.clone())) };
    device_line("source", &d)
}

/// The instrument in a saved source file; None for the string models.
pub fn parse_source(text: &str) -> Option<(PluginState, [f32; MAX_KNOBS])> {
    let rest = text.lines().find_map(|l| l.trim().strip_prefix("source "))?;
    let d = parse_device(rest)?;
    let st = d.plugin?;
    Some((*st, d.knobs))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_source_choice_survives_a_save() {
        let st = PluginState {
            path: r"C:\plugins\sfizz.vst3".into(),
            cid: "0123456789ABCDEF0123456789ABCDEF".into(),
            name: "sfizz; the = sampler".into(),
            vendor: "SFZTools".into(),
            comp: vec![1, 2, 3, 250],
            ..Default::default()
        };
        let line = source_line(&st, &[0.5; MAX_KNOBS]);
        let (back, knobs) = parse_source(&format!("{line}\n")).unwrap();
        assert_eq!(back.name, st.name);
        assert_eq!(back.path, st.path);
        assert_eq!(back.cid, st.cid);
        assert_eq!(back.comp, st.comp);
        assert_eq!(knobs[0], 0.5);
        assert!(parse_source("source model\n").is_none());
        assert!(parse_source("").is_none());
    }

    #[test]
    fn strings_and_frets_make_the_right_notes() {
        assert_eq!(note_of(0, 0.0), 40); // E2
        assert_eq!(note_of(5, 0.0), 64); // E4
        assert_eq!(note_of(1, 3.0), 48); // C3 on the A string
        assert_eq!(note_of(4, 1.0), 60); // C4 on the B string
        assert_eq!(note_of(0, 2.4), 42);
        assert_eq!(note_of(9, 0.0), 64); // out of range: the top string
    }

    /// A slot whose plugin isn't there: the voices still keep track.
    fn bare_slot() -> InstSlot {
        let st = PluginState { path: "nowhere.vst3".into(), cid: "00".repeat(16), name: "none".into(), ..Default::default() };
        let (dev, _) = PluginDev::new(&st, &[0.5; MAX_KNOBS]);
        InstSlot::new(Arc::new(dev), 48000.0)
    }

    #[test]
    fn voices_follow_plucks_frets_and_damping() {
        let mut s = bare_slot();
        s.pluck(0, 0, 1, 3.0, 0.8, 0.2, 1.0, 0.0);
        assert_eq!(s.sounding(1), Some(48));
        // a re-pluck at another fret replaces the note
        s.pluck(0, 100, 1, 5.0, 0.8, 0.2, 1.0, 0.0);
        assert_eq!(s.sounding(1), Some(50));
        // a score's fret under the ringing string: a hammer-on after a moment
        s.refret(0, 1000, 1, 7.0, true);
        assert_eq!(s.sounding(1), None);
        s.tick(0, 1001);
        assert_eq!(s.sounding(1), None);
        s.tick(0, 1000 + (HAMMER_WAIT * 48000.0) as u64);
        assert_eq!(s.sounding(1), Some(52));
        // ...unless a pluck comes first (the usual fret-then-pick)
        s.refret(0, 5000, 1, 8.0, true);
        s.pluck(0, 5100, 1, 8.0, 0.8, 0.2, 1.0, 0.0);
        s.tick(0, 9000);
        assert_eq!(s.sounding(1), Some(53));
        // a chord change from the keys just lifts the note
        s.refret(0, 9000, 1, 0.0, false);
        assert_eq!(s.sounding(1), None);
        // a damp stops it
        s.pluck(0, 10000, 0, 0.0, 0.8, 0.2, 1.0, 0.0);
        s.damp(0, 0);
        assert_eq!(s.sounding(0), None);
    }

    #[test]
    fn palm_mute_lets_go_early() {
        let mut s = bare_slot();
        s.pluck(0, 0, 0, 0.0, 0.8, 0.2, 1.0, 1.0);
        s.tick(0, 4800);
        assert_eq!(s.sounding(0), Some(40));
        s.tick(0, (0.13 * 48000.0) as u64);
        assert_eq!(s.sounding(0), None);
        // a ringing chord stops once the hand comes down
        s.pluck(0, 0, 2, 2.0, 0.8, 0.2, 1.0, 0.0);
        s.tick(0, 48000);
        assert_eq!(s.sounding(2), Some(52));
        s.palm_mute(48000, 1.0);
        s.tick(0, 48000 + (0.13 * 48000.0) as u64);
        assert_eq!(s.sounding(2), None);
    }

    /// Gain (dB) of `tone` for a sine at `hz`, once settled.
    fn tone_gain(tone: &mut Tone, hz: f32) -> f32 {
        let n = 48000 / 2;
        let x: Vec<f32> = (0..n).map(|i| (std::f32::consts::TAU * hz * i as f32 / 48000.0).sin()).collect();
        let mut y = Vec::new();
        for c in x.chunks(480) {
            let (mut l, mut r) = (c.to_vec(), c.to_vec());
            tone.process(&mut l, &mut r);
            assert_eq!(l, r);
            y.extend(l);
        }
        rms_db(&y[n / 2..]) - rms_db(&x[n / 2..])
    }

    #[test]
    fn tone_follows_the_pick_and_the_pluck_point() {
        // as the samples were played: nothing changes
        let mut t = Tone::new(48000.0);
        let x: Vec<f32> = (0..960).map(|i| ((i * 7919) % 1000) as f32 / 500.0 - 1.0).collect();
        let (mut l, mut r) = (x.clone(), x.clone());
        t.set(POS_REF, 1.0);
        t.process(&mut l, &mut r);
        assert!(l.iter().zip(&x).all(|(a, b)| (a - b).abs() < 1e-5));
        let tone = |pos: f32, hardness: f32, hz: f32| {
            let mut t = Tone::new(48000.0);
            t.set(pos, hardness);
            tone_gain(&mut t, hz)
        };
        // near the bridge: the bass goes (sin(πβ)), the treble stays
        let (lo, hi) = (tone(0.03, 1.0, 100.0), tone(0.03, 1.0, 5000.0));
        assert!(lo < -10.0 && hi.abs() < 1.5, "bridge: {lo:.1} dB at 100 Hz, {hi:.1} dB at 5 kHz");
        // near the neck: fuller bass
        let (lo, hi) = (tone(0.45, 1.0, 100.0), tone(0.45, 1.0, 5000.0));
        assert!((2.0..6.0).contains(&lo) && hi.abs() < 1.0, "neck: {lo:.1} dB at 100 Hz, {hi:.1} dB at 5 kHz");
        // a fingertip: warm, the treble rounded off
        let (lo, mid, hi) = (tone(POS_REF, 0.0, 100.0), tone(POS_REF, 0.0, 1000.0), tone(POS_REF, 0.0, 2500.0));
        assert!(lo.abs() < 0.5 && mid < -4.0 && hi < -15.0, "finger: {lo:.1} / {mid:.1} / {hi:.1} dB at 100 Hz / 1 kHz / 2.5 kHz");
        // halfway: in between
        let half = tone(POS_REF, 0.5, 1000.0);
        assert!(half > mid + 2.0 && half < -0.5, "half pick: {half:.1} dB at 1 kHz");
    }

    #[test]
    fn a_fret_from_the_keys_keeps_the_string_sounding() {
        let mut s = bare_slot();
        let block = |s: &mut InstSlot, secs: f32| {
            for _ in 0..(secs * 100.0) as usize {
                let (mut l, mut r) = ([0.0f32; 480], [0.0f32; 480]);
                s.render(&mut l, &mut r);
            }
        };
        s.pluck(0, 0, 1, 3.0, 0.8, 0.2, 1.0, 0.0);
        block(&mut s, 1.0);
        let env = s.voices[1].env;
        // a scale key under the ringing string: the new note, as loud as the string still is
        s.refret(0, 48000, 1, 5.0, true);
        let (_, note, vel) = s.voices[1].hammer.expect("a hammer-on");
        assert_eq!(note, 50);
        assert!((vel - env * HAMMER_VEL).abs() < 1e-6 && env < 0.6 * velocity(0.8));
        s.tick(0, 48000 + (HAMMER_WAIT * 48000.0) as u64);
        assert_eq!(s.sounding(1), Some(50));
        // a string that has died away doesn't come back
        block(&mut s, 6.0);
        s.refret(0, 400000, 1, 7.0, true);
        assert!(s.voices[1].hammer.is_none() && s.sounding(1).is_none());
    }

    /// `secs` of a steady bright sound (noise) through `m`, a block at a
    /// time, with `pluck` = Some(palm) marking a pluck at the start.
    fn through(m: &mut PalmMute, secs: f32, pluck: Option<f32>) -> Vec<f32> {
        let mut seed = 12345u32;
        let mut out = Vec::new();
        let mut first = true;
        while out.len() < (secs * 48000.0) as usize {
            let mut l: Vec<f32> = (0..480)
                .map(|_| {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    (seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5
                })
                .collect();
            let mut r = l.clone();
            if first {
                if let Some(p) = pluck {
                    m.mark(0, p);
                }
                first = false;
            }
            m.process(&mut l, &mut r);
            assert_eq!(l, r);
            out.extend(l);
        }
        out
    }

    fn rms_db(x: &[f32]) -> f32 {
        10.0 * (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).max(1e-20).log10()
    }

    /// Share of the sound above ~1.5 kHz (sample-to-sample differences).
    fn bright_db(x: &[f32]) -> f32 {
        let d: Vec<f32> = x.windows(2).map(|w| w[1] - w[0]).collect();
        rms_db(&d) - rms_db(x)
    }

    #[test]
    fn palm_mute_chokes_and_darkens_the_instrument() {
        let ms = |t: f32| (t * 48.0) as usize;
        // an open pluck: the sound is untouched
        let open = through(&mut PalmMute::new(48000.0), 0.5, Some(0.0));
        let reference = through(&mut PalmMute::new(48000.0), 0.5, None);
        assert_eq!(open, reference);

        // a palm-muted pluck: the attack gets through, then it dies and dulls
        let mut m = PalmMute::new(48000.0);
        let muted = through(&mut m, 0.5, Some(1.0));
        let attack = rms_db(&muted[..ms(10.0)]);
        let ref_attack = rms_db(&reference[..ms(10.0)]);
        assert!(attack > ref_attack - 10.0, "attack {attack:.1} vs {ref_attack:.1} dB");
        let at_100 = rms_db(&muted[ms(95.0)..ms(105.0)]) - attack;
        let at_250 = rms_db(&muted[ms(245.0)..ms(255.0)]) - attack;
        assert!(at_100 < -15.0 && at_250 < -40.0, "{at_100:.1} dB at 0.1 s, {at_250:.1} dB at 0.25 s");
        let dull = bright_db(&muted[ms(40.0)..ms(100.0)]);
        let bright = bright_db(&reference[ms(40.0)..ms(100.0)]);
        assert!(dull < bright - 10.0, "brightness {dull:.1} vs {bright:.1} dB");

        // lifting the hand doesn't bring the choked sound back...
        m.set_palm(0.0);
        let after = through(&mut m, 0.2, None);
        assert!(rms_db(&after) < rms_db(&reference) - 60.0);
        // ...the next plain pluck does
        let again = through(&mut m, 0.3, Some(0.0));
        assert!((rms_db(&again[ms(50.0)..]) - rms_db(&reference[ms(50.0)..])).abs() < 0.1);

        // the hand coming down on ringing strings chokes them at once
        let mut m = PalmMute::new(48000.0);
        through(&mut m, 0.2, Some(0.0));
        m.set_palm(1.0);
        let choked = through(&mut m, 0.3, None);
        let fall = rms_db(&choked[ms(140.0)..ms(150.0)]) - rms_db(&choked[..ms(5.0)]);
        assert!(fall < -30.0, "{fall:.1} dB after 0.14 s");
    }

    /// The engine through a real instrument, if one is installed.
    #[test]
    fn a_real_instrument_plays_the_guitar() {
        use crate::guitar::engine::{Event, GuitarEngine};
        let Some(info) = crate::guitar::plugdev::known_instruments().into_iter().next() else {
            eprintln!("no VST3 instrument found; skipped");
            return;
        };
        let shared = Arc::new(GuitarShared::default());
        let (dev, _) = PluginDev::new(&PluginState::from_info(&info), &[0.5; MAX_KNOBS]);
        assert!(dev.loaded(), "{}: {:?}", info.name, dev.error());
        let dev = Arc::new(dev);
        let params = Params::new(&DeviceState::new(Kind::Plugin, true, &[]));
        dev.service(48000.0, &params);
        shared.set_source(Some(dev.clone()));
        let mut engine = GuitarEngine::new(48000.0);
        let mut run = |secs: f32| {
            let mut out = Vec::new();
            for _ in 0..(secs * 100.0) as usize {
                let mut buf = vec![0.0f32; 960];
                engine.render(&shared, &mut buf, 2);
                out.extend(buf);
            }
            (out.iter().map(|v| v * v).sum::<f32>() / out.len() as f32).sqrt()
        };
        let quiet = run(0.3);
        for i in 0..STRINGS {
            shared.send(Event::Pluck { string: i, amp: 0.9, pos: 0.2, hardness: 0.9, delay: i as f32 * 0.01 });
        }
        let playing = run(0.5);
        for i in 0..STRINGS {
            shared.send(Event::Damp { string: i, delay: 0.0 });
        }
        run(1.5);
        let after = run(0.5);
        // a muted string's pluck: no note, the string model's short dead thud
        shared.dead[0].store(true, std::sync::atomic::Ordering::Relaxed);
        run(0.05);
        shared.send(Event::Pluck { string: 0, amp: 0.9, pos: 0.2, hardness: 0.9, delay: 0.0 });
        let thud = run(0.06);
        run(0.5);
        let after_thud = run(0.3);
        eprintln!("{}: quiet {quiet:.5} playing {playing:.4} after {after:.5} thud {thud:.5} after it {after_thud:.5}", info.name);
        assert!(quiet < 1e-3, "sound before any note");
        assert!(playing > 0.01, "the strum made no sound");
        assert!(after < playing * 0.1, "notes kept sounding after the damping");
        assert!(thud > 3.0 * after.max(1e-5), "a muted string's pluck made no thud");
        assert!(after_thud < thud * 0.1, "the thud rang on");
        drop(engine);
        shared.set_source(None);
        drop(dev);
        // some instruments (sfizz) abort the process at exit unless told first
        crate::vsthost::shutdown();
    }

    #[test]
    fn velocity_follows_strength_and_pick() {
        assert!(velocity(1.0) > velocity(0.5));
        assert!(velocity(5.0) <= 1.0);
        assert!(velocity(0.0) > 0.0);
    }
}
