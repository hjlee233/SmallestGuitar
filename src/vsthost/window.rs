//! A plugin's own editor in a window of its own (Win32).
//!
//! The window is made on the UI thread; miniquad's message loop pumps every
//! window of the thread, so the editor stays alive without a loop of its own.

use std::cell::Cell;
use std::os::windows::ffi::OsStrExt;
use std::sync::atomic::{AtomicBool, Ordering};

use vst3::Steinberg::{IPlugFrame, IPlugFrameTrait, IPlugView, IPlugViewTrait, ViewRect, kPlatformTypeHWND, kResultFalse, kResultOk, tresult};
use vst3::{Class, ComPtr, ComWrapper};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::plugin::Plugin;

const CLASS: &str = "SmallestGuitarPluginView";

fn wide(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

/// What the window procedure needs, behind GWLP_USERDATA.
struct WinState {
    closed: AtomicBool,
    view: Cell<*mut IPlugView>,
    /// Inside our own resize: don't echo WM_SIZE back to the view.
    resizing: Cell<bool>,
}

struct Frame {
    hwnd: Cell<HWND>,
    state: *const WinState,
}

impl Class for Frame {
    type Interfaces = (IPlugFrame,);
}

fn outer_size(hwnd: HWND, w: i32, h: i32) -> (i32, i32) {
    let mut r = RECT { left: 0, top: 0, right: w, bottom: h };
    unsafe {
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        AdjustWindowRectEx(&mut r, style, 0, ex);
    }
    (r.right - r.left, r.bottom - r.top)
}

impl IPlugFrameTrait for Frame {
    unsafe fn resizeView(&self, view: *mut IPlugView, new_size: *mut ViewRect) -> tresult {
        if view.is_null() || new_size.is_null() {
            return kResultFalse;
        }
        unsafe {
            let r = *new_size;
            let hwnd = self.hwnd.get();
            let st = &*self.state;
            st.resizing.set(true);
            let (w, h) = outer_size(hwnd, r.right - r.left, r.bottom - r.top);
            SetWindowPos(hwnd, std::ptr::null_mut(), 0, 0, w, h, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
            if let Some(v) = vst3::ComRef::from_raw(view) {
                v.onSize(new_size);
            }
            st.resizing.set(false);
        }
        kResultOk
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        let st = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const WinState;
        if !st.is_null() {
            let st = &*st;
            match msg {
                WM_CLOSE => {
                    // the owner tears it down on its next frame
                    st.closed.store(true, Ordering::Relaxed);
                    ShowWindow(hwnd, SW_HIDE);
                    return 0;
                }
                WM_SIZE if !st.resizing.get() => {
                    if let Some(v) = vst3::ComRef::from_raw(st.view.get()) {
                        let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
                        GetClientRect(hwnd, &mut rc);
                        let mut vr = ViewRect { left: 0, top: 0, right: rc.right, bottom: rc.bottom };
                        if v.canResize() == kResultOk {
                            v.checkSizeConstraint(&mut vr);
                            v.onSize(&mut vr);
                        }
                    }
                }
                _ => {}
            }
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}

// A plugin whose window can't paint (an OpenGL editor while the screen is
// locked, say) never validates it, so WM_PAINT comes back forever and the
// app's message loop - which drains the queue before each frame - never
// gets out. While editors are open, a hook on this thread watches for that:
// an editor window asking to paint again while the app hasn't had a frame
// for a while gets validated and the paint dropped.

/// No frame for this long means the message loop is stuck.
const STALLED_MS: u128 = 200;

thread_local! {
    static HOOK: Cell<HHOOK> = const { Cell::new(std::ptr::null_mut()) };
    static EDITORS: std::cell::RefCell<Vec<HWND>> = const { std::cell::RefCell::new(Vec::new()) };
    static LAST_FRAME: Cell<Option<std::time::Instant>> = const { Cell::new(None) };
}

fn is_editor(hwnd: HWND) -> bool {
    EDITORS.with(|e| e.borrow().iter().any(|&w| w == hwnd || unsafe { IsChild(w, hwnd) } != 0))
}

unsafe extern "system" fn watch_paints(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if code >= 0 && wp == PM_REMOVE as WPARAM && lp != 0 {
            let msg = &mut *(lp as *mut MSG);
            let stalled = LAST_FRAME.get().is_some_and(|t| t.elapsed().as_millis() > STALLED_MS);
            if msg.message == WM_PAINT && stalled && is_editor(msg.hwnd) {
                windows_sys::Win32::Graphics::Gdi::ValidateRect(msg.hwnd, std::ptr::null());
                msg.message = WM_NULL;
            }
        }
        CallNextHookEx(std::ptr::null_mut(), code, wp, lp)
    }
}

fn watch(hwnd: HWND) {
    LAST_FRAME.set(Some(std::time::Instant::now()));
    EDITORS.with(|e| e.borrow_mut().push(hwnd));
    HOOK.with(|h| {
        if h.get().is_null() {
            unsafe {
                let thread = GetWindowThreadProcessId(hwnd, std::ptr::null_mut());
                h.set(SetWindowsHookExW(WH_GETMESSAGE, Some(watch_paints), std::ptr::null_mut(), thread));
            }
        }
    });
}

fn unwatch(hwnd: HWND) {
    let none_left = EDITORS.with(|e| {
        let mut e = e.borrow_mut();
        e.retain(|&w| w != hwnd);
        e.is_empty()
    });
    if none_left {
        HOOK.with(|h| {
            if !h.get().is_null() {
                unsafe { UnhookWindowsHookEx(h.get()) };
                h.set(std::ptr::null_mut());
            }
        });
    }
}

fn register_class() {
    static DONE: std::sync::Once = std::sync::Once::new();
    DONE.call_once(|| unsafe {
        let name = wide(CLASS);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: GetModuleHandleW(std::ptr::null()),
            hIcon: std::ptr::null_mut(),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: name.as_ptr(),
            hIconSm: std::ptr::null_mut(),
        };
        RegisterClassExW(&wc);
        // the class name must outlive the class
        std::mem::forget(name);
    });
}

/// An open plugin editor.
pub struct EditorWindow {
    hwnd: HWND,
    view: ComPtr<IPlugView>,
    _frame: ComWrapper<Frame>,
    state: Box<WinState>,
}

impl EditorWindow {
    pub fn open(plugin: &Plugin, title: &str) -> Result<Self, String> {
        let view = plugin.create_view().ok_or("this plugin has no editor")?;
        unsafe {
            if view.isPlatformTypeSupported(kPlatformTypeHWND) != kResultOk {
                return Err("the editor doesn't support Windows windows".into());
            }
            register_class();
            let mut size = ViewRect { left: 0, top: 0, right: 400, bottom: 300 };
            view.getSize(&mut size);
            let (w, h) = ((size.right - size.left).max(100), (size.bottom - size.top).max(60));
            let resizable = view.canResize() == kResultOk;
            let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | if resizable { WS_THICKFRAME | WS_MAXIMIZEBOX } else { 0 };
            let mut r = RECT { left: 0, top: 0, right: w, bottom: h };
            AdjustWindowRectEx(&mut r, style, 0, 0);
            let owner = GetForegroundWindow();
            let class = wide(CLASS);
            let t = wide(title);
            let hwnd = CreateWindowExW(
                0,
                class.as_ptr(),
                t.as_ptr(),
                style,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                r.right - r.left,
                r.bottom - r.top,
                owner,
                std::ptr::null_mut(),
                GetModuleHandleW(std::ptr::null()),
                std::ptr::null(),
            );
            if hwnd.is_null() {
                return Err(format!("can't make a window: {}", std::io::Error::last_os_error()));
            }
            let state = Box::new(WinState { closed: AtomicBool::new(false), view: Cell::new(view.as_ptr()), resizing: Cell::new(false) });
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, &*state as *const WinState as isize);
            let frame = ComWrapper::new(Frame { hwnd: Cell::new(hwnd), state: &*state });
            if let Some(f) = frame.to_com_ptr::<IPlugFrame>() {
                view.setFrame(f.as_ptr());
            }
            if view.attached(hwnd as *mut std::ffi::c_void, kPlatformTypeHWND) != kResultOk {
                view.setFrame(std::ptr::null_mut());
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                DestroyWindow(hwnd);
                return Err("the editor wouldn't open".into());
            }
            // some editors settle their size only once attached
            let mut now = ViewRect { left: 0, top: 0, right: 0, bottom: 0 };
            if view.getSize(&mut now) == kResultOk {
                let (nw, nh) = (now.right - now.left, now.bottom - now.top);
                let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
                GetClientRect(hwnd, &mut rc);
                if nw > 0 && nh > 0 && (nw != rc.right || nh != rc.bottom) {
                    state.resizing.set(true);
                    let (ow, oh) = outer_size(hwnd, nw, nh);
                    SetWindowPos(hwnd, std::ptr::null_mut(), 0, 0, ow, oh, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
                    state.resizing.set(false);
                }
            }
            watch(hwnd);
            ShowWindow(hwnd, SW_SHOW);
            Ok(Self { hwnd, view, _frame: frame, state })
        }
    }

    /// False once the player closed the window.
    pub fn is_open(&self) -> bool {
        !self.state.closed.load(Ordering::Relaxed)
    }

    /// The window handle (for tools that capture it).
    pub fn hwnd(&self) -> isize {
        self.hwnd as isize
    }

    /// Call once per frame of the app's loop while editors may be open: an
    /// editor that can't paint then can't hold the loop up.
    pub fn new_frame() {
        LAST_FRAME.set(Some(std::time::Instant::now()));
    }

    pub fn focus(&self) {
        unsafe {
            ShowWindow(self.hwnd, SW_SHOW);
            SetForegroundWindow(self.hwnd);
        }
    }
}

impl Drop for EditorWindow {
    fn drop(&mut self) {
        unsafe {
            self.view.removed();
            self.view.setFrame(std::ptr::null_mut());
            self.state.view.set(std::ptr::null_mut());
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
            DestroyWindow(self.hwnd);
        }
        unwatch(self.hwnd);
    }
}
