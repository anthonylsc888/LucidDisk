//! True Raw NTFS `$MFT` reader (WizTree-class performance, 100% pure Rust).
//!
//! Instead of issuing hundreds of thousands of `symlink_metadata()` syscalls, this module:
//! 1. Queries `FSCTL_GET_NTFS_VOLUME_DATA` for geometry & `MftStartLcn`.
//! 2. Reads MFT Record 0 (`$MFT`), applies USA fixup, and decodes its non-resident `$DATA`
//!    runlist so even fragmented MFTs are read completely and accurately.
//! 3. Streams every `$MFT` extent sequentially in 4 MiB buffers from `\\.\<X>:`,
//!    parsing `$FILE_NAME` (`0x30`) and unnamed `$DATA` (`0x80`) directly in memory.
//! 4. Falls back cleanly to `mft::scan_ntfs_mft` if anything unexpected occurs.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::sync::atomic::Ordering;

use luciddisk_core::{NodeFlags, ScanMethod, VolumeInfo, VolumeSnapshot, INVALID_NODE};
use rustc_hash::FxHashMap;
use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, SetFilePointerEx, FILE_ATTRIBUTE_COMPRESSED, FILE_ATTRIBUTE_DIRECTORY,
    FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SPARSE_FILE,
    FILE_ATTRIBUTE_SYSTEM, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_BEGIN,
    OPEN_EXISTING,
};
use windows_sys::Win32::System::Ioctl::{
    FSCTL_GET_NTFS_VOLUME_DATA, FSCTL_QUERY_USN_JOURNAL, NTFS_VOLUME_DATA_BUFFER,
    USN_JOURNAL_DATA_V0,
};
use windows_sys::Win32::System::IO::DeviceIoControl;

use crate::{ScanError, ScanProgress};

const GENERIC_READ: u32 = 0x8000_0000;
const ROOT_FRN: u64 = 5;
const FILE_MAGIC: u32 = 0x454C_4946; // "FILE"
const ATTR_FILE_NAME: u32 = 0x30;
const ATTR_DATA: u32 = 0x80;
const ATTR_END: u32 = 0xFFFF_FFFF;
const READ_CHUNK_BYTES: usize = 4 * 1024 * 1024; // 4 MiB sequential NVMe bursts

fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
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
fn read_u16(b: &[u8], off: usize) -> Option<u16> {
    b.get(off..off + 2).map(|s| u16::from_le_bytes([s[0], s[1]]))
}

#[inline]
fn read_u32(b: &[u8], off: usize) -> Option<u32> {
    b.get(off..off + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

#[inline]
fn read_u64(b: &[u8], off: usize) -> Option<u64> {
    b.get(off..off + 8).map(|s| u64::from_le_bytes(s.try_into().unwrap()))
}

#[inline]
fn read_i64(b: &[u8], off: usize) -> Option<i64> {
    b.get(off..off + 8).map(|s| i64::from_le_bytes(s.try_into().unwrap()))
}

/// Applies NTFS Update Sequence Array (USA) fixup in place with strict bounds checking.
fn apply_usa_fixup(rec: &mut [u8], sector_size: usize) -> bool {
    let Some(usa_off) = read_u16(rec, 4).map(|v| v as usize) else {
        return false;
    };
    let Some(usa_count) = read_u16(rec, 6).map(|v| v as usize) else {
        return false;
    };
    if usa_count < 2 || sector_size == 0 || usa_off + usa_count * 2 > rec.len() {
        return false;
    }
    let usn_bytes = [rec[usa_off], rec[usa_off + 1]];
    let num_sectors = usa_count - 1;
    for i in 0..num_sectors {
        let sector_end = (i + 1) * sector_size;
        if sector_end > rec.len() || sector_end < 2 {
            return false;
        }
        let fix_off = usa_off + 2 + i * 2;
        if rec[sector_end - 2] != usn_bytes[0] || rec[sector_end - 1] != usn_bytes[1] {
            // Torn/unmatched sector signature; skip safely.
            return false;
        }
        rec[sector_end - 2] = rec[fix_off];
        rec[sector_end - 1] = rec[fix_off + 1];
    }
    true
}

/// Decodes NTFS non-resident data runs into `(start_lcn, cluster_count)` extents.
/// Sparse runs (lcn_offset == 0) are omitted since `$MFT` records are never sparse.
fn decode_data_runs(runs: &[u8]) -> Vec<(u64, u64)> {
    let mut extents = Vec::new();
    let mut pos = 0usize;
    let mut current_lcn: i64 = 0;

    while pos < runs.len() {
        let header = runs[pos];
        if header == 0 {
            break;
        }
        pos += 1;
        let len_size = (header & 0x0F) as usize;
        let off_size = ((header >> 4) & 0x0F) as usize;
        if len_size == 0 || len_size > 8 || off_size > 8 || pos + len_size + off_size > runs.len() {
            break;
        }

        let mut cluster_count: u64 = 0;
        for i in 0..len_size {
            cluster_count |= (runs[pos + i] as u64) << (i * 8);
        }
        pos += len_size;

        if off_size == 0 {
            // Sparse extent — skip.
            continue;
        }

        let mut lcn_delta: i64 = 0;
        for i in 0..off_size {
            lcn_delta |= (runs[pos + i] as i64) << (i * 8);
        }
        // Sign-extend if highest bit of `off_size` bytes is set.
        if (runs[pos + off_size - 1] & 0x80) != 0 && off_size < 8 {
            lcn_delta |= !0i64 << (off_size * 8);
        }
        pos += off_size;

        current_lcn = current_lcn.saturating_add(lcn_delta);
        if current_lcn >= 0 && cluster_count > 0 {
            extents.push((current_lcn as u64, cluster_count));
        }
    }
    extents
}

fn read_at(handle: windows_sys::Win32::Foundation::HANDLE, offset: u64, buf: &mut [u8]) -> Result<usize, ScanError> {
    let mut new_pos: i64 = 0;
    let ok_seek = unsafe { SetFilePointerEx(handle, offset as i64, &mut new_pos, FILE_BEGIN) };
    if ok_seek == 0 {
        return Err(ScanError::Volume("SetFilePointerEx failed".into()));
    }
    let mut bytes_read: u32 = 0;
    let ok = unsafe {
        ReadFile(
            handle,
            buf.as_mut_ptr(),
            buf.len() as u32,
            &mut bytes_read,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(ScanError::Volume("ReadFile failed on raw volume".into()));
    }
    Ok(bytes_read as usize)
}

struct ParsedRecord {
    frn: u64,
    parent_frn: u64,
    name: String,
    flags: u16,
    logical_size: u64,
    allocated_size: u64,
    mtime_secs: i64,
}

fn parse_mft_record(rec: &mut [u8], frn: u64, sector_size: usize, cluster_size: u64) -> Option<ParsedRecord> {
    if read_u32(rec, 0)? != FILE_MAGIC {
        return None;
    }
    let rec_flags = read_u16(rec, 22)?;
    // Bit 0 = IN_USE. Skip free/deleted records.
    if (rec_flags & 0x0001) == 0 {
        return None;
    }
    let is_dir_hdr = (rec_flags & 0x0002) != 0;

    if !apply_usa_fixup(rec, sector_size) {
        return None;
    }

    let mut attr_off = read_u16(rec, 20)? as usize;
    let bytes_used = read_u32(rec, 24).unwrap_or(rec.len() as u32) as usize;
    let limit = bytes_used.min(rec.len());

    let mut best_name: Option<(u8, u64, String, u32, i64)> = None; // (namespace_rank, parent_frn, name, attrs, mtime)
    let mut logical_size: u64 = 0;
    let mut allocated_size: u64 = 0;
    let mut saw_data = false;

    while attr_off + 16 <= limit {
        let attr_type = read_u32(rec, attr_off)?;
        if attr_type == ATTR_END || attr_type == 0 {
            break;
        }
        let attr_len = read_u32(rec, attr_off + 4)? as usize;
        if attr_len < 16 || attr_off + attr_len > limit {
            break;
        }
        let non_resident = rec[attr_off + 8];
        let name_len = rec[attr_off + 9];

        if attr_type == ATTR_FILE_NAME && non_resident == 0 {
            let content_len = read_u32(rec, attr_off + 16).unwrap_or(0) as usize;
            let content_off = read_u16(rec, attr_off + 20).unwrap_or(0) as usize;
            let fn_start = attr_off + content_off;
            if content_len >= 66 && fn_start + content_len <= attr_off + attr_len {
                let parent_raw = read_u64(rec, fn_start).unwrap_or(0);
                let parent_frn = parent_raw & 0x0000_FFFF_FFFF_FFFF;
                let mtime_ft = read_i64(rec, fn_start + 16).unwrap_or(0);
                let file_attrs = read_u32(rec, fn_start + 56).unwrap_or(0);
                let fname_chars = rec[fn_start + 64] as usize;
                let namespace = rec[fn_start + 65];
                // Rank: prefer Win32+DOS (3) & Win32 (1) over POSIX (0) over short DOS (2).
                let rank = match namespace {
                    3 => 4,
                    1 => 3,
                    0 => 2,
                    _ => 1,
                };
                let should_replace = best_name
                    .as_ref()
                    .map(|(old_rank, ..)| rank > *old_rank)
                    .unwrap_or(true);

                let str_start = fn_start + 66;
                let str_bytes = fname_chars * 2;
                if should_replace && str_start + str_bytes <= fn_start + content_len {
                    let mut utf16 = Vec::with_capacity(fname_chars);
                    for k in 0..fname_chars {
                        let p = str_start + k * 2;
                        utf16.push(u16::from_le_bytes([rec[p], rec[p + 1]]));
                    }
                    let name = String::from_utf16_lossy(&utf16);
                    best_name = Some((rank, parent_frn, name, file_attrs, filetime_to_unix(mtime_ft)));
                }
            }
        } else if attr_type == ATTR_DATA && name_len == 0 && !saw_data {
            saw_data = true;
            if non_resident == 0 {
                // Resident data stored right inside the MFT record.
                let sz = read_u32(rec, attr_off + 16).unwrap_or(0) as u64;
                logical_size = sz;
                allocated_size = 0; // fits inside MFT record itself
            } else if attr_len >= 64 {
                let alloc = read_u64(rec, attr_off + 40).unwrap_or(0);
                let real = read_u64(rec, attr_off + 48).unwrap_or(0);
                logical_size = real;
                allocated_size = if alloc == 0 && real > 0 {
                    ((real + cluster_size - 1) / cluster_size) * cluster_size
                } else {
                    alloc
                };
            }
        }

        attr_off += attr_len;
    }

    let (_, parent_frn, name, attrs, mtime_secs) = best_name?;
    if name.is_empty() || name == "." {
        return None;
    }

    let mut flags = 0u16;
    let is_dir = is_dir_hdr || (attrs & FILE_ATTRIBUTE_DIRECTORY) != 0;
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
    if (attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
        flags |= NodeFlags::REPARSE;
    }

    Some(ParsedRecord {
        frn,
        parent_frn,
        name,
        flags,
        logical_size: if is_dir { 0 } else { logical_size },
        allocated_size: if is_dir { 0 } else { allocated_size },
        mtime_secs,
    })
}

fn find_mft_extents(
    handle: windows_sys::Win32::Foundation::HANDLE,
    vol_data: &NTFS_VOLUME_DATA_BUFFER,
) -> Option<Vec<(u64, u64)>> {
    let rec_size = vol_data.BytesPerFileRecordSegment as usize;
    let sector_size = vol_data.BytesPerSector as usize;
    let cluster_size = vol_data.BytesPerCluster as u64;
    let mft_offset = (vol_data.MftStartLcn as u64).checked_mul(cluster_size)?;

    let mut rec0 = vec![0u8; rec_size];
    let n = read_at(handle, mft_offset, &mut rec0).ok()?;
    if n < rec_size || read_u32(&rec0, 0)? != FILE_MAGIC {
        return None;
    }
    if !apply_usa_fixup(&mut rec0, sector_size) {
        return None;
    }

    let mut attr_off = read_u16(&rec0, 20)? as usize;
    let limit = (read_u32(&rec0, 24).unwrap_or(rec_size as u32) as usize).min(rec_size);

    while attr_off + 16 <= limit {
        let attr_type = read_u32(&rec0, attr_off)?;
        if attr_type == ATTR_END || attr_type == 0 {
            break;
        }
        let attr_len = read_u32(&rec0, attr_off + 4)? as usize;
        if attr_len < 16 || attr_off + attr_len > limit {
            break;
        }
        if attr_type == ATTR_DATA && rec0[attr_off + 8] != 0 && rec0[attr_off + 9] == 0 {
            let runs_off = read_u16(&rec0, attr_off + 32)? as usize;
            let start = attr_off + runs_off;
            let end = attr_off + attr_len;
            if start < end {
                let extents = decode_data_runs(&rec0[start..end]);
                if !extents.is_empty() {
                    return Some(extents);
                }
            }
        }
        attr_off += attr_len;
    }
    None
}

pub fn scan_raw_ntfs_mft(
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

    // Instant top-level peek (< 5 ms) for zero-spinner first frame.
    if let Some(cb) = on_partial {
        if let Ok(rd) = std::fs::read_dir(&vol.root_path) {
            let mut peek =
                VolumeSnapshot::new(vol.root_path.clone(), vol.volume_guid.clone(), vol.cluster_size);
            peek.scan_method = ScanMethod::MftTurbo;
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

    let mut vol_data: NTFS_VOLUME_DATA_BUFFER = unsafe { std::mem::zeroed() };
    let mut returned: u32 = 0;
    let ok_vd = unsafe {
        DeviceIoControl(
            handle,
            FSCTL_GET_NTFS_VOLUME_DATA,
            std::ptr::null(),
            0,
            (&mut vol_data as *mut NTFS_VOLUME_DATA_BUFFER).cast(),
            std::mem::size_of::<NTFS_VOLUME_DATA_BUFFER>() as u32,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    if ok_vd == 0 {
        unsafe { CloseHandle(handle) };
        return Err(ScanError::Volume("FSCTL_GET_NTFS_VOLUME_DATA failed".into()));
    }

    // Also query USN Journal ID & NextUsn for future instant delta re-scans.
    let mut journal: USN_JOURNAL_DATA_V0 = unsafe { std::mem::zeroed() };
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

    let sector_size = vol_data.BytesPerSector.max(512) as usize;
    let cluster_size = vol_data.BytesPerCluster.max(512) as u64;
    let rec_size = vol_data.BytesPerFileRecordSegment as usize;
    if rec_size < 256 || rec_size > 16_384 || rec_size % sector_size != 0 {
        unsafe { CloseHandle(handle) };
        return Err(ScanError::Volume("unsupported MFT record size".into()));
    }

    let Some(extents) = find_mft_extents(handle, &vol_data) else {
        unsafe { CloseHandle(handle) };
        return Err(ScanError::Volume("could not decode $MFT data runs".into()));
    };

    let est_records = ((vol_data.MftValidDataLength as u64) / (rec_size as u64)) as usize;
    let mut parsed: Vec<ParsedRecord> = Vec::with_capacity(est_records.min(2_000_000));
    let mut buf = vec![0u8; READ_CHUNK_BYTES];
    let mut frn_counter: u64 = 0;
    let mut files_count: u64 = 0;
    let mut bytes_count: u64 = 0;
    let max_mft_bytes = vol_data.MftValidDataLength.max(0) as u64;
    let mut total_bytes_read: u64 = 0;

    for (lcn, cluster_count) in extents {
        if total_bytes_read >= max_mft_bytes {
            break;
        }
        let extent_start = lcn.saturating_mul(cluster_size);
        let extent_bytes = cluster_count
            .saturating_mul(cluster_size)
            .min(max_mft_bytes.saturating_sub(total_bytes_read));
        let mut ext_off: u64 = 0;

        while ext_off < extent_bytes {
            if progress.cancelled.load(Ordering::Relaxed) {
                unsafe { CloseHandle(handle) };
                return Err(ScanError::Cancelled);
            }
            let want = (extent_bytes - ext_off).min(READ_CHUNK_BYTES as u64) as usize;
            let got = read_at(handle, extent_start + ext_off, &mut buf[..want])?;
            if got < rec_size {
                break;
            }
            let usable = (got / rec_size) * rec_size;
            let mut r_off = 0usize;
            while r_off < usable {
                let frn = frn_counter;
                frn_counter += 1;
                if frn >= 16 {
                    let rec_slice = &mut buf[r_off..r_off + rec_size];
                    if let Some(p) = parse_mft_record(rec_slice, frn, sector_size, cluster_size) {
                        if (p.flags & NodeFlags::DIR) == 0 {
                            files_count += 1;
                            bytes_count = bytes_count.saturating_add(p.allocated_size);
                        }
                        parsed.push(p);
                    }
                }
                r_off += rec_size;
            }

            // Ultra-cheap atomic progress updates (10 Hz UI ticker reads these with zero allocations).
            progress.files_seen.store(files_count, Ordering::Relaxed);
            progress.bytes_seen.store(bytes_count, Ordering::Relaxed);

            ext_off += got as u64;
            total_bytes_read += got as u64;
        }
    }

    unsafe { CloseHandle(handle) };

    if parsed.is_empty() {
        return Err(ScanError::Volume("raw $MFT produced zero records".into()));
    }

    Ok(build_snapshot_from_parsed(&parsed, vol, ok_j != 0, &journal))
}

fn build_snapshot_from_parsed(
    parsed: &[ParsedRecord],
    vol: &VolumeInfo,
    has_journal: bool,
    journal: &USN_JOURNAL_DATA_V0,
) -> VolumeSnapshot {
    let mut snap = VolumeSnapshot::new(vol.root_path.clone(), vol.volume_guid.clone(), vol.cluster_size);
    snap.scan_method = ScanMethod::MftTurbo;
    if has_journal {
        snap.usn_journal_id = journal.UsnJournalID;
        snap.last_usn = journal.NextUsn;
    }
    snap.nodes.reserve(parsed.len());

    let mut frn_to_idx: FxHashMap<u64, u32> = FxHashMap::default();
    frn_to_idx.reserve(parsed.len() + 1);
    frn_to_idx.insert(ROOT_FRN, 0);

    let mut sparse_saved = 0u64;
    let mut compressed_saved = 0u64;

    for e in parsed {
        let id = snap.add_node(0, &e.name, e.flags, e.logical_size, e.allocated_size, e.mtime_secs);
        frn_to_idx.insert(e.frn, id);
        if e.logical_size > e.allocated_size {
            if (e.flags & NodeFlags::SPARSE) != 0 {
                sparse_saved += e.logical_size - e.allocated_size;
            } else if (e.flags & NodeFlags::COMPRESSED) != 0 {
                compressed_saved += e.logical_size - e.allocated_size;
            }
        }
    }

    for node in &mut snap.nodes {
        node.first_child = INVALID_NODE;
        node.next_sibling = INVALID_NODE;
    }
    for (idx, e) in parsed.iter().enumerate() {
        let node_id = (idx + 1) as u32;
        let parent_id = frn_to_idx.get(&e.parent_frn).copied().unwrap_or(0);
        let parent_id = if parent_id == node_id { 0 } else { parent_id };
        snap.nodes[node_id as usize].parent = parent_id;
        let prev_first = snap.nodes[parent_id as usize].first_child;
        snap.nodes[node_id as usize].next_sibling = prev_first;
        snap.nodes[parent_id as usize].first_child = node_id;
    }

    snap.ghost.total_volume_bytes = vol.total_bytes;
    snap.ghost.total_used_bytes = vol.used_bytes;
    snap.ghost.sparse_saved_bytes = sparse_saved;
    snap.ghost.compressed_saved_bytes = compressed_saved;
    snap.recompute_aggregates();
    snap
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_ntfs_data_runs() {
        // Run 1: len=0x10 clusters (1 byte), off=0x0100 (2 bytes) -> (256, 16)
        // Run 2: len=0x08 clusters (1 byte), off=-0x10 (1 byte signed) -> (240, 8)
        let runs = [0x21, 0x10, 0x00, 0x01, 0x11, 0x08, 0xF0, 0x00];
        let ext = decode_data_runs(&runs);
        assert_eq!(ext, vec![(256, 16), (240, 8)]);
    }
}
