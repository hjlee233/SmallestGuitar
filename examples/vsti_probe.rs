//! Load every VST3 instrument found, play it a few notes the way the guitar
//! does (note on, note off, a chord) and report what came out.
//!
//! cargo run --release --example vsti_probe [-- name filter] [--state]
//!
//! `--state` also prints the instrument's saved state (to see what it keeps).
//! `--sfz file.sfz` loads an SFZ into sfizz (its state holds the file), and
//! `--wav out.wav` then plays the guitar engine itself through the
//! instrument - strums, a chord change, palm mutes, a melody - into a WAV.
//! `--cfg source_guitar.cfg` writes the instrument (with that SFZ) as the
//! guitar's saved sound source, to put next to the app.

use std::sync::Arc;

use smallest_guitar::guitar::board::{DeviceState, Kind, MAX_KNOBS, Params};
use smallest_guitar::guitar::engine::{Event, GuitarEngine, GuitarShared, STRINGS};
use smallest_guitar::guitar::plugdev::{PluginDev, PluginState};
use smallest_guitar::guitar::source::source_line;
use smallest_guitar::vsthost::{Plugin, PluginInfo, default_dirs, scan};

const SR: f64 = 48000.0;

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

fn show(bytes: &[u8]) -> String {
    let text: String = bytes.iter().take(600).map(|&b| if (32..127).contains(&b) { b as char } else { '.' }).collect();
    let hex: Vec<String> = bytes.iter().take(160).map(|b| format!("{b:02x}")).collect();
    format!("{} bytes: {text}\n      hex {}", bytes.len(), hex.join(" "))
}

/// sfizz's state with `sfz` as its file: version (u64), then the file as a
/// length-prefixed (i32, with the terminator) string, then the rest as it was.
fn sfizz_state(state: &[u8], sfz: &str) -> Option<Vec<u8>> {
    let len = i32::from_le_bytes(state.get(8..12)?.try_into().ok()?) as usize;
    let rest = state.get(12 + len..)?;
    let mut out = state[..8].to_vec();
    out.extend(((sfz.len() + 1) as i32).to_le_bytes());
    out.extend(sfz.as_bytes());
    out.push(0);
    out.extend(rest);
    Some(out)
}

/// Strum (down, low string first) the chord whose frets are `frets` (None = muted).
fn strum(shared: &GuitarShared, frets: [Option<u8>; STRINGS], amp: f32) {
    for (i, f) in frets.iter().enumerate() {
        shared.dead[i].store(f.is_none(), std::sync::atomic::Ordering::Relaxed);
        shared.semis[i].set(f.unwrap_or(0) as f32);
    }
    for (k, i) in (0..STRINGS).filter(|&i| frets[i].is_some()).enumerate() {
        shared.send(Event::Pluck { string: i, amp, pos: 0.2, hardness: 0.85, delay: k as f32 * 0.012 });
    }
}

/// The guitar engine playing through `info` (with `comp` as its state) into a WAV.
fn render_engine(info: &PluginInfo, comp: Vec<u8>, wav: &str) -> Result<(), String> {
    let shared = Arc::new(GuitarShared::default());
    let st = PluginState { comp, ..PluginState::from_info(info) };
    let params = Params::new(&DeviceState::new(Kind::Plugin, true, &[]));
    let (dev, _) = PluginDev::new(&st, &[0.5; 6]);
    if let Some(e) = dev.error() {
        return Err(e);
    }
    let dev = Arc::new(dev);
    dev.service(SR as f32, &params); // activates it
    shared.set_source(Some(dev.clone()));
    // the reverb pedal and the rest of the default board stay as they are
    let mut engine = GuitarEngine::new(SR as f32);
    let mut out = Vec::new();
    let mut block = |shared: &GuitarShared, secs: f64, out: &mut Vec<f32>| {
        for _ in 0..(secs * SR / 480.0) as usize {
            let mut buf = vec![0.0f32; 960];
            engine.render(shared, &mut buf, 2);
            out.extend(buf);
            // in real time: sfizz streams its samples from disk, and faster
            // than that its notes stop where the preloaded part ends
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    };
    // let it load its samples
    block(&shared, 2.0, &mut Vec::new());
    let c = [None, Some(3), Some(2), Some(0), Some(1), Some(0)];
    let g = [Some(3), Some(2), Some(0), Some(0), Some(0), Some(3)];
    let am = [None, Some(0), Some(2), Some(2), Some(1), Some(0)];
    let em = [Some(0), Some(2), Some(2), Some(0), Some(0), Some(0)];
    for chord in [c, g, am, em] {
        strum(&shared, chord, 0.9);
        block(&shared, 1.0, &mut out);
        strum(&shared, chord, 0.6);
        block(&shared, 0.5, &mut out);
        strum(&shared, chord, 0.7);
        block(&shared, 0.5, &mut out);
    }
    // palm-muted eighths on the low E
    shared.palm.set(0.8);
    for i in 0..8 {
        shared.dead[0].store(false, std::sync::atomic::Ordering::Relaxed);
        shared.semis[0].set(0.0);
        shared.send(Event::Pluck { string: 0, amp: if i % 4 == 0 { 1.0 } else { 0.7 }, pos: 0.2, hardness: 1.0, delay: 0.0 });
        block(&shared, 0.25, &mut out);
    }
    shared.palm.set(0.0);
    // a little melody on the top string, then let the last note ring
    for f in [0u8, 3, 5, 7, 5, 3, 0] {
        shared.semis[5].set(f as f32);
        shared.send(Event::Pluck { string: 5, amp: 0.8, pos: 0.2, hardness: 0.9, delay: 0.0 });
        block(&shared, 0.3, &mut out);
    }
    block(&shared, 2.0, &mut out);
    let peak = out.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    println!("    engine render: {:.1} s, peak {peak:.3}, rms {:.4}, finite {}", out.len() as f64 / 2.0 / SR, rms(&out), out.iter().all(|v| v.is_finite()));
    smallest_guitar::wav::write_wav(wav, &out, 2, SR as u32).map_err(|e| e.to_string())?;
    println!("    wrote {wav}");
    // the engine goes first: it hands the processor back to the device
    drop(engine);
    shared.set_source(None);
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let state = args.iter().any(|a| a == "--state");
    let value = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    // a full path without Windows' \\?\ prefix
    let sfz = value("--sfz").map(|p| match std::fs::canonicalize(&p) {
        Ok(c) => {
            let c = c.to_string_lossy().into_owned();
            c.strip_prefix(r"\\?\").map(str::to_owned).unwrap_or(c)
        }
        Err(_) => p,
    });
    let wav = value("--wav");
    let cfg = value("--cfg");
    let mut skip = false;
    let mut filter = String::new();
    for a in &args {
        if skip {
            skip = false;
        } else if a == "--sfz" || a == "--wav" || a == "--cfg" {
            skip = true;
        } else if !a.starts_with("--") {
            filter = a.to_lowercase();
        }
    }
    let (found, failed) = scan(&default_dirs());
    for (p, e) in failed {
        println!("{}: {e}", p.display());
    }
    for info in found.iter().filter(|i| i.is_instrument() && i.name.to_lowercase().contains(&filter)) {
        println!("{} - {} [{}] ({})", info.name, info.vendor, info.sub, info.file_name());
        let mut p = match Plugin::load(info) {
            Ok(p) => p,
            Err(e) => {
                println!("    load failed: {e}");
                continue;
            }
        };
        println!("    instrument {}, in {} ch, out {} ch, {} params, editor: {}", p.instrument, p.in_ch, p.out_ch, p.params.len(), p.has_editor());
        if let Some(sfz) = &sfz {
            let (comp, _) = p.get_state();
            match sfizz_state(&comp, sfz) {
                Some(s) => {
                    p.set_state(&s, &[]);
                    println!("    gave it {sfz}");
                }
                None => println!("    can't put a file in this state"),
            }
        }
        if let Some(cfg) = &cfg {
            let (comp, ctrl) = p.get_state();
            let st = PluginState { comp, ctrl, ..PluginState::from_info(info) };
            match std::fs::write(cfg, source_line(&st, &[0.5; MAX_KNOBS]) + "
") {
                Ok(()) => println!("    wrote {cfg}"),
                Err(e) => println!("    {cfg}: {e}"),
            }
        }
        if state {
            let (comp, ctrl) = p.get_state();
            println!("    component state {}", show(&comp));
            println!("    controller state {}", show(&ctrl));
        }
        let mut proc = match p.activate(SR) {
            Ok(x) => x,
            Err(e) => {
                println!("    activate failed: {e}");
                continue;
            }
        };
        // half a second of silence, a note (E4) for 1 s, 1 s after, then a chord
        let blocks = |s: f64| (s * SR / 480.0) as usize;
        let mut out = Vec::new();
        let run = |proc: &mut smallest_guitar::vsthost::Processor, n: usize, out: &mut Vec<f32>| {
            for _ in 0..n {
                let (mut l, mut r) = (vec![0.0f32; 480], vec![0.0f32; 480]);
                proc.process(&mut l, &mut r);
                out.extend(l.iter().zip(&r).map(|(a, b)| 0.5 * (a + b)));
            }
        };
        run(&mut proc, blocks(0.5), &mut out);
        let quiet = rms(&out);
        proc.note(10, true, 64, 0.8);
        let start = out.len();
        run(&mut proc, blocks(1.0), &mut out);
        let held = rms(&out[start..]);
        proc.note(0, false, 64, 0.0);
        let start = out.len();
        run(&mut proc, blocks(1.0), &mut out);
        let after = rms(&out[start + 24000..]);
        for (k, n) in [48u8, 52, 55, 60, 64].iter().enumerate() {
            proc.note(k * 40, true, *n, 0.7);
        }
        let start = out.len();
        run(&mut proc, blocks(1.0), &mut out);
        let chord = rms(&out[start..]);
        let peak = out.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        println!(
            "    silence {quiet:.5}, note {held:.4}, after release {after:.5}, chord {chord:.4}, peak {peak:.3}, finite {}, process ok {}",
            out.iter().all(|v| v.is_finite()),
            !proc.failed
        );
        drop(proc);
        p.deactivate();
        if let Some(wav) = &wav {
            let (comp, _) = p.get_state();
            drop(p);
            if let Err(e) = render_engine(info, comp, wav) {
                println!("    engine render failed: {e}");
            }
            // one instrument is enough for a WAV
            break;
        }
        if cfg.is_some() {
            // the first one found is the source
            break;
        }
    }
    smallest_guitar::vsthost::shutdown();
}
