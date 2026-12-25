//! Pinning a screenshot to the desktop: a borderless, always-on-top picture
//! that can be dragged, wheel-zoomed and dismissed with a right click or a
//! double click. Pins are kept in `data\pins.json` and shown again after a
//! restart at the same place and size.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, HDC, HGDIOBJ,
    ReleaseDC, SelectObject, ValidateRect,
};
use windows::Win32::Graphics::Imaging::{
    GUID_WICPixelFormat32bppPBGRA, IWICBitmapSource, IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeMedianCut,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    CS_DBLCLKS, CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, GetSystemMetrics, GetWindowLongPtrW, GetWindowRect, HWND_TOPMOST,
    PostQuitMessage, RegisterClassW, SM_CXSCREEN, SM_CYSCREEN, SetWindowLongPtrW, SetWindowPos, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, TranslateMessage, ULW_ALPHA, UpdateLayeredWindow,
    WINDOW_LONG_PTR_INDEX, WM_DESTROY, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT, WM_RBUTTONUP, WNDCLASSW, WS_EX_LAYERED, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
};
use windows::core::{Error, Interface, PCWSTR, w};

use crate::log;
use crate::render::picture;

const CLASS: PCWSTR = w!("MoonIslandPin");
const MAX_EDGE: u32 = 1600;
const MARGIN: i32 = 24;
/// Wheel zoom: one notch is 10%, no smaller than a fifth nor bigger than 4x.
const WHEEL_STEP: f32 = 1.1;
const MIN_SCALE: f32 = 0.2;
const MAX_SCALE: f32 = 4.0;
const MIN_EDGE: i32 = 48;

fn unit_scale() -> f32 {
    1.0
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct PinEntry {
    file: String,
    /// -1: put it in the bottom-right corner.
    x: i32,
    y: i32,
    /// Wheel zoom, kept across restarts. Pins saved before it existed are 1.0.
    #[serde(default = "unit_scale")]
    scale: f32,
}

/// Everything the window needs to redraw itself at another size.
struct State {
    entry: PinEntry,
    wic: IWICImagingFactory,
    src: IWICBitmapSource,
    /// The picture's own size; wheel zoom is relative to this.
    base: (u32, u32),
    scale: f32,
    w: u32,
    h: u32,
    x: i32,
    y: i32,
    screen: (i32, i32),
    /// Where the pointer went down, and where the window was then.
    pressed: Option<(POINT, POINT)>,
}

fn index() -> WINDOW_LONG_PTR_INDEX {
    WINDOW_LONG_PTR_INDEX(0)
}

fn pins_file() -> Option<PathBuf> {
    Some(crate::config::data_dir().join("pins.json"))
}

fn read_entries() -> Vec<PinEntry> {
    let Some(file) = pins_file() else { return Vec::new() };
    std::fs::read(&file)
        .ok()
        .and_then(|b| serde_json::from_slice::<Vec<PinEntry>>(&b).ok())
        .unwrap_or_default()
}

fn write_entries(entries: &[PinEntry]) {
    let Some(file) = pins_file() else { return };
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(bytes) = serde_json::to_vec_pretty(entries) {
        if let Err(e) = std::fs::write(&file, bytes) {
            log::error(&format!("pin: save failed: {e}"));
        }
    }
}

fn remove_pin(file: &str) {
    let entries: Vec<PinEntry> = read_entries().into_iter().filter(|e| e.file != file).collect();
    write_entries(&entries);
}

fn move_pin(file: &str, x: i32, y: i32) {
    let mut entries = read_entries();
    if let Some(e) = entries.iter_mut().find(|e| e.file == file) {
        e.x = x;
        e.y = y;
        write_entries(&entries);
    }
}

fn zoom_pin(file: &str, scale: f32, x: i32, y: i32) {
    let mut entries = read_entries();
    if let Some(e) = entries.iter_mut().find(|e| e.file == file) {
        e.scale = scale;
        e.x = x;
        e.y = y;
        write_entries(&entries);
    }
}

/// The size `scale` gives `base`, never bigger than `cap`, and the scale
/// actually used (it may have been cut to fit). Pure so it can be tested.
fn sized(base: (u32, u32), scale: f32, cap: (i32, i32)) -> (u32, u32, f32) {
    let (max_w, max_h) = (cap.0.max(MIN_EDGE) as f32, cap.1.max(MIN_EDGE) as f32);
    let s = scale.clamp(MIN_SCALE, MAX_SCALE);
    let k = (max_w / (base.0.max(1) as f32 * s)).min(max_h / (base.1.max(1) as f32 * s)).min(1.0);
    let used = (s * k).clamp(MIN_SCALE, MAX_SCALE);
    let w = (base.0.max(1) as f32 * used).round().max(1.0) as u32;
    let h = (base.1.max(1) as f32 * used).round().max(1.0) as u32;
    (w, h, used)
}

/// The picture as premultiplied BGRA at exactly `w` x `h`, up or down.
fn scaled(wic: &IWICImagingFactory, src: &IWICBitmapSource, w: u32, h: u32) -> Result<Vec<u8>, String> {
    unsafe {
        let scaler = wic.CreateBitmapScaler().map_err(|e| e.message().to_string())?;
        scaler.Initialize(src, w, h, WICBitmapInterpolationModeFant).map_err(|e| e.message().to_string())?;
        let conv = wic.CreateFormatConverter().map_err(|e| e.message().to_string())?;
        conv.Initialize(&scaler, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeMedianCut).map_err(|e| e.message().to_string())?;
        let mut px = vec![0u8; w as usize * h as usize * 4];
        conv.CopyPixels(std::ptr::null(), w * 4, &mut px).map_err(|e| e.message().to_string())?;
        Ok(px)
    }
}

/// Redraws the layered window at a new place and size. `UpdateLayeredWindow`
/// moves and resizes it, so no extra `SetWindowPos` is needed for that.
fn paint(hwnd: HWND, s: &State, x: i32, y: i32, w: u32, h: u32) -> Result<(), String> {
    let px = scaled(&s.wic, &s.src, w, h)?;
    unsafe {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                biHeight: -(h as i32), // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        ReleaseDC(None, screen);
        let mut bits = std::ptr::null_mut();
        let bmp = match CreateDIBSection(Some(mem), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
            Ok(b) => b,
            Err(e) => {
                let _ = DeleteDC(mem);
                return Err(e.message().to_string());
            }
        };
        if bits.is_null() {
            let _ = DeleteDC(mem);
            return Err("could not create the picture surface".into());
        }
        let old = SelectObject(mem, HGDIOBJ(bmp.0));
        std::ptr::copy_nonoverlapping(px.as_ptr(), bits.cast::<u8>(), px.len());
        let pt = POINT { x, y };
        let size = SIZE { cx: w as i32, cy: h as i32 };
        let zero = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
        let done = UpdateLayeredWindow(
            hwnd,
            None,
            Some(std::ptr::addr_of!(pt)),
            Some(std::ptr::addr_of!(size)),
            Some(HDC(mem.0)),
            Some(std::ptr::addr_of!(zero)),
            COLORREF(0),
            Some(std::ptr::addr_of!(blend)),
            ULW_ALPHA,
        );
        SelectObject(mem, old);
        let _ = DeleteObject(HGDIOBJ(bmp.0));
        let _ = DeleteDC(mem);
        done.map_err(|e| e.message().to_string())?;
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE);
        Ok(())
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let state = unsafe { GetWindowLongPtrW(hwnd, index()) } as *mut State;
    let at = || POINT { x: (lparam.0 & 0xFFFF) as i16 as i32, y: ((lparam.0 >> 16) & 0xFFFF) as i16 as i32 };
    match msg {
        WM_LBUTTONDOWN => {
            if let Some(s) = unsafe { state.as_mut() } {
                let mut r = RECT::default();
                let _ = unsafe { GetWindowRect(hwnd, &mut r) };
                s.pressed = Some((at(), POINT { x: r.left, y: r.top }));
                unsafe { SetCapture(hwnd) };
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => unsafe {
            if let Some(s) = state.as_mut()
                && let Some((start, origin)) = s.pressed
            {
                let p = at();
                let _ = SetWindowPos(hwnd, None, origin.x + p.x - start.x, origin.y + p.y - start.y, 0, 0, SWP_NOSIZE | SWP_NOZORDER);
            }
            LRESULT(0)
        },
        WM_LBUTTONUP | WM_RBUTTONUP => {
            if let Some(s) = unsafe { state.as_mut() } {
                if msg == WM_LBUTTONUP && s.pressed.take().is_some() {
                    let mut r = RECT::default();
                    let _ = unsafe { GetWindowRect(hwnd, &mut r) };
                    s.x = r.left;
                    s.y = r.top;
                    move_pin(&s.entry.file, r.left, r.top);
                } else {
                    s.pressed = None;
                }
            }
            unsafe { let _ = ReleaseCapture(); };
            if msg == WM_RBUTTONUP {
                unsafe { let _ = DestroyWindow(hwnd); };
            }
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK => {
            unsafe { let _ = DestroyWindow(hwnd); };
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as i32;
            if delta != 0
                && let Some(s) = unsafe { state.as_mut() }
            {
                let steps = (delta.abs() as f32 / 120.0).max(1.0);
                let factor = if delta > 0 { WHEEL_STEP.powf(steps) } else { 1.0 / WHEEL_STEP.powf(steps) };
                let cap = (s.screen.0 - 2 * MARGIN, s.screen.1 - 2 * MARGIN);
                let (w, h, scale) = sized(s.base, s.scale * factor, cap);
                if (w, h) != (s.w, s.h) {
                    // Grow or shrink around the middle, not a corner.
                    let x = s.x + (s.w as i32 - w as i32) / 2;
                    let y = s.y + (s.h as i32 - h as i32) / 2;
                    if paint(hwnd, s, x, y, w, h).is_ok() {
                        log::debug(&format!("pin: zoom {scale:.2} to {w}x{h}"));
                        s.w = w;
                        s.h = h;
                        s.scale = scale;
                        s.x = x;
                        s.y = y;
                        zoom_pin(&s.entry.file, scale, x, y);
                    }
                }
            }
            LRESULT(0)
        }
        WM_PAINT => {
            // Layered windows paint through UpdateLayeredWindow.
            unsafe { let _ = ValidateRect(Some(hwnd), None); };
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe {
                if !state.is_null() {
                    let s = Box::from_raw(state);
                    remove_pin(&s.entry.file);
                    SetWindowLongPtrW(hwnd, index(), 0);
                }
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn show(entry: PinEntry) -> Result<(), String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let result = show_inner(&entry);
        CoUninitialize();
        result
    }
}

fn show_inner(entry: &PinEntry) -> Result<(), String> {
    unsafe {
        let file = PathBuf::from(&entry.file);
        let wic = picture::factory().map_err(|e| e.message().to_string())?;
        let decoded = picture::open(&wic, &file).map_err(|e| e.message().to_string())?;
        // Decode once into a bounded bitmap: every wheel notch scales that
        // cache, not a 6000-pixel screenshot all over again.
        let (bw, bh, cached) = picture::pixels(&wic, &decoded, MAX_EDGE).map_err(|e| e.message().to_string())?;
        let src: IWICBitmapSource = wic.CreateBitmapFromMemory(bw, bh, &GUID_WICPixelFormat32bppPBGRA, bw * 4, &cached).map_err(|e| e.message().to_string())?.cast().map_err(|e| e.message().to_string())?;
        let base = (bw, bh);
        let screen_w = GetSystemMetrics(SM_CXSCREEN).max(1);
        let screen_h = GetSystemMetrics(SM_CYSCREEN).max(1);
        // A new pin starts no bigger than three quarters of the screen; the
        // wheel may later take it up to the whole screen.
        let (w, h, scale) = sized(base, entry.scale, (screen_w * 3 / 4, screen_h * 3 / 4));

        let instance = windows::Win32::System::LibraryLoader::GetModuleHandleW(None).unwrap_or_default();
        let class = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: instance.into(),
            lpszClassName: CLASS,
            style: CS_DBLCLKS | CS_HREDRAW | CS_VREDRAW,
            cbWndExtra: std::mem::size_of::<usize>() as i32,
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            let err = Error::from_thread();
            if err.code() != windows::Win32::Foundation::ERROR_CLASS_ALREADY_EXISTS.to_hresult() {
                return Err(err.message().to_string());
            }
        }
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED,
            CLASS,
            w!("MoonIsland Pin"),
            WS_POPUP | WS_VISIBLE,
            0,
            0,
            w as i32,
            h as i32,
            None,
            None,
            Some(instance.into()),
            None,
        )
        .map_err(|e| e.message().to_string())?;

        let x = if entry.x >= 0 { entry.x } else { (screen_w - w as i32 - MARGIN).max(MARGIN) };
        let y = if entry.y >= 0 { entry.y } else { (screen_h - h as i32 - MARGIN).max(MARGIN) };
        let mut state = Box::new(State {
            entry: entry.clone(),
            wic,
            src,
            base,
            scale,
            w,
            h,
            x,
            y,
            screen: (screen_w, screen_h),
            pressed: None,
        });
        SetWindowLongPtrW(hwnd, index(), (&mut *state as *mut State) as isize);
        if let Err(e) = paint(hwnd, &state, x, y, w, h) {
            let _ = DestroyWindow(hwnd);
            remove_pin(&entry.file);
            return Err(e);
        }
        std::mem::forget(state); // owned by the window from here on
        log::debug(&format!("pin: shown {w}x{h} at {x},{y} scale {scale:.2}"));
        let mut msg = windows::Win32::UI::WindowsAndMessaging::MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).into() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}

fn spawn_pin(entry: PinEntry) {
    crate::net::spawn("pin", move || {
        if let Err(e) = show(entry) {
            log::error(&format!("pin: {e}"));
        }
    });
}

/// Copies `file` into the pins folder, remembers it, and shows it on the desktop.
pub fn pin_file(file: PathBuf) {
    let dir = crate::config::data_dir().join("pins");
    if let Err(e) = std::fs::create_dir_all(&dir) {
        log::error(&format!("pin: folder failed: {e}"));
        return;
    }
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let saved = dir.join(format!("pin-{stamp}-{}.png", std::process::id()));
    // The screenshot tool or a viewer can hold the source for a moment.
    let mut copied = None;
    for attempt in 0..6 {
        match std::fs::copy(&file, &saved) {
            Ok(_) => {
                copied = Some(());
                break;
            }
            Err(_) if attempt < 5 => std::thread::sleep(std::time::Duration::from_millis(150)),
            Err(e) => {
                log::error(&format!("pin: copy failed: {e}"));
                return;
            }
        }
    }
    if copied.is_none() {
        return;
    }
    let entry = PinEntry { file: saved.to_string_lossy().into_owned(), x: -1, y: -1, scale: 1.0 };
    let mut entries = read_entries();
    entries.push(entry.clone());
    write_entries(&entries);
    spawn_pin(entry);
}

/// Shows the pins saved from earlier sessions again.
pub fn restore() {
    let entries: Vec<PinEntry> = read_entries().into_iter().filter(|e| Path::new(&e.file).is_file()).collect();
    log::debug(&format!("pin: restoring {} pins", entries.len()));
    for entry in entries {
        spawn_pin(entry);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_zoom_stays_in_bounds_and_keeps_the_picture_whole() {
        let base = (800, 600);
        let cap = (1600, 1000);
        let (w, h, s) = sized(base, 1.0, cap);
        assert_eq!((w, h, s), (800, 600, 1.0));
        // Bigger and smaller, with the same shape.
        let (w, h, s) = sized(base, 1.1, cap);
        assert_eq!((w, h), (880, 660));
        assert!((s - 1.1).abs() < 0.001);
        let (w, h, _) = sized(base, 0.5, cap);
        assert_eq!((w, h), (400, 300));
        // Never bigger than the screen, never below the readable minimum,
        // and the scale remembered is the one actually used.
        let (w, h, s) = sized(base, 9.0, cap);
        assert_eq!((w, h), (1333, 1000));
        assert!((s - 5.0 / 3.0).abs() < 0.001);
        assert_eq!(sized(base, 0.01, cap), (160, 120, MIN_SCALE));
    }

    #[test]
    fn old_pins_without_a_scale_are_full_size() {
        let old = r#"[{"file":"D:\\pins\\a.png","x":10,"y":20}]"#;
        let list: Vec<PinEntry> = serde_json::from_str(old).unwrap();
        assert_eq!(list[0].scale, 1.0);
        assert_eq!(list[0].x, 10);
        let with = PinEntry { file: "b.png".into(), x: -1, y: -1, scale: 1.21 };
        let text = serde_json::to_string(&[with]).unwrap();
        let back: Vec<PinEntry> = serde_json::from_str(&text).unwrap();
        assert!((back[0].scale - 1.21).abs() < 0.001);
    }
}
