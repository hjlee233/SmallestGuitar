//! Steel-string acoustic guitar.
//!
//! * [`string`] – plucked digital-waveguide strings: two polarizations
//!   (double decay and beating), frequency dependent loss fitted to measured
//!   decay times, stiffness dispersion, pluck position and pick/finger shape
//! * [`body`] – modal top/back/air resonances of a flat-top guitar
//! * [`engine`] – six strings sharing one bridge (sympathetic resonance),
//!   palm mute, left-hand muting, audio thread interface
//! * [`chords`] – guitar voicings for any diatonic chord, capo, scale frets
//! * [`chordset`] – the player's own chord sets on the number keys
//! * [`chordset_ui`] – chord set editor (a tab of the F9 popup) and slot strip
//! * [`perform`] – fingering and picking plan for a MusicXML score
//! * [`preset`] – performance presets: chord set, templates, tempo, trigger, touch, key
//! * [`rhythm`] – strum / arpeggio templates for the auto-rhythm player
//! * [`rhythm_ui`] – template editor popup and the rhythm bar
//! * [`board`] – editable pedalboard: device chain, presets, audio-side rack
//! * [`board_ui`] – pedal strip on the main screen and the board editor
//! * [`plugdev`] – VST3 effect plugins as pedalboard devices
//! * [`source`] – a VST3 instrument as the sound source (plucks become MIDI notes)
//! * [`i18n`] – English / Korean UI text
//! * [`demo`] – offline WAV rendering of a short strummed and picked piece

pub mod board;
pub mod board_ui;
pub mod body;
pub mod chords;
pub mod chordset;
pub mod chordset_ui;
pub mod demo;
pub mod engine;
pub mod i18n;
pub mod perform;
pub mod plugdev;
pub mod preset;
pub mod preset_ui;
pub mod source;
pub mod rhythm;
pub mod rhythm_ui;
pub mod string;
