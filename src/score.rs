//! MusicXML reader: turns a (partwise) score into a flat list of timed notes
//! with the performance markings used for playback: slurs, ties, bowings,
//! dynamics, hairpins, articulations, fermatas, pizz./arco and tempo.
//!
//! Supports uncompressed `.musicxml`/`.xml` and compressed `.mxl` files.
//! Only one voice of one part is read (the guitar part if it can be found).

use std::io::Read;
use std::path::Path;

use roxmltree::{Document, Node, ParsingOptions};

/// MusicXML files (MuseScore, Finale, Sibelius...) carry a DOCTYPE.
fn parse_xml(text: &str) -> Result<Document<'_>, roxmltree::Error> {
    Document::parse_with_options(text, ParsingOptions { allow_dtd: true, ..Default::default() })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BowMark {
    Down,
    Up,
}

#[derive(Clone, Debug, Default)]
pub struct Note {
    /// Onset in quarter notes from the start of the piece.
    pub start: f64,
    /// Length in quarter notes.
    pub dur: f64,
    /// MIDI pitches, ascending. Empty = rest.
    pub pitches: Vec<i32>,
    pub slur_start: bool,
    pub slur_stop: bool,
    pub staccato: bool,
    pub accent: bool,
    pub tenuto: bool,
    pub fermata: bool,
    pub bow: Option<BowMark>,
    pub pizz: bool,
    /// Loudness 0 (ppp) .. 1 (fff) at the onset, hairpins included.
    pub dynamic: f32,
    /// 1-based measure number (as counted, not as printed).
    pub measure: usize,
    /// True when the note falls on the first beat of its measure.
    pub downbeat: bool,
    pub(crate) tie_start: bool,
    pub(crate) tie_stop: bool,
}

impl Note {
    pub fn is_rest(&self) -> bool {
        self.pitches.is_empty()
    }
}

#[derive(Clone, Debug)]
pub struct Score {
    pub title: String,
    pub part_name: String,
    pub notes: Vec<Note>,
    /// (position in quarters, quarter notes per minute)
    pub tempo: Vec<(f64, f64)>,
    /// Length of the piece in quarter notes.
    #[cfg_attr(not(test), allow(dead_code))]
    pub length: f64,
}

pub const DEFAULT_TEMPO: f64 = 120.0;

impl Score {
    /// Seconds at a position given in quarter notes, following the tempo map.
    pub fn seconds_at(&self, q: f64) -> f64 {
        let mut t = 0.0;
        let mut pos = 0.0;
        let mut bpm = self.tempo.first().filter(|(p, _)| *p <= 0.0).map_or(DEFAULT_TEMPO, |(_, b)| *b);
        for &(p, b) in &self.tempo {
            if p >= q {
                break;
            }
            if p > pos {
                t += (p - pos) * 60.0 / bpm;
                pos = p;
            }
            bpm = b;
        }
        t + (q - pos) * 60.0 / bpm
    }

    pub fn tempo_at(&self, q: f64) -> f64 {
        self.tempo.iter().rev().find(|(p, _)| *p <= q + 1e-9).map_or(DEFAULT_TEMPO, |(_, b)| *b)
    }
}

/// Load `.musicxml`, `.xml` or `.mxl`.
pub fn load(path: &Path) -> Result<Score, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    load_bytes(&bytes)
}

pub fn load_bytes(bytes: &[u8]) -> Result<Score, String> {
    if bytes.starts_with(b"PK") {
        parse(&unzip_mxl(bytes)?)
    } else {
        let text = String::from_utf8_lossy(bytes);
        parse(text.trim_start_matches('\u{feff}'))
    }
}

fn unzip_mxl(bytes: &[u8]) -> Result<String, String> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| format!("mxl: {e}"))?;
    let names: Vec<String> = zip.file_names().filter_map(|r| r.ok().map(|c| c.into_owned())).collect();
    let mut read = |name: &str| -> Option<String> {
        let mut f = zip.by_name(name).ok()?;
        let mut s = String::new();
        f.read_to_string(&mut s).ok()?;
        Some(s)
    };
    // META-INF/container.xml names the main score file
    let root = read("META-INF/container.xml").and_then(|c| {
        let doc = parse_xml(&c).ok()?;
        doc.descendants()
            .find(|n| n.has_tag_name("rootfile"))
            .and_then(|n| n.attribute("full-path"))
            .map(str::to_owned)
    });
    if let Some(r) = root {
        if let Some(s) = read(&r) {
            return Ok(s);
        }
    }
    let name = names
        .iter()
        .find(|n| (n.ends_with(".xml") || n.ends_with(".musicxml")) && !n.starts_with("META-INF"))
        .ok_or("mxl: no score inside")?;
    read(name).ok_or_else(|| "mxl: cannot read score".to_owned())
}

fn child<'a, 'i>(n: Node<'a, 'i>, tag: &str) -> Option<Node<'a, 'i>> {
    n.children().find(|c| c.has_tag_name(tag))
}

fn child_text<'a>(n: Node<'a, '_>, tag: &str) -> Option<&'a str> {
    child(n, tag).and_then(|c| c.text()).map(str::trim)
}

fn dynamic_level(tag: &str) -> Option<f32> {
    Some(match tag {
        "pppp" | "ppppp" | "pppppp" => 0.05,
        "ppp" => 0.1,
        "pp" => 0.2,
        "p" => 0.35,
        "mp" => 0.5,
        "mf" => 0.62,
        "f" | "sf" | "sfz" | "sffz" | "fz" | "rf" | "rfz" | "sfp" | "fp" | "sfpp" => 0.78,
        "ff" => 0.9,
        "fff" | "ffff" | "fffff" | "ffffff" => 1.0,
        _ => return None,
    })
}

/// Pick the guitar part (by name), else the first part.
fn pick_part<'a, 'i>(doc: &'a Document<'i>) -> Option<(Node<'a, 'i>, String)> {
    let root = doc.root_element();
    let names: Vec<(String, String)> = root
        .descendants()
        .filter(|n| n.has_tag_name("score-part"))
        .map(|n| {
            let id = n.attribute("id").unwrap_or("").to_owned();
            let name = child_text(n, "part-name").unwrap_or("").to_owned();
            (id, name)
        })
        .collect();
    let parts: Vec<Node> = root.children().filter(|n| n.has_tag_name("part")).collect();
    let is_guitar = |name: &str| {
        let l = name.to_lowercase();
        l.contains("guitar") || l.contains("gtr") || name.contains("기타")
    };
    let name_of = |p: &Node| {
        let id = p.attribute("id").unwrap_or("");
        names.iter().find(|(i, _)| i == id).map(|(_, n)| n.clone()).unwrap_or_default()
    };
    parts
        .iter()
        .find(|p| is_guitar(&name_of(p)))
        .or(parts.first())
        .map(|p| (*p, name_of(p)))
}

pub fn parse(xml: &str) -> Result<Score, String> {
    let doc = parse_xml(xml).map_err(|e| format!("XML: {e}"))?;
    let root = doc.root_element();
    if root.has_tag_name("score-timewise") {
        return Err("timewise MusicXML is not supported (export as partwise)".into());
    }
    if !root.has_tag_name("score-partwise") {
        return Err("not a MusicXML score".into());
    }
    let title = root
        .descendants()
        .find(|n| n.has_tag_name("work-title") || n.has_tag_name("movement-title"))
        .and_then(|n| n.text())
        .map(|s| s.trim().to_owned())
        .or_else(|| {
            root.descendants()
                .find(|n| n.has_tag_name("credit-words"))
                .and_then(|n| n.text())
                .map(|s| s.trim().to_owned())
        })
        .unwrap_or_else(|| "Untitled".into());
    let (part, part_name) = pick_part(&doc).ok_or("score has no parts")?;

    let mut divisions = 1.0f64;
    let mut cursor = 0.0f64; // quarters
    let mut tempo: Vec<(f64, f64)> = Vec::new();
    let mut notes: Vec<Note> = Vec::new();
    let mut dynamic = 0.62f32; // mf until told otherwise
    let mut dyn_marks: Vec<(f64, f32)> = Vec::new();
    let mut wedges: Vec<(f64, f64, bool)> = Vec::new(); // start, stop, crescendo
    let mut open_wedge: Option<(f64, bool)> = None;
    let mut pizz = false;
    let mut voice: Option<String> = None;

    for (mi, measure) in part.children().filter(|n| n.has_tag_name("measure")).enumerate() {
        let measure_start = cursor;
        let mut max_cursor = cursor;
        let mut last_start = cursor;
        for el in measure.children().filter(|n| n.is_element()) {
            match el.tag_name().name() {
                "attributes" => {
                    if let Some(d) = child_text(el, "divisions").and_then(|s| s.parse::<f64>().ok()) {
                        if d > 0.0 {
                            divisions = d;
                        }
                    }
                }
                "sound" => {
                    if let Some(t) = el.attribute("tempo").and_then(|s| s.parse::<f64>().ok()) {
                        tempo.push((cursor, t));
                    }
                }
                "direction" => {
                    for d in el.descendants() {
                        let name = d.tag_name().name();
                        if d.has_tag_name("dynamics") {
                            for lv in d.children().filter(|c| c.is_element()) {
                                if let Some(level) = dynamic_level(lv.tag_name().name()) {
                                    dynamic = level;
                                    dyn_marks.push((cursor, level));
                                }
                            }
                        } else if name == "wedge" {
                            match d.attribute("type") {
                                Some("crescendo") => open_wedge = Some((cursor, true)),
                                Some("diminuendo") => open_wedge = Some((cursor, false)),
                                Some("stop") => {
                                    if let Some((s, cresc)) = open_wedge.take() {
                                        wedges.push((s, cursor, cresc));
                                    }
                                }
                                _ => {}
                            }
                        } else if name == "words" {
                            let w = d.text().unwrap_or("").trim().to_lowercase();
                            if w.starts_with("pizz") {
                                pizz = true;
                            } else if w.starts_with("arco") {
                                pizz = false;
                            }
                        } else if name == "sound" {
                            if let Some(t) = d.attribute("tempo").and_then(|s| s.parse::<f64>().ok()) {
                                tempo.push((cursor, t));
                            }
                            match d.attribute("pizzicato") {
                                Some("yes") => pizz = true,
                                Some("no") => pizz = false,
                                _ => {}
                            }
                        } else if name == "metronome" {
                            let unit = child_text(d, "beat-unit").unwrap_or("quarter");
                            let dotted = child(d, "beat-unit-dot").is_some();
                            if let Some(pm) = child_text(d, "per-minute").and_then(|s| s.parse::<f64>().ok()) {
                                let mut q = match unit {
                                    "whole" => 4.0,
                                    "half" => 2.0,
                                    "eighth" => 0.5,
                                    "16th" => 0.25,
                                    _ => 1.0,
                                };
                                if dotted {
                                    q *= 1.5;
                                }
                                // an explicit <sound tempo> at the same spot wins
                                if !tempo.iter().any(|(p, _)| (*p - cursor).abs() < 1e-9) {
                                    tempo.push((cursor, pm * q));
                                }
                            }
                        }
                    }
                }
                "backup" => {
                    let d = child_text(el, "duration").and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0);
                    cursor -= d / divisions;
                }
                "forward" => {
                    let d = child_text(el, "duration").and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0);
                    cursor += d / divisions;
                    max_cursor = max_cursor.max(cursor);
                }
                "note" => {
                    if child(el, "grace").is_some() || child(el, "cue").is_some() {
                        continue;
                    }
                    let dur = child_text(el, "duration").and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0) / divisions;
                    let is_chord = child(el, "chord").is_some();
                    let v = child_text(el, "voice").unwrap_or("1").to_owned();
                    let start = if is_chord { last_start } else { cursor };
                    if !is_chord {
                        last_start = cursor;
                        cursor += dur;
                        max_cursor = max_cursor.max(cursor);
                    }
                    if voice.is_none() {
                        voice = Some(v.clone());
                    }
                    if voice.as_deref() != Some(v.as_str()) {
                        continue; // other voices are skipped (timing already handled)
                    }

                    let pitch = child(el, "pitch").and_then(|p| {
                        let step = child_text(p, "step")?;
                        let octave: i32 = child_text(p, "octave")?.parse().ok()?;
                        let alter: f32 = child_text(p, "alter").and_then(|s| s.parse().ok()).unwrap_or(0.0);
                        let base = match step {
                            "C" => 0,
                            "D" => 2,
                            "E" => 4,
                            "F" => 5,
                            "G" => 7,
                            "A" => 9,
                            "B" => 11,
                            _ => return None,
                        };
                        Some((octave + 1) * 12 + base + alter.round() as i32)
                    });

                    let mut n = Note {
                        start,
                        dur,
                        pitches: pitch.into_iter().collect(),
                        dynamic,
                        pizz,
                        measure: mi + 1,
                        downbeat: (start - measure_start).abs() < 1e-6,
                        ..Default::default()
                    };
                    for t in el.children().filter(|c| c.has_tag_name("tie")) {
                        match t.attribute("type") {
                            Some("start") => n.tie_start = true,
                            Some("stop") => n.tie_stop = true,
                            _ => {}
                        }
                    }
                    if let Some(nt) = child(el, "notations") {
                        for d in nt.descendants().filter(|d| d.is_element()) {
                            match d.tag_name().name() {
                                "slur" => match d.attribute("type") {
                                    Some("start") => n.slur_start = true,
                                    Some("stop") => n.slur_stop = true,
                                    _ => {}
                                },
                                "tied" => match d.attribute("type") {
                                    Some("start") => n.tie_start = true,
                                    Some("stop") => n.tie_stop = true,
                                    _ => {}
                                },
                                "staccato" | "staccatissimo" | "spiccato" => n.staccato = true,
                                "accent" | "strong-accent" => n.accent = true,
                                "tenuto" | "detached-legato" => n.tenuto = true,
                                "fermata" => n.fermata = true,
                                "up-bow" => n.bow = Some(BowMark::Up),
                                "down-bow" => n.bow = Some(BowMark::Down),
                                "pizzicato" | "snap-pizzicato" => n.pizz = true,
                                _ => {}
                            }
                        }
                    }

                    if is_chord {
                        if let Some(prev) = notes.last_mut() {
                            if (prev.start - start).abs() < 1e-9 && !prev.is_rest() {
                                prev.pitches.extend(n.pitches);
                                prev.pitches.sort_unstable();
                                prev.pitches.dedup();
                                prev.slur_start |= n.slur_start;
                                prev.slur_stop |= n.slur_stop;
                                prev.staccato |= n.staccato;
                                prev.accent |= n.accent;
                                prev.fermata |= n.fermata;
                                prev.bow = prev.bow.or(n.bow);
                                continue;
                            }
                        }
                    }
                    notes.push(n);
                }
                _ => {}
            }
        }
        cursor = max_cursor;
    }
    if let Some((s, cresc)) = open_wedge {
        wedges.push((s, cursor, cresc));
    }
    let length = cursor;

    notes.sort_by(|a, b| a.start.partial_cmp(&b.start).unwrap());
    let mut notes = merge_ties(notes);
    apply_wedges(&mut notes, &wedges, &dyn_marks);

    tempo.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    tempo.dedup_by(|b, a| (a.0 - b.0).abs() < 1e-9);

    if notes.iter().all(|n| n.is_rest()) {
        return Err("no notes found in the score".into());
    }
    Ok(Score { title, part_name, notes, tempo, length })
}

/// Join tied notes into one long note.
fn merge_ties(notes: Vec<Note>) -> Vec<Note> {
    let mut out: Vec<Note> = Vec::with_capacity(notes.len());
    for n in notes {
        if n.tie_stop {
            if let Some(prev) = out.iter_mut().rev().find(|p| !p.is_rest()) {
                let contiguous = (prev.start + prev.dur - n.start).abs() < 1e-6;
                if prev.tie_start && contiguous && prev.pitches == n.pitches {
                    prev.dur += n.dur;
                    prev.tie_start = n.tie_start;
                    prev.slur_stop |= n.slur_stop;
                    prev.fermata |= n.fermata;
                    continue;
                }
            }
        }
        out.push(n);
    }
    out
}

/// Interpolate loudness through hairpins towards the next dynamic mark
/// (or by a step of 0.15 when none follows).
fn apply_wedges(notes: &mut [Note], wedges: &[(f64, f64, bool)], marks: &[(f64, f32)]) {
    for &(s, e, cresc) in wedges {
        if e <= s {
            continue;
        }
        let from = notes.iter().rev().find(|n| n.start <= s + 1e-9).map_or(0.62, |n| n.dynamic);
        let target = marks
            .iter()
            .find(|(p, _)| *p >= e - 1e-9 && *p <= e + 4.0)
            .map(|(_, l)| *l)
            .unwrap_or(if cresc { from + 0.15 } else { from - 0.15 })
            .clamp(0.05, 1.0);
        for n in notes.iter_mut() {
            if n.start >= s && n.start < e {
                let u = ((n.start - s) / (e - s)) as f32;
                n.dynamic = from + (target - from) * u;
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub const SMALL: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<score-partwise version="3.1">
  <work><work-title>Test</work-title></work>
  <part-list><score-part id="P1"><part-name>Guitar</part-name></score-part></part-list>
  <part id="P1">
    <measure number="1">
      <attributes><divisions>2</divisions></attributes>
      <direction><direction-type><metronome><beat-unit>quarter</beat-unit><per-minute>90</per-minute></metronome></direction-type></direction>
      <direction><direction-type><dynamics><p/></dynamics></direction-type></direction>
      <note><pitch><step>A</step><octave>4</octave></pitch><duration>2</duration><voice>1</voice>
        <notations><slur type="start"/><technical><up-bow/></technical></notations></note>
      <note><pitch><step>B</step><octave>4</octave></pitch><duration>2</duration><voice>1</voice>
        <notations><slur type="stop"/></notations></note>
      <note><pitch><step>C</step><alter>1</alter><octave>5</octave></pitch><duration>2</duration><voice>1</voice>
        <tie type="start"/></note>
      <note><pitch><step>C</step><alter>1</alter><octave>5</octave></pitch><duration>2</duration><voice>1</voice>
        <tie type="stop"/></note>
    </measure>
    <measure number="2">
      <direction><direction-type><dynamics><f/></dynamics></direction-type></direction>
      <note><pitch><step>D</step><octave>4</octave></pitch><duration>8</duration><voice>1</voice></note>
      <note><chord/><pitch><step>A</step><octave>4</octave></pitch><duration>8</duration><voice>1</voice>
        <notations><fermata/></notations></note>
      <backup><duration>8</duration></backup>
      <note><pitch><step>G</step><octave>3</octave></pitch><duration>8</duration><voice>2</voice></note>
    </measure>
  </part>
</score-partwise>"#;

    #[test]
    fn parses_notes_ties_chords_and_markings() {
        let s = parse(SMALL).unwrap();
        assert_eq!(s.title, "Test");
        assert_eq!(s.notes.len(), 4, "{:?}", s.notes);
        let n = &s.notes;
        assert_eq!(n[0].pitches, vec![69]);
        assert!(n[0].slur_start && n[0].bow == Some(BowMark::Up));
        assert!(n[1].slur_stop);
        // C#5 tied: one note of two quarters
        assert_eq!(n[2].pitches, vec![73]);
        assert!((n[2].dur - 2.0).abs() < 1e-9);
        // chord D4+A4 with fermata, voice 2 ignored
        assert_eq!(n[3].pitches, vec![62, 69]);
        assert!(n[3].fermata && n[3].downbeat && n[3].measure == 2);
        assert!((n[0].dynamic - 0.35).abs() < 1e-6 && (n[3].dynamic - 0.78).abs() < 1e-6);
        assert!((s.tempo_at(0.0) - 90.0).abs() < 1e-9);
        assert!((s.seconds_at(4.0) - 4.0 * 60.0 / 90.0).abs() < 1e-9);
        assert!((s.length - 8.0).abs() < 1e-9);
    }

    #[test]
    fn accepts_doctype_header() {
        let xml = SMALL.replacen("<score-partwise", "<!DOCTYPE score-partwise PUBLIC \"-//Recordare//DTD MusicXML 4.0 Partwise//EN\" \"http://www.musicxml.org/dtds/partwise.dtd\">
<score-partwise", 1);
        assert!(parse(&xml).is_ok());
    }

    #[test]
    fn rejects_non_musicxml() {
        assert!(parse("<html/>").is_err());
    }
}
