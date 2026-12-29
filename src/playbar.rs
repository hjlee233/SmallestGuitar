//! The play bar both apps share: open a score, play / pause / stop, seek on
//! the progress line, tempo - / +. It draws and reads the mouse; what the
//! buttons do is up to the app ([`PlayBarAction`]).
//!
//! Also the score file helpers: the bundled `scores/` folder and the native
//! file dialog.

use std::path::{Path, PathBuf};

use macroquad::prelude::*;

pub const SCORE_EXTS: [&str; 3] = ["musicxml", "mxl", "xml"];

/// `scores/` folders to look in: working directory, next to the exe, and the
/// project root when running from `target/release`.
fn score_dirs() -> Vec<PathBuf> {
    if let Ok(home) = crate::portable::Home::current() {
        if home.portable() {
            return vec![home.assets("scores")];
        }
    }
    let mut dirs = vec![PathBuf::from("scores")];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(d) = exe.parent() {
            dirs.push(d.join("scores"));
            dirs.push(d.join("../../scores"));
        }
    }
    dirs
}

/// The first `scores/` folder that exists.
pub fn scores_dir() -> Option<PathBuf> {
    score_dirs().into_iter().find(|d| d.is_dir()).map(|d| d.canonicalize().unwrap_or(d))
}

fn is_score(p: &Path) -> bool {
    p.extension()
        .and_then(|x| x.to_str())
        .is_some_and(|x| SCORE_EXTS.contains(&x.to_ascii_lowercase().as_str()))
}

/// Score files in the `scores/` folders, sorted, without duplicates.
pub fn score_files() -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = Vec::new();
    for d in score_dirs() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            let canon = p.canonicalize().unwrap_or(p.clone());
            if is_score(&p) && !files.contains(&canon) {
                files.push(canon);
            }
        }
    }
    files.sort();
    files
}

pub fn file_label(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string())
}

/// Native "open file" dialog for MusicXML, starting in `scores/` (or in the
/// folder of the last file opened). Blocks until the user picks or cancels.
pub fn pick_score_file(title: &str, last: Option<&Path>) -> Option<PathBuf> {
    let mut dlg = rfd::FileDialog::new()
        .set_title(title)
        .add_filter("MusicXML (.musicxml .mxl .xml)", &SCORE_EXTS)
        .add_filter("*", &["*"]);
    let start = last.and_then(|p| p.parent()).map(Path::to_path_buf).or_else(scores_dir);
    if let Some(d) = start {
        dlg = dlg.set_directory(d);
    }
    dlg.pick_file()
}

/// "m:ss"
pub fn clock(t: f64) -> String {
    let s = t.max(0.0).floor() as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// What the user did on the bar this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PlayBarAction {
    Open,
    TogglePlay,
    Stop,
    /// Jump to this many seconds into the performance.
    Seek(f64),
    /// Tempo change in percent.
    Tempo(i32),
}

/// What the bar shows.
pub struct PlayBarView<'a> {
    pub loaded: bool,
    pub playing: bool,
    /// Seconds into the performance, and its length.
    pub pos: f64,
    pub dur: f64,
    pub tempo_pct: i32,
    /// Title / measure / notes, or a message.
    pub info: &'a str,
    pub info_color: Color,
    pub open_label: &'a str,
    pub accent: Color,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Part {
    Open,
    Play,
    Stop,
    Track,
    Slower,
    Faster,
}

struct Layout {
    open: Rect,
    play: Rect,
    stop: Rect,
    track: Rect,
    time_x: f32,
    slower: Rect,
    tempo_x: f32,
    faster: Rect,
}

/// Height of the bar in pixels.
pub const PLAYBAR_H: f32 = 46.0;
const BTN: f32 = 34.0;
const TIME_W: f32 = 96.0;
const TEMPO_W: f32 = 52.0;
const SMALL: f32 = 24.0;

#[derive(Default)]
pub struct PlayBar {
    /// Part the mouse went down on (buttons fire on release over the same part).
    pressed: Option<Part>,
    /// Seek preview while dragging on the track.
    drag: Option<f64>,
}

impl PlayBar {
    pub fn new() -> Self {
        Self::default()
    }

    fn layout(rect: Rect, open_w: f32) -> Layout {
        let pad = 6.0;
        let by = rect.y + (rect.h - BTN) / 2.0;
        let open = Rect::new(rect.x + pad, by, open_w + 20.0, BTN);
        let play = Rect::new(open.right() + 8.0, by, BTN, BTN);
        let stop = Rect::new(play.right() + 4.0, by, BTN, BTN);
        let sy = rect.y + (rect.h - SMALL) / 2.0;
        let faster = Rect::new(rect.right() - pad - SMALL, sy, SMALL, SMALL);
        let tempo_x = faster.x - TEMPO_W;
        let slower = Rect::new(tempo_x - SMALL, sy, SMALL, SMALL);
        let time_x = stop.right() + 12.0;
        let tx = time_x + TIME_W;
        let track = Rect::new(tx, rect.y + 4.0, (slower.x - 14.0 - tx).max(40.0), rect.h - 8.0);
        Layout { open, play, stop, track, time_x, slower, tempo_x, faster }
    }

    fn part_at(l: &Layout, p: Vec2) -> Option<Part> {
        [
            (l.open, Part::Open),
            (l.play, Part::Play),
            (l.stop, Part::Stop),
            (l.track, Part::Track),
            (l.slower, Part::Slower),
            (l.faster, Part::Faster),
        ]
        .into_iter()
        .find(|(r, _)| r.contains(p))
        .map(|(_, part)| part)
    }

    /// Where the slider line sits inside the track.
    fn line(track: Rect) -> (f32, f32, f32) {
        (track.x + 6.0, track.right() - 6.0, track.bottom() - 9.0)
    }

    fn seek_t(track: Rect, x: f32, dur: f64) -> f64 {
        let (x0, x1, _) = Self::line(track);
        ((x - x0) / (x1 - x0)).clamp(0.0, 1.0) as f64 * dur
    }

    /// Whether the mouse is on the bar or busy with it (the app should then
    /// ignore the mouse for playing).
    pub fn wants_mouse(&self, rect: Rect) -> bool {
        self.pressed.is_some() || rect.contains(mouse_position().into())
    }

    /// Position to show: the drag preview while seeking.
    pub fn shown_pos(&self, pos: f64) -> f64 {
        self.drag.unwrap_or(pos)
    }

    pub fn update(&mut self, rect: Rect, view: &PlayBarView, measure: &dyn Fn(&str, u16) -> f32) -> Option<PlayBarAction> {
        let l = Self::layout(rect, measure(view.open_label, 17));
        let m: Vec2 = mouse_position().into();
        if is_mouse_button_pressed(MouseButton::Left) {
            self.pressed = Self::part_at(&l, m);
            if self.pressed == Some(Part::Track) && view.loaded {
                self.drag = Some(Self::seek_t(l.track, m.x, view.dur));
            }
        }
        if self.drag.is_some() && is_mouse_button_down(MouseButton::Left) {
            self.drag = Some(Self::seek_t(l.track, m.x, view.dur));
        }
        if !is_mouse_button_released(MouseButton::Left) {
            return None;
        }
        let pressed = self.pressed.take();
        if let Some(t) = self.drag.take() {
            return Some(PlayBarAction::Seek(t));
        }
        if pressed.is_none() || pressed != Self::part_at(&l, m) {
            return None;
        }
        match pressed? {
            Part::Open => Some(PlayBarAction::Open),
            Part::Play => Some(PlayBarAction::TogglePlay),
            Part::Stop => Some(PlayBarAction::Stop),
            Part::Slower => Some(PlayBarAction::Tempo(-5)),
            Part::Faster => Some(PlayBarAction::Tempo(5)),
            Part::Track => None,
        }
    }

    pub fn draw(
        &self,
        rect: Rect,
        view: &PlayBarView,
        text: &dyn Fn(&str, f32, f32, f32, Color) -> f32,
        measure: &dyn Fn(&str, u16) -> f32,
    ) {
        let l = Self::layout(rect, measure(view.open_label, 17));
        let m: Vec2 = mouse_position().into();
        draw_rectangle(rect.x, rect.y, rect.w, rect.h, Color::from_rgba(18, 16, 14, 240));
        draw_line(rect.x, rect.y, rect.right(), rect.y, 1.0, Color::from_rgba(255, 255, 255, 30));
        let dim = Color::from_rgba(120, 112, 104, 255);
        let button = |r: Rect, part: Part, enabled: bool| {
            let hot = enabled && r.contains(m);
            let down = hot && self.pressed == Some(part);
            let fill = if down {
                Color::from_rgba(90, 80, 70, 255)
            } else if hot {
                Color::from_rgba(66, 60, 54, 255)
            } else {
                Color::from_rgba(44, 40, 37, 255)
            };
            draw_rectangle(r.x, r.y, r.w, r.h, fill);
            draw_rectangle_lines(r.x, r.y, r.w, r.h, 1.0, Color::from_rgba(255, 255, 255, if hot { 70 } else { 35 }));
            if enabled { WHITE } else { dim }
        };

        // open
        let c = button(l.open, Part::Open, true);
        text(view.open_label, l.open.x + 10.0, l.open.y + 23.0, 17.0, c);

        // play / pause
        let c = button(l.play, Part::Play, view.loaded);
        let c = if view.loaded && view.playing { view.accent } else { c };
        let (cx, cy) = (l.play.x + l.play.w / 2.0, l.play.y + l.play.h / 2.0);
        if view.playing {
            draw_rectangle(cx - 7.0, cy - 8.0, 5.0, 16.0, c);
            draw_rectangle(cx + 2.0, cy - 8.0, 5.0, 16.0, c);
        } else {
            draw_triangle(vec2(cx - 6.0, cy - 9.0), vec2(cx - 6.0, cy + 9.0), vec2(cx + 9.0, cy), c);
        }
        // stop
        let c = button(l.stop, Part::Stop, view.loaded);
        let (cx, cy) = (l.stop.x + l.stop.w / 2.0, l.stop.y + l.stop.h / 2.0);
        draw_rectangle(cx - 7.0, cy - 7.0, 14.0, 14.0, c);

        // time
        let pos = self.shown_pos(view.pos).clamp(0.0, view.dur.max(0.0));
        let time = if view.loaded { format!("{} / {}", clock(pos), clock(view.dur)) } else { "-:-- / -:--".to_owned() };
        text(&time, l.time_x, rect.y + 29.0, 17.0, if view.loaded { WHITE } else { dim });

        // info line and progress
        let (x0, x1, ly) = Self::line(l.track);
        let iw = l.track.w - 12.0;
        let mut info = view.info.to_owned();
        while !info.is_empty() && measure(&info, 15) > iw {
            info.pop();
        }
        text(&info, x0, rect.y + 19.0, 15.0, view.info_color);
        let hot = view.loaded && (l.track.contains(m) || self.drag.is_some());
        draw_rectangle(x0, ly - 2.0, x1 - x0, 4.0, Color::from_rgba(70, 64, 58, 255));
        if view.loaded && view.dur > 0.0 {
            let fx = x0 + (x1 - x0) * (pos / view.dur) as f32;
            draw_rectangle(x0, ly - 2.0, fx - x0, 4.0, view.accent);
            draw_circle(fx, ly, if hot { 7.0 } else { 5.0 }, if hot { WHITE } else { view.accent });
        }

        // tempo
        let c = button(l.slower, Part::Slower, view.loaded);
        let (cx, cy) = (l.slower.x + SMALL / 2.0, l.slower.y + SMALL / 2.0);
        draw_line(cx - 6.0, cy, cx + 6.0, cy, 2.0, c);
        let c = button(l.faster, Part::Faster, view.loaded);
        let (cx, cy) = (l.faster.x + SMALL / 2.0, l.faster.y + SMALL / 2.0);
        draw_line(cx - 6.0, cy, cx + 6.0, cy, 2.0, c);
        draw_line(cx, cy - 6.0, cx, cy + 6.0, 2.0, c);
        let pct = format!("{}%", view.tempo_pct);
        let pw = measure(&pct, 16);
        text(&pct, l.tempo_x + (TEMPO_W - pw) / 2.0, rect.y + 28.0, 16.0, if view.loaded { WHITE } else { dim });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_formats_minutes() {
        assert_eq!(clock(0.0), "0:00");
        assert_eq!(clock(65.7), "1:05");
        assert_eq!(clock(-3.0), "0:00");
    }

    #[test]
    fn layout_fits_and_seeks() {
        let r = Rect::new(0.0, 100.0, 900.0, PLAYBAR_H);
        let l = PlayBar::layout(r, 70.0);
        let parts = [l.open, l.play, l.stop, l.track, l.slower, l.faster];
        for w in parts.windows(2) {
            assert!(w[0].right() <= w[1].x, "{:?} overlaps {:?}", w[0], w[1]);
        }
        assert!(l.faster.right() <= r.right() && l.track.w > 300.0);
        let (x0, x1, _) = PlayBar::line(l.track);
        assert_eq!(PlayBar::seek_t(l.track, x0 - 50.0, 80.0), 0.0);
        assert_eq!(PlayBar::seek_t(l.track, x1 + 50.0, 80.0), 80.0);
        assert!((PlayBar::seek_t(l.track, (x0 + x1) / 2.0, 80.0) - 40.0).abs() < 1e-3);
        assert_eq!(PlayBar::part_at(&l, vec2(l.play.x + 3.0, l.play.y + 3.0)), Some(Part::Play));
    }

    #[test]
    fn bundled_scores_are_found() {
        let files = score_files();
        assert!(files.iter().any(|p| file_label(p) == "mountain_king.musicxml"), "{files:?}");
        assert!(scores_dir().is_some());
    }
}
