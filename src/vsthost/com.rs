//! The host's side of the COM conversation: objects a plugin asks the host
//! for (application, messages, attribute lists), the parameter change lists
//! handed to `process`, the memory streams for state, and the handler that
//! hears about edits made in the plugin's editor.

// the trait methods keep the SDK's parameter names
#![allow(non_snake_case)]

use std::cell::{Cell, UnsafeCell};
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_void};
use std::sync::Mutex;

use vst3::Steinberg::IBStream_::IStreamSeekMode_::{kIBSeekCur, kIBSeekEnd, kIBSeekSet};
use vst3::Steinberg::Vst::Event_::EventFlags_::kIsLive;
use vst3::Steinberg::Vst::Event_::EventTypes_::{kNoteOffEvent, kNoteOnEvent};
use vst3::Steinberg::Vst::{
    Event, Event__type0, IAttributeList, IAttributeListTrait, IComponentHandler, IComponentHandlerTrait, IEventList, IEventListTrait, IHostApplication,
    IHostApplicationTrait, IMessage, IMessageTrait, IParamValueQueue, IParamValueQueueTrait, IParameterChanges, IParameterChangesTrait, NoteOffEvent,
    NoteOnEvent, ParamID, ParamValue, String128, TChar,
};
use vst3::Steinberg::{FIDString, IBStream, IBStreamTrait, TUID, int32, int64, kInvalidArgument, kResultFalse, kResultOk, tresult};
use vst3::{Class, ComPtr, ComWrapper, Interface};

fn tuid_as_guid(t: TUID) -> [u8; 16] {
    t.map(|b| b as u8)
}

use super::plugin::EditQueue;

/// Copy `s` into a VST string (UTF-16, zero terminated).
pub fn write_str128(dst: &mut String128, s: &str) {
    let mut n = 0;
    for (d, c) in dst.iter_mut().zip(s.encode_utf16().take(127)) {
        *d = c;
        n += 1;
    }
    dst[n] = 0;
}

pub fn read_str128(src: &[TChar]) -> String {
    let n = src.iter().position(|&c| c == 0).unwrap_or(src.len());
    String::from_utf16_lossy(&src[..n]).trim().to_owned()
}

// ---------------------------------------------------------------------------
// host application
// ---------------------------------------------------------------------------

pub struct HostApp;

impl Class for HostApp {
    type Interfaces = (IHostApplication,);
}

impl IHostApplicationTrait for HostApp {
    unsafe fn getName(&self, name: *mut String128) -> tresult {
        if name.is_null() {
            return kInvalidArgument;
        }
        unsafe { write_str128(&mut *name, "Smallest Guitar") };
        kResultOk
    }

    unsafe fn createInstance(&self, cid: *mut TUID, iid: *mut TUID, obj: *mut *mut c_void) -> tresult {
        if cid.is_null() || iid.is_null() || obj.is_null() {
            return kInvalidArgument;
        }
        unsafe {
            let (c, i) = (tuid_as_guid(*cid), tuid_as_guid(*iid));
            if c == IMessage::IID && i == IMessage::IID {
                if let Some(p) = ComWrapper::new(Message::new()).to_com_ptr::<IMessage>() {
                    *obj = p.into_raw() as *mut c_void;
                    return kResultOk;
                }
            }
            if c == IAttributeList::IID && i == IAttributeList::IID {
                if let Some(p) = ComWrapper::new(AttrList::default()).to_com_ptr::<IAttributeList>() {
                    *obj = p.into_raw() as *mut c_void;
                    return kResultOk;
                }
            }
            *obj = std::ptr::null_mut();
        }
        kResultFalse
    }
}

// ---------------------------------------------------------------------------
// messages between a plugin's component and controller
// ---------------------------------------------------------------------------

pub struct Message {
    id: Mutex<Option<CString>>,
    attrs: ComPtr<IAttributeList>,
}

impl Message {
    fn new() -> Self {
        let attrs = ComWrapper::new(AttrList::default()).to_com_ptr::<IAttributeList>().expect("attribute list");
        Self { id: Mutex::new(None), attrs }
    }
}

impl Class for Message {
    type Interfaces = (IMessage,);
}

impl IMessageTrait for Message {
    unsafe fn getMessageID(&self) -> FIDString {
        let id = self.id.lock().unwrap_or_else(|e| e.into_inner());
        id.as_ref().map_or(std::ptr::null(), |s| s.as_ptr())
    }

    unsafe fn setMessageID(&self, id: FIDString) {
        let v = if id.is_null() { None } else { Some(unsafe { CStr::from_ptr(id) }.to_owned()) };
        *self.id.lock().unwrap_or_else(|e| e.into_inner()) = v;
    }

    unsafe fn getAttributes(&self) -> *mut IAttributeList {
        // like the SDK's host message: no reference is added
        self.attrs.as_ptr()
    }
}

enum Attr {
    Int(i64),
    Float(f64),
    Str(Vec<u16>),
    Bin(Vec<u8>),
}

#[derive(Default)]
pub struct AttrList {
    map: Mutex<HashMap<CString, Attr>>,
}

impl Class for AttrList {
    type Interfaces = (IAttributeList,);
}

fn key(id: *const std::ffi::c_char) -> Option<CString> {
    (!id.is_null()).then(|| unsafe { CStr::from_ptr(id) }.to_owned())
}

impl AttrList {
    fn set(&self, id: *const std::ffi::c_char, v: Attr) -> tresult {
        let Some(k) = key(id) else { return kInvalidArgument };
        self.map.lock().unwrap_or_else(|e| e.into_inner()).insert(k, v);
        kResultOk
    }
}

impl IAttributeListTrait for AttrList {
    unsafe fn setInt(&self, id: *const std::ffi::c_char, value: int64) -> tresult {
        self.set(id, Attr::Int(value))
    }

    unsafe fn getInt(&self, id: *const std::ffi::c_char, value: *mut int64) -> tresult {
        let Some(k) = key(id) else { return kInvalidArgument };
        match self.map.lock().unwrap_or_else(|e| e.into_inner()).get(&k) {
            Some(Attr::Int(v)) if !value.is_null() => {
                unsafe { *value = *v };
                kResultOk
            }
            _ => kResultFalse,
        }
    }

    unsafe fn setFloat(&self, id: *const std::ffi::c_char, value: f64) -> tresult {
        self.set(id, Attr::Float(value))
    }

    unsafe fn getFloat(&self, id: *const std::ffi::c_char, value: *mut f64) -> tresult {
        let Some(k) = key(id) else { return kInvalidArgument };
        match self.map.lock().unwrap_or_else(|e| e.into_inner()).get(&k) {
            Some(Attr::Float(v)) if !value.is_null() => {
                unsafe { *value = *v };
                kResultOk
            }
            _ => kResultFalse,
        }
    }

    unsafe fn setString(&self, id: *const std::ffi::c_char, string: *const TChar) -> tresult {
        if string.is_null() {
            return kInvalidArgument;
        }
        let mut v = Vec::new();
        unsafe {
            let mut p = string;
            while *p != 0 && v.len() < 1 << 20 {
                v.push(*p);
                p = p.add(1);
            }
        }
        self.set(id, Attr::Str(v))
    }

    unsafe fn getString(&self, id: *const std::ffi::c_char, string: *mut TChar, sizeInBytes: u32) -> tresult {
        let Some(k) = key(id) else { return kInvalidArgument };
        let cap = sizeInBytes as usize / 2;
        match self.map.lock().unwrap_or_else(|e| e.into_inner()).get(&k) {
            Some(Attr::Str(v)) if !string.is_null() && cap > 0 => {
                let n = v.len().min(cap - 1);
                unsafe {
                    std::ptr::copy_nonoverlapping(v.as_ptr(), string, n);
                    *string.add(n) = 0;
                }
                kResultOk
            }
            _ => kResultFalse,
        }
    }

    unsafe fn setBinary(&self, id: *const std::ffi::c_char, data: *const c_void, sizeInBytes: u32) -> tresult {
        let v = if data.is_null() || sizeInBytes == 0 { Vec::new() } else { unsafe { std::slice::from_raw_parts(data as *const u8, sizeInBytes as usize) }.to_vec() };
        self.set(id, Attr::Bin(v))
    }

    unsafe fn getBinary(&self, id: *const std::ffi::c_char, data: *mut *const c_void, sizeInBytes: *mut u32) -> tresult {
        let Some(k) = key(id) else { return kInvalidArgument };
        match self.map.lock().unwrap_or_else(|e| e.into_inner()).get(&k) {
            Some(Attr::Bin(v)) if !data.is_null() && !sizeInBytes.is_null() => {
                // the bytes live as long as the list (and this entry)
                unsafe {
                    *data = v.as_ptr() as *const c_void;
                    *sizeInBytes = v.len() as u32;
                }
                kResultOk
            }
            _ => kResultFalse,
        }
    }
}

// ---------------------------------------------------------------------------
// state streams
// ---------------------------------------------------------------------------

#[derive(Default)]
pub struct MemStream {
    inner: Mutex<(Vec<u8>, usize)>,
}

impl MemStream {
    pub fn with(data: &[u8]) -> ComWrapper<MemStream> {
        ComWrapper::new(MemStream { inner: Mutex::new((data.to_vec(), 0)) })
    }
    pub fn empty() -> ComWrapper<MemStream> {
        ComWrapper::new(MemStream::default())
    }
    pub fn data(&self) -> Vec<u8> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).0.clone()
    }
    pub fn rewind(&self) {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).1 = 0;
    }
}

impl Class for MemStream {
    type Interfaces = (IBStream,);
}

impl IBStreamTrait for MemStream {
    unsafe fn read(&self, buffer: *mut c_void, numBytes: int32, numBytesRead: *mut int32) -> tresult {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let (data, pos) = &mut *g;
        let n = (numBytes.max(0) as usize).min(data.len().saturating_sub(*pos));
        if n > 0 && !buffer.is_null() {
            unsafe { std::ptr::copy_nonoverlapping(data.as_ptr().add(*pos), buffer as *mut u8, n) };
        }
        *pos += n;
        if !numBytesRead.is_null() {
            unsafe { *numBytesRead = n as int32 };
        }
        kResultOk
    }

    unsafe fn write(&self, buffer: *mut c_void, numBytes: int32, numBytesWritten: *mut int32) -> tresult {
        if buffer.is_null() || numBytes < 0 {
            return kInvalidArgument;
        }
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let (data, pos) = &mut *g;
        let n = numBytes as usize;
        if data.len() < *pos + n {
            data.resize(*pos + n, 0);
        }
        unsafe { std::ptr::copy_nonoverlapping(buffer as *const u8, data.as_mut_ptr().add(*pos), n) };
        *pos += n;
        if !numBytesWritten.is_null() {
            unsafe { *numBytesWritten = n as int32 };
        }
        kResultOk
    }

    unsafe fn seek(&self, pos: int64, mode: int32, result: *mut int64) -> tresult {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let (data, at) = &mut *g;
        let base = match mode as u32 {
            m if m == kIBSeekSet as u32 => 0,
            m if m == kIBSeekCur as u32 => *at as i64,
            m if m == kIBSeekEnd as u32 => data.len() as i64,
            _ => return kInvalidArgument,
        };
        let to = base + pos;
        if to < 0 {
            return kInvalidArgument;
        }
        *at = to as usize;
        if !result.is_null() {
            unsafe { *result = to };
        }
        kResultOk
    }

    unsafe fn tell(&self, pos: *mut int64) -> tresult {
        if pos.is_null() {
            return kInvalidArgument;
        }
        unsafe { *pos = self.inner.lock().unwrap_or_else(|e| e.into_inner()).1 as int64 };
        kResultOk
    }
}

// ---------------------------------------------------------------------------
// edits from the plugin's editor
// ---------------------------------------------------------------------------

pub struct Handler {
    pub edits: std::sync::Arc<EditQueue>,
}

impl Class for Handler {
    type Interfaces = (IComponentHandler,);
}

impl IComponentHandlerTrait for Handler {
    unsafe fn beginEdit(&self, _id: ParamID) -> tresult {
        kResultOk
    }
    unsafe fn performEdit(&self, id: ParamID, value: ParamValue) -> tresult {
        self.edits.edited(id, value);
        kResultOk
    }
    unsafe fn endEdit(&self, _id: ParamID) -> tresult {
        kResultOk
    }
    unsafe fn restartComponent(&self, flags: int32) -> tresult {
        self.edits.restart.fetch_or(flags, std::sync::atomic::Ordering::AcqRel);
        kResultOk
    }
}

// ---------------------------------------------------------------------------
// parameter changes for `process` (audio thread, no allocation)
// ---------------------------------------------------------------------------

const MAX_QUEUES: usize = 64;
const MAX_POINTS: usize = 16;

pub struct ParamQueue {
    id: Cell<ParamID>,
    n: Cell<usize>,
    points: UnsafeCell<[(int32, ParamValue); MAX_POINTS]>,
}

// Used by one thread at a time: the audio thread, during `process`.
unsafe impl Sync for ParamQueue {}
unsafe impl Send for ParamQueue {}

impl Class for ParamQueue {
    type Interfaces = (IParamValueQueue,);
}

impl IParamValueQueueTrait for ParamQueue {
    unsafe fn getParameterId(&self) -> ParamID {
        self.id.get()
    }
    unsafe fn getPointCount(&self) -> int32 {
        self.n.get() as int32
    }
    unsafe fn getPoint(&self, index: int32, sampleOffset: *mut int32, value: *mut ParamValue) -> tresult {
        if index < 0 || index as usize >= self.n.get() || sampleOffset.is_null() || value.is_null() {
            return kInvalidArgument;
        }
        unsafe {
            let (o, v) = (*self.points.get())[index as usize];
            *sampleOffset = o;
            *value = v;
        }
        kResultOk
    }
    unsafe fn addPoint(&self, sampleOffset: int32, value: ParamValue, index: *mut int32) -> tresult {
        let n = self.n.get();
        if n >= MAX_POINTS {
            return kResultFalse;
        }
        unsafe {
            (*self.points.get())[n] = (sampleOffset, value);
            if !index.is_null() {
                *index = n as int32;
            }
        }
        self.n.set(n + 1);
        kResultOk
    }
}

pub struct ParamChanges {
    queues: Vec<ComWrapper<ParamQueue>>,
    ptrs: Vec<ComPtr<IParamValueQueue>>,
    used: Cell<usize>,
}

unsafe impl Sync for ParamChanges {}
unsafe impl Send for ParamChanges {}

impl ParamChanges {
    pub fn new() -> ComWrapper<ParamChanges> {
        let queues: Vec<ComWrapper<ParamQueue>> =
            (0..MAX_QUEUES).map(|_| ComWrapper::new(ParamQueue { id: Cell::new(0), n: Cell::new(0), points: UnsafeCell::new([(0, 0.0); MAX_POINTS]) })).collect();
        let ptrs = queues.iter().map(|q| q.to_com_ptr::<IParamValueQueue>().expect("queue")).collect();
        ComWrapper::new(ParamChanges { queues, ptrs, used: Cell::new(0) })
    }

    pub fn clear(&self) {
        self.used.set(0);
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.used.get() == 0
    }

    fn queue_for(&self, id: ParamID) -> Option<usize> {
        let used = self.used.get();
        if let Some(i) = self.queues[..used].iter().position(|q| q.id.get() == id) {
            return Some(i);
        }
        if used >= MAX_QUEUES {
            return None;
        }
        let q = &self.queues[used];
        q.id.set(id);
        q.n.set(0);
        self.used.set(used + 1);
        Some(used)
    }

    /// A new value for `id` at the start of the block (replaces an earlier one).
    pub fn set(&self, id: ParamID, value: f64) {
        if let Some(i) = self.queue_for(id) {
            let q = &self.queues[i];
            unsafe { (*q.points.get())[0] = (0, value.clamp(0.0, 1.0)) };
            q.n.set(1);
        }
    }
}

impl Class for ParamChanges {
    type Interfaces = (IParameterChanges,);
}

impl IParameterChangesTrait for ParamChanges {
    unsafe fn getParameterCount(&self) -> int32 {
        self.used.get() as int32
    }
    unsafe fn getParameterData(&self, index: int32) -> *mut IParamValueQueue {
        if index < 0 || index as usize >= self.used.get() {
            return std::ptr::null_mut();
        }
        self.ptrs[index as usize].as_ptr()
    }
    unsafe fn addParameterData(&self, id: *const ParamID, index: *mut int32) -> *mut IParamValueQueue {
        if id.is_null() {
            return std::ptr::null_mut();
        }
        match self.queue_for(unsafe { *id }) {
            Some(i) => {
                if !index.is_null() {
                    unsafe { *index = i as int32 };
                }
                self.ptrs[i].as_ptr()
            }
            None => std::ptr::null_mut(),
        }
    }
}

// ---------------------------------------------------------------------------
// note events for instruments
// ---------------------------------------------------------------------------

/// Notes one `process` call can carry.
pub const MAX_EVENTS: usize = 512;

/// A note on or off at a sample of the block.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NoteEvent {
    pub offset: i32,
    pub on: bool,
    pub pitch: i16,
    /// 0..1
    pub velocity: f32,
}

/// The `inputEvents` of a `process` call: a fixed list filled by the audio
/// thread just before the call.
pub struct EventList {
    events: UnsafeCell<[NoteEvent; MAX_EVENTS]>,
    n: Cell<usize>,
}

// Used by one thread at a time: the audio thread, during `process`.
unsafe impl Sync for EventList {}
unsafe impl Send for EventList {}

impl EventList {
    pub fn new() -> ComWrapper<EventList> {
        ComWrapper::new(EventList { events: UnsafeCell::new([NoteEvent::default(); MAX_EVENTS]), n: Cell::new(0) })
    }

    pub fn clear(&self) {
        self.n.set(0);
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.n.get()
    }

    /// False when the list is full.
    pub fn push(&self, e: NoteEvent) -> bool {
        let n = self.n.get();
        if n >= MAX_EVENTS {
            return false;
        }
        unsafe { (*self.events.get())[n] = e };
        self.n.set(n + 1);
        true
    }
}

impl Class for EventList {
    type Interfaces = (IEventList,);
}

impl IEventListTrait for EventList {
    unsafe fn getEventCount(&self) -> int32 {
        self.n.get() as int32
    }
    unsafe fn getEvent(&self, index: int32, e: *mut Event) -> tresult {
        if index < 0 || index as usize >= self.n.get() || e.is_null() {
            return kInvalidArgument;
        }
        let n = unsafe { (*self.events.get())[index as usize] };
        let body = if n.on {
            Event__type0 { noteOn: NoteOnEvent { channel: 0, pitch: n.pitch, tuning: 0.0, velocity: n.velocity, length: 0, noteId: -1 } }
        } else {
            Event__type0 { noteOff: NoteOffEvent { channel: 0, pitch: n.pitch, velocity: n.velocity, noteId: -1, tuning: 0.0 } }
        };
        unsafe {
            *e = Event {
                busIndex: 0,
                sampleOffset: n.offset,
                ppqPosition: 0.0,
                flags: kIsLive as u16,
                r#type: if n.on { kNoteOnEvent } else { kNoteOffEvent } as u16,
                __field0: body,
            };
        }
        kResultOk
    }
    unsafe fn addEvent(&self, _e: *mut Event) -> tresult {
        // nobody sends us events back
        kResultFalse
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_list_hands_out_notes() {
        let l = EventList::new();
        assert!(l.push(NoteEvent { offset: 3, on: true, pitch: 64, velocity: 0.5 }));
        assert!(l.push(NoteEvent { offset: 9, on: false, pitch: 64, velocity: 0.0 }));
        let p = l.to_com_ptr::<IEventList>().unwrap();
        unsafe {
            assert_eq!(p.getEventCount(), 2);
            let mut e: Event = std::mem::zeroed();
            assert_eq!(p.getEvent(0, &mut e), kResultOk);
            assert_eq!((e.sampleOffset, e.r#type), (3, kNoteOnEvent as u16));
            assert_eq!((e.__field0.noteOn.pitch, e.__field0.noteOn.velocity), (64, 0.5));
            assert_eq!(p.getEvent(1, &mut e), kResultOk);
            assert_eq!((e.sampleOffset, e.r#type, e.__field0.noteOff.pitch), (9, kNoteOffEvent as u16, 64));
            assert_ne!(p.getEvent(2, &mut e), kResultOk);
        }
        l.clear();
        assert_eq!(l.len(), 0);
        for i in 0..MAX_EVENTS {
            assert!(l.push(NoteEvent { offset: i as i32, ..Default::default() }));
        }
        assert!(!l.push(NoteEvent::default()));
    }

    #[test]
    fn mem_stream_round_trip() {
        let s = MemStream::empty();
        let p = s.to_com_ptr::<IBStream>().unwrap();
        unsafe {
            let mut w = 0;
            let mut data = *b"hello world";
            assert_eq!(p.write(data.as_mut_ptr() as *mut c_void, 11, &mut w), kResultOk);
            assert_eq!(w, 11);
            let mut at = 0;
            p.seek(6, kIBSeekSet as i32, &mut at);
            assert_eq!(at, 6);
            let mut buf = [0u8; 16];
            let mut r = 0;
            p.read(buf.as_mut_ptr() as *mut c_void, 16, &mut r);
            assert_eq!(&buf[..r as usize], b"world");
        }
        assert_eq!(s.data(), b"hello world");
    }

    #[test]
    fn param_changes_keep_one_queue_per_id() {
        let c = ParamChanges::new();
        c.set(5, 0.25);
        c.set(9, 0.5);
        c.set(5, 0.75);
        let p = c.to_com_ptr::<IParameterChanges>().unwrap();
        unsafe {
            assert_eq!(p.getParameterCount(), 2);
            // borrowed: the list keeps its own reference
            let q = vst3::ComRef::from_raw(p.getParameterData(0)).unwrap();
            assert_eq!(q.getParameterId(), 5);
            let (mut o, mut v) = (0, 0.0);
            q.getPoint(0, &mut o, &mut v);
            assert_eq!(v, 0.75);
        }
        c.clear();
        assert!(c.is_empty());
    }

    #[test]
    fn attributes_round_trip() {
        let a = ComWrapper::new(AttrList::default()).to_com_ptr::<IAttributeList>().unwrap();
        unsafe {
            a.setInt(c"n".as_ptr(), 42);
            let mut v = 0;
            assert_eq!(a.getInt(c"n".as_ptr(), &mut v), kResultOk);
            assert_eq!(v, 42);
            let bytes = [1u8, 2, 3];
            a.setBinary(c"b".as_ptr(), bytes.as_ptr() as *const c_void, 3);
            let (mut p, mut n) = (std::ptr::null(), 0u32);
            a.getBinary(c"b".as_ptr(), &mut p, &mut n);
            assert_eq!(std::slice::from_raw_parts(p as *const u8, n as usize), &bytes);
        }
    }
}
