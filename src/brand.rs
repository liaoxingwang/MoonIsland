//! MoonIsland's own logo, embedded in the binary so the dock, Start button
//! and icon fallbacks always show the project's artwork rather than a shell
//! placeholder or a stale cached icon.

use std::cell::RefCell;
use std::collections::HashMap;

use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory, WICBitmapInterpolationModeHighQualityCubic,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::Result;

use crate::render::device::RenderDevice;
use crate::render::image::upload_pbgra;

/// `res/moonisland-preview.png` at 128x128, premultiplied BGRA.
const LOGO_PX: u32 = 128;
const LOGO: &[u8] = include_bytes!("../res/moonisland-logo.bgra");

/// The raw premultiplied pixels and their side, for painters without a device.
pub const BYTES: &[u8] = LOGO;
pub const SIDE: u32 = LOGO_PX;

thread_local! {
    /// One GPU bitmap per requested size; the UI owns one device.
    static CACHE: RefCell<HashMap<u32, ID2D1Bitmap1>> = RefCell::new(HashMap::new());
}

/// The project logo at `px` square, drawn on `dev`.
pub fn logo(dev: &RenderDevice, px: i32) -> Result<ID2D1Bitmap1> {
    let side = px.max(1) as u32;
    if let Some(bmp) = CACHE.with(|c| c.borrow().get(&side).cloned()) {
        return Ok(bmp);
    }
    let out = if side == LOGO_PX {
        LOGO.to_vec()
    } else {
        unsafe {
            let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let src = wic.CreateBitmapFromMemory(LOGO_PX, LOGO_PX, &GUID_WICPixelFormat32bppPBGRA, LOGO_PX * 4, LOGO)?;
            let scaler = wic.CreateBitmapScaler()?;
            scaler.Initialize(&src, side, side, WICBitmapInterpolationModeHighQualityCubic)?;
            let mut out = vec![0u8; (side * side * 4) as usize];
            scaler.CopyPixels(std::ptr::null(), side * 4, &mut out)?;
            out
        }
    };
    let bmp = upload_pbgra(dev, side, side, &out)?;
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() > 16 {
            c.clear();
        }
        c.insert(side, bmp.clone());
    });
    Ok(bmp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_embedded_logo_is_a_full_square_of_premultiplied_pixels() {
        assert_eq!(LOGO.len(), (LOGO_PX * LOGO_PX * 4) as usize);
        // The dark rounded corner is opaque; the outside of the rounding is clear.
        assert_eq!(LOGO[3], 0);
        let middle = ((LOGO_PX / 2 * LOGO_PX) + LOGO_PX / 2) as usize * 4;
        assert_eq!(LOGO[middle + 3], 255);
    }
}
