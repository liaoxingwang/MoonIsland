//! Reads the notifications Windows holds (needs package identity: see
//! setup/identity.rs). Runs on its own thread; the UI gets the
//! full list as `AppEvent::Notifications` whenever it changes.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::Management::{UserNotificationListener, UserNotificationListenerAccessStatus};
use windows::UI::Notifications::{KnownNotificationBindings, NotificationKinds, UserNotification};
use windows::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER;
use windows::Win32::Storage::Packaging::Appx::GetCurrentPackageFullName;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};

use super::store::NotifItem;
use crate::events::{AppEvent, EventSender};
use crate::log;

/// Fallback poll period when Windows won't send change events to this app.
const POLL_MS: u64 = 1500;
/// UIA poll period: a toast only stays on screen for a few seconds, so the
/// fallback has to look even while the island is closed.
const UIA_POLL_MS: u64 = 1200;
/// How many UIA-seen notifications to keep in the panel.
const UIA_KEEP: usize = 50;
/// How often the loop turns: WeChat popups last only a few seconds.
const TICK_MS: u64 = 300;
/// 100 ns ticks between 1601-01-01 and 1970-01-01.
const EPOCH_DIFF_TICKS: i64 = 116_444_736_000_000_000;

/// Whether this process runs with a package identity (the sparse package).
pub fn has_package_identity() -> bool {
    let mut len = 0u32;
    unsafe { GetCurrentPackageFullName(&mut len, None) == ERROR_INSUFFICIENT_BUFFER }
}

/// A WinRT `DateTime` (100 ns since 1601) as Unix milliseconds.
pub fn winrt_time_to_unix_ms(universal: i64) -> i64 {
    (universal - EPOCH_DIFF_TICKS) / 10_000
}

/// A toast's text lines as (title, body): the first line, then the rest.
pub fn split_text(lines: &[String]) -> (String, String) {
    let mut it = lines.iter().map(|l| l.trim()).filter(|l| !l.is_empty());
    let title = it.next().unwrap_or_default().to_string();
    let body = it.collect::<Vec<_>>().join("\n");
    (title, body)
}

enum Cmd {
    /// Island visible and not paused (poll) or not (sleep).
    Active(bool),
    Refresh,
    Dismiss(u32),
    DismissAll,
    /// The tab was switched off. Windows' change events hold a sender too, so
    /// the channel doesn't end by itself.
    Stop,
}

/// Handle to the listener thread; dropping it stops the thread.
pub struct Listener {
    cmd: Sender<Cmd>,
}

impl Listener {
    pub fn start(tx: EventSender) -> Listener {
        let (cmd, rx) = channel();
        let refresh = cmd.clone();
        // WeChat 4.x doesn't use Windows' notification centre: its popups are
        // read by OCR on their own thread and arrive here as items.
        let (wx_tx, wx_rx) = channel::<NotifItem>();
        super::wechat::watch(wx_tx);
        let spawned = std::thread::Builder::new().name("notifications".into()).spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            }
            if let Err(e) = run(&tx, &rx, refresh, wx_rx) {
                log::debug(&format!("notifications listener stopped: {e}"));
            }
        });
        if let Err(e) = spawned {
            log::debug(&format!("notifications thread failed to start: {e}"));
        }
        Listener { cmd }
    }

    pub fn set_active(&self, on: bool) {
        let _ = self.cmd.send(Cmd::Active(on));
    }

    pub fn dismiss(&self, id: u32) {
        let _ = self.cmd.send(Cmd::Dismiss(id));
    }

    pub fn dismiss_all(&self) {
        let _ = self.cmd.send(Cmd::DismissAll);
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = self.cmd.send(Cmd::Stop);
    }
}

fn run(tx: &EventSender, rx: &Receiver<Cmd>, refresh: Sender<Cmd>, wx: Receiver<NotifItem>) -> windows::core::Result<()> {
    let _ = &refresh;
    if !crate::system::notification_listener() {
        log::debug(&format!("notifications: listener unavailable on build {}, using UI Automation", crate::system::build()));
        tx.send(AppEvent::NotificationAccess(false));
        pump(None, tx, rx, false, &wx);
        return Ok(());
    }
    let l = match UserNotificationListener::Current() {
        Ok(l) => l,
        Err(e) => {
            log::debug(&format!("notifications: listener current failed, using UI Automation: {e}"));
            tx.send(AppEvent::NotificationAccess(false));
            pump(None, tx, rx, false, &wx);
            return Ok(());
        }
    };
    log::debug("notifications: listener current ok");
    let status = match l.RequestAccessAsync().and_then(|op| op.join()) {
        Ok(status) => status,
        Err(e) => {
            log::debug(&format!("notifications: asking for access failed, using UI Automation: {e}"));
            tx.send(AppEvent::NotificationAccess(false));
            pump(None, tx, rx, false, &wx);
            return Ok(());
        }
    };
    log::debug(&format!("notifications: access status = {status:?}"));
    if status != UserNotificationListenerAccessStatus::Allowed {
        tx.send(AppEvent::NotificationAccess(false));
        pump(None, tx, rx, false, &wx);
        return Ok(());
    }
    tx.send(AppEvent::NotificationAccess(true));
    // Change events are the cheap path; many desktop apps don't get them,
    // so fall back to polling while the island is on screen.
    let handler = TypedEventHandler::new(move |_, _| {
        let _ = refresh.send(Cmd::Refresh);
        Ok(())
    });
    let events = l.NotificationChanged(&handler);
    log::debug(&format!("notifications: change events = {}", events.is_ok()));
    pump(Some(&l), tx, rx, events.is_ok(), &wx);
    if let Ok(token) = events {
        let _ = l.RemoveNotificationChanged(token);
    }
    Ok(())
}

/// One loop for both sources: the list Windows holds (the listener, or the
/// UIA fallback when the broker refuses with 0x80040154) and the WeChat popups
/// the OCR thread sends. Polling runs even with the island closed:
/// notifications arrive while it is collapsed and a toast is gone in seconds.
fn pump(l: Option<&UserNotificationListener>, tx: &EventSender, rx: &Receiver<Cmd>, events: bool, wx: &Receiver<NotifItem>) {
    if l.is_some() {
        log::debug(&format!("notifications: change events {}", if events { "on" } else { "off, polling" }));
    }
    let mut last = 0u64;
    // Windows' list; when `broken`, UIA toasts are merged into a history.
    let mut win: Vec<NotifItem> = Vec::new();
    let mut win_history: Vec<NotifItem> = Vec::new();
    let mut wechat: Vec<NotifItem> = Vec::new();
    // When the notification broker cannot unmarshal its WinRT interface
    // (0x80040154), stop retrying it: UIA is the working path.
    let mut broken = l.is_none();
    let read_ms = if l.is_none() || events { UIA_POLL_MS } else { POLL_MS };
    let every = ((read_ms + TICK_MS - 1) / TICK_MS).max(1);
    let mut tick = every;
    while let Some(cmd) = next(rx, Some(Duration::from_millis(TICK_MS))) {
        match cmd {
            Cmd::Active(_) | Cmd::Refresh | Cmd::Stop => {}
            Cmd::Dismiss(id) => {
                if wechat.iter().any(|i| i.id == id) {
                    wechat.retain(|i| i.id != id);
                } else if broken {
                    win_history.retain(|i| i.id != id);
                } else if let Some(l) = l
                    && let Err(e) = l.RemoveNotification(id)
                {
                    log::debug(&format!("dismiss failed: {e}"));
                }
                tick = every;
            }
            Cmd::DismissAll => {
                wechat.clear();
                if broken {
                    win_history.clear();
                } else if let Some(l) = l
                    && let Err(e) = l.ClearNotifications()
                {
                    log::debug(&format!("dismiss all failed: {e}"));
                }
                tick = every;
            }
        }
        while let Ok(i) = wx.try_recv() {
            wechat.insert(0, i);
        }
        wechat.truncate(super::wechat::KEEP);
        if tick >= every {
            tick = 0;
            let current = match (l, broken) {
                (Some(l), false) => match read_all(l) {
                    Ok(items) => items,
                    Err(e) => {
                        log::debug(&format!("notifications read failed, using UI Automation: {e}"));
                        if e.code().0 == 0x8004_0154u32 as i32 {
                            broken = true;
                        }
                        read_toasts_uia()
                    }
                },
                _ => read_toasts_uia(),
            };
            if broken {
                merge_uia(&mut win_history, current);
                win = win_history.clone();
            } else {
                win = current;
            }
        }
        tick += 1;
        let mut all = win.clone();
        all.extend(wechat.iter().cloned());
        let h = digest(&all);
        if h != last {
            last = h;
            tx.send(AppEvent::Notifications(all));
        }
    }
}

/// A toast disappears after a few seconds; keep what we saw so the panel does
/// not empty out the moment the toast fades away.
fn merge_uia(history: &mut Vec<NotifItem>, current: Vec<NotifItem>) {
    for n in current {
        if let Some(old) = history.iter_mut().find(|i| i.id == n.id) {
            old.app = n.app;
            old.title = n.title;
            old.body = n.body;
            old.at_ms = old.at_ms.max(n.at_ms);
        } else {
            history.insert(0, n);
        }
    }
    if history.len() > UIA_KEEP {
        history.truncate(UIA_KEEP);
    }
}

/// What to do next: look again when `wait` is over, or nothing more.
fn next(rx: &Receiver<Cmd>, wait: Option<Duration>) -> Option<Cmd> {
    let got = match wait {
        Some(w) => rx.recv_timeout(w),
        None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
    };
    match got {
        Ok(Cmd::Stop) | Err(RecvTimeoutError::Disconnected) => None,
        Ok(c) => Some(c),
        Err(RecvTimeoutError::Timeout) => Some(Cmd::Refresh),
    }
}

fn read_all(l: &UserNotificationListener) -> windows::core::Result<Vec<NotifItem>> {
    let op = match l.GetNotificationsAsync(NotificationKinds::Toast) {
        Ok(op) => op,
        Err(e) => {
            log::debug(&format!("notifications: GetNotificationsAsync call failed: {e}"));
            return Err(e);
        }
    };
    let list = match op.join() {
        Ok(list) => list,
        Err(e) => {
            log::debug(&format!("notifications: GetNotificationsAsync join failed: {e}"));
            return Err(e);
        }
    };
    let mut out = Vec::new();
    for n in list {
        match to_item(&n) {
            Ok(i) => out.push(i),
            Err(e) => log::debug(&format!("notification skipped: {e}")),
        }
    }
    Ok(out)
}

fn to_item(n: &UserNotification) -> windows::core::Result<NotifItem> {
    let info = n.AppInfo()?;
    let app = info.DisplayInfo().and_then(|d| d.DisplayName()).map(|s| s.to_string_lossy()).unwrap_or_default();
    let aumid = info.AppUserModelId().map(|s| s.to_string_lossy()).unwrap_or_default();
    let lines: Vec<String> = n
        .Notification()?
        .Visual()?
        .GetBinding(&KnownNotificationBindings::ToastGeneric()?)
        .and_then(|b| b.GetTextElements())
        .map(|els| els.into_iter().filter_map(|t| t.Text().ok()).map(|s| s.to_string_lossy()).collect())
        .unwrap_or_default();
    let (title, body) = split_text(&lines);
    let at_ms = winrt_time_to_unix_ms(n.CreationTime()?.universal_time);
    Ok(NotifItem { id: n.Id()?, aumid, app, title, body, at_ms })
}

/// Fallback for machines where the Windows notification broker fails to
/// unmarshal `GetNotificationsAsync` (0x80040154): read the visible toast
/// window through UI Automation instead.
fn read_toasts_uia() -> Vec<NotifItem> {
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
    use windows::Win32::UI::Accessibility::{CUIAutomation, IUIAutomation, TreeScope_Descendants};
    use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetClassNameW, GetWindowTextW, IsWindowVisible};
    use windows::core::BOOL;

    unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let out = unsafe { &mut *(lparam.0 as *mut Vec<HWND>) };
        let mut class = [0u16; 128];
        let mut title = [0u16; 256];
        unsafe {
            let cl = GetClassNameW(hwnd, &mut class);
            let tl = GetWindowTextW(hwnd, &mut title);
            let class = String::from_utf16_lossy(&class[..cl as usize]);
            let title = String::from_utf16_lossy(&title[..tl as usize]);
            let toast = title.contains("新通知") || title.contains("New notification")
                || title.contains("通知") || title.contains("Notification")
                || class.contains("Toast")
                || (class == "Windows.UI.Core.CoreWindow" && !title.is_empty());
            let system_window = title.contains("输入体验") || title.contains("Shell Experience")
                || title.contains("Text Input");
            if IsWindowVisible(hwnd).as_bool() && toast && !system_window {
                out.push(hwnd);
            }
        }
        BOOL(1)
    }

    let mut windows: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut windows as *mut _ as isize));
    }
    // Nothing on screen: skip the COM automation object entirely. This keeps
    // the always-on background poll nearly free.
    if windows.is_empty() {
        return Vec::new();
    }

    // Reuse the COM automation object across polls: creating it every few
    // seconds was a steady source of CPU and handle churn on long runs.
    thread_local! {
        static UIA: std::cell::RefCell<Option<(IUIAutomation, windows::Win32::UI::Accessibility::IUIAutomationCondition)>> = const { std::cell::RefCell::new(None) };
    }
    let cached = UIA.with(|slot| {
        if slot.borrow().is_none() {
            if let Ok(uia) = unsafe { CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }
                && let Ok(cond) = unsafe { uia.CreateTrueCondition() }
            {
                *slot.borrow_mut() = Some((uia, cond));
            }
        }
        slot.borrow().as_ref().map(|(u, c)| (u.clone(), c.clone()))
    });
    let Some((uia, true_condition)) = cached else { return Vec::new() };
    let now = crate::clipboard::panel::now_unix_ms() as i64;
    let mut out = Vec::new();
    for hwnd in windows {
        let Ok(root) = (unsafe { uia.ElementFromHandle(hwnd) }) else { continue };
        let Ok(all) = (unsafe { root.FindAll(TreeScope_Descendants, &true_condition) }) else { continue };
        let Ok(len) = (unsafe { all.Length() }) else { continue };
        let mut lines: Vec<String> = Vec::new();
        for i in 0..len.min(80) {
            let Ok(el) = (unsafe { all.GetElement(i) }) else { continue };
            let Ok(name) = (unsafe { el.CurrentName() }) else { continue };
            let s = name.display().to_string();
            let s = s.trim().to_string();
            if s.is_empty() || s.len() > 300 { continue; }
            if matches!(s.as_str(), "关闭" | "Close" | "打开" | "Open" | "清除" | "Clear" | "清除全部" | "Clear all" | "Dismiss" | "忽略" | "Ignore" | "通知中心" | "Notification Center" | "没有新通知" | "No new notifications") { continue; }
            if lines.iter().any(|x| x == &s) { continue; }
            lines.push(s);
        }
        if lines.is_empty() { continue; }
        let joined = lines.join(" ");
        let app = if joined.contains("微信") || joined.contains("WeChat") { "微信" }
            else if joined.contains("企业微信") || joined.contains("WXWork") { "企业微信" }
            else { "通知" };
        // A stable id from the content keeps polling from spamming the island.
        let mut hash: u32 = 2166136261;
        for b in joined.as_bytes() {
            hash ^= *b as u32;
            hash = hash.wrapping_mul(16777619);
        }
        let title = lines.remove(0);
        let body = lines.join("\n");
        out.push(NotifItem { id: hash, aumid: "uia-toast".into(), app: app.into(), title, body, at_ms: now });
    }
    out
}

fn digest(items: &[NotifItem]) -> u64 {
    let mut h = DefaultHasher::new();
    for i in items {
        (i.id, &i.title, &i.body).hash(&mut h);
    }
    h.finish().max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn winrt_time_converts_to_unix_ms() {
        assert_eq!(winrt_time_to_unix_ms(EPOCH_DIFF_TICKS), 0);
        assert_eq!(winrt_time_to_unix_ms(EPOCH_DIFF_TICKS + 15_000), 1);
    }

    #[test]
    fn reading_ends_with_the_handle_although_windows_still_holds_a_sender() {
        let (cmd, rx) = channel();
        let windows = cmd.clone();
        let l = Listener { cmd };
        l.dismiss(7);
        drop(l);
        let soon = Some(Duration::from_millis(1));
        assert!(matches!(next(&rx, soon), Some(Cmd::Dismiss(7))));
        assert!(next(&rx, soon).is_none());
        drop(windows);
    }

    #[test]
    fn first_text_line_is_the_title_rest_is_body() {
        let l = ["  Anna ".to_string(), "".into(), "Lunch?".into(), "At 1".into()];
        assert_eq!(split_text(&l), ("Anna".into(), "Lunch?\nAt 1".into()));
        assert_eq!(split_text(&[]), (String::new(), String::new()));
    }

    #[test]
    fn uia_history_keeps_toasts_after_they_fade() {
        let item = |id: u32, title: &str| NotifItem {
            id, aumid: "uia-toast".into(), app: "微信".into(),
            title: title.into(), body: String::new(), at_ms: 1000,
        };
        let mut history = Vec::new();
        merge_uia(&mut history, vec![item(1, "Hello")]);
        assert_eq!(history.len(), 1);
        // The toast is gone, but the panel keeps what it saw.
        merge_uia(&mut history, Vec::new());
        assert_eq!(history.len(), 1);
        // Seeing the same toast again does not duplicate it.
        merge_uia(&mut history, vec![item(1, "Hello")]);
        assert_eq!(history.len(), 1);
        merge_uia(&mut history, vec![item(2, "Second")]);
        assert_eq!(history.len(), 2);
        // Bounded so a long run cannot grow forever.
        for i in 3..(UIA_KEEP as u32 + 10) {
            merge_uia(&mut history, vec![item(i, "x")]);
        }
        assert_eq!(history.len(), UIA_KEEP);
    }
}
