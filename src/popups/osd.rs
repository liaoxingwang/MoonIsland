//! Keeps Windows' own volume and brightness popup away while the notch
//! shows the same thing.
//!
//! Most volume keys never reach Windows (see `volume_keys`), but a headset,
//! a touchpad gesture or the brightness keys still bring up its popup: a
//! small Explorer window near the bottom of the screen. It is hidden as it
//! comes, and only while the notch shows a level itself, so every other use
//! of that window (aeroplane mode, for one) stays.
//!
//! Windows 10 and Windows 11 give that window different class names, and it
//! can belong to a helper process rather than Explorer, so the watch listens
//! to every process and the island sweeps the same windows every 100 ms
//! while its own popup is up. A missed WinEvent is then hidden at once.

use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};

use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_OBJECT_SHOW, EnumWindows, FindWindowW, GetClassNameW, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible, OBJID_WINDOW, SW_HIDE,
    ShowWindowAsync, WINEVENT_OUTOFCONTEXT,
};
use windows::core::{BOOL, PCWSTR, w};

/// Win11's popup class, Win10's host, and the CoreWindow some builds use.
const CLASSES: [PCWSTR; 3] = [w!("XamlExplorerHostIslandWindow"), w!("NativeHWNDHost"), w!("Windows.UI.Core.CoreWindow")];
/// Windows' popup is smaller than this (DIP). The same class also carries
/// Alt+Tab and Task View, which are far larger.
const MAX_W: i32 = 420;
const MAX_H: i32 = 130;

/// Until when (ms) the notch shows a level.
static UNTIL: AtomicU64 = AtomicU64::new(0);

thread_local! {
    static HOOK: Cell<Option<HWINEVENTHOOK>> = const { Cell::new(None) };
}

/// Whether a window of that size (px) is the popup.
fn is_popup_size(w: i32, h: i32, dpi: u32) -> bool {
    let dip = |v: i32| v * 96 / dpi.max(96) as i32;
    w > 0 && h > 0 && dip(w) <= MAX_W && dip(h) <= MAX_H
}

fn shell_process() -> u32 {
    let mut pid = 0;
    unsafe {
        if let Ok(tray) = FindWindowW(w!("Shell_TrayWnd"), None) {
            GetWindowThreadProcessId(tray, Some(&mut pid));
        }
    }
    pid
}

/// Watches for Windows' popup (again after Explorer restarted).
pub fn watch() {
    stop();
    // 0: every process. The popup isn't always owned by Explorer itself.
    let hook = unsafe { SetWinEventHook(EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW, None, Some(on_show), 0, 0, WINEVENT_OUTOFCONTEXT) };
    HOOK.set((!hook.is_invalid()).then_some(hook));
}

pub fn stop() {
    if let Some(h) = HOOK.take() {
        unsafe {
            let _ = UnhookWinEvent(h);
        }
    }
}

/// The notch shows a level for the next `ms`: Windows' popup goes.
pub fn keep_away(ms: u64) {
    UNTIL.store(unsafe { GetTickCount64() } + ms, Ordering::Relaxed);
    sweep();
}

/// Hides any popup that is up, while our own level is showing. Called every
/// 100 ms from the island's poll, so even a missed event cannot leave one up.
pub fn sweep() {
    if unsafe { GetTickCount64() } >= UNTIL.load(Ordering::Relaxed) {
        return;
    }
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(0));
    }
}

unsafe extern "system" fn each(hwnd: HWND, _: LPARAM) -> BOOL {
    hide_if_popup(hwnd);
    BOOL(1)
}

fn hide_if_popup(h: HWND) {
    let (mut r, mut owner) = (RECT::default(), 0);
    unsafe {
        GetWindowThreadProcessId(h, Some(&mut owner));
        if owner != shell_process() || !IsWindowVisible(h).as_bool() || GetWindowRect(h, &mut r).is_err() {
            return;
        }
        if !is_popup_size(r.right - r.left, r.bottom - r.top, GetDpiForWindow(h)) {
            return;
        }
        let mut buf = [0u16; 64];
        let n = GetClassNameW(h, &mut buf) as usize;
        let name = &buf[..n.min(buf.len())];
        if !CLASSES.iter().any(|c| name == c.as_wide()) {
            return;
        }
        let _ = ShowWindowAsync(h, SW_HIDE);
    }
}

unsafe extern "system" fn on_show(_hook: HWINEVENTHOOK, _event: u32, hwnd: HWND, object: i32, child: i32, _thread: u32, _time: u32) {
    if object != OBJID_WINDOW.0 || child != 0 || unsafe { GetTickCount64() } >= UNTIL.load(Ordering::Relaxed) {
        return;
    }
    hide_if_popup(hwnd);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_small_popup_is_hidden_never_alt_tab() {
        // As measured at 125%.
        assert!(is_popup_size(211, 76, 120));
        assert!(!is_popup_size(1920, 1080, 120));
        assert!(!is_popup_size(0, 0, 120));
        assert!(is_popup_size(800, 240, 192) && !is_popup_size(800, 300, 192));
    }

    #[test]
    fn all_three_windows_versions_have_a_class() {
        let names: Vec<String> = CLASSES.iter().map(|c| String::from_utf16_lossy(unsafe { c.as_wide() })).collect();
        assert_eq!(names, ["XamlExplorerHostIslandWindow", "NativeHWNDHost", "Windows.UI.Core.CoreWindow"]);
    }
}
