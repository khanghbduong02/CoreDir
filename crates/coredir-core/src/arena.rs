//! Flat row arena: names in one UTF-8 buffer, fixed 32-byte row metadata,
//! and a 32-bit index list for sort order.

use std::cmp::Ordering;

pub const FLAG_DIR: u32 = 1 << 0;
pub const FLAG_HIDDEN: u32 = 1 << 1;
pub const FLAG_SYSTEM: u32 = 1 << 2;
pub const FLAG_REPARSE: u32 = 1 << 3;
pub const FLAG_READONLY: u32 = 1 << 4;

/// One row. 32 bytes, copy-free. Offsets point into the arena's name buffer.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct RowMeta {
    /// Byte offset of the name in the name buffer.
    pub name_off: u32,
    /// Name length in bytes (UTF-8).
    pub name_len: u32,
    /// Byte offset of the extension (without the dot) in the name buffer.
    /// 0 means the name has no extension.
    pub ext_off: u32,
    /// `FLAG_*` bits.
    pub attrs: u32,
    /// File size in bytes (0 for folders).
    pub size: u64,
    /// Last write time as a Windows FILETIME (100 ns ticks since 1601, UTC).
    /// Stored as one integer so date sort is a plain integer compare.
    pub mtime: u64,
}

impl RowMeta {
    #[inline]
    pub fn is_dir(&self) -> bool {
        self.attrs & FLAG_DIR != 0
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SortKey {
    Name,
    Size,
    DateModified,
    Type,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SortSpec {
    pub key: SortKey,
    pub descending: bool,
    /// Folders always sort before files, also when descending (Explorer behavior).
    pub folders_first: bool,
}

impl Default for SortSpec {
    fn default() -> Self {
        Self { key: SortKey::Name, descending: false, folders_first: true }
    }
}

/// Flat row arena for one pane.
pub struct RowArena {
    names: Vec<u8>,
    rows: Vec<RowMeta>,
    order: Vec<u32>,
    parent: Vec<u16>,
}

impl Default for RowArena {
    fn default() -> Self {
        Self::new()
    }
}

impl RowArena {
    pub fn new() -> Self {
        Self {
            names: Vec::new(),
            rows: Vec::new(),
            order: Vec::new(),
            parent: Vec::new(),
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Reserve room for more rows so a large directory load does not reallocate.
    pub fn reserve(&mut self, rows: usize, name_bytes: usize) {
        self.rows.reserve(rows);
        self.order.reserve(rows);
        self.names.reserve(name_bytes);
    }

    /// Drop all rows but keep the buffers (no allocator churn when switching folders).
    pub fn clear_rows(&mut self) {
        self.names.clear();
        self.rows.clear();
        self.order.clear();
    }

    /// Drop rows and the parent folder.
    pub fn clear(&mut self) {
        self.clear_rows();
        self.parent.clear();
    }

    /// Bytes held by the arena buffers (capacity, not just length).
    pub fn capacity_bytes(&self) -> usize {
        self.names.capacity()
            + self.rows.capacity() * std::mem::size_of::<RowMeta>()
            + self.order.capacity() * std::mem::size_of::<u32>()
            + self.parent.capacity() * std::mem::size_of::<u16>()
    }

    /// Set the folder path this arena lists. Stored as UTF-16 without a trailing
    /// separator, except for roots such as `D:\`.
    pub fn set_parent(&mut self, path_utf16: &[u16]) {
        self.parent.clear();
        self.parent.extend_from_slice(path_utf16);
        while self.parent.len() > 1
            && *self.parent.last().unwrap() == b'\\' as u16
            && !Self::is_root(&self.parent)
        {
            self.parent.pop();
        }
    }

    fn is_root(p: &[u16]) -> bool {
        p.len() == 3 && p[1] == b':' as u16 && p[2] == b'\\' as u16
    }

    #[inline]
    pub fn parent_utf16(&self) -> &[u16] {
        &self.parent
    }

    /// Append one row. Names are stored as UTF-8. Returns the row index.
    pub fn push(&mut self, name: &str, size: u64, mtime: u64, attrs: u32) -> u32 {
        let name_off = self.names.len();
        let name_len = name.len();
        self.names.extend_from_slice(name.as_bytes());

        // Extension: text after the last '.', but not for ".name" (dot at 0)
        // and not for a trailing dot ("name.").
        let mut ext_off = 0u32;
        if let Some(dot) = name.rfind('.') {
            if dot > 0 && dot + 1 < name_len {
                ext_off = (name_off + dot + 1) as u32;
            }
        }

        let idx = self.rows.len() as u32;
        self.rows.push(RowMeta {
            name_off: name_off as u32,
            name_len: name_len as u32,
            ext_off,
            attrs,
            size,
            mtime,
        });
        self.order.push(idx);
        idx
    }

    #[inline]
    pub fn meta(&self, row: usize) -> &RowMeta {
        &self.rows[row]
    }

    /// Name of a row as UTF-8. Row indexes are storage indexes, not sorted positions.
    #[inline]
    pub fn name(&self, row: usize) -> &str {
        let m = &self.rows[row];
        let start = m.name_off as usize;
        let end = start + m.name_len as usize;
        // SAFETY: names are only appended from `&str`.
        unsafe { std::str::from_utf8_unchecked(&self.names[start..end]) }
    }

    /// Extension of a row without the dot, or "" when there is none.
    #[inline]
    pub fn ext(&self, row: usize) -> &str {
        let m = &self.rows[row];
        if m.ext_off == 0 {
            return "";
        }
        let start = m.ext_off as usize;
        let end = m.name_off as usize + m.name_len as usize;
        // SAFETY: `ext_off` always points inside a UTF-8 name, right after a
        // single-byte '.'; continuation bytes can never be 0x2E.
        unsafe { std::str::from_utf8_unchecked(&self.names[start..end]) }
    }

    /// Sorted index list: `order()[i]` is the row index shown at position `i`.
    #[inline]
    pub fn order(&self) -> &[u32] {
        &self.order
    }

    /// Row index shown at sorted position `order_idx`.
    #[inline]
    pub fn row_at(&self, order_idx: usize) -> u32 {
        self.order[order_idx]
    }

    /// Build the full path of one row into `out` (UTF-16, no NUL).
    /// Call only for visible rows.
    pub fn build_path(&self, row: usize, out: &mut Vec<u16>) {
        out.clear();
        if self.parent.is_empty() {
            return;
        }
        out.extend_from_slice(&self.parent);
        if !out.ends_with(&[b'\\' as u16]) {
            out.push(b'\\' as u16);
        }
        push_utf8_as_utf16(self.name(row), out);
    }

    /// Sort the index list. Rows stay where they are.
    pub fn sort(&mut self, spec: SortSpec) {
        let rows = &self.rows;
        let names = &self.names;
        self.order
            .sort_unstable_by(|&a, &b| cmp_rows(rows, names, a as usize, b as usize, spec));
    }

    /// Check that the index list is a permutation of all row indexes.
    pub fn order_is_valid(&self) -> bool {
        if self.order.len() != self.rows.len() {
            return false;
        }
        let mut seen = vec![false; self.rows.len()];
        for &i in &self.order {
            let i = i as usize;
            if i >= seen.len() || seen[i] {
                return false;
            }
            seen[i] = true;
        }
        true
    }
}

/// Append a UTF-8 string as UTF-16 units (no NUL). ASCII names use a fast path.
#[inline]
pub fn push_utf8_as_utf16(s: &str, out: &mut Vec<u16>) {
    if s.is_ascii() {
        out.extend(s.bytes().map(|b| b as u16));
    } else {
        for c in s.chars() {
            let mut buf = [0u16; 2];
            out.extend_from_slice(c.encode_utf16(&mut buf));
        }
    }
}

#[inline]
fn name_str<'a>(rows: &[RowMeta], names: &'a [u8], i: usize) -> &'a str {
    let m = &rows[i];
    let start = m.name_off as usize;
    // SAFETY: names are only appended from `&str`.
    unsafe { std::str::from_utf8_unchecked(&names[start..start + m.name_len as usize]) }
}

#[inline]
fn ext_str<'a>(rows: &[RowMeta], names: &'a [u8], i: usize) -> &'a str {
    let m = &rows[i];
    if m.ext_off == 0 {
        ""
    } else {
        // SAFETY: `ext_off` points right after a single-byte '.' inside the name.
        unsafe {
            std::str::from_utf8_unchecked(
                &names[m.ext_off as usize..m.name_off as usize + m.name_len as usize],
            )
        }
    }
}

/// Extension compare for the type column: ASCII case-insensitive, so `.TXT`
/// and `.txt` are one type and names decide the order between them.
#[inline]
fn cmp_ext(a: &str, b: &str) -> Ordering {
    let (ab, bb) = (a.as_bytes(), b.as_bytes());
    let n = ab.len().min(bb.len());
    let mut i = 0;
    while i < n {
        let la = ab[i].to_ascii_lowercase();
        let lb = bb[i].to_ascii_lowercase();
        if la != lb {
            return la.cmp(&lb);
        }
        i += 1;
    }
    ab.len().cmp(&bb.len())
}

/// Natural, Explorer-style name compare: ASCII letters compare without case;
/// runs of ASCII digits compare by numeric value ("file2" before "file10");
/// other characters compare by Unicode lowercase. Names that tie fall back to
/// a raw byte compare, so the result is a deterministic total order.
///
/// Pure Rust on purpose: names are stored as UTF-8 (D-006), and
/// `StrCmpLogicalW` would need a UTF-16 conversion for every comparison.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    let (mut i, mut j) = (0usize, 0usize);
    while i < ab.len() && j < bb.len() {
        let ca = ab[i];
        let cb = bb[j];
        if ca.is_ascii_digit() && cb.is_ascii_digit() {
            let ea = digit_run_end(ab, i);
            let eb = digit_run_end(bb, j);
            let za = skip_zeros(ab, i, ea);
            let zb = skip_zeros(bb, j, eb);
            let ord = (ea - za).cmp(&(eb - zb));
            let ord = if ord == Ordering::Equal { ab[za..ea].cmp(&bb[zb..eb]) } else { ord };
            if ord != Ordering::Equal {
                return ord;
            }
            i = ea;
            j = eb;
            continue;
        }
        if ca < 0x80 && cb < 0x80 {
            let la = ca.to_ascii_lowercase();
            let lb = cb.to_ascii_lowercase();
            if la != lb {
                return la.cmp(&lb);
            }
            i += 1;
            j += 1;
            continue;
        }
        // Non-ASCII: compare the lowercase of one decoded character from each side.
        let cha = a[i..].chars().next().unwrap();
        let chb = b[j..].chars().next().unwrap();
        let la = cha.to_lowercase().next().unwrap_or(cha);
        let lb = chb.to_lowercase().next().unwrap_or(chb);
        if la != lb {
            return la.cmp(&lb);
        }
        i += cha.len_utf8();
        j += chb.len_utf8();
    }
    match (i == ab.len(), j == bb.len()) {
        (true, true) => ab.cmp(bb),
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
        (false, false) => unreachable!(),
    }
}

#[inline]
fn digit_run_end(b: &[u8], start: usize) -> usize {
    let mut e = start;
    while e < b.len() && b[e].is_ascii_digit() {
        e += 1;
    }
    e
}

#[inline]
fn skip_zeros(b: &[u8], start: usize, end: usize) -> usize {
    let mut z = start;
    while z < end && b[z] == b'0' {
        z += 1;
    }
    z
}

fn cmp_rows(rows: &[RowMeta], names: &[u8], a: usize, b: usize, spec: SortSpec) -> Ordering {
    let (ra, rb) = (&rows[a], &rows[b]);
    if spec.folders_first {
        let ad = ra.is_dir();
        let bd = rb.is_dir();
        if ad != bd {
            return if ad { Ordering::Less } else { Ordering::Greater };
        }
    }
    let na = name_str(rows, names, a);
    let nb = name_str(rows, names, b);
    let ord = match spec.key {
        SortKey::Name => natural_cmp(na, nb),
        SortKey::Size => ra.size.cmp(&rb.size),
        SortKey::DateModified => ra.mtime.cmp(&rb.mtime),
        SortKey::Type => cmp_ext(ext_str(rows, names, a), ext_str(rows, names, b))
            .then_with(|| natural_cmp(na, nb)),
    };
    let ord = if spec.descending { ord.reverse() } else { ord };
    if ord == Ordering::Equal {
        natural_cmp(na, nb)
    } else {
        ord
    }
}
