//! Fallback for players that do not publish a Windows media (GSMTC) session.
//! NetEase Cloud Music on many Windows builds only puts the song in its window
//! title, so the island reads the title and sends media keys to that window.

use std::sync::Mutex;

use windows::Win32::Foundation::{GetLastError, HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible, SMTO_ABORTIFHUNG,
    SendMessageTimeoutW, WM_APPCOMMAND,
};
use windows::core::PWSTR;

/// Winuser.h's APPCOMMAND media commands (windows-rs doesn't expose macros).
const MEDIA_NEXTTRACK: u32 = 11;
const MEDIA_PREVIOUSTRACK: u32 = 12;
const MEDIA_PLAY_PAUSE: u32 = 14;

use super::{MediaSnapshot, MusicAction};
use crate::log;

/// The window last used for the fallback, so the panel's buttons work.
static ACTIVE: Mutex<Option<isize>> = Mutex::new(None);

/// Known players and the suffix their window title carries. A title containing
/// the name (or its exe) is parsed even if the player shows no suffix.
const PLAYERS: [(&str, &str); 28] = [
    ("cloudmusic.exe", "网易云音乐"),
    ("neteasecloudmusic.exe", "网易云音乐"),
    ("qqmusic.exe", "QQ音乐"),
    ("qqmusicmini.exe", "QQ音乐"),
    ("kugou.exe", "酷狗音乐"),
    ("kugoudx.exe", "酷狗音乐"),
    ("kuwo.exe", "酷我音乐"),
    ("spotify.exe", "Spotify"),
    ("foobar2000.exe", "foobar2000"),
    ("itunes.exe", "iTunes"),
    ("applemusic.exe", "Apple Music"),
    ("vlc.exe", "VLC media player"),
    ("potplayer.exe", "PotPlayer"),
    ("potplayermini.exe", "PotPlayer"),
    ("wmplayer.exe", "Windows Media Player"),
    ("aimp.exe", "AIMP"),
    ("musicbee.exe", "MusicBee"),
    ("tidal.exe", "TIDAL"),
    ("deezer.exe", "Deezer"),
    ("mpv.exe", "mpv"),
    ("bilibili.exe", "哔哩哔哩"),
    ("qqplayer.exe", "QQ影音"),
    ("kmp.exe", "KMPlayer"),
    ("gom.exe", "GOM Player"),
    ("mplayer.exe", "MPlayer"),
    ("winamp.exe", "Winamp"),
    ("quartzdll.exe", "网易云音乐"),
    ("cloudmusicmini.exe", "网易云音乐"),
];

/// `player` is the display name of a known player, or `""` for any.
fn known(exe: &str) -> Option<&'static str> {
    let exe = exe.rsplit(['\\', '/']).next()?.to_ascii_lowercase();
    PLAYERS.iter().find(|(file, _)| file.eq(&exe)).map(|(_, name)| *name)
}

/// Splits a window title like "Song - Artist - 网易云音乐" into its parts.
/// Pure so it can be tested without a GUI.
pub fn parse_title(title: &str, player: &str) -> Option<(String, String)> {
    let mut rest = title.trim();
    if rest.is_empty() || rest.eq_ignore_ascii_case(player) {
        return None;
    }
    // Strip the player's own trailing signature, e.g. " - 网易云音乐".
    let suffixes = [format!(" - {player}"), format!(" – {player}"), format!(" — {player}"), format!(" | {player}")];
    for suffix in &suffixes {
        if let Some(head) = rest.strip_suffix(suffix) {
            rest = head.trim();
            break;
        }
    }
    if rest.is_empty() || rest.eq_ignore_ascii_case(player) {
        return None;
    }
    let sep = if rest.contains(" - ") { " - " } else if rest.contains(" — ") { " — " } else { " – " };
    let mut parts = rest.split(sep).map(str::trim).filter(|s| !s.is_empty());
    let song = parts.next()?;
    let artist = parts.next().unwrap_or("");
    if song.is_empty() {
        return None;
    }
    Some((song.to_string(), artist.to_string()))
}

/// Whether a title looks like a track rather than a menu or a settings page.
fn looks_like_track(song: &str, player: &str) -> bool {
    let low = song.to_ascii_lowercase();
    if low.eq_ignore_ascii_case(player) || low.is_empty() {
        return false;
    }
    !["设置", "偏好设置", "登录", "首页", "发现音乐", "我的音乐", "播放列表", "搜索", "settings", "preferences", "sign in"]
        .iter()
        .any(|s| low == *s)
}

fn exe_of(pid: u32) -> String {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return String::new() };
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, Default::default(), PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = windows::Win32::Foundation::CloseHandle(h);
        if ok.is_ok() {
            String::from_utf16_lossy(&buf[..len as usize])
        } else {
            String::new()
        }
    }
}

/// Polls known players' top-level windows for a song title.
pub fn poll() -> Option<MediaSnapshot> {
    let mut found: Option<(String, String, String, isize)> = None;
    unsafe {
        let _ = EnumWindows(Some(enum_cb), LPARAM(&mut found as *mut _ as isize));
    }
    let (player, song, artist, hwnd) = found?;
    *ACTIVE.lock().unwrap_or_else(|e| e.into_inner()) = Some(hwnd);
    Some(MediaSnapshot {
        app_id: player,
        title: song,
        artist,
        album: String::new(),
        playing: true,
        position_ms: 0,
        duration_ms: 0,
        updated_at_ms: crate::music::session::now_ms(),
        rate: 1.0,
        art: None,
    })
}

unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> windows::core::BOOL {
    unsafe {
    let out = &mut *(lparam.0 as *mut Option<(String, String, String, isize)>);
    if !IsWindowVisible(hwnd).as_bool() {
        return windows::core::BOOL(1);
    }
    let len = GetWindowTextLengthW(hwnd);
    if len == 0 {
        return windows::core::BOOL(1);
    }
    let mut buf = vec![0u16; len as usize + 1];
    let got = GetWindowTextW(hwnd, &mut buf);
    if got == 0 {
        return windows::core::BOOL(1);
    }
    let title = String::from_utf16_lossy(&buf[..got as usize]);
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    let exe = exe_of(pid);
    let Some(player) = known(&exe) else { return windows::core::BOOL(1) };
    if let Some((song, artist)) = parse_title(&title, player)
        && looks_like_track(&song, player)
    {
        *out = Some((player.to_string(), song, artist, hwnd.0 as isize));
        return windows::core::BOOL(0);
    }
    windows::core::BOOL(1)
    }
}

/// Sends a media command to the fallback window.
pub fn act(a: MusicAction) -> bool {
    let hwnd = *ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(h) = hwnd else { return false };
    let cmd = match a {
        MusicAction::PlayPause => MEDIA_PLAY_PAUSE,
        MusicAction::Next => MEDIA_NEXTTRACK,
        MusicAction::Prev => MEDIA_PREVIOUSTRACK,
        MusicAction::Seek(_) => return false,
    };
    let lp = LPARAM((cmd as isize) << 16);
    let mut res = 0usize;
    let ok = unsafe { SendMessageTimeoutW(HWND(h as *mut _), WM_APPCOMMAND, WPARAM(0), lp, SMTO_ABORTIFHUNG, 200, Some(&mut res)) };
    if ok.0 != 0 {
        return true;
    }
    log::debug(&format!("music: window media key failed: {}", unsafe { GetLastError() }.0));
    // Some players ignore WM_APPCOMMAND but answer Windows' media keys.
    let vk = match a {
        MusicAction::PlayPause => 0xB3u8, // VK_MEDIA_PLAY_PAUSE
        MusicAction::Next => 0xB0,        // VK_MEDIA_NEXT_TRACK
        MusicAction::Prev => 0xB1,        // VK_MEDIA_PREV_TRACK
        MusicAction::Seek(_) => return false,
    };
    unsafe {
        windows::Win32::UI::Input::KeyboardAndMouse::keybd_event(vk, 0, windows::Win32::UI::Input::KeyboardAndMouse::KEYBD_EVENT_FLAGS(0), 0);
        windows::Win32::UI::Input::KeyboardAndMouse::keybd_event(vk, 0, windows::Win32::UI::Input::KeyboardAndMouse::KEYEVENTF_KEYUP, 0);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn netease_cloud_music_title_is_split_into_song_and_artist() {
        assert_eq!(parse_title("晴天 - 周杰伦 - 网易云音乐", "网易云音乐"), Some(("晴天".into(), "周杰伦".into())));
        assert_eq!(parse_title("Bohemian Rhapsody - Queen - Queen + Adam Lambert - 网易云音乐", "网易云音乐"),
            Some(("Bohemian Rhapsody".into(), "Queen".into())));
        assert_eq!(parse_title("网易云音乐", "网易云音乐"), None);
        assert_eq!(parse_title("设置 - 网易云音乐", "网易云音乐"), Some(("设置".into(), String::new())));
    }

    #[test]
    fn qq_music_and_spotify_titles_work_too() {
        assert_eq!(parse_title("稻香 - 周杰伦 - QQ音乐", "QQ音乐"), Some(("稻香".into(), "周杰伦".into())));
        assert_eq!(parse_title("Blinding Lights - The Weeknd - Spotify", "Spotify"), Some(("Blinding Lights".into(), "The Weeknd".into())));
    }

    #[test]
    fn player_exes_are_recognised() {
        assert_eq!(known(r"C:\Program Files\NetEase\CloudMusic\cloudmusic.exe"), Some("网易云音乐"));
        assert_eq!(known(r"C:\Users\a\AppData\Local\QQMusic\QQMusic.exe"), Some("QQ音乐"));
        assert_eq!(known(""), None);
    }

    #[test]
    fn generic_titles_without_a_suffix_still_split() {
        assert_eq!(parse_title("Song - Artist", "foobar2000"), Some(("Song".into(), "Artist".into())));
        assert_eq!(parse_title("Just A Song", "foobar2000"), Some(("Just A Song".into(), String::new())));
    }
}
