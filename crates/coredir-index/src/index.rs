//! Read-only memory-mapped `.cdix` reader and name queries.

use crate::format::*;
use crate::search::SearchQuery;
use memmap2::Mmap;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::fs::File;
use std::path::Path;

/// One name hit. `name` borrows from the mapped index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit<'a> {
    pub name: &'a str,
    pub parent_id: u32,
    pub size: u64,
    pub mtime: u64,
    pub attrs: u32,
}

/// Folder completion groups for typed address-bar text: name/prefix matches
/// first, then substring matches (D-097).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FolderMatches {
    pub prefix: Vec<String>,
    pub substring: Vec<String>,
}

#[derive(Clone, Copy, Debug)]
pub struct IndexStats {
    pub version: u8,
    pub entry_count: u64,
    pub name_count: u64,
    pub folder_count: u64,
    pub name_record_blocks: u32,
    pub bytes: u64,
    pub volume_serial: u64,
    pub generation: u64,
}

#[derive(Clone, Copy)]
struct NameRec {
    name_off: u32,
    name_len: u16,
    entry_start: u32,
    entry_count: u32,
}

#[derive(Clone, Copy)]
struct RawEntry {
    name_id: u32,
    parent_id: u32,
    size: u64,
    mtime: u64,
    attrs: u32,
}

pub struct NameIndex {
    mmap: Mmap,
    header: Header,
    root: String,
    /// First `DIR_KEY_LEN` folded name bytes of each 4 KB name-record block
    /// (loaded at open).
    dir: Vec<[u8; DIR_KEY_LEN]>,
}

fn validate(bytes: &[u8], h: &Header) -> Result<(), String> {
    if h.names_off != BLOCK_SIZE as u64 {
        return Err(format!("names offset {} != {BLOCK_SIZE}", h.names_off));
    }
    if h.entry_count > u32::MAX as u64 || h.name_count > u32::MAX as u64 || h.folder_count > u32::MAX as u64 {
        return Err("counts exceed the format v1 limits".into());
    }
    if h.name_rec_blocks as u64 != (h.name_count * NAME_REC_SIZE as u64).div_ceil(BLOCK_SIZE as u64) {
        return Err("name record block count does not match the name count".into());
    }
    if h.name_blob_off != align_block(h.names_off + h.name_count * NAME_REC_SIZE as u64) {
        return Err("name blob offset does not follow the name records".into());
    }
    if h.folders_off < h.name_blob_off || h.folders_off % BLOCK_SIZE as u64 != 0 {
        return Err("folders offset is not block-aligned after the name blob".into());
    }
    if h.entries_off != align_block(h.folders_off + h.folder_count * FOLDER_SIZE as u64) {
        return Err("entries offset does not match the folders section".into());
    }
    if h.trigram_off != align_block(h.entries_off + h.entry_count * ENTRY_SIZE as u64) {
        return Err("trigram offset does not match the entries section".into());
    }
    if h.postings_off != align_block(h.trigram_off + h.trigram_count * TRIGRAM_REC_SIZE as u64) {
        return Err("postings offset does not match the trigram table".into());
    }
    if h.postings_bytes > u32::MAX as u64 {
        return Err("postings section exceeds 4 GiB".into());
    }
    if h.trigram_count > bytes.len() as u64 || h.postings_off > bytes.len() as u64 {
        return Err("trigram section exceeds the file".into());
    }
    if h.dir_off != align_block(h.postings_off + h.postings_bytes) {
        return Err("directory offset does not follow the postings section".into());
    }
    if h.dir_bytes != h.name_rec_blocks as u64 * DIR_KEY_LEN as u64 {
        return Err("directory size does not match the name-record block count".into());
    }
    let end = h
        .dir_off
        .checked_add(align_block(h.dir_bytes))
        .ok_or_else(|| "directory section overflows".to_string())?;
    if (bytes.len() as u64) < end {
        return Err(format!(
            "truncated index: {} bytes, need {end}",
            bytes.len()
        ));
    }
    if h.folder_count == 0 {
        return Err("index has no root folder".into());
    }
    Ok(())
}

impl NameIndex {
    /// Open and validate a `.cdix` snapshot. The file is mapped read-only.
    pub fn open(path: &Path) -> Result<Self, String> {
        let file = File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
        let len = file
            .metadata()
            .map_err(|e| format!("stat {}: {e}", path.display()))?
            .len();
        if len < BLOCK_SIZE as u64 {
            return Err(format!("{}: file too small ({len} bytes)", path.display()));
        }
        // SAFETY: the index is an immutable snapshot; a rebuild replaces the
        // file by rename, and readers keep their old mapping.
        let mmap = unsafe { Mmap::map(&file) }.map_err(|e| format!("map {}: {e}", path.display()))?;
        let header = Header::decode(&mmap)?;
        validate(&mmap, &header)?;
        let root_end = ROOT_PATH_OFF + header.root_len as usize;
        let root = String::from_utf8_lossy(&mmap[ROOT_PATH_OFF..root_end]).into_owned();
        let dir_start = header.dir_off as usize;
        let dir_len = header.dir_bytes as usize;
        let mut dir = Vec::with_capacity(header.name_rec_blocks as usize);
        for i in 0..header.name_rec_blocks as usize {
            let off = dir_start + i * DIR_KEY_LEN;
            let mut key = [0u8; DIR_KEY_LEN];
            key.copy_from_slice(&mmap[off..off + DIR_KEY_LEN]);
            dir.push(key);
        }
        debug_assert_eq!(dir_len, dir.len() * DIR_KEY_LEN);
        Ok(Self { mmap, header, root, dir })
    }

    pub fn stats(&self) -> IndexStats {
        IndexStats {
            version: self.header.version,
            entry_count: self.header.entry_count,
            name_count: self.header.name_count,
            folder_count: self.header.folder_count,
            name_record_blocks: self.header.name_rec_blocks,
            bytes: self.mmap.len() as u64,
            volume_serial: self.header.volume_serial,
            generation: self.header.generation,
        }
    }

    pub fn root(&self) -> &str {
        &self.root
    }

    /// Unix time (seconds) when the snapshot was written.
    pub fn built_unix(&self) -> u64 {
        self.header.built_unix
    }

    /// Pointer and length of the mapped view (the bench measures its resident pages).
    pub fn mapping(&self) -> (*const u8, usize) {
        (self.mmap.as_ptr(), self.mmap.len())
    }

    /// Heap bytes the index keeps after open (the block directory).
    pub fn heap_bytes(&self) -> usize {
        self.dir.len() * DIR_KEY_LEN
    }

    fn name_rec(&self, i: u64) -> Option<NameRec> {
        if i >= self.header.name_count {
            return None;
        }
        let off = (self.header.names_off + i * NAME_REC_SIZE as u64) as usize;
        let b = self.mmap.get(off..off + NAME_REC_SIZE)?;
        Some(NameRec {
            name_off: rd_u32(b, 0),
            name_len: rd_u16(b, 6),
            entry_start: rd_u32(b, 8),
            entry_count: rd_u32(b, 12),
        })
    }

    fn name_bytes(&self, rec: &NameRec) -> Option<&[u8]> {
        let start = self.header.name_blob_off.checked_add(rec.name_off as u64)?;
        let end = start.checked_add(rec.name_len as u64)?;
        if end > self.header.folders_off {
            return None;
        }
        self.mmap.get(start as usize..end as usize)
    }

    fn folder_rec(&self, i: u32) -> Option<(u32, u32)> {
        if i as u64 >= self.header.folder_count {
            return None;
        }
        let off = (self.header.folders_off + i as u64 * FOLDER_SIZE as u64) as usize;
        let b = self.mmap.get(off..off + FOLDER_SIZE)?;
        Some((rd_u32(b, 0), rd_u32(b, 4)))
    }

    fn entry(&self, i: u64) -> Option<RawEntry> {
        if i >= self.header.entry_count {
            return None;
        }
        let off = (self.header.entries_off + i * ENTRY_SIZE as u64) as usize;
        let b = self.mmap.get(off..off + ENTRY_SIZE)?;
        Some(RawEntry {
            name_id: rd_u32(b, 0),
            parent_id: rd_u32(b, 4),
            size: rd_u64(b, 8),
            mtime: rd_u64(b, 16),
            attrs: rd_u32(b, 24),
        })
    }

    /// First dictionary record whose folded name is >= the folded key.
    /// The in-memory block directory splits the search:
    /// - no block key equals the query key: the answer is in block b0-1 or b0
    ///   (every name in earlier blocks is below the query);
    /// - block keys equal the query key: the answer is in that equal-key run
    ///   (or block b0-1, whose later names can reach the key).
    /// The binary search over full names then touches only those names' pages.
    fn lower_bound(&self, key_folded: &[u8]) -> u64 {
        let name_count = self.header.name_count;
        if name_count == 0 {
            return 0;
        }
        let mut q = [0u8; DIR_KEY_LEN];
        let n = key_folded.len().min(DIR_KEY_LEN);
        q[..n].copy_from_slice(&key_folded[..n]);
        let blocks = self.dir.len() as u64;
        let b0 = self.dir.partition_point(|k| *k < q) as u64;
        let b1 = self.dir.partition_point(|k| *k <= q) as u64;
        let (lo, hi) = if b0 < b1 {
            let start_block = b0.saturating_sub(1);
            (start_block, b1)
        } else {
            let start_block = b0.saturating_sub(1);
            let end_block = (b0 + 1).min(blocks);
            (start_block, end_block)
        };
        let mut lo = (lo * NAMES_PER_BLOCK as u64).min(name_count);
        let mut hi = (hi * NAMES_PER_BLOCK as u64).min(name_count);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let cmp = match self.name_rec(mid).and_then(|r| {
                self.name_bytes(&r).map(|b| fold_cmp_key(b, key_folded))
            }) {
                Some(c) => c,
                None => Ordering::Greater, // corrupt record: keep the search finite
            };
            if cmp == Ordering::Less {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo
    }

    fn prefix_range(&self, folded_prefix: &[u8]) -> (u64, u64) {
        if folded_prefix.is_empty() {
            return (0, self.header.name_count);
        }
        let lo = self.lower_bound(folded_prefix);
        let hi = match next_prefix(folded_prefix) {
            Some(up) => self.lower_bound(&up),
            None => self.header.name_count,
        };
        (lo, hi)
    }

    fn push_entries<'a>(
        &'a self,
        rec: &NameRec,
        name_id: u64,
        name: &'a str,
        limit: usize,
        out: &mut Vec<Hit<'a>>,
    ) {
        let start = rec.entry_start as u64;
        let end = start.saturating_add(rec.entry_count as u64);
        for e in start..end {
            if out.len() >= limit {
                return;
            }
            if let Some(en) = self.entry(e) {
                if en.name_id as u64 == name_id {
                    out.push(Hit {
                        name,
                        parent_id: en.parent_id,
                        size: en.size,
                        mtime: en.mtime,
                        attrs: en.attrs,
                    });
                }
            }
        }
    }

    fn collect_prefix<'a>(&'a self, lo: u64, hi: u64, limit: usize, out: &mut Vec<Hit<'a>>) {
        let hi = hi.min(self.header.name_count);
        for i in lo..hi {
            if out.len() >= limit {
                return;
            }
            let Some(rec) = self.name_rec(i) else { continue };
            let Some(bytes) = self.name_bytes(&rec) else { continue };
            let Ok(name) = std::str::from_utf8(bytes) else { continue };
            self.push_entries(&rec, i, name, limit, out);
        }
    }

    /// Binary search the sorted trigram table; returns (postings offset, block count).
    fn trigram_lookup(&self, key: u32) -> Option<(u32, u32)> {
        let mut lo = 0u64;
        let mut hi = self.header.trigram_count;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let off = (self.header.trigram_off + mid * TRIGRAM_REC_SIZE as u64) as usize;
            let b = self.mmap.get(off..off + TRIGRAM_REC_SIZE)?;
            let k = rd_u32(b, 0);
            if k < key {
                lo = mid + 1;
            } else if k > key {
                hi = mid;
            } else {
                return Some((rd_u32(b, 4), rd_u32(b, 8)));
            }
        }
        None
    }

    /// Decode one posting list (varint deltas of name ids).
    fn postings(&self, off: u32, count: u32) -> Option<Vec<u32>> {
        if count as u64 > self.header.name_count {
            return None;
        }
        let start = self.header.postings_off.checked_add(off as u64)? as usize;
        let end = self
            .header
            .postings_off
            .checked_add(self.header.postings_bytes)? as usize;
        let slice = self.mmap.get(start..end)?;
        let mut out = Vec::with_capacity(count as usize);
        let mut pos = 0usize;
        let mut prev = 0u32;
        for _ in 0..count {
            let mut shift = 0u32;
            let mut val = 0u32;
            loop {
                let byte = *slice.get(pos)?;
                pos += 1;
                val |= ((byte & 0x7F) as u32) << shift;
                if byte & 0x80 == 0 {
                    break;
                }
                shift += 7;
                if shift > 28 {
                    return None;
                }
            }
            let b = prev.checked_add(val)?;
            if b as u64 >= self.header.name_count {
                return None;
            }
            out.push(b);
            prev = b;
        }
        Some(out)
    }

    /// Name ids whose names may contain `needle` (folded, 3+ bytes): the
    /// intersection of the trigram posting lists. Every name that contains
    /// the needle contains all its trigrams, so the three shortest posting
    /// lists are decoded and intersected, then further lists are decoded
    /// only while the candidate set is larger than the decode cost. The
    /// caller verifies the full needle on the returned candidates. An empty
    /// list means no candidate (missing trigram, bad list, empty overlap).
    fn trigram_candidates(&self, needle: &[u8]) -> Vec<u32> {
        let mut keys: Vec<u32> = Vec::with_capacity(needle.len() - 2);
        for w in needle.windows(3) {
            keys.push(trigram_key(w[0], w[1], w[2]));
        }
        keys.sort_unstable();
        keys.dedup();
        let mut lists: Vec<(u32, u32)> = Vec::with_capacity(keys.len()); // (count, offset)
        for k in keys {
            let Some((off, count)) = self.trigram_lookup(k) else {
                return Vec::new();
            };
            lists.push((count, off));
        }
        lists.sort_unstable();
        let initial = lists.len().min(3);
        let mut common: Option<Vec<u32>> = None;
        let mut next = 0usize;
        for &(count, off) in lists.iter().take(initial) {
            let Some(list) = self.postings(off, count) else {
                return Vec::new();
            };
            common = Some(match common {
                None => list,
                Some(cur) => intersect_sorted(&cur, &list),
            });
            next += 1;
            if common.as_ref().map_or(false, |v| v.is_empty()) {
                return Vec::new();
            }
        }
        // Further lists are decoded only while the candidate set is larger
        // than the decode cost; a long list stays untouched and the remaining
        // candidates are checked by full-name compare.
        while next < lists.len() {
            let (count, off) = lists[next];
            let cand = common.as_ref().map_or(0, |v| v.len()) as u64;
            let decode_pages = count as u64 * 3 / 16384 + 2;
            if count > 100_000 || cand <= decode_pages {
                break;
            }
            let Some(list) = self.postings(off, count) else {
                return Vec::new();
            };
            common = Some(match common {
                None => list,
                Some(cur) => intersect_sorted(&cur, &list),
            });
            next += 1;
            if common.as_ref().map_or(false, |v| v.is_empty()) {
                return Vec::new();
            }
        }
        common.unwrap_or_default()
    }

    fn collect_substring<'a>(
        &'a self,
        needle: &[u8],
        limit: usize,
        skip: Option<(u64, u64)>,
        out: &mut Vec<Hit<'a>>,
    ) {
        let name_count = self.header.name_count;
        if needle.len() >= 3 && self.header.flags & FLAG_TRIGRAMS != 0 {
            for id in self.trigram_candidates(needle) {
                if out.len() >= limit {
                    return;
                }
                let i = id as u64;
                if let Some((lo, hi)) = skip {
                    if i >= lo && i < hi {
                        continue;
                    }
                }
                let Some(rec) = self.name_rec(i) else { continue };
                let Some(bytes) = self.name_bytes(&rec) else { continue };
                if !contains_folded(bytes, needle) {
                    continue;
                }
                let Ok(name) = std::str::from_utf8(bytes) else { continue };
                self.push_entries(&rec, i, name, limit, out);
            }
            return;
        }
        // 1-2 byte needle: scan names in order and stop at the limit.
        for i in 0..name_count {
            if out.len() >= limit {
                return;
            }
            if let Some((lo, hi)) = skip {
                if i >= lo && i < hi {
                    continue;
                }
            }
            let Some(rec) = self.name_rec(i) else { continue };
            let Some(bytes) = self.name_bytes(&rec) else { continue };
            if !contains_folded(bytes, needle) {
                continue;
            }
            let Ok(name) = std::str::from_utf8(bytes) else { continue };
            self.push_entries(&rec, i, name, limit, out);
        }
    }

    /// Mixed query: exact and prefix (name match) first, then substring hits.
    /// Case-insensitive for ASCII letters; at most `limit` hits.
    pub fn query(&self, text: &str, limit: usize) -> Vec<Hit<'_>> {
        if limit == 0 || text.is_empty() {
            return Vec::new();
        }
        let needle = fold_bytes(text.as_bytes());
        let (lo, hi) = self.prefix_range(&needle);
        let mut out = Vec::new();
        self.collect_prefix(lo, hi, limit, &mut out);
        if out.len() < limit {
            self.collect_substring(&needle, limit, Some((lo, hi)), &mut out);
        }
        out
    }

    /// Exact and prefix matches only (binary search over the mapped dictionary).
    pub fn query_prefix(&self, text: &str, limit: usize) -> Vec<Hit<'_>> {
        if limit == 0 || text.is_empty() {
            return Vec::new();
        }
        let needle = fold_bytes(text.as_bytes());
        let (lo, hi) = self.prefix_range(&needle);
        let mut out = Vec::new();
        self.collect_prefix(lo, hi, limit, &mut out);
        out
    }

    /// Substring matches only (trigram posting index for 3+ byte needles).
    pub fn query_substring(&self, text: &str, limit: usize) -> Vec<Hit<'_>> {
        if limit == 0 || text.is_empty() {
            return Vec::new();
        }
        let needle = fold_bytes(text.as_bytes());
        let mut out = Vec::new();
        self.collect_substring(&needle, limit, None, &mut out);
        out
    }

    /// Check one dictionary name for a filtered search and push its matching
    /// entries: name words/extension, then per entry the size and date
    /// filters, the `from:` folder filter (`folders` caches the folder check
    /// per parent folder id) and the caller's `entry_ok` check.
    fn filter_name_into<'a>(
        &'a self,
        q: &SearchQuery,
        i: u64,
        folders: &mut HashMap<u32, bool>,
        entry_ok: &mut dyn FnMut(&Hit<'a>) -> bool,
        limit: usize,
        out: &mut Vec<Hit<'a>>,
    ) {
        let Some(rec) = self.name_rec(i) else { return };
        let Some(bytes) = self.name_bytes(&rec) else { return };
        let Ok(name) = std::str::from_utf8(bytes) else { return };
        if !q.name_ok(name) {
            return;
        }
        let start = rec.entry_start as u64;
        let end = start.saturating_add(rec.entry_count as u64);
        let has_from = !q.from.is_empty();
        for e in start..end {
            if out.len() >= limit {
                return;
            }
            let Some(en) = self.entry(e) else { continue };
            if en.name_id as u64 != i {
                continue;
            }
            if !q.meta_ok(en.size, en.mtime) {
                continue;
            }
            if has_from {
                if !folders.contains_key(&en.parent_id) {
                    let ok = match self.folder_path(en.parent_id) {
                        Some(p) => q.folder_ok(&p),
                        None => false,
                    };
                    folders.insert(en.parent_id, ok);
                }
                if !folders.get(&en.parent_id).copied().unwrap_or(false) {
                    continue;
                }
            }
            let hit = Hit {
                name,
                parent_id: en.parent_id,
                size: en.size,
                mtime: en.mtime,
                attrs: en.attrs,
            };
            if entry_ok(&hit) {
                out.push(hit);
            }
        }
    }

    /// Filtered search over the snapshot (Phase 2B). `entry_ok` is an extra
    /// per-entry check (the live overlay uses it for hidden paths and for
    /// filters on the delta size and time). At most `limit` hits. When the
    /// query has words, names that start with the first word come first and
    /// names that contain the longest word anywhere come second; a query
    /// with only filters scans the dictionary in name order.
    pub(crate) fn collect_filtered<'a>(
        &'a self,
        q: &SearchQuery,
        limit: usize,
        entry_ok: &mut dyn FnMut(&Hit<'a>) -> bool,
    ) -> Vec<Hit<'a>> {
        let mut out: Vec<Hit<'a>> = Vec::new();
        if limit == 0 || q.is_empty() {
            return out;
        }
        let name_count = self.header.name_count;
        let has_trigrams = self.header.flags & FLAG_TRIGRAMS != 0;
        let mut folders: HashMap<u32, bool> = HashMap::new();
        if q.words.is_empty() {
            for i in 0..name_count {
                if out.len() >= limit {
                    break;
                }
                self.filter_name_into(q, i, &mut folders, entry_ok, limit, &mut out);
            }
            return out;
        }
        // Pass 1: names that start with the most selective word (the word
        // with the fewest prefix matches). Every word must occur in the name,
        // which `filter_name_into` checks; so any word can be the prefix word.
        let mut prefix_idx = 0usize;
        let mut lo = 0u64;
        let mut hi = name_count;
        let mut prefix_cnt = u64::MAX;
        for (wi, w) in q.words.iter().enumerate() {
            let (wlo, whi) = self.prefix_range(w.as_bytes());
            let whi = whi.min(name_count);
            let cnt = whi.saturating_sub(wlo);
            if cnt < prefix_cnt {
                prefix_cnt = cnt;
                prefix_idx = wi;
                lo = wlo;
                hi = whi;
            }
        }
        for i in lo..hi {
            if out.len() >= limit {
                break;
            }
            self.filter_name_into(q, i, &mut folders, entry_ok, limit, &mut out);
        }
        if out.len() >= limit {
            return out;
        }
        // Pass 2: names that contain a word anywhere, skipping the names
        // already checked in pass 1. The candidate word is the one with the
        // rarest trigram (smallest posting count); names that contain every
        // word contain any one of them, so the choice only affects speed.
        // 3+ byte words use the trigram posting index; shorter words scan the
        // dictionary in name order.
        let mut needle: &[u8] = b"";
        let mut needle_est = u64::MAX;
        for (wi, w) in q.words.iter().enumerate() {
            if wi == prefix_idx {
                continue;
            }
            let b = w.as_bytes();
            let est = if b.len() >= 3 && has_trigrams {
                let mut e = u64::MAX;
                for win in b.windows(3) {
                    let key = trigram_key(win[0], win[1], win[2]);
                    let c = match self.trigram_lookup(key) {
                        Some((_, c)) => c as u64,
                        None => 0,
                    };
                    if c < e {
                        e = c;
                    }
                }
                e
            } else {
                name_count
            };
            if needle.is_empty() || est < needle_est {
                needle = b;
                needle_est = est;
            }
        }
        if needle.is_empty() {
            // One word only: its substring matches outside the prefix range.
            needle = q.words[prefix_idx].as_bytes();
        }
        if needle.len() >= 3 && has_trigrams {
            for id in self.trigram_candidates(needle) {
                if out.len() >= limit {
                    break;
                }
                let i = id as u64;
                if i >= lo && i < hi {
                    continue;
                }
                let Some(rec) = self.name_rec(i) else { continue };
                let Some(bytes) = self.name_bytes(&rec) else { continue };
                if !contains_folded(bytes, needle) {
                    continue;
                }
                self.filter_name_into(q, i, &mut folders, entry_ok, limit, &mut out);
            }
        } else {
            for i in 0..name_count {
                if out.len() >= limit {
                    break;
                }
                if i >= lo && i < hi {
                    continue;
                }
                self.filter_name_into(q, i, &mut folders, entry_ok, limit, &mut out);
            }
        }
        out
    }

    /// Parse `text` and run the filtered search (words plus `ext:`, `kind:`,
    /// `size:`, `before:`, `after:` and `from:`). Returns an error for a bad
    /// filter value. At most `limit` hits; see `collect_filtered` for the
    /// result order.
    pub fn search(&self, text: &str, limit: usize) -> Result<Vec<Hit<'_>>, String> {
        let q = SearchQuery::parse(text)?;
        Ok(self.search_query(&q, limit))
    }

    /// Filtered search for an already parsed query.
    pub fn search_query(&self, q: &SearchQuery, limit: usize) -> Vec<Hit<'_>> {
        self.collect_filtered(q, limit, &mut |_| true)
    }

    /// Folder path for a parent folder id, built by walking the folder chain.
    pub fn folder_path(&self, folder_id: u32) -> Option<String> {
        let mut parts: Vec<&str> = Vec::new();
        let mut id = folder_id;
        let mut guard = 0u64;
        while id != 0 {
            let (parent, name_id) = self.folder_rec(id)?;
            let rec = self.name_rec(name_id as u64)?;
            let bytes = self.name_bytes(&rec)?;
            parts.push(std::str::from_utf8(bytes).ok()?);
            id = parent;
            guard += 1;
            if guard > self.header.folder_count {
                return None;
            }
        }
        let mut out = String::from(self.root.as_str());
        for part in parts.iter().rev() {
            if !out.is_empty() && !out.ends_with('\\') {
                out.push('\\');
            }
            out.push_str(part);
        }
        Some(out)
    }

    /// Full path of a hit: parent folder path + hit name.
    pub fn hit_path(&self, hit: &Hit<'_>) -> Option<String> {
        let mut p = self.folder_path(hit.parent_id)?;
        if !p.is_empty() && !p.ends_with('\\') {
            p.push('\\');
        }
        p.push_str(hit.name);
        Some(p)
    }

    /// Folder id of a folder path (ASCII-case-insensitive, trailing backslash
    /// ignored), or `None` when the snapshot has no such folder. Folder 0 (the
    /// root) is returned for the root path. Walks the folder chain one name
    /// at a time (D-097).
    pub fn folder_id(&self, full_path: &str) -> Option<u32> {
        let want = full_path.trim_end_matches('\\');
        let root_trim = self.root.trim_end_matches('\\');
        if want.eq_ignore_ascii_case(root_trim) {
            return Some(0);
        }
        let rest = if want.len() > root_trim.len()
            && want.as_bytes()[..root_trim.len()].eq_ignore_ascii_case(root_trim.as_bytes())
            && want.as_bytes().get(root_trim.len()) == Some(&b'\\')
        {
            &want[root_trim.len() + 1..]
        } else {
            return None;
        };
        let mut id = 0u32;
        for comp in rest.split('\\') {
            if comp.is_empty() {
                continue;
            }
            let next = self
                .child_folders(id)
                .into_iter()
                .find(|(name, _)| name.eq_ignore_ascii_case(comp))?;
            id = next.1;
        }
        Some(id)
    }

    /// Folder name and parent id of folder `id` (None for the root or a bad
    /// record).
    fn folder_name(&self, id: u32) -> Option<(&str, u32)> {
        let (parent, name_id) = self.folder_rec(id)?;
        let rec = self.name_rec(name_id as u64)?;
        let bytes = self.name_bytes(&rec)?;
        Some((std::str::from_utf8(bytes).ok()?, parent))
    }

    /// Address-bar folder completion (D-097). Text with a backslash is a
    /// path: the child folders of the typed parent folder whose name starts
    /// with the typed last part (an empty last part lists all child
    /// folders). Text without a backslash is a folder-name search: name
    /// prefix matches first, then substring matches. At most `limit` results
    /// in each group; results are full folder paths.
    pub fn complete_folders(&self, text: &str, limit: usize) -> FolderMatches {
        let mut out = FolderMatches::default();
        if limit == 0 {
            return out;
        }
        let t = text.trim().replace('/', "\\");
        if t.is_empty() {
            return out;
        }
        if let Some(pos) = t.rfind('\\') {
            let parent_raw = &t[..pos];
            let leaf = &t[pos + 1..];
            let parent_norm = if parent_raw.ends_with(':') {
                format!("{parent_raw}\\")
            } else {
                parent_raw.to_string()
            };
            let Some(parent_id) = self.folder_id(&parent_norm) else { return out };
            let Some(parent_display) = self.folder_path(parent_id) else { return out };
            let leaf_low = leaf.to_lowercase();
            let mut matches: Vec<String> = self
                .child_folders(parent_id)
                .into_iter()
                .map(|(name, _)| name)
                .filter(|name| name.to_lowercase().starts_with(&leaf_low))
                .collect();
            matches.sort_by(|a, b| {
                a.to_ascii_lowercase()
                    .cmp(&b.to_ascii_lowercase())
                    .then_with(|| a.cmp(b))
            });
            matches.truncate(limit);
            for name in matches {
                let mut p = parent_display.clone();
                if !p.ends_with('\\') {
                    p.push('\\');
                }
                p.push_str(&name);
                out.prefix.push(p);
            }
            return out;
        }
        if t.len() == 2 && t.as_bytes()[1] == b':' && t.as_bytes()[0].is_ascii_alphabetic() {
            if self.root.trim_end_matches('\\').eq_ignore_ascii_case(&t) {
                out.prefix.push(self.root.clone());
            }
            return out;
        }
        let needle = t.to_lowercase();
        let mut pref: Vec<(String, u32)> = Vec::new();
        let mut sub: Vec<(String, u32)> = Vec::new();
        for id in 1..self.header.folder_count as u32 {
            let Some((name, _)) = self.folder_name(id) else { continue };
            let low = name.to_lowercase();
            if low.starts_with(&needle) {
                pref.push((name.to_string(), id));
            } else if low.contains(&needle) {
                sub.push((name.to_string(), id));
            }
        }
        let sort = |v: &mut Vec<(String, u32)>| {
            v.sort_by(|a, b| {
                a.0.to_ascii_lowercase()
                    .cmp(&b.0.to_ascii_lowercase())
                    .then_with(|| a.0.cmp(&b.0))
                    .then_with(|| a.1.cmp(&b.1))
            });
        };
        sort(&mut pref);
        sort(&mut sub);
        for (_, id) in pref.into_iter().take(limit) {
            if let Some(p) = self.folder_path(id) {
                out.prefix.push(p);
            }
        }
        for (_, id) in sub.into_iter().take(limit) {
            if let Some(p) = self.folder_path(id) {
                out.substring.push(p);
            }
        }
        out
    }

    /// Every entry whose parent folder is `folder_id`:
    /// `(name, size, mtime, attrs)`. Scans the entries section once; used by
    /// the live-update folder refresh.
    pub fn folder_entries(&self, folder_id: u32) -> Vec<(String, u64, u64, u32)> {
        let mut out = Vec::new();
        for i in 0..self.header.entry_count {
            let Some(en) = self.entry(i) else { continue };
            if en.parent_id != folder_id {
                continue;
            }
            let Some(rec) = self.name_rec(en.name_id as u64) else { continue };
            let Some(bytes) = self.name_bytes(&rec) else { continue };
            let Ok(name) = std::str::from_utf8(bytes) else { continue };
            out.push((name.to_string(), en.size, en.mtime, en.attrs));
        }
        out
    }

    /// Direct child folders of `folder_id`: `(name, folder id)`.
    pub fn child_folders(&self, folder_id: u32) -> Vec<(String, u32)> {
        let mut out = Vec::new();
        for id in 1..self.header.folder_count as u32 {
            let Some((parent, name_id)) = self.folder_rec(id) else { continue };
            if parent != folder_id {
                continue;
            }
            let Some(rec) = self.name_rec(name_id as u64) else { continue };
            let Some(bytes) = self.name_bytes(&rec) else { continue };
            let Ok(name) = std::str::from_utf8(bytes) else { continue };
            out.push((name.to_string(), id));
        }
        out
    }
}

fn intersect_sorted(a: &[u32], b: &[u32]) -> Vec<u32> {
    let mut out = Vec::new();
    let (mut i, mut j) = (0usize, 0usize);
    while i < a.len() && j < b.len() {
        match a[i].cmp(&b[j]) {
            Ordering::Less => i += 1,
            Ordering::Greater => j += 1,
            Ordering::Equal => {
                out.push(a[i]);
                i += 1;
                j += 1;
            }
        }
    }
    out
}

/// First byte string greater than every string that starts with `p`.
fn next_prefix(p: &[u8]) -> Option<Vec<u8>> {
    let mut v = p.to_vec();
    for i in (0..v.len()).rev() {
        if v[i] < 0xFF {
            v[i] += 1;
            v.truncate(i + 1);
            return Some(v);
        }
    }
    None
}
