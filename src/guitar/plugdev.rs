//! A VST3 effect as a device on the pedalboard.
//!
//! [`PluginDev`] owns the plugin instance (UI thread) and lends its
//! [`Processor`] to the audio thread. Up to six plugin parameters sit on the
//! device's knobs; their values live in the device's ordinary knob atomics,
//! so the strip, the editor, presets and the audio thread treat a plugin
//! like any other pedal. [`PluginDev::service`] runs once per UI frame:
//! it activates the plugin once the sample rate is known, passes knob turns
//! to the plugin's controller (so its own editor follows) and edits made in
//! that editor back to the knobs.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use vst3::Steinberg::Vst::RestartFlags_::{kParamTitlesChanged, kParamValuesChanged, kReloadComponent};

use super::board::{MAX_KNOBS, Params};
use crate::vsthost::{ParamInfo, Plugin, PluginInfo, Processor, cid_from_hex, cid_hex, default_dirs};

/// What a saved board keeps of a plugin device.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PluginState {
    /// The `.vst3` bundle (or file).
    pub path: String,
    /// Class id, 32 hex digits.
    pub cid: String,
    pub name: String,
    pub vendor: String,
    /// Parameter ids on the knobs, in knob order.
    pub map: Vec<u32>,
    /// Knob labels (shown even when the plugin can't be loaded).
    pub labels: Vec<String>,
    /// The plugin's own state: component and controller chunks.
    pub comp: Vec<u8>,
    pub ctrl: Vec<u8>,
}

impl PluginState {
    pub fn from_info(info: &PluginInfo) -> Self {
        Self { path: info.path.to_string_lossy().into_owned(), cid: cid_hex(&info.cid), name: info.name.clone(), vendor: info.vendor.clone(), ..Default::default() }
    }

    /// Same plugin, same knobs (the chunks are compared elsewhere, if at all).
    pub fn same_setup(&self, o: &PluginState) -> bool {
        self.cid == o.cid && self.map == o.map && same_file(&self.path, &o.path)
    }

    fn info(&self) -> Option<PluginInfo> {
        Some(PluginInfo { path: self.path.clone().into(), cid: cid_from_hex(&self.cid)?, name: self.name.clone(), vendor: self.vendor.clone(), sub: String::new() })
    }
}

fn same_file(a: &str, b: &str) -> bool {
    a == b || std::path::Path::new(a).file_name() == std::path::Path::new(b).file_name()
}

/// Where the plugin is now: the saved path, or a bundle of the same name in
/// the plugin folders (a board moved to another machine or folder).
fn locate(st: &PluginState) -> Option<PluginInfo> {
    let mut info = st.info()?;
    if let Ok(home) = crate::portable::Home::current() {
        if let Some(local) = home.relocated(&st.path) {
            info.path = local;
        }
    }
    if info.path.exists() {
        return Some(info);
    }
    let name = info.path.file_name()?.to_owned();
    for d in default_dirs() {
        let p = d.join(&name);
        if p.exists() {
            info.path = p;
            return Some(info);
        }
    }
    Some(info)
}

pub struct PluginDev {
    saved: PluginState,
    plugin: Mutex<Option<Plugin>>,
    error: Mutex<Option<String>>,
    map: [AtomicU32; MAX_KNOBS],
    map_len: AtomicUsize,
    labels: Mutex<Vec<String>>,
    /// The processor while it waits for the audio thread (and when it's back).
    proc: Mutex<Option<Box<Processor>>>,
    /// The audio thread holds the processor.
    taken: AtomicBool,
    tried: AtomicBool,
    /// Knob values last told to the controller.
    pushed: Mutex<[f32; MAX_KNOBS]>,
    /// The plugin's editor window is open.
    pub editor_open: AtomicBool,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl PluginDev {
    /// Load the plugin of `st`. Returns the device and the knob values to
    /// start with (`knobs` for a saved device, the plugin's own for a new one).
    pub fn new(st: &PluginState, knobs: &[f32; MAX_KNOBS]) -> (Self, [f32; MAX_KNOBS]) {
        let loaded = locate(st).ok_or_else(|| "bad class id".to_owned()).and_then(|info| Plugin::load(&info));
        let mut start = *knobs;
        let (plugin, error, map, labels) = match loaded {
            Ok(p) => {
                p.set_state(&st.comp, &st.ctrl);
                let fresh = st.map.is_empty();
                let mut map: Vec<u32> = st.map.iter().copied().filter(|id| p.param(*id).is_some()).take(MAX_KNOBS).collect();
                if fresh {
                    map = p.default_knobs(MAX_KNOBS);
                }
                if fresh || map.len() != st.map.len() {
                    for (k, id) in map.iter().enumerate() {
                        start[k] = p.value(*id).unwrap_or(0.5) as f32;
                    }
                }
                let labels = map.iter().map(|id| p.param(*id).map_or_else(String::new, label)).collect();
                (Some(p), None, map, labels)
            }
            Err(e) => (None, Some(e), st.map.iter().copied().take(MAX_KNOBS).collect(), st.labels.clone()),
        };
        let dev = Self {
            saved: st.clone(),
            plugin: Mutex::new(plugin),
            error: Mutex::new(error),
            map: std::array::from_fn(|k| AtomicU32::new(map.get(k).copied().unwrap_or(0))),
            map_len: AtomicUsize::new(map.len()),
            labels: Mutex::new(labels),
            proc: Mutex::new(None),
            taken: AtomicBool::new(false),
            tried: AtomicBool::new(false),
            pushed: Mutex::new([f32::NAN; MAX_KNOBS]),
            editor_open: AtomicBool::new(false),
        };
        (dev, start)
    }

    pub fn name(&self) -> &str {
        &self.saved.name
    }

    pub fn vendor(&self) -> &str {
        &self.saved.vendor
    }

    /// The plugin's class id.
    pub fn cid(&self) -> Option<[u8; 16]> {
        cid_from_hex(&self.saved.cid)
    }

    /// Why the plugin isn't running, if it isn't.
    pub fn error(&self) -> Option<String> {
        lock(&self.error).clone()
    }

    pub fn loaded(&self) -> bool {
        lock(&self.plugin).is_some()
    }

    pub fn knob_count(&self) -> usize {
        self.map_len.load(Ordering::Relaxed).min(MAX_KNOBS)
    }

    pub fn map(&self) -> Vec<u32> {
        (0..self.knob_count()).map(|k| self.map[k].load(Ordering::Relaxed)).collect()
    }

    pub fn knob_label(&self, k: usize) -> String {
        lock(&self.labels).get(k).cloned().unwrap_or_default()
    }

    /// The knob's value as the plugin prints it.
    pub fn readout(&self, k: usize, v: f32) -> String {
        let id = self.map[k.min(MAX_KNOBS - 1)].load(Ordering::Relaxed);
        match lock(&self.plugin).as_ref() {
            Some(p) => p.value_text(id, v as f64),
            None => format!("{:.0}%", v * 100.0),
        }
    }

    /// The parameters' defaults for the knobs.
    pub fn defaults(&self) -> [f32; MAX_KNOBS] {
        let mut d = [0.5; MAX_KNOBS];
        if let Some(p) = lock(&self.plugin).as_ref() {
            for (k, id) in self.map().iter().enumerate() {
                d[k] = p.param(*id).map_or(0.5, |q| q.default as f32);
            }
        }
        d
    }

    /// Every parameter, for the knob-assignment list.
    pub fn params(&self) -> Vec<ParamInfo> {
        lock(&self.plugin).as_ref().map(|p| p.params.clone()).unwrap_or_default()
    }

    pub fn param_text(&self, id: u32) -> String {
        match lock(&self.plugin).as_ref() {
            Some(p) => p.value_text(id, p.value(id).unwrap_or(0.0)),
            None => String::new(),
        }
    }

    /// Put parameter `id` on knob `k` (`k == knob_count()` adds a knob);
    /// None takes knob `k` away.
    pub fn assign(&self, k: usize, id: Option<u32>, params: &Params) {
        let plug = lock(&self.plugin);
        let Some(p) = plug.as_ref() else { return };
        let mut map = self.map();
        let mut pushed = lock(&self.pushed);
        let mut vals: Vec<f32> = (0..map.len()).map(|j| params.knob(j)).collect();
        let mut pv: Vec<f32> = (0..map.len()).map(|j| pushed[j]).collect();
        match id {
            Some(id) => {
                let v = p.value(id).unwrap_or(0.5) as f32;
                if let Some(j) = map.iter().position(|&m| m == id) {
                    // already on a knob: move it there
                    map.remove(j);
                    vals.remove(j);
                    pv.remove(j);
                }
                let k = k.min(map.len());
                if k < map.len() {
                    map[k] = id;
                    vals[k] = v;
                    pv[k] = v;
                } else if map.len() < MAX_KNOBS {
                    map.push(id);
                    vals.push(v);
                    pv.push(v);
                }
            }
            None if k < map.len() => {
                map.remove(k);
                vals.remove(k);
                pv.remove(k);
            }
            None => return,
        }
        for (j, id) in map.iter().enumerate() {
            self.map[j].store(*id, Ordering::Relaxed);
            params.set_knob(j, vals[j]);
            pushed[j] = pv[j];
        }
        self.map_len.store(map.len(), Ordering::Relaxed);
        *lock(&self.labels) = map.iter().map(|id| p.param(*id).map_or_else(String::new, label)).collect();
    }

    /// The settings to save: identity, knobs, and the plugin's own state.
    pub fn state(&self) -> PluginState {
        let mut st = self.saved.clone();
        st.map = self.map();
        st.labels = lock(&self.labels).clone();
        if let Some(p) = lock(&self.plugin).as_ref() {
            (st.comp, st.ctrl) = p.get_state();
        }
        st
    }

    /// Identity and knobs only (cheap: for "is the board modified").
    pub fn setup(&self) -> PluginState {
        PluginState { map: self.map(), comp: Vec::new(), ctrl: Vec::new(), labels: Vec::new(), ..self.saved.clone() }
    }

    /// Once per UI frame. True when the plugin's editor changed something
    /// (the board should be saved).
    pub fn service(&self, sr: f32, params: &Params) -> bool {
        let mut plug = lock(&self.plugin);
        let Some(p) = plug.as_mut() else { return false };
        if !self.tried.load(Ordering::Relaxed) && sr > 0.0 {
            self.tried.store(true, Ordering::Relaxed);
            match p.activate(sr as f64) {
                Ok(proc) => *lock(&self.proc) = Some(proc),
                Err(e) => *lock(&self.error) = Some(e),
            }
        }
        let mut changed = false;
        let mut pushed = lock(&self.pushed);
        let map = self.map();
        let flags = p.edits.restart.swap(0, Ordering::AcqRel) as u32;
        if flags & (kParamTitlesChanged | kParamValuesChanged | kReloadComponent) as u32 != 0 {
            p.refresh_params();
            for (k, id) in map.iter().enumerate() {
                if let Some(v) = p.value(*id) {
                    params.set_knob(k, v as f32);
                    pushed[k] = v as f32;
                }
            }
            *lock(&self.labels) = map.iter().map(|id| p.param(*id).map_or_else(String::new, label)).collect();
            changed = true;
        }
        for (id, v) in p.edits.take_ui() {
            changed = true;
            if let Some(k) = map.iter().position(|&m| m == id) {
                params.set_knob(k, v as f32);
                pushed[k] = v as f32;
            }
        }
        for (k, id) in map.iter().enumerate() {
            let v = params.knob(k);
            if !(v - pushed[k]).abs().le(&1e-6) {
                p.set_value(*id, v as f64);
                pushed[k] = v;
            }
        }
        changed
    }

    /// Run `f` with the plugin (UI thread), e.g. to open its editor.
    pub fn with_plugin<R>(&self, f: impl FnOnce(&Plugin) -> R) -> Option<R> {
        lock(&self.plugin).as_ref().map(f)
    }

    // ---- audio thread ----

    /// The processor, if it is ready and not taken.
    pub(crate) fn take_proc(&self) -> Option<Box<Processor>> {
        let p = self.proc.try_lock().ok()?.take()?;
        self.taken.store(true, Ordering::Release);
        Some(p)
    }

    pub(crate) fn give_back(&self, p: Box<Processor>) {
        *lock(&self.proc) = Some(p);
        self.taken.store(false, Ordering::Release);
    }

    pub(crate) fn map_id(&self, k: usize) -> u32 {
        self.map[k].load(Ordering::Relaxed)
    }

    /// Safe to tear down: the audio thread is done with it and no editor is open.
    pub fn idle(&self) -> bool {
        !self.taken.load(Ordering::Acquire) && !self.editor_open.load(Ordering::Relaxed)
    }
}

impl Drop for PluginDev {
    fn drop(&mut self) {
        if self.taken.load(Ordering::Acquire) {
            // the audio thread still runs it: leaking beats a crash
            if let Some(p) = lock(&self.plugin).take() {
                std::mem::forget(p);
            }
            return;
        }
        drop(lock(&self.proc).take());
        drop(lock(&self.plugin).take());
    }
}

// ---------------------------------------------------------------------------
// the plugins the browser offers
// ---------------------------------------------------------------------------

static KNOWN: Mutex<Option<Vec<PluginInfo>>> = Mutex::new(None);

fn sort(list: &mut [PluginInfo]) {
    list.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
}

fn known_all() -> Vec<PluginInfo> {
    let mut k = lock(&KNOWN);
    if k.is_none() {
        let mut found = crate::vsthost::scan(&default_dirs()).0;
        sort(&mut found);
        *k = Some(found);
    }
    k.clone().unwrap_or_default()
}

fn effects(list: Vec<PluginInfo>) -> Vec<PluginInfo> {
    list.into_iter().filter(|p| !p.is_instrument()).collect()
}

fn instruments(list: Vec<PluginInfo>) -> Vec<PluginInfo> {
    list.into_iter().filter(PluginInfo::is_instrument).collect()
}

/// The effects in the plugin folders (searched the first time).
pub fn known_plugins() -> Vec<PluginInfo> {
    effects(known_all())
}

/// The instruments in the plugin folders (searched the first time).
pub fn known_instruments() -> Vec<PluginInfo> {
    instruments(known_all())
}

/// Search the folders again (new plugins put there while running); the effects.
pub fn rescan_plugins() -> Vec<PluginInfo> {
    let extra: Vec<PluginInfo> = lock(&KNOWN).take().unwrap_or_default();
    let mut found = crate::vsthost::scan(&default_dirs()).0;
    // keep the ones opened by hand from elsewhere
    for e in extra {
        if !found.iter().any(|f| f.cid == e.cid) && e.path.exists() {
            found.push(e);
        }
    }
    sort(&mut found);
    *lock(&KNOWN) = Some(found.clone());
    effects(found)
}

/// Add what one `.vst3` file or bundle holds to the lists: (its effects,
/// its instruments).
pub fn add_known_plugin(path: &std::path::Path) -> Result<(Vec<PluginInfo>, Vec<PluginInfo>), String> {
    let found = crate::vsthost::scan_path(path)?;
    if found.is_empty() {
        return Err(format!("{}: no audio effects or instruments in it", path.display()));
    }
    let mut list = known_all();
    for f in &found {
        if !list.iter().any(|x| x.cid == f.cid) {
            list.push(f.clone());
        }
    }
    sort(&mut list);
    *lock(&KNOWN) = Some(list);
    Ok((effects(found.clone()), instruments(found)))
}

/// A short knob label for a parameter.
fn label(p: &ParamInfo) -> String {
    if p.title.chars().count() > 12 && !p.short.is_empty() { p.short.clone() } else { p.title.clone() }
}

/// The audio thread's handle on a plugin device.
pub(crate) struct PlugSlot {
    pub dev: Arc<PluginDev>,
    pub proc: Option<Box<Processor>>,
    pub sent: [f32; MAX_KNOBS],
    pub sent_id: [u32; MAX_KNOBS],
}

impl PlugSlot {
    pub fn new(dev: Arc<PluginDev>) -> Self {
        let proc = dev.take_proc();
        Self { dev, proc, sent: [f32::NAN; MAX_KNOBS], sent_id: [u32::MAX; MAX_KNOBS] }
    }

    /// Run the block through the plugin; false when there's nothing to run
    /// (not active yet, or failed to load): the block stays dry.
    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], knobs: &[f32; MAX_KNOBS]) -> bool {
        if self.proc.is_none() {
            self.proc = self.dev.take_proc();
        }
        let Some(proc) = self.proc.as_mut() else { return false };
        for k in 0..self.dev.knob_count() {
            let id = self.dev.map_id(k);
            if knobs[k] != self.sent[k] || id != self.sent_id[k] {
                proc.set_param(id, knobs[k] as f64);
                self.sent[k] = knobs[k];
                self.sent_id[k] = id;
            }
        }
        proc.process(l, r);
        true
    }
}

impl Drop for PlugSlot {
    fn drop(&mut self) {
        if let Some(p) = self.proc.take() {
            self.dev.give_back(p);
        }
    }
}
