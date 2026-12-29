//! One plugin instance: [`Plugin`] on the UI thread, [`Processor`] on the
//! audio thread.

use std::ffi::{c_char, c_void};
use std::sync::atomic::AtomicI32;
use std::sync::{Arc, Mutex};

use vst3::Steinberg::Vst::BusDirections_::{kInput, kOutput};
use vst3::Steinberg::Vst::MediaTypes_::{kAudio, kEvent};
use vst3::Steinberg::Vst::ParameterInfo_::ParameterFlags_::{kCanAutomate, kIsBypass, kIsHidden, kIsReadOnly};
use vst3::Steinberg::Vst::ProcessModes_::kRealtime;
use vst3::Steinberg::Vst::SymbolicSampleSizes_::kSample32;
use vst3::Steinberg::Vst::{
    AudioBusBuffers, AudioBusBuffers__type0, IAudioProcessor, IAudioProcessorTrait, IComponent, IComponentHandler, IComponentTrait, IConnectionPoint,
    IConnectionPointTrait, IEditController, IEditControllerTrait, IEventList, IHostApplication, IParameterChanges, ParameterInfo, ProcessContext, ProcessData,
    ProcessSetup, SpeakerArr, SpeakerArrangement, String128, ViewType,
};
use vst3::Steinberg::{FUnknown, IBStream, IPlugView, IPluginBaseTrait, IPluginFactoryTrait, TUID, kResultOk};
use vst3::{ComPtr, ComWrapper, Interface};

use super::com::{EventList, Handler, HostApp, MAX_EVENTS, MemStream, NoteEvent, ParamChanges, read_str128};
use super::module::{Module, PluginInfo};

/// Largest block handed to `process`; longer audio blocks are cut up.
pub const MAX_BLOCK: usize = 1024;

/// Edits made in the plugin's own editor, on their way to the audio thread
/// (the host forwards them to the processor) and back to our knobs.
pub struct EditQueue {
    to_audio: Mutex<Vec<(u32, f64)>>,
    to_ui: Mutex<Vec<(u32, f64)>>,
    /// `restartComponent` flags not handled yet.
    pub restart: AtomicI32,
}

fn push_unique(v: &mut Vec<(u32, f64)>, id: u32, value: f64) {
    if let Some(e) = v.iter_mut().find(|e| e.0 == id) {
        e.1 = value;
    } else if v.len() < 4096 {
        v.push((id, value));
    }
}

impl EditQueue {
    fn new() -> Self {
        Self { to_audio: Mutex::new(Vec::with_capacity(64)), to_ui: Mutex::new(Vec::new()), restart: AtomicI32::new(0) }
    }

    pub fn edited(&self, id: u32, value: f64) {
        push_unique(&mut self.to_audio.lock().unwrap_or_else(|e| e.into_inner()), id, value);
        push_unique(&mut self.to_ui.lock().unwrap_or_else(|e| e.into_inner()), id, value);
    }

    /// Edits for the UI since the last call.
    pub fn take_ui(&self) -> Vec<(u32, f64)> {
        std::mem::take(&mut *self.to_ui.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// Audio thread: hand over the waiting edits (skipped when the UI holds the lock).
    fn drain_audio(&self, mut f: impl FnMut(u32, f64)) {
        if let Ok(mut q) = self.to_audio.try_lock() {
            for (id, v) in q.drain(..) {
                f(id, v);
            }
        }
    }
}

/// A plugin parameter as the controller describes it.
#[derive(Clone, Debug, PartialEq)]
pub struct ParamInfo {
    pub id: u32,
    pub title: String,
    pub short: String,
    pub units: String,
    /// 0 = continuous, n = n+1 steps.
    pub steps: i32,
    pub default: f64,
    pub flags: i32,
}

impl ParamInfo {
    /// Worth a knob: automatable, not read-only, hidden or the bypass switch.
    pub fn usable(&self) -> bool {
        let f = self.flags as u32;
        let named = !self.title.is_empty() && self.title != "-";
        named && f & kCanAutomate as u32 != 0 && f & (kIsReadOnly | kIsHidden | kIsBypass) as u32 == 0
    }
    pub fn is_bypass(&self) -> bool {
        self.flags as u32 & kIsBypass as u32 != 0
    }
}

fn tuid(b: &[u8; 16]) -> TUID {
    b.map(|x| x as c_char)
}

fn iid<I: Interface>() -> *const c_char {
    I::IID.as_ptr() as *const c_char
}

/// A plugin instance (UI thread).
pub struct Plugin {
    pub info: PluginInfo,
    // released in this order: processor before component (some plugins check)
    processor: ComPtr<IAudioProcessor>,
    component: ComPtr<IComponent>,
    controller: Option<ComPtr<IEditController>>,
    /// The controller is its own object (initialised and terminated apart).
    separate: bool,
    links: Option<(ComPtr<IConnectionPoint>, ComPtr<IConnectionPoint>)>,
    pub params: Vec<ParamInfo>,
    pub edits: Arc<EditQueue>,
    _handler: ComWrapper<Handler>,
    _host: ComWrapper<HostApp>,
    _module: Arc<Module>,
    active: bool,
    /// Audio input channels; 0 for an instrument without one.
    pub in_ch: usize,
    pub out_ch: usize,
    /// Plays notes: takes note events (its audio input, if any, gets silence).
    pub instrument: bool,
    pub latency: u32,
}

// Only the UI thread calls into a Plugin; the board keeps it behind a mutex.
unsafe impl Send for Plugin {}

impl Plugin {
    /// Create and initialise an instance of `info`.
    pub fn load(info: &PluginInfo) -> Result<Plugin, String> {
        let module = Module::get(&info.path)?;
        // a saved plugin knows its class id; what kind it is comes from the module
        let mut info = info.clone();
        if info.sub.is_empty() {
            if let Some(c) = module.classes(&info.path).into_iter().find(|c| c.cid == info.cid) {
                info.sub = c.sub;
            }
        }
        let info = &info;
        let host = ComWrapper::new(HostApp);
        let host_ptr = host.to_com_ptr::<IHostApplication>().ok_or("host")?;
        let ctx = host_ptr.as_ptr() as *mut FUnknown;
        unsafe {
            let mut obj: *mut c_void = std::ptr::null_mut();
            let cid = tuid(&info.cid);
            if module.factory.createInstance(cid.as_ptr(), iid::<IComponent>(), &mut obj) != kResultOk {
                return Err(format!("{}: the plugin wouldn't create its component", info.name));
            }
            let component = ComPtr::from_raw(obj as *mut IComponent).ok_or("no component")?;
            if component.initialize(ctx) != kResultOk {
                return Err(format!("{}: the component failed to initialise", info.name));
            }
            let Some(processor) = component.cast::<IAudioProcessor>() else {
                component.terminate();
                return Err(format!("{}: not an audio processor", info.name));
            };

            // the edit controller: the same object, or a class of its own
            let (controller, separate) = match component.cast::<IEditController>() {
                Some(c) => (Some(c), false),
                None => {
                    let mut ccid: TUID = [0; 16];
                    let mut made = None;
                    if component.getControllerClassId(&mut ccid) == kResultOk {
                        let mut obj: *mut c_void = std::ptr::null_mut();
                        if module.factory.createInstance(ccid.as_ptr(), iid::<IEditController>(), &mut obj) == kResultOk {
                            if let Some(c) = ComPtr::from_raw(obj as *mut IEditController) {
                                if c.initialize(ctx) == kResultOk {
                                    made = Some(c);
                                }
                            }
                        }
                    }
                    let sep = made.is_some();
                    (made, sep)
                }
            };

            let mut links = None;
            if let (true, Some(ctrl)) = (separate, &controller) {
                if let (Some(a), Some(b)) = (component.cast::<IConnectionPoint>(), ctrl.cast::<IConnectionPoint>()) {
                    a.connect(b.as_ptr());
                    b.connect(a.as_ptr());
                    links = Some((a, b));
                }
            }

            let edits = Arc::new(EditQueue::new());
            let handler = ComWrapper::new(Handler { edits: edits.clone() });
            if let Some(ctrl) = &controller {
                // the controller learns the component's state
                let s = MemStream::empty();
                let sp = s.to_com_ptr::<IBStream>().ok_or("stream")?;
                if component.getState(sp.as_ptr()) == kResultOk {
                    s.rewind();
                    ctrl.setComponentState(sp.as_ptr());
                }
                if let Some(h) = handler.to_com_ptr::<IComponentHandler>() {
                    ctrl.setComponentHandler(h.as_ptr());
                }
            }

            let mut p = Plugin {
                info: info.clone(),
                processor,
                component,
                controller,
                separate,
                links,
                params: Vec::new(),
                edits,
                _handler: handler,
                _host: host,
                _module: module,
                active: false,
                in_ch: 2,
                out_ch: 2,
                instrument: info.is_instrument(),
                latency: 0,
            };
            p.setup_buses()?;
            p.refresh_params();
            Ok(p)
        }
    }

    /// Stereo main buses if the plugin takes them, the rest switched off;
    /// an instrument's first note input switched on.
    unsafe fn setup_buses(&mut self) -> Result<(), String> {
        unsafe {
            let c = &self.component;
            let n_in = c.getBusCount(kAudio as _, kInput as _);
            let n_out = c.getBusCount(kAudio as _, kOutput as _);
            let n_ev = c.getBusCount(kEvent as _, kInput as _);
            if n_out < 1 {
                return Err(format!("{}: no audio output", self.info.name));
            }
            if n_in < 1 && n_ev < 1 {
                return Err(format!("{}: neither an effect nor an instrument (no audio or note input)", self.info.name));
            }
            self.instrument = (self.instrument || n_in < 1) && n_ev > 0;
            for i in 0..n_ev {
                c.activateBus(kEvent as _, kInput as _, i, (self.instrument && i == 0) as u8);
            }
            let arr = |dir: i32, i: i32| {
                let mut a: SpeakerArrangement = 0;
                self.processor.getBusArrangement(dir, i, &mut a);
                a
            };
            let mut ins: Vec<SpeakerArrangement> = (0..n_in).map(|i| arr(kInput as _, i)).collect();
            let mut outs: Vec<SpeakerArrangement> = (0..n_out).map(|i| arr(kOutput as _, i)).collect();
            if let Some(a) = ins.first_mut() {
                *a = SpeakerArr::kStereo;
            }
            outs[0] = SpeakerArr::kStereo;
            // a plugin that says no keeps its own layout; read back what it is
            let ins_ptr = if ins.is_empty() { std::ptr::null_mut() } else { ins.as_mut_ptr() };
            self.processor.setBusArrangements(ins_ptr, n_in, outs.as_mut_ptr(), n_out);
            self.in_ch = if n_in < 1 { 0 } else { (arr(kInput as _, 0).count_ones() as usize).clamp(1, 8) };
            self.out_ch = (arr(kOutput as _, 0).count_ones() as usize).clamp(1, 8);
            for i in 0..n_in {
                c.activateBus(kAudio as _, kInput as _, i, (i == 0) as u8);
            }
            for i in 0..n_out {
                c.activateBus(kAudio as _, kOutput as _, i, (i == 0) as u8);
            }
        }
        Ok(())
    }

    /// Read the parameter list again (after the plugin says it changed).
    pub fn refresh_params(&mut self) {
        self.params.clear();
        let Some(ctrl) = &self.controller else { return };
        unsafe {
            for i in 0..ctrl.getParameterCount().max(0) {
                let mut p: ParameterInfo = std::mem::zeroed();
                if ctrl.getParameterInfo(i, &mut p) == kResultOk {
                    self.params.push(ParamInfo {
                        id: p.id,
                        title: read_str128(&p.title),
                        short: read_str128(&p.shortTitle),
                        units: read_str128(&p.units),
                        steps: p.stepCount,
                        default: p.defaultNormalizedValue,
                        flags: p.flags,
                    });
                }
            }
        }
    }

    pub fn param(&self, id: u32) -> Option<&ParamInfo> {
        self.params.iter().find(|p| p.id == id)
    }

    /// Up to `n` parameters for the knobs: the usable ones, in order.
    pub fn default_knobs(&self, n: usize) -> Vec<u32> {
        self.params.iter().filter(|p| p.usable()).take(n).map(|p| p.id).collect()
    }

    pub fn has_editor(&self) -> bool {
        self.controller.is_some()
    }

    /// Start processing at `sr`; the returned processor goes to the audio thread.
    pub fn activate(&mut self, sr: f64) -> Result<Box<Processor>, String> {
        unsafe {
            if self.active {
                self.deactivate();
            }
            if self.processor.canProcessSampleSize(kSample32 as _) != kResultOk {
                return Err(format!("{}: needs 64-bit audio", self.info.name));
            }
            let mut setup = ProcessSetup { processMode: kRealtime as _, symbolicSampleSize: kSample32 as _, maxSamplesPerBlock: MAX_BLOCK as i32, sampleRate: sr };
            if self.processor.setupProcessing(&mut setup) != kResultOk {
                return Err(format!("{}: setupProcessing failed", self.info.name));
            }
            if self.component.setActive(1) != kResultOk {
                return Err(format!("{}: setActive failed", self.info.name));
            }
            // many plugins answer "not implemented" here; that's fine
            self.processor.setProcessing(1);
            self.latency = self.processor.getLatencySamples();
            self.active = true;
        }
        Ok(Box::new(Processor::new(self.processor.clone(), self.in_ch, self.out_ch, self.instrument, sr, self.edits.clone())))
    }

    /// Stop processing. The processor must be back from the audio thread.
    pub fn deactivate(&mut self) {
        if self.active {
            unsafe {
                self.processor.setProcessing(0);
                self.component.setActive(0);
            }
            self.active = false;
        }
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    /// The plugin's state: (component, controller) chunks.
    pub fn get_state(&self) -> (Vec<u8>, Vec<u8>) {
        unsafe {
            let read = |f: &dyn Fn(*mut IBStream) -> i32| {
                let s = MemStream::empty();
                match s.to_com_ptr::<IBStream>() {
                    Some(p) if f(p.as_ptr()) == kResultOk => s.data(),
                    _ => Vec::new(),
                }
            };
            let comp = read(&|p| self.component.getState(p));
            let ctrl = match &self.controller {
                Some(c) => read(&|p| c.getState(p)),
                None => Vec::new(),
            };
            (comp, ctrl)
        }
    }

    pub fn set_state(&self, comp: &[u8], ctrl: &[u8]) {
        unsafe {
            if !comp.is_empty() {
                let s = MemStream::with(comp);
                if let Some(p) = s.to_com_ptr::<IBStream>() {
                    self.component.setState(p.as_ptr());
                    if let Some(c) = &self.controller {
                        s.rewind();
                        c.setComponentState(p.as_ptr());
                    }
                }
            }
            if let (false, Some(c)) = (ctrl.is_empty(), &self.controller) {
                let s = MemStream::with(ctrl);
                if let Some(p) = s.to_com_ptr::<IBStream>() {
                    c.setState(p.as_ptr());
                }
            }
        }
    }

    /// Current normalised value (from the controller).
    pub fn value(&self, id: u32) -> Option<f64> {
        self.controller.as_ref().map(|c| unsafe { c.getParamNormalized(id) })
    }

    /// Tell the controller (and so the plugin's editor) about a new value.
    pub fn set_value(&self, id: u32, v: f64) {
        if let Some(c) = &self.controller {
            unsafe { c.setParamNormalized(id, v.clamp(0.0, 1.0)) };
        }
    }

    /// The value as the plugin prints it, with units.
    pub fn value_text(&self, id: u32, v: f64) -> String {
        let Some(c) = &self.controller else { return format!("{:.0}%", v * 100.0) };
        let mut s: String128 = [0; 128];
        let text = unsafe {
            if c.getParamStringByValue(id, v, &mut s) == kResultOk { read_str128(&s) } else { format!("{:.2}", v) }
        };
        let text = tidy_number(&text);
        let units = self.param(id).map_or("", |p| p.units.as_str());
        if units.is_empty() || text.ends_with(units) { text } else { format!("{text} {units}") }
    }

    pub fn create_view(&self) -> Option<ComPtr<IPlugView>> {
        let c = self.controller.as_ref()?;
        unsafe { ComPtr::from_raw(c.createView(ViewType::kEditor)) }
    }
}

/// "80.000000 %" -> "80 %", "0.400000 s" -> "0.4 s", "-55.000000" -> "-55".
fn tidy_number(s: &str) -> String {
    let end = s.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == '+')).unwrap_or(s.len());
    let (num, rest) = s.split_at(end);
    if !num.contains('.') || num.parse::<f64>().is_err() {
        return s.to_owned();
    }
    let v: f64 = num.parse().unwrap_or(0.0);
    let digits = if v.abs() >= 100.0 { 0 } else if v.abs() >= 10.0 { 1 } else { 2 };
    let mut t = format!("{v:.digits$}");
    if t.contains('.') {
        t = t.trim_end_matches('0').trim_end_matches('.').to_owned();
    }
    if t == "-0" {
        t = "0".into();
    }
    format!("{t}{rest}")
}

impl Drop for Plugin {
    fn drop(&mut self) {
        self.deactivate();
        unsafe {
            if let Some((a, b)) = self.links.take() {
                a.disconnect(b.as_ptr());
                b.disconnect(a.as_ptr());
            }
            if let Some(c) = self.controller.take() {
                c.setComponentHandler(std::ptr::null_mut());
                if self.separate {
                    c.terminate();
                }
            }
            self.component.terminate();
        }
    }
}

/// The part of a plugin that runs on the audio thread.
pub struct Processor {
    proc: ComPtr<IAudioProcessor>,
    in_ch: usize,
    out_ch: usize,
    ins: Vec<Vec<f32>>,
    outs: Vec<Vec<f32>>,
    in_ptrs: Vec<*mut f32>,
    out_ptrs: Vec<*mut f32>,
    changes: ComWrapper<ParamChanges>,
    changes_ptr: ComPtr<IParameterChanges>,
    out_changes: ComWrapper<ParamChanges>,
    out_changes_ptr: ComPtr<IParameterChanges>,
    ctx: Box<ProcessContext>,
    edits: Arc<EditQueue>,
    /// An instrument: notes go to its event input.
    instrument: bool,
    events: ComWrapper<EventList>,
    events_ptr: ComPtr<IEventList>,
    /// Notes for the next `process`, offsets into its block.
    notes: Vec<NoteEvent>,
    /// `process` returned an error last time (the block passed dry).
    pub failed: bool,
}

// Handed whole from the UI thread to the audio thread and back.
unsafe impl Send for Processor {}

impl Processor {
    fn new(proc: ComPtr<IAudioProcessor>, in_ch: usize, out_ch: usize, instrument: bool, sr: f64, edits: Arc<EditQueue>) -> Self {
        let mut ins: Vec<Vec<f32>> = (0..in_ch).map(|_| vec![0.0; MAX_BLOCK]).collect();
        let mut outs: Vec<Vec<f32>> = (0..out_ch).map(|_| vec![0.0; MAX_BLOCK]).collect();
        let in_ptrs = ins.iter_mut().map(|b| b.as_mut_ptr()).collect();
        let out_ptrs = outs.iter_mut().map(|b| b.as_mut_ptr()).collect();
        let changes = ParamChanges::new();
        let changes_ptr = changes.to_com_ptr::<IParameterChanges>().expect("changes");
        let out_changes = ParamChanges::new();
        let out_changes_ptr = out_changes.to_com_ptr::<IParameterChanges>().expect("changes");
        let mut ctx: Box<ProcessContext> = Box::new(unsafe { std::mem::zeroed() });
        ctx.sampleRate = sr;
        ctx.tempo = 120.0;
        ctx.timeSigNumerator = 4;
        ctx.timeSigDenominator = 4;
        // kTempoValid | kTimeSigValid | kContTimeValid
        ctx.state = (1 << 10) | (1 << 13) | (1 << 17);
        let events = EventList::new();
        let events_ptr = events.to_com_ptr::<IEventList>().expect("events");
        Self {
            proc,
            in_ch,
            out_ch,
            ins,
            outs,
            in_ptrs,
            out_ptrs,
            changes,
            changes_ptr,
            out_changes,
            out_changes_ptr,
            ctx,
            edits,
            instrument,
            events,
            events_ptr,
            notes: Vec::with_capacity(MAX_EVENTS),
            failed: false,
        }
    }

    pub fn is_instrument(&self) -> bool {
        self.instrument
    }

    /// A note on (velocity 0..1) or off at `offset` samples into the next
    /// `process` block. Notes beyond what one call carries are dropped.
    pub fn note(&mut self, offset: usize, on: bool, pitch: u8, velocity: f32) {
        if self.notes.len() < MAX_EVENTS {
            self.notes.push(NoteEvent { offset: offset as i32, on, pitch: pitch.min(127) as i16, velocity: velocity.clamp(0.0, 1.0) });
        }
    }

    /// A parameter change for the next block.
    pub fn set_param(&mut self, id: u32, v: f64) {
        self.changes.set(id, v);
    }

    /// Run the plugin over a stereo block in place (an instrument writes its
    /// sound over the block, playing the notes given since the last call).
    pub fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        let changes = &self.changes;
        self.edits.drain_audio(|id, v| changes.set(id, v));
        let n = l.len().min(r.len());
        let mut start = 0;
        while start < n {
            let len = (n - start).min(MAX_BLOCK);
            let (bl, br) = (&mut l[start..start + len], &mut r[start..start + len]);
            for (c, buf) in self.ins.iter_mut().enumerate() {
                for i in 0..len {
                    buf[i] = match (self.in_ch, c) {
                        (1, _) => 0.5 * (bl[i] + br[i]),
                        (_, 0) => bl[i],
                        (_, 1) => br[i],
                        _ => 0.0,
                    };
                }
            }
            for buf in &mut self.outs {
                buf[..len].fill(0.0);
            }
            self.events.clear();
            let last = start + len >= n;
            for e in &self.notes {
                let at = e.offset.max(0) as usize;
                // ones past the block's end play at its last sample
                if (at >= start && at < start + len) || (last && at >= start + len) {
                    self.events.push(NoteEvent { offset: (at - start).min(len - 1) as i32, ..*e });
                }
            }
            let mut inb = AudioBusBuffers { numChannels: self.in_ch as i32, silenceFlags: 0, __field0: AudioBusBuffers__type0 { channelBuffers32: self.in_ptrs.as_mut_ptr() } };
            let mut outb = AudioBusBuffers { numChannels: self.out_ch as i32, silenceFlags: 0, __field0: AudioBusBuffers__type0 { channelBuffers32: self.out_ptrs.as_mut_ptr() } };
            let mut data = ProcessData {
                processMode: kRealtime as _,
                symbolicSampleSize: kSample32 as _,
                numSamples: len as i32,
                numInputs: (self.in_ch > 0) as i32,
                numOutputs: 1,
                inputs: if self.in_ch > 0 { &mut inb } else { std::ptr::null_mut() },
                outputs: &mut outb,
                inputParameterChanges: self.changes_ptr.as_ptr(),
                outputParameterChanges: self.out_changes_ptr.as_ptr(),
                inputEvents: if self.instrument { self.events_ptr.as_ptr() } else { std::ptr::null_mut() },
                outputEvents: std::ptr::null_mut(),
                processContext: &mut *self.ctx,
            };
            self.out_changes.clear();
            let ok = unsafe { self.proc.process(&mut data) } == kResultOk;
            self.changes.clear();
            self.failed = !ok;
            if ok {
                let (o0, o1) = (&self.outs[0], &self.outs[if self.out_ch > 1 { 1 } else { 0 }]);
                bl.copy_from_slice(&o0[..len]);
                br.copy_from_slice(&o1[..len]);
            }
            self.ctx.projectTimeSamples += len as i64;
            self.ctx.continousTimeSamples += len as i64;
            start += len;
        }
        self.notes.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::tidy_number;

    #[test]
    fn numbers_lose_their_noise() {
        assert_eq!(tidy_number("80.000000 %"), "80 %");
        assert_eq!(tidy_number("0.400000 s"), "0.4 s");
        assert_eq!(tidy_number("-55.000000"), "-55");
        assert_eq!(tidy_number("1234.6 Hz"), "1235 Hz");
        assert_eq!(tidy_number("Concert Venue"), "Concert Venue");
        assert_eq!(tidy_number("3"), "3");
    }
}
