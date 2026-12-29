//! Small DSP building blocks: fractional delay lines, filters, a reverb and
//! a lock-free f32 cell for sharing parameters with the audio thread.

use std::f32::consts::PI;
use std::sync::atomic::{AtomicU32, Ordering};

/// An `f32` that can be shared between the UI thread and the audio thread.
pub struct AtomicF32(AtomicU32);

impl AtomicF32 {
    pub const fn new(v: f32) -> Self {
        Self(AtomicU32::new(v.to_bits()))
    }
    #[inline]
    pub fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }
    #[inline]
    pub fn set(&self, v: f32) {
        self.0.store(v.to_bits(), Ordering::Relaxed)
    }
}

/// Delay line with 3rd-order Lagrange fractional read-out.
/// Lagrange interpolation keeps |H| <= 1 so the waveguide loop stays passive,
/// and (unlike an allpass) it has no state, so the delay may be modulated
/// freely for glides and vibrato.
pub struct DelayLine {
    buf: Vec<f32>,
    mask: usize,
    w: usize,
}

impl DelayLine {
    pub fn new(max_delay: usize) -> Self {
        let size = (max_delay + 4).next_power_of_two();
        Self { buf: vec![0.0; size], mask: size - 1, w: 0 }
    }

    /// Largest delay `read` accepts.
    pub fn max_delay(&self) -> f32 {
        (self.buf.len() - 4) as f32
    }

    /// Value written `delay` samples ago (call before `push` in the same tick).
    /// `delay` must be >= 2.
    #[inline]
    pub fn read(&self, delay: f32) -> f32 {
        let d = delay.clamp(2.0, self.max_delay());
        let di = d.floor();
        let f = d - di;
        let di = di as usize;
        let at = |k: usize| self.buf[(self.w.wrapping_sub(k)) & self.mask];
        let xm1 = at(di - 1);
        let x0 = at(di);
        let x1 = at(di + 1);
        let x2 = at(di + 2);
        let hm1 = -f * (f - 1.0) * (f - 2.0) / 6.0;
        let h0 = (f + 1.0) * (f - 1.0) * (f - 2.0) / 2.0;
        let h1 = -(f + 1.0) * f * (f - 2.0) / 2.0;
        let h2 = (f + 1.0) * f * (f - 1.0) / 6.0;
        hm1 * xm1 + h0 * x0 + h1 * x1 + h2 * x2
    }

    /// Add `v` to the `n` most recently written samples (sets an initial
    /// state along the line, e.g. for a pluck).
    pub fn add_recent(&mut self, n: usize, v: f32) {
        for k in 1..=n.min(self.buf.len() - 4) {
            let i = self.w.wrapping_sub(k) & self.mask;
            self.buf[i] += v;
        }
    }

    /// Scale everything stored in the line (e.g. a finger damping the string).
    pub fn scale(&mut self, g: f32) {
        self.buf.iter_mut().for_each(|x| *x *= g);
    }

    #[inline]
    pub fn push(&mut self, x: f32) {
        self.buf[self.w] = x;
        self.w = (self.w + 1) & self.mask;
    }
}

/// One-pole low-pass with unity DC gain: y = (1-a) x + a y[n-1].
#[derive(Clone, Copy)]
pub struct OnePole {
    pub a: f32,
    y: f32,
}

impl OnePole {
    pub fn new(a: f32) -> Self {
        Self { a, y: 0.0 }
    }
    pub fn from_cutoff(fc: f32, sr: f32) -> Self {
        Self::new((-2.0 * PI * fc / sr).exp())
    }
    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        self.y = (1.0 - self.a) * x + self.a * self.y;
        self.y
    }
    /// Phase delay in samples at normalised angular frequency `w` (rad/sample).
    pub fn phase_delay(&self, w: f32) -> f32 {
        let a = self.a;
        (a * w.sin()).atan2(1.0 - a * w.cos()) / w
    }
}

/// Smoothing coefficient for a one-pole parameter slew with time constant `tau_s`.
pub fn slew_coef(tau_s: f32, sr: f32) -> f32 {
    if tau_s <= 0.0 { 0.0 } else { (-1.0 / (tau_s * sr)).exp() }
}

/// Two-pole resonator (constant 0 dB peak band-pass), used for body modes.
pub struct Resonator {
    b0: f32,
    a1: f32,
    a2: f32,
    gain: f32,
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

impl Resonator {
    pub fn new(freq: f32, q: f32, gain: f32, sr: f32) -> Self {
        let w = 2.0 * PI * freq.min(sr * 0.45) / sr;
        let alpha = w.sin() / (2.0 * q);
        let a0 = 1.0 + alpha;
        Self {
            b0: alpha / a0,
            a1: -2.0 * w.cos() / a0,
            a2: (1.0 - alpha) / a0,
            gain,
            x1: 0.0,
            x2: 0.0,
            y1: 0.0,
            y2: 0.0,
        }
    }
    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        // b1 = 0, b2 = -b0
        let y = self.b0 * (x - self.x2) - self.a1 * self.y1 - self.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y * self.gain
    }
}

/// DC-blocking high-pass.
pub struct DcBlock {
    r: f32,
    x1: f32,
    y1: f32,
}

impl DcBlock {
    pub fn new(fc: f32, sr: f32) -> Self {
        Self { r: (-2.0 * PI * fc / sr).exp(), x1: 0.0, y1: 0.0 }
    }
    #[inline]
    pub fn tick(&mut self, x: f32) -> f32 {
        let y = x - self.x1 + self.r * self.y1;
        self.x1 = x;
        self.y1 = y;
        y
    }
}

/// Tiny xorshift PRNG (audio thread safe, no allocation).
pub struct Rng(u32);

impl Rng {
    pub fn new(seed: u32) -> Self {
        Self(seed.max(1))
    }
    #[inline]
    pub fn next_u32(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }
    /// Uniform in [-1, 1).
    #[inline]
    pub fn bipolar(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 / (1u32 << 23) as f32 - 1.0
    }
    /// Uniform in [0, 1).
    #[inline]
    pub fn unit(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 / (1u32 << 24) as f32
    }
}

/// 4-line feedback delay network room reverb (Hadamard mixing, damped).
pub struct Reverb {
    lines: [DelayLine; 4],
    lens: [f32; 4],
    damp: [OnePole; 4],
    pub feedback: f32,
}

impl Reverb {
    pub fn new(sr: f32) -> Self {
        let base = [1433.0, 1601.0, 1867.0, 2053.0];
        let lens = base.map(|l| l * sr / 44100.0);
        Self {
            lines: lens.map(|l| DelayLine::new(l as usize + 8)),
            lens,
            damp: [OnePole::from_cutoff(5500.0, sr); 4],
            feedback: 0.78,
        }
    }

    /// Cutoff of the damping in the loop (lower = darker tail).
    pub fn set_damp(&mut self, fc: f32, sr: f32) {
        let a = OnePole::from_cutoff(fc, sr).a;
        for d in &mut self.damp {
            d.a = a;
        }
    }

    #[inline]
    pub fn tick(&mut self, x: f32) -> (f32, f32) {
        let o: [f32; 4] = std::array::from_fn(|i| self.lines[i].read(self.lens[i]));
        // Hadamard 4x4 (orthogonal after 1/2 scaling) keeps the network lossless
        // before the feedback gain and damping filters.
        let h = [
            0.5 * (o[0] + o[1] + o[2] + o[3]),
            0.5 * (o[0] - o[1] + o[2] - o[3]),
            0.5 * (o[0] + o[1] - o[2] - o[3]),
            0.5 * (o[0] - o[1] - o[2] + o[3]),
        ];
        for i in 0..4 {
            let v = self.damp[i].tick(h[i]) * self.feedback + x * 0.35;
            self.lines[i].push(v);
        }
        (o[0] + o[2], o[1] + o[3])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integer_delay_is_exact() {
        let mut d = DelayLine::new(64);
        let mut out = Vec::new();
        for n in 0..20 {
            out.push(d.read(5.0));
            d.push(if n == 0 { 1.0 } else { 0.0 });
        }
        assert!((out[5] - 1.0).abs() < 1e-6);
        assert!(out.iter().enumerate().all(|(i, v)| i == 5 || v.abs() < 1e-6));
    }

    #[test]
    fn fractional_delay_interpolates_ramp() {
        let mut d = DelayLine::new(64);
        for n in 0..32 {
            d.push(n as f32);
        }
        // Last written value is 31 (delay 1). Delay 7.25 -> 32 - 7.25 = 24.75
        assert!((d.read(7.25) - 24.75).abs() < 1e-4);
    }
}
