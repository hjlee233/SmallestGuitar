//! The guitar's audio engine: six plucked strings on one bridge, a modal
//! body, an editable pedalboard ([`super::board`]) and a look-ahead limiter. The UI talks to it through [`GuitarShared`]:
//! continuous controls are atomics, plucks and dampings are timestamped
//! events, so a fast strum keeps its string-to-string timing.
//!
//! A score plays on the audio thread itself: the [`GuitarPerformance`]'s
//! actions become the same timestamped events, placed on the exact sample.
//! So does the auto-rhythm: each step of the selected [`Template`] is
//! scheduled on its sample, with the chord the left hand holds right then.
//! While it plays, a new chord can wait for the next beat or bar
//! ([`ChangeAt`]): the strings keep the old one until that step, so the
//! change lands on the beat whatever the frame rate. A finger key (a scale
//! note over the chord) never waits.
//!
//! The sound comes from the string models, or from a VST3 instrument chosen
//! as the source ([`super::source`]): then the same events become MIDI notes.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use super::body::GuitarBody;
use super::chords::Shape;
use super::chordset::{ChordSet, MAX_SLOTS};
use super::perform::{Action, GuitarPerformance};
use super::plugdev::PluginDev;
use super::source::InstSlot;
use super::rhythm::{ChangeAt, Template};
use super::string::{GUITAR_STRINGS, PluckedString};
use crate::audio::AudioRender;
use super::board::{BoardShared, Rack};
use crate::dsp::{AtomicF32, DcBlock, Rng, slew_coef};
use crate::fx::{Limiter, limiter_drive};

pub const STRINGS: usize = 6;

/// Screen row (from the top) of string `i` (0 = low E): every view lays the
/// strings out as tab does, high e (string 1) on top, low E at the bottom.
pub const fn tab_row(i: usize) -> usize {
    STRINGS - 1 - i
}
pub const SCOPE_LEN: usize = 2048;
/// Highest fret the model is asked to play (plus capo).
pub const MAX_SEMIS: f32 = 28.0;
/// Bridge coupling between the vertical polarizations (sympathetic strings).
const BRIDGE_COUPLING: f32 = 0.025;
/// Horizontal polarization's share of the bridge force.
const HORIZONTAL_DRIVE: f32 = 0.3;
const OUTPUT_GAIN: f32 = 0.95;
/// With an instrument: how long the string models run after a muted string's
/// pluck (its dead thud lasts ~40 ms), and how loud the thud is against the
/// instrument (sampled guitars play ~6 dB above the models).
const DEAD_THUD_SECS: f32 = 0.3;
const DEAD_THUD_GAIN: f32 = 2.0;
const MAX_PENDING: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    /// Pluck `string` with loudness `amp` (0..1) at `pos` (fraction of the
    /// string from the bridge), `hardness` 0 finger .. 1 pick, `delay` s from now.
    Pluck { string: usize, amp: f32, pos: f32, hardness: f32, delay: f32 },
    /// Fingers lift off / touch the string: a quick damping.
    Damp { string: usize, delay: f32 },
    /// Score playback: the left hand frets `semis` on `string`.
    Fret { string: usize, semis: f32, delay: f32 },
    /// Metronome click (accent = first beat of the bar).
    Click { accent: bool, delay: f32 },
}

impl Event {
    fn delay(&self) -> f32 {
        match *self {
            Event::Pluck { delay, .. } | Event::Damp { delay, .. } | Event::Fret { delay, .. } | Event::Click { delay, .. } => delay,
        }
    }
}

/// Seconds the player keeps running after the last note (let it ring).
pub const PLAY_TAIL: f64 = 2.0;

pub struct Scope {
    pub data: Vec<f32>,
    pub pos: usize,
}

pub struct GuitarShared {
    /// The chord the left hand holds: pitch above each open string in
    /// semitones (fret + capo). A string whose fret changes is damped.
    pub semis: [AtomicF32; STRINGS],
    /// String muted by the left hand (an "x" in the chord shape).
    pub dead: [AtomicBool; STRINGS],
    /// A finger key over the chord: the string it frets (`u32::MAX`: none)
    /// and its pitch. It sounds at once, even while a chord change waits.
    pub finger: AtomicU32,
    pub finger_semis: AtomicF32,
    /// UI -> audio: counts the chords asked for (bumped after `semis` and
    /// `dead` hold the new one); audio -> UI: the count the strings hold.
    pub hand_gen: AtomicU32,
    pub hand_applied: AtomicU32,
    /// When a chord change reaches the strings while the rhythm plays
    /// ([`ChangeAt`] as a number).
    pub change_at: AtomicU32,
    /// UI -> audio: stop the rhythm and damp the strings, now
    /// ([`HALT_NOW`]) or on the next change point ([`HALT_ON_POINT`]).
    pub rhythm_halt: AtomicU32,
    /// Palm mute 0..1.
    pub palm: AtomicF32,
    pub volume: AtomicF32,
    /// The pedalboard: devices, their switches and knobs, the limiter.
    pub board: BoardShared,
    pub events: Mutex<Vec<Event>>,
    // meters (audio -> UI)
    pub level: [AtomicF32; STRINGS],
    pub peak: AtomicF32,
    pub scope: Mutex<Scope>,
    // score playback (UI -> audio: perf + gen + playing; audio -> UI: play_pos)
    pub perf: Mutex<Option<Arc<GuitarPerformance>>>,
    pub playing: AtomicBool,
    pub play_gen: AtomicU32,
    pub play_start: AtomicF32,
    pub play_pos: AtomicF32,
    // auto-rhythm (UI -> audio: template, on, gen = restart, bpm, click)
    pub rhythm: Mutex<Option<Arc<Template>>>,
    pub rhythm_on: AtomicBool,
    pub rhythm_gen: AtomicU32,
    pub bpm: AtomicF32,
    pub click: AtomicBool,
    /// Right-hand touch for the auto-rhythm: pick hardness and pluck point.
    pub hardness: AtomicF32,
    pub pluck_pos: AtomicF32,
    /// audio -> UI: step being played, `u32::MAX` when stopped.
    pub rhythm_step: AtomicU32,
    /// Absolute frets from the current set, including the capo (UI -> audio).
    slot_shapes: Mutex<[Option<Shape>; MAX_SLOTS]>,
    /// Automatic chord on the strings, independent of the trigger key.
    rhythm_slot: AtomicU32,
    /// The instrument playing instead of the string models (UI -> audio:
    /// the device and a generation that changes with it).
    pub source: Mutex<Option<Arc<PluginDev>>>,
    pub source_gen: AtomicU32,
}

impl Default for GuitarShared {
    fn default() -> Self {
        Self {
            semis: std::array::from_fn(|_| AtomicF32::new(0.0)),
            dead: std::array::from_fn(|_| AtomicBool::new(false)),
            finger: AtomicU32::new(u32::MAX),
            finger_semis: AtomicF32::new(0.0),
            hand_gen: AtomicU32::new(0),
            hand_applied: AtomicU32::new(0),
            change_at: AtomicU32::new(0),
            rhythm_halt: AtomicU32::new(0),
            palm: AtomicF32::new(0.0),
            volume: AtomicF32::new(0.8),
            board: BoardShared::default(),
            events: Mutex::new(Vec::with_capacity(64)),
            level: std::array::from_fn(|_| AtomicF32::new(0.0)),
            peak: AtomicF32::new(0.0),
            scope: Mutex::new(Scope { data: vec![0.0; SCOPE_LEN], pos: 0 }),
            perf: Mutex::new(None),
            playing: AtomicBool::new(false),
            play_gen: AtomicU32::new(0),
            play_start: AtomicF32::new(0.0),
            play_pos: AtomicF32::new(0.0),
            rhythm: Mutex::new(None),
            rhythm_on: AtomicBool::new(false),
            rhythm_gen: AtomicU32::new(0),
            bpm: AtomicF32::new(90.0),
            click: AtomicBool::new(true),
            hardness: AtomicF32::new(0.85),
            pluck_pos: AtomicF32::new(0.18),
            rhythm_step: AtomicU32::new(u32::MAX),
            slot_shapes: Mutex::new([None; MAX_SLOTS]),
            rhythm_slot: AtomicU32::new(u32::MAX),
            source: Mutex::new(None),
            source_gen: AtomicU32::new(0),
        }
    }
}

impl GuitarShared {
    pub fn send(&self, e: Event) {
        if let Ok(mut q) = self.events.lock() {
            q.push(e);
        }
    }

    /// Play `perf` from `t` seconds.
    pub fn play_from(&self, perf: Arc<GuitarPerformance>, t: f64) {
        if let Ok(mut slot) = self.perf.lock() {
            *slot = Some(perf);
        }
        self.play_start.set(t.max(0.0) as f32);
        self.play_pos.set(t.max(0.0) as f32);
        self.play_gen.fetch_add(1, Ordering::AcqRel);
        self.playing.store(true, Ordering::Release);
    }

    pub fn stop(&self) {
        self.playing.store(false, Ordering::Release);
    }

    pub fn is_playing(&self) -> bool {
        self.playing.load(Ordering::Acquire)
    }

    /// Use this template. The running rhythm keeps its place and switches
    /// when a chord would change: at once, or on its next beat / bar.
    pub fn set_rhythm(&self, t: Arc<Template>) {
        if let Ok(mut slot) = self.rhythm.lock() {
            *slot = Some(t);
        }
    }

    /// Start the rhythm from the top of the bar.
    pub fn start_rhythm(&self, t: Arc<Template>) {
        self.cancel_halt();
        self.set_rhythm(t);
        self.rhythm_gen.fetch_add(1, Ordering::AcqRel);
        self.rhythm_on.store(true, Ordering::Release);
    }

    /// Play through this instrument (None: the string models).
    pub fn set_source(&self, dev: Option<Arc<PluginDev>>) {
        if let Ok(mut slot) = self.source.lock() {
            *slot = dev;
        }
        self.source_gen.fetch_add(1, Ordering::AcqRel);
    }

    pub fn stop_rhythm(&self) {
        self.rhythm_on.store(false, Ordering::Release);
    }

    /// Stop the rhythm and damp the strings at once (a held chord key let go).
    pub fn halt_rhythm(&self) {
        self.rhythm_halt.store(HALT_NOW, Ordering::Release);
        self.rhythm_on.store(false, Ordering::Release);
    }

    /// Stop the rhythm, damping the strings, on its next change point.
    pub fn halt_rhythm_on_point(&self) {
        let _ = self.rhythm_halt.compare_exchange(0, HALT_ON_POINT, Ordering::AcqRel, Ordering::Acquire);
    }

    /// Forget a stop asked for on the next change point.
    pub fn cancel_halt(&self) {
        let _ = self.rhythm_halt.compare_exchange(HALT_ON_POINT, 0, Ordering::AcqRel, Ordering::Acquire);
    }

    /// Is the rhythm about to stop on its next change point?
    pub fn halt_pending(&self) -> bool {
        self.rhythm_halt.load(Ordering::Acquire) == HALT_ON_POINT
    }

    /// A new chord is in `semis` / `dead`: returns its number, which
    /// [`Self::chord_applied`] gives back once the strings hold it.
    pub fn new_chord(&self) -> u32 {
        self.hand_gen.fetch_add(1, Ordering::AcqRel).wrapping_add(1)
    }

    /// The number of the chord the strings hold.
    pub fn chord_applied(&self) -> u32 {
        self.hand_applied.load(Ordering::Acquire)
    }

    /// The finger key: (string, semitones above the open string), or none.
    pub fn set_finger(&self, f: Option<(usize, f32)>) {
        if let Some((_, semis)) = f {
            self.finger_semis.set(semis);
        }
        self.finger.store(f.map_or(u32::MAX, |(s, _)| s as u32), Ordering::Release);
    }

    /// Publish only voicings. Following a slot must not trigger another pattern.
    pub fn set_chord_slots(&self, set: Option<&ChordSet>, capo: u8) {
        let shapes = std::array::from_fn(|i| {
            let slot = set?.slots.get(i)?;
            Some(slot.shape.map(|f| f.map(|v| v.saturating_add(capo))))
        });
        if let Ok(mut dst) = self.slot_shapes.lock() {
            *dst = shapes;
        }
    }

    pub fn rhythm_slot(&self) -> Option<usize> {
        let slot = self.rhythm_slot.load(Ordering::Acquire) as usize;
        (self.rhythm_running() && slot < MAX_SLOTS).then_some(slot)
    }

    pub fn set_change_at(&self, c: ChangeAt) {
        self.change_at.store(c.to_u32(), Ordering::Relaxed);
    }

    pub fn rhythm_running(&self) -> bool {
        self.rhythm_on.load(Ordering::Acquire)
    }

    /// The step the rhythm is on, if it runs.
    pub fn rhythm_step(&self) -> Option<usize> {
        let s = self.rhythm_step.load(Ordering::Relaxed);
        (s != u32::MAX).then_some(s as usize)
    }
}

/// The auto-rhythm on the audio thread.
struct RhythmPlayer {
    template: Arc<Template>,
    step: usize,
    /// Sample time of the next step (fractional, so long runs stay on tempo).
    next: f64,
}

impl RhythmPlayer {
    /// Play `t` from the next step. On a beat the bar position is kept by
    /// the beat (a switch from eighths to sixteenths lands on the same
    /// beat), else by the step.
    fn switch(&mut self, t: &Arc<Template>) {
        if Arc::ptr_eq(&self.template, t) {
            return;
        }
        let (old, new) = (self.template.subdiv as usize, t.subdiv as usize);
        if old != new && old > 0 && self.step % old == 0 {
            self.step = self.step / old * new;
        }
        self.template = t.clone();
        self.step %= t.len().max(1);
    }
}

/// Lead-in before the first step after start.
const RHYTHM_LEAD: f64 = 0.03;
/// A chord asked for this soon (s) after a change point still takes that
/// point: a key pressed a hair late lands on the beat.
pub const CHANGE_GRACE: f64 = 0.05;
/// [`GuitarShared::rhythm_halt`] values.
pub const HALT_NOW: u32 = 1;
pub const HALT_ON_POINT: u32 = 2;

/// A score being played on the audio thread.
struct Player {
    perf: Arc<GuitarPerformance>,
    /// Seconds into the performance at the start of the next block.
    t: f64,
    /// Next action to schedule.
    next: usize,
}

pub struct GuitarEngine {
    sr: f32,
    pub strings: Vec<PluckedString>,
    body: GuitarBody,
    dc: DcBlock,
    rack: Rack,
    limiter: Limiter,
    rng: Rng,
    now: u64,
    pending: Vec<(u64, Event)>,
    c_glide: f32,
    peak: f32,
    scope_tmp: Vec<f32>,
    /// The block between the body and the output stage: the pedalboard
    /// (plugins included) runs on whole blocks.
    buf_l: Vec<f32>,
    buf_r: Vec<f32>,
    player: Option<Player>,
    play_gen_seen: u32,
    /// Frets set by the score (they win over the UI's while it plays).
    play_semis: [Option<f32>; STRINGS],
    rhythm: Option<RhythmPlayer>,
    rhythm_gen_seen: u32,
    /// The chord the strings hold (the left hand without the finger key):
    /// the UI's at once, or at the rhythm's next change point.
    hand_semis: [f32; STRINGS],
    hand_dead: [bool; STRINGS],
    hand_gen_seen: u32,
    // Snapshot at the last permitted manual change. Internal beat changes
    // must not bring a pending key press forward, even on a manual beat.
    manual: [(f32, bool); STRINGS],
    slot_shapes: [Option<Shape>; MAX_SLOTS],
    /// Sample time of the rhythm's last change point (for late presses).
    last_point: Option<u64>,
    /// The instrument, when one is the source.
    source: Option<InstSlot>,
    source_gen_seen: u32,
    /// Until when (sample time) the string models run beside the instrument:
    /// a muted string's dead thud is theirs.
    model_until: u64,
    /// The string models' block, kept while the instrument renders.
    buf_m: Vec<f32>,
    /// This block's left hand: frets, palm mute, muted strings, score playing.
    semis_now: [f32; STRINGS],
    palm_now: f32,
    dead_now: [bool; STRINGS],
    // metronome click: decaying sine
    click_env: f32,
    click_phase: f32,
    click_inc: f32,
    click_decay: f32,
}

impl GuitarEngine {
    pub fn new(sr: f32) -> Self {
        Self {
            sr,
            strings: GUITAR_STRINGS.iter().map(|s| PluckedString::new(*s, sr)).collect(),
            body: GuitarBody::new(sr),
            dc: DcBlock::new(20.0, sr),
            rack: Rack::new(sr),
            limiter: Limiter::new(sr),
            rng: Rng::new(0xC0FF_EE11),
            now: 0,
            pending: Vec::with_capacity(MAX_PENDING),
            c_glide: slew_coef(0.003, sr),
            peak: 0.0,
            scope_tmp: Vec::with_capacity(8192),
            buf_l: Vec::with_capacity(8192),
            buf_r: Vec::with_capacity(8192),
            player: None,
            play_gen_seen: 0,
            play_semis: [None; STRINGS],
            rhythm: None,
            rhythm_gen_seen: 0,
            hand_semis: [0.0; STRINGS],
            hand_dead: [false; STRINGS],
            hand_gen_seen: 0,
            manual: [(0.0, false); STRINGS],
            slot_shapes: [None; MAX_SLOTS],
            last_point: None,
            source: None,
            source_gen_seen: 0,
            model_until: 0,
            buf_m: Vec::with_capacity(8192),
            semis_now: [0.0; STRINGS],
            palm_now: 0.0,
            dead_now: [false; STRINGS],
            click_env: 0.0,
            click_phase: 0.0,
            click_inc: 0.0,
            click_decay: (-1.0 / (0.012 * sr)).exp(),
        }
    }

    /// Damp string `i` at sample `at` (at once if that is now): before a
    /// pluck on the same sample, which ends the damping.
    fn damp_at(&mut self, i: usize, at: u64) {
        if at <= self.now {
            self.fire(Event::Damp { string: i, delay: 0.0 }, 0);
        } else if self.pending.len() < MAX_PENDING {
            self.pending.push((at - 1, Event::Damp { string: i, delay: 0.0 }));
        }
    }

    fn take_hand(&mut self, shared: &GuitarShared) {
        let generation = shared.hand_gen.load(Ordering::Acquire);
        if let Ok(shapes) = shared.slot_shapes.try_lock() {
            self.slot_shapes = *shapes;
        }
        self.manual = std::array::from_fn(|i| (
            shared.semis[i].get().clamp(0.0, MAX_SEMIS),
            shared.dead[i].load(Ordering::Relaxed),
        ));
        if generation != self.hand_gen_seen {
            self.hand_gen_seen = generation;
            shared.hand_applied.store(generation, Ordering::Release);
        }
    }

    fn apply_slot(&mut self, shared: &GuitarShared, slot: Option<usize>, at: u64, damp: bool) {
        let auto = slot.and_then(|i| self.slot_shapes.get(i).copied().flatten().map(|shape| (i, shape)));
        shared.rhythm_slot.store(auto.map_or(u32::MAX, |(i, _)| i as u32), Ordering::Release);
        for i in 0..STRINGS {
            let (semis, dead) = match auto {
                Some((_, shape)) => (f32::from(shape[i].unwrap_or(0)).min(MAX_SEMIS), shape[i].is_none()),
                None => self.manual[i],
            };
            if semis != self.hand_semis[i] || dead != self.hand_dead[i] {
                self.hand_semis[i] = semis;
                self.hand_dead[i] = dead;
                if damp {
                    self.damp_at(i, at);
                }
            }
        }
    }

    /// Stop the rhythm's sound at sample `at`: its plucks still to come are
    /// dropped, every string damped.
    fn halt_strings(&mut self, at: u64) {
        self.pending.retain(|(t, e)| !(matches!(e, Event::Pluck { .. }) && *t >= at));
        for i in 0..STRINGS {
            self.damp_at(i, at);
        }
    }

    /// Schedule the auto-rhythm's steps that fall in this block, and bring
    /// the strings the chord the UI holds: at once, or on the rhythm's next
    /// change point while it plays.
    fn schedule_rhythm(&mut self, frames: usize, shared: &GuitarShared, score_playing: bool) {
        if shared.rhythm_halt.compare_exchange(HALT_NOW, 0, Ordering::AcqRel, Ordering::Acquire).is_ok() {
            self.halt_strings(self.now);
        }
        let change = ChangeAt::from_u32(shared.change_at.load(Ordering::Relaxed));
        if score_playing || !shared.rhythm_on.load(Ordering::Acquire) {
            if self.rhythm.take().is_some() {
                shared.rhythm_step.store(u32::MAX, Ordering::Relaxed);
            }
            self.last_point = None;
            self.take_hand(shared);
            self.apply_slot(shared, None, self.now, true);
            return;
        }
        // a new start begins at once; a pattern switch (or edit) comes in
        // like a chord change: at once, or on the next beat / bar
        let mut want: Option<Arc<Template>> = None;
        if let Ok(slot) = shared.rhythm.try_lock() {
            if let Some(t) = slot.as_ref() {
                let generation = shared.rhythm_gen.load(Ordering::Acquire);
                if generation != self.rhythm_gen_seen || self.rhythm.is_none() {
                    self.rhythm_gen_seen = generation;
                    self.last_point = None;
                    shared.rhythm_step.store(u32::MAX, Ordering::Relaxed);
                    shared.rhythm_slot.store(u32::MAX, Ordering::Release);
                    let next = self.now as f64 + RHYTHM_LEAD * self.sr as f64;
                    self.rhythm = Some(RhythmPlayer { template: t.clone(), step: 0, next });
                } else {
                    want = Some(t.clone());
                }
            }
        }
        let late = self.last_point.is_some_and(|p| (self.now.saturating_sub(p) as f64) <= CHANGE_GRACE * self.sr as f64);
        if change == ChangeAt::Now || late {
            let mut refresh = change == ChangeAt::Now || shared.hand_gen.load(Ordering::Acquire) != self.hand_gen_seen;
            if let (Some(r), Some(t)) = (&mut self.rhythm, &want) {
                if !Arc::ptr_eq(&r.template, t) && (change == ChangeAt::Now || r.template.subdiv == t.subdiv) {
                    r.switch(t);
                    refresh = true;
                }
            }
            if refresh {
                self.take_hand(shared);
                let slot = self.rhythm.as_ref().and_then(|r| {
                    let n = r.template.len();
                    shared.rhythm_step()?;
                    r.template.slot_at((r.step + n.saturating_sub(1)) % n.max(1))
                });
                self.apply_slot(shared, slot, self.now, !late || change == ChangeAt::Now);
            }
        }
        // the player is put back at the end (the hand changes on the way)
        let Some(mut r) = self.rhythm.take() else { return };
        if r.template.is_empty() {
            self.rhythm = Some(r);
            return;
        }
        let bpm = shared.bpm.get().clamp(super::rhythm::MIN_BPM, super::rhythm::MAX_BPM);
        let end = (self.now + frames as u64) as f64;
        let finger = shared.finger.load(Ordering::Acquire) as usize;
        let hardness = shared.hardness.get().clamp(0.0, 1.0);
        let pos = shared.pluck_pos.get().clamp(0.03, 0.45);
        let click = shared.click.load(Ordering::Relaxed);
        while r.next < end {
            r.step %= r.template.len();
            let at = r.next.max(self.now as f64) as u64;
            if change.is_point(r.step, r.template.subdiv as usize) {
                self.last_point = Some(at);
                if shared.rhythm_halt.compare_exchange(HALT_ON_POINT, 0, Ordering::AcqRel, Ordering::Acquire).is_ok() {
                    // one-shot stop: the bar ends on this beat, damped
                    shared.rhythm_on.store(false, Ordering::Release);
                    shared.rhythm_step.store(u32::MAX, Ordering::Relaxed);
                    self.last_point = None;
                    self.halt_strings(at);
                    self.take_hand(shared);
                    self.apply_slot(shared, None, at, false);
                    return;
                }
                if change != ChangeAt::Now {
                    self.take_hand(shared);
                    if let Some(t) = &want {
                        r.switch(t);
                    }
                }
            }
            if r.template.is_empty() {
                break;
            }
            let len = r.template.len();
            let sub = r.template.subdiv as usize;
            if r.step % sub == 0 || change == ChangeAt::Now {
                self.apply_slot(shared, r.template.slot_at(r.step), at, true);
            }
            let step_secs = 60.0 / bpm / sub as f32;
            let step_len = step_secs as f64 * self.sr as f64;
            let dead: [bool; STRINGS] = std::array::from_fn(|i| self.hand_dead[i] && i != finger);
            let plucks = r.template.plucks(r.step, &dead, step_secs);
            for p in plucks.as_slice() {
                // a little human timing and touch (not on the beat itself)
                let jitter = if p.delay > 0.0 { 0.0015 * self.rng.bipolar() } else { 0.0 };
                let amp = p.amp * (1.0 + 0.06 * self.rng.bipolar());
                let t = at + ((p.delay + jitter).max(0.0) * self.sr) as u64;
                if self.pending.len() < MAX_PENDING {
                    self.pending.push((t, Event::Pluck { string: p.string, amp, pos, hardness, delay: 0.0 }));
                }
            }
            if click && r.step % sub == 0 && self.pending.len() < MAX_PENDING {
                self.pending.push((at, Event::Click { accent: r.step == 0, delay: 0.0 }));
            }
            shared.rhythm_step.store(r.step as u32, Ordering::Relaxed);
            r.step = (r.step + 1) % len;
            r.next += step_len;
        }
        self.rhythm = Some(r);
    }

    /// Start, move or end score playback to match the UI's request.
    fn sync_player(&mut self, shared: &GuitarShared) {
        if !shared.playing.load(Ordering::Acquire) {
            if self.player.take().is_some() {
                self.end_playback();
            }
            return;
        }
        let generation = shared.play_gen.load(Ordering::Acquire);
        if generation != self.play_gen_seen {
            // never block the audio thread: try again next callback if busy
            if let Ok(slot) = shared.perf.try_lock() {
                self.play_gen_seen = generation;
                if let Some(perf) = slot.as_ref() {
                    let t = shared.play_start.get().max(0.0) as f64;
                    self.end_playback();
                    // start from the fretting the music has at that moment
                    let st = perf.state_at(t);
                    self.play_semis = std::array::from_fn(|i| Some(st.frets[i].unwrap_or(0) as f32));
                    self.player = Some(Player { perf: perf.clone(), t, next: perf.action_index(t) });
                }
            }
        }
    }

    /// Silence the strings and hand the frets back to the UI.
    fn end_playback(&mut self) {
        self.pending.clear();
        self.play_semis = [None; STRINGS];
        for s in &mut self.strings {
            s.damp(0.03);
        }
        if let Some(src) = &mut self.source {
            src.all_off(0);
        }
    }

    /// Take up the instrument the UI chose (or go back to the strings).
    fn sync_source(&mut self, shared: &GuitarShared) {
        let generation = shared.source_gen.load(Ordering::Acquire);
        if generation == self.source_gen_seen {
            return;
        }
        // never block the audio thread: try again next callback if busy
        let Ok(slot) = shared.source.try_lock() else { return };
        self.source_gen_seen = generation;
        let same = matches!((&self.source, slot.as_ref()), (Some(s), Some(d)) if Arc::ptr_eq(&s.dev, d));
        if !same {
            // the old one lets go of its notes and goes back to its device
            self.source = slot.as_ref().map(|d| InstSlot::new(d.clone(), self.sr));
            for s in &mut self.strings {
                s.damp(0.03);
            }
        }
    }

    /// Is an instrument the source?
    pub fn has_source(&self) -> bool {
        self.source.is_some()
    }

    /// Turn the performance's actions in this block into sample-exact events.
    fn schedule_block(&mut self, frames: usize, shared: &GuitarShared) {
        let Some(pl) = &mut self.player else { return };
        let dt = frames as f64 / self.sr as f64;
        let end = pl.t + dt;
        while pl.next < pl.perf.actions.len() && pl.perf.actions[pl.next].t < end {
            let a = pl.perf.actions[pl.next];
            pl.next += 1;
            let delay = (a.t - pl.t).max(0.0) as f32;
            let e = match a.action {
                Action::Fret { string, fret } => Event::Fret { string, semis: fret as f32, delay },
                Action::Pluck { string, amp, pos, hardness } => Event::Pluck { string, amp, pos, hardness, delay },
                Action::Damp { string } => Event::Damp { string, delay },
            };
            if self.pending.len() < MAX_PENDING {
                self.pending.push((self.now + (delay * self.sr) as u64, e));
            }
        }
        pl.t = end;
        shared.play_pos.set(pl.t as f32);
        if pl.t > pl.perf.duration + PLAY_TAIL {
            shared.playing.store(false, Ordering::Release);
        }
    }

    pub fn body_modes(&self) -> usize {
        self.body.mode_count()
    }

    /// Fire `e` at sample `offset` of the block.
    fn fire(&mut self, e: Event, offset: usize) {
        if let Some(src) = &mut self.source {
            let now = self.now;
            match e {
                Event::Pluck { string, amp, pos, hardness, .. } if string < STRINGS => {
                    if !self.dead_now[string] {
                        src.pluck(offset, now, string, self.play_semis[string].unwrap_or(self.semis_now[string]), amp, pos, hardness, self.palm_now);
                        return;
                    }
                    // a muted string: no note, but the string model's dead
                    // thud (its string is held muted below)
                    src.damp(offset, string);
                    self.model_until = now + (DEAD_THUD_SECS * self.sr) as u64;
                }
                Event::Damp { string, .. } if string < STRINGS => {
                    src.damp(offset, string);
                    return;
                }
                Event::Fret { string, semis, .. } if string < STRINGS => {
                    if self.player.is_some() {
                        let semis = semis.clamp(0.0, MAX_SEMIS);
                        self.play_semis[string] = Some(semis);
                        src.refret(offset, now, string, semis, true);
                    }
                    return;
                }
                _ => {}
            }
        }
        match e {
            Event::Pluck { string, amp, pos, hardness, .. } if string < STRINGS => {
                self.strings[string].pluck(amp.clamp(0.0, 1.5), pos, hardness.clamp(0.0, 1.0), &mut self.rng);
            }
            Event::Damp { string, .. } if string < STRINGS => self.strings[string].damp(0.03),
            Event::Click { accent, .. } => {
                self.click_env = if accent { 0.32 } else { 0.2 };
                self.click_phase = 0.0;
                let f = if accent { 1760.0 } else { 1175.0 };
                self.click_inc = std::f32::consts::TAU * f / self.sr;
            }
            Event::Fret { string, semis, .. } if string < STRINGS => {
                // only while a score plays (a stale one after stop is ignored)
                if self.player.is_some() {
                    self.play_semis[string] = Some(semis.clamp(0.0, MAX_SEMIS));
                }
            }
            _ => {}
        }
    }

    pub fn render(&mut self, shared: &GuitarShared, out: &mut [f32], channels: usize) {
        // One fret/mute state per render block. Split before a rhythm step
        // so that a new chord cannot retune the tail of the previous one.
        if channels == 0 {
            return;
        }
        let mut remaining = out;
        while remaining.len() >= channels {
            let frames = remaining.len() / channels;
            let count = if shared.rhythm_running() && !shared.is_playing() {
                let restart = shared.rhythm_gen.load(Ordering::Acquire) != self.rhythm_gen_seen;
                let until = match &self.rhythm {
                    Some(r) if !restart => (r.next as u64).saturating_sub(self.now) as usize,
                    _ => (RHYTHM_LEAD * self.sr as f64) as usize,
                };
                // On the step itself use at most the shortest possible step.
                let min_step = (self.sr * 60.0 / super::rhythm::MAX_BPM / 4.0) as usize;
                frames.min(if until == 0 { min_step } else { until }.max(1))
            } else {
                frames
            };
            let (block, rest) = remaining.split_at_mut(count * channels);
            self.render_block(shared, block, channels);
            remaining = rest;
        }
    }

    fn render_block(&mut self, shared: &GuitarShared, out: &mut [f32], channels: usize) {
        // ---- controls ----
        if let Ok(mut q) = shared.events.try_lock() {
            for e in q.drain(..) {
                if self.pending.len() < MAX_PENDING {
                    let at = self.now + (e.delay().max(0.0) * self.sr) as u64;
                    self.pending.push((at, e));
                }
            }
        }
        self.sync_player(shared);
        let playing = self.player.is_some();
        if playing {
            self.schedule_block(out.len() / channels.max(1), shared);
        }
        self.schedule_rhythm(out.len() / channels.max(1), shared, playing);
        self.sync_source(shared);
        // the chord the strings hold, the finger key over it
        let finger = shared.finger.load(Ordering::Acquire) as usize;
        let finger_semis = shared.finger_semis.get().clamp(0.0, MAX_SEMIS);
        let semis_t: [f32; STRINGS] = std::array::from_fn(|i| if i == finger { finger_semis } else { self.hand_semis[i] });
        // the score plays with an open, unmuted hand
        let palm = if playing { 0.0 } else { shared.palm.get().clamp(0.0, 1.0) };
        self.semis_now = semis_t;
        self.palm_now = palm;
        self.dead_now = std::array::from_fn(|i| !playing && self.hand_dead[i] && i != finger);
        if let Some(src) = &mut self.source {
            src.palm_mute(self.now, palm);
            // the left hand moving under a ringing string (a scale key, a
            // finger lifted) keeps it sounding at the new fret, as the string
            // models glide; a chord change comes with damps, a muted string
            // stops (the score's frets come as events instead)
            for i in 0..STRINGS {
                let target = self.play_semis[i].unwrap_or(semis_t[i]);
                if self.dead_now[i] {
                    if src.sounding(i).is_some() {
                        src.damp(0, i);
                    }
                } else if src.sounding(i).is_some_and(|n| n != super::source::note_of(i, target)) {
                    src.refret(0, self.now, i, target, true);
                }
            }
        }
        // palm mute: T60 down to ~0.25 s; a left-hand-muted string dies in ~40 ms
        for (i, s) in self.strings.iter_mut().enumerate() {
            if self.dead_now[i] {
                s.set_mute(0.04, 0.9);
            } else if palm > 0.01 {
                s.set_mute(0.25 / palm, 0.85 * palm);
            } else {
                s.set_mute(f32::INFINITY, 0.0);
            }
        }
        let volume = shared.volume.get();
        self.rack.begin(&shared.board);
        let limit_on = shared.board.limiter_on();
        let limit_drive = limiter_drive(shared.board.limiter_push());
        let mut min_gain = 1.0f32;
        self.scope_tmp.clear();

        let frames = out.len() / channels.max(1);
        self.buf_l.resize(frames, 0.0);
        // with an instrument, do the string models play (a dead thud) this block?
        let models = self.source.is_none() || self.now < self.model_until;
        let mut next_due = self.pending.iter().map(|p| p.0).min().unwrap_or(u64::MAX);
        for f in 0..frames {
            if self.now >= next_due {
                let mut k = 0;
                while k < self.pending.len() {
                    if self.pending[k].0 <= self.now {
                        let (_, e) = self.pending.swap_remove(k);
                        self.fire(e, f);
                    } else {
                        k += 1;
                    }
                }
                next_due = self.pending.iter().map(|p| p.0).min().unwrap_or(u64::MAX);
            }
            self.now += 1;

            // ---- an instrument: notes only, its sound comes per block ----
            if let Some(src) = &mut self.source {
                src.tick(f, self.now);
                if !models {
                    self.buf_l[f] = 0.0;
                    continue;
                }
            }

            // ---- strings ----
            let mut ys = [[0.0f32; 2]; STRINGS];
            let mut sum_v = 0.0;
            for (i, s) in self.strings.iter_mut().enumerate() {
                let target = self.play_semis[i].unwrap_or(semis_t[i]);
                let semis = target + (s.semis - target) * self.c_glide;
                s.tune(if (semis - target).abs() < 1e-4 { target } else { semis });
                ys[i] = s.arrive();
                sum_v += ys[i][0];
            }
            // one bridge for all strings: reflection I - (2a/N) 11^T stays passive
            let couple = 2.0 * BRIDGE_COUPLING / STRINGS as f32 * sum_v;
            let mut force = 0.0;
            for (i, s) in self.strings.iter_mut().enumerate() {
                let (v, h) = s.bridge();
                force += s.spec.drive * (v + HORIZONTAL_DRIVE * h);
                s.depart([ys[i][0] - couple, ys[i][1]]);
            }

            // ---- body ----
            self.buf_l[f] = self.dc.tick(self.body.tick(force)) * OUTPUT_GAIN;
        }

        self.buf_r.clear();
        self.buf_r.extend_from_slice(&self.buf_l);
        if let Some(src) = &mut self.source {
            if models {
                self.buf_m.clear();
                self.buf_m.extend_from_slice(&self.buf_l);
            }
            src.render(&mut self.buf_l, &mut self.buf_r);
            if models {
                // the dead thuds, at the instrument's loudness
                for (f, m) in self.buf_m.iter().enumerate() {
                    self.buf_l[f] += DEAD_THUD_GAIN * m;
                    self.buf_r[f] += DEAD_THUD_GAIN * m;
                }
            }
        }

        // ---- pedalboard (a block at a time) ----
        self.rack.process(&mut self.buf_l, &mut self.buf_r);

        // ---- volume -> limiter -> out ----
        for (f, frame) in out.chunks_mut(channels).enumerate() {
            let (l, r) = (self.buf_l[f] * volume, self.buf_r[f] * volume);
            let (l, r) = if limit_on {
                let out = self.limiter.tick(l * limit_drive, r * limit_drive);
                min_gain = min_gain.min(self.limiter.gain());
                out
            } else {
                // no limiter: what a sound card does with overs
                (l.clamp(-1.0, 1.0), r.clamp(-1.0, 1.0))
            };
            self.peak = self.peak.max(l.abs()) * 0.99995;
            // the metronome sits on top of the guitar (not through the pedals)
            let (l, r) = if self.click_env > 1e-4 {
                let c = self.click_env * self.click_phase.sin();
                self.click_phase += self.click_inc;
                self.click_env *= self.click_decay;
                ((l + c).clamp(-1.0, 1.0), (r + c).clamp(-1.0, 1.0))
            } else {
                (l, r)
            };
            frame[0] = l;
            if channels > 1 {
                frame[1] = r;
                for x in frame.iter_mut().skip(2) {
                    *x = 0.5 * (l + r);
                }
            }
            self.scope_tmp.push(0.5 * (l + r));
        }

        // ---- meters ----
        for (i, s) in self.strings.iter().enumerate() {
            shared.level[i].set(match &self.source {
                Some(src) => src.level(i),
                None => s.level,
            });
        }
        shared.peak.set(self.peak);
        self.rack.end(&shared.board);
        shared.board.reduction_db.set((-20.0 * min_gain.max(1e-4).log10()).max(0.0));
        if let Ok(mut scope) = shared.scope.try_lock() {
            for &x in &self.scope_tmp {
                let p = scope.pos;
                scope.data[p] = x;
                scope.pos = (p + 1) % SCOPE_LEN;
            }
        }
    }
}

/// Runs the guitar on the audio thread.
pub struct GuitarAudio {
    pub engine: GuitarEngine,
    pub shared: Arc<GuitarShared>,
}

impl AudioRender for GuitarAudio {
    fn render(&mut self, out: &mut [f32], channels: usize) {
        self.engine.render(&self.shared, out, channels);
    }
    fn body_modes(&self) -> usize {
        self.engine.body_modes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guitar::board::{DeviceState, KINDS, Kind, MAX_KNOBS};

    const SR: f32 = 48000.0;

    fn estimate_f0(x: &[f32], fmin: f32, fmax: f32) -> f32 {
        let lag_min = (SR / fmax) as usize;
        let lag_max = (SR / fmin) as usize;
        let ac = |lag: usize| -> f32 { x.iter().zip(&x[lag..]).map(|(a, b)| a * b).sum() };
        let mut best = (lag_min, f32::MIN);
        for lag in lag_min..=lag_max {
            let c = ac(lag);
            if c > best.1 {
                best = (lag, c);
            }
        }
        let l = best.0;
        let (a, b, c) = (ac(l - 1), ac(l), ac(l + 1));
        let shift = 0.5 * (a - c) / (a - 2.0 * b + c);
        SR / (l as f32 + shift)
    }

    fn cents(f: f32, target: f32) -> f32 {
        1200.0 * (f / target).log2()
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    /// Pluck one string and render `seconds` of mono audio.
    fn pluck(string: usize, semis: f32, seconds: f32, palm: f32) -> Vec<f32> {
        let shared = GuitarShared::default();
        shared.board.set_on(Kind::Reverb, false);
        shared.palm.set(palm);
        shared.semis[string].set(semis);
        let mut e = GuitarEngine::new(SR);
        let mut warm = vec![0.0; 960];
        e.render(&shared, &mut warm, 1);
        shared.send(Event::Pluck { string, amp: 0.8, pos: 0.18, hardness: 0.6, delay: 0.0 });
        let mut out = vec![0.0; (seconds * SR) as usize];
        for b in out.chunks_mut(512) {
            e.render(&shared, b, 1);
        }
        out
    }

    #[test]
    fn open_strings_are_in_tune() {
        for (i, s) in GUITAR_STRINGS.iter().enumerate() {
            let f = crate::music::midi_to_hz(s.open_midi as f32);
            let out = pluck(i, 0.0, 0.8, 0.0);
            let f0 = estimate_f0(&out[14400..33600], f * 0.75, f * 1.35);
            assert!(cents(f0, f).abs() < 6.0, "{}: {f0} Hz vs {f}", s.name);
        }
    }

    #[test]
    fn fretted_notes_are_in_tune() {
        for (string, fret, target) in [(1usize, 7.0, 164.81), (3, 2.0, 220.0), (5, 12.0, 659.26)] {
            let out = pluck(string, fret, 0.8, 0.0);
            let f0 = estimate_f0(&out[14400..33600], target * 0.75, target * 1.35);
            assert!(cents(f0, target).abs() < 6.0, "string {string} fret {fret}: {f0} vs {target}");
        }
    }

    #[test]
    fn a_pluck_is_loud_and_rings_down() {
        let out = pluck(2, 0.0, 3.0, 0.0);
        let early = rms(&out[2400..12000]);
        let late = rms(&out[120000..139200]);
        assert!(early > 0.03, "too quiet: {early}");
        assert!(late < early * 0.5, "no decay: {late} vs {early}");
        assert!(late > early * 0.02, "dies too fast: {late} vs {early}");
        assert!(out.iter().all(|x| x.is_finite() && x.abs() <= 1.0));
    }

    #[test]
    fn palm_mute_shortens_the_note() {
        let open = pluck(1, 0.0, 1.0, 0.0);
        let muted = pluck(1, 0.0, 1.0, 1.0);
        let tail = 28800..38400;
        assert!(rms(&muted[tail.clone()]) < rms(&open[tail]) * 0.2);
    }

    #[test]
    fn left_hand_muted_string_only_thumps() {
        let shared = GuitarShared::default();
        shared.board.set_on(Kind::Reverb, false);
        shared.dead[0].store(true, Ordering::Relaxed);
        let mut e = GuitarEngine::new(SR);
        shared.send(Event::Pluck { string: 0, amp: 1.0, pos: 0.2, hardness: 1.0, delay: 0.0 });
        let mut out = vec![0.0; 24000];
        e.render(&shared, &mut out, 1);
        assert!(rms(&out[14400..24000]) < 0.002, "muted string rings: {}", rms(&out[14400..24000]));
    }

    #[test]
    fn strum_events_keep_their_timing() {
        let shared = GuitarShared::default();
        let mut e = GuitarEngine::new(SR);
        shared.send(Event::Pluck { string: 4, amp: 1.0, pos: 0.2, hardness: 1.0, delay: 0.05 });
        let mut out = vec![0.0; 4800];
        e.render(&shared, &mut out, 1);
        // nothing before 50 ms, sound after
        assert!(out[..2350].iter().all(|x| x.abs() < 1e-6));
        assert!(out[2500..].iter().any(|x| x.abs() > 1e-3));
    }

    #[test]
    fn hard_strum_stays_stable() {
        let shared = GuitarShared::default();
        let mut e = GuitarEngine::new(SR);
        for i in 0..STRINGS {
            shared.semis[i].set(MAX_SEMIS);
            shared.send(Event::Pluck { string: i, amp: 1.5, pos: 0.03, hardness: 1.0, delay: i as f32 * 0.003 });
        }
        let mut out = vec![0.0; 96000];
        for b in out.chunks_mut(256) {
            e.render(&shared, b, 2);
        }
        assert!(out.iter().all(|x| x.is_finite() && x.abs() <= 1.0));
        assert!(out.iter().any(|x| x.abs() > 0.05));
    }

    /// Six strings struck as hard as the UI allows, volume at maximum.
    fn loud_strum(setup: impl Fn(&GuitarShared)) -> (Vec<f32>, GuitarShared) {
        let shared = GuitarShared::default();
        shared.volume.set(1.5);
        setup(&shared);
        let mut e = GuitarEngine::new(SR);
        for i in 0..STRINGS {
            shared.send(Event::Pluck { string: i, amp: 1.5, pos: 0.05, hardness: 1.0, delay: i as f32 * 0.004 });
        }
        let mut out = vec![0.0; 48000 * 2];
        for b in out.chunks_mut(512) {
            e.render(&shared, b, 2);
        }
        (out, shared)
    }

    #[test]
    fn loud_strum_is_limited_not_clipped() {
        let (out, shared) = loud_strum(|_| {});
        let peak = out.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(peak <= crate::fx::Limiter::CEILING + 1e-6, "peak {peak}");
        // it really had to work: the input went well over full scale
        let (raw, _) = loud_strum(|s| s.board.set_limiter(false));
        let raw_peak = raw.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(raw_peak > 0.95, "test strum is not loud enough ({raw_peak})");
        assert!(shared.board.limiter_on());
    }

    #[test]
    fn every_pedal_on_stays_sane() {
        let (out, _) = loud_strum(|s| {
            let all: Vec<DeviceState> = KINDS.iter().map(|&k| DeviceState::new(k, true, &[1.0; MAX_KNOBS])).collect();
            s.board.load_states(&all);
        });
        assert!(out.iter().all(|x| x.is_finite() && x.abs() <= crate::fx::Limiter::CEILING + 1e-6));
        assert!(rms(&out[48000..]) > 0.05);
    }

    #[test]
    fn score_plays_on_the_exact_samples() {
        use crate::guitar::perform::GuitarPerformance;
        use crate::score::{Note, Score};
        // A2 then E4, one second each at 60 bpm
        let notes = vec![
            Note { start: 0.0, dur: 1.0, pitches: vec![45], dynamic: 0.7, measure: 1, ..Default::default() },
            Note { start: 1.0, dur: 1.0, pitches: vec![64], dynamic: 0.7, measure: 1, ..Default::default() },
        ];
        let sc = Score { title: "t".into(), part_name: String::new(), notes, tempo: vec![(0.0, 60.0)], length: 2.0 };
        let perf = std::sync::Arc::new(GuitarPerformance::build(&sc, 1.0).unwrap());
        let shared = GuitarShared::default();
        shared.board.set_on(Kind::Reverb, false);
        let mut e = GuitarEngine::new(SR);
        shared.play_from(perf, 0.0);
        let mut out = vec![0.0; (2.5 * SR) as usize];
        for b in out.chunks_mut(480) {
            e.render(&shared, b, 1);
        }
        let lat = e.limiter.latency();
        // silence before the first pluck, then sound
        assert!(out[..lat].iter().all(|x| x.abs() < 1e-6));
        assert!(rms(&out[lat + 480..lat + 4800]) > 0.01);
        // pitch of each note
        let a = estimate_f0(&out[9600..33600], 80.0, 150.0);
        assert!(cents(a, 110.0).abs() < 8.0, "A2: {a}");
        let e4 = estimate_f0(&out[57600..81600], 250.0, 450.0);
        assert!(cents(e4, 329.63).abs() < 8.0, "E4: {e4}");
        // damped after its written length: quiet well before the tail ends
        assert!(rms(&out[110000..120000]) < 0.2 * rms(&out[57600..67600]));
        assert!(shared.play_pos.get() > 2.4);
    }

    #[test]
    fn stopping_hands_the_frets_back() {
        let shared = GuitarShared::default();
        let sc = crate::score::load(std::path::Path::new("scores/mountain_king.musicxml")).unwrap();
        let perf = std::sync::Arc::new(crate::guitar::perform::GuitarPerformance::build(&sc, 1.0).unwrap());
        let mut e = GuitarEngine::new(SR);
        shared.play_from(perf.clone(), 3.0);
        let mut out = vec![0.0; 4800];
        e.render(&shared, &mut out, 1);
        assert!(e.play_semis.iter().all(|s| s.is_some()));
        shared.stop();
        e.render(&shared, &mut out, 1);
        assert!(e.play_semis.iter().all(|s| s.is_none()) && e.pending.is_empty());
        // seeking: the player restarts where asked
        shared.play_from(perf, 10.0);
        e.render(&shared, &mut out, 1);
        assert!((shared.play_pos.get() - 10.1).abs() < 0.01);
    }

    #[test]
    fn rhythm_steps_land_on_the_beat() {
        use crate::guitar::rhythm::{Mode, Template};
        // quarter downs at 120 bpm: a strum every 0.5 s, beat 1 accented
        let mut t = Template::new("t", Mode::Strum, 4, 2);
        t.steps = Template::parse_steps(Mode::Strum, "D> - D - D - D -");
        let shared = GuitarShared::default();
        shared.board.set_on(Kind::Reverb, false);
        shared.click.store(false, Ordering::Relaxed);
        shared.bpm.set(120.0);
        let mut e = GuitarEngine::new(SR);
        shared.start_rhythm(std::sync::Arc::new(t));
        let mut out = vec![0.0; (2.2 * SR) as usize];
        let mut steps_seen = Vec::new();
        for b in out.chunks_mut(480) {
            e.render(&shared, b, 1);
            if let Some(s) = shared.rhythm_step() {
                if steps_seen.last() != Some(&s) {
                    steps_seen.push(s);
                }
            }
        }
        assert_eq!(&steps_seen[..4], &[0, 1, 2, 3]);
        // onsets: energy jumps right after each strum (lead-in + latency)
        let lat = e.limiter.latency() + (RHYTHM_LEAD * SR as f64) as usize;
        for k in 0..4 {
            let at = lat + (k as f32 * 0.5 * SR) as usize;
            let before = rms(&out[at.saturating_sub(2400).max(1)..at.saturating_sub(240).max(2)]);
            let after = rms(&out[at + 240..at + 2400]);
            assert!(after > 0.02 && after > 1.5 * before, "strum {k}: before {before} after {after}");
        }
        // silence before the first one
        assert!(out[..lat].iter().all(|x| x.abs() < 1e-6));
        shared.stop_rhythm();
        let mut tail = vec![0.0; 480];
        e.render(&shared, &mut tail, 1);
        assert_eq!(shared.rhythm_step(), None);
    }

    #[test]
    fn rhythm_follows_the_chord_and_clicks() {
        use crate::guitar::rhythm::{Mode, Template};
        let mut t = Template::new("t", Mode::Arpeggio, 4, 2);
        t.steps = Template::parse_steps(Mode::Arpeggio, "b - - - - - - -");
        let shared = GuitarShared::default();
        shared.board.set_on(Kind::Reverb, false);
        shared.bpm.set(120.0);
        // C shape: low E muted, A string at fret 3 -> the bass is C3
        shared.dead[0].store(true, Ordering::Relaxed);
        shared.semis[1].set(3.0);
        let mut e = GuitarEngine::new(SR);
        shared.start_rhythm(std::sync::Arc::new(t));
        let mut out = vec![0.0; (1.0 * SR) as usize];
        for b in out.chunks_mut(480) {
            e.render(&shared, b, 1);
        }
        let f = estimate_f0(&out[9600..33600], 100.0, 170.0);
        assert!(cents(f, 130.81).abs() < 10.0, "bass C3: {f}");
        // the click is on top of it at the start of the beat
        assert!(out[(0.031 * SR) as usize..(0.034 * SR) as usize].iter().any(|x| x.abs() > 0.05));
    }

    /// Quarter downs, 4/4 in eighths: at 120 bpm a step every 0.25 s, a beat every 0.5 s.
    fn quarter_downs() -> Arc<Template> {
        use crate::guitar::rhythm::Mode;
        let mut t = Template::new("t", Mode::Strum, 4, 2);
        t.steps = Template::parse_steps(Mode::Strum, "D> - D - D - D -");
        Arc::new(t)
    }

    /// A rhythm engine at 120 bpm, no reverb or click, changing chords on `change`.
    fn rhythm_rig(change: ChangeAt) -> (GuitarEngine, GuitarShared) {
        let shared = GuitarShared::default();
        shared.board.set_on(Kind::Reverb, false);
        shared.click.store(false, Ordering::Relaxed);
        shared.bpm.set(120.0);
        shared.set_change_at(change);
        shared.start_rhythm(quarter_downs());
        (GuitarEngine::new(SR), shared)
    }

    /// Render 10 ms blocks until the rhythm is on `step` (at most 3 s).
    fn render_to_step(e: &mut GuitarEngine, shared: &GuitarShared, step: usize) {
        let mut b = vec![0.0; 480];
        for _ in 0..300 {
            e.render(shared, &mut b, 1);
            if shared.rhythm_step() == Some(step) {
                return;
            }
        }
        panic!("never reached step {step}");
    }

    fn render_secs(e: &mut GuitarEngine, shared: &GuitarShared, secs: f32) -> Vec<f32> {
        let mut out = vec![0.0; (secs * SR) as usize];
        for b in out.chunks_mut(480) {
            e.render(shared, b, 1);
        }
        out
    }

    #[test]
    fn medley_walks_four_beats_from_one_press_and_returns_to_am() {
        use crate::guitar::chordset::ChordBank;
        use crate::guitar::preset::PresetBank;
        use crate::guitar::rhythm::{MEDLEY, RhythmBank, pick_template};
        use crate::i18n::Lang;

        let presets = PresetBank::defaults(Lang::Ko);
        let preset = presets.presets.iter().find(|p| p.name == MEDLEY).unwrap();
        let chords = ChordBank::defaults(Lang::Ko);
        let set = &chords.sets[chords.index_of(preset.chords.as_ref().unwrap()).unwrap()];
        let bank = RhythmBank::defaults(Lang::Ko);
        let mut selected = bank.index_of(&preset.template).unwrap();
        let mut base = None;
        let mut engine = GuitarEngine::new(SR);
        let shared = GuitarShared::default();
        shared.board.set_on(Kind::Reverb, false);
        shared.click.store(false, Ordering::Relaxed);
        shared.bpm.set(preset.bpm);
        shared.hardness.set(preset.hardness);
        shared.pluck_pos.set(preset.pluck);
        shared.set_change_at(preset.change);
        shared.set_chord_slots(Some(set), preset.capo as u8);

        // Negative keys use Shift. No key 6, 7 or 8 is ever sent.
        let keys: [i32; 16] = [1, 2, 3, 4, 1, 2, 3, 4, -1, 2, -3, 5, -1, 2, -3, 5];
        let mut audio = Vec::new();
        let mut count = 0;
        for key in keys {
            let i = key.unsigned_abs() as usize - 1;
            let slot = &set.slots[i];
            let main = slot.template.as_deref().and_then(|s| bank.index_of(s));
            let var = slot.variation.as_deref().and_then(|s| bank.index_of(s)).filter(|_| key < 0);
            (selected, base) = pick_template(selected, base, main, var);
            let t = Arc::new(bank.templates[selected].clone());
            let expected = match key {
                5 => "b> 23 b 23 b 23 b 23",
                -1 | -3 => "b> 234 - b 234 -",
                _ => "b> - 234 - 234 -",
            };
            assert_eq!(t.steps_text(), expected);
            for (s, fret) in slot.shape.iter().enumerate() {
                shared.semis[s].set(fret.unwrap_or(0) as f32 + preset.capo as f32);
                shared.dead[s].store(fret.is_none(), Ordering::Relaxed);
            }
            let request = shared.new_chord();
            if count == 0 {
                shared.start_rhythm(t.clone());
            } else {
                shared.set_rhythm(t.clone());
            }
            for step in 0..t.len() {
                let mut block = [0.0; 257];
                while shared.rhythm_step() != Some(step) {
                    engine.render(&shared, &mut block, 1);
                    audio.extend_from_slice(&block);
                    assert!(audio.len() < 18 * SR as usize, "stalled at key {key}, step {step}");
                }
                assert_eq!(shared.chord_applied(), request);
                let auto = (key == 5).then_some(4 + step / 2);
                assert_eq!(shared.rhythm_slot(), auto);
                let shape = set.slots[auto.unwrap_or(i)].shape;
                assert_eq!(engine.hand_dead, shape.map(|f| f.is_none()));
                for (s, fret) in shape.iter().enumerate() {
                    if let Some(f) = fret {
                        assert_eq!(engine.hand_semis[s], *f as f32 + 1.0);
                    }
                }
                if key == 5 && step % 2 == 0 {
                    let bass = t.plucks(step, &engine.hand_dead, 0.17).list[0].string;
                    let midi = GUITAR_STRINGS[bass].open_midi + engine.hand_semis[bass] as i32;
                    assert_eq!(midi, [53, 51, 49, 48][step / 2]);
                }
                count += 1;
            }
        }
        assert_eq!(count, 100);
        shared.halt_rhythm_on_point();
        audio.extend(render_secs(&mut engine, &shared, 0.45));
        assert!(!shared.rhythm_running());
        assert_eq!(shared.rhythm_slot(), None);
        assert!(audio.iter().all(|v| v.is_finite()));
        assert!(rms(&audio) > 0.01);
    }

    #[test]
    fn missing_slots_use_the_manual_chord_and_pending_changes_wait() {
        use crate::guitar::chordset::ChordBank;
        use crate::i18n::Lang;
        let (mut e, shared) = rhythm_rig(ChangeAt::Bar);
        let mut chords = ChordBank::defaults(Lang::En);
        chords.sets[0].slots.truncate(2);
        shared.set_chord_slots(Some(&chords.sets[0]), 1);
        let mut t = (*quarter_downs()).clone();
        t.set_slots("1 8 - 2");
        shared.start_rhythm(Arc::new(t));
        render_to_step(&mut e, &shared, 0);
        assert_eq!(shared.rhythm_slot(), Some(0));
        assert_eq!(e.hand_semis[0], 4.0);
        render_to_step(&mut e, &shared, 1);
        shared.semis[0].set(5.0);
        let request = shared.new_chord();
        for step in [2, 4] {
            render_to_step(&mut e, &shared, step);
            assert_eq!(shared.rhythm_slot(), None);
            assert_eq!(e.hand_semis[0], 0.0);
            assert_ne!(shared.chord_applied(), request);
        }
        render_to_step(&mut e, &shared, 6);
        assert_eq!(shared.rhythm_slot(), Some(1));
        render_to_step(&mut e, &shared, 0);
        assert_eq!(shared.rhythm_slot(), Some(0));
        assert_eq!(shared.chord_applied(), request);
        shared.stop_rhythm();
        render_secs(&mut e, &shared, 0.01);
        assert_eq!(shared.rhythm_slot(), None);
        assert_eq!(e.hand_semis[0], 5.0);
    }

    #[test]
    fn chord_change_waits_for_the_beat() {
        let (mut e, shared) = rhythm_rig(ChangeAt::Beat);
        render_to_step(&mut e, &shared, 1); // the off-beat after beat 1
        render_secs(&mut e, &shared, 0.1); // well past the late-press grace
        shared.semis[1].set(3.0);
        shared.dead[0].store(true, Ordering::Relaxed);
        let g = shared.new_chord();
        render_secs(&mut e, &shared, 0.05);
        assert_ne!(shared.chord_applied(), g, "waits for beat 2");
        assert_eq!((e.hand_semis[1], e.hand_dead[0]), (0.0, false));
        render_to_step(&mut e, &shared, 2);
        assert_eq!(shared.chord_applied(), g, "takes beat 2");
        assert_eq!((e.hand_semis[1], e.hand_dead[0]), (3.0, true));
    }

    #[test]
    fn chord_change_waits_for_the_bar() {
        let (mut e, shared) = rhythm_rig(ChangeAt::Bar);
        render_to_step(&mut e, &shared, 1);
        render_secs(&mut e, &shared, 0.1);
        shared.semis[2].set(2.0);
        let g = shared.new_chord();
        for step in [2, 4, 6] {
            render_to_step(&mut e, &shared, step);
            assert_ne!(shared.chord_applied(), g, "not on step {step}");
        }
        render_to_step(&mut e, &shared, 0);
        assert_eq!(shared.chord_applied(), g, "the next bar");
        assert_eq!(e.hand_semis[2], 2.0);
    }

    #[test]
    fn a_pattern_switch_comes_in_like_a_chord() {
        use crate::guitar::rhythm::Mode;
        let mut t = Template::new("16ths", Mode::Strum, 4, 4);
        t.steps = Template::parse_steps(Mode::Strum, "D - U - D - U - D - U - D - U -");
        let t = Arc::new(t);
        let plays_new = |e: &GuitarEngine| e.rhythm.as_ref().is_some_and(|r| Arc::ptr_eq(&r.template, &t));
        // next bar: the old pattern plays the bar out
        let (mut e, shared) = rhythm_rig(ChangeAt::Bar);
        render_to_step(&mut e, &shared, 1);
        render_secs(&mut e, &shared, 0.1);
        shared.set_rhythm(t.clone());
        render_to_step(&mut e, &shared, 6);
        assert!(!plays_new(&e), "not before the bar");
        render_to_step(&mut e, &shared, 0);
        assert!(plays_new(&e), "on the bar");
        // next beat: eighths to sixteenths keep the beat (beat 2 = step 2 -> step 4)
        let (mut e, shared) = rhythm_rig(ChangeAt::Beat);
        render_to_step(&mut e, &shared, 1);
        render_secs(&mut e, &shared, 0.1);
        shared.set_rhythm(t.clone());
        render_secs(&mut e, &shared, 0.05);
        assert!(!plays_new(&e), "waits for beat 2");
        let mut b = vec![0.0; 480];
        while shared.rhythm_step() == Some(1) {
            e.render(&shared, &mut b, 1);
        }
        assert!(plays_new(&e));
        assert_eq!(shared.rhythm_step(), Some(4), "beat 2 in sixteenths");
        // change now: at once
        let (mut e, shared) = rhythm_rig(ChangeAt::Now);
        render_to_step(&mut e, &shared, 1);
        shared.set_rhythm(t.clone());
        render_secs(&mut e, &shared, 0.01);
        assert!(plays_new(&e));
    }

    #[test]
    fn a_late_press_still_takes_the_beat() {
        let (mut e, shared) = rhythm_rig(ChangeAt::Beat);
        render_to_step(&mut e, &shared, 2);
        render_secs(&mut e, &shared, 0.02); // 20 ms late
        shared.semis[1].set(3.0);
        let g = shared.new_chord();
        render_secs(&mut e, &shared, 0.01);
        assert_eq!(shared.chord_applied(), g, "within the grace: this beat");
        // later than that: the next beat
        render_secs(&mut e, &shared, 0.1);
        shared.semis[1].set(5.0);
        let g = shared.new_chord();
        render_secs(&mut e, &shared, 0.05);
        assert_ne!(shared.chord_applied(), g);
        render_to_step(&mut e, &shared, 4);
        assert_eq!(shared.chord_applied(), g);
    }

    #[test]
    fn without_the_rhythm_or_on_now_a_chord_takes_at_once() {
        let shared = GuitarShared::default();
        shared.set_change_at(ChangeAt::Bar);
        let mut e = GuitarEngine::new(SR);
        shared.semis[3].set(2.0);
        let g = shared.new_chord();
        render_secs(&mut e, &shared, 0.01);
        assert_eq!((shared.chord_applied(), e.hand_semis[3]), (g, 2.0), "no rhythm: no waiting");
        let (mut e, shared) = rhythm_rig(ChangeAt::Now);
        render_to_step(&mut e, &shared, 1);
        render_secs(&mut e, &shared, 0.1);
        shared.semis[3].set(2.0);
        let g = shared.new_chord();
        render_secs(&mut e, &shared, 0.01);
        assert_eq!((shared.chord_applied(), e.hand_semis[3]), (g, 2.0), "change now");
    }

    #[test]
    fn a_finger_key_never_waits() {
        let (mut e, shared) = rhythm_rig(ChangeAt::Bar);
        render_to_step(&mut e, &shared, 1);
        shared.set_finger(Some((1, 5.0)));
        render_secs(&mut e, &shared, 0.01);
        assert_eq!(e.semis_now[1], 5.0);
        assert!(!e.dead_now[1]);
        shared.set_finger(None);
        render_secs(&mut e, &shared, 0.01);
        assert_eq!(e.semis_now[1], 0.0, "back to the chord");
    }

    #[test]
    fn a_one_shot_stop_ends_on_the_beat() {
        let (mut e, shared) = rhythm_rig(ChangeAt::Beat);
        render_to_step(&mut e, &shared, 1);
        shared.halt_rhythm_on_point();
        assert!(shared.halt_pending());
        // still playing until beat 2 (0.25 s on)
        render_secs(&mut e, &shared, 0.15);
        assert!(shared.rhythm_running());
        let out = render_secs(&mut e, &shared, 0.4);
        assert!(!shared.rhythm_running() && !shared.halt_pending());
        assert_eq!(shared.rhythm_step(), None);
        // the strings are damped: quiet soon after the stop
        let tail = rms(&out[out.len() - 4800..]);
        assert!(tail < 0.01, "tail {tail}");
        // a restart forgets an old stop request
        shared.halt_rhythm_on_point();
        shared.start_rhythm(quarter_downs());
        assert!(!shared.halt_pending());
    }

    #[test]
    fn letting_go_stops_and_damps_at_once() {
        let (mut e, shared) = rhythm_rig(ChangeAt::Beat);
        render_to_step(&mut e, &shared, 0);
        let ringing = render_secs(&mut e, &shared, 0.1);
        assert!(rms(&ringing[2400..]) > 0.02);
        shared.halt_rhythm();
        assert!(!shared.rhythm_running());
        let out = render_secs(&mut e, &shared, 0.3);
        assert!(rms(&out[out.len() - 4800..]) < 0.01);
        assert_eq!(shared.rhythm_step(), None);
    }

    #[test]
    #[ignore]
    fn print_fx_levels() {
        let cases: [(&str, Option<Kind>, [f32; 4]); 9] = [
            ("dry", None, [0.0; 4]),
            ("comp", Some(Kind::Comp), [0.5, 0.5, 0.0, 0.0]),
            ("drive", Some(Kind::Drive), [0.5, 0.5, 0.5, 0.0]),
            ("dist", Some(Kind::Dist), [0.6, 0.5, 0.5, 0.0]),
            ("fuzz", Some(Kind::Fuzz), [0.7, 0.5, 0.5, 0.0]),
            ("amp clean", Some(Kind::Amp), [0.0, 0.5, 0.5, 0.5]),
            ("amp crunch", Some(Kind::Amp), [0.5, 0.5, 0.5, 0.5]),
            ("amp lead", Some(Kind::Amp), [1.0, 0.5, 0.5, 0.5]),
            ("wah", Some(Kind::Wah), [0.5, 0.5, 0.0, 0.0]),
        ];
        for (name, kind, k) in cases {
            let shared = GuitarShared::default();
            shared.board.load_states(&kind.map(|kd| vec![DeviceState::new(kd, true, &k)]).unwrap_or_default());
            shared.board.set_limiter(false);
            let mut e = GuitarEngine::new(SR);
            for i in 0..STRINGS {
                shared.send(Event::Pluck { string: i, amp: 0.7, pos: 0.15, hardness: 0.85, delay: i as f32 * 0.009 });
            }
            let mut out = vec![0.0; 96000];
            for b in out.chunks_mut(512) {
                e.render(&shared, b, 1);
            }
            let peak = out.iter().fold(0.0f32, |m, x| m.max(x.abs()));
            println!("{name:12} peak {peak:.3}  rms0-0.5 {:.4}  rms1-2 {:.4}", rms(&out[0..24000]), rms(&out[48000..96000]));
        }
    }

    #[test]
    #[ignore]
    fn print_levels() {
        for i in 0..STRINGS {
            let out = pluck(i, 0.0, 2.0, 0.0);
            let peak = out.iter().fold(0.0f32, |m, x| m.max(x.abs()));
            println!("string {i}: peak {peak:.3}  rms0.1 {:.4}  rms1.5 {:.4}", rms(&out[2400..7200]), rms(&out[72000..76800]));
        }
        for fret in 0..6 {
            let out = pluck(0, fret as f32, 2.0, 0.0);
            println!("low E fret {fret}: rms0-1 {:.4}", rms(&out[0..48000]));
        }
    }
}
