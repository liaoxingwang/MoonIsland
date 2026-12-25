//! Pinning a screenshot to the desktop: a borderless, always-on-top picture
//! that can be dragged around and dismissed with a right click or double click.
//! Pins are kept in `data\pins.json` and shown again after a restart.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, HDC, HGDIOBJ,
    ReleaseDC, SelectObject, ValidateRect,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, GetSystemMetrics, GetWindowLongPtrW, GetWindowRect, HWND_TOPMOST, PostQuitMessage, RegisterClassW,
    SetWindowLongPtrW, SetWindowPos, SWP_NOMOVE, SWP_NOSIZE, SWP_NOACTIVATE, SWP_NOZORDER, TranslateMessage, ULW_ALPHA, UpdateLayeredWindow, WINDOW_LONG_PTR_INDEX, WM_DESTROY,
    WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_RBUTTONUP, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE, WNDCLASSW,
    CS_DBLCLKS, CS_HREDRAW, CS_VREDRAW,
};
use windows::core::{PCWSTR, Error, w};

use crate::log;
use crate::render::picture;

const CLASS: PCWSTR = w!("MoonIslandPin");
const MAX_EDGE: u32 = 1600;
const MARGIN: i32 = 24;
#[derive(Clone, Debug, Serialize, Deserialize)]
struct PinEntry {
    file: String,
    /// -1: put it in the bottom-right corner.
    x: i32,
    y: i32,
}

struct Drag {
    start: POINT,
    origin: POINT,
    moving: bool,
    entry: PinEntry,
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

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let drag_ptr = unsafe { GetWindowLongPtrW(hwnd, index()) } as *mut Drag;
    match msg {
        WM_LBUTTONDOWN => {
            if let Some(d) = unsafe { drag_ptr.as_mut() } {
                d.start = POINT { x: (lparam.0 & 0xFFFF) as i16 as i32, y: ((lparam.0 >> 16) & 0xFFFF) as i16 as i32 };
                let mut r = RECT::default();
                let _ = unsafe { GetWindowRect(hwnd, &mut r) };
                d.origin = POINT { x: r.left, y: r.top };
                d.moving = true;
                unsafe { SetCapture(hwnd) };
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => unsafe {
            if let Some(d) = drag_ptr.as_mut() {
                if d.moving {
                    let x = (lparam.0 & 0xFFFF) as i16 as i32;
                    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                    let _ = SetWindowPos(hwnd, None, d.origin.x + x - d.start.x, d.origin.y + y - d.start.y, 0, 0, SWP_NOSIZE | SWP_NOZORDER);
                }
            }
            LRESULT(0)
        },
        WM_LBUTTONUP | WM_RBUTTONUP => {
            if let Some(d) = unsafe { drag_ptr.as_mut() } {
                if d.moving && msg == WM_LBUTTONUP {
                    let mut r = RECT::default();
                    let _ = unsafe { GetWindowRect(hwnd, &mut r) };
                    move_pin(&d.entry.file, r.left, r.top);
                }
                d.moving = false;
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
        WM_PAINT => {
            // Layered window paints through UpdateLayeredWindow.
            unsafe { let _ = ValidateRect(Some(hwnd), None); };
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe {
                if !drag_ptr.is_null() {
                    let d = Box::from_raw(drag_ptr);
                    remove_pin(&d.entry.file);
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
    let file = PathBuf::from(&entry.file);
    let wic = picture::factory().map_err(|e| e.message().to_string())?;
    let src = picture::open(&wic, &file).map_err(|e| e.message().to_string())?;
    let (mut w, mut h, mut px) = picture::pixels(&wic, &src, MAX_EDGE).map_err(|e| e.message().to_string())?;

    let screen_w = unsafe { GetSystemMetrics(windows::Win32::UI::WindowsAndMessaging::SM_CXSCREEN) }.max(1) as u32;
    let screen_h = unsafe { GetSystemMetrics(windows::Win32::UI::WindowsAndMessaging::SM_CYSCREEN) }.max(1) as u32;
    let max_w = (screen_w * 3 / 4).max(200);
    let max_h = (screen_h * 3 / 4).max(200);
    if w > max_w || h > max_h {
        let k = (max_w as f32 / w as f32).min(max_h as f32 / h as f32);
        let (nw, nh) = (((w as f32 * k) as u32).max(1), ((h as f32 * k) as u32).max(1));
        let (_, _, scaled_px) = unsafe {
            let scaled = wic.CreateBitmapScaler().map_err(|e| e.message().to_string())?;
            scaled.Initialize(&src, nw, nh, windows::Win32::Graphics::Imaging::WICBitmapInterpolationModeFant).map_err(|e| e.message().to_string())?;
            picture::pixels(&wic, &scaled, MAX_EDGE).map_err(|e| e.message().to_string())?
        };
        (w, h, px) = (nw, nh, scaled_px);
    }

    let instance = unsafe { windows::Win32::System::LibraryLoader::GetModuleHandleW(None).unwrap_or_default() };
    let class = WNDCLASSW {
        lpfnWndProc: Some(proc),
        hInstance: instance.into(),
        lpszClassName: CLASS,
        style: CS_DBLCLKS | CS_HREDRAW | CS_VREDRAW,
        cbWndExtra: std::mem::size_of::<usize>() as i32,
        ..Default::default()
    };
    unsafe {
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
        let mut bits = std::ptr::null_mut();
        let bmp = CreateDIBSection(Some(mem), &info, DIB_RGB_COLORS, &mut bits, None, 0).map_err(|e| e.message().to_string())?;
        ReleaseDC(None, screen);
        if bits.is_null() {
            let _ = DestroyWindow(hwnd);
            remove_pin(&entry.file);
            return Err("could not create the picture surface".into());
        }
        let old = SelectObject(mem, HGDIOBJ(bmp.0));
        std::ptr::copy_nonoverlapping(px.as_ptr(), bits.cast::<u8>(), px.len());
        let x = if entry.x >= 0 { entry.x } else { (screen_w as i32 - w as i32 - MARGIN).max(MARGIN) };
        let y = if entry.y >= 0 { entry.y } else { (screen_h as i32 - h as i32 - MARGIN).max(MARGIN) };
        let pt = POINT { x, y };
        let size = SIZE { cx: w as i32, cy: h as i32 };
        let zero = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
        UpdateLayeredWindow(
            hwnd,
            None,
            Some(std::ptr::addr_of!(pt)),
            Some(std::ptr::addr_of!(size)),
            Some(HDC(mem.0)),
            Some(std::ptr::addr_of!(zero)),
            COLORREF(0),
            Some(std::ptr::addr_of!(blend)),
            ULW_ALPHA,
        )
        .map_err(|e| {
            let _ = DestroyWindow(hwnd);
            remove_pin(&entry.file);
            e.message().to_string()
        })?;
        SelectObject(mem, old);
        let _ = DeleteObject(HGDIOBJ(bmp.0));
        let _ = DeleteDC(mem);
        SetWindowLongPtrW(
            hwnd,
            index(),
            Box::into_raw(Box::new(Drag { start: POINT::default(), origin: POINT::default(), moving: false, entry: entry.clone() })) as isize,
        );
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE);
        log::debug(&format!("pin: shown {w}x{h} at {x},{y}"));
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
    let entry = PinEntry { file: saved.to_string_lossy().into_owned(), x: -1, y: -1 };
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
