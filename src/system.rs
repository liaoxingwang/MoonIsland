//! Windows version detection and per-build feature gates.
//!
//! MoonIsland runs on Windows 10 1809 (17763) and every later Windows 10 /
//! Windows 11 / Windows Server build. Features that only exist on newer
//! builds are checked here before use, so the same binary degrades cleanly
//! instead of relying on an undocumented API succeeding by accident.

use windows::Wdk::System::SystemServices::RtlGetVersion;
use windows::Win32::System::SystemInformation::OSVERSIONINFOW;

/// Windows 10 version 1809 (October 2018 Update), the oldest build we support.
/// DirectComposition / WinRT Composition, DispatcherQueue and ICU are present.
pub const WINDOWS_10_1809: u32 = 17763;
/// Windows 10 version 1903: dark title bar attribute (DWMWA_USE_IMMERSIVE_DARK_MODE).
pub const WINDOWS_10_1903: u32 = 18362;
/// Windows 10 version 2004: sparse packages (`uap10:AllowExternalContent`).
pub const WINDOWS_10_2004: u32 = 19041;
/// Windows 11 version 21H2: host backdrop brush, corner preference, caption colours.
pub const WINDOWS_11_21H2: u32 = 22000;
/// Windows 11 version 22H2: system backdrop (Mica) attribute.
pub const WINDOWS_11_22H2: u32 = 22621;
/// Windows 10 version 1709 introduced UserNotificationListener.
pub const WINDOWS_10_1709: u32 = 16299;

/// The real OS build number, bypassing the `GetVersionEx` compatibility lie.
pub fn build() -> u32 {
    let mut v = OSVERSIONINFOW {
        dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    let _ = unsafe { RtlGetVersion(&mut v) };
    v.dwBuildNumber
}

/// A short label for the log, e.g. `Windows 11 (26100)`.
pub fn describe() -> String {
    let b = build();
    let name = if b >= WINDOWS_11_21H2 { "Windows 11" } else if b >= WINDOWS_10_1809 { "Windows 10" } else { "older Windows" };
    format!("{name} ({b})")
}

/// Whether this machine can run MoonIsland at all.
pub fn supported() -> bool {
    supported_at(build())
}

/// Whether the signed sparse package can be registered for notification identity.
pub fn sparse_package() -> bool {
    sparse_package_at(build())
}

/// Whether the WinRT notification listener type exists on this build.
pub fn notification_listener() -> bool {
    notification_listener_at(build())
}

/// Whether `DWMWA_USE_HOSTBACKDROPBRUSH` (Win11) is safe to set.
pub fn host_backdrop() -> bool {
    host_backdrop_at(build())
}

/// Whether `DWMWA_WINDOW_CORNER_PREFERENCE` (Win11) is safe to set.
pub fn rounded_corners() -> bool {
    rounded_corners_at(build())
}

/// Whether `DWMWA_SYSTEMBACKDROP_TYPE` (Win11 22H2, Mica) is safe to set.
pub fn mica() -> bool {
    mica_at(build())
}

/// Whether a dark title bar attribute is safe to set (Win10 1809+).
pub fn dark_titlebar() -> bool {
    dark_titlebar_at(build())
}

/// `DWMWA_USE_IMMERSIVE_DARK_MODE` changed value from 19 (1809) to 20 (1903+).
pub fn dark_titlebar_attr() -> u32 {
    dark_titlebar_attr_at(build())
}

/// Whether `DWMWA_CAPTION_COLOR` / `DWMWA_TEXT_COLOR` (Win11) are safe to set.
pub fn caption_color() -> bool {
    caption_color_at(build())
}

pub fn supported_at(b: u32) -> bool {
    b >= WINDOWS_10_1809
}

pub fn sparse_package_at(b: u32) -> bool {
    b >= WINDOWS_10_2004
}

pub fn notification_listener_at(b: u32) -> bool {
    b >= WINDOWS_10_1709
}

pub fn host_backdrop_at(b: u32) -> bool {
    b >= WINDOWS_11_21H2
}

pub fn rounded_corners_at(b: u32) -> bool {
    b >= WINDOWS_11_21H2
}

pub fn mica_at(b: u32) -> bool {
    b >= WINDOWS_11_22H2
}

pub fn dark_titlebar_at(b: u32) -> bool {
    b >= WINDOWS_10_1809
}

pub fn dark_titlebar_attr_at(b: u32) -> u32 {
    if b >= WINDOWS_10_1903 { 20 } else { 19 }
}

pub fn caption_color_at(b: u32) -> bool {
    b >= WINDOWS_11_21H2
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_10_1809_and_every_later_build_are_supported() {
        assert!(!supported_at(9600)); // Windows 8.1
        assert!(!supported_at(17134)); // Windows 10 1803
        assert!(supported_at(WINDOWS_10_1809));
        assert!(supported_at(19045)); // Windows 10 22H2
        assert!(supported_at(WINDOWS_11_21H2));
        assert!(supported_at(26100)); // Windows 11 24H2
        assert!(supported_at(30000)); // future builds
    }

    #[test]
    fn features_are_gated_at_their_introduction_build() {
        assert!(!notification_listener_at(15063)); // 1703
        assert!(notification_listener_at(WINDOWS_10_1709));
        assert!(!dark_titlebar_at(17134));
        assert!(dark_titlebar_at(WINDOWS_10_1809));
        assert_eq!(dark_titlebar_attr_at(WINDOWS_10_1809), 19);
        assert_eq!(dark_titlebar_attr_at(WINDOWS_10_1903), 20);
        assert!(!sparse_package_at(18362));
        assert!(sparse_package_at(WINDOWS_10_2004));
        assert!(!host_backdrop_at(19045));
        assert!(host_backdrop_at(WINDOWS_11_21H2));
        assert!(!rounded_corners_at(19045));
        assert!(rounded_corners_at(WINDOWS_11_21H2));
        assert!(!caption_color_at(19045));
        assert!(caption_color_at(WINDOWS_11_21H2));
        assert!(!mica_at(22000));
        assert!(mica_at(WINDOWS_11_22H2));
    }

    #[test]
    fn the_running_os_reports_a_real_build() {
        assert!(build() >= 17763, "this test suite targets Windows 10 1809+");
        assert!(describe().contains(&build().to_string()));
    }
}
