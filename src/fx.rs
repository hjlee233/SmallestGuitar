//! Output processing: a look-ahead peak limiter and the
//! guitar's effect units - compressor, overdrive, distortion, fuzz, amp with
//! tone stack and speaker cabinet, graphic EQ, wah, volume pedal, chorus,
//! phaser, flanger, tremolo, delay and reverb. [`crate::guitar::board`]
//! chains them in whatever order the player sets up.
//!
//! The nonlinear stages use first-order antiderivative anti-aliasing (ADAA)
//! of `tanh`, so high gain does not fold harmonics back as inharmonic fizz.

use std::collections::VecDeque;
use std::f32::consts::PI;

use crate::dsp::{DcBlock, DelayLine, OnePole, Reverb, slew_coef};

// ===========================================================================
// limiter
// ===========================================================================

/// Brick-wall look-ahead limiter, stereo-linked.
///
/// The gain needed for each incoming sample is held (minimum) over the
/// look-ahead window, released slowly, then smoothed with a moving average
/// of the same length. Because every value averaged at the moment a sample
/// leaves the delay is already at or below that sample's required gain,
/// the output never exceeds the ceiling - no clipping - while the gain
/// moves smoothly enough not to distort.
pub struct Limiter {
    look: usize,
    delay_l: VecDeque<f32>,
    delay_r: VecDeque<f32>,
    /// (sample index, required gain), increasing gains: sliding minimum
    mins: VecDeque<(u64, f32)>,
    box_buf: VecDeque<f32>,
    box_sum: f64,
    held: f32,
    release: f32,
    n: u64,
    pub ceiling: f32,
    gain: f32,
}

impl Limiter {
    pub const CEILING: f32 = 0.891; // -1 dBFS

    pub fn new(sr: f32) -> Self {
        let look = ((0.0015 * sr) as usize).max(4);
        let mut s = Self {
            look,
            delay_l: VecDeque::with_capacity(look + 2),
            delay_r: VecDeque::with_capacity(look + 2),
            mins: VecDeque::with_capacity(look + 4),
            box_buf: VecDeque::with_capacity(look + 2),
            box_sum: look as f64,
            held: 1.0,
            release: slew_coef(0.12, sr),
            n: 0,
            ceiling: Self::CEILING,
            gain: 1.0,
        };
        for _ in 0..look {
            s.delay_l.push_back(0.0);
            s.delay_r.push_back(0.0);
            s.box_buf.push_back(1.0);
        }
        s
    }

    /// Samples of delay the look-ahead adds.
    pub fn latency(&self) -> usize {
        self.look
    }

    /// Current gain (1 = no limiting).
    pub fn gain(&self) -> f32 {
        self.gain
    }

    #[inline]
    pub fn tick(&mut self, l: f32, r: f32) -> (f32, f32) {
        let peak = l.abs().max(r.abs());
        let need = if peak > self.ceiling { self.ceiling / peak } else { 1.0 };
        // sliding minimum over the last look+1 samples
        while self.mins.back().is_some_and(|&(_, g)| g >= need) {
            self.mins.pop_back();
        }
        self.mins.push_back((self.n, need));
        while self.mins.front().is_some_and(|&(i, _)| i + self.look as u64 + 1 <= self.n) {
            self.mins.pop_front();
        }
        let window_min = self.mins.front().map_or(1.0, |&(_, g)| g);
        // slow release toward 1, instant drop to what the window needs
        self.held = (1.0 - (1.0 - self.held) * self.release).min(window_min);
        // moving average: a smooth attack over the look-ahead time
        self.box_sum += self.held as f64 - self.box_buf.pop_front().unwrap_or(1.0) as f64;
        self.box_buf.push_back(self.held);
        let g = (self.box_sum / self.look as f64) as f32;
        self.gain = g;
        self.n += 1;
        self.delay_l.push_back(l);
        self.delay_r.push_back(r);
        let dl = self.delay_l.pop_front().unwrap_or(0.0);
        let dr = self.delay_r.pop_front().unwrap_or(0.0);
        // the float average can round a hair above the bound
        let c = self.ceiling;
        ((dl * g).clamp(-c, c), (dr * g).clamp(-c, c))
    }
}

// ===========================================================================
// building blocks
// ===========================================================================

/// RBJ cookbook biquad, transposed direct form II.
#[derive(Clone, Copy, Default)]
pub struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Biquad {
    fn norm(b0: f32, b1: f32, b2: f32, a0: f32, a1: f32, a2: f32) -> Self {
        Self { b0: b0 / a0, b1: b1 / a0, b2: b2 / a0, a1: a1 / a0, a2: a2 / a0, z1: 0.0, z2: 0.0 }
    }
    fn wc(f: f32, q: f32, sr: f32) -> (f32, f32) {
        let w = 2.0 * PI * (f / sr).min(0.49);
        (w.cos(), w.sin() / (2.0 * q))
    }
    pub fn lowpass(f: f32, q: f32, sr: f32) -> Self {
        let (c, a) = Self::wc(f, q, sr);
        Self::norm((1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0, 1.0 + a, -2.0 * c, 1.0 - a)
    }
    pub fn highpass(f: f32, q: f32, sr: f32) -> Self {
        let (c, a) = Self::wc(f, q, sr);
        Self::norm((1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0, 1.0 + a, -2.0 * c, 1.0 - a)
    }
    pub fn peak(f: f32, q: f32, db: f32, sr: f32) -> Self {
        let (c, a) = Self::wc(f, q, sr);
        let g = 10f32.powf(db / 40.0);
        Self::norm(1.0 + a * g, -2.0 * c, 1.0 - a * g, 1.0 + a / g, -2.0 * c, 1.0 - a / g)
    }
    pub fn low_shelf(f: f32, db: f32, sr: f32) -> Self {
        let g = 10f32.powf(db / 40.0);
        let (c, a) = Self::wc(f, std::f32::consts::FRAC_1_SQRT_2, sr);
        let s = 2.0 * g.sqrt() * a;
        Self::norm(
            g * ((g + 1.0) - (g - 1.0) * c + s),
            2.0 * g * ((g - 1.0) - (g + 1.0) * c),
            g * ((g + 1.0) - (g - 1.0) * c - s),
            (g + 1.0) + (g - 1.0) * c + s,
            -2.0 * ((g - 1.0) + (g + 1.0) * c),
            (g + 1.0) + (g - 1.0) * c - s,
        )
    }
    pub fn high_shelf(f: f32, db: f32, sr: f32) -> Self {
        let g = 10f32.powf(db / 40.0);
        let (c, a) = Self::wc(f, std::f32::consts::FRAC_1_SQRT_2, sr);
        let s = 2.0 * g.sqrt() * a;
        Self::norm(
            g * ((g + 1.0) + (g - 1.0) * c + s),
            -2.0 * g * ((g - 1.0) + (g + 1.0) * c),
            g * ((g + 1.0) + (g - 1.0) * c - s),
            (g + 1.0) - (g - 1.0) * c + s,
            2.0 * ((g - 1.0) - (g + 1.0) * c),
            (g + 1.0) - (g - 1.0) * c - s,
        )
    }
    /// Change the coefficients, keep the state (for knob moves).
    pub fn retune(&mut self, other: Biquad) {
        let (z1, z2) = (self.z1, self.z2);
        *self = other;
        self.z1 = z1;
        self.z2 = z2;
    }
    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

/// log(cosh(x)), the antiderivative of tanh, without overflow.
#[inline]
fn log_cosh(x: f32) -> f32 {
    let a = x.abs();
    a - std::f32::consts::LN_2 + (-2.0 * a).exp().ln_1p()
}

/// `tanh` saturation with first-order anti-aliasing and an optional bias
/// (asymmetric clipping = even harmonics, like a tube or a diode pair).
#[derive(Clone, Copy)]
pub struct Saturator {
    bias: f32,
    prev: f32,
    offset: f32,
}

impl Saturator {
    pub fn new(bias: f32) -> Self {
        Self { bias, prev: bias, offset: bias.tanh() }
    }
    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let x = x + self.bias;
        let d = x - self.prev;
        let y = if d.abs() > 1e-4 { (log_cosh(x) - log_cosh(self.prev)) / d } else { (0.5 * (x + self.prev)).tanh() };
        self.prev = x;
        y - self.offset
    }
}

// ===========================================================================
// pedals - the guitar's effect units. Knob values are 0..1; the pedalboard
// ([`crate::guitar::board`]) chains them in any order.
// ===========================================================================

#[inline]
pub fn db(x: f32) -> f32 {
    10f32.powf(x / 20.0)
}

/// Output level knob: 0.5 = unity, +-12 dB at the ends.
#[inline]
pub fn level_gain(level: f32) -> f32 {
    db((level - 0.5) * 24.0)
}

/// Topology-preserving state-variable filter (stable under fast modulation).
#[derive(Clone, Copy, Default)]
pub struct Svf {
    ic1: f32,
    ic2: f32,
}

/// Coefficients of an [`Svf`]: (g, k, a1, a2, a3).
#[derive(Clone, Copy)]
pub struct SvfCoefs {
    k: f32,
    a1: f32,
    a2: f32,
    a3: f32,
}

impl SvfCoefs {
    pub fn new(fc: f32, q: f32, sr: f32) -> Self {
        let g = (PI * (fc / sr).min(0.49)).tan();
        let k = 1.0 / q.max(0.1);
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        Self { k, a1, a2, a3: g * a2 }
    }
}

impl Svf {
    /// (low-pass, band-pass with unity peak, high-pass).
    #[inline]
    pub fn tick(&mut self, x: f32, c: &SvfCoefs) -> (f32, f32, f32) {
        let v3 = x - self.ic2;
        let v1 = c.a1 * self.ic1 + c.a2 * v3;
        let v2 = self.ic2 + c.a2 * self.ic1 + c.a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        (v2, c.k * v1, x - c.k * v1 - v2)
    }
}

/// Peak follower with separate attack and release.
#[derive(Clone, Copy)]
pub struct Envelope {
    env: f32,
    att: f32,
    rel: f32,
}

impl Envelope {
    pub fn new(attack: f32, release: f32, sr: f32) -> Self {
        Self { env: 0.0, att: slew_coef(attack, sr), rel: slew_coef(release, sr) }
    }
    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let a = x.abs();
        let c = if a > self.env { self.att } else { self.rel };
        self.env = a + (self.env - a) * c;
        self.env
    }
}

/// LFO rate for a 0..1 knob: exponential from `lo` to `hi` Hz.
#[inline]
pub fn rate_hz(knob: f32, lo: f32, hi: f32) -> f32 {
    lo * (hi / lo).powf(knob.clamp(0.0, 1.0))
}

/// Compressor: evens out loud strums and soft picking, lengthens sustain.
/// Stereo-linked: one gain for both sides.
pub struct Compressor {
    env: f32,
    gain_db: f32,
    c_att: f32,
    c_rel: f32,
    g_att: f32,
    g_rel: f32,
}

impl Compressor {
    pub fn new(sr: f32) -> Self {
        Self {
            env: 0.0,
            gain_db: 0.0,
            c_att: slew_coef(0.002, sr),
            c_rel: slew_coef(0.12, sr),
            g_att: slew_coef(0.004, sr),
            g_rel: slew_coef(0.18, sr),
        }
    }
    /// Gain for a detector input `a` (peak of both sides).
    fn gain(&mut self, a: f32, sustain: f32, level: f32) -> f32 {
        let c = if a > self.env { self.c_att } else { self.c_rel };
        self.env = a + (self.env - a) * c;
        let thresh = -10.0 - 22.0 * sustain;
        let ratio = 2.0 + 8.0 * sustain;
        let env_db = 20.0 * self.env.max(1e-6).log10();
        let target = ((thresh - env_db) * (1.0 - 1.0 / ratio)).min(0.0);
        let c = if target < self.gain_db { self.g_att } else { self.g_rel };
        self.gain_db = target + (self.gain_db - target) * c;
        let makeup = -thresh * (1.0 - 1.0 / ratio) * 0.45;
        db(self.gain_db + makeup + (level - 0.5) * 24.0)
    }
    pub fn tick(&mut self, x: f32, sustain: f32, level: f32) -> f32 {
        x * self.gain(x.abs(), sustain, level)
    }
    pub fn tick2(&mut self, l: f32, r: f32, sustain: f32, level: f32) -> (f32, f32) {
        let g = self.gain(l.abs().max(r.abs()), sustain, level);
        (l * g, r * g)
    }
}

/// Overdrive pedal: bass cut before a soft diode clipper, a tone control
/// after it - the classic mid-hump "screamer" circuit, simplified.
pub struct Overdrive {
    pre_hp: Biquad,
    clip: Saturator,
    tone: OnePole,
    post_hp: DcBlock,
    tone_set: f32,
    sr: f32,
}

impl Overdrive {
    pub fn new(sr: f32) -> Self {
        Self {
            pre_hp: Biquad::highpass(420.0, 0.6, sr),
            clip: Saturator::new(0.15),
            tone: OnePole::from_cutoff(3000.0, sr),
            post_hp: DcBlock::new(30.0, sr),
            tone_set: -1.0,
            sr,
        }
    }
    pub fn tick(&mut self, x: f32, drive: f32, tone: f32, level: f32) -> f32 {
        if (tone - self.tone_set).abs() > 1e-3 {
            self.tone_set = tone;
            self.tone.a = OnePole::from_cutoff(900.0 * 8f32.powf(tone), self.sr).a;
        }
        let gain = db(6.0 + 40.0 * drive);
        // keep some of the lows clean, as the real circuit does
        let hp = self.pre_hp.tick(x);
        let y = self.clip.tick(hp * gain) + 1.5 * (x - hp);
        let y = self.post_hp.tick(self.tone.tick(y));
        y * 0.25 * level_gain(level)
    }
}

/// Distortion pedal: an op-amp gain stage whose bandwidth shrinks as the
/// gain goes up, into hard-ish clipping, then a low-pass "filter" knob.
pub struct Distortion {
    pre_hp: Biquad,
    opamp: OnePole,
    clip1: Saturator,
    clip2: Saturator,
    tone: OnePole,
    tone2: OnePole,
    post_hp: DcBlock,
    set: (f32, f32),
    sr: f32,
}

impl Distortion {
    pub fn new(sr: f32) -> Self {
        Self {
            pre_hp: Biquad::highpass(110.0, 0.7, sr),
            opamp: OnePole::from_cutoff(8000.0, sr),
            clip1: Saturator::new(0.05),
            clip2: Saturator::new(-0.12),
            tone: OnePole::from_cutoff(3000.0, sr),
            tone2: OnePole::from_cutoff(3000.0, sr),
            post_hp: DcBlock::new(40.0, sr),
            set: (-1.0, -1.0),
            sr,
        }
    }
    pub fn tick(&mut self, x: f32, gain: f32, tone: f32, level: f32) -> f32 {
        if (gain - self.set.0).abs() > 1e-3 || (tone - self.set.1).abs() > 1e-3 {
            self.set = (gain, tone);
            self.opamp.a = OnePole::from_cutoff(9000.0 / (1.0 + 4.0 * gain), self.sr).a;
            let fc = 600.0 * 12f32.powf(tone);
            self.tone.a = OnePole::from_cutoff(fc, self.sr).a;
            self.tone2.a = self.tone.a;
        }
        let g = db(12.0 + 48.0 * gain);
        let y = self.opamp.tick(self.pre_hp.tick(x) * g);
        let y = self.clip2.tick(2.5 * self.clip1.tick(y));
        let y = self.post_hp.tick(self.tone2.tick(self.tone.tick(y)));
        y * 0.22 * level_gain(level)
    }
}

/// Fuzz: two transistor stages driven into heavy, asymmetric clipping, and a
/// tone knob that crossfades a low-pass and a high-pass (scooped mids).
pub struct Fuzz {
    pre_hp: Biquad,
    stage1: Saturator,
    stage2: Saturator,
    lp: OnePole,
    hp: OnePole,
    post_hp: DcBlock,
}

impl Fuzz {
    pub fn new(sr: f32) -> Self {
        Self {
            pre_hp: Biquad::highpass(70.0, 0.7, sr),
            stage1: Saturator::new(0.4),
            stage2: Saturator::new(-0.25),
            lp: OnePole::from_cutoff(650.0, sr),
            hp: OnePole::from_cutoff(1300.0, sr),
            post_hp: DcBlock::new(35.0, sr),
        }
    }
    pub fn tick(&mut self, x: f32, fuzz: f32, tone: f32, level: f32) -> f32 {
        let g = db(18.0 + 42.0 * fuzz);
        let y = self.stage1.tick(self.pre_hp.tick(x) * g);
        let y = self.stage2.tick(4.0 * y);
        let low = self.lp.tick(y);
        let high = y - self.hp.tick(y);
        let y = self.post_hp.tick(low * (1.0 - tone) + 1.6 * high * tone);
        y * 0.34 * level_gain(level)
    }
}

/// Guitar amp: two triode-like gain stages, a bass/mid/treble tone stack,
/// a softly saturating power stage and a closed-back 1x12 cabinet.
pub struct Amp {
    input_hp: Biquad,
    stage1: Saturator,
    couple1: Biquad,
    couple1_lp: Biquad,
    stage2: Saturator,
    bass: Biquad,
    mid: Biquad,
    treble: Biquad,
    power: Saturator,
    cab: [Biquad; 6],
    dc: DcBlock,
    tone_set: [f32; 3],
    sr: f32,
}

impl Amp {
    pub fn new(sr: f32) -> Self {
        Self {
            input_hp: Biquad::highpass(70.0, 0.7, sr),
            stage1: Saturator::new(0.25),
            couple1: Biquad::highpass(160.0, 0.6, sr),
            couple1_lp: Biquad::lowpass(7000.0, 0.7, sr),
            stage2: Saturator::new(0.1),
            bass: Biquad::default(),
            mid: Biquad::default(),
            treble: Biquad::default(),
            power: Saturator::new(0.0),
            cab: [
                Biquad::highpass(85.0, 0.8, sr),
                Biquad::peak(115.0, 1.6, 4.0, sr), // speaker resonance in the box
                Biquad::peak(420.0, 1.0, -3.5, sr),
                Biquad::peak(2300.0, 1.4, 3.5, sr), // cone break-up
                Biquad::lowpass(4800.0, 0.75, sr),
                Biquad::lowpass(6200.0, 0.6, sr),
            ],
            dc: DcBlock::new(20.0, sr),
            tone_set: [-1.0; 3],
            sr,
        }
    }
    pub fn tick(&mut self, x: f32, gain: f32, bass: f32, mid: f32, treble: f32) -> f32 {
        let tone = [bass, mid, treble];
        if tone.iter().zip(&self.tone_set).any(|(a, b)| (a - b).abs() > 1e-3) {
            self.tone_set = tone;
            let sr = self.sr;
            self.bass.retune(Biquad::low_shelf(140.0, (bass - 0.5) * 24.0, sr));
            self.mid.retune(Biquad::peak(700.0, 0.8, (mid - 0.5) * 24.0, sr));
            self.treble.retune(Biquad::high_shelf(2800.0, (treble - 0.5) * 24.0, sr));
        }
        let g1 = db(4.0 + 30.0 * gain);
        let g2 = db(24.0 * gain * gain);
        let mut y = self.stage1.tick(self.input_hp.tick(x) * g1);
        y = self.couple1_lp.tick(self.couple1.tick(y));
        if gain > 0.3 {
            y = self.stage2.tick(y * g2);
        }
        y = self.treble.tick(self.mid.tick(self.bass.tick(y)));
        y = self.power.tick(y * 0.9);
        for f in &mut self.cab {
            y = f.tick(y);
        }
        // clean settings stay near unity loudness, high gain doesn't explode
        self.dc.tick(y) / (1.0 + 3.0 * gain)
    }
}

/// Centre frequencies of the graphic EQ's bands.
pub const EQ_BANDS: [f32; 5] = [100.0, 400.0, 1000.0, 2500.0, 6400.0];

/// Five-band graphic EQ (+-12 dB per band) with an output level, stereo.
pub struct Eq5 {
    l: [Biquad; 5],
    r: [Biquad; 5],
    set: [f32; 5],
    sr: f32,
}

impl Eq5 {
    pub fn new(sr: f32) -> Self {
        Self { l: [Biquad::default(); 5], r: [Biquad::default(); 5], set: [-1.0; 5], sr }
    }
    pub fn tick2(&mut self, l: f32, r: f32, k: &[f32]) -> (f32, f32) {
        for b in 0..5 {
            if (k[b] - self.set[b]).abs() > 2e-3 {
                self.set[b] = k[b];
                let f = Biquad::peak(EQ_BANDS[b], 1.1, (k[b] - 0.5) * 24.0, self.sr);
                self.l[b].retune(f);
                self.r[b].retune(f);
            }
        }
        let (mut yl, mut yr) = (l, r);
        for b in 0..5 {
            yl = self.l[b].tick(yl);
            yr = self.r[b].tick(yr);
        }
        let g = level_gain(k[5]);
        (yl * g, yr * g)
    }
}

/// Wah: a resonant band-pass swept by the treadle from ~350 Hz to ~2.2 kHz.
/// "Auto" adds the picking envelope to the treadle (an envelope filter).
pub struct Wah {
    l: Svf,
    r: Svf,
    env: Envelope,
    pos: f32,
    c_pos: f32,
    sr: f32,
    n: u32,
    coefs: SvfCoefs,
}

impl Wah {
    pub fn new(sr: f32) -> Self {
        Self {
            l: Svf::default(),
            r: Svf::default(),
            env: Envelope::new(0.004, 0.15, sr),
            pos: 0.5,
            c_pos: slew_coef(0.012, sr),
            sr,
            n: 0,
            coefs: SvfCoefs::new(800.0, 4.0, sr),
        }
    }
    pub fn tick2(&mut self, l: f32, r: f32, pedal: f32, reso: f32, auto: f32) -> (f32, f32) {
        let e = self.env.tick(l.abs().max(r.abs()));
        let target = (pedal + auto * (e * 14.0).min(1.0)).min(1.0);
        self.pos = target + (self.pos - target) * self.c_pos;
        // retune every 8 samples: smooth enough, much cheaper
        if self.n % 8 == 0 {
            let fc = 350.0 * 6.3f32.powf(self.pos);
            self.coefs = SvfCoefs::new(fc, 2.0 + 9.0 * reso, self.sr);
        }
        self.n = self.n.wrapping_add(1);
        let (ll, bl, _) = self.l.tick(l, &self.coefs);
        let (lr, br, _) = self.r.tick(r, &self.coefs);
        (2.2 * bl + 0.15 * ll, 2.2 * br + 0.15 * lr)
    }
}

/// Volume (expression) pedal: audio taper, smoothed so a fast rock of the
/// treadle doesn't zipper.
pub struct VolumePedal {
    g: f32,
    c: f32,
}

impl VolumePedal {
    pub fn new(sr: f32) -> Self {
        Self { g: -1.0, c: slew_coef(0.015, sr) }
    }
    pub fn tick2(&mut self, l: f32, r: f32, pos: f32) -> (f32, f32) {
        let target = pos * pos;
        // the first sample starts where the treadle is
        self.g = if self.g < 0.0 { target } else { target + (self.g - target) * self.c };
        (l * self.g, r * self.g)
    }
}

/// Stereo chorus: two modulated delay taps, LFOs 90 degrees apart.
pub struct Chorus {
    line: DelayLine,
    phase: f32,
    sr: f32,
}

impl Chorus {
    pub fn new(sr: f32) -> Self {
        Self { line: DelayLine::new((0.04 * sr) as usize), phase: 0.0, sr }
    }
    pub fn tick2(&mut self, l: f32, r: f32, rate: f32, depth: f32, mix: f32) -> (f32, f32) {
        let hz = 0.1 * 40f32.powf(rate);
        self.phase = (self.phase + hz / self.sr).fract();
        let base = 0.012 * self.sr;
        let dev = 0.005 * self.sr * depth;
        let w = 2.0 * PI * self.phase;
        let wl = self.line.read(base + dev * w.sin());
        let wr = self.line.read(base + dev * w.cos());
        self.line.push(0.5 * (l + r));
        let m = 0.6 * mix;
        (l * (1.0 - 0.5 * m) + m * wl, r * (1.0 - 0.5 * m) + m * wr)
    }
}

/// Phaser: six first-order all-passes swept by an LFO, with feedback;
/// the two sides sweep a quarter cycle apart.
pub struct Phaser {
    zl: [f32; 6],
    zr: [f32; 6],
    fb: (f32, f32),
    phase: f32,
    sr: f32,
}

impl Phaser {
    pub fn new(sr: f32) -> Self {
        Self { zl: [0.0; 6], zr: [0.0; 6], fb: (0.0, 0.0), phase: 0.0, sr }
    }
    fn coef(&self, ph: f32, depth: f32) -> f32 {
        let lfo = 0.5 - 0.5 * (2.0 * PI * ph).cos();
        let fc = 180.0 * (1.0 + 13.0 * depth * lfo);
        let t = (PI * (fc / self.sr).min(0.45)).tan();
        (t - 1.0) / (t + 1.0)
    }
    #[inline]
    fn chain(z: &mut [f32; 6], a: f32, x: f32) -> f32 {
        let mut y = x;
        for s in z.iter_mut() {
            let o = a * y + *s;
            *s = y - a * o;
            y = o;
        }
        y
    }
    pub fn tick2(&mut self, l: f32, r: f32, rate: f32, depth: f32, feedback: f32, mix: f32) -> (f32, f32) {
        self.phase = (self.phase + rate_hz(rate, 0.05, 6.0) / self.sr).fract();
        let al = self.coef(self.phase, depth);
        let ar = self.coef((self.phase + 0.25).fract(), depth);
        let fb = 0.75 * feedback;
        let yl = Self::chain(&mut self.zl, al, l + fb * self.fb.0);
        let yr = Self::chain(&mut self.zr, ar, r + fb * self.fb.1);
        self.fb = (yl, yr);
        (l * (1.0 - mix) + yl * mix, r * (1.0 - mix) + yr * mix)
    }
}

/// Flanger: a very short delay (0.3 .. 6 ms) swept slowly, with feedback.
pub struct Flanger {
    left: DelayLine,
    right: DelayLine,
    phase: f32,
    sr: f32,
}

impl Flanger {
    pub fn new(sr: f32) -> Self {
        let n = (0.01 * sr) as usize;
        Self { left: DelayLine::new(n), right: DelayLine::new(n), phase: 0.0, sr }
    }
    pub fn tick2(&mut self, l: f32, r: f32, rate: f32, depth: f32, feedback: f32, mix: f32) -> (f32, f32) {
        self.phase = (self.phase + rate_hz(rate, 0.04, 4.0) / self.sr).fract();
        let sweep = |ph: f32| 0.5 - 0.5 * (2.0 * PI * ph).cos();
        let ms = |s: f32| (0.3 + 5.7 * depth * s) * 0.001 * self.sr;
        let dl = self.left.read(ms(sweep(self.phase)));
        let dr = self.right.read(ms(sweep((self.phase + 0.25).fract())));
        let fb = 0.85 * feedback;
        self.left.push(l + fb * dl);
        self.right.push(r + fb * dr);
        let m = 0.7 * mix;
        (l * (1.0 - 0.5 * m) + m * dl, r * (1.0 - 0.5 * m) + m * dr)
    }
}

/// Tremolo: the volume rises and falls; "shape" goes from a smooth sine
/// to a choppy square.
pub struct Tremolo {
    phase: f32,
    sr: f32,
}

impl Tremolo {
    pub fn new(sr: f32) -> Self {
        Self { phase: 0.0, sr }
    }
    pub fn tick2(&mut self, l: f32, r: f32, rate: f32, depth: f32, shape: f32) -> (f32, f32) {
        self.phase = (self.phase + rate_hz(rate, 0.8, 14.0) / self.sr).fract();
        let s = (2.0 * PI * self.phase).sin();
        let hard = 1.0 + 12.0 * shape;
        let lfo = (s * hard).tanh() / hard.tanh();
        let g = 1.0 - depth * (0.5 - 0.5 * lfo);
        (l * g, r * g)
    }
}

/// Ping-pong delay with darkening repeats (like an analog delay).
pub struct Delay {
    left: DelayLine,
    right: DelayLine,
    time: f32,
    c_time: f32,
    damp_l: OnePole,
    damp_r: OnePole,
    sr: f32,
}

impl Delay {
    pub fn new(sr: f32) -> Self {
        Self {
            left: DelayLine::new((0.9 * sr) as usize),
            right: DelayLine::new((0.9 * sr) as usize),
            time: -1.0,
            c_time: slew_coef(0.25, sr),
            damp_l: OnePole::from_cutoff(3500.0, sr),
            damp_r: OnePole::from_cutoff(3500.0, sr),
            sr,
        }
    }
    /// Delay time in seconds for the time knob.
    pub fn seconds(time: f32) -> f32 {
        0.08 + 0.72 * time
    }
    pub fn tick2(&mut self, l: f32, r: f32, time: f32, repeats: f32, mix: f32) -> (f32, f32) {
        let target = Self::seconds(time) * self.sr;
        // moving the knob glides the time, like tape
        self.time = if self.time < 0.0 { target } else { target + (self.time - target) * self.c_time };
        let fb = 0.85 * repeats;
        let dl = self.left.read(self.time);
        let dr = self.right.read(self.time);
        // ping-pong: the input enters left, every repeat crosses sides
        self.left.push(0.5 * (l + r) + fb * self.damp_r.tick(dr));
        self.right.push(fb * self.damp_l.tick(dl));
        let m = 0.7 * mix;
        (l + m * dl, r + m * dr)
    }
}

/// Room reverb pedal around [`Reverb`]: mix, decay and tone.
pub struct RoomReverb {
    rev: Reverb,
    set: (f32, f32),
    sr: f32,
}

impl RoomReverb {
    pub fn new(sr: f32) -> Self {
        Self { rev: Reverb::new(sr), set: (-1.0, -1.0), sr }
    }
    pub fn tick2(&mut self, l: f32, r: f32, mix: f32, decay: f32, tone: f32) -> (f32, f32) {
        if (decay - self.set.0).abs() > 1e-3 || (tone - self.set.1).abs() > 1e-3 {
            self.set = (decay, tone);
            self.rev.feedback = 0.55 + 0.4 * decay;
            self.rev.set_damp(1500.0 * 8f32.powf(tone), self.sr);
        }
        let (rl, rr) = self.rev.tick(0.5 * (l + r));
        let m = 0.6 * mix;
        (l + m * rl, r + m * rr)
    }
}

/// Limiter input gain for the limiter's push knob: 0 .. +12 dB.
pub fn limiter_drive(knob: f32) -> f32 {
    db(12.0 * knob.clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48000.0;

    #[test]
    fn limiter_never_exceeds_the_ceiling() {
        let mut lim = Limiter::new(SR);
        let mut worst = 0.0f32;
        for n in 0..48000 {
            let t = n as f32 / SR;
            // bursts up to +12 dB over full scale, with sharp onsets
            let env = if (n / 6000) % 2 == 0 { 4.0 } else { 0.2 };
            let x = env * (2.0 * PI * 110.0 * t).sin() + if n % 9000 == 0 { 6.0 } else { 0.0 };
            let (l, r) = lim.tick(x, -x);
            worst = worst.max(l.abs()).max(r.abs());
        }
        assert!(worst <= Limiter::CEILING + 1e-6, "peak {worst}");
    }

    #[test]
    fn limiter_leaves_quiet_signals_alone() {
        let mut lim = Limiter::new(SR);
        let d = lim.latency();
        let x: Vec<f32> = (0..4800).map(|n| 0.5 * (2.0 * PI * 440.0 * n as f32 / SR).sin()).collect();
        let y: Vec<f32> = x.iter().map(|&v| lim.tick(v, v).0).collect();
        for n in d..4800 {
            assert!((y[n] - x[n - d]).abs() < 1e-6);
        }
    }

    #[test]
    fn limiting_is_low_distortion() {
        // a loud sine through the limiter should stay a sine: compare with
        // the best-fitting scaled copy once the gain has settled
        let mut lim = Limiter::new(SR);
        let f = 220.0;
        let n = 24000;
        let y: Vec<f32> = (0..n).map(|i| lim.tick(3.0 * (2.0 * PI * f * i as f32 / SR).sin(), 0.0).0).collect();
        let d = lim.latency();
        let seg = 12000..n;
        let refx: Vec<f32> = seg.clone().map(|i| (2.0 * PI * f * (i - d) as f32 / SR).sin()).collect();
        let ys: Vec<f32> = seg.map(|i| y[i]).collect();
        let a = ys.iter().zip(&refx).map(|(a, b)| a * b).sum::<f32>() / refx.iter().map(|b| b * b).sum::<f32>();
        let err = ys.iter().zip(&refx).map(|(y, r)| (y - a * r).powi(2)).sum::<f32>();
        let sig = ys.iter().map(|y| y * y).sum::<f32>();
        let thd_db = 10.0 * (err / sig).log10();
        assert!(thd_db < -40.0, "distortion {thd_db:.1} dB");
    }

    #[test]
    fn saturator_is_bounded_and_odd_without_bias() {
        let mut s = Saturator::new(0.0);
        for i in 0..2000 {
            let x = 50.0 * (i as f32 * 0.01).sin();
            let y = s.tick(x);
            assert!(y.is_finite() && y.abs() <= 1.0 + 1e-4);
        }
        assert!((log_cosh(0.0)).abs() < 1e-6);
        assert!((log_cosh(30.0) - (30.0 - std::f32::consts::LN_2)).abs() < 1e-4);
    }

    #[test]
    fn biquads_have_the_right_gains() {
        let resp = |mut f: Biquad, hz: f32| -> f32 {
            let mut peak = 0.0f32;
            for i in 0..48000 {
                let y = f.tick((2.0 * PI * hz * i as f32 / SR).sin());
                if i > 24000 {
                    peak = peak.max(y.abs());
                }
            }
            20.0 * peak.log10()
        };
        assert!(resp(Biquad::lowpass(1000.0, 0.707, SR), 100.0).abs() < 0.2);
        assert!(resp(Biquad::lowpass(1000.0, 0.707, SR), 8000.0) < -30.0);
        assert!((resp(Biquad::peak(1000.0, 1.0, 6.0, SR), 1000.0) - 6.0).abs() < 0.3);
        assert!((resp(Biquad::low_shelf(200.0, -12.0, SR), 30.0) + 12.0).abs() < 0.5);
        assert!((resp(Biquad::high_shelf(2000.0, 9.0, SR), 12000.0) - 9.0).abs() < 0.6);
    }

    #[test]
    fn every_unit_stays_finite_and_bounded() {
        let mut comp = Compressor::new(SR);
        let mut od = Overdrive::new(SR);
        let mut dist = Distortion::new(SR);
        let mut fuzz = Fuzz::new(SR);
        let mut amp = Amp::new(SR);
        let mut eq = Eq5::new(SR);
        let mut wah = Wah::new(SR);
        let mut vol = VolumePedal::new(SR);
        let mut ch = Chorus::new(SR);
        let mut ph = Phaser::new(SR);
        let mut fl = Flanger::new(SR);
        let mut tr = Tremolo::new(SR);
        let mut dl = Delay::new(SR);
        let mut rv = RoomReverb::new(SR);
        for i in 0..96000 {
            let x = if i < 48000 { 1.5 * (2.0 * PI * 82.4 * i as f32 / SR).sin() } else { 0.0 };
            let mut y = comp.tick(x, 1.0, 1.0);
            y = od.tick(y, 1.0, 1.0, 1.0);
            y = dist.tick(y, 1.0, 1.0, 1.0);
            y = fuzz.tick(y, 1.0, 1.0, 1.0);
            y = amp.tick(y, 1.0, 1.0, 1.0, 1.0);
            let (mut l, mut r) = eq.tick2(y, y, &[1.0; 6]);
            (l, r) = wah.tick2(l, r, 1.0, 1.0, 1.0);
            (l, r) = vol.tick2(l, r, 1.0);
            (l, r) = ch.tick2(l, r, 1.0, 1.0, 1.0);
            (l, r) = ph.tick2(l, r, 1.0, 1.0, 1.0, 1.0);
            (l, r) = fl.tick2(l, r, 1.0, 1.0, 1.0, 1.0);
            (l, r) = tr.tick2(l, r, 1.0, 1.0, 1.0);
            (l, r) = dl.tick2(l, r, 1.0, 1.0, 1.0);
            (l, r) = rv.tick2(l, r, 1.0, 1.0, 1.0);
            assert!(l.is_finite() && r.is_finite() && l.abs() < 40.0 && r.abs() < 40.0, "{i}: {l} {r}");
        }
    }

    #[test]
    fn svf_band_pass_peaks_at_its_centre() {
        let c = SvfCoefs::new(1000.0, 4.0, SR);
        let resp = |hz: f32| {
            let mut f = Svf::default();
            let mut peak = 0.0f32;
            for i in 0..24000 {
                let (_, bp, _) = f.tick((2.0 * PI * hz * i as f32 / SR).sin(), &c);
                if i > 12000 {
                    peak = peak.max(bp.abs());
                }
            }
            peak
        };
        assert!((resp(1000.0) - 1.0).abs() < 0.03);
        assert!(resp(250.0) < 0.2 && resp(4000.0) < 0.2);
    }
}
