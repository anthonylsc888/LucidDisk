//! Fast parallel Win32 scanner using `rayon` work-stealing + `FindFirstFileExW`
//! with `FindExInfoBasic` and `FIND_FIRST_EX_LARGE_FETCH`.
//! Used automatically for non-NTFS volumes, network shares, folders, or non-admin runs.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::sync::atomic::Ordering;
use std::sync::Mutex;

use luciddisk_core::{NodeFlags, VolumeSnapshot};
use rayon::prelude::*;
use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::Storage::FileSystem::{
    FindClose, FindExInfoBasic, FindExSearchNameMatch, FindFirstFileExW, FindNextFileW,
    GetCompressedFileSizeW, FILE_ATTRIBUTE_COMPRESSED, FILE_ATTRIBUTE_DIRECTORY,
    FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SPARSE_FILE,
    FILE_ATTRIBUTE_SYSTEM, FIND_FIRST_EX_LARGE_FETCH, WIN32_FIND_DATAW,
};

use crate::{ScanError, ScanProgress};

fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

fn from_wide_null(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

#[inline]
fn filetime_to_unix(high: u32, low: u32) -> i64 {
    let ft = ((high as i64) << 32) | (low as i64);
    const EPOCH_DIFF_SECS: i64 = 11_644_473_600;
    if ft <= 0 {
        0
    } else {
        (ft / 10_000_000).saturating_sub(EPOCH_DIFF_SECS)
    }
}

pub fn compressed_file_size(path: &str, fallback: u64) -> u64 {
    let w = to_wide_null(path);
    let mut high: u32 = 0;
    let low = unsafe { GetCompressedFileSizeW(w.as_ptr(), &mut high) };
    if low == u32::MAX {
        let err = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
        if err != 0 {
            return fallback;
        }
    }
    ((high as u64) << 32) | (low as u64)
}

struct DirBatch {
    parent_id: u32,
    path: String,
    entries: Vec<(String, u16, u64, u64, i64)>,
}

pub fn scan_parallel_win32(
    root_path: &str,
    volume_guid: &str,
    cluster_size: u32,
    progress: &ScanProgress,
    on_partial: Option<&(dyn Fn(&VolumeSnapshot) + Sync)>,
) -> Result<VolumeSnapshot, ScanError> {
    let mut snap = VolumeSnapshot::new(root_path.to_string(), volume_guid.to_string(), cluster_size);
    let cluster = cluster_size.max(512) as u64;
    let mut last_emit = std::time::Instant::now();
    let mut emitted_first = false;

    let mut frontier: Vec<(u32, String)> = vec![(0, root_path.trim_end_matches('\\').to_string())];
    let mut sparse_saved = 0u64;
    let mut compressed_saved = 0u64;
    let mut locked = 0u64;

    while !frontier.is_empty() {
        if progress.cancelled.load(Ordering::Relaxed) {
            return Err(ScanError::Cancelled);
        }

        let results: Vec<DirBatch> = frontier
            .par_iter()
            .filter_map(|(parent_id, dir_path)| {
                if progress.cancelled.load(Ordering::Relaxed) {
                    return None;
                }
                let pattern = format!("{dir_path}\\*");
                let w_pattern = to_wide_null(&pattern);
                let mut data: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
                let handle = unsafe {
                    FindFirstFileExW(
                        w_pattern.as_ptr(),
                        FindExInfoBasic,
                        (&mut data as *mut WIN32_FIND_DATAW).cast(),
                        FindExSearchNameMatch,
                        std::ptr::null(),
                        FIND_FIRST_EX_LARGE_FETCH,
                    )
                };
                if handle == INVALID_HANDLE_VALUE {
                    progress.locked_seen.fetch_add(1, Ordering::Relaxed);
                    return None;
                }

                let mut entries = Vec::with_capacity(32);
                loop {
                    let name = from_wide_null(&data.cFileName);
                    if name != "." && name != ".." {
                        let attrs = data.dwFileAttributes;
                        let mut flags = 0u16;
                        let is_dir = (attrs & FILE_ATTRIBUTE_DIRECTORY) != 0;
                        let is_reparse = (attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0;
                        if is_dir {
                            flags |= NodeFlags::DIR;
                        }
                        if (attrs & FILE_ATTRIBUTE_HIDDEN) != 0 {
                            flags |= NodeFlags::HIDDEN;
                        }
                        if (attrs & FILE_ATTRIBUTE_SYSTEM) != 0 {
                            flags |= NodeFlags::SYSTEM;
                        }
                        if (attrs & FILE_ATTRIBUTE_SPARSE_FILE) != 0 {
                            flags |= NodeFlags::SPARSE;
                        }
                        if (attrs & FILE_ATTRIBUTE_COMPRESSED) != 0 {
                            flags |= NodeFlags::COMPRESSED;
                        }
                        if is_reparse {
                            flags |= NodeFlags::REPARSE;
                        }

                        let log = if is_dir {
                            0
                        } else {
                            ((data.nFileSizeHigh as u64) << 32) | (data.nFileSizeLow as u64)
                        };
                        let alloc = if is_dir {
                            0
                        } else if (flags & (NodeFlags::SPARSE | NodeFlags::COMPRESSED)) != 0 {
                            let full = format!("{dir_path}\\{name}");
                            compressed_file_size(&full, log)
                        } else if log == 0 {
                            0
                        } else {
                            ((log + cluster - 1) / cluster) * cluster
                        };

                        let mtime = filetime_to_unix(
                            data.ftLastWriteTime.dwHighDateTime,
                            data.ftLastWriteTime.dwLowDateTime,
                        );

                        if !is_dir {
                            progress.files_seen.fetch_add(1, Ordering::Relaxed);
                            progress.bytes_seen.fetch_add(alloc, Ordering::Relaxed);
                        }
                        entries.push((name, flags, log, alloc, mtime));
                    }

                    if unsafe { FindNextFileW(handle, &mut data) } == 0 {
                        break;
                    }
                }
                unsafe { FindClose(handle) };
                Some(DirBatch {
                    parent_id: *parent_id,
                    path: dir_path.clone(),
                    entries,
                })
            })
            .collect();

        let next_frontier = Mutex::new(Vec::new());
        let mut nf = next_frontier.into_inner().unwrap();

        for batch in results {
            for (name, flags, log, alloc, mtime) in batch.entries {
                let is_dir = (flags & NodeFlags::DIR) != 0;
                let is_reparse = (flags & NodeFlags::REPARSE) != 0;
                if log > alloc {
                    if (flags & NodeFlags::SPARSE) != 0 {
                        sparse_saved += log - alloc;
                    } else if (flags & NodeFlags::COMPRESSED) != 0 {
                        compressed_saved += log - alloc;
                    }
                }
                let full = if is_dir && !is_reparse {
                    Some(format!("{}\\{}", batch.path, name))
                } else {
                    None
                };
                let id = snap.add_node(batch.parent_id, &name, flags, log, alloc, mtime);
                if let Some(sub_path) = full {
                    nf.push((id, sub_path));
                }
            }
        }
        frontier = nf;
        locked = progress.locked_seen.load(Ordering::Relaxed);

        // Emit the very first snapshot immediately so the UI shows real folders within milliseconds,
        // then throttle subsequent updates (~every 300 ms).
        if let Some(cb) = on_partial {
            if (!emitted_first || last_emit.elapsed() >= std::time::Duration::from_millis(300))
                && !frontier.is_empty()
            {
                emitted_first = true;
                last_emit = std::time::Instant::now();
                let mut partial = snap.clone();
                partial.ghost.locked_entries = locked;
                partial.ghost.sparse_saved_bytes = sparse_saved;
                partial.ghost.compressed_saved_bytes = compressed_saved;
                partial.recompute_aggregates();
                cb(&partial);
            }
        }
    }

    snap.ghost.locked_entries = locked;
    snap.ghost.sparse_saved_bytes = sparse_saved;
    snap.ghost.compressed_saved_bytes = compressed_saved;
    Ok(snap)
}
