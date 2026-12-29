//! Loading `.vst3` modules and listing what's in them.

use std::ffi::c_char;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use vst3::ComPtr;
use vst3::Steinberg::{IPluginFactory, IPluginFactory2, IPluginFactory2Trait, IPluginFactoryTrait, PClassInfo, PClassInfo2, kResultOk};

/// What the class-info `category` says for audio processors.
const AUDIO_MODULE_CLASS: &str = "Audio Module Class";

/// One effect or instrument class found in a module.
#[derive(Clone, Debug, PartialEq)]
pub struct PluginInfo {
    /// The `.vst3` bundle folder or file, as found.
    pub path: PathBuf,
    pub cid: [u8; 16],
    pub name: String,
    pub vendor: String,
    /// Like "Fx|Reverb".
    pub sub: String,
}

impl PluginInfo {
    /// The bundle's file name, e.g. `DragonflyHallReverb.vst3`.
    pub fn file_name(&self) -> String {
        self.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }

    /// An instrument (plays notes) rather than an effect.
    pub fn is_instrument(&self) -> bool {
        self.sub.split('|').any(|s| s == "Instrument")
    }
}

pub(crate) fn cstr(a: &[c_char]) -> String {
    let bytes: Vec<u8> = a.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
    String::from_utf8_lossy(&bytes).trim().to_owned()
}

/// A loaded module. Kept for the life of the program.
pub(crate) struct Module {
    pub path: PathBuf,
    pub factory: ComPtr<IPluginFactory>,
    _lib: lib::Library,
}

// The factory is free-threaded by the VST3 spec; the library handle is just a number.
unsafe impl Send for Module {}
unsafe impl Sync for Module {}

static MODULES: Mutex<Vec<Arc<Module>>> = Mutex::new(Vec::new());

/// The binary inside a bundle (`X.vst3/Contents/x86_64-win/X.vst3`), or the
/// path itself when it is a single-file plugin.
pub(crate) fn binary_of(path: &Path) -> Option<PathBuf> {
    if path.is_file() {
        return Some(path.to_path_buf());
    }
    let arch = path.join("Contents").join(if cfg!(target_arch = "aarch64") { "arm64-win" } else { "x86_64-win" });
    let named = arch.join(path.file_name()?);
    if named.is_file() {
        return Some(named);
    }
    // a bundle whose binary has another name
    std::fs::read_dir(&arch).ok()?.flatten().map(|e| e.path()).find(|p| p.is_file() && p.extension().is_some_and(|x| x.eq_ignore_ascii_case("vst3")))
}

impl Module {
    pub fn get(path: &Path) -> Result<Arc<Module>, String> {
        let bin = binary_of(path).ok_or_else(|| format!("no plugin binary in {}", path.display()))?;
        let key = bin.canonicalize().unwrap_or(bin.clone());
        let mut list = MODULES.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(m) = list.iter().find(|m| m.path == key) {
            return Ok(m.clone());
        }
        let lib = lib::Library::open(&bin)?;
        let factory = unsafe { lib.factory()? };
        let m = Arc::new(Module { path: key, factory, _lib: lib });
        list.push(m.clone());
        Ok(m)
    }

    /// The audio effects and instruments this module offers.
    pub fn classes(&self, path: &Path) -> Vec<PluginInfo> {
        let mut out = Vec::new();
        unsafe {
            let f = &self.factory;
            let f2 = f.cast::<IPluginFactory2>();
            let mut vendor = String::new();
            let mut fi: vst3::Steinberg::PFactoryInfo = std::mem::zeroed();
            if f.getFactoryInfo(&mut fi) == kResultOk {
                vendor = cstr(&fi.vendor);
            }
            for i in 0..f.countClasses().max(0) {
                let (cid, category, name, sub, cvendor) = match &f2 {
                    Some(f2) => {
                        let mut c: PClassInfo2 = std::mem::zeroed();
                        if f2.getClassInfo2(i, &mut c) != kResultOk {
                            continue;
                        }
                        (c.cid, cstr(&c.category), cstr(&c.name), cstr(&c.subCategories), cstr(&c.vendor))
                    }
                    None => {
                        let mut c: PClassInfo = std::mem::zeroed();
                        if f.getClassInfo(i, &mut c) != kResultOk {
                            continue;
                        }
                        (c.cid, cstr(&c.category), cstr(&c.name), String::new(), String::new())
                    }
                };
                let instrument = sub.split('|').any(|s| s == "Instrument");
                if category != AUDIO_MODULE_CLASS || (sub.contains("Generator") && !instrument) {
                    continue;
                }
                out.push(PluginInfo {
                    path: path.to_path_buf(),
                    cid: cid.map(|b| b as u8),
                    name,
                    vendor: if cvendor.is_empty() { vendor.clone() } else { cvendor },
                    sub,
                });
            }
        }
        out
    }
}

/// Let every module clean up (`ExitDll`) before the program ends. Call it
/// once all plugin instances are gone: some plugins (sfizz) abort the
/// process on exit if their module was never told. Modules still in use are
/// left alone.
pub fn shutdown() {
    let list = std::mem::take(&mut *MODULES.lock().unwrap_or_else(|e| e.into_inner()));
    for m in list {
        if let Ok(m) = Arc::try_unwrap(m) {
            let Module { factory, _lib: lib, .. } = m;
            drop(factory);
            unsafe { lib.exit() };
        }
    }
}

/// The effects and instruments in one `.vst3` bundle or file.
pub fn scan_path(path: &Path) -> Result<Vec<PluginInfo>, String> {
    let m = Module::get(path)?;
    Ok(m.classes(path))
}

/// Where plugins are looked for: `plugins/` next to the program and in the
/// working folder, then the system VST3 folders.
pub fn default_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(home) = crate::portable::Home::current() {
        dirs.push(home.assets("plugins"));
        if !home.portable() {
            // Preserve project discovery for tests and example binaries.
            for dir in home.root.ancestors().take(4) {
                dirs.push(dir.join("plugins"));
            }
            if let Ok(cwd) = std::env::current_dir() {
                dirs.push(cwd.join("plugins"));
            }
        }
    }
    for var in ["CommonProgramFiles", "CommonProgramW6432"] {
        if let Ok(p) = std::env::var(var) {
            dirs.push(PathBuf::from(p).join("VST3"));
        }
    }
    if let Ok(p) = std::env::var("LOCALAPPDATA") {
        dirs.push(PathBuf::from(p).join("Programs").join("Common").join("VST3"));
    }
    let mut seen: Vec<PathBuf> = Vec::new();
    dirs.retain(|d| {
        let c = d.canonicalize().unwrap_or(d.clone());
        let new = d.is_dir() && !seen.contains(&c);
        seen.push(c);
        new
    });
    dirs
}

fn is_vst3(p: &Path) -> bool {
    p.extension().is_some_and(|x| x.eq_ignore_ascii_case("vst3"))
}

fn collect(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if is_vst3(&p) {
            out.push(p);
        } else if p.is_dir() && depth > 0 {
            collect(&p, depth - 1, out);
        }
    }
}

/// Every effect and instrument in `dirs` (bundles may sit in vendor sub-folders), with the
/// bundles that failed to load and why.
pub fn scan(dirs: &[PathBuf]) -> (Vec<PluginInfo>, Vec<(PathBuf, String)>) {
    let mut bundles = Vec::new();
    for d in dirs {
        collect(d, 3, &mut bundles);
    }
    let mut found = Vec::new();
    let mut failed = Vec::new();
    for b in bundles {
        match scan_path(&b) {
            Ok(list) => found.extend(list),
            Err(e) => failed.push((b, e)),
        }
    }
    (found, failed)
}

#[cfg(windows)]
mod lib {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    use vst3::ComPtr;
    use vst3::Steinberg::IPluginFactory;
    use windows_sys::Win32::Foundation::HMODULE;
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW};

    pub struct Library(HMODULE);

    type GetFactory = unsafe extern "system" fn() -> *mut IPluginFactory;
    type InitDll = unsafe extern "system" fn() -> bool;
    type ExitDll = unsafe extern "system" fn() -> bool;

    impl Library {
        pub fn open(path: &Path) -> Result<Self, String> {
            let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
            // altered search path: the plugin's own folder is searched for its DLLs
            let h = unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH) };
            if h.is_null() {
                let err = std::io::Error::last_os_error();
                return Err(format!("can't load {}: {err}", path.display()));
            }
            Ok(Self(h))
        }

        pub unsafe fn factory(&self) -> Result<ComPtr<IPluginFactory>, String> {
            unsafe {
                if let Some(init) = GetProcAddress(self.0, c"InitDll".as_ptr() as *const u8) {
                    let init: InitDll = std::mem::transmute(init);
                    if !init() {
                        return Err("the plugin's InitDll failed".into());
                    }
                }
                let get = GetProcAddress(self.0, c"GetPluginFactory".as_ptr() as *const u8).ok_or("not a VST3 module (no GetPluginFactory)")?;
                let get: GetFactory = std::mem::transmute(get);
                // GetPluginFactory hands over a reference
                ComPtr::from_raw(get()).ok_or_else(|| "the plugin returned no factory".to_owned())
            }
        }

        /// The module's own clean-up, if it has one (the library stays loaded).
        pub unsafe fn exit(&self) {
            unsafe {
                if let Some(f) = GetProcAddress(self.0, c"ExitDll".as_ptr() as *const u8) {
                    let f: ExitDll = std::mem::transmute(f);
                    f();
                }
            }
        }
    }
}

#[cfg(not(windows))]
mod lib {
    use std::path::Path;

    use vst3::ComPtr;
    use vst3::Steinberg::IPluginFactory;

    pub struct Library;

    impl Library {
        pub fn open(path: &Path) -> Result<Self, String> {
            Err(format!("loading {} needs Windows", path.display()))
        }
        pub unsafe fn factory(&self) -> Result<ComPtr<IPluginFactory>, String> {
            Err("unsupported".into())
        }
        pub unsafe fn exit(&self) {}
    }
}
