//! The project's own icon for every window, including the one Windows'
//! native taskbar shows. Resolving it here (instead of relying on Explorer's
//! icon cache) means the native taskbar button always carries the moon logo.

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    SetCurrentProcessExplicitAppUserModelID, SHCNE_ASSOCCHANGED, SHCNE_UPDATEITEM, SHCNF_FLUSH,
    SHCNF_IDLIST, SHCNF_PATHW, SHChangeNotify,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, HICON, IMAGE_ICON, LR_DEFAULTCOLOR, LoadImageW, SM_CXICON, SM_CXSMICON, SM_CYICON,
    SM_CYSMICON, SendMessageW, WM_SETICON,
};
use windows::core::{w, PCWSTR};

/// Icon resource 1, as compiled from `res/moonisland.ico` by `res/app.rc`.
const RESOURCE: PCWSTR = PCWSTR(1 as *const u16);

/// An explicit application identity. Explorer keys its taskbar icon cache on
/// the executable path; an older install can leave a grey placeholder for that
/// path forever. An explicit id makes the taskbar resolve the button as our
/// app and read the icon from the window (see `set`) instead of that stale
/// per-path entry. Must run before the first window is created.
pub fn identify() {
    unsafe {
        let _ = SetCurrentProcessExplicitAppUserModelID(w!("MoonIsland.Desktop"));
    }
}

/// The icon at `(width, height)`, straight from our own resources.
pub fn load(size: (i32, i32)) -> Option<HICON> {
    unsafe {
        let inst = GetModuleHandleW(None).ok()?;
        LoadImageW(Some(inst.into()), RESOURCE, IMAGE_ICON, size.0, size.1, LR_DEFAULTCOLOR)
            .ok()
            .map(|h| HICON(h.0))
    }
}

/// The large and small icons a window class should register.
pub fn class_icons() -> (HICON, HICON) {
    let big = load((unsafe { GetSystemMetrics(SM_CXICON) }, unsafe { GetSystemMetrics(SM_CYICON) })).unwrap_or_default();
    let small = load((unsafe { GetSystemMetrics(SM_CXSMICON) }, unsafe { GetSystemMetrics(SM_CYSMICON) })).unwrap_or_default();
    (big, small)
}

/// Puts our icons on a window itself, not just its class: Windows' taskbar
/// reads `WM_GETICON` first when it builds a button.
pub fn set(hwnd: HWND) {
    let (big, small) = class_icons();
    unsafe {
        if !big.is_invalid() {
            let _ = SendMessageW(hwnd, WM_SETICON, Some(WPARAM(1)), Some(LPARAM(big.0 as isize)));
        }
        if !small.is_invalid() {
            let _ = SendMessageW(hwnd, WM_SETICON, Some(WPARAM(0)), Some(LPARAM(small.0 as isize)));
        }
    }
}

/// Lets Explorer pick up our icon instead of a stale cached grey tile.
pub fn refresh_shell_icons() {
    unsafe {
        // Tell the shell the exact executable changed, then flush the
        // association/icon cache so a taskbar button built from an older
        // install cannot keep its placeholder.
        if let Ok(exe) = std::env::current_exe() {
            let wide: Vec<u16> = exe.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
            SHChangeNotify(SHCNE_UPDATEITEM, SHCNF_PATHW | SHCNF_FLUSH, Some(wide.as_ptr().cast()), None);
        }
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST | SHCNF_FLUSH, None, None);
    }
}
