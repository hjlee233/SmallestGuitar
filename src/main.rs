//! Smallest Guitar - a physically modelled steel-string acoustic guitar.
//!
//! The mouse is the right hand (strum across the strings, click to pick,
//! right button palm-mutes), the keyboard is the left hand (diatonic chord
//! shapes, scale notes, capo).
//!
//! The play bar opens a MusicXML score and plays it: the guitar fingers and
//! picks it by itself, with a tab view of what comes next. Its "Rhythm" tab
//! runs the auto-rhythm: a strum or arpeggio template played in time while
//! the keys change the chords (templates are edited in a popup, F9).
//!
//! Under the guitar sits the pedalboard: pedals in signal order, each with
//! its footswitch and knobs. The board editor (F11) adds devices from a
//! browser, rearranges them by dragging, and keeps presets.
//!
//! `cargo run --release` to play,
//! `... -- --render guitar.wav` to render a short demo without a window,
//! `... -- --rhythm` to start the auto-rhythm right away,
//! `... -- --score file.musicxml [--play]` to open a score at start
//! (with `--render out.wav [--tempo 90]`: render it to a WAV instead),
//! `... -- --board` to open the pedalboard editor at start,
//! `... -- --chord-sets` to open the chord set editor at start.

// release builds open no console window on Windows
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod environment;

use smallest_guitar::portable::Archive;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use macroquad::prelude::*;

use smallest_guitar::audio;
use smallest_guitar::guitar::board::{BoardBank, Kind};
use smallest_guitar::guitar::board_ui::{BoardEditor, BoardStrip};
use smallest_guitar::guitar::plugdev::PluginDev;
use smallest_guitar::guitar::source::SourceHost;
use smallest_guitar::guitar::chords::{Shape, scale_fret, shape_string, voice};
use smallest_guitar::guitar::chordset::{ChordBank, ChordSet, ChordSlot, MAX_SLOTS, moved_index};
use smallest_guitar::guitar::chordset_ui::{ChordSetEditor, draw_slot_strip};
use smallest_guitar::guitar::demo::{render_guitar_demo, render_riff, render_score};
use smallest_guitar::guitar::engine::{Event, GuitarAudio, GuitarEngine, GuitarShared, SCOPE_LEN, STRINGS, tab_row};
use smallest_guitar::guitar::perform::{GuitarPerformance, GuitarPlayState};
use smallest_guitar::guitar::preset::{MAX_CAPO, Preset, PresetBank};
use smallest_guitar::guitar::preset_ui::PresetEditor;
use smallest_guitar::guitar::rhythm::{ChangeAt, HeldKeys, KeyPress, Release, RhythmBank, Trigger, pick_template};
use smallest_guitar::guitar::rhythm_ui::{BarAction, RhythmBar, RhythmEditor, TAB_CHORDS, TAB_PRESETS, TAB_RHYTHM, Ui, draw_tabs, popup_tab_clicked, rtext, tab_clicked, tab_rects, tap_tempo};
use smallest_guitar::guitar::i18n::{EN, GuitarTr, tr};
use smallest_guitar::guitar::string::GUITAR_STRINGS;
use smallest_guitar::i18n::{self, KOREAN_FONT_PATHS, Lang};
use smallest_guitar::keymap::{self, CHORD_IDS, HIGH_IDS, Keymap, LOW_IDS, OPTIONS_KEY, OptionsResult, OptionsScreen, PEDAL_IDS};
use smallest_guitar::music::{NOTE_NAMES, SCALES, Scale, note_name};
use smallest_guitar::playbar::{PLAYBAR_H, PlayBar, PlayBarAction, PlayBarView, file_label, pick_score_file, score_files};
use smallest_guitar::score::{self, Score};
use smallest_guitar::vsthost::{EditorWindow, PluginInfo};

/// Height of the pedalboard strip under the guitar top.
const PEDAL_H: f32 = 100.0;
/// Top of the play bar (under the fingerboard) and of the guitar top.
const PLAYBAR_Y: f32 = 274.0;
const AREA_Y: f32 = PLAYBAR_Y + PLAYBAR_H + 8.0;
/// Tab view: seconds shown before and after the playhead.
const TAB_PAST: f64 = 0.5;
const TAB_AHEAD: f64 = 2.5;
/// Highest fret drawn on the fingerboard.
const BOARD_FRETS: i32 = 15;
/// Time between strings for SPACE / B strums.
const KEY_STRUM_GAP: f32 = 0.011;
/// Pluck position range (fraction of the string from the bridge).
const BETA_MIN: f32 = 0.03;
const BETA_MAX: f32 = 0.45;

fn window_conf() -> Conf {
    Conf {
        window_title: "Smallest Guitar - physical model".to_owned(),
        window_width: 1280,
        window_height: 900,
        window_resizable: true,
        high_dpi: false,
        sample_count: 4,
        icon: Some(smallest_guitar::platform::icon(
            include_bytes!("../assets/guitar_16.rgba"),
            include_bytes!("../assets/guitar_32.rgba"),
            include_bytes!("../assets/guitar_64.rgba"),
        )),
        ..Default::default()
    }
}

fn main() {
    smallest_guitar::platform::attach_console();
    let args: Vec<String> = std::env::args().collect();
    match environment::startup(&args) {
        Ok(true) => return,
        Ok(false) => {}
        Err(e) => {
            eprintln!("Smallest Guitar: {e}");
            if !args.iter().any(|s| matches!(s.as_str(), "--backup" | "--restore" | "--package" | "--package-clean")) {
                rfd::MessageDialog::new().set_title("Smallest Guitar").set_description(e.to_string()).show();
            }
            std::process::exit(1);
        }
    }
    if let Some(i) = args.iter().position(|a| a == "--riff") {
        let path = args.get(i + 1).filter(|p| !p.starts_with("--")).cloned().unwrap_or_else(|| "riff.wav".to_owned());
        match render_riff(&path) {
            Ok(secs) => println!("rendered {secs:.1}s riff to {path}"),
            Err(e) => {
                eprintln!("render failed: {e}");
                std::process::exit(1);
            }
        }
        return;
    }
    if let Some(i) = args.iter().position(|a| a == "--render") {
        let path = args.get(i + 1).filter(|p| !p.starts_with("--")).cloned().unwrap_or_else(|| "guitar.wav".to_owned());
        // a score renders the score, otherwise the built-in demo
        if let Some(score) = args.iter().position(|a| a == "--score").and_then(|k| args.get(k + 1)) {
            let tempo = args.iter().position(|a| a == "--tempo").and_then(|k| args.get(k + 1)).and_then(|t| t.parse::<f64>().ok()).unwrap_or(100.0);
            match render_score(score, &path, tempo / 100.0) {
                Ok(info) => println!("rendered {info} to {path}"),
                Err(e) => {
                    eprintln!("render failed: {e}");
                    std::process::exit(1);
                }
            }
            return;
        }
        match render_guitar_demo(&path) {
            Ok(secs) => println!("rendered {secs:.1}s of guitar to {path}"),
            Err(e) => {
                eprintln!("render failed: {e}");
                std::process::exit(1);
            }
        }
        return;
    }
    let lang = i18n::initial_lang(&args);
    // optional start-up chord (1-7) and capo
    let arg_num = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).and_then(|v| v.parse::<i32>().ok());
    let chord = arg_num("--chord").filter(|c| (1..=7).contains(c)).map(|c| c as usize - 1);
    let capo = arg_num("--capo").map(|c| c.clamp(0, 9));
    let options = args.iter().any(|a| a == "--options");
    // Resolve caller-relative input before switching to the portable asset directory.
    let score = args.iter().position(|a| a == "--score").and_then(|i| args.get(i + 1))
        .map(|p| std::path::absolute(p).unwrap_or_else(|_| PathBuf::from(p)));
    if let Err(e) = smallest_guitar::portable::Home::current().and_then(|home| home.enter_player()) {
        rfd::MessageDialog::new().set_title("Smallest Guitar").set_description(e.to_string()).show();
        std::process::exit(1);
    }
    let autoplay = args.iter().any(|a| a == "--play");
    let rhythm_editor = args.iter().any(|a| a == "--rhythm-editor");
    let chord_sets = args.iter().any(|a| a == "--chord-sets");
    let presets = args.iter().any(|a| a == "--presets");
    let rhythm = args.iter().any(|a| a == "--rhythm");
    let board = args.iter().any(|a| a == "--board");
    let start = Start { lang, chord, capo, options, score, autoplay, rhythm_editor, chord_sets, presets, rhythm, board };
    macroquad::Window::from_config(window_conf(), run(start));
}

/// Command-line start-up settings.
struct Start {
    lang: Lang,
    chord: Option<usize>,
    /// `--capo`: over the last preset's.
    capo: Option<i32>,
    options: bool,
    score: Option<PathBuf>,
    autoplay: bool,
    rhythm_editor: bool,
    /// Open the popup on its chord sets tab.
    chord_sets: bool,
    /// Open the popup on its presets tab.
    presets: bool,
    rhythm: bool,
    board: bool,
}

/// Layout of the playing surface (top view of the guitar around the sound hole).
struct Geo {
    area: Rect,
    bridge_x: f32,
    hole: Vec2,
    hole_r: f32,
    spacing: f32,
    center_y: f32,
}

impl Geo {
    fn now() -> Self {
        let (w, h) = (screen_width(), screen_height());
        let area = Rect::new(16.0, AREA_Y, (w - 400.0).max(480.0), (h - AREA_Y - 26.0 - PEDAL_H).max(240.0));
        let spacing = (area.h / 9.0).clamp(22.0, 34.0);
        let center_y = area.y + area.h * 0.5;
        Self {
            area,
            bridge_x: area.right() - 86.0,
            hole: vec2(area.x + area.w * 0.40, center_y),
            hole_r: (area.h * 0.36).min(110.0),
            spacing,
            center_y,
        }
    }

    /// y of string `i` (as in tab: high e on top, low E at the bottom).
    fn string_y(&self, i: usize) -> f32 {
        self.center_y + (tab_row(i) as f32 - 2.5) * self.spacing
    }

    /// The topmost and bottommost string lines.
    fn strings_span(&self) -> (f32, f32) {
        (self.center_y - 2.5 * self.spacing, self.center_y + 2.5 * self.spacing)
    }

    fn on_strings(&self, p: Vec2) -> bool {
        p.x >= self.area.x && p.x <= self.bridge_x && p.y >= self.area.y && p.y <= self.area.bottom()
    }

    /// Pluck point for a cursor x: near the bridge = small beta (bright).
    fn beta(&self, x: f32) -> f32 {
        let u = ((self.bridge_x - x) / (self.bridge_x - self.area.x)).clamp(0.0, 1.0);
        BETA_MIN + (BETA_MAX - BETA_MIN) * u
    }

    /// String nearest to `y` within half a string spacing.
    fn string_at(&self, y: f32, reach: f32) -> Option<usize> {
        (0..STRINGS)
            .map(|i| (i, (self.string_y(i) - y).abs()))
            .filter(|(_, d)| *d <= reach)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }
}

/// Fingerboard (neck) drawing coordinates.
struct Board {
    nut_x: f32,
    scale_px: f32,
    top: f32,
}

impl Board {
    fn now() -> Self {
        let w = screen_width();
        let nut_x = 110.0;
        let scale_px = (w - 40.0 - nut_x) / (1.0 - 2f32.powf(-(BOARD_FRETS as f32) / 12.0));
        Self { nut_x, scale_px, top: 58.0 }
    }
    fn fret_x(&self, f: f32) -> f32 {
        self.nut_x + self.scale_px * (1.0 - 2f32.powf(-f / 12.0))
    }
    /// Where a finger sits for fret `f` (just behind the fret wire).
    fn finger_x(&self, f: i32) -> f32 {
        if f <= 0 { self.nut_x - 16.0 } else { self.fret_x(f as f32) - 0.35 * (self.fret_x(f as f32) - self.fret_x(f as f32 - 1.0)) }
    }
    /// y of string `i` (as in tab: high e on top).
    fn string_y(&self, i: usize) -> f32 {
        self.top + 20.0 + tab_row(i) as f32 * 30.0
    }
    fn bottom(&self) -> f32 {
        self.top + 40.0 + (STRINGS - 1) as f32 * 30.0
    }
}

/// The pedal strip under the guitar top.
fn strip_rect(geo: &Geo) -> Rect {
    Rect::new(16.0, geo.area.bottom() + 8.0, screen_width() - 32.0, PEDAL_H)
}

/// Seconds without changes before the board is written to disk.
const BOARD_SAVE_DELAY: f64 = 0.8;

/// Text width as the app draws it (the Korean font for Korean or non-ASCII
/// text), without borrowing the app - for the editors' text fields.
fn measurer(font: Option<Font>, lang: Lang) -> impl Fn(&str, u16) -> f32 {
    move |s: &str, size: u16| {
        let f = if lang == Lang::Ko || !s.is_ascii() { font.as_ref() } else { None };
        measure_text(s, f, size, 1.0).width
    }
}

fn load_korean_font() -> Option<Font> {
    KOREAN_FONT_PATHS.iter().find_map(|p| {
        let bytes = std::fs::read(p).ok()?;
        load_ttf_font_from_bytes(&bytes).ok()
    })
}

/// A loaded score and how the guitar plays it at the current tempo.
struct LoadedScore {
    score: Score,
    perf: Arc<GuitarPerformance>,
}

/// The row under the fingerboard: Score | Rhythm tabs, then that tab's bar.
fn bar_row() -> Rect {
    Rect::new(16.0, PLAYBAR_Y, screen_width() - 32.0, PLAYBAR_H)
}

fn playbar_rect() -> Rect {
    tab_rects(bar_row()).2
}

#[derive(Clone, Copy)]
struct Stroke {
    down: bool,
    strings: usize,
    amp: f32,
}

struct App {
    lang: Lang,
    korean_font: Option<Font>,
    font_note: Option<(String, f32)>,
    shared: Arc<GuitarShared>,
    audio: Result<audio::AudioOut, String>,
    scale: Scale,
    /// The chord playing: a scale degree, or a slot of the chord set.
    chord: Option<usize>,
    /// The player's chord sets; the playing one replaces the diatonic chords.
    chord_bank: ChordBank,
    seventh: bool,
    capo: i32,
    shape: Option<Shape>,
    /// Left-hand override: (string, fret from the capo) while a finger key is held.
    finger: Option<(usize, u8)>,
    /// The shape changed: tell the audio thread it is a new chord.
    chord_dirty: bool,
    /// The number the audio thread gave the last chord asked for.
    chord_req: u32,
    /// The chord the strings hold (behind `chord` while a change waits for
    /// the rhythm's next beat or bar).
    sounding: Option<usize>,
    /// "While held" trigger: the chord keys held, oldest first.
    held: HeldKeys,
    key_pick: bool,
    hardness: f32,
    /// Where the auto-rhythm (and a pick off the strings) plucks while the
    /// mouse is not over the strings; Shift + wheel.
    rest_pos: f32,
    /// The help popup (keys and mouse) is open.
    help_open: bool,
    palm: bool,
    volume: f32,
    /// Rebindable keys, and the options screen while it is open.
    keys: Keymap,
    options: Option<OptionsScreen>,
    hover: usize,
    prev_mouse: Vec2,
    was_down: bool,
    last_stroke: Option<Stroke>,
    /// Shown flash per string after a pluck (for the drawing).
    flash: [f32; STRINGS],
    /// Pitch above open per string as sent to the engine.
    semis: [i32; STRINGS],
    dead: [bool; STRINGS],
    phase: f32,
    // ----- score playback -----
    playbar: PlayBar,
    score: Option<LoadedScore>,
    tempo_pct: i32,
    /// Where play resumes (pause / seek while stopped).
    paused_at: f64,
    was_playing: bool,
    /// Last position reported by the audio thread and when it came.
    play_anchor: (f32, f64),
    /// Playback time and state for the drawing (while playing).
    play_view: Option<(f64, GuitarPlayState)>,
    score_note: Option<(String, f32, bool)>,
    next_file: usize,
    last_file: Option<PathBuf>,
    // ----- auto rhythm -----
    bank: RhythmBank,
    rhythm_bar: RhythmBar,
    editor: Option<RhythmEditor>,
    /// The popup's tab: rhythm templates, chord sets or presets.
    popup_tab: usize,
    chord_ed: ChordSetEditor,
    /// While a variation (Shift + chord key) plays: the template to go back to.
    var_base: Option<usize>,
    preset_bank: PresetBank,
    preset_ed: PresetEditor,
    /// The bar row shows the rhythm (true) or the score player.
    rhythm_tab: bool,
    taps: Vec<f64>,
    // ----- pedalboard -----
    board_bank: BoardBank,
    strip: BoardStrip,
    board_ed: Option<BoardEditor>,
    /// When the board last changed, until it is saved.
    board_dirty: Option<f64>,
    /// Open VST plugin editors (device id, its plugin, the window).
    plugin_windows: Vec<(u32, Arc<PluginDev>, EditorWindow)>,
    // ----- sound source -----
    /// The VST3 instrument playing instead of the string models, if any.
    source: SourceHost,
    source_window: Option<EditorWindow>,
    /// When the instrument's settings last changed, until saved.
    source_dirty: Option<f64>,
}

impl App {
    fn new(lang: Lang) -> Self {
        let korean_font = load_korean_font();
        let lang = if korean_font.is_some() { lang } else { Lang::En };
        let shared = Arc::new(GuitarShared::default());
        let s2 = shared.clone();
        let audio = audio::start_with(move |sr| GuitarAudio { engine: GuitarEngine::new(sr), shared: s2 });
        let (mx, my) = mouse_position();
        let board_bank = BoardBank::load(lang, &shared.board);
        let (source, source_err) = SourceHost::load(&shared);
        Self {
            lang,
            korean_font,
            font_note: source_err.map(|e| (e, 6.0)),
            shared,
            audio,
            scale: Scale { root: 0, kind: 0 }, // C major
            chord: None,
            chord_bank: ChordBank::load(lang),
            seventh: false,
            capo: 0,
            shape: None,
            finger: None,
            chord_dirty: true,
            chord_req: 0,
            sounding: None,
            held: HeldKeys::default(),
            key_pick: true,
            hardness: 0.85,
            rest_pos: 0.2,
            help_open: false,
            palm: false,
            volume: 0.8,
            keys: Keymap::load("guitar", keymap::guitar()),
            options: None,
            hover: 5,
            prev_mouse: vec2(mx, my),
            was_down: false,
            last_stroke: None,
            flash: [0.0; STRINGS],
            semis: [0; STRINGS],
            dead: [false; STRINGS],
            phase: 0.0,
            playbar: PlayBar::new(),
            score: None,
            tempo_pct: 100,
            paused_at: 0.0,
            was_playing: false,
            play_anchor: (0.0, 0.0),
            play_view: None,
            score_note: None,
            next_file: 0,
            last_file: None,
            bank: RhythmBank::load(lang),
            rhythm_bar: RhythmBar,
            editor: None,
            popup_tab: TAB_RHYTHM,
            chord_ed: ChordSetEditor::default(),
            var_base: None,
            preset_bank: PresetBank::load(lang),
            preset_ed: PresetEditor::default(),
            rhythm_tab: true,
            taps: Vec::new(),
            board_bank,
            strip: BoardStrip::default(),
            board_ed: None,
            board_dirty: None,
            plugin_windows: Vec::new(),
            source,
            source_window: None,
            source_dirty: None,
        }
    }

    // =====================================================================
    // pedalboard
    // =====================================================================

    fn board_changed(&mut self) {
        self.board_dirty = Some(get_time());
    }

    /// Write the board once it has been left alone for a moment.
    fn autosave_board(&mut self) {
        let busy = self.strip.busy() || is_mouse_button_down(MouseButton::Left);
        if let Some(t0) = self.board_dirty {
            if !busy && get_time() - t0 > BOARD_SAVE_DELAY {
                self.board_bank.save(&self.shared.board);
                self.board_dirty = None;
            }
        }
    }

    fn open_board(&mut self, browse: bool) {
        self.board_ed = Some(BoardEditor::new(browse));
        self.was_down = false;
    }

    /// Once per frame: plugins start, follow their editors and the knobs;
    /// closed plugin windows (or those of removed pedals) go away.
    fn service_plugins(&mut self) {
        EditorWindow::new_frame();
        // the sound source: running, following its window, saved after a pause
        let sr = self.shared.board.sample_rate.get();
        if self.source.service(sr) {
            self.source_dirty = Some(get_time());
        }
        if self.source_window.as_ref().is_some_and(|w| !w.is_open()) {
            self.close_source_ui();
            // what was set in the window is kept
            self.source_dirty = Some(0.0);
        }
        if let Some(t0) = self.source_dirty {
            if get_time() - t0 > BOARD_SAVE_DELAY && !is_mouse_button_down(MouseButton::Left) {
                self.source.save();
                self.source_dirty = None;
            }
        }
        if self.shared.board.service() {
            self.board_changed();
        }
        let board = &self.shared.board;
        self.plugin_windows.retain(|(id, dev, w)| {
            let keep = w.is_open() && board.find(*id).is_some();
            if !keep {
                dev.editor_open.store(false, Ordering::Relaxed);
            }
            keep
        });
    }

    /// Open (or bring forward) a plugin pedal's own editor.
    fn open_plugin_ui(&mut self, id: u32) {
        if let Some((_, _, w)) = self.plugin_windows.iter().find(|x| x.0 == id) {
            w.focus();
            return;
        }
        let Some(dev) = self.shared.board.find(id).and_then(|d| d.plugin) else { return };
        let title = format!("{} - Smallest Guitar", dev.name());
        match dev.with_plugin(|p| EditorWindow::open(p, &title)) {
            Some(Ok(w)) => {
                dev.editor_open.store(true, Ordering::Relaxed);
                self.plugin_windows.push((id, dev, w));
            }
            Some(Err(e)) => self.board_note(&e),
            None => self.board_note(&dev.error().unwrap_or_default()),
        }
    }

    /// Play through `info` (None: the string models).
    fn set_source(&mut self, info: Option<PluginInfo>) {
        self.close_source_ui();
        if let Err(e) = self.source.set(&self.shared, info.as_ref()) {
            self.board_note(&e);
        }
    }

    /// Open (or bring forward) the instrument's own window.
    fn open_source_ui(&mut self) {
        if let Some(w) = &self.source_window {
            w.focus();
            return;
        }
        let Some(dev) = self.source.current().cloned() else { return };
        let title = format!("{} - Smallest Guitar", dev.name());
        match dev.with_plugin(|p| EditorWindow::open(p, &title)) {
            Some(Ok(w)) => {
                dev.editor_open.store(true, Ordering::Relaxed);
                self.source_window = Some(w);
            }
            Some(Err(e)) => self.board_note(&e),
            None => self.board_note(&dev.error().unwrap_or_default()),
        }
    }

    fn close_source_ui(&mut self) {
        if self.source_window.take().is_some() {
            if let Some(d) = self.source.current() {
                d.editor_open.store(false, Ordering::Relaxed);
            }
        }
    }

    /// The header's audio status: sample rate and what makes the sound.
    fn audio_status(&self, sample_rate: u32, body_modes: usize) -> String {
        let t = self.t();
        match self.source.current() {
            Some(d) => format!("{} {} Hz  {} {}", t.audio, sample_rate, t.source, d.name()),
            None => format!("{} {} Hz  {} {}", t.audio, sample_rate, t.body_modes, body_modes),
        }
    }

    /// A message about the board: in the editor if it is open, else in the status line.
    fn board_note(&mut self, msg: &str) {
        match &mut self.board_ed {
            Some(ed) => ed.flash(msg),
            None => self.font_note = Some((msg.to_owned(), 4.0)),
        }
    }

    /// The board editor has the mouse; the keyboard keeps playing.
    fn update_board_editor(&mut self) {
        let source = self.source.current().and_then(|d| Some((d.cid()?, d.name().to_owned())));
        let Some(ed) = &mut self.board_ed else { return };
        ed.source = source;
        let measure = measurer(self.korean_font.clone(), self.lang);
        let o = ed.update(&self.shared.board, &mut self.board_bank, self.lang, &measure);
        let typing = ed.typing();
        if o.changed {
            self.board_changed();
        }
        if let Some(id) = o.plugin_ui {
            self.open_plugin_ui(id);
        }
        if let Some(s) = o.source {
            self.set_source(s);
        }
        if o.source_ui {
            self.open_source_ui();
        }
        if o.closed || (!typing && self.keys.pressed("board_editor")) {
            self.board_ed = None;
            self.was_down = false;
            return;
        }
        if !typing {
            self.update();
        }
    }

    fn draw_board_editor(&self) {
        if let Some(ed) = &self.board_ed {
            let text = |s: &str, x: f32, y: f32, size: f32, c: Color| self.text(s, x, y, size, c).width;
            let measure = |s: &str, size: u16| self.measure(s, size).width;
            let ui = Ui { text: &text, measure: &measure };
            ed.draw(&self.shared.board, &self.board_bank, self.lang, &ui, self.keys.label("board_editor"));
        }
    }

    /// Keys of the board: pedal slots, limiter, reverb, the editor.
    fn board_keys(&mut self) {
        let devices = self.shared.board.devices();
        let mut changed = false;
        for (i, id) in PEDAL_IDS.iter().enumerate() {
            if self.keys.pressed(id) {
                if let Some(d) = devices.get(i) {
                    d.params.toggle();
                    changed = true;
                }
            }
        }
        if self.keys.pressed("limiter") {
            self.shared.board.set_limiter(!self.shared.board.limiter_on());
            changed = true;
        }
        if self.keys.pressed("reverb") {
            let b = &self.shared.board;
            b.set_on(Kind::Reverb, !b.on(Kind::Reverb));
            changed = true;
        }
        if changed {
            self.board_changed();
        }
        if self.board_ed.is_none() && self.keys.pressed("board_editor") {
            self.open_board(false);
        }
    }

    // =====================================================================
    // auto rhythm
    // =====================================================================

    /// Hand the selected template, tempo and click to the audio thread.
    fn push_rhythm(&self) {
        if let Some(t) = self.bank.current() {
            self.shared.set_rhythm(Arc::new(t.clone()));
        }
        self.shared.bpm.set(self.bank.bpm);
        self.shared.click.store(self.bank.click, Ordering::Relaxed);
        self.shared.set_change_at(self.bank.change);
    }

    fn rhythm_changed(&mut self) {
        self.push_rhythm();
        self.save_rhythm();
    }

    /// Save the templates and settings; while a variation plays the
    /// player's own template is the one kept.
    fn save_rhythm(&self) {
        match self.var_base.filter(|b| *b < self.bank.templates.len()) {
            Some(b) => RhythmBank { selected: b, ..self.bank.clone() }.save(),
            None => self.bank.save(),
        }
    }

    fn toggle_rhythm(&mut self) {
        if self.shared.rhythm_running() {
            self.shared.stop_rhythm();
            return;
        }
        self.start_rhythm();
    }

    /// Start the auto-rhythm from the top of the bar.
    fn start_rhythm(&mut self) {
        // one thing plays at a time: pause the score
        if self.shared.is_playing() {
            self.paused_at = self.play_time();
            self.shared.stop();
            self.was_playing = false;
        }
        if let Some(t) = self.bank.current() {
            self.shared.start_rhythm(Arc::new(t.clone()));
            // started by key from the score tab: show what is playing
            self.rhythm_tab = true;
        }
    }

    fn cycle_template(&mut self, d: i32) {
        let n = self.bank.templates.len() as i32;
        if n > 0 {
            // chosen by hand: from the template playing, the variation over
            self.var_base = None;
            self.bank.selected = (self.bank.selected as i32 + d).rem_euclid(n) as usize;
            self.rhythm_changed();
        }
    }

    /// Make chord `d` the one the left hand holds (a chord set's slot, or the
    /// scale's degree), with its variation pattern if `variation` (Shift);
    /// the caller re-voices it.
    fn select_chord(&mut self, d: usize, variation: bool) {
        self.chord = Some(d);
        self.choose_template(Some(d), variation);
    }

    /// The template for chord `slot`: the slot's own rhythm, else the one
    /// chosen; with `variation` the slot's variation, else the bank's. The
    /// audio thread switches on the next change point, like the chord.
    fn choose_template(&mut self, slot: Option<usize>, variation: bool) {
        let s = self.chord_bank.current().and_then(|set| slot.and_then(|d| set.slots.get(d)));
        let main = s.and_then(|s| s.template.as_deref()).and_then(|n| self.bank.index_of(n));
        let var = variation
            .then(|| s.and_then(|s| s.variation.as_deref()).or(self.bank.variation.as_deref()))
            .flatten()
            .and_then(|n| self.bank.index_of(n));
        let base = self.var_base.filter(|b| *b < self.bank.templates.len());
        let (sel, base) = pick_template(self.bank.selected, base, main, var);
        self.var_base = base;
        if sel != self.bank.selected {
            self.bank.selected = sel;
            self.push_rhythm();
        }
    }

    /// The rhythm can move the fretting hand independently of the key
    /// that started it. Keep the trigger and pending key unchanged.
    fn automatic_slot(&self) -> Option<(usize, &ChordSlot)> {
        let slot = self.shared.rhythm_slot()?;
        Some((slot, self.chord_bank.current()?.slots.get(slot)?))
    }

    /// A chord change waiting for the rhythm's next beat or bar: the chord
    /// that comes (the strings still hold `sounding`).
    fn pending_chord(&self) -> Option<usize> {
        if self.sounding != self.chord { self.chord } else { None }
    }

    /// Follow the audio thread: has the chord asked for reached the strings?
    fn track_sounding(&mut self) {
        let waiting = self.audio.is_ok()
            && self.shared.rhythm_running()
            && self.bank.change != ChangeAt::Now
            && self.shared.chord_applied() != self.chord_req;
        if !waiting {
            self.sounding = self.chord;
        }
    }

    /// The name of chord `c` (a slot of the set playing, or the scale's).
    fn chord_name(&self, c: usize) -> String {
        match self.chord_bank.current() {
            Some(set) => set.slots.get(c).map_or("?".to_string(), |s| s.name.clone()),
            None => self.scale.chord_name(c, self.seventh),
        }
    }

    /// Next / previous chord set (through the diatonic one). The chord key
    /// held stays: the same slot of the new set, if it has one, and a
    /// variation playing goes on with that slot's.
    fn cycle_chord_set(&mut self, d: i32) {
        self.chord_bank.cycle(d);
        self.chord_bank.save();
        let n = self.chord_bank.current().map_or(CHORD_IDS.len(), |s| s.slots.len());
        self.chord = self.chord.filter(|c| *c < n);
        if self.chord.is_some() {
            self.choose_template(self.chord, self.var_base.is_some());
        }
    }

    // =====================================================================
    // performance presets
    // =====================================================================

    /// The settings playing now, as a preset (unnamed).
    fn capture_preset(&self) -> Preset {
        let base = self.var_base.unwrap_or(self.bank.selected);
        Preset {
            name: String::new(),
            chords: self.chord_bank.current().map(|s| s.name.clone()),
            template: self.bank.templates.get(base).map(|t| t.name.clone()).unwrap_or_default(),
            variation: self.bank.variation.clone(),
            bpm: self.bank.bpm,
            trigger: self.bank.trigger,
            change: self.bank.change,
            hardness: Preset::round_touch(self.hardness),
            pluck: Preset::round_touch(self.rest_pos),
            scale: self.scale,
            seventh: self.seventh,
            capo: self.capo,
        }
    }

    /// Load preset `i`: chord set, templates, tempo, trigger, timing,
    /// touch, scale and capo. A running rhythm goes on (its pattern and
    /// chord switch on the next change point). Returns the names it could
    /// not find (those settings stay as they were).
    fn apply_preset(&mut self, i: usize) -> Vec<String> {
        let Some(p) = self.preset_bank.presets.get(i).cloned() else { return Vec::new() };
        let mut missing = Vec::new();
        match &p.chords {
            None => self.chord_bank.selected = None,
            Some(n) => match self.chord_bank.index_of(n) {
                Some(k) => self.chord_bank.selected = Some(k),
                None => missing.push(n.clone()),
            },
        }
        self.var_base = None;
        match self.bank.index_of(&p.template) {
            Some(k) => self.bank.selected = k,
            None => missing.push(p.template.clone()),
        }
        if let Some(v) = p.variation.as_deref().filter(|v| self.bank.index_of(v).is_none()) {
            missing.push(v.to_owned());
        }
        self.bank.variation = p.variation.clone();
        self.bank.set_bpm(p.bpm);
        self.bank.trigger = p.trigger;
        self.bank.change = p.change;
        self.held.clear();
        self.hardness = p.hardness.clamp(0.0, 1.0);
        self.rest_pos = p.pluck.clamp(BETA_MIN, BETA_MAX);
        self.scale = Scale { root: p.scale.root.rem_euclid(12), kind: p.scale.kind.min(SCALES.len() - 1) };
        self.seventh = p.seventh;
        self.capo = p.capo.clamp(0, MAX_CAPO);
        let n = self.chord_bank.current().map_or(CHORD_IDS.len(), |s| s.slots.len());
        self.chord = self.chord.filter(|c| *c < n);
        self.preset_bank.selected = Some(i);
        self.preset_bank.save();
        self.chord_bank.save();
        self.rhythm_changed();
        self.update_shape();
        self.push_frets();
        missing
    }

    /// At start-up: the scale, 7ths, capo and touch of the preset loaded
    /// last (the rest is in the rhythm and chord files already).
    fn restore_preset_hands(&mut self) {
        let Some(p) = self.preset_bank.current().cloned() else { return };
        self.scale = Scale { root: p.scale.root.rem_euclid(12), kind: p.scale.kind.min(SCALES.len() - 1) };
        self.seventh = p.seventh;
        self.capo = p.capo.clamp(0, MAX_CAPO);
        self.hardness = p.hardness.clamp(0.0, 1.0);
        self.rest_pos = p.pluck.clamp(BETA_MIN, BETA_MAX);
    }

    /// Next / previous preset from the keyboard.
    fn cycle_preset(&mut self, d: i32) {
        let Some(i) = self.preset_bank.cycle(d) else { return };
        let missing = self.apply_preset(i);
        let name = self.preset_bank.presets[i].name.clone();
        let msg = match missing.is_empty() {
            true => format!("{}: {name}", rtext(self.lang).presets),
            false => format!("{}: {name}  ({} ?)", rtext(self.lang).presets, missing.join(", ")),
        };
        self.font_note = Some((msg, 3.0));
    }

    /// Header text for the chord playing.
    fn chord_label(&self) -> String {
        let t = self.t();
        if let Some((_, slot)) = self.automatic_slot() {
            let pending = self.pending_chord().map_or(String::new(), |k| format!(" -> {}", self.chord_name(k)));
            return format!("{}: {}{pending}   {}", t.chord, slot.name, shape_string(&slot.shape));
        }
        let label = self.chord_label_now();
        // the strings still hold the old chord until the beat / bar
        match (self.pending_chord(), self.sounding) {
            (Some(_), Some(old)) => label.replacen(&format!("{}: ", t.chord), &format!("{}: {} -> ", t.chord, self.chord_name(old)), 1),
            _ => label,
        }
    }

    fn chord_label_now(&self) -> String {
        let t = self.t();
        let shape = self.shape.map_or("-".to_string(), |s| shape_string(&s));
        match (self.chord, self.chord_bank.current()) {
            (Some(i), Some(set)) => format!("{}: {}   {shape}", t.chord, set.slots.get(i).map_or("?", |s| s.name.as_str())),
            (Some(d), None) => format!("{}: {}   {shape}", t.chord, self.scale.chord_name(d, self.seventh)),
            (None, Some(_)) => format!("{}: {}", t.chord, t.chord_off),
            (None, None) => format!("{}: {}{}", t.chord, t.chord_off, if self.seventh { format!("  {}", t.seventh_on) } else { String::new() }),
        }
    }

    fn change_bpm(&mut self, d: f32) {
        self.bank.set_bpm(self.bank.bpm + d);
        self.rhythm_changed();
    }

    fn rhythm_action(&mut self, a: BarAction) {
        match a {
            BarAction::Toggle => self.toggle_rhythm(),
            BarAction::Prev => self.cycle_template(-1),
            BarAction::Next => self.cycle_template(1),
            BarAction::Edit => {
                self.popup_tab = TAB_RHYTHM;
                self.editor = Some(RhythmEditor::default());
            }
            BarAction::Bpm(d) => self.change_bpm(d),
            BarAction::Trigger(d) => {
                self.bank.trigger = self.bank.trigger.next(d);
                self.held.clear();
                self.rhythm_changed();
            }
            BarAction::Change(d) => {
                self.bank.change = self.bank.change.next(d);
                self.rhythm_changed();
            }
            BarAction::Tap => {
                if let Some(bpm) = tap_tempo(&mut self.taps, get_time()) {
                    self.bank.set_bpm(bpm);
                    self.rhythm_changed();
                }
            }
            BarAction::Click => {
                self.bank.click = !self.bank.click;
                self.rhythm_changed();
            }
        }
    }

    /// The F9 popup takes all input while it is open.
    fn update_editor(&mut self) {
        if self.editor.is_none() {
            return;
        }
        let typing = self.preset_ed.typing() || self.chord_ed.typing() || self.editor.as_ref().is_some_and(|e| e.typing());
        if let Some(k) = popup_tab_clicked().filter(|_| !typing) {
            if k != self.popup_tab {
                self.popup_tab = k;
                self.chord_ed = ChordSetEditor::at_slot(self.chord);
                self.preset_ed = PresetEditor::default();
                self.editor = Some(RhythmEditor::default());
            }
            return;
        }
        match self.popup_tab {
            TAB_CHORDS => return self.update_chord_editor(),
            TAB_PRESETS => return self.update_preset_editor(),
            _ => {}
        }
        let before = (self.bank.selected, self.bank.templates.len(), self.bank.current().map(|t| t.name.clone()));
        let Some(ed) = &mut self.editor else { return };
        let measure = measurer(self.korean_font.clone(), self.lang);
        let o = ed.update(&mut self.bank, self.lang, &measure);
        let typing = ed.typing();
        if o.changed {
            // a renamed template keeps the chords, the variation and the
            // presets that ask for it
            if let (Some(old), Some(t)) = (&before.2, self.bank.current()) {
                let same = before.0 == self.bank.selected && before.1 == self.bank.templates.len();
                if same && *old != t.name {
                    let new = t.name.clone();
                    self.bank.rename_template(old, &new);
                    if self.chord_bank.rename_template(old, &new) {
                        self.chord_bank.save();
                    }
                    if self.preset_bank.rename_template(old, &new) {
                        self.preset_bank.save();
                    }
                }
            }
            // picked or added / removed by hand: the variation is over
            if before.0 != self.bank.selected || before.1 != self.bank.templates.len() {
                self.var_base = None;
            }
            self.rhythm_changed();
        }
        if o.preview {
            self.toggle_rhythm();
        }
        if o.closed || (!typing && self.keys.pressed("rhythm_editor")) {
            self.editor = None;
            self.was_down = false;
        }
    }

    fn update_chord_editor(&mut self) {
        let measure = measurer(self.korean_font.clone(), self.lang);
        let before = (self.chord_bank.selected, self.chord_bank.sets.len(), self.chord_bank.current().map(|s| s.name.clone()));
        let o = self.chord_ed.update(&mut self.chord_bank, &self.bank, self.lang, &measure);
        // a renamed set keeps the presets that load it
        if let (Some(old), Some(set)) = (&before.2, self.chord_bank.current()) {
            let same = before.0 == self.chord_bank.selected && before.1 == self.chord_bank.sets.len();
            if same && *old != set.name && self.preset_bank.rename_set(old, &set.name.clone()) {
                self.preset_bank.save();
            }
        }
        let typing = self.chord_ed.typing();
        if o.from_scale {
            self.chord_set_from_scale();
        }
        if let Some((from, to)) = o.moved {
            // the chord playing keeps sounding from its new place
            self.chord = self.chord.map(|c| moved_index(c, from, to));
        }
        if o.changed || o.from_scale {
            self.chord_bank.save();
            let n = self.chord_bank.current().map_or(CHORD_IDS.len(), |s| s.slots.len());
            self.chord = self.chord.filter(|c| *c < n);
            self.update_shape();
            self.push_frets();
        }
        if let Some(k) = o.play {
            self.select_chord(k, false);
            self.update_shape();
            self.push_frets();
            self.key_strum(true, 0.2);
        }
        if o.closed || (!typing && self.keys.pressed("rhythm_editor")) {
            self.editor = None;
            self.was_down = false;
        }
    }

    fn update_preset_editor(&mut self) {
        let measure = measurer(self.korean_font.clone(), self.lang);
        let current = self.capture_preset();
        let o = self.preset_ed.update(&mut self.preset_bank, &current, self.lang, &measure);
        let typing = self.preset_ed.typing();
        if o.changed {
            self.preset_bank.save();
        }
        if let Some(i) = o.load {
            let missing = self.apply_preset(i);
            if !missing.is_empty() {
                let pt = smallest_guitar::guitar::preset_ui::ptext(self.lang);
                self.preset_ed.flash(&format!("{} {}", missing.join(", "), pt.missing));
            }
        }
        if o.closed || (!typing && self.keys.pressed("rhythm_editor")) {
            self.editor = None;
            self.was_down = false;
        }
    }

    /// A new chord set from the scale's chords as the left hand voices
    /// them now (capo and 7ths included), to edit from there.
    fn chord_set_from_scale(&mut self) {
        let slots: Vec<ChordSlot> = (0..CHORD_IDS.len())
            .filter_map(|d| voice(&self.scale.chord(d, self.seventh), self.capo))
            .map(ChordSlot::new)
            .take(MAX_SLOTS)
            .collect();
        if slots.is_empty() {
            return;
        }
        let mut name = self.scale.name();
        if self.seventh {
            name += " 7";
        }
        if self.capo > 0 {
            name += &format!(" ({} {})", self.t().capo, self.capo);
        }
        self.chord_bank.sets.push(ChordSet { name, slots });
        self.chord_bank.selected = Some(self.chord_bank.sets.len() - 1);
    }

    /// Labels of the chord keys (slots 1-8) and the "next set" key.
    fn chord_keys(&self) -> [&'static str; MAX_SLOTS + 1] {
        let mut keys = [""; MAX_SLOTS + 1];
        for (k, id) in CHORD_IDS.iter().chain(["seventh", "chord_set_next"].iter()).enumerate() {
            keys[k] = self.keys.label(id);
        }
        keys
    }

    fn draw_editor(&self) {
        let text = |s: &str, x: f32, y: f32, size: f32, c: Color| self.text(s, x, y, size, c).width;
        let measure = |s: &str, size: u16| self.measure(s, size).width;
        let ui = Ui { text: &text, measure: &measure };
        let Some(ed) = &self.editor else { return };
        match self.popup_tab {
            TAB_CHORDS => self.chord_ed.draw(&self.chord_bank, &self.bank, self.lang, &ui, &self.chord_keys()),
            TAB_PRESETS => {
                let keys = (self.keys.label("preset_prev"), self.keys.label("preset_next"));
                self.preset_ed.draw(&self.preset_bank, &self.capture_preset(), &self.chord_bank, &self.bank, self.lang, &ui, keys);
            }
            _ => ed.draw(&self.bank, self.chord_bank.current(), self.lang, &ui, self.shared.rhythm_running(), self.shared.rhythm_step()),
        }
    }

    // =====================================================================
    // score playback
    // =====================================================================

    fn note(&mut self, msg: String, error: bool) {
        self.score_note = Some((msg, if error { 8.0 } else { 5.0 }, error));
    }

    fn load_score(&mut self, name: String, result: Result<Score, String>) {
        let t = self.t();
        let built = result.and_then(|sc| GuitarPerformance::build(&sc, self.tempo_pct as f64 / 100.0).map(|p| (sc, p)));
        match built {
            Ok((score, perf)) => {
                self.shared.stop();
                self.was_playing = false;
                self.paused_at = 0.0;
                self.play_view = None;
                let sep = if self.lang == Lang::Ko { "" } else { " " };
                let mut msg = format!("{name}: \"{}\"", perf.title);
                if perf.transposed > 0 {
                    msg += &format!("  |  {}{sep}{}", perf.transposed, t.transposed);
                }
                if perf.dropped > 0 {
                    msg += &format!("  |  {}{sep}{}", perf.dropped, t.dropped);
                }
                self.note(msg, false);
                self.score = Some(LoadedScore { score, perf: Arc::new(perf) });
                self.rhythm_tab = false;
            }
            Err(e) => self.note(format!("{}: {name}: {e}", t.load_error), true),
        }
    }

    fn load_path(&mut self, p: &Path) {
        let result = score::load(p);
        self.last_file = Some(p.to_path_buf());
        self.load_score(file_label(p), result);
    }

    fn open_dialog(&mut self) {
        if let Some(p) = pick_score_file(self.t().open_title, self.last_file.as_deref()) {
            self.load_path(&p);
        }
        // the dialog swallowed the mouse: start the next stroke fresh
        self.was_down = false;
    }

    fn next_score(&mut self) {
        let files = score_files();
        if files.is_empty() {
            self.note(self.t().no_scores.to_string(), true);
            return;
        }
        let p = files[self.next_file % files.len()].clone();
        self.next_file += 1;
        self.load_path(&p);
    }

    /// Play from where it was paused, or pause.
    fn toggle_play(&mut self) {
        let Some(ls) = &self.score else { return };
        if self.shared.is_playing() {
            self.paused_at = self.play_time();
            self.shared.stop();
            self.was_playing = false;
        } else {
            if self.paused_at >= ls.perf.duration {
                self.paused_at = 0.0;
            }
            self.shared.stop_rhythm();
            self.shared.play_from(ls.perf.clone(), self.paused_at);
            self.play_anchor = (self.paused_at as f32, get_time());
            self.was_playing = true;
            self.rhythm_tab = false;
            if self.score_note.as_ref().is_some_and(|n| !n.2) {
                self.score_note = None; // the play bar shows the score now
            }
        }
    }

    fn stop_play(&mut self) {
        self.shared.stop();
        self.was_playing = false;
        self.paused_at = 0.0;
        self.play_view = None;
    }

    fn seek(&mut self, t: f64) {
        let Some(ls) = &self.score else { return };
        self.paused_at = t.clamp(0.0, ls.perf.duration);
        if self.shared.is_playing() {
            self.shared.play_from(ls.perf.clone(), self.paused_at);
            self.play_anchor = (self.paused_at as f32, get_time());
        }
    }

    fn change_tempo(&mut self, delta: i32) {
        let pct = (self.tempo_pct + delta).clamp(25, 200);
        if pct == self.tempo_pct {
            return;
        }
        let ratio = self.tempo_pct as f64 / pct as f64;
        self.tempo_pct = pct;
        let playing = self.shared.is_playing();
        let now = if playing { self.play_time() } else { self.paused_at };
        let Some(ls) = &mut self.score else { return };
        let Ok(perf) = GuitarPerformance::build(&ls.score, pct as f64 / 100.0) else { return };
        ls.perf = Arc::new(perf);
        // the same spot in the music at the new tempo
        self.paused_at = now * ratio;
        if playing {
            self.shared.play_from(ls.perf.clone(), self.paused_at);
            self.play_anchor = (self.paused_at as f32, get_time());
        }
    }

    /// Playback time for the visuals: the audio thread reports its position
    /// once per buffer, the frame clock fills in between.
    fn play_time(&mut self) -> f64 {
        let pos = self.shared.play_pos.get();
        let now = get_time();
        if pos != self.play_anchor.0 {
            self.play_anchor = (pos, now);
        }
        self.play_anchor.0 as f64 + (now - self.play_anchor.1).min(0.1)
    }

    /// The hands follow the performance the audio thread is playing.
    fn follow_playback(&mut self) {
        let Some(ls) = &self.score else { return };
        let perf = ls.perf.clone();
        let t = self.play_time();
        let st = perf.state_at(t);
        for i in 0..STRINGS {
            self.semis[i] = st.frets[i].unwrap_or(0) as i32;
            self.dead[i] = false;
            let since = st.since_pluck[i];
            if since < 0.2 {
                self.flash[i] = self.flash[i].max(1.0 - since / 0.2);
            }
        }
        self.play_view = Some((t, st));
    }

    /// Capo as drawn: the score plays without one.
    fn capo_shown(&self) -> i32 {
        if self.play_view.is_some() { 0 } else { self.capo }
    }

    /// Everything about scores: keys, dropped files, the play bar.
    fn update_score(&mut self, dt: f32, mouse_ok: bool) {
        for f in get_dropped_files() {
            let name = f.path.as_deref().map(file_label).unwrap_or_else(|| "dropped file".to_owned());
            if let Some(p) = &f.path {
                self.last_file = Some(p.clone());
            }
            let result = match (f.bytes, f.path) {
                (Some(b), _) => score::load_bytes(&b),
                (None, Some(p)) => score::load(&p),
                (None, None) => Err("no file data".to_owned()),
            };
            self.load_score(name, result);
        }
        if let Some(rhythm) = tab_clicked(bar_row()).filter(|_| mouse_ok) {
            self.rhythm_tab = rhythm;
        }
        if self.rhythm_tab && mouse_ok {
            if let Some(a) = self.rhythm_bar.update(playbar_rect()) {
                self.rhythm_action(a);
            }
        }
        let (info, color) = self.bar_info();
        let view = self.bar_view(&info, color);
        let mut bar = std::mem::take(&mut self.playbar);
        let action = if self.rhythm_tab || !mouse_ok { None } else { bar.update(playbar_rect(), &view, &|s, size| self.measure(s, size).width) };
        self.playbar = bar;
        match action {
            Some(PlayBarAction::Open) => self.open_dialog(),
            Some(PlayBarAction::TogglePlay) => self.toggle_play(),
            Some(PlayBarAction::Stop) => self.stop_play(),
            Some(PlayBarAction::Seek(t)) => self.seek(t),
            Some(PlayBarAction::Tempo(d)) => self.change_tempo(d),
            None => {}
        }
        if self.keys.pressed("open_score") {
            self.open_dialog();
        }
        if self.keys.pressed("next_score") {
            self.next_score();
        }
        if self.keys.pressed("play") {
            self.toggle_play();
        }
        if self.keys.pressed("tempo_down") {
            self.change_tempo(-5);
        }
        if self.keys.pressed("tempo_up") {
            self.change_tempo(5);
        }
        if self.keys.pressed("rhythm_toggle") {
            self.toggle_rhythm();
        }
        if self.keys.pressed("rhythm_editor") {
            self.editor = Some(RhythmEditor::default());
        }
        if self.keys.pressed("rhythm_next") {
            self.cycle_template(1);
        }
        if self.keys.pressed("bpm_down") {
            self.change_bpm(-5.0);
        }
        if self.keys.pressed("bpm_up") {
            self.change_bpm(5.0);
        }
        if let Some((_, timer, _)) = &mut self.score_note {
            *timer -= dt;
            if *timer <= 0.0 {
                self.score_note = None;
            }
        }
        // the audio thread ends the performance by itself
        let playing = self.shared.is_playing();
        if self.was_playing && !playing {
            self.paused_at = 0.0;
        }
        self.was_playing = playing;
        if playing {
            self.follow_playback();
        } else if self.play_view.take().is_some() {
            // hand the strings back to the keys
            self.update_shape();
        }
    }

    /// Position shown on the bar and in the tab view.
    fn shown_time(&self) -> f64 {
        let t = self.play_view.map_or(self.paused_at, |(t, _)| t);
        self.playbar.shown_pos(t)
    }

    /// Text on the play bar: a message, the hint, or title / measure / notes.
    fn bar_info(&self) -> (String, Color) {
        let t = self.t();
        if let Some((msg, _, err)) = &self.score_note {
            let c = if *err { Color::from_rgba(255, 140, 110, 255) } else { Color::from_rgba(160, 220, 160, 255) };
            return (msg.clone(), c);
        }
        let Some(ls) = &self.score else {
            return (self.keys.fill(t.no_score), GRAY);
        };
        let pos = self.shown_time();
        let st = ls.perf.state_at(pos);
        let mut now: Vec<(usize, i32)> = (0..STRINGS)
            .filter_map(|s| st.frets[s].map(|f| (s, GUITAR_STRINGS[s].open_midi + f as i32)))
            .collect();
        now.sort_by_key(|n| n.1);
        let names: Vec<String> = now.iter().map(|n| note_name(n.1)).collect();
        let bpm = ls.score.tempo_at(0.0) * self.tempo_pct as f64 / 100.0;
        let info = format!("{}   |   {} {}   |   q = {:.0}   |   {}", ls.perf.title, t.measure, st.measure, bpm, names.join(" "));
        let c = if self.play_view.is_some() { Color::from_rgba(255, 210, 120, 255) } else { WHITE };
        (info, c)
    }

    fn bar_view<'a>(&self, info: &'a str, color: Color) -> PlayBarView<'a> {
        PlayBarView {
            loaded: self.score.is_some(),
            playing: self.shared.is_playing(),
            pos: self.play_view.map_or(self.paused_at, |(t, _)| t),
            dur: self.score.as_ref().map_or(0.0, |ls| ls.perf.duration),
            tempo_pct: self.tempo_pct,
            info,
            info_color: color,
            open_label: self.t().open_score,
            accent: Color::from_rgba(240, 170, 70, 255),
        }
    }

    fn t(&self) -> &'static GuitarTr {
        tr(self.lang)
    }

    fn pluck(&mut self, string: usize, amp: f32, beta: f32, delay: f32) {
        self.shared.send(Event::Pluck { string, amp, pos: beta, hardness: self.hardness, delay });
        self.flash[string] = 1.0;
    }

    /// Strum all six strings from a key: down = low E first.
    fn key_strum(&mut self, down: bool, beta: f32) {
        for k in 0..STRINGS {
            let i = if down { k } else { STRINGS - 1 - k };
            // up-strokes mostly catch the treble strings
            let amp = if down { 0.8 } else { (0.65 * (1.0 - 0.17 * k as f32)).max(0.12) };
            self.pluck(i, amp, beta, k as f32 * KEY_STRUM_GAP);
        }
        self.last_stroke = Some(Stroke { down, strings: STRINGS, amp: 0.8 });
    }

    /// Recompute the chord shape (after a chord, scale or capo change) and
    /// damp the strings whose fret changes, like lifting the fingers.
    fn update_shape(&mut self) {
        let new = match self.chord_bank.current() {
            Some(set) => self.chord.and_then(|i| set.slots.get(i)).map(|s| s.shape),
            None => self.chord.and_then(|d| voice(&self.scale.chord(d, self.seventh), self.capo)),
        };
        // the audio thread damps the strings whose fret changes, when the
        // new chord reaches them (at once, or on the rhythm's beat / bar)
        self.shared.set_chord_slots(self.chord_bank.current(), self.capo as u8);
        self.shape = new;
        self.chord_dirty = true;
    }

    /// Options button in the header, right of the title row.
    fn options_button(&self) -> Rect {
        let label = self.options_label();
        let w = self.measure(&label, 18).width + 20.0;
        let (sw, lw) = self.header_right_widths();
        Rect::new(screen_width() - sw - lw - 62.0 - w, 9.0, w, 27.0)
    }

    fn options_label(&self) -> String {
        format!("[F10] {}", self.t().options)
    }

    /// Help button in the header, left of the options button.
    fn help_button(&self) -> Rect {
        let w = self.measure(&self.help_label(), 18).width + 20.0;
        let ob = self.options_button();
        Rect::new(ob.x - 10.0 - w, ob.y, w, ob.h)
    }

    /// Just "?": the header is tight (the popup names its key).
    fn help_label(&self) -> String {
        "?".to_owned()
    }

    /// While the help popup is open: a click anywhere, Esc or the help key closes it.
    fn update_help(&mut self) {
        let click = is_mouse_button_pressed(MouseButton::Left) || is_mouse_button_pressed(MouseButton::Right);
        if click || is_key_pressed(KeyCode::Escape) || self.keys.pressed("help") {
            self.help_open = false;
            self.was_down = false;
        }
    }

    /// Widths of the audio status and the language switch at the right of the header.
    fn header_right_widths(&self) -> (f32, f32) {
        let t = self.t();
        let status = match &self.audio {
            Ok(a) => self.audio_status(a.sample_rate, a.body_modes),
            Err(e) => format!("{}: {e}", t.audio_error),
        };
        let label = match (&self.font_note, self.korean_font.is_some()) {
            (Some((msg, _)), _) => msg.clone(),
            (None, true) => self.keys.fill(t.switch_to),
            (None, false) => String::new(),
        };
        let lw = if label.is_empty() { 0.0 } else { self.measure(&label, 18).width };
        (self.measure(&status, 18).width, lw)
    }

    fn update(&mut self) {
        let dt = get_frame_time().clamp(1e-4, 0.1);
        // the board editor, while open, has the mouse
        let mouse_ok = self.board_ed.is_none();
        let click = |r: Rect| mouse_ok && is_mouse_button_pressed(MouseButton::Left) && r.contains(Vec2::from(mouse_position()));
        if is_key_pressed(OPTIONS_KEY) || click(self.options_button()) {
            self.options = Some(OptionsScreen::default());
            return;
        }
        if (mouse_ok && self.keys.pressed("help")) || click(self.help_button()) {
            self.help_open = true;
            return;
        }
        self.phase += dt;
        for f in &mut self.flash {
            *f = (*f - dt * 4.0).max(0.0);
        }
        self.update_score(dt, mouse_ok);
        let geo = Geo::now();
        let board = Board::now();
        let (mx, my) = mouse_position();
        let mouse = vec2(mx, my);
        let beta = if geo.on_strings(mouse) { geo.beta(mx) } else { self.rest_pos };
        self.shared.hardness.set(self.hardness);
        self.shared.pluck_pos.set(beta);

        // which string the left hand plays: the one under the mouse
        if !mouse_ok {
        } else if geo.on_strings(mouse) {
            if let Some(i) = geo.string_at(my, geo.spacing * 0.5) {
                self.hover = i;
            }
        } else if (board.top..board.bottom()).contains(&my) {
            if let Some(i) = (0..STRINGS).min_by(|a, b| (board.string_y(*a) - my).abs().total_cmp(&(board.string_y(*b) - my).abs())) {
                self.hover = i;
            }
        }

        // ---------- pedalboard strip ----------
        let wheel = mouse_wheel().1;
        let mut captured = !mouse_ok;
        if mouse_ok {
            let o = self.strip.update(strip_rect(&geo), &self.shared.board, &mut self.board_bank);
            if o.changed {
                self.board_changed();
            }
            if let Some(browse) = o.open_editor {
                self.open_board(browse);
            }
            if let Some(id) = o.params {
                self.open_board(false);
                if let Some(ed) = &mut self.board_ed {
                    ed.open_params(id);
                }
            }
            if let Some(id) = o.plugin_ui {
                self.open_plugin_ui(id);
            }
            captured = o.captured;
        }
        self.board_keys();

        // ---------- settings ----------
        if self.keys.pressed("key_pick") {
            self.key_pick = !self.key_pick;
        }
        if self.keys.pressed("vol_down") {
            self.volume = (self.volume - 0.1).max(0.0);
        }
        if self.keys.pressed("vol_up") {
            self.volume = (self.volume + 0.1).min(1.5);
        }
        if self.keys.pressed("lang") {
            if self.korean_font.is_some() {
                self.lang = self.lang.toggle();
                i18n::save_lang(self.lang);
                self.board_bank.relabel(self.lang);
            } else {
                self.font_note = Some((EN.font_missing.to_string(), 4.0));
            }
        }
        if let Some((_, timer)) = &mut self.font_note {
            *timer -= dt;
            if *timer <= 0.0 {
                self.font_note = None;
            }
        }

        // the score plays the guitar: the hands rest
        if self.play_view.is_some() {
            self.was_down = false;
            self.prev_mouse = mouse;
            self.finger = None;
            self.shared.volume.set(self.volume);
            return;
        }

        // ---------- right hand ----------
        if !captured && !bar_row().contains(mouse) {
            if self.keys.down("variation") {
                // Shift + wheel: where the rhythm plucks (up = toward the bridge)
                let (wx, wy) = mouse_wheel();
                let w = if wy != 0.0 { wy } else { wx };
                if w != 0.0 {
                    self.rest_pos = (self.rest_pos - 0.01 * w.signum()).clamp(BETA_MIN, BETA_MAX);
                }
            } else if wheel != 0.0 {
                self.hardness = (self.hardness + 0.1 * wheel.signum()).clamp(0.0, 1.0);
            }
        }
        // the hand on the strings (not while the mouse works the pedals)
        let hand = mouse_ok && !captured;
        self.palm = hand && is_mouse_button_down(MouseButton::Right);
        let down = hand && is_mouse_button_down(MouseButton::Left);
        if hand && is_mouse_button_pressed(MouseButton::Left) && geo.on_strings(mouse) {
            if let Some(i) = geo.string_at(my, 10.0) {
                self.pluck(i, 0.75, beta, 0.0);
                self.last_stroke = Some(Stroke { down: true, strings: 1, amp: 0.75 });
            }
        }
        if down && self.was_down && geo.on_strings(mouse) {
            // every string the pick crossed since the last frame, in order,
            // at the moment it was crossed
            let (y0, y1) = (self.prev_mouse.y, my);
            let dy = y1 - y0;
            if dy.abs() > 0.5 {
                let speed = dy.abs() / dt;
                let amp = (0.15 + speed / 3200.0).clamp(0.12, 1.1);
                let mut crossed: Vec<(f32, usize)> = (0..STRINGS)
                    .filter_map(|i| {
                        let y = geo.string_y(i);
                        let hit = if dy > 0.0 { y0 < y && y <= y1 } else { y1 <= y && y < y0 };
                        hit.then(|| ((y - y0) / dy, i))
                    })
                    .collect();
                crossed.sort_by(|a, b| a.0.total_cmp(&b.0));
                for &(frac, i) in &crossed {
                    let b = geo.beta(self.prev_mouse.x + (mx - self.prev_mouse.x) * frac);
                    self.pluck(i, amp, b, frac * dt);
                }
                if !crossed.is_empty() {
                    // up the screen crosses the low E first: a down-stroke
                    self.last_stroke = Some(Stroke { down: dy < 0.0, strings: crossed.len(), amp });
                }
            }
        }
        self.was_down = down;
        self.prev_mouse = mouse;
        if self.keys.pressed("strum_down") {
            self.key_strum(true, beta);
        }
        if self.keys.pressed("strum_up") {
            self.key_strum(false, beta);
        }

        // ---------- left hand: scale, chord, capo ----------
        let mut reshape = false;
        if self.keys.pressed("root_up") {
            self.scale.root = (self.scale.root + 1).rem_euclid(12);
            reshape = true;
        }
        if self.keys.pressed("root_down") {
            self.scale.root = (self.scale.root - 1).rem_euclid(12);
            reshape = true;
        }
        if self.keys.pressed("scale_next") {
            self.scale.kind = (self.scale.kind + 1) % SCALES.len();
            reshape = true;
        }
        if self.keys.pressed("scale_prev") {
            self.scale.kind = (self.scale.kind + SCALES.len() - 1) % SCALES.len();
            reshape = true;
        }
        // the keys 1-8: a chord set's slots, else the scale's chords and the 7th
        let slots = self.chord_bank.current().map(|s| s.slots.len());
        let ids: [&str; MAX_SLOTS] = std::array::from_fn(|d| CHORD_IDS.get(d).copied().unwrap_or("seventh"));
        let is_chord = |d: usize| match slots {
            Some(n) => d < n,
            None => d < CHORD_IDS.len(),
        };
        let trigger = self.bank.trigger;
        if trigger != Trigger::Hold {
            self.held.clear();
        }
        // Shift (held) + chord key: the chord with its variation pattern
        let shift = self.keys.down("variation");
        let mut start = false;
        for (d, id) in ids.iter().enumerate() {
            if !self.keys.pressed(id) {
                continue;
            }
            if !is_chord(d) {
                if slots.is_none() {
                    self.seventh = !self.seventh;
                    reshape = true;
                }
                continue;
            }
            if trigger == Trigger::Hold {
                self.held.press(d);
            }
            let running = self.shared.rhythm_running() || start;
            // the pattern changes with this press: the same chord is no stop
            let swap = shift || self.var_base.is_some();
            match trigger.on_press(running, self.chord, d, swap) {
                KeyPress::Stop => {
                    // one-shot, the same chord again: stop on the next beat / bar
                    self.shared.halt_rhythm_on_point();
                    continue;
                }
                KeyPress::Start => start = true,
                KeyPress::Select => {}
            }
            self.shared.cancel_halt();
            self.select_chord(d, shift);
            reshape = true;
        }
        // while held: letting go goes back to a chord key still held, the
        // last one let go stops the rhythm and damps the strings
        let keys = &self.keys;
        match self.held.release(|d| is_chord(d) && keys.down(ids[d]), self.chord) {
            Some(Release::Back(d)) => {
                self.select_chord(d, shift);
                reshape = true;
            }
            Some(Release::Stop) => {
                self.shared.halt_rhythm();
                start = false;
            }
            None => {}
        }
        // L1 / R1: next set, Shift + it the one before
        for (id, d) in [("chord_set_next", if shift { -1 } else { 1 }), ("chord_set_prev", -1)] {
            if self.keys.pressed(id) {
                self.cycle_chord_set(d);
                reshape = true;
            }
        }
        for (id, d) in [("preset_next", 1), ("preset_prev", -1)] {
            if self.keys.pressed(id) {
                // it sets the shape itself
                self.cycle_preset(d);
            }
        }
        if self.keys.pressed("chord_off") {
            self.chord = None;
            reshape = true;
        }
        if self.keys.pressed("capo_down") && self.capo > 0 {
            self.capo -= 1;
            reshape = true;
        }
        if self.keys.pressed("capo_up") && self.capo < 9 {
            self.capo += 1;
            reshape = true;
        }
        if reshape {
            self.update_shape();
        }

        // ---------- left hand: scale notes on the string under the mouse ----------
        let len = self.scale.len() as u32;
        let mut step = 0;
        let mut new_press = false;
        for (k, id) in LOW_IDS.iter().enumerate() {
            if self.keys.down(id) {
                step = step.max(k as u32 + 1);
            }
            new_press |= self.keys.pressed(id);
        }
        for (k, id) in HIGH_IDS.iter().enumerate() {
            if self.keys.down(id) {
                step = step.max(k as u32 + 1 + len);
            }
            new_press |= self.keys.pressed(id);
        }
        if step == 0 {
            self.finger = None; // pull-off back to the chord
        } else {
            let string = match (new_press, self.finger) {
                (false, Some((s, _))) => s,
                _ => self.hover,
            };
            self.finger = Some((string, scale_fret(&self.scale, string, step, self.capo)));
            if new_press && self.key_pick {
                self.pluck(string, 0.7, beta, 0.0);
                self.last_stroke = Some(Stroke { down: true, strings: 1, amp: 0.7 });
            }
        }

        self.push_frets();
        // a chord key started the rhythm: after the chord is in place
        if start {
            self.start_rhythm();
        }
        self.track_sounding();
    }

    /// Hand each string's fret (the finger key, else the chord) to the
    /// audio thread, with palm mute and volume.
    fn push_frets(&mut self) {
        let auto = self.automatic_slot().map(|(_, s)| s.shape);
        for i in 0..STRINGS {
            let (fret, dead) = match self.shape {
                Some(shape) => (shape[i], shape[i].is_none()),
                None => (Some(0), false),
            };
            let semis = self.capo + fret.unwrap_or(0) as i32;
            self.shared.semis[i].set(semis as f32);
            self.shared.dead[i].store(dead, Ordering::Relaxed);
            // as drawn: the finger key over the chord
            (self.semis[i], self.dead[i]) = match self.finger {
                Some((s, f)) if s == i => (self.capo + f as i32, false),
                _ => match auto {
                    Some(shape) => (self.capo + shape[i].unwrap_or(0) as i32, shape[i].is_none()),
                    None => (semis, dead),
                },
            };
        }
        self.shared.set_finger(self.finger.map(|(s, f)| (s, (self.capo + f as i32) as f32)));
        if self.chord_dirty {
            // after the frets above: the audio thread reads them on this number
            self.chord_dirty = false;
            self.chord_req = self.shared.new_chord();
        }
        self.shared.palm.set(if self.palm { 1.0 } else { 0.0 });
        self.shared.volume.set(self.volume);
    }

    // =====================================================================
    // drawing
    // =====================================================================

    fn font_for(&self, s: &str) -> Option<&Font> {
        if self.lang == Lang::Ko || !s.is_ascii() { self.korean_font.as_ref() } else { None }
    }

    fn text(&self, s: &str, x: f32, y: f32, size: f32, color: Color) -> TextDimensions {
        match self.font_for(s) {
            Some(font) => draw_text_ex(s, x, y, TextParams { font: Some(font), font_size: size as u16, color, ..Default::default() }),
            None => draw_text(s, x, y, size, color),
        }
    }

    fn measure(&self, s: &str, size: u16) -> TextDimensions {
        measure_text(s, self.font_for(s), size, 1.0)
    }

    /// The options screen takes all input while it is open.
    fn update_options(&mut self) -> Option<PathBuf> {
        let action = self.options.as_mut()?.update(&mut self.keys, self.lang);
        match action {
            OptionsResult::Open => {}
            OptionsResult::Closed => {
                self.options = None;
                self.was_down = false;
            }
            OptionsResult::Restore => return environment::choose_restore(self.lang),
            OptionsResult::Backup | OptionsResult::Package => {
                let kind = if action == OptionsResult::Backup { Archive::Backup } else { Archive::Personal };
                environment::export(self.lang, kind, || self.flush_devices());
            }
        }
        None
    }

    // The board has delayed autosave, and a plugin editor can change the
    // instrument between frames. Snapshot both before copying any files.
    fn flush_devices(&self) -> std::io::Result<()> {
        let path = smallest_guitar::portable::config_path("board_guitar.cfg")
            .ok_or_else(|| std::io::Error::other("Missing config directory"))?;
        std::fs::write(path, self.board_bank.serialize(&self.shared.board))?;
        self.source.try_save()
    }

    fn draw_options(&self) {
        if let Some(o) = &self.options {
            o.draw(&self.keys, self.lang, &|s, x, y, size, c| self.text(s, x, y, size, c).width, &|s, size| self.measure(s, size).width);
        }
    }

    fn draw(&self) {
        clear_background(Color::from_rgba(24, 20, 18, 255));
        let w = screen_width();
        let geo = Geo::now();
        self.draw_header(w);
        self.draw_board(w);
        self.draw_top(&geo);
        self.draw_panel(&geo, w);
        self.draw_strip(&geo);
        let text = |s: &str, x: f32, y: f32, size: f32, c: Color| self.text(s, x, y, size, c).width;
        let measure = |s: &str, size: u16| self.measure(s, size).width;
        let ui = Ui { text: &text, measure: &measure };
        let running = self.shared.rhythm_running();
        draw_tabs(bar_row(), self.rhythm_tab, self.lang, &ui, running);
        if self.rhythm_tab {
            let keys = (self.keys.label("rhythm_toggle"), self.keys.label("rhythm_editor"));
            self.rhythm_bar.draw(playbar_rect(), &self.bank, self.lang, &ui, running, self.shared.rhythm_step(), keys, self.var_base.is_some());
        } else {
            let (info, color) = self.bar_info();
            let view = self.bar_view(&info, color);
            self.playbar.draw(playbar_rect(), &view, &text, &measure);
        }
    }

    fn draw_header(&self, w: f32) {
        draw_rectangle(0.0, 0.0, w, 44.0, Color::from_rgba(42, 34, 28, 255));
        let title = self.text("SMALLEST GUITAR", 16.0, 30.0, 28.0, Color::from_rgba(240, 200, 130, 255));
        let t = self.t();
        let x = 16.0 + title.width + 28.0;
        let scale = format!("{}: {}", t.scale, self.scale.name());
        let sw = self.text(&scale, x, 29.0, 24.0, WHITE).width;
        let chord = self.chord_label();
        // chord (and capo) between the scale and the options button: shrink if tight
        let capo = format!("{} {}", t.capo, self.capo);
        let room = self.help_button().x - 14.0 - (x + sw + 24.0);
        let need = |c: &str, size: u16| self.measure(c, size).width + if self.capo > 0 { 24.0 + self.measure(&capo, size - 2).width } else { 0.0 };
        let (chord, size): (String, u16) = if need(&chord, 24) <= room {
            (chord, 24)
        } else if need(&chord, 19) <= room {
            (chord, 19)
        } else {
            // still too long ("Am -> Fmaj7" with a long scale name): leave out the shape
            (chord.rsplit_once("   ").map_or(chord.clone(), |(c, _)| c.to_owned()), 19)
        };
        // Leave the capo visible beside longer scale/chord names at 1280px.
        let mut size = size;
        while size > 14 && need(&chord, size) > room {
            size -= 1;
        }
        let chord = if need(&chord, size) > room {
            chord.strip_prefix(&format!("{}: ", t.chord)).unwrap_or(&chord).to_owned()
        } else {
            chord
        };
        let need = |size: u16| need(&chord, size);
        let cx = (x + sw + 34.0).max(560.0).min(self.help_button().x - 14.0 - need(size)).max(x + sw + 24.0);
        let cw = self.text(&chord, cx, 29.0, size as f32, Color::from_rgba(255, 210, 120, 255)).width;
        if self.capo > 0 {
            self.text(&capo, cx + cw + 24.0, 29.0, size as f32 - 2.0, Color::from_rgba(150, 220, 255, 255));
        }
        let status = match &self.audio {
            Ok(a) => self.audio_status(a.sample_rate, a.body_modes),
            Err(e) => format!("{}: {e}", t.audio_error),
        };
        let st_w = self.measure(&status, 18).width;
        let switch = self.keys.fill(t.switch_to);
        let (label, col) = match (&self.font_note, self.korean_font.is_some()) {
            (Some((msg, _)), _) => (msg.as_str(), Color::from_rgba(255, 150, 110, 255)),
            (None, true) => (switch.as_str(), Color::from_rgba(150, 200, 255, 255)),
            (None, false) => ("", GRAY),
        };
        if !label.is_empty() {
            let lw = self.measure(label, 18).width;
            self.text(label, w - st_w - 38.0 - lw, 28.0, 18.0, col);
        }
        for (r, label, on) in [(self.help_button(), self.help_label(), self.help_open), (self.options_button(), self.options_label(), false)] {
            let hot = on || r.contains(Vec2::from(mouse_position()));
            draw_rectangle(r.x, r.y, r.w, r.h, if hot { Color::from_rgba(90, 76, 60, 255) } else { Color::from_rgba(62, 52, 42, 255) });
            draw_rectangle_lines(r.x, r.y, r.w, r.h, 1.5, Color::from_rgba(240, 200, 130, 255));
            self.text(&label, r.x + 10.0, r.y + 20.0, 18.0, Color::from_rgba(240, 200, 130, 255));
        }
        self.text(&status, w - st_w - 14.0, 28.0, 18.0, if self.audio.is_ok() { GRAY } else { RED });
    }

    fn draw_board(&self, w: f32) {
        let b = Board::now();
        let end = b.fret_x(BOARD_FRETS as f32 + 0.6).min(w - 16.0);
        let (top, bottom) = (b.top, b.bottom());
        // rosewood board, bone nut
        draw_rectangle(b.nut_x, top, end - b.nut_x, bottom - top, Color::from_rgba(52, 34, 26, 255));
        draw_rectangle(b.nut_x - 7.0, top, 7.0, bottom - top, Color::from_rgba(235, 228, 210, 255));
        for f in 1..=BOARD_FRETS {
            let x = b.fret_x(f as f32);
            draw_line(x, top, x, bottom, 2.0, Color::from_rgba(190, 190, 185, 255));
        }
        let mid = 0.5 * (top + bottom);
        for f in [3, 5, 7, 9, 15] {
            draw_circle(0.5 * (b.fret_x(f as f32 - 1.0) + b.fret_x(f as f32)), mid, 5.0, Color::from_rgba(225, 220, 200, 200));
        }
        let x12 = 0.5 * (b.fret_x(11.0) + b.fret_x(12.0));
        draw_circle(x12, mid - 30.0, 5.0, Color::from_rgba(225, 220, 200, 200));
        draw_circle(x12, mid + 30.0, 5.0, Color::from_rgba(225, 220, 200, 200));
        for f in [3, 5, 7, 9, 12, 15] {
            let s = f.to_string();
            self.text(&s, 0.5 * (b.fret_x(f as f32 - 1.0) + b.fret_x(f as f32)) - 6.0, bottom + 17.0, 16.0, GRAY);
        }
        // capo
        let capo = self.capo_shown();
        if capo > 0 {
            let x = b.fret_x(capo as f32) - 9.0;
            draw_rectangle(x - 5.0, top - 6.0, 12.0, bottom - top + 12.0, Color::from_rgba(40, 40, 46, 255));
            draw_rectangle_lines(x - 5.0, top - 6.0, 12.0, bottom - top + 12.0, 2.0, Color::from_rgba(150, 220, 255, 255));
        }

        for i in 0..STRINGS {
            let y = b.string_y(i);
            let open = GUITAR_STRINGS[i].open_midi;
            // scale notes
            for f in 1..=BOARD_FRETS {
                let m = open + f;
                if self.scale.contains(m) {
                    let x = 0.5 * (b.fret_x(f as f32 - 1.0) + b.fret_x(f as f32));
                    let c = if self.scale.is_root(m) { Color::from_rgba(240, 190, 90, 170) } else { Color::from_rgba(150, 140, 120, 110) };
                    draw_circle(x, y + 10.0, if self.scale.is_root(m) { 3.0 } else { 2.0 }, c);
                }
            }
            // the string, vibrating from the finger to the body
            let thick = [3.4, 2.9, 2.4, 1.9, 1.4, 1.1][i];
            let col = if i < 4 { Color::from_rgba(214, 180, 120, 255) } else { Color::from_rgba(215, 215, 210, 255) };
            let fx = if self.semis[i] > 0 { b.finger_x(self.semis[i]) } else { b.nut_x };
            draw_line(b.nut_x, y, fx, y, thick, Color::from_rgba(120, 110, 96, 255));
            let a = (self.shared.level[i].get() * 40.0).min(9.0);
            let mut prev = vec2(fx, y);
            for k in 1..=40 {
                let u = k as f32 / 40.0;
                let x = fx + (end - fx) * u;
                let p = vec2(x, y + a * (self.phase * 41.0 + i as f32 * 1.7).sin() * (std::f32::consts::PI * u).sin());
                draw_line(prev.x, prev.y, p.x, p.y, thick, col);
                prev = p;
            }
            // left hand: finger dot, open or muted marker
            let fret = self.semis[i] - capo;
            let resting = self.play_view.is_some_and(|(_, st)| st.frets[i].is_none());
            if resting {
                // string not used by the score right now
            } else if self.dead[i] {
                self.text("x", b.nut_x - 26.0, y + 6.0, 22.0, Color::from_rgba(240, 120, 110, 255));
            } else {
                // where the string is stopped (or the open string at the nut), with its note
                let is_finger = self.finger.is_some_and(|(s, _)| s == i);
                let (x, c) = if fret > 0 {
                    let c = if is_finger { Color::from_rgba(120, 200, 255, 255) } else { Color::from_rgba(240, 190, 80, 255) };
                    (b.finger_x(self.semis[i]), c)
                } else {
                    (b.nut_x - 18.0, Color::from_rgba(170, 220, 150, 255))
                };
                draw_circle(x, y, 12.0, c);
                let name = NOTE_NAMES[(open + self.semis[i]).rem_euclid(12) as usize];
                let size = if name.len() > 1 { 15.0 } else { 17.0 };
                let w = self.measure(name, size as u16).width;
                self.text(name, x - w / 2.0, y + size * 0.36, size, Color::from_rgba(40, 28, 14, 255));
            }
            let note = if self.dead[i] || resting { "-".to_string() } else { note_name(open + self.semis[i]) };
            self.text(GUITAR_STRINGS[i].name, 16.0, y + 7.0, 24.0, if i == self.hover { Color::from_rgba(120, 200, 255, 255) } else { WHITE });
            self.text(&note, 38.0, y + 6.0, 18.0, Color::from_rgba(160, 220, 160, 255));
        }
    }

    fn draw_top(&self, geo: &Geo) {
        let a = geo.area;
        let t = self.t();
        // spruce top with a little grain
        draw_rectangle(a.x, a.y, a.w, a.h, Color::from_rgba(206, 168, 112, 255));
        for k in 0..((a.h / 7.0) as i32) {
            let y = a.y + k as f32 * 7.0 + 3.0;
            draw_line(a.x, y, a.right(), y, 1.0, Color::from_rgba(196, 156, 100, 120));
        }
        // pick guard
        draw_circle(geo.hole.x + geo.hole_r * 0.75, geo.hole.y + geo.hole_r * 0.95, geo.hole_r * 0.62, Color::from_rgba(70, 30, 22, 200));
        // sound hole with rosette
        draw_circle(geo.hole.x, geo.hole.y, geo.hole_r + 16.0, Color::from_rgba(60, 40, 28, 255));
        draw_circle(geo.hole.x, geo.hole.y, geo.hole_r + 10.0, Color::from_rgba(230, 215, 180, 255));
        draw_circle(geo.hole.x, geo.hole.y, geo.hole_r + 5.0, Color::from_rgba(60, 40, 28, 255));
        draw_circle(geo.hole.x, geo.hole.y, geo.hole_r, Color::from_rgba(14, 10, 8, 255));
        // bridge with saddle and pins
        let (by0, by1) = (geo.strings_span().0 - 34.0, geo.strings_span().1 + 34.0);
        draw_rectangle(geo.bridge_x - 12.0, by0, 52.0, by1 - by0, Color::from_rgba(38, 24, 18, 255));
        draw_line(geo.bridge_x, by0 + 8.0, geo.bridge_x, by1 - 8.0, 4.0, Color::from_rgba(240, 235, 220, 255));
        for i in 0..STRINGS {
            draw_circle(geo.bridge_x + 22.0, geo.string_y(i), 4.5, Color::from_rgba(235, 228, 210, 255));
        }
        // zone labels along the top edge
        let ly = a.y + 22.0;
        let zc = Color::from_rgba(90, 60, 36, 255);
        let zb = self.measure(t.zone_bridge, 17).width;
        self.text(t.zone_bridge, geo.bridge_x - zb - 20.0, ly, 17.0, zc);
        let zh = self.measure(t.zone_hole, 17).width;
        self.text(t.zone_hole, geo.hole.x - zh * 0.5, ly, 17.0, zc);
        self.text(t.zone_neck, a.x + 12.0, ly, 17.0, zc);
        // auto-play captions on a light strip, readable over the rosette
        let caption = |msg: &str| {
            let w = self.measure(msg, 18).width;
            draw_rectangle(a.x + 6.0, ly + 9.0, w + 14.0, 24.0, Color::from_rgba(226, 196, 146, 235));
            self.text(msg, a.x + 12.0, ly + 26.0, 18.0, Color::from_rgba(130, 45, 15, 255));
        };
        if self.play_view.is_some() {
            caption(&self.keys.fill(t.auto_play));
        } else if self.shared.rhythm_running() {
            let rt = rtext(self.lang);
            let name = self.bank.current().map_or("", |t| t.name.as_str());
            let ti = Trigger::ALL.iter().position(|t| *t == self.bank.trigger).unwrap_or(0);
            let ci = ChangeAt::ALL.iter().position(|c| *c == self.bank.change).unwrap_or(0);
            caption(&format!(
                "{}: {name}  ·  {:.0} BPM  ·  {}  ·  {}   |   {} = {}",
                rt.running,
                self.bank.bpm,
                rt.triggers[ti],
                rt.changes[ci],
                self.keys.label("rhythm_toggle"),
                rt.stop
            ));
        }
        // the chord set playing along the bottom, else how to play
        if let Some(set) = self.chord_bank.current() {
            let text = |s: &str, x: f32, y: f32, size: f32, c: Color| self.text(s, x, y, size, c).width;
            let measure = |s: &str, size: u16| self.measure(s, size).width;
            let ui = Ui { text: &text, measure: &measure };
            let r = Rect::new(a.x + 12.0, a.bottom() - 46.0, geo.bridge_x - 40.0 - a.x, 38.0);
            draw_slot_strip(&ui, r, set, self.automatic_slot().map(|(i, _)| i).or(self.sounding), self.pending_chord(), self.lang, &self.chord_keys());
        } else if self.play_view.is_none() {
            self.text(t.area_hint, a.x + 12.0, a.bottom() - 12.0, 17.0, Color::from_rgba(70, 46, 28, 255));
        }

        // strings
        for i in 0..STRINGS {
            let y = geo.string_y(i);
            let thick = [3.6, 3.0, 2.5, 2.0, 1.5, 1.2][i];
            let col = if i < 4 { Color::from_rgba(150, 110, 60, 255) } else { Color::from_rgba(235, 235, 230, 255) };
            let lvl = self.shared.level[i].get();
            let amp = (lvl * 60.0).min(10.0) * if self.dead[i] { 0.2 } else { 1.0 };
            let x0 = a.x;
            let mut prev = vec2(x0, y);
            for k in 1..=60 {
                let u = k as f32 / 60.0;
                let x = x0 + (geo.bridge_x - x0) * u;
                // the right end of the vibrating string is the bridge; the left runs to the neck
                let shape = (std::f32::consts::PI * 0.5 * (1.0 + u)).sin();
                let p = vec2(x, y + amp * shape * (self.phase * 43.0 + i as f32 * 2.1).sin());
                draw_line(prev.x, prev.y, p.x, p.y, thick, col);
                prev = p;
            }
            if self.flash[i] > 0.0 {
                draw_line(x0, y, geo.bridge_x, y, thick + 4.0 * self.flash[i], Color::new(1.0, 0.85, 0.5, 0.35 * self.flash[i]));
            }
            if i == self.hover {
                draw_triangle(vec2(a.x + 2.0, y - 7.0), vec2(a.x + 2.0, y + 7.0), vec2(a.x + 12.0, y), Color::from_rgba(40, 110, 200, 255));
            }
        }

        // auto-play: the pick sits by the string it played last
        if let Some((_, st)) = &self.play_view {
            let last = (0..STRINGS).filter(|&i| st.since_pluck[i] < 1.5).min_by(|&x, &y| st.since_pluck[x].total_cmp(&st.since_pluck[y]));
            if let Some(i) = last {
                let since = st.since_pluck[i];
                let x = geo.hole.x + geo.hole_r * 1.25;
                // just through the string, drifting back over it
                let y = geo.string_y(i) + 10.0 - 10.0 * (-since / 0.08).exp();
                let c = Color::from_rgba(250, 140, 40, 255);
                draw_triangle(vec2(x - 11.0, y - 12.0), vec2(x + 11.0, y - 12.0), vec2(x, y + 8.0), c);
            }
            return;
        }

        // the pick (or fingertip) at the cursor
        let (mx, my) = mouse_position();
        if geo.on_strings(vec2(mx, my)) {
            let held = is_mouse_button_down(MouseButton::Left);
            if self.hardness >= 0.4 {
                let c = if held { Color::from_rgba(250, 140, 40, 255) } else { Color::from_rgba(250, 140, 40, 170) };
                draw_triangle(vec2(mx - 11.0, my - 12.0), vec2(mx + 11.0, my - 12.0), vec2(mx, my + 8.0), c);
            } else {
                let c = if held { Color::from_rgba(240, 190, 160, 255) } else { Color::from_rgba(240, 190, 160, 170) };
                draw_circle(mx, my, 9.0, c);
            }
            if self.palm {
                let (y0, y1) = geo.strings_span();
                draw_rectangle(geo.bridge_x - 40.0, y0 - 20.0, 34.0, y1 - y0 + 40.0, Color::new(0.95, 0.75, 0.6, 0.45));
            }
        }
    }

    fn draw_panel(&self, geo: &Geo, w: f32) {
        let px = geo.area.right() + 14.0;
        let py = geo.area.y;
        let pw = w - px - 16.0;
        let ph = geo.area.h;
        draw_rectangle(px, py, pw, ph, Color::from_rgba(36, 30, 26, 255));
        let t = self.t();
        let txt = |s: &str, x: f32, y: f32, c: Color| {
            self.text(s, x, y, 19.0, c);
        };
        let bar = |y: f32, frac: f32, c: Color| {
            draw_rectangle(px + 160.0, y - 13.0, pw - 175.0, 12.0, Color::from_rgba(60, 52, 46, 255));
            draw_rectangle(px + 160.0, y - 13.0, (pw - 175.0) * frac.clamp(0.0, 1.0), 12.0, c);
        };
        // the score tab shows the score's tab; the rhythm tab the playing hands
        if self.score.is_some() && !self.rhythm_tab {
            self.draw_tab(Rect::new(px, py, pw, ph));
            return;
        }
        let mut y = py + 28.0;
        let kind = if self.hardness >= 0.4 { t.pick } else { t.finger };
        txt(&format!("{} {kind}", t.attack), px + 12.0, y, WHITE);
        bar(y, self.hardness, ORANGE);
        y += 24.0;
        let (mx, my) = mouse_position();
        // over the strings the mouse plucks; elsewhere the rest point (Shift + wheel)
        let beta = if geo.on_strings(vec2(mx, my)) { geo.beta(mx) } else { self.rest_pos };
        txt(&format!("{} {:.2}", t.pluck_pos, beta), px + 12.0, y, WHITE);
        bar(y, 1.0 - (beta - BETA_MIN) / (BETA_MAX - BETA_MIN), SKYBLUE);
        y += 24.0;
        let pm = if self.palm { t.on } else { t.off };
        let kp = if self.key_pick { t.on } else { t.off };
        txt(&format!("{} {pm}   {} {kp} ({})", t.palm_mute, t.key_pick, self.keys.label("key_pick")), px + 12.0, y, if self.palm { ORANGE } else { GRAY });
        y += 24.0;
        if let Some(s) = self.last_stroke {
            let dir = if s.down { t.down } else { t.up };
            txt(&format!("{} {dir} x{}  {:.2}", t.last_strum, s.strings, s.amp), px + 12.0, y, GRAY);
        }
        y += 28.0;
        txt(t.strings_header, px + 12.0, y, GRAY);
        y += 21.0;
        for i in (0..STRINGS).rev() {
            let fret = self.semis[i] - self.capo_shown();
            let fs = if self.dead[i] { "x".to_string() } else { fret.to_string() };
            txt(GUITAR_STRINGS[i].name, px + 18.0, y, if i == self.hover { Color::from_rgba(120, 200, 255, 255) } else { WHITE });
            txt(&fs, px + 70.0, y, WHITE);
            let lvl = self.shared.level[i].get();
            draw_rectangle(px + 110.0, y - 12.0, pw - 125.0, 10.0, Color::from_rgba(60, 52, 46, 255));
            draw_rectangle(px + 110.0, y - 12.0, ((lvl * 400.0).min(1.0)) * (pw - 125.0), 10.0, GREEN);
            y += 20.0;
        }

        // oscilloscope
        // (left out when the window is too short for it)
        let (sx, sw) = (px + 12.0, pw - 24.0);
        let room = py + ph - 16.0 - (y + 30.0);
        let sh = room.min(140.0);
        let sy = if room >= 40.0 { py + ph - 12.0 - sh } else { py + ph + 6.0 };
        if room >= 40.0 {
            draw_rectangle(sx, sy, sw, sh, Color::from_rgba(18, 15, 13, 255));
        }
        if let Ok(scope) = self.shared.scope.lock().map_err(|_| ()).and_then(|s| if room >= 40.0 { Ok(s) } else { Err(()) }) {
            let n = 900usize.min(SCOPE_LEN / 2);
            let start = scope.pos + SCOPE_LEN - n - 1;
            let mut trig = start;
            for k in 0..(SCOPE_LEN / 2 - n).min(600) {
                let a = scope.data[(start - k - 1) % SCOPE_LEN];
                let b = scope.data[(start - k) % SCOPE_LEN];
                if a < 0.0 && b >= 0.0 {
                    trig = start - k;
                    break;
                }
            }
            let mut prev: Option<Vec2> = None;
            for k in 0..n {
                let v = scope.data[(trig + k) % SCOPE_LEN];
                let p = vec2(sx + sw * k as f32 / n as f32, sy + sh * 0.5 - v * sh * 0.48);
                if let Some(q) = prev {
                    draw_line(q.x, q.y, p.x, p.y, 1.5, Color::from_rgba(255, 200, 120, 255));
                }
                prev = Some(p);
            }
        }
        let peak = self.shared.peak.get();
        let gr = self.shared.board.reduction_db.get();
        let lim = match (self.shared.board.limiter_on(), gr >= 0.05) {
            (true, true) => format!("{} -{gr:.1} dB", t.limiter),
            (true, false) => format!("{} 0 dB", t.limiter),
            (false, _) => format!("{} {}", t.limiter, t.off),
        };
        self.text(
            &format!("{} {:.2}  {} {:.1} ({}/{})  {lim}", t.peak, peak, t.vol, self.volume, self.keys.label("vol_down"), self.keys.label("vol_up")),
            sx,
            sy - 6.0,
            16.0,
            if peak > 0.99 { RED } else if gr > 6.0 { ORANGE } else { GRAY },
        );
    }

    /// Tab of the score scrolling past a playhead: one line per string (high
    /// e on top, as tab is written), fret numbers where the notes start.
    fn draw_tab(&self, r: Rect) {
        let Some(ls) = &self.score else { return };
        let t = self.t();
        let perf = &ls.perf;
        let now = self.shown_time();
        let (x0, x1) = (r.x + 40.0, r.right() - 10.0);
        let px_per_s = (x1 - x0) / (TAB_PAST + TAB_AHEAD) as f32;
        let head = x0 + TAB_PAST as f32 * px_per_s;
        let tx = |time: f64| head + ((time - now) as f32) * px_per_s;
        let top = r.y + 52.0;
        let gap = ((r.h - 110.0) / 5.0).clamp(18.0, 30.0);
        let sy = |s: usize| top + tab_row(s) as f32 * gap;
        self.text(t.tab, r.x + 12.0, r.y + 24.0, 19.0, GRAY);
        let tw = self.measure(&perf.title, 17).width;
        self.text(&perf.title, (r.right() - tw - 12.0).max(r.x + 60.0), r.y + 24.0, 17.0, WHITE);
        // bar lines with measure numbers
        let (t0, t1) = (now - TAB_PAST, now + TAB_AHEAD);
        for &(bt, m) in perf.bar_lines.iter().filter(|b| b.0 >= t0 && b.0 <= t1) {
            let x = tx(bt);
            draw_line(x, top - 8.0, x, top + 5.0 * gap + 8.0, 1.0, Color::from_rgba(150, 140, 130, 120));
            self.text(&m.to_string(), x + 3.0, top - 12.0, 14.0, Color::from_rgba(150, 140, 130, 200));
        }
        for s in 0..STRINGS {
            let y = sy(s);
            draw_line(x0, y, x1, y, 1.0, Color::from_rgba(120, 110, 100, 160));
            self.text(GUITAR_STRINGS[s].name, r.x + 14.0, y + 6.0, 18.0, WHITE);
        }
        // notes: a bar for how long it rings, the fret number at its start
        for p in perf.notes_between(t0, t1) {
            let y = sy(p.string);
            let (a, b) = (tx(p.t0).max(x0), tx(p.t1).min(x1));
            let sounding = p.t0 <= now && now < p.t1;
            let col = if sounding { Color::from_rgba(255, 190, 90, 255) } else { Color::from_rgba(150, 200, 255, 255) };
            if b > a {
                draw_rectangle(a, y - 2.5, b - a, 5.0, Color::new(col.r, col.g, col.b, 0.35));
            }
            let x = tx(p.t0);
            if x >= x0 - 4.0 && x <= x1 {
                let label = p.fret.to_string();
                let lw = self.measure(&label, 17).width;
                draw_rectangle(x - 2.0, y - 9.0, lw + 4.0, 18.0, Color::from_rgba(36, 30, 26, 255));
                self.text(&label, x, y + 6.0, 17.0, col);
                if p.legato {
                    // hammer-on / pull-off from the note before
                    draw_line(x - 10.0, y - 12.0, x - 1.0, y - 12.0, 1.5, col);
                }
            }
        }
        // playhead
        draw_line(head, top - 16.0, head, top + 5.0 * gap + 14.0, 2.0, Color::from_rgba(255, 120, 60, 230));
        // level and limiter readout at the bottom
        let peak = self.shared.peak.get();
        let gr = self.shared.board.reduction_db.get();
        let lim = if self.shared.board.limiter_on() {
            if gr >= 0.05 { format!("{} -{gr:.1} dB", t.limiter) } else { format!("{} 0 dB", t.limiter) }
        } else {
            format!("{} {}", t.limiter, t.off)
        };
        self.text(
            &format!("{} {:.2}  {} {:.1}  {lim}", t.peak, peak, t.vol, self.volume),
            r.x + 12.0,
            r.bottom() - 12.0,
            16.0,
            if peak > 0.99 { RED } else { GRAY },
        );
    }

    fn draw_strip(&self, geo: &Geo) {
        let text = |s: &str, x: f32, y: f32, size: f32, c: Color| self.text(s, x, y, size, c).width;
        let measure = |s: &str, size: u16| self.measure(s, size).width;
        let ui = Ui { text: &text, measure: &measure };
        let keys: Vec<String> = PEDAL_IDS.iter().map(|id| self.keys.label(id).to_owned()).collect();
        self.strip.draw(strip_rect(geo), &self.shared.board, &self.board_bank, self.lang, &ui, &keys, Some(self.keys.label("limiter")));
    }

    /// The help popup: sections of "keys = what", in columns.
    fn draw_help(&self) {
        let t = self.t();
        if !self.help_open {
            // what "?" is, on hover (over the board, so drawn last)
            let hb = self.help_button();
            if self.options.is_none() && self.editor.is_none() && self.board_ed.is_none() && hb.contains(Vec2::from(mouse_position())) {
                let tip = format!("{} ({})", t.help_button, self.keys.label("help"));
                let tw = self.measure(&tip, 16).width + 16.0;
                let tx = (hb.x + hb.w * 0.5 - tw * 0.5).max(8.0);
                draw_rectangle(tx, hb.bottom() + 6.0, tw, 26.0, Color::from_rgba(62, 52, 42, 255));
                draw_rectangle_lines(tx, hb.bottom() + 6.0, tw, 26.0, 1.0, Color::from_rgba(240, 200, 130, 255));
                self.text(&tip, tx + 8.0, hb.bottom() + 24.0, 16.0, WHITE);
            }
            return;
        }
        let (sw, sh) = (screen_width(), screen_height());
        draw_rectangle(0.0, 0.0, sw, sh, Color::from_rgba(0, 0, 0, 170));
        let cols = if sw >= 1100.0 { 3 } else { 2 };
        // each section to the shortest column, in order
        let mut col_rows = vec![0usize; cols];
        let mut place = Vec::new();
        for sec in t.help {
            let c = (0..cols).min_by_key(|&c| col_rows[c]).unwrap_or(0);
            place.push((c, col_rows[c]));
            col_rows[c] += sec.items.len() + 2;
        }
        const ROW: f32 = 25.0;
        let rows = col_rows.iter().copied().max().unwrap_or(0);
        let pw = (sw - 40.0).min(1240.0);
        // the last section's spare row is not needed at the bottom
        let ph = (78.0 + rows.saturating_sub(1) as f32 * ROW + 12.0).min(sh - 20.0);
        let p = Rect::new((sw - pw) / 2.0, (sh - ph) / 2.0, pw, ph);
        draw_rectangle(p.x, p.y, p.w, p.h, Color::from_rgba(30, 26, 23, 255));
        draw_rectangle_lines(p.x, p.y, p.w, p.h, 2.0, Color::from_rgba(240, 200, 130, 255));
        self.text(t.help_title, p.x + 24.0, p.y + 38.0, 24.0, Color::from_rgba(240, 200, 130, 255));
        let close = self.keys.fill(t.help_close);
        let cw = self.measure(&close, 16).width;
        self.text(&close, p.right() - 24.0 - cw, p.y + 36.0, 16.0, GRAY);
        let col_w = (p.w - 48.0) / cols as f32;
        let gold = Color::from_rgba(255, 210, 120, 255);
        let body = Color::from_rgba(225, 210, 185, 255);
        for (sec, (c, row)) in t.help.iter().zip(place) {
            let x = p.x + 24.0 + c as f32 * col_w;
            let mut y = p.y + 78.0 + row as f32 * ROW;
            self.text(sec.title, x, y, 19.0, Color::from_rgba(150, 200, 255, 255));
            draw_line(x, y + 7.0, x + col_w - 24.0, y + 7.0, 1.0, Color::from_rgba(255, 255, 255, 30));
            for item in sec.items {
                y += ROW;
                let line = self.keys.fill(item);
                // the last " = ": a key may be "=" itself
                match line.rsplit_once(" = ") {
                    Some((keys, what)) => {
                        let kw = self.text(keys, x + 6.0, y, 16.0, gold).width;
                        self.text(&format!("  {what}"), x + 6.0 + kw, y, 16.0, body);
                    }
                    None => {
                        self.text(&line, x + 6.0, y, 16.0, body);
                    }
                }
            }
        }
    }
}

async fn run(start: Start) {
    let mut app = App::new(start.lang);
    if start.options {
        app.options = Some(OptionsScreen::default());
    }
    app.restore_preset_hands();
    app.chord = start.chord;
    if let Some(c) = start.capo {
        app.capo = c;
    }
    app.update_shape();
    app.push_frets();
    app.push_rhythm();
    if start.chord_sets {
        app.popup_tab = TAB_CHORDS;
        app.editor = Some(RhythmEditor::default());
    }
    if start.presets {
        app.popup_tab = TAB_PRESETS;
        app.editor = Some(RhythmEditor::default());
    }
    if start.rhythm_editor {
        app.editor = Some(RhythmEditor::default());
    }
    if start.board {
        app.open_board(false);
    }
    if start.rhythm {
        app.toggle_rhythm();
    }
    if let Some(p) = &start.score {
        app.load_path(p);
        if start.autoplay {
            app.toggle_play();
        }
    }
    if let Err(e) = &app.audio {
        eprintln!("audio unavailable: {e}");
    }
    let mut restore = None;
    loop {
        if app.options.is_some() {
            if let Some(path) = app.update_options() {
                restore = Some(path);
                break;
            }
        } else if app.editor.is_some() {
            app.update_editor();
        } else if app.board_ed.is_some() {
            app.update_board_editor();
        } else if app.help_open {
            app.update_help();
        } else {
            if is_key_pressed(KeyCode::Escape) {
                break;
            }
            app.update();
        }
        app.service_plugins();
        app.autosave_board();
        app.draw();
        app.draw_help();
        app.draw_editor();
        app.draw_board_editor();
        app.draw_options();
        next_frame().await;
    }
    // plugin editors first, then the audio thread, so the plugins are shut
    // down here (with the board) rather than on the audio thread
    app.plugin_windows.clear();
    app.close_source_ui();
    app.audio = Err(String::new());
    // the instrument's state as it is now
    let flushed = app.flush_devices();
    let lang = app.lang;
    // every plugin is gone with the app; then the modules may clean up
    drop(app);
    smallest_guitar::vsthost::shutdown();
    if let Some(path) = restore {
        // Windows will keep a loaded VST3 locked until shutdown.
        match flushed {
            Ok(()) => environment::restore(&path, lang),
            Err(e) => { rfd::MessageDialog::new().set_title("Smallest Guitar").set_description(e.to_string()).show(); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pluck_point_runs_from_bridge_to_neck() {
        let area = Rect::new(16.0, 282.0, 880.0, 482.0);
        let geo = Geo { area, bridge_x: area.right() - 86.0, hole: vec2(0.0, 0.0), hole_r: 100.0, spacing: 30.0, center_y: 520.0 };
        assert!((geo.beta(geo.bridge_x) - BETA_MIN).abs() < 1e-6);
        assert!((geo.beta(area.x) - BETA_MAX).abs() < 1e-6);
        assert!(geo.beta(500.0) > geo.beta(700.0));
    }

    #[test]
    fn strings_are_found_under_the_cursor() {
        let area = Rect::new(16.0, 282.0, 880.0, 482.0);
        let geo = Geo { area, bridge_x: area.right() - 86.0, hole: vec2(0.0, 0.0), hole_r: 100.0, spacing: 30.0, center_y: 520.0 };
        for i in 0..STRINGS {
            assert_eq!(geo.string_at(geo.string_y(i) + 4.0, 10.0), Some(i));
        }
        assert_eq!(geo.string_at(geo.string_y(0) + 40.0, 10.0), None); // below the low E
        // finger keys plus the highest capo stay within the model's range
        let top = smallest_guitar::guitar::chords::MAX_FRET as f32 + 9.0;
        assert!(top <= smallest_guitar::guitar::engine::MAX_SEMIS);
    }
}
