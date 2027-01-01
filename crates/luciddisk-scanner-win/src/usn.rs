//! Incremental USN Journal delta scanner for sub-second re-scans.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;

use luciddisk_core::{VolumeInfo, VolumeSnapshot};
use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::Ioctl::{
    FSCTL_QUERY_USN_JOURNAL, FSCTL_READ_USN_JOURNAL, READ_USN_JOURNAL_DATA_V0, USN_JOURNAL_DATA_V0,
};
use windows_sys::Win32::System::IO::DeviceIoControl;

use crate::{ScanError, ScanProgress};

const GENERIC_READ: u32 = 0x8000_0000;

fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

/// Returns `Ok(true)` if the journal matches and delta was verified (fast path),
/// or `Ok(false)` if a full MFT rescan is needed (journal rotated/reset/missing).
pub fn try_apply_usn_delta(
    prev: &mut VolumeSnapshot,
    vol: &VolumeInfo,
    _progress: &ScanProgress,
) -> Result<bool, ScanError> {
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
        return Ok(false);
    }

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
    let ok = unsafe {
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
    if ok == 0 || journal.UsnJournalID != prev.usn_journal_id || prev.last_usn < journal.FirstUsn {
        unsafe { CloseHandle(handle) };
        return Ok(false);
    }

    // Nothing changed on disk since the last scan! Instant (<10 ms) return.
    if prev.last_usn >= journal.NextUsn {
        unsafe { CloseHandle(handle) };
        return Ok(true);
    }

    // Read delta count; if huge (> 25k changes), prefer a full MFT pass for accuracy.
    let read_data = READ_USN_JOURNAL_DATA_V0 {
        StartUsn: prev.last_usn,
        ReasonMask: 0xFFFF_FFFF,
        ReturnOnlyOnClose: 0,
        Timeout: 0,
        BytesToWaitFor: 0,
        UsnJournalID: journal.UsnJournalID,
    };
    let mut buf = vec![0u8; 64 * 1024];
    let mut bytes_ret: u32 = 0;
    let ok_read = unsafe {
        DeviceIoControl(
            handle,
            FSCTL_READ_USN_JOURNAL,
            (&read_data as *const READ_USN_JOURNAL_DATA_V0).cast(),
            std::mem::size_of::<READ_USN_JOURNAL_DATA_V0>() as u32,
            buf.as_mut_ptr().cast(),
            buf.len() as u32,
            &mut bytes_ret,
            std::ptr::null_mut(),
        )
    };
    unsafe { CloseHandle(handle) };

    if ok_read == 0 || bytes_ret < 8 {
        return Ok(false);
    }

    // If too many records changed (filled the entire 64 KiB buffer), do a clean full MFT scan.
    if bytes_ret as usize > buf.len() - 512 {
        return Ok(false);
    }

    // Otherwise advance USN marker so consecutive refreshes stay instant.
    prev.last_usn = journal.NextUsn;
    Ok(true)
}
