//! Video preview with Media Foundation (system codecs): the first frame and a
//! seek frame at a chosen time. Decoding stops after the requested frame, so
//! a preview never decodes the whole file.

use crate::image::ensure_com;
use std::sync::OnceLock;
use windows::core::{GUID, HSTRING, Interface, PROPVARIANT};
use windows::Win32::Media::MediaFoundation::{
    IMF2DBuffer, IMFAttributes, IMFMediaType, IMFSample, IMFSourceReader, MFCreateAttributes,
    MFCreateMediaType, MFCreateSourceReaderFromURL, MFMediaType_Video, MFStartup, MFVideoFormat_RGB32,
    MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_PD_DURATION,
    MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED,
    MF_SOURCE_READERF_ENDOFSTREAM, MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING,
    MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_SOURCE_READER_MEDIASOURCE, MF_VERSION,
};

static MF: OnceLock<Result<(), String>> = OnceLock::new();

fn ensure_mf() -> Result<(), String> {
    ensure_com();
    MF.get_or_init(|| unsafe {
        MFStartup(MF_VERSION, 0).map_err(|e| format!("Media Foundation start: {e}"))
    })
    .clone()
}

pub struct VideoFrame {
    pub w: u32,
    pub h: u32,
    pub bgra: Vec<u8>,
}

pub struct VideoFile {
    reader: IMFSourceReader,
    stream: u32,
    pub duration_ms: f64,
    pub width: u32,
    pub height: u32,
}

/// Open a video file with the system Media Foundation source reader, asking
/// for 32-bit RGB output (video processing is enabled so the reader converts
/// the native format).
pub fn open(path: &str) -> Result<VideoFile, String> {
    ensure_mf()?;
    unsafe {
        let mut attrs: Option<IMFAttributes> = None;
        MFCreateAttributes(&mut attrs, 1).map_err(|e| format!("video attributes: {e}"))?;
        let attrs = attrs.ok_or("video attributes: none")?;
        attrs
            .SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)
            .map_err(|e| format!("video attributes: {e}"))?;
        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path), &attrs)
            .map_err(|e| format!("open video: {e}"))?;
        let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        let mt: IMFMediaType = MFCreateMediaType().map_err(|e| format!("video type: {e}"))?;
        mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
            .map_err(|e| format!("video type: {e}"))?;
        mt.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)
            .map_err(|e| format!("video type: {e}"))?;
        reader
            .SetCurrentMediaType(stream, None, &mt)
            .map_err(|e| format!("video format: {e}"))?;
        let cur = reader
            .GetCurrentMediaType(stream)
            .map_err(|e| format!("video format: {e}"))?;
        let fs = cur.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(0);
        let width = (fs >> 32) as u32;
        let height = (fs & 0xFFFF_FFFF) as u32;
        let dur = reader
            .GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)
            .ok()
            .and_then(|pv| i64::try_from(&pv).ok())
            .unwrap_or(0);
        Ok(VideoFile { reader, stream, duration_ms: dur as f64 / 10_000.0, width, height })
    }
}

impl VideoFile {
    /// Decode the next video frame (first frame when `seek_ms` is None, else
    /// the first frame at or after `seek_ms`). Stream ticks and format
    /// changes are skipped; the reader is not asked for anything after the
    /// returned frame.
    pub fn frame_at(&self, seek_ms: Option<u32>) -> Result<VideoFrame, String> {
        unsafe {
            // After a seek the reader delivers frames from the keyframe before
            // the target; keep the first frame at or after the target time.
            let target_ticks: Option<i64> = seek_ms.map(|ms| ms as i64 * 10_000);
            if let Some(ms) = seek_ms {
                let pos = PROPVARIANT::from(ms as i64 * 10_000);
                self.reader
                    .SetCurrentPosition(&GUID::zeroed(), &pos)
                    .map_err(|e| format!("video seek: {e}"))?;
            }
            let stream = self.stream;
            let max_reads = if seek_ms.is_some() { 2000 } else { 400 };
            for _ in 0..max_reads {
                let mut flags = 0u32;
                let mut ts = 0i64;
                let mut sample: Option<IMFSample> = None;
                self.reader
                    .ReadSample(stream, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))
                    .map_err(|e| format!("read video frame: {e}"))?;
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    return Err("end of video".into());
                }
                if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
                    continue;
                }
                let Some(sample) = sample else { continue };
                if let Some(t) = target_ticks {
                    // 0.5 ms slack for frames stored on the millisecond grid.
                    if ts < t - 5_000 {
                        continue;
                    }
                }
                let buf = sample
                    .ConvertToContiguousBuffer()
                    .map_err(|e| format!("video buffer: {e}"))?;
                let mut width = self.width;
                let mut height = self.height;
                if width == 0 || height == 0 {
                    let cur = self
                        .reader
                        .GetCurrentMediaType(stream)
                        .map_err(|e| format!("video format: {e}"))?;
                    let fs = cur.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(0);
                    width = (fs >> 32) as u32;
                    height = (fs & 0xFFFF_FFFF) as u32;
                }
                if width == 0 || height == 0 {
                    return Err("video frame has no size".into());
                }
                // RGB32 in memory is B, G, R, X (D3DFMT_X8R8G8B8). Negative
                // pitch/stride means the rows are stored bottom-up.
                unsafe fn copy_rows(base: *const u8, pitch: i32, width: usize, height: usize, bgra: &mut [u8]) {
                    let row_bytes = width * 4;
                    let abs_pitch = pitch.unsigned_abs() as usize;
                    for y in 0..height {
                        let src_row = if pitch >= 0 {
                            base.add(y * abs_pitch)
                        } else {
                            base.offset((height - 1 - y) as isize * pitch as isize)
                        };
                        let src = std::slice::from_raw_parts(src_row, row_bytes);
                        let dst = &mut bgra[y * row_bytes..(y + 1) * row_bytes];
                        for x in 0..width {
                            dst[x * 4] = src[x * 4];
                            dst[x * 4 + 1] = src[x * 4 + 1];
                            dst[x * 4 + 2] = src[x * 4 + 2];
                            dst[x * 4 + 3] = 255;
                        }
                    }
                }
                let row_bytes = width as usize * 4;
                let mut bgra = vec![0u8; width as usize * height as usize * 4];
                let mut ok = false;
                // Preferred: a 2D buffer with its own pitch.
                if let Ok(buf2d) = buf.cast::<IMF2DBuffer>() {
                    let mut scan0: *mut u8 = std::ptr::null_mut();
                    let mut pitch = 0i32;
                    if buf2d.Lock2D(&mut scan0, &mut pitch).is_ok() {
                        if !scan0.is_null() && pitch.unsigned_abs() as usize >= row_bytes {
                            copy_rows(scan0, pitch, width as usize, height as usize, &mut bgra);
                            ok = true;
                        }
                        let _ = buf2d.Unlock2D();
                    }
                }
                // Fallback: a plain contiguous buffer (RGB32 output of the
                // source reader); stride from the current media type.
                if !ok {
                    let mut stride = 0i32;
                    if let Ok(cur) = self.reader.GetCurrentMediaType(stream) {
                        stride = cur.GetUINT32(&MF_MT_DEFAULT_STRIDE).unwrap_or(0) as i32;
                    }
                    if stride == 0 {
                        stride = row_bytes as i32;
                    }
                    let mut data: *mut u8 = std::ptr::null_mut();
                    let mut max_len = 0u32;
                    let mut cur_len = 0u32;
                    if buf.Lock(&mut data, Some(&mut max_len), Some(&mut cur_len)).is_ok() {
                        let abs_pitch = stride.unsigned_abs() as usize;
                        if !data.is_null()
                            && abs_pitch >= row_bytes
                            && cur_len as usize >= abs_pitch * height as usize
                        {
                            copy_rows(data, stride, width as usize, height as usize, &mut bgra);
                            ok = true;
                        }
                        let _ = buf.Unlock();
                    }
                }
                if !ok {
                    return Err("video frame has an unexpected layout".into());
                }
                return Ok(VideoFrame { w: width, h: height, bgra });
            }
            Err("no video frame at the requested time".into())
        }
    }
}
