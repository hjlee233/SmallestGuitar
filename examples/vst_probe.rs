//! Load every VST3 effect found (or the paths given), run a test signal
//! through it and report what happened.
//!
//! cargo run --release --example vst_probe [-- path.vst3 ...]

use std::path::PathBuf;

use smallest_guitar::vsthost::{Plugin, PluginInfo, default_dirs, scan};

const SR: f64 = 48000.0;

/// A decaying plucked-ish tone: a few harmonics of 110 Hz, then silence.
fn test_signal(n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| {
            let t = i as f32 / SR as f32;
            let env = if t < 1.0 { (-t * 3.0).exp() } else { 0.0 };
            let w = std::f32::consts::TAU * 110.0 * t;
            0.3 * env * (w.sin() + 0.5 * (2.0 * w).sin() + 0.25 * (3.0 * w).sin())
        })
        .collect()
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

fn probe(info: &PluginInfo) -> Result<(), String> {
    let mut p = Plugin::load(info)?;
    let usable = p.params.iter().filter(|q| q.usable()).count();
    println!("    {} params ({} usable), in {} ch, out {} ch, editor: {}", p.params.len(), usable, p.in_ch, p.out_ch, p.has_editor());
    let knobs = p.default_knobs(6);
    let names: Vec<String> = knobs
        .iter()
        .map(|id| {
            let q = p.param(*id).unwrap();
            let v = p.value(*id).unwrap_or(q.default);
            format!("{}={}", q.title, p.value_text(*id, v))
        })
        .collect();
    println!("    knobs: {}", names.join(", "));
    let mut proc = p.activate(SR)?;
    println!("    latency {} samples", p.latency);

    // 2 s, in odd-sized blocks like a sound card might give
    let dry = test_signal((2.0 * SR) as usize);
    let (mut l, mut r) = (dry.clone(), dry.clone());
    let mut at = 0;
    for (k, len) in [480usize, 512, 441, 1500, 64].iter().cycle().enumerate() {
        if at >= l.len() {
            break;
        }
        let end = (at + len).min(l.len());
        // turn the first knob up half way through
        if k == 40 {
            if let Some(id) = knobs.first() {
                proc.set_param(*id, 0.8);
            }
        }
        proc.process(&mut l[at..end], &mut r[at..end]);
        at = end;
    }
    let finite = l.iter().chain(&r).all(|v| v.is_finite());
    let peak = l.iter().chain(&r).fold(0.0f32, |m, v| m.max(v.abs()));
    let diff = rms(&l.iter().zip(&dry).map(|(a, b)| a - b).collect::<Vec<_>>());
    let half = l.len() / 2;
    println!(
        "    in rms {:.4} -> out L {:.4} R {:.4} (tail {:.5}), peak {:.3}, changed by {:.4}, finite {}, process ok {}",
        rms(&dry),
        rms(&l),
        rms(&r),
        rms(&l[half..]),
        peak,
        diff,
        finite,
        !proc.failed
    );

    // state round trip
    let (c, e) = p.get_state();
    p.set_state(&c, &e);
    let (c2, _) = p.get_state();
    println!("    state {} + {} bytes, round trip {}", c.len(), e.len(), if c == c2 { "same" } else { "differs" });
    drop(proc);
    p.deactivate();
    if !finite {
        return Err("non-finite output".into());
    }
    Ok(())
}

fn main() {
    let args: Vec<PathBuf> = std::env::args().skip(1).map(PathBuf::from).collect();
    let (found, failed) = if args.is_empty() {
        let dirs = default_dirs();
        println!("searching {:?}", dirs);
        scan(&dirs)
    } else {
        let mut found = Vec::new();
        let mut failed = Vec::new();
        for a in &args {
            match smallest_guitar::vsthost::scan_path(a) {
                Ok(l) => found.extend(l),
                Err(e) => failed.push((a.clone(), e)),
            }
        }
        (found, failed)
    };
    for (p, e) in &failed {
        println!("FAILED to load {}: {e}", p.display());
    }
    // instruments have their own probe (vsti_probe)
    let found: Vec<_> = found.into_iter().filter(|i| !i.is_instrument()).collect();
    let mut bad = 0;
    for info in &found {
        println!("{} - {} [{}] ({})", info.name, info.vendor, info.sub, info.file_name());
        if let Err(e) = probe(info) {
            println!("    ERROR: {e}");
            bad += 1;
        }
    }
    println!("{} effects, {} failed to run, {} modules failed to load", found.len(), bad, failed.len());
    smallest_guitar::vsthost::shutdown();
}
