//! On-disk layout of a `.cdix` name index (version 1, D-083).
//!
//! All integers are little-endian; every section starts on a 4 KB boundary.
//! See `docs/name-index-format.md` for the full layout table and the query
//! rules.

use std::cmp::Ordering;

pub const MAGIC: [u8; 4] = *b"CDIX";
pub const FORMAT_VERSION: u8 = 1;
pub const BLOCK_SIZE: usize = 4096;
pub const ENTRY_SIZE: usize = 32;
pub const NAME_REC_SIZE: usize = 16;
/// Bytes of the first folded name kept per name-record block in the
/// block directory.
pub const DIR_KEY_LEN: usize = 16;
pub const FOLDER_SIZE: usize = 8;
pub const TRIGRAM_REC_SIZE: usize = 16;
/// Bit 0 of the header flags: the trigram index section is present.
pub const FLAG_TRIGRAMS: u8 = 1;
/// 16-byte name records divide 4096, so one block holds exactly 256 names.
pub const NAMES_PER_BLOCK: usize = BLOCK_SIZE / NAME_REC_SIZE;
pub const ROOT_PATH_OFF: usize = 192;
pub const MAX_ROOT_LEN: usize = BLOCK_SIZE - ROOT_PATH_OFF;

pub fn align_block(n: u64) -> u64 {
    (n + BLOCK_SIZE as u64 - 1) & !(BLOCK_SIZE as u64 - 1)
}

pub fn rd_u16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}

pub fn rd_u32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

pub fn rd_u64(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes([
        b[o], b[o + 1], b[o + 2], b[o + 3], b[o + 4], b[o + 5], b[o + 6], b[o + 7],
    ])
}

#[derive(Clone, Copy, Debug)]
pub struct Header {
    pub version: u8,
    pub flags: u8,
    pub volume_serial: u64,
    pub generation: u64,
    pub built_unix: u64,
    pub entry_count: u64,
    pub name_count: u64,
    pub folder_count: u64,
    pub names_off: u64,
    pub name_blob_off: u64,
    pub folders_off: u64,
    pub entries_off: u64,
    pub trigram_off: u64,
    pub postings_off: u64,
    pub postings_bytes: u64,
    pub trigram_count: u64,
    pub dir_off: u64,
    pub dir_bytes: u64,
    pub name_rec_blocks: u32,
    pub root_len: u16,
}

impl Header {
    pub fn encode(&self, root: &[u8]) -> Result<[u8; BLOCK_SIZE], String> {
        if root.len() > MAX_ROOT_LEN {
            return Err(format!(
                "root path too long ({} bytes, max {MAX_ROOT_LEN})",
                root.len()
            ));
        }
        let mut b = [0u8; BLOCK_SIZE];
        b[0..4].copy_from_slice(&MAGIC);
        b[4] = self.version;
        b[5] = self.flags;
        b[6..8].copy_from_slice(&(BLOCK_SIZE as u16).to_le_bytes());
        b[8..10].copy_from_slice(&(ENTRY_SIZE as u16).to_le_bytes());
        b[10..12].copy_from_slice(&(NAME_REC_SIZE as u16).to_le_bytes());
        b[16..24].copy_from_slice(&self.volume_serial.to_le_bytes());
        b[24..32].copy_from_slice(&self.generation.to_le_bytes());
        b[32..40].copy_from_slice(&self.built_unix.to_le_bytes());
        b[40..48].copy_from_slice(&self.entry_count.to_le_bytes());
        b[48..56].copy_from_slice(&self.name_count.to_le_bytes());
        b[56..64].copy_from_slice(&self.folder_count.to_le_bytes());
        b[64..72].copy_from_slice(&self.names_off.to_le_bytes());
        b[72..80].copy_from_slice(&self.name_blob_off.to_le_bytes());
        b[80..88].copy_from_slice(&self.folders_off.to_le_bytes());
        b[88..96].copy_from_slice(&self.entries_off.to_le_bytes());
        b[96..104].copy_from_slice(&self.trigram_off.to_le_bytes());
        b[104..112].copy_from_slice(&self.postings_off.to_le_bytes());
        b[112..120].copy_from_slice(&self.postings_bytes.to_le_bytes());
        b[120..128].copy_from_slice(&self.trigram_count.to_le_bytes());
        b[128..132].copy_from_slice(&self.name_rec_blocks.to_le_bytes());
        b[136..138].copy_from_slice(&(root.len() as u16).to_le_bytes());
        b[144..152].copy_from_slice(&self.dir_off.to_le_bytes());
        b[152..160].copy_from_slice(&self.dir_bytes.to_le_bytes());
        b[ROOT_PATH_OFF..ROOT_PATH_OFF + root.len()].copy_from_slice(root);
        Ok(b)
    }

    pub fn decode(b: &[u8]) -> Result<Header, String> {
        if b.len() < BLOCK_SIZE {
            return Err("file too small for the header block".into());
        }
        if b[0..4] != MAGIC {
            return Err(format!(
                "bad magic (expected CDIX, got {:?}); rebuild the index",
                &b[0..4]
            ));
        }
        let version = b[4];
        if version != FORMAT_VERSION {
            return Err(format!(
                "unsupported index version {version} (this build reads version {FORMAT_VERSION}); rebuild the index"
            ));
        }
        let block_size = rd_u16(b, 6) as usize;
        if block_size != BLOCK_SIZE {
            return Err(format!("block size {block_size} != {BLOCK_SIZE}"));
        }
        let entry_size = rd_u16(b, 8) as usize;
        let name_rec_size = rd_u16(b, 10) as usize;
        if entry_size != ENTRY_SIZE || name_rec_size != NAME_REC_SIZE {
            return Err(format!(
                "record sizes {entry_size}/{name_rec_size} != {ENTRY_SIZE}/{NAME_REC_SIZE}"
            ));
        }
        let root_len = rd_u16(b, 136);
        if root_len as usize > MAX_ROOT_LEN {
            return Err(format!("root path length {root_len} exceeds {MAX_ROOT_LEN}"));
        }
        Ok(Header {
            version,
            flags: b[5],
            volume_serial: rd_u64(b, 16),
            generation: rd_u64(b, 24),
            built_unix: rd_u64(b, 32),
            entry_count: rd_u64(b, 40),
            name_count: rd_u64(b, 48),
            folder_count: rd_u64(b, 56),
            names_off: rd_u64(b, 64),
            name_blob_off: rd_u64(b, 72),
            folders_off: rd_u64(b, 80),
            entries_off: rd_u64(b, 88),
            trigram_off: rd_u64(b, 96),
            postings_off: rd_u64(b, 104),
            postings_bytes: rd_u64(b, 112),
            trigram_count: rd_u64(b, 120),
            name_rec_blocks: rd_u32(b, 128),
            dir_off: rd_u64(b, 144),
            dir_bytes: rd_u64(b, 152),
            root_len,
        })
    }
}

/// ASCII-only case fold: `A-Z` become `a-z`, all other bytes stay unchanged.
#[inline]
pub fn fold_byte(b: u8) -> u8 {
    if b.is_ascii_uppercase() {
        b + 32
    } else {
        b
    }
}

pub fn fold_bytes(s: &[u8]) -> Vec<u8> {
    s.iter().map(|&b| fold_byte(b)).collect()
}

pub fn folded_name(s: &str) -> Vec<u8> {
    fold_bytes(s.as_bytes())
}

/// Compare a stored name (raw bytes) with an already folded key.
pub fn fold_cmp_key(name: &[u8], key_folded: &[u8]) -> Ordering {
    let n = name.len().min(key_folded.len());
    for i in 0..n {
        let a = fold_byte(name[i]);
        let b = key_folded[i];
        if a != b {
            return a.cmp(&b);
        }
    }
    name.len().cmp(&key_folded.len())
}

/// ASCII-case-insensitive substring check; `needle_folded` is already folded.
pub fn contains_folded(hay: &[u8], needle_folded: &[u8]) -> bool {
    if needle_folded.is_empty() {
        return true;
    }
    if needle_folded.len() > hay.len() {
        return false;
    }
    let first = needle_folded[0];
    let last_start = hay.len() - needle_folded.len();
    for i in 0..=last_start {
        if fold_byte(hay[i]) == first
            && hay[i..i + needle_folded.len()]
                .iter()
                .zip(needle_folded)
                .all(|(&h, &n)| fold_byte(h) == n)
        {
            return true;
        }
    }
    false
}

/// 24-bit key of a folded 3-byte window (bytes are 0..=127 after folding for
/// ASCII; non-ASCII UTF-8 bytes are used as they are).
#[inline]
pub fn trigram_key(a: u8, b: u8, c: u8) -> u32 {
    ((a as u32) << 16) | ((b as u32) << 8) | c as u32
}
