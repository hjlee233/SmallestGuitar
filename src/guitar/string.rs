//! Plucked string: a single-loop digital waveguide per polarization
//! (Jaffe-Smith extended Karplus-Strong, Karjalainen/Välimäki style).
//!
//! ```text
//!   excitation ──(+)──► delay ──► loss filter ──► dispersion allpass ──┐
//!                ▲                                                     │
//!                └──────────── bridge coupling (vertical only) ◄───────┘
//! ```
//! * The **vertical** polarization (perpendicular to the top) drives the
//!   bridge hard: it is loud and decays fast. The **horizontal** one barely
//!   moves the top, so it is quiet and rings on. Together they give the
//!   typical two-stage decay; a tiny detuning between them gives beating.
//! * The loss filter is a one-pole low-pass fitted to two decay times
//!   (at the fundamental and at 3 kHz), so the tone darkens as it fades.
//! * Two first-order allpasses add stiffness dispersion (partials slightly
//!   sharp), and their delay is compensated so every fret stays in tune.
//! * A pluck loads one period of a zero-mean two-level wave whose step sits
//!   at the plucking point (the comb filter of the pluck position), rounded
//!   by the width of the pick or fingertip.

use std::f32::consts::PI;

use crate::dsp::{DelayLine, Rng};
use crate::music::midi_to_hz;

#[derive(Clone, Copy, Debug)]
pub struct GuitarStringSpec {
    pub name: &'static str,
    pub open_midi: i32,
    /// Decay time (s, -60 dB) of the vertical polarization near the fundamental.
    pub t60_low: f32,
    /// Decay time at [`HIGH_F`].
    pub t60_high: f32,
    /// First-order allpass coefficient for dispersion (more negative = stiffer).
    pub disp: f32,
    /// Bridge drive. Balances the strings' loudness against the body
    /// response (the G string's fundamental sits on the 195 Hz top mode).
    pub drive: f32,
}

/// Frequency of the second decay-time fit point.
pub const HIGH_F: f32 = 3000.0;
/// Horizontal polarization: decays this much slower...
pub const HORIZONTAL_T60: f32 = 2.2;
/// ...and is tuned this many cents higher (bridge admittance differs).
pub const HORIZONTAL_CENTS: f32 = 1.4;

/// Standard tuning E2 A2 D3 G3 B3 E4, light phosphor-bronze steel set
/// (wound E A D G, plain steel B e). Steel keeps its upper partials ringing
/// far longer than nylon (3 kHz T60 of 1.4-2.4 s instead of a few tenths),
/// and its stiffness stretches the partials audibly.
pub const GUITAR_STRINGS: [GuitarStringSpec; 6] = [
    GuitarStringSpec { name: "E", open_midi: 40, t60_low: 9.0, t60_high: 1.4, disp: -0.42, drive: 1.65 },
    GuitarStringSpec { name: "A", open_midi: 45, t60_low: 8.0, t60_high: 1.5, disp: -0.38, drive: 1.10 },
    GuitarStringSpec { name: "D", open_midi: 50, t60_low: 7.0, t60_high: 1.7, disp: -0.34, drive: 1.40 },
    GuitarStringSpec { name: "G", open_midi: 55, t60_low: 6.0, t60_high: 1.9, disp: -0.30, drive: 0.80 },
    GuitarStringSpec { name: "B", open_midi: 59, t60_low: 5.5, t60_high: 2.2, disp: -0.22, drive: 1.45 },
    GuitarStringSpec { name: "e", open_midi: 64, t60_low: 5.0, t60_high: 2.4, disp: -0.18, drive: 1.35 },
];

/// Longest delay a string needs (open low E plus room for detuning).
fn max_period(sr: f32) -> usize {
    (sr / midi_to_hz(39.0)) as usize + 16
}

/// First-order allpass (c + z^-1) / (1 + c z^-1).
#[derive(Clone, Copy, Default)]
struct Allpass {
    c: f32,
    x1: f32,
    y1: f32,
}

impl Allpass {
    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        let y = self.c * x + self.x1 - self.c * self.y1;
        self.x1 = x;
        self.y1 = y;
        y
    }
}

/// Phase delay (samples) of the allpass at angular frequency `w`.
pub fn allpass_phase_delay(c: f32, w: f32) -> f32 {
    let phase = (-w.sin()).atan2(c + w.cos()) - (-c * w.sin()).atan2(1.0 + c * w.cos());
    -phase / w
}

/// One-pole loss filter y = g (1-a) x + a y[n-1], fitted so that one trip
/// round the loop loses what the decay times `t_low` (near f0) and `t_high`
/// (at [`HIGH_F`]) ask for. Returns (g, a).
pub fn fit_loss(f0: f32, t_low: f32, t_high: f32, sr: f32) -> (f32, f32) {
    let w0 = 2.0 * PI * f0 / sr;
    let w1 = 2.0 * PI * HIGH_F.min(sr * 0.4) / sr;
    // loop gains per period at both frequencies
    let g0 = 10f32.powf(-3.0 / (t_low * f0));
    let g1 = 10f32.powf(-3.0 / (t_high.min(t_low) * f0));
    let r = (g1 / g0).clamp(1e-3, 0.999_999);
    // |H(w1)| / |H(0)| = r  ->  (1-r^2) a^2 - 2 (1 - r^2 cos w1) a + (1-r^2) = 0
    let k = 1.0 - r * r;
    let b = 1.0 - r * r * w1.cos();
    let a = ((b - (b * b - k * k).max(0.0).sqrt()) / k).clamp(0.0, 0.95);
    let h0 = (1.0 - a) / (1.0 - 2.0 * a * w0.cos() + a * a).sqrt();
    let g = (g0 / h0).min(0.999_95);
    (g, a)
}

struct Polarization {
    line: DelayLine,
    g: f32,
    a: f32,
    lp: f32,
    ap: [Allpass; 2],
    len: f32,
    cents: f32,
    t60_scale: f32,
    /// Extra low-pass for the palm mute.
    mute_lp: f32,
    /// Wave arriving at the bridge this sample.
    pub out: f32,
}

impl Polarization {
    fn new(sr: f32, cents: f32, t60_scale: f32, disp: f32) -> Self {
        Self {
            line: DelayLine::new(max_period(sr)),
            g: 0.99,
            a: 0.1,
            lp: 0.0,
            ap: [Allpass { c: disp, ..Default::default() }; 2],
            len: 100.0,
            cents,
            t60_scale,
            mute_lp: 0.0,
            out: 0.0,
        }
    }
}

pub struct PluckedString {
    pub spec: GuitarStringSpec,
    sr: f32,
    pols: [Polarization; 2],
    /// Current (smoothed) pitch above the open string in semitones.
    pub semis: f32,
    tuned_at: f32,
    exc: Vec<f32>,
    exc_pos: usize,
    exc_len: usize,
    /// Extra loss per trip round the loop from muting (1 = none).
    mute_gain: f32,
    /// Loss per trip while a short damping is active.
    damp_gain: f32,
    /// Current loop period in samples.
    period: f32,
    /// Palm-mute darkening 0..1.
    pub mute_dark: f32,
    /// Samples left of a short left-hand damping (chord changes).
    damp_left: u32,
    /// Running level for the meters.
    pub level: f32,
}

/// Share of a pluck that goes into the (vertical, horizontal) polarizations.
const PLUCK_SPLIT: [f32; 2] = [0.62, 0.78];

impl PluckedString {
    pub fn new(spec: GuitarStringSpec, sr: f32) -> Self {
        let mut s = Self {
            spec,
            sr,
            pols: [
                Polarization::new(sr, 0.0, 1.0, spec.disp),
                Polarization::new(sr, HORIZONTAL_CENTS, HORIZONTAL_T60, spec.disp),
            ],
            semis: 0.0,
            tuned_at: f32::NAN,
            exc: Vec::with_capacity(max_period(sr) + 256),
            exc_pos: 0,
            exc_len: 0,
            mute_gain: 1.0,
            damp_gain: 1.0,
            period: 100.0,
            mute_dark: 0.0,
            damp_left: 0,
            level: 0.0,
        };
        s.tune(0.0);
        s
    }

    pub fn fundamental(&self) -> f32 {
        midi_to_hz(self.spec.open_midi as f32 + self.semis)
    }

    /// Retune both loops for `semis` above the open string (cheap enough to
    /// call while a slide or hammer-on is gliding).
    pub fn tune(&mut self, semis: f32) {
        self.semis = semis;
        if (semis - self.tuned_at).abs() < 1e-4 {
            return;
        }
        self.tuned_at = semis;
        let f_base = self.fundamental();
        self.period = self.sr / f_base;
        for p in &mut self.pols {
            let f = f_base * 2f32.powf(p.cents / 1200.0);
            let w = 2.0 * PI * f / self.sr;
            let (g, a) = fit_loss(f, self.spec.t60_low * p.t60_scale, self.spec.t60_high * p.t60_scale, self.sr);
            p.g = g;
            p.a = a;
            let lp_delay = (a * w.sin()).atan2(1.0 - a * w.cos()) / w;
            let ap_delay: f32 = p.ap.iter().map(|ap| allpass_phase_delay(ap.c, w)).sum();
            p.len = (self.sr / f - lp_delay - ap_delay).clamp(2.0, p.line.max_delay());
        }
    }

    /// Loop gain per trip that makes the string ring down in `t60` seconds.
    fn trip_gain(&self, t60: f32) -> f32 {
        10f32.powf(-3.0 * self.period / (t60 * self.sr))
    }

    /// Extra damping: `t60` (s) of a muted string (infinite = not muted),
    /// `dark` 0..1 how much the muting hand also dulls the tone.
    pub fn set_mute(&mut self, t60: f32, dark: f32) {
        self.mute_gain = if t60.is_finite() { self.trip_gain(t60) } else { 1.0 };
        self.mute_dark = dark;
    }

    /// Damp the string quickly for `seconds` (fingers lifting / touching).
    pub fn damp(&mut self, seconds: f32) {
        self.damp_gain = self.trip_gain(0.02);
        self.damp_left = self.damp_left.max((seconds * self.sr) as u32);
    }

    /// Pluck at relative position `beta` from the bridge (0.03 .. 0.5).
    /// `hardness` 0 = fleshy fingertip, 1 = thin pick.
    pub fn pluck(&mut self, amp: f32, beta: f32, hardness: f32, rng: &mut Rng) {
        // the pick or finger stops what the string was doing
        for p in &mut self.pols {
            p.line.scale(0.35);
            p.lp *= 0.35;
        }
        self.damp_left = 0;
        let period = self.sr / self.fundamental();
        let n = (period.round() as usize).clamp(4, self.exc.capacity() - 128);
        let d = (beta.clamp(0.02, 0.5) * period).round().clamp(1.0, n as f32 - 1.0) as usize;
        let b = d as f32 / n as f32;
        // contact width: ~0.05 ms for a thin pick, ~1.2 ms for a fingertip
        let width_s = 0.0012 * (1.0 - hardness) + 0.00005 * hardness;
        let w = ((width_s * self.sr) as usize).clamp(1, 120);
        self.exc.clear();
        self.exc.resize(n + w, 0.0);
        // two-level wave (zero mean) convolved with a raised-cosine contact
        let norm: f32 = (0..w).map(|k| 0.5 - 0.5 * (2.0 * PI * (k as f32 + 0.5) / w as f32).cos()).sum();
        for k in 0..w {
            let kern = (0.5 - 0.5 * (2.0 * PI * (k as f32 + 0.5) / w as f32).cos()) / norm;
            for i in 0..n {
                let v = if i < d { 1.0 - b } else { -b };
                self.exc[i + k] += v * kern;
            }
        }
        // a little scrape noise as the pick leaves the string
        let noise_amp = 0.12 * hardness;
        for i in 0..(3 * w).min(n) {
            self.exc[i] += noise_amp * rng.bipolar() * (1.0 - i as f32 / (3 * w) as f32);
        }
        let a = amp * (0.92 + 0.16 * rng.unit());
        for x in &mut self.exc {
            *x *= a;
        }
        self.exc_pos = 0;
        self.exc_len = self.exc.len();
    }

    /// First half of a sample: waves coming back around both loops (after
    /// loss and dispersion). The engine couples the vertical ones at the bridge.
    #[inline]
    pub fn arrive(&mut self) -> [f32; 2] {
        let mut y = [0.0; 2];
        for (k, p) in self.pols.iter_mut().enumerate() {
            let x = p.line.read(p.len);
            p.out = x;
            p.lp = p.g * (1.0 - p.a) * x + p.a * p.lp;
            let mut v = p.lp;
            for ap in &mut p.ap {
                v = ap.tick(v);
            }
            y[k] = v;
        }
        y
    }

    /// Second half: feed the loops (plus any excitation in progress).
    #[inline]
    pub fn depart(&mut self, y: [f32; 2]) {
        let e = if self.exc_pos < self.exc_len {
            let v = self.exc[self.exc_pos];
            self.exc_pos += 1;
            v
        } else {
            0.0
        };
        let mut gain = self.mute_gain;
        if self.damp_left > 0 {
            self.damp_left -= 1;
            gain *= self.damp_gain;
        }
        let dark = self.mute_dark;
        for (k, p) in self.pols.iter_mut().enumerate() {
            let mut v = y[k];
            if dark > 0.0 {
                p.mute_lp += 0.25 * (v - p.mute_lp);
                v += dark * (p.mute_lp - v);
            }
            p.line.push(v * gain + e * PLUCK_SPLIT[k]);
        }
        let o = self.pols[0].out.abs() + 0.3 * self.pols[1].out.abs();
        self.level = o + (self.level - o) * 0.9995;
    }

    /// Bridge drive of (vertical, horizontal) this sample.
    #[inline]
    pub fn bridge(&self) -> (f32, f32) {
        (self.pols[0].out, self.pols[1].out)
    }

    /// Phase delay of the whole loop at `f` (samples), for the tuning test.
    #[cfg(test)]
    pub fn loop_delay(&self, pol: usize, f: f32) -> f32 {
        let p = &self.pols[pol];
        let w = 2.0 * PI * f / self.sr;
        p.len + (p.a * w.sin()).atan2(1.0 - p.a * w.cos()) / w + p.ap.iter().map(|ap| allpass_phase_delay(ap.c, w)).sum::<f32>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loss_fit_hits_both_decay_times() {
        let sr = 48000.0;
        let f0 = 110.0;
        let (g, a) = fit_loss(f0, 7.0, 0.6, sr);
        let mag = |f: f32| {
            let w = 2.0 * PI * f / sr;
            g * (1.0 - a) / (1.0 - 2.0 * a * w.cos() + a * a).sqrt()
        };
        // per-period gain -> T60
        let t60 = |f: f32| -3.0 / (f0 * mag(f).log10());
        assert!((t60(f0) - 7.0).abs() < 0.05, "T60(f0) = {}", t60(f0));
        assert!((t60(HIGH_F) - 0.6).abs() < 0.05, "T60(3k) = {}", t60(HIGH_F));
        assert!(mag(0.0) < 1.0);
    }

    #[test]
    fn loop_delay_matches_the_period_on_every_fret() {
        let sr = 48000.0;
        for spec in GUITAR_STRINGS {
            let mut s = PluckedString::new(spec, sr);
            for fret in [0.0, 1.0, 5.0, 12.0, 19.0] {
                s.tune(fret);
                for pol in 0..2 {
                    let cents = if pol == 1 { HORIZONTAL_CENTS } else { 0.0 };
                    let f = s.fundamental() * 2f32.powf(cents / 1200.0);
                    let err = s.loop_delay(pol, f) - sr / f;
                    assert!(err.abs() < 1e-2, "{} fret {fret}: {err}", spec.name);
                }
            }
        }
    }

    #[test]
    fn dispersion_makes_upper_partials_sharp() {
        // a stiff string's loop is shorter at high frequency
        let c = GUITAR_STRINGS[0].disp;
        let low = allpass_phase_delay(c, 0.01);
        let high = allpass_phase_delay(c, 1.0);
        assert!(high < low);
    }
}
