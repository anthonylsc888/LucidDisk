//! Direct NTFS MFT enumeration using `DeviceIoControl(FSCTL_ENUM_USN_DATA)`.
//! Requires Administrator privileges. Falls back cleanly in `lib.rs` if denied.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::sync::atomic::Ordering;

use luciddisk_core::{NodeFlags, VolumeInfo, VolumeSnapshot, INVALID_NODE};
use rustc_hash::FxHashMap;
use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_COMPRESSED, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SPARSE_FILE, FILE_ATTRIBUTE_SYSTEM,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::Ioctl::{
    FSCTL_ENUM_USN_DATA, FSCTL_QUERY_USN_JOURNAL, MFT_ENUM_DATA_V0, USN_JOURNAL_DATA_V0,
};
use windows_sys::Win32::System::IO::DeviceIoControl;

use crate::{ScanError, ScanProgress};

const GENERIC_READ: u32 = 0x8000_0000;
const ROOT_FRN: u64 = 5;

fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

/// Raw USN_RECORD_V2 header layout (subset we parse directly with zero copy).
#[repr(C)]
#[derive(Clone, Copy)]
struct RawUsnRecordV2 {
    record_length: u32,
    major_version: u16,
    minor_version: u16,
    file_reference_number: u64,
    parent_file_reference_number: u64,
    usn: i64,
    timestamp: i64,
    reason: u32,
    source_info: u32,
    security_id: u32,
    file_attributes: u32,
    file_name_length: u16,
    file_name_offset: u16,
}

#[inline]
fn filetime_to_unix(ft: i64) -> i64 {
    const EPOCH_DIFF_SECS: i64 = 11_644_473_600;
    if ft <= 0 {
        0
    } else {
        (ft / 10_000_000).saturating_sub(EPOCH_DIFF_SECS)
    }
}

#[inline]
fn mask_frn(frn: u64) -> u64 {
    frn & 0x0000_FFFF_FFFF_FFFF
}

struct MftEntry {
    frn: u64,
    parent_frn: u64,
    name: String,
    flags: u16,
    mtime_secs: i64,
}

pub fn scan_ntfs_mft(
    vol: &VolumeInfo,
    progress: &ScanProgress,
    on_partial: Option<&(dyn Fn(&VolumeSnapshot) + Sync)>,
) -> Result<VolumeSnapshot, ScanError> {
    let letter = vol.root_path.chars().next().unwrap_or('C');
    let dev_path = format!("\\\\.\\{letter}:");
    let w_dev = to_wide_null(&dev_path);

    let handle = unsafe {
        CreateFileW(
            w_dev.as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        )
    };

    if handle == INVALID_HANDLE_VALUE {
        return Err(ScanError::AccessDenied);
    }

    // Instant top-level peek (< 5 ms) so the Directory Tree shows real folders immediately
    // on frame 1 instead of waiting for the full MFT enumeration loop behind a spinner.
    if let Some(cb) = on_partial {
        if let Ok(rd) = std::fs::read_dir(&vol.root_path) {
            let mut peek =
                VolumeSnapshot::new(vol.root_path.clone(), vol.volume_guid.clone(), vol.cluster_size);
            peek.scan_method = luciddisk_core::ScanMethod::MftTurbo;
            peek.ghost.total_volume_bytes = vol.total_bytes;
            peek.ghost.total_used_bytes = vol.used_bytes;
            for ent in rd.flatten() {
                let name = ent.file_name().to_string_lossy().to_string();
                if let Ok(meta) = ent.metadata() {
                    let is_dir = meta.is_dir();
                    let flags = if is_dir { NodeFlags::DIR } else { 0 };
                    let len = if is_dir { 0 } else { meta.len() };
                    peek.add_node(0, &name, flags, len, len, 0);
                }
            }
            peek.recompute_aggregates();
            cb(&peek);
        }
    }

    // Query USN journal ID & NextUsn for future incremental delta re-scans.
    let mut journal = USN_JOURNAL_DATA_V0 {
        UsnJournalID: 0,
        FirstUsn: 0,
        NextUsn: 0,
        LowestValidUsn: 0,
        MaxUsn: 0,
        MaximumSize: 0,
        AllocationDelta: 0,
    };
    let mut returned: u32 = 0;
    let ok_j = unsafe {
        DeviceIoControl(
            handle,
            FSCTL_QUERY_USN_JOURNAL,
            std::ptr::null(),
            0,
            (&mut journal as *mut USN_JOURNAL_DATA_V0).cast(),
            std::mem::size_of::<USN_JOURNAL_DATA_V0>() as u32,
            &mut returned,
            std::ptr::null_mut(),
        )
    };

    let mut med = MFT_ENUM_DATA_V0 {
        StartFileReferenceNumber: 0,
        LowUsn: 0,
        HighUsn: if ok_j != 0 { journal.NextUsn } else { i64::MAX },
    };

    // 256 KiB reusable buffer for rapid DeviceIoControl bursts.
    let mut buf = vec![0u8; 256 * 1024];
    let mut entries: Vec<MftEntry> = Vec::with_capacity(100_000);
    let mut frn_to_idx: FxHashMap<u64, u32> = FxHashMap::default();
    frn_to_idx.reserve(100_000);

    loop {
        if progress.cancelled.load(Ordering::Relaxed) {
            unsafe { CloseHandle(handle) };
            return Err(ScanError::Cancelled);
        }

        let mut bytes_ret: u32 = 0;
        let ok = unsafe {
            DeviceIoControl(
                handle,
                FSCTL_ENUM_USN_DATA,
                (&med as *const MFT_ENUM_DATA_V0).cast(),
                std::mem::size_of::<MFT_ENUM_DATA_V0>() as u32,
                buf.as_mut_ptr().cast(),
                buf.len() as u32,
                &mut bytes_ret,
                std::ptr::null_mut(),
            )
        };

        if ok == 0 || bytes_ret <= 8 {
            break;
        }

        let next_frn = i64::from_le_bytes(buf[0..8].try_into().unwrap()) as u64;
        let mut offset = 8usize;
        let limit = bytes_ret as usize;

        while offset + std::mem::size_of::<RawUsnRecordV2>() <= limit {
            let rec = unsafe {
                std::ptr::read_unaligned(buf.as_ptr().add(offset) as *const RawUsnRecordV2)
            };
            if rec.record_length == 0 || offset + rec.record_length as usize > limit {
                break;
            }
            if rec.major_version == 2 {
                let name_start = offset + rec.file_name_offset as usize;
                let name_len_bytes = rec.file_name_length as usize;
                if name_start + name_len_bytes <= limit && name_len_bytes > 0 {
                    let utf16_len = name_len_bytes / 2;
                    let mut wide = Vec::with_capacity(utf16_len);
                    for k in 0..utf16_len {
                        let p = name_start + k * 2;
                        wide.push(u16::from_le_bytes([buf[p], buf[p + 1]]));
                    }
                    let name = String::from_utf16_lossy(&wide);
                    let attrs = rec.file_attributes;
                    let mut flags = 0u16;
                    if (attrs & FILE_ATTRIBUTE_DIRECTORY) != 0 {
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
                    if (attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
                        flags |= NodeFlags::REPARSE;
                    }

                    let frn = mask_frn(rec.file_reference_number);
                    let parent_frn = mask_frn(rec.parent_file_reference_number);
                    entries.push(MftEntry {
                        frn,
                        parent_frn,
                        name,
                        flags,
                        mtime_secs: filetime_to_unix(rec.timestamp),
                    });
                }
            }
            offset += rec.record_length as usize;
        }

        progress
            .files_seen
            .store(entries.len() as u64, Ordering::Relaxed);
        med.StartFileReferenceNumber = next_frn;
    }

    unsafe { CloseHandle(handle) };

    if entries.is_empty() {
        return Err(ScanError::Volume("MFT enumeration returned zero records".into()));
    }

    // Build flat arena snapshot.
    let mut snap = VolumeSnapshot::new(vol.root_path.clone(), vol.volume_guid.clone(), vol.cluster_size);
    if ok_j != 0 {
        snap.usn_journal_id = journal.UsnJournalID;
        snap.last_usn = journal.NextUsn;
    }
    snap.nodes.reserve(entries.len());
    frn_to_idx.insert(ROOT_FRN, 0);

    // Pass 1: Allocate all nodes with placeholder parent=0.
    for e in &entries {
        let id = snap.add_node(0, &e.name, e.flags, 0, 0, e.mtime_secs);
        frn_to_idx.insert(e.frn, id);
    }

    // Pass 2: Re-link parent/child/sibling pointers cleanly.
    for node in &mut snap.nodes {
        node.first_child = INVALID_NODE;
        node.next_sibling = INVALID_NODE;
    }
    for (idx, e) in entries.iter().enumerate() {
        let node_id = (idx + 1) as u32;
        let parent_id = frn_to_idx.get(&e.parent_frn).copied().unwrap_or(0);
        let parent_id = if parent_id == node_id { 0 } else { parent_id };
        snap.nodes[node_id as usize].parent = parent_id;
        let prev_first = snap.nodes[parent_id as usize].first_child;
        snap.nodes[node_id as usize].next_sibling = prev_first;
        snap.nodes[parent_id as usize].first_child = node_id;
    }

    // Emit an immediate structural snapshot so the folder tree appears right away before Pass 3 sizing.
    if let Some(cb) = on_partial {
        cb(&snap);
    }

    // Pass 3: Fetch real logical & allocated sizes in parallel batches so we can stream
    // live partial snapshots to the UI every ~300 ms (Tree, Extensions & WebGL2 Treemap update live!).
    let paths: Vec<(u32, String, bool)> = (1..snap.nodes.len() as u32)
        .filter_map(|id| {
            let n = snap.nodes[id as usize];
            if n.is_dir() {
                None
            } else {
                Some((id, snap.full_path(id), n.is_compressed() || n.is_sparse()))
            }
        })
        .collect();

    use rayon::prelude::*;
    let cluster = vol.cluster_size as u64;
    let mut locked = 0u64;
    let mut sparse_saved = 0u64;
    let mut compressed_saved = 0u64;
    let mut last_emit = std::time::Instant::now();
    const BATCH_SIZE: usize = 25_000;

    for chunk in paths.chunks(BATCH_SIZE) {
        if progress.cancelled.load(Ordering::Relaxed) {
            return Err(ScanError::Cancelled);
        }
        let sizes: Vec<(u32, u64, u64, bool)> = chunk
            .par_iter()
            .map(|(id, path, special)| {
                if progress.cancelled.load(Ordering::Relaxed) {
                    return (*id, 0, 0, false);
                }
                match std::fs::symlink_metadata(path) {
                    Ok(meta) => {
                        let log = meta.len();
                        let alloc = if *special {
                            crate::fallback::compressed_file_size(path, log)
                        } else if log == 0 {
                            0
                        } else {
                            ((log + cluster - 1) / cluster) * cluster
                        };
                        progress.bytes_seen.fetch_add(alloc, Ordering::Relaxed);
                        (*id, log, alloc, false)
                    }
                    Err(_) => {
                        progress.locked_seen.fetch_add(1, Ordering::Relaxed);
                        (*id, 0, 0, true)
                    }
                }
            })
            .collect();

        for (id, log, alloc, is_locked) in sizes {
            let n = &mut snap.nodes[id as usize];
            n.logical_size = log;
            n.allocated_size = alloc;
            if is_locked {
                n.flags |= NodeFlags::LOCKED;
                locked += 1;
            }
            if log > alloc {
                if n.is_sparse() {
                    sparse_saved += log - alloc;
                } else if n.is_compressed() {
                    compressed_saved += log - alloc;
                }
            }
        }

        if let Some(cb) = on_partial {
            if last_emit.elapsed() >= std::time::Duration::from_millis(1200) {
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
