//! Image decoding with WIC (Windows Imaging Component): JPEG, PNG, GIF
//! (first frame), BMP, WebP and AVIF (the WebP and AVIF codecs come from the
//! installed Windows image extensions; WIC finds them through the decoders).

use crate::surface::fit_dims;
use std::sync::Once;
use windows::core::{GUID, HSTRING};
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Imaging::{
    IWICBitmapFrameDecode, IWICImagingFactory, IWICPalette, CLSID_WICImagingFactory,
    CLSID_WICImagingFactory2, GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone,
    WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

static COM: Once = Once::new();

/// Initialize the process for WinRT, COM and WIC (multithreaded apartment).
pub fn ensure_com() {
    COM.call_once(|| unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    });
}

pub struct Decoded {
    /// Size after fitting into the pane (the buffer is `w` x `h` BGRA).
    pub w: u32,
    pub h: u32,
    /// Source size (before fitting).
    pub src_w: u32,
    pub src_h: u32,
    pub bgra: Vec<u8>,
}

fn factory() -> Result<IWICImagingFactory, String> {
    unsafe {
        CoCreateInstance(&CLSID_WICImagingFactory2, None, CLSCTX_INPROC_SERVER)
            .or_else(|_| CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER))
            .map_err(|e| format!("WIC factory: {e}"))
    }
}

/// Decode the first frame of an image file and scale it to fit `max_w`x`max_h`.
pub fn decode_image_path(path: &str, max_w: u32, max_h: u32) -> Result<Decoded, String> {
    ensure_com();
    let f = factory()?;
    unsafe {
        let decoder = f
            .CreateDecoderFromFilename(
                &HSTRING::from(path),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )
            .map_err(|e| format!("no decoder for this image ({e})"))?;
        let frame = decoder.GetFrame(0).map_err(|e| format!("image frame: {e}"))?;
        decode_frame_fit(&f, &frame, max_w, max_h)
    }
}

/// Decode an image (for example a PDF page rendered to PNG) from memory bytes
/// and scale it to fit `max_w`x`max_h`.
pub fn decode_image_memory(bytes: &[u8], max_w: u32, max_h: u32) -> Result<Decoded, String> {
    ensure_com();
    let f = factory()?;
    unsafe {
        let stream = f.CreateStream().map_err(|e| format!("WIC stream: {e}"))?;
        stream
            .InitializeFromMemory(bytes)
            .map_err(|e| format!("WIC stream memory: {e}"))?;
        let decoder = f
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
            .map_err(|e| format!("decode image data: {e}"))?;
        let frame = decoder.GetFrame(0).map_err(|e| format!("image frame: {e}"))?;
        decode_frame_fit(&f, &frame, max_w, max_h)
    }
}

unsafe fn decode_frame_fit(
    f: &IWICImagingFactory,
    frame: &IWICBitmapFrameDecode,
    max_w: u32,
    max_h: u32,
) -> Result<Decoded, String> {
    let (mut sw, mut sh) = (0u32, 0u32);
    frame
        .GetSize(&mut sw, &mut sh)
        .map_err(|e| format!("image size: {e}"))?;
    if sw == 0 || sh == 0 {
        return Err("image has no pixels".into());
    }
    let (dw, dh) = fit_dims(sw, sh, max_w.max(1), max_h.max(1));
    let scaler = f.CreateBitmapScaler().map_err(|e| format!("WIC scaler: {e}"))?;
    scaler
        .Initialize(frame, dw, dh, WICBitmapInterpolationModeFant)
        .map_err(|e| format!("scale image: {e}"))?;
    let conv = f.CreateFormatConverter().map_err(|e| format!("WIC converter: {e}"))?;
    conv.Initialize(
        &scaler,
        &GUID_WICPixelFormat32bppBGRA,
        WICBitmapDitherTypeNone,
        None::<&IWICPalette>,
        0.0,
        WICBitmapPaletteTypeCustom,
    )
    .map_err(|e| format!("convert image: {e}"))?;
    let mut bgra = vec![0u8; dw as usize * dh as usize * 4];
    conv.CopyPixels(std::ptr::null(), dw * 4, &mut bgra)
        .map_err(|e| format!("copy image pixels: {e}"))?;
    Ok(Decoded { w: dw, h: dh, src_w: sw, src_h: sh, bgra })
}

/// GUID re-export used by tests of the pixel layout.
#[allow(dead_code)]
pub const PIXEL_FORMAT_BGRA: GUID = GUID_WICPixelFormat32bppBGRA;
