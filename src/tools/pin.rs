//! Pinning a screenshot to the desktop: a borderless, always-on-top picture
//! that can be dragged around and dismissed with a right click or double click.

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, HDC, HGDIOBJ,
    ReleaseDC, SelectObject, ValidateRect,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, GetSystemMetrics, GetWindowLongPtrW, HWND_TOPMOST, PostQuitMessage, RegisterClassW,
    SetCursorPos, SetWindowLongPtrW, SetWindowPos, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, TranslateMessage, ULW_ALPHA, UpdateLayeredWindow, WINDOW_LONG_PTR_INDEX, WM_DESTROY,
    WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_RBUTTONUP, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WNDCLASSW, CS_HREDRAW, CS_VREDRAW,
};
use windows::core::{PCWSTR, Error, w};

use crate::log;
use crate::render::picture;

const CLASS: PCWSTR = w!("MoonIslandPin");
const MAX_EDGE: u32 = 1600;
const MARGIN: i32 = 24;

struct Drag {
    start: POINT,
    origin: POINT,
    moving: bool,
}

fn index() -> WINDOW_LONG_PTR_INDEX {
    WINDOW_LONG_PTR_INDEX(0)
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let drag_ptr = unsafe { GetWindowLongPtrW(hwnd, index()) } as *mut Drag;
    match msg {
        WM_LBUTTONDOWN => {
            if let Some(d) = unsafe { drag_ptr.as_mut() } {
                d.start = POINT { x: (lparam.0 & 0xFFFF) as i16 as i32, y: ((lparam.0 >> 16) & 0xFFFF) as i16 as i32 };
                let mut r = RECT::default();
                let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowRect(hwnd, &mut r) };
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
                    drop(Box::from_raw(drag_ptr));
                    SetWindowLongPtrW(hwnd, index(), 0);
                }
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn show(file: PathBuf) -> Result<(), String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let result = show_inner(&file);
        CoUninitialize();
        result
    }
}

fn show_inner(file: &Path) -> Result<(), String> {
    let wic = picture::factory().map_err(|e| e.message().to_string())?;
    let src = picture::open(&wic, file).map_err(|e| e.message().to_string())?;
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
        style: CS_HREDRAW | CS_VREDRAW,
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
            WS_POPUP,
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
            return Err("could not create the picture surface".into());
        }
        let old = SelectObject(mem, HGDIOBJ(bmp.0));
        std::ptr::copy_nonoverlapping(px.as_ptr(), bits.cast::<u8>(), px.len());
        let x = (screen_w as i32 - w as i32 - MARGIN).max(MARGIN);
        let y = (screen_h as i32 - h as i32 - MARGIN).max(MARGIN);
        let pt = POINT { x, y };
        let size = SIZE { cx: w as i32, cy: h as i32 };
        let zero = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
        let _ = UpdateLayeredWindow(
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
        SetWindowLongPtrW(
            hwnd,
            index(),
            Box::into_raw(Box::new(Drag { start: POINT::default(), origin: POINT::default(), moving: false })) as isize,
        );
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOSIZE | SWP_NOMOVE);
        let _ = SetCursorPos(x + w as i32 / 2, y + h as i32 / 2);
        let mut msg = windows::Win32::UI::WindowsAndMessaging::MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).into() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}

/// Opens a desktop pin for `file` on its own thread (right click to close).
pub fn pin_file(file: PathBuf) {
    crate::net::spawn("pin", move || {
        if let Err(e) = show(file) {
            log::error(&format!("pin: {e}"));
        }
    });
}
