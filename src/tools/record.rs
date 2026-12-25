//! Screen recording to MP4 with Windows Media Foundation (H.264).
//! Started and stopped from the Tools tab; one recording at a time.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Gdi::{
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BitBlt, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, HGDIOBJ, ReleaseDC, SelectObject, SRCCOPY,
};
use windows::Win32::Media::MediaFoundation::{
    IMFMediaBuffer, IMFSample, IMFSinkWriter, MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample, MFCreateSinkWriterFromURL, MFShutdown, MFStartup, MFSTARTUP_FULL, MF_VERSION,
    MFMediaType_Video, MFVideoFormat_H264, MFVideoFormat_RGB32, MFVideoInterlace_Progressive, MF_MT_AVG_BITRATE, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE,
    MF_MT_INTERLACE_MODE, MF_MT_PIXEL_ASPECT_RATIO, MF_MT_SUBTYPE, MF_MT_MAJOR_TYPE,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
use windows::core::HSTRING;

use crate::events::{AppEvent, EventSender};
use crate::log;
use crate::tools::{News, capture};

const FPS: u32 = 15;
const BITRATE: u32 = 4_000_000;
/// Media Foundation counts time in 100 ns units.
const HNS: u64 = 10_000_000;

static BUSY: AtomicBool = AtomicBool::new(false);
static STOP: AtomicBool = AtomicBool::new(false);

pub fn recording() -> bool {
    BUSY.load(Ordering::Acquire)
}

/// Starts a recording, or asks the running one to finish. Returns true when
/// a new recording has just started.
pub fn toggle(tx: EventSender) -> Result<bool, String> {
    if BUSY.swap(true, Ordering::AcqRel) {
        STOP.store(true, Ordering::Release);
        return Ok(false);
    }
    STOP.store(false, Ordering::Release);
    crate::net::spawn("record", move || {
        let result = run();
        BUSY.store(false, Ordering::Release);
        log::debug(&format!("record: finished {result:?}"));
        tx.send(AppEvent::Tool(News::Record(result)));
    });
    Ok(true)
}

fn pack(a: u32, b: u32) -> u64 {
    (u64::from(a) << 32) | u64::from(b)
}

/// Copies one captured frame into the encoder's buffer. The capture
/// surface and a positive Media Foundation stride are both top-down, so
/// the rows stay in order; flipping them saved the video upside down.
fn copy_frame(src: &[u8], dst: &mut [u8]) {
    dst.copy_from_slice(src);
}

fn run() -> Result<PathBuf, String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let result = record();
        let _ = MFShutdown();
        CoUninitialize();
        result
    }
}

fn record() -> Result<PathBuf, String> {
    let screen_w = unsafe { GetSystemMetrics(SM_CXSCREEN) }.max(2) as u32;
    let screen_h = unsafe { GetSystemMetrics(SM_CYSCREEN) }.max(2) as u32;
    let w = screen_w & !1;
    let h = screen_h & !1;
    let stride = w * 4;
    let bytes = stride * h;

    let dir = capture::folder();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let file = dir.join(format!("MoonIsland-Recording-{stamp}.mp4"));

    unsafe {
        MFStartup(MF_VERSION, MFSTARTUP_FULL).map_err(|e| e.message().to_string())?;
        let writer: IMFSinkWriter = MFCreateSinkWriterFromURL(&HSTRING::from(file.as_path()), None, None).map_err(|e| e.message().to_string())?;

        let out = MFCreateMediaType().map_err(|e| e.message().to_string())?;
        out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).map_err(|e| e.message().to_string())?;
        out.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264).map_err(|e| e.message().to_string())?;
        out.SetUINT32(&MF_MT_AVG_BITRATE, BITRATE).map_err(|e| e.message().to_string())?;
        out.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32).map_err(|e| e.message().to_string())?;
        out.SetUINT64(&MF_MT_FRAME_SIZE, pack(w, h)).map_err(|e| e.message().to_string())?;
        out.SetUINT64(&MF_MT_FRAME_RATE, pack(FPS, 1)).map_err(|e| e.message().to_string())?;
        out.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1)).map_err(|e| e.message().to_string())?;
        let index = writer.AddStream(&out).map_err(|e| e.message().to_string())?;

        let input = MFCreateMediaType().map_err(|e| e.message().to_string())?;
        input.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).map_err(|e| e.message().to_string())?;
        input.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32).map_err(|e| e.message().to_string())?;
        input.SetUINT32(&MF_MT_DEFAULT_STRIDE, stride).map_err(|e| e.message().to_string())?;
        input.SetUINT64(&MF_MT_FRAME_SIZE, pack(w, h)).map_err(|e| e.message().to_string())?;
        input.SetUINT64(&MF_MT_FRAME_RATE, pack(FPS, 1)).map_err(|e| e.message().to_string())?;
        input.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1)).map_err(|e| e.message().to_string())?;
        writer.SetInputMediaType(index, &input, None).map_err(|e| e.message().to_string())?;
        writer.BeginWriting().map_err(|e| e.message().to_string())?;

        // Top-down DIB for GDI capture.
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                biHeight: -(h as i32),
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
        if bits.is_null() {
            let _ = DeleteDC(mem);
            ReleaseDC(None, screen);
            return Err("could not create the capture surface".into());
        }
        let old = SelectObject(mem, HGDIOBJ(bmp.0));

        let frame_hns = HNS / u64::from(FPS);
        let frame_ns = frame_hns * 100;
        let started = Instant::now();
        let mut frame = 0u64;
        let mut last_hns = 0i64;
        let mut failure = None;
        while !STOP.load(Ordering::Acquire) {
            let at = started + Duration::from_nanos(frame_ns * frame);
            let now = Instant::now();
            if at > now {
                std::thread::sleep(at - now);
            }
            let ok = BitBlt(mem, 0, 0, w as i32, h as i32, Some(screen), 0, 0, SRCCOPY).is_ok();
            if !ok {
                failure = Some("Windows didn't allow reading the screen".to_string());
                break;
            }
            // A large screen may not keep up with 15 fps, so the time of
            // each frame comes from the clock: the video always lasts as
            // long as the recording did (a shorter look, not a time-lapse).
            let now_hns = (started.elapsed().as_nanos() / 100) as i64;
            let (stamp, duration) = if frame == 0 {
                (0, frame_hns as i64)
            } else {
                (now_hns.max(last_hns + 1), (now_hns - last_hns).max(1))
            };
            last_hns = stamp;
            let buffer: IMFMediaBuffer = match MFCreateMemoryBuffer(bytes) {
                Ok(b) => b,
                Err(e) => { failure = Some(e.message().to_string()); break; }
            };
            let mut data = std::ptr::null_mut();
            let mut max = 0u32;
            let mut used = 0u32;
            if let Err(e) = buffer.Lock(&mut data, Some(&mut max), Some(&mut used)) {
                failure = Some(e.message().to_string());
                break;
            }
            let src = std::slice::from_raw_parts(bits.cast::<u8>(), bytes as usize);
            let dst = std::slice::from_raw_parts_mut(data, bytes as usize);
            copy_frame(src, dst);
            let _ = buffer.Unlock();
            let _ = buffer.SetCurrentLength(bytes);

            let sample: IMFSample = match MFCreateSample() {
                Ok(s) => s,
                Err(e) => { failure = Some(e.message().to_string()); break; }
            };
            if let Err(e) = sample.AddBuffer(&buffer)
                .and_then(|_| sample.SetSampleTime(stamp))
                .and_then(|_| sample.SetSampleDuration(duration))
                .and_then(|_| writer.WriteSample(index, &sample))
            {
                failure = Some(e.message().to_string());
                break;
            }
            frame += 1;
        }

        SelectObject(mem, old);
        let _ = DeleteObject(HGDIOBJ(bmp.0));
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);

        if let Some(why) = failure {
            let _ = writer.Finalize();
            let _ = std::fs::remove_file(&file);
            return Err(why);
        }
        writer.Finalize().map_err(|e| e.message().to_string())?;
        if frame == 0 {
            let _ = std::fs::remove_file(&file);
            return Err("nothing was recorded".into());
        }
        Ok(file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_frame_is_written_the_right_way_up() {
        // Four rows of one row-number each: the top row stays at the start.
        let src: Vec<u8> = (0..16u8).collect();
        let mut dst = vec![0u8; 16];
        copy_frame(&src, &mut dst);
        assert_eq!(dst, src, "rows in capture order, not upside down");
    }

    /// Seconds the movie header of a saved MP4 says it runs for.
    fn movie_seconds(file: &std::path::Path) -> f64 {
        let b = std::fs::read(file).unwrap();
        let at = b.windows(4).position(|w| w == b"mvhd").expect("mvhd") + 4;
        let (timescale, duration) = if b[at] == 1 {
            (u32::from_be_bytes(b[at + 20..at + 24].try_into().unwrap()), u64::from_be_bytes(b[at + 24..at + 32].try_into().unwrap()))
        } else {
            (u32::from_be_bytes(b[at + 12..at + 16].try_into().unwrap()), u64::from(u32::from_be_bytes(b[at + 16..at + 20].try_into().unwrap())))
        };
        duration as f64 / timescale as f64
    }

    #[test]
    #[ignore = "records the real screen for three seconds"]
    fn a_short_recording_runs_as_long_as_it_was_recorded() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        STOP.store(false, Ordering::Release);
        let started = Instant::now();
        let t = std::thread::spawn(|| run());
        std::thread::sleep(Duration::from_secs(3));
        STOP.store(true, Ordering::Release);
        let file = t.join().unwrap().expect("recording saved");
        let wall = started.elapsed().as_secs_f64();
        let played = movie_seconds(&file);
        let _ = std::fs::remove_file(&file);
        assert!(played > wall - 0.8 && played < wall + 0.8, "recorded {played:.2}s of video in {wall:.2}s");
    }
}
