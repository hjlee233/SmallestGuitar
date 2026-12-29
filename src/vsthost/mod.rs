//! A small VST3 effect host.
//!
//! Enough of the VST3 hosting API to put third-party effect plugins on the
//! guitar's pedalboard:
//!
//! * [`scan`] finds `.vst3` bundles (the standard folders and `plugins/`
//!   next to the program) and lists their audio-effect classes.
//! * [`Plugin`] is one instance on the UI thread: component, edit controller,
//!   parameters, state. [`Plugin::activate`] hands out its [`Processor`],
//!   the part that runs on the audio thread.
//! * [`EditorWindow`] shows the plugin's own editor in a window.
//!
//! Plugins are loaded into the process (as every DAW does without a
//! sandbox) and their modules are never unloaded.

mod com;
mod module;
mod plugin;
#[cfg(windows)]
mod window;

pub use module::{PluginInfo, default_dirs, scan, scan_path, shutdown};
pub use plugin::{EditQueue, MAX_BLOCK, ParamInfo, Plugin, Processor};
#[cfg(windows)]
pub use window::EditorWindow;

/// Stand-in so the rest of the program compiles where plugin editors
/// can't be shown.
#[cfg(not(windows))]
pub struct EditorWindow;

#[cfg(not(windows))]
impl EditorWindow {
    pub fn open(_: &Plugin, _: &str) -> Result<Self, String> {
        Err("plugin editors need Windows".into())
    }
    pub fn is_open(&self) -> bool {
        false
    }
    pub fn new_frame() {}
}

/// `[u8; 16]` class id <-> 32 hex digits (saved boards).
pub fn cid_hex(cid: &[u8; 16]) -> String {
    cid.iter().map(|b| format!("{b:02X}")).collect()
}

pub fn cid_from_hex(s: &str) -> Option<[u8; 16]> {
    let s = s.trim();
    if s.len() != 32 {
        return None;
    }
    let mut out = [0u8; 16];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(s.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some(out)
}
