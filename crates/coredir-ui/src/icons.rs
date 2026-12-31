//! Icon pixel buffers and the RAM icon cache with a hard byte cap (LRU).
//!
//! The shell worker extracts icons and hands back `IconImage` buffers
//! (premultiplied BGRA, top-down). `IconCache` keeps them keyed by an icon
//! class string ("dir", "ext:jpg", "file", "path:C:\\..."). The cache never
//! holds more than `cap_bytes` of accounted memory (64 bytes of bookkeeping
//! per entry plus the pixel bytes): inserts evict the least recently used
//! icons until the new one fits.

use std::collections::HashMap;
use std::sync::Arc;

/// Icon class, e.g. "dir", "ext:jpg", "file" or "path:C:\x\app.exe".
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct IconKey(pub String);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IconImage {
    pub width: u16,
    pub height: u16,
    /// Premultiplied BGRA, top-down, width * height * 4 bytes.
    pub bgra: Vec<u8>,
}

impl IconImage {
    pub fn byte_len(&self) -> usize {
        self.bgra.len()
    }

    /// Solid-color icon (tests and the cache flood hook). `rgba` is straight
    /// (not premultiplied) RGBA; the stored bytes are premultiplied BGRA.
    pub fn synthetic(width: u16, height: u16, rgba: [u8; 4]) -> Self {
        let a = rgba[3] as u32;
        let pm = |c: u8| -> u8 { ((c as u32 * a + 127) / 255) as u8 };
        let (b, g, r, al) = (pm(rgba[2]), pm(rgba[1]), pm(rgba[0]), rgba[3]);
        let mut bgra = Vec::with_capacity(width as usize * height as usize * 4);
        for _ in 0..(width as usize * height as usize) {
            bgra.extend_from_slice(&[b, g, r, al]);
        }
        Self { width, height, bgra }
    }
}

pub const ICON_CACHE_CAP_BYTES: usize = 4 * 1024 * 1024;
/// Bookkeeping cost charged for each resident icon.
const ENTRY_OVERHEAD: usize = 64;

struct Entry {
    image: Arc<IconImage>,
    /// Monotonic tick of the last use; larger = more recent.
    used: u64,
}

pub struct IconCache {
    cap: usize,
    entries: HashMap<IconKey, Entry>,
    used_bytes: usize,
    tick: u64,
    evictions: u64,
}

impl IconCache {
    pub fn new(cap_bytes: usize) -> Self {
        Self { cap: cap_bytes, entries: HashMap::new(), used_bytes: 0, tick: 0, evictions: 0 }
    }

    pub fn cap_bytes(&self) -> usize {
        self.cap
    }

    pub fn used_bytes(&self) -> usize {
        self.used_bytes
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn evictions(&self) -> u64 {
        self.evictions
    }

    fn cost(image: &IconImage) -> usize {
        ENTRY_OVERHEAD + image.byte_len()
    }

    fn next_tick(&mut self) -> u64 {
        self.tick = self.tick.wrapping_add(1);
        self.tick
    }

    /// Store an icon. Returns false when one icon alone is larger than the
    /// whole cache (it is not stored). Evicts the least recently used icons
    /// until the new entry fits; replacing a key does not double count.
    pub fn insert(&mut self, key: IconKey, image: Arc<IconImage>) -> bool {
        let cost = Self::cost(&image);
        if cost > self.cap {
            return false;
        }
        if let Some(old) = self.entries.remove(&key) {
            self.used_bytes -= Self::cost(&old.image);
        }
        while self.used_bytes + cost > self.cap {
            let Some(victim) = self
                .entries
                .iter()
                .min_by_key(|(_, e)| e.used)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            if let Some(e) = self.entries.remove(&victim) {
                self.used_bytes -= Self::cost(&e.image);
                self.evictions += 1;
            }
        }
        let used = self.next_tick();
        self.entries.insert(key, Entry { image, used });
        self.used_bytes += cost;
        true
    }

    /// Look up an icon and mark it most recently used.
    pub fn get(&mut self, key: &IconKey) -> Option<Arc<IconImage>> {
        let used = self.next_tick();
        let e = self.entries.get_mut(key)?;
        e.used = used;
        Some(Arc::clone(&e.image))
    }

    /// Look up an icon without changing its recency.
    pub fn peek(&self, key: &IconKey) -> Option<Arc<IconImage>> {
        self.entries.get(key).map(|e| Arc::clone(&e.image))
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.used_bytes = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(s: &str) -> IconKey {
        IconKey(s.to_string())
    }

    fn large_icon(r: u8) -> Arc<IconImage> {
        // 48 x 48 x 4 = 9216 bytes + 64 overhead = 9280 bytes.
        Arc::new(IconImage::synthetic(48, 48, [r, 0, 0, 255]))
    }

    #[test]
    fn synthetic_pixels_are_premultiplied_bgra() {
        let img = IconImage::synthetic(2, 1, [200, 100, 50, 128]);
        assert_eq!(img.byte_len(), 8);
        // r = 200*128/255 = 100, g = 100*128/255 = 50, b = 50*128/255 = 25
        assert_eq!(&img.bgra[0..4], &[25, 50, 100, 128]);
        let img = IconImage::synthetic(1, 1, [10, 20, 30, 0]);
        assert_eq!(&img.bgra[0..4], &[0, 0, 0, 0]);
        let img = IconImage::synthetic(1, 1, [10, 20, 30, 255]);
        assert_eq!(&img.bgra[0..4], &[30, 20, 10, 255]);
    }

    #[test]
    fn cap_is_never_exceeded_and_lru_is_evicted_first() {
        // Cap holds exactly 3 large icons (3 * 9280 = 27840).
        let mut c = IconCache::new(3 * 9280);
        assert!(c.insert(key("a"), large_icon(1)));
        assert!(c.insert(key("b"), large_icon(2)));
        assert!(c.insert(key("c"), large_icon(3)));
        assert_eq!(c.len(), 3);
        assert_eq!(c.used_bytes(), 3 * 9280);
        assert!(c.used_bytes() <= c.cap_bytes());
        assert_eq!(c.evictions(), 0);

        // Touch "a" so "b" becomes the least recently used.
        assert!(c.get(&key("a")).is_some());
        assert!(c.insert(key("d"), large_icon(4)));
        assert_eq!(c.len(), 3);
        assert!(c.used_bytes() <= c.cap_bytes());
        assert_eq!(c.evictions(), 1);
        assert!(c.peek(&key("a")).is_some());
        assert!(c.peek(&key("b")).is_none(), "least recently used icon must be gone");
        assert!(c.peek(&key("c")).is_some() && c.peek(&key("d")).is_some());

        // peek does not change recency: "c" (never touched since insert) is
        // now the oldest, not "a" (refreshed by get above).
        assert!(c.peek(&key("a")).is_some());
        assert!(c.insert(key("e"), large_icon(5)));
        assert!(c.peek(&key("c")).is_none(), "c must be the next evicted");
        assert!(c.peek(&key("a")).is_some() && c.peek(&key("d")).is_some() && c.peek(&key("e")).is_some());
        assert_eq!(c.evictions(), 2);
        // Now "a" is the least recently used one.
        assert!(c.insert(key("f"), large_icon(6)));
        assert!(c.peek(&key("a")).is_none());
        assert_eq!(c.evictions(), 3);
    }

    #[test]
    fn many_inserts_stay_under_cap() {
        let mut c = IconCache::new(ICON_CACHE_CAP_BYTES);
        let mut peak = 0usize;
        for i in 0..1000u32 {
            let s = format!("path:{}", i % 640);
            assert!(c.insert(key(&s), large_icon((i % 251) as u8)));
            peak = peak.max(c.used_bytes());
            assert!(c.used_bytes() <= c.cap_bytes());
        }
        assert!(peak > ICON_CACHE_CAP_BYTES - 10_000 && peak <= ICON_CACHE_CAP_BYTES, "peak {peak}");
        assert!(c.evictions() > 300);
        assert!(c.len() <= ICON_CACHE_CAP_BYTES / 9280);
        assert!(c.used_bytes() <= c.cap_bytes());
    }

    #[test]
    fn oversize_icon_is_rejected() {
        let mut c = IconCache::new(10_000);
        // 64 x 64 x 4 = 16384 bytes + 64 > 10_000.
        let big = Arc::new(IconImage::synthetic(64, 64, [1, 2, 3, 255]));
        assert!(!c.insert(key("big"), big));
        assert_eq!(c.len(), 0);
        assert_eq!(c.used_bytes(), 0);
        // A small icon still fits.
        assert!(c.insert(key("small"), Arc::new(IconImage::synthetic(16, 16, [1, 2, 3, 255]))));
        assert_eq!(c.used_bytes(), 64 + 1024);
    }

    #[test]
    fn replacing_a_key_does_not_double_count() {
        let mut c = IconCache::new(3 * 9280 + 64 + 1024);
        assert!(c.insert(key("a"), large_icon(1)));
        assert!(c.insert(key("b"), large_icon(2)));
        let before = c.used_bytes();
        // Same key, smaller image: total must drop by the difference, no eviction.
        c.insert(key("a"), Arc::new(IconImage::synthetic(16, 16, [9, 9, 9, 255])));
        assert_eq!(c.used_bytes(), before - 9280 + 64 + 1024);
        assert_eq!(c.evictions(), 0);
        assert_eq!(c.len(), 2);
        // Same key replaces the image and refreshes recency.
        assert_eq!(c.peek(&key("a")).unwrap().width, 16);
        c.clear();
        assert_eq!(c.len(), 0);
        assert_eq!(c.used_bytes(), 0);
    }
}
