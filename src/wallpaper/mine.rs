//! Wallpapers the user picked themselves. They live in
//! `data\wallpapers\mine`, never go anywhere, and are offered in the
//! "Custom" section next to the online collections. A `my-…` id is the
//! stem of one of those files, so it can travel through the same paths as
//! a service's id without ever becoming a URL.

use std::path::PathBuf;

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_HIDEREADONLY, OPENFILENAMEW,
};

use super::sources::{self, Picture, THUMB};

/// Our ids never collide with a service's.
pub const PREFIX: &str = "my-";

fn dir() -> PathBuf {
    let d = crate::config::data_dir().join("wallpapers").join("mine");
    let _ = std::fs::create_dir_all(&d);
    d
}

fn plain(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 100
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// The stem of one of our ids; anything else is not ours.
fn mine_id(id: &str) -> Option<&str> {
    id.strip_prefix(PREFIX).filter(|s| plain(s))
}

/// The file an id stands for, if it is one of ours and still there.
pub fn path_of(id: &str) -> Option<PathBuf> {
    let p = dir().join(format!("{}.jpg", mine_id(id)?));
    p.is_file().then_some(p)
}

/// The bytes of one of our pictures; nothing is fetched from the network.
pub fn bytes(id: &str) -> Option<Vec<u8>> {
    std::fs::read(path_of(id)?).ok()
}

/// Where its card is kept, beside the other sections' cards.
pub fn small_file(id: &str) -> Option<PathBuf> {
    mine_id(id).map(|_| super::dir().join("small").join(format!("{id}.jpg")))
}

/// Newest first: the stamp is in the name.
pub fn list() -> Vec<Picture> {
    let mut ids: Vec<String> = std::fs::read_dir(dir())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let stem = name.strip_suffix(".jpg")?;
            mine_id(&format!("{PREFIX}{stem}")).map(|_| format!("{PREFIX}{stem}"))
        })
        .collect();
    ids.sort();
    ids.reverse();
    ids.into_iter().map(|id| Picture { id, title: String::new() }).collect()
}

/// Windows' own file picker, one picture at a time.
fn pick() -> Option<PathBuf> {
    let filter: Vec<u16> = "Pictures\0*.jpg;*.jpeg;*.png\0All files\0*.*\0\0".encode_utf16().collect();
    let mut file = vec![0u16; 1024];
    let mut ofn = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(file.as_mut_ptr()),
        nMaxFile: file.len() as u32,
        Flags: OFN_FILEMUSTEXIST | OFN_EXPLORER | OFN_HIDEREADONLY,
        ..Default::default()
    };
    if !unsafe { GetOpenFileNameW(&mut ofn) }.as_bool() {
        return None;
    }
    let end = file.iter().position(|&c| c == 0).unwrap_or(file.len());
    let chosen = String::from_utf16_lossy(&file[..end]);
    (!chosen.is_empty()).then(|| PathBuf::from(chosen))
}

/// Copies the chosen picture in and makes its card. Returns the new id.
pub fn add() -> Option<String> {
    let src = pick()?;
    let data = std::fs::read(src).ok()?;
    // The decoder and the "is this a picture" check speak the same formats.
    if !sources::is_picture(&data) {
        return None;
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_millis();
    let id = format!("{PREFIX}{stamp}");
    let dst = dir().join(format!("{stamp}.jpg"));
    super::write_whole(&dst, &data).ok()?;
    if let Some(small) = small_file(&id) {
        let _ = crate::render::image::save_cut(&data, THUMB, &small);
    }
    Some(id)
}

/// Forgets one of our pictures; the desktop keeps whatever it shows.
pub fn remove(id: &str) {
    if let Some(p) = path_of(id) {
        let _ = std::fs::remove_file(p);
    }
    if let Some(s) = small_file(id) {
        let _ = std::fs::remove_file(s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_own_ids_are_accepted() {
        assert_eq!(mine_id("my-1730000000000"), Some("1730000000000"));
        assert_eq!(mine_id("my-holiday_1"), Some("holiday_1"));
        for bad in ["wh-1", "OHR.A_1", "my-", "my-a/../b", "my-a&b", "my-a.jpg"] {
            assert_eq!(mine_id(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_file_name_leads_back_to_an_id() {
        let p = std::path::Path::new(r"D:\App\data\wallpapers\mine\1730000000000.jpg");
        assert_eq!(mine_id(&format!("{PREFIX}{}", p.file_stem().unwrap().to_string_lossy())), Some("1730000000000"));
    }
}
