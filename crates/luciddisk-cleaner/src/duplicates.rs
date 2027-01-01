//! 3-stage duplicate detection pipeline:
//! 1. Group files by exact logical size (skip empty and unique sizes).
//! 2. Compute partial BLAKE3 hash (4 KiB head + 4 KiB tail).
//! 3. Compute full SIMD BLAKE3 hash only for partial-hash collisions.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use luciddisk_core::VolumeSnapshot;
use rayon::prelude::*;
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};

const PARTIAL_CHUNK: usize = 4096;
const FULL_BUF: usize = 256 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DuplicateGroup {
    pub hash_hex: String,
    pub size_bytes: u64,
    pub reclaimable_bytes: u64,
    pub paths: Vec<String>,
    pub node_ids: Vec<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DuplicateReport {
    pub groups: Vec<DuplicateGroup>,
    pub total_reclaimable_bytes: u64,
    pub total_duplicate_files: usize,
    pub candidates_checked: usize,
    pub duration_ms: u64,
}

fn partial_hash(path: &str, size: u64) -> Option<[u8; 32]> {
    let mut file = File::open(path).ok()?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = [0u8; PARTIAL_CHUNK];

    let n = file.read(&mut buf).ok()?;
    hasher.update(&buf[..n]);

    if size > PARTIAL_CHUNK as u64 {
        let tail_start = size.saturating_sub(PARTIAL_CHUNK as u64);
        file.seek(SeekFrom::Start(tail_start)).ok()?;
        let m = file.read(&mut buf).ok()?;
        hasher.update(&buf[..m]);
    }
    hasher.update(&size.to_le_bytes());
    Some(*hasher.finalize().as_bytes())
}

fn full_hash(path: &str) -> Option<[u8; 32]> {
    let mut file = File::open(path).ok()?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = vec![0u8; FULL_BUF];
    loop {
        let n = file.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Some(*hasher.finalize().as_bytes())
}

pub fn find_duplicates(
    snap: &VolumeSnapshot,
    min_size_bytes: u64,
    max_groups: usize,
    cancelled: &AtomicBool,
) -> DuplicateReport {
    let start = Instant::now();
    let min_sz = min_size_bytes.max(1);

    // Stage 1: Group candidate files by exact logical size.
    let mut by_size: FxHashMap<u64, Vec<u32>> = FxHashMap::default();
    for (idx, node) in snap.nodes.iter().enumerate().skip(1) {
        if node.is_dir() || node.is_locked() || node.logical_size < min_sz {
            continue;
        }
        by_size.entry(node.logical_size).or_default().push(idx as u32);
    }

    let size_groups: Vec<(u64, Vec<(u32, String)>)> = by_size
        .into_iter()
        .filter(|(_, ids)| ids.len() >= 2)
        .map(|(sz, ids)| {
            let items = ids
                .into_iter()
                .map(|id| (id, snap.full_path(id)))
                .collect();
            (sz, items)
        })
        .collect();

    let candidates_checked: usize = size_groups.iter().map(|(_, v)| v.len()).sum();

    // Stage 2: Partial hash (head + tail 4 KiB) in parallel.
    let partial_collisions: Vec<(u64, Vec<(u32, String)>)> = size_groups
        .into_par_iter()
        .flat_map(|(size, items)| {
            if cancelled.load(Ordering::Relaxed) {
                return Vec::new();
            }
            let mut by_partial: FxHashMap<[u8; 32], Vec<(u32, String)>> = FxHashMap::default();
            for (id, path) in items {
                if let Some(h) = partial_hash(&path, size) {
                    by_partial.entry(h).or_default().push((id, path));
                }
            }
            by_partial
                .into_values()
                .filter(|v| v.len() >= 2)
                .map(|v| (size, v))
                .collect::<Vec<_>>()
        })
        .collect();

    // Stage 3: Full BLAKE3 SIMD hash only on partial collisions.
    let mut groups: Vec<DuplicateGroup> = partial_collisions
        .into_par_iter()
        .flat_map(|(size, items)| {
            if cancelled.load(Ordering::Relaxed) {
                return Vec::new();
            }
            let mut by_full: FxHashMap<[u8; 32], Vec<(u32, String)>> = FxHashMap::default();
            for (id, path) in items {
                if let Some(h) = full_hash(&path) {
                    by_full.entry(h).or_default().push((id, path));
                }
            }
            by_full
                .into_iter()
                .filter(|(_, v)| v.len() >= 2)
                .map(|(h, v)| {
                    let reclaimable = size * ((v.len() - 1) as u64);
                    let node_ids = v.iter().map(|(id, _)| *id).collect();
                    let paths = v.into_iter().map(|(_, p)| p).collect();
                    DuplicateGroup {
                        hash_hex: blake3::Hash::from_bytes(h).to_hex().to_string(),
                        size_bytes: size,
                        reclaimable_bytes: reclaimable,
                        paths,
                        node_ids,
                    }
                })
                .collect::<Vec<_>>()
        })
        .collect();

    groups.sort_unstable_by(|a, b| b.reclaimable_bytes.cmp(&a.reclaimable_bytes));
    if groups.len() > max_groups {
        groups.truncate(max_groups);
    }

    let total_reclaimable_bytes = groups.iter().map(|g| g.reclaimable_bytes).sum();
    let total_duplicate_files = groups.iter().map(|g| g.paths.len()).sum();

    DuplicateReport {
        groups,
        total_reclaimable_bytes,
        total_duplicate_files,
        candidates_checked,
        duration_ms: start.elapsed().as_millis() as u64,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::Write;

    #[test]
    fn three_stage_catches_middle_difference() {
        let dir = std::env::temp_dir().join("luciddisk_dup_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let mut a = vec![b'A'; 16_384];
        let mut b = vec![b'A'; 16_384];
        b[8_192] = b'B'; // Differs ONLY in the middle (same size, same head/tail).
        let c = a.clone();

        for (name, data) in [("a.bin", &a), ("b.bin", &b), ("c.bin", &c)] {
            let mut f = File::create(dir.join(name)).unwrap();
            f.write_all(data).unwrap();
        }
        let _ = &mut a;

        let mut snap = VolumeSnapshot::new(dir.to_string_lossy().to_string(), "t".into(), 4096);
        snap.add_node(0, "a.bin", 0, 16_384, 16_384, 0);
        snap.add_node(0, "b.bin", 0, 16_384, 16_384, 0);
        snap.add_node(0, "c.bin", 0, 16_384, 16_384, 0);
        snap.recompute_aggregates();

        let cancel = AtomicBool::new(false);
        let report = find_duplicates(&snap, 1, 100, &cancel);
        assert_eq!(report.groups.len(), 1);
        assert_eq!(report.groups[0].paths.len(), 2);
        assert_eq!(report.groups[0].reclaimable_bytes, 16_384);

        let _ = fs::remove_dir_all(&dir);
    }
}
