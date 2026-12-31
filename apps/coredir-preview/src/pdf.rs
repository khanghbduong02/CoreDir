//! PDF preview with the Windows.Data.Pdf system renderer: load the file as a
//! stream, render one page to an in-memory PNG stream, decode that with WIC
//! and scale it to fit the pane.

use crate::image::{decode_image_memory, ensure_com, Decoded};
use crate::surface::fit_dims;
use windows::core::HSTRING;
use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
use windows::Storage::Streams::{DataReader, IRandomAccessStream, InMemoryRandomAccessStream};
use windows::Storage::{FileAccessMode, StorageFile};

pub struct PdfDoc {
    pub path: String,
    pub pages: u32,
    doc: PdfDocument,
    /// The document stream stays alive as long as the PDF document does.
    _stream: IRandomAccessStream,
}

/// Open a PDF file and keep the document for page stepping.
pub fn open_pdf(path: &str) -> Result<PdfDoc, String> {
    ensure_com();
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path))
        .map_err(|e| format!("open PDF file: {e}"))?
        .get()
        .map_err(|e| format!("open PDF file: {e}"))?;
    let stream = file
        .OpenAsync(FileAccessMode::Read)
        .map_err(|e| format!("open PDF stream: {e}"))?
        .get()
        .map_err(|e| format!("open PDF stream: {e}"))?;
    let doc = PdfDocument::LoadFromStreamAsync(&stream)
        .map_err(|e| format!("load PDF: {e}"))?
        .get()
        .map_err(|e| format!("load PDF: {e}"))?;
    let pages = doc.PageCount().map_err(|e| format!("PDF page count: {e}"))?;
    if pages == 0 {
        return Err("PDF has no pages".into());
    }
    Ok(PdfDoc { path: path.to_string(), pages, doc, _stream: stream })
}

impl PdfDoc {
    /// Render page `index` (0-based) fitted into `max_w`x`max_h`.
    pub fn render_page(&self, index: u32, max_w: u32, max_h: u32) -> Result<Decoded, String> {
        if index >= self.pages {
            return Err(format!("page {} is not in this PDF ({} pages)", index + 1, self.pages));
        }
        let page = self.doc.GetPage(index).map_err(|e| format!("PDF page: {e}"))?;
        let sz = page.Size().map_err(|e| format!("PDF page size: {e}"))?;
        if !(sz.Width > 0.0) || !(sz.Height > 0.0) {
            return Err("PDF page has no size".into());
        }
        let (dw, dh) = fit_dims(sz.Width.round() as u32, sz.Height.round() as u32, max_w.max(1), max_h.max(1));
        let out = InMemoryRandomAccessStream::new().map_err(|e| format!("PDF output stream: {e}"))?;
        let opts = PdfPageRenderOptions::new().map_err(|e| format!("PDF render options: {e}"))?;
        let _ = opts.SetDestinationWidth(dw);
        let _ = opts.SetDestinationHeight(dh);
        page.RenderWithOptionsToStreamAsync(&out, &opts)
            .map_err(|e| format!("render PDF page: {e}"))?
            .get()
            .map_err(|e| format!("render PDF page: {e}"))?;
        let len = out.Size().map_err(|e| format!("PDF image size: {e}"))? as usize;
        if len == 0 || len > 64 * 1024 * 1024 {
            return Err("PDF page rendered no image".into());
        }
        out.Seek(0).map_err(|e| format!("PDF image stream: {e}"))?;
        let input = out.GetInputStreamAt(0).map_err(|e| format!("PDF image stream: {e}"))?;
        let reader = DataReader::CreateDataReader(&input).map_err(|e| format!("PDF image reader: {e}"))?;
        let op = reader.LoadAsync(len as u32).map_err(|e| format!("PDF image read: {e}"))?;
        let _loaded: u32 = op.get().map_err(|e| format!("PDF image read: {e}"))?;
        let mut bytes = vec![0u8; len];
        reader.ReadBytes(&mut bytes).map_err(|e| format!("PDF image read: {e}"))?;
        let mut dec = decode_image_memory(&bytes, max_w.max(1), max_h.max(1))?;
        dec.src_w = sz.Width.round() as u32;
        dec.src_h = sz.Height.round() as u32;
        Ok(dec)
    }
}
