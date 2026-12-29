//! Open each VST3 effect's own editor the way the guitar does, let it draw
//! for a moment, and save a picture of it (BMP) - a check that plugin
//! windows work without clicking through the app.
//!
//! cargo run --release --example vst_editor_probe -- <out dir> [name filter]

#[cfg(windows)]
fn main() {
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    use smallest_guitar::vsthost::{EditorWindow, Plugin, default_dirs, scan};
    use windows_sys::Win32::Foundation::{HWND, RECT};
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    let mut args = std::env::args().skip(1);
    let out = PathBuf::from(args.next().unwrap_or_else(|| ".".into()));
    let filter = args.next().unwrap_or_default().to_lowercase();
    let (found, _) = scan(&default_dirs());
    for info in found.iter().filter(|i| i.name.to_lowercase().contains(&filter)) {
        let mut p = match Plugin::load(info) {
            Ok(p) => p,
            Err(e) => {
                println!("{}: {e}", info.name);
                continue;
            }
        };
        let _proc = p.activate(48000.0);
        let w = match EditorWindow::open(&p, &info.name) {
            Ok(w) => w,
            Err(e) => {
                println!("{}: no editor: {e}", info.name);
                continue;
            }
        };
        let hwnd = w.hwnd() as HWND;
        unsafe {
            // on top without taking the focus, so the screen shows it
            SetWindowPos(hwnd, HWND_TOPMOST, 40, 40, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
            let until = Instant::now() + Duration::from_millis(1500);
            let mut msg: MSG = std::mem::zeroed();
            while Instant::now() < until {
                // what the guitar's loop does each frame
                EditorWindow::new_frame();
                while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            GetWindowRect(hwnd, &mut r);
            let (wd, ht) = (r.right - r.left, r.bottom - r.top);
            let child = GetWindow(hwnd, GW_CHILD);
            let mut cr = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            GetClientRect(hwnd, &mut cr);
            let mut chr = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            if !child.is_null() {
                GetWindowRect(child, &mut chr);
            }
            println!("  client {}x{}, editor's own window {}x{}", cr.right, cr.bottom, chr.right - chr.left, chr.bottom - chr.top);
            println!(
                "{}: editor open, window {}x{} at {},{} visible {} iconic {} child {:?} child visible {}",
                info.name,
                wd,
                ht,
                r.left,
                r.top,
                IsWindowVisible(hwnd),
                IsIconic(hwnd),
                child,
                if child.is_null() { 0 } else { IsWindowVisible(child) }
            );
            // grab the screen under the window
            let screen = GetDC(std::ptr::null_mut());
            let mem = CreateCompatibleDC(screen);
            let bmp = CreateCompatibleBitmap(screen, wd, ht);
            let old = SelectObject(mem, bmp);
            BitBlt(mem, 0, 0, wd, ht, screen, r.left, r.top, SRCCOPY);
            let mut bi: BITMAPINFO = std::mem::zeroed();
            bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            bi.bmiHeader.biWidth = wd;
            bi.bmiHeader.biHeight = -ht;
            bi.bmiHeader.biPlanes = 1;
            bi.bmiHeader.biBitCount = 32;
            let mut px = vec![0u8; (wd * ht * 4) as usize];
            GetDIBits(mem, bmp, 0, ht as u32, px.as_mut_ptr() as *mut _, &mut bi, DIB_RGB_COLORS);
            SelectObject(mem, old);
            DeleteObject(bmp);
            DeleteDC(mem);
            ReleaseDC(std::ptr::null_mut(), screen);
            // BMP: file header + info header + top-down 32-bit pixels
            let mut f = Vec::with_capacity(54 + px.len());
            let size = 54 + px.len() as u32;
            f.extend_from_slice(b"BM");
            f.extend_from_slice(&size.to_le_bytes());
            f.extend_from_slice(&[0; 4]);
            f.extend_from_slice(&54u32.to_le_bytes());
            f.extend_from_slice(&40u32.to_le_bytes());
            f.extend_from_slice(&wd.to_le_bytes());
            f.extend_from_slice(&(-ht).to_le_bytes());
            f.extend_from_slice(&1u16.to_le_bytes());
            f.extend_from_slice(&32u16.to_le_bytes());
            f.extend_from_slice(&[0; 24]);
            f.extend_from_slice(&px);
            let name: String = info.name.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
            let _ = std::fs::write(out.join(format!("ed_{name}.bmp")), f);
        }
        drop(w);
        drop(_proc);
        p.deactivate();
    }
}

#[cfg(not(windows))]
fn main() {
    println!("plugin editors need Windows");
}
