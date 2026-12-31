//! Synthetic rows for tests and list-only benchmarks (Phase 0 prototype).
//! Deterministic: the same count always gives the same rows.

use crate::arena::{RowArena, FLAG_DIR};
use std::fmt::Write as _;

const EXTENSIONS: [&str; 8] = ["pdf", "txt", "docx", "jpg", "png", "zip", "rs", ""];
const WORDS: [&str; 8] = [
    "report", "invoice", "photo", "notes", "backup", "design", "summary", "draft",
];

/// Fill the arena with `count` synthetic rows (about 1 in 16 is a folder).
pub fn fill_synthetic(arena: &mut RowArena, count: usize) {
    arena.clear_rows();
    arena.reserve(count, count * 32);

    let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut name = String::with_capacity(64);
    for i in 0..count {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let word = WORDS[(((state >> 33) as usize).wrapping_add(i)) % WORDS.len()];
        let ext = EXTENSIONS[(((state >> 40) as usize).wrapping_add(i * 3)) % EXTENSIONS.len()];
        let is_dir = (state & 0xF) == 0;

        name.clear();
        if is_dir || ext.is_empty() {
            let _ = write!(&mut name, "{word}-{i:06}");
        } else {
            let _ = write!(&mut name, "{word}-{i:06}.{ext}");
        }

        let size = if is_dir { 0 } else { (state >> 20) & 0x00FF_FFFF };
        // Spread modified times across about one year of FILETIME ticks.
        let mtime = 133_500_000_000_000_000u64
            .wrapping_add(((state >> 48) & 0xFFFF) * 525_960_000_000);
        let attrs = if is_dir { FLAG_DIR } else { 0 };
        arena.push(&name, size, mtime, attrs);
    }
}
