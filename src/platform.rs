//! Desktop integration: window icons, and the console on Windows.
//!
//! Release builds are GUI programs on Windows (no console window opens when
//! you double-click the exe or a shortcut). When started from a terminal
//! for `--render`, [`attach_console`] reconnects stdout/stderr to it.

use macroquad::miniquad::conf::Icon;

/// Window / taskbar icon from raw RGBA images (16, 32 and 64 px).
pub fn icon(small: &[u8; 1024], medium: &[u8; 4096], big: &[u8; 16384]) -> Icon {
    Icon { small: *small, medium: *medium, big: *big }
}

/// Print to the terminal we were started from, if any. Does nothing when the
/// output is already connected (e.g. under `cargo run`) or in debug builds.
pub fn attach_console() {
    #[cfg(all(windows, not(debug_assertions)))]
    {
        const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
        const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
        unsafe extern "system" {
            fn GetStdHandle(which: u32) -> *mut core::ffi::c_void;
            fn AttachConsole(pid: u32) -> i32;
        }
        unsafe {
            if GetStdHandle(STD_OUTPUT_HANDLE).is_null() {
                AttachConsole(ATTACH_PARENT_PROCESS);
            }
        }
    }
}
