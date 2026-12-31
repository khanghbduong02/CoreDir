//! Windows Share sheet (D-109). Files are prepared on a worker thread (WinRT
//! calls that wait can pump messages, which must not happen on our window
//! thread). The sheet itself opens on the window thread with
//! `ShowShareUIForWindow`. Based on the same public WinRT pattern used by
//! other open-source Windows file managers.

use std::sync::atomic::{AtomicUsize, Ordering};

use windows::core::{factory, implement, AgileReference, ComObject, HSTRING, Interface, IUnknownImpl};
use windows::ApplicationModel::DataTransfer::{DataRequestedEventArgs, DataTransferManager};
use windows::Foundation::Collections::{IIterable, IIterator};
use windows::Foundation::Collections::{IIterable_Impl, IIterator_Impl};
use windows::Foundation::TypedEventHandler;
use windows::Storage::{IStorageItem, StorageFile};
use windows::Win32::Foundation::{HWND, E_BOUNDS};
use windows::Win32::UI::Shell::IDataTransferManagerInterop;

/// A read-only `IIterable<IStorageItem>` over a fixed list.
#[implement(windows::Foundation::Collections::IIterable<windows::Storage::IStorageItem>)]
struct ShareItems {
    values: Vec<IStorageItem>,
}

#[implement(windows::Foundation::Collections::IIterator<windows::Storage::IStorageItem>)]
struct ShareIter {
    owner: ComObject<ShareItems>,
    current: AtomicUsize,
}

impl IIterable_Impl<IStorageItem> for ShareItems_Impl {
    fn First(&self) -> windows::core::Result<IIterator<IStorageItem>> {
        Ok(ComObject::new(ShareIter { owner: self.to_object(), current: AtomicUsize::new(0) }).into_interface())
    }
}

impl IIterator_Impl<IStorageItem> for ShareIter_Impl {
    fn Current(&self) -> windows::core::Result<IStorageItem> {
        self.owner.get().values.get(self.current.load(Ordering::Relaxed)).cloned().ok_or_else(|| windows::core::Error::from(E_BOUNDS))
    }
    fn HasCurrent(&self) -> windows::core::Result<bool> {
        Ok(self.current.load(Ordering::Relaxed) < self.owner.get().values.len())
    }
    fn MoveNext(&self) -> windows::core::Result<bool> {
        let cur = self.current.load(Ordering::Relaxed);
        if cur < self.owner.get().values.len() {
            self.current.store(cur + 1, Ordering::Relaxed);
            Ok(true)
        } else {
            Ok(false)
        }
    }
    fn GetMany(&self, items: &mut [Option<IStorageItem>]) -> windows::core::Result<u32> {
        let mut n = 0;
        for slot in items.iter_mut() {
            if !self.MoveNext()? {
                break;
            }
            *slot = Some(self.Current()?);
            n += 1;
        }
        Ok(n)
    }
}

/// Files turned into WinRT storage items, safe to send to the window thread.
pub struct Prepared {
    items: AgileReference<IIterable<IStorageItem>>,
    pub count: usize,
}

/// Prepare files for sharing. Blocks (WinRT async `.get()`) so call it on a
/// worker thread, not on the window thread.
pub fn prepare(paths: &[String]) -> Result<Prepared, String> {
    if paths.is_empty() {
        return Err("Select at least one file to share".into());
    }
    let mut values: Vec<IStorageItem> = Vec::with_capacity(paths.len());
    for p in paths {
        let h = HSTRING::from(p.as_str());
        let file = StorageFile::GetFileFromPathAsync(&h).and_then(|op| op.get()).map_err(|e| format!("{p}: {e}"))?;
        let item: IStorageItem = file.cast().map_err(|e| format!("{p}: {e}"))?;
        values.push(item);
    }
    let iterable: IIterable<IStorageItem> = ComObject::new(ShareItems { values }).into_interface();
    let items = AgileReference::new(&iterable).map_err(|e| format!("Could not prepare share items: {e}"))?;
    Ok(Prepared { items, count: paths.len() })
}

/// Open the Windows Share sheet for the prepared files. Must run on the
/// window's UI thread with an initialized COM apartment.
pub fn show(hwnd: HWND, prepared: &Prepared, title: &str) -> Result<(), String> {
    unsafe {
        let supported = DataTransferManager::IsSupported().unwrap_or(false);
        if !supported {
            return Err("Sharing is not available on this PC".into());
        }
        let interop: IDataTransferManagerInterop = factory::<DataTransferManager, IDataTransferManagerInterop>().map_err(|e| format!("Share is not available: {e}"))?;
        let dtm: DataTransferManager = interop.GetForWindow(hwnd).map_err(|e| format!("Share is not available: {e}"))?;
        // Only the agile reference (Send + Sync) goes into the handler; the
        // items are resolved on the thread that raises DataRequested.
        let agile = prepared.items.clone();
        let title_h = HSTRING::from(title);
        let desc_h = HSTRING::from(format!("Shared from CoreDir ({} item{})", prepared.count, if prepared.count == 1 { "" } else { "s" }));
        let _ = dtm.DataRequested(&TypedEventHandler::<DataTransferManager, DataRequestedEventArgs>::new(move |_sender, args| {
            if let Some(args) = args.as_ref() {
                if let Ok(req) = args.Request() {
                    if let Ok(pkg) = req.Data() {
                        if let Ok(items) = agile.resolve() {
                            let _ = pkg.SetStorageItemsReadOnly(&items);
                        }
                        if let Ok(props) = pkg.Properties() {
                            let _ = props.SetTitle(&title_h);
                            let _ = props.SetDescription(&desc_h);
                        }
                    }
                }
            }
            Ok(())
        }))
        .map_err(|e| format!("Could not start sharing: {e}"))?;
        interop.ShowShareUIForWindow(hwnd).map_err(|e| format!("Could not open the share sheet: {e}"))?;
        Ok(())
    }
}

