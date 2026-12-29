//! 微信 4.x 的「新消息通知」不走 Windows 通知中心: 它的横幅是 Weixin.exe 自己
//! 画的一个小窗口 (通知数据库里没有它, 二进制里也没有 ToastNotificationManager)。
//! 这里盯着 Weixin.exe 的顶层窗口: 新出现的小窗口在屏幕上待几百毫秒后改用
//! `PrintWindow` 取图, 放大三倍交给系统自带的中文 OCR 认字, 认出的一段段文字
//! 就是 (发送人, 消息)。结果交给通知面板, 走和系统通知同一条展示/弹窗/静音路径。

use std::collections::HashMap;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CreateCompatibleBitmap, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDIBits, GetWindowDC, HGDIOBJ, ReleaseDC,
    SelectObject,
};
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GWL_STYLE, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindowVisible, WS_CAPTION, WS_THICKFRAME};
use windows::core::{BOOL, HSTRING, PWSTR};

use super::store::NotifItem;
use crate::log;

/// 看窗口的间隔: 横幅只亮几秒, 300ms 足够在它消失前抓到。
const POLL: Duration = Duration::from_millis(300);
/// 窗口出现多久后取图: 让它先把字画完。
const SETTLE: Duration = Duration::from_millis(260);
/// OCR 前放大倍数: 原始尺寸的微信横幅字太小, 直接认会错字。
const ZOOM: i32 = 3;
/// 放大后的最长边 (像素), 远低于 OcrEngine 的上限 (10000), 只是控制内存。
const MAX_SIDE: i32 = 3600;
/// 一个窗口最多试几次 OCR (字没画完时先空着, 下一轮再看)。
const TRIES: u8 = 3;
/// 面板里最多保留的微信条目。
pub const KEEP: usize = 50;

/// 微信横幅的尺寸范围 (液晶像素): 够放几行字, 又不至于大到是主窗口。
const MIN_W: i32 = 150;
const MAX_W: i32 = 760;
const MIN_H: i32 = 44;
const MAX_H: i32 = 760;

/// 认出这些字的窗口不是新消息横幅 (登录页、退出提示、二维码等), 丢掉。
const NOT_A_MESSAGE: &[&str] = &[
    "登录", "进入微信", "退出微信", "我知道了", "二维码", "扫码", "切换帐号", "切换账号", "手机确认登录", "仅在手机", "网络不可用", "正在加载", "确定", "取消",
];
/// 单独一行的界面字/按钮, 不算内容。
const UI_WORDS: &[&str] = &["微信", "Weixin", "WeChat", "关闭", "×", "x", "X", "…", "...", "-", "—"];

/// 开一个线程一直盯着。找到的每条微信消息从 `out` 送出。
pub fn watch(out: Sender<NotifItem>) {
    let spawned = std::thread::Builder::new().name("wechat-toast".into()).spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        if let Err(e) = run(out) {
            log::debug(&format!("wechat watcher stopped: {e}"));
        }
    });
    if let Err(e) = spawned {
        log::debug(&format!("wechat watcher failed to start: {e}"));
    }
}

struct Seen {
    first: Instant,
    tries: u8,
    done: bool,
}

struct Win {
    hwnd: isize,
    path: String,
    w: i32,
    h: i32,
}

fn run(out: Sender<NotifItem>) -> windows::core::Result<()> {
    let engine = make_engine();
    let mut seen: HashMap<isize, Seen> = HashMap::new();
    let mut paths: HashMap<u32, String> = HashMap::new();
    // 启动时已经开着的窗口不认 (否则登录页会被当成一条通知)。
    for w in candidates(&mut paths) {
        seen.insert(w.hwnd, Seen { first: Instant::now(), tries: TRIES, done: true });
    }
    log::debug("wechat: watching for Weixin.exe popups");
    loop {
        std::thread::sleep(POLL);
        let now = Instant::now();
        let current = candidates(&mut paths);
        let live: Vec<isize> = current.iter().map(|w| w.hwnd).collect();
        seen.retain(|h, _| live.contains(h));
        for w in current {
            let hwnd = HWND(w.hwnd as *mut _);
            let entry = seen.entry(w.hwnd).or_insert(Seen { first: now, tries: 0, done: false });
            if entry.done || now.duration_since(entry.first) < SETTLE {
                continue;
            }
            entry.tries += 1;
            if entry.tries >= TRIES {
                entry.done = true;
            }
            let Some(engine) = engine.as_ref() else { continue };
            let Some(text) = read_toast(engine, hwnd, w.w, w.h) else { continue };
            let Some((title, body)) = split_message(&text) else { continue };
            entry.done = true;
            log::debug(&format!("wechat: toast {}x{} {title:?} / {body:?}", w.w, w.h));
            let _ = out.send(NotifItem {
                id: id_of(&title, &body),
                aumid: w.path.clone(),
                app: "微信".into(),
                title,
                body,
                at_ms: crate::clipboard::panel::now_unix_ms(),
            });
        }
    }
}

fn make_engine() -> Option<OcrEngine> {
    let mut engine = OcrEngine::TryCreateFromUserProfileLanguages().ok();
    if engine.is_none()
        && let Ok(lang) = Language::CreateLanguage(&HSTRING::from("zh-Hans-CN"))
    {
        engine = OcrEngine::TryCreateFromLanguage(&lang).ok();
    }
    if engine.is_none()
        && let Ok(lang) = Language::CreateLanguage(&HSTRING::from("zh-CN"))
    {
        engine = OcrEngine::TryCreateFromLanguage(&lang).ok();
    }
    log::debug(&format!("wechat: ocr engine = {}", engine.is_some()));
    engine
}

/// Weixin.exe 当前可见的小窗口。
fn candidates(paths: &mut HashMap<u32, String>) -> Vec<Win> {
    struct Ctx<'a> {
        out: Vec<Win>,
        paths: &'a mut HashMap<u32, String>,
    }
    unsafe extern "system" fn cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = unsafe { &mut *(lparam.0 as *mut Ctx) };
        unsafe {
            if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
                return BOOL(1);
            }
            let mut r = RECT::default();
            if GetWindowRect(hwnd, &mut r).is_err() {
                return BOOL(1);
            }
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            if w < MIN_W || w > MAX_W || h < MIN_H || h > MAX_H {
                return BOOL(1);
            }
            // 带标题栏又能调大小的, 是微信主窗口; 横幅是没有边框的弹出窗。
            let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
            if style & (WS_CAPTION.0 | WS_THICKFRAME.0) == (WS_CAPTION.0 | WS_THICKFRAME.0) {
                return BOOL(1);
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid as *mut u32));
            let path = match ctx.paths.get(&pid) {
                Some(p) => p.clone(),
                None => {
                    let p = exe_of(pid);
                    ctx.paths.insert(pid, p.clone());
                    p
                }
            };
            let low = path.to_ascii_lowercase();
            let wechat = low.ends_with("weixin.exe") || low.ends_with("wechat.exe") || low.ends_with("weixinapp.exe") || low.ends_with("wechatapp.exe");
            if wechat {
                ctx.out.push(Win { hwnd: hwnd.0 as isize, path, w, h });
            }
        }
        BOOL(1)
    }
    let mut ctx = Ctx { out: Vec::new(), paths };
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut ctx as *mut Ctx as isize));
    }
    ctx.out
}

fn exe_of(pid: u32) -> String {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return String::new() };
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, Default::default(), PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(h);
        if ok.is_ok() { String::from_utf16_lossy(&buf[..len as usize]) } else { String::new() }
    }
}

/// 截这个窗口的图, 放大, 认字。返回认出的逐行文字。
fn read_toast(engine: &OcrEngine, hwnd: HWND, w: i32, h: i32) -> Option<Vec<String>> {
    let shot = capture(hwnd, w, h)?;
    let k = ZOOM.min((MAX_SIDE / w.max(1)).max(1)).min((MAX_SIDE / h.max(1)).max(1));
    let (px, sw, sh) = if k > 1 { upscale(&shot, w, h, k) } else { (shot, w, h) };
    let writer = DataWriter::new().ok()?;
    writer.WriteBytes(&px).ok()?;
    let ibuf = writer.DetachBuffer().ok()?;
    let bmp = SoftwareBitmap::CreateCopyFromBuffer(&ibuf, BitmapPixelFormat::Bgra8, sw, sh).ok()?;
    let res = engine.RecognizeAsync(&bmp).ok()?.join().ok()?;
    let mut lines = Vec::new();
    for line in res.Lines().ok()? {
        let Ok(t) = line.Text() else { continue };
        let t = tidy(&t.to_string_lossy());
        if !t.is_empty() {
            lines.push(t);
        }
    }
    Some(lines)
}

/// PrintWindow 取窗口像素 (BGRA)。
fn capture(hwnd: HWND, w: i32, h: i32) -> Option<Vec<u8>> {
    unsafe {
        let hdc = GetWindowDC(Some(hwnd));
        if hdc.is_invalid() {
            return None;
        }
        let mdc = CreateCompatibleDC(Some(hdc));
        let bmp = CreateCompatibleBitmap(hdc, w, h);
        let old = SelectObject(mdc, HGDIOBJ(bmp.0));
        let ok = PrintWindow(hwnd, mdc, PRINT_WINDOW_FLAGS(2)).as_bool();
        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        };
        let mut buf = vec![0u8; (w as usize) * (h as usize) * 4];
        let lines = GetDIBits(mdc, bmp, 0, h as u32, Some(buf.as_mut_ptr().cast()), &mut bmi, DIB_RGB_COLORS);
        SelectObject(mdc, old);
        let _ = DeleteObject(HGDIOBJ(bmp.0));
        let _ = DeleteDC(mdc);
        ReleaseDC(Some(hwnd), hdc);
        if !ok || lines == 0 {
            return None;
        }
        // GDI 的 alpha 是 0, OCR 要的是不透明的像素。
        for px in buf.chunks_exact_mut(4) {
            px[3] = 255;
        }
        Some(buf)
    }
}

/// 双线性放大 k 倍。
fn upscale(src: &[u8], w: i32, h: i32, k: i32) -> (Vec<u8>, i32, i32) {
    let (sw, sh) = (w as usize, h as usize);
    let (dw, dh) = (sw * k as usize, sh * k as usize);
    let mut out = vec![0u8; dw * dh * 4];
    for y in 0..dh {
        // 像素中心对齐, 边上的字不会糊。
        let fy = ((y as f32 + 0.5) / k as f32 - 0.5).clamp(0.0, (sh - 1) as f32);
        let y0 = fy.floor() as usize;
        let y1 = (y0 + 1).min(sh - 1);
        let ty = fy.fract();
        for x in 0..dw {
            let fx = ((x as f32 + 0.5) / k as f32 - 0.5).clamp(0.0, (sw - 1) as f32);
            let x0 = fx.floor() as usize;
            let x1 = (x0 + 1).min(sw - 1);
            let tx = fx.fract();
            let at = |xx: usize, yy: usize| &src[(yy * sw + xx) * 4..(yy * sw + xx) * 4 + 4];
            let (a, b, c, d) = (at(x0, y0), at(x1, y0), at(x0, y1), at(x1, y1));
            let o = (y * dw + x) * 4;
            for ch in 0..4 {
                let top = a[ch] as f32 * (1.0 - tx) + b[ch] as f32 * tx;
                let bot = c[ch] as f32 * (1.0 - tx) + d[ch] as f32 * tx;
                out[o + ch] = (top * (1.0 - ty) + bot * ty).round().clamp(0.0, 255.0) as u8;
            }
            out[o + 3] = 255;
        }
    }
    (out, dw as i32, dh as i32)
}

/// 去掉汉字之间多出来的空格; 挨着英文/数字的空格留着 ("消息 456" 不粘一起)。
fn tidy(s: &str) -> String {
    let chars: Vec<char> = s.trim().chars().filter(|c| !c.is_control()).collect();
    let mut out = String::new();
    for (i, &c) in chars.iter().enumerate() {
        if c.is_whitespace() {
            if out.ends_with(' ') {
                continue;
            }
            let prev = out.chars().last();
            let next = chars[i + 1..].iter().find(|c| !c.is_whitespace()).copied();
            if let (Some(p), Some(n)) = (prev, next)
                && (p.is_ascii_alphanumeric() || n.is_ascii_alphanumeric())
            {
                out.push(' ');
            }
            continue;
        }
        out.push(c);
    }
    out.trim().to_string()
}

/// OCR 的行 → (发送人, 消息)。不是新消息横幅的窗口返回 None。
pub fn split_message(raw: &[String]) -> Option<(String, String)> {
    let mut lines: Vec<String> = raw.iter().map(|l| tidy(l)).filter(|l| !l.is_empty()).collect();
    lines.retain(|l| !UI_WORDS.contains(&l.as_str()));
    if lines.is_empty() {
        return None;
    }
    let joined = lines.join(" ");
    if NOT_A_MESSAGE.iter().any(|w| joined.contains(w)) {
        return None;
    }
    // 只有数字/符号的单个字符 (头像旁边的角标) 不算一行; 单个汉字 ("急", "嗯") 是消息本身。
    lines.retain(|l| l.chars().count() >= 2 || !l.is_ascii());
    if lines.is_empty() {
        return None;
    }
    let mut it = lines.into_iter();
    let first = it.next()?;
    let rest: Vec<String> = it.collect();
    let (title, body) = if rest.is_empty() {
        // 一行 "发送人: 消息" 的写法。
        match first.split_once([':', '：']) {
            Some((a, b)) if !a.trim().is_empty() && !b.trim().is_empty() => (a.trim().to_string(), b.trim().to_string()),
            _ => (first, String::new()),
        }
    } else {
        // 换行折行的消息拼回一行, 面板只画正文的第一行。
        (first, rest.join(" "))
    };
    if title.chars().count() + body.chars().count() < 2 {
        return None;
    }
    Some((title, body))
}

/// 由内容得到的稳定 id: 同一个弹窗被抓到两次也只算一条。
fn id_of(title: &str, body: &str) -> u32 {
    let mut hash: u32 = 2166136261;
    for b in b"wechat-".iter().chain(title.as_bytes()).chain(b"\0".iter()).chain(body.as_bytes()) {
        hash ^= *b as u32;
        hash = hash.wrapping_mul(16777619);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_two_line_popup_is_sender_then_message() {
        let lines: Vec<String> = ["张三", "晚上一起吃饭吗"].iter().map(|s| s.to_string()).collect();
        assert_eq!(split_message(&lines), Some(("张三".into(), "晚上一起吃饭吗".into())));
        let lines: Vec<String> = ["张三", "在吗", "急"].iter().map(|s| s.to_string()).collect();
        assert_eq!(split_message(&lines), Some(("张三".into(), "在吗 急".into())));
        // 角标数字是碎片, 单个汉字是消息。
        let lines: Vec<String> = ["张三", "3", "好"].iter().map(|s| s.to_string()).collect();
        assert_eq!(split_message(&lines), Some(("张三".into(), "好".into())));
    }

    #[test]
    fn a_single_line_with_a_colon_splits_at_the_first_colon() {
        let lines = vec!["文件传输助手：测试消息 123".to_string()];
        assert_eq!(split_message(&lines), Some(("文件传输助手".into(), "测试消息 123".into())));
        let lines = vec!["张三：下午 3:30 开会".to_string()];
        assert_eq!(split_message(&lines), Some(("张三".into(), "下午 3:30 开会".into())));
    }

    #[test]
    fn login_and_dialog_windows_are_not_messages() {
        let login: Vec<String> = ["提示", "你已退出微信", "我知道了"].iter().map(|s| s.to_string()).collect();
        assert_eq!(split_message(&login), None);
        let qr: Vec<String> = ["微信", "扫码登录", "进入微信"].iter().map(|s| s.to_string()).collect();
        assert_eq!(split_message(&qr), None);
        assert_eq!(split_message(&[]), None);
    }

    #[test]
    fn chinese_spaces_are_dropped_but_english_words_keep_one() {
        assert_eq!(tidy("你 好 世 界"), "你好世界");
        assert_eq!(tidy("Hello  World  ok"), "Hello World ok");
        assert_eq!(tidy(" 张三 发来 2 条消息 "), "张三发来 2 条消息");
        assert_eq!(tidy("测试消息 456 门口等你"), "测试消息 456 门口等你");
    }

    #[test]
    fn the_same_popup_twice_gets_the_same_id() {
        assert_eq!(id_of("张三", "在吗"), id_of("张三", "在吗"));
        assert_ne!(id_of("张三", "在吗"), id_of("张三", "在吗?"));
    }

    #[test]
    fn upscaling_triples_the_size_and_keeps_pixels_opaque() {
        let src = vec![200u8; 2 * 2 * 4];
        let (px, w, h) = upscale(&src, 2, 2, 3);
        assert_eq!((w, h), (6, 6));
        assert_eq!(px.len(), 6 * 6 * 4);
        assert!(px.chunks_exact(4).all(|p| p[3] == 255 && p[0] == 200));
    }
}
