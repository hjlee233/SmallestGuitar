//! Flat-top guitar body as a bank of modal resonators driven by the bridge.
//!
//! The low end follows measured guitars: the Helmholtz air mode coupled to
//! the top (~100 Hz), the top-plate (1,1) mode (~190-200 Hz), the back
//! (1,1) mode (~225 Hz), then the (2,1) / (0,2) / (1,2) plate modes between
//! 300 and 650 Hz. Higher up the modes crowd together; they are generated
//! as a dense, overlapping bank. A steel-string top (thin, X-braced, under
//! high string tension) radiates strongly up to ~7 kHz with a presence
//! region at 2.5-4 kHz: that is where its metallic "zing" lives, and what
//! separates it from the darker, bass-heavy nylon-string classical guitar.

use crate::dsp::{OnePole, Resonator, Rng};

pub struct GuitarBody {
    modes: Vec<Resonator>,
    direct_lp: OnePole,
}

impl GuitarBody {
    pub fn new(sr: f32) -> Self {
        // (frequency Hz, Q, gain)
        let signature: [(f32, f32, f32); 9] = [
            (100.0, 14.0, 0.48), // A0 / T(1,1)1 - air through the sound hole + top
            (204.0, 20.0, 0.55), // T(1,1)2 - top plate breathing (kept off G3 = 196 Hz, a wolf)
            (225.0, 28.0, 0.60), // B(1,1) - back plate
            (290.0, 30.0, 0.35), // A1 - cavity front-back
            (385.0, 34.0, 0.55), // T(2,1) cross-dipole
            (440.0, 32.0, 0.40), // B(0,2)
            (485.0, 36.0, 0.45), // T(1,2)
            (560.0, 36.0, 0.35), // T(3,1)
            (650.0, 38.0, 0.30), // T(2,2)
        ];
        let mut modes: Vec<Resonator> = signature.iter().map(|&(f, q, g)| Resonator::new(f, q, g, sr)).collect();
        let mut rng = Rng::new(0x6017_A12B);
        let mut f = 720.0;
        while f < 11000.0 && f < sr * 0.42 {
            let tilt = (700.0 / f).powf(0.12);
            let rolloff = 1.0 / (1.0 + (f / 7000.0).powi(4)).sqrt();
            // presence region of a steel-string top
            let oct = (f / 3200.0).log2();
            let presence = 1.0 + 1.1 * (-(oct * oct) / (2.0 * 0.6 * 0.6)).exp();
            let g = 0.50 * tilt * rolloff * presence * (0.6 + 0.4 * rng.unit());
            // overlapping modes (bandwidth ~ spacing) give a smooth, bright response
            let q = 12.0 + 8.0 * rng.unit();
            modes.push(Resonator::new(f * (1.0 + 0.03 * rng.bipolar()), q, g, sr));
            f *= 1.06 + 0.04 * rng.unit();
        }
        Self { modes, direct_lp: OnePole::from_cutoff(1500.0, sr) }
    }

    pub fn mode_count(&self) -> usize {
        self.modes.len()
    }

    #[inline]
    pub fn tick(&mut self, bridge_force: f32) -> f32 {
        // bright direct radiation of the light top near the bridge (high-passed)
        let mut y = 0.14 * (bridge_force - self.direct_lp.tick(bridge_force));
        for m in &mut self.modes {
            y += m.tick(bridge_force);
        }
        y
    }
}
