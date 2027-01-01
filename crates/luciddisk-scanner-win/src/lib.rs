pub mod fallback;
pub mod ghost;
pub mod mft;
pub mod raw_mft;
pub mod usn;
pub mod volumes;

use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::Arc;
use std::time::Instant;

use luciddisk_core::{ScanMethod, VolumeInfo, VolumeSnapshot};

pub use volumes::list_volumes;

#[derive(Debug, thiserror::Error)]
pub enum ScanError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("access denied (requires Administrator privileges for raw MFT access)")]
    AccessDenied,
    #[error("scan cancelled")]
    Cancelled,
    #[error("volume error: {0}")]
    Volume(String),
}

#[derive(Debug, Clone, Default)]
pub struct ScanProgress {
    pub files_seen: Arc<AtomicU64>,
    pub bytes_seen: Arc<AtomicU64>,
    pub locked_seen: Arc<AtomicU64>,
    pub cancelled: Arc<AtomicBool>,
}

/// Scans a drive or arbitrary folder.
/// Strategy:
/// 1. If `root_path` is an NTFS volume root and `previous` snapshot has a matching USN journal,
///    attempts a sub-second `USN Delta` update.
/// 2. If `root_path` is an NTFS volume root, attempts direct raw MFT scan (`FSCTL_ENUM_USN_DATA`).
/// 3. Falls back cleanly to a `rayon` work-stealing `FindFirstFileExW` scan.
pub fn scan_path(
    root_path: &str,
    previous: Option<VolumeSnapshot>,
    progress: &ScanProgress,
    on_method: impl Fn(ScanMethod),
    on_partial: impl Fn(&VolumeSnapshot) + Sync,
) -> Result<VolumeSnapshot, ScanError> {
    let start = Instant::now();
    let vols = volumes::list_volumes();
    let normalized = root_path.trim().trim_end_matches(['\\', '/']);
    let root_with_slash = if normalized.len() == 2 && normalized.ends_with(':') {
        format!("{normalized}\\")
    } else {
        root_path.trim().to_string()
    };

    let matched_vol: Option<VolumeInfo> = vols.into_iter().find(|v| {
        v.root_path
            .trim_end_matches('\\')
            .eq_ignore_ascii_case(normalized)
    });

    let mut snap = if let Some(ref vol) = matched_vol {
        if vol.supports_mft {
            // 1. Try USN Journal incremental delta if we have a cached snapshot.
            if let Some(mut prev) = previous {
                if prev.volume_guid == vol.volume_guid && prev.usn_journal_id != 0 {
                    if let Ok(updated) = usn::try_apply_usn_delta(&mut prev, vol, progress) {
                        if updated {
                            on_method(ScanMethod::UsnDelta);
                            prev.scan_method = ScanMethod::UsnDelta;
                            prev.scan_duration_ms = start.elapsed().as_millis() as u64;
                            prev.scanned_at_secs = chrono::Utc::now().timestamp();
                            prev.ghost.total_volume_bytes = vol.total_bytes;
                            prev.ghost.total_used_bytes = vol.used_bytes;
                            prev.ghost.vss_bytes = ghost::query_vss_used_bytes(&vol.root_path);
                            prev.recompute_aggregates();
                            return Ok(prev);
                        }
                    }
                }
            }

            // 2. Try TRUE RAW `$MFT` reader first (WizTree-class, zero `stat` syscalls!).
            on_method(ScanMethod::MftTurbo);
            let raw_cb = |partial: &VolumeSnapshot| {
                let mut copy = partial.clone();
                copy.scan_method = ScanMethod::MftTurbo;
                copy.scan_duration_ms = start.elapsed().as_millis() as u64;
                copy.ghost.total_volume_bytes = vol.total_bytes;
                copy.ghost.total_used_bytes = vol.used_bytes;
                on_partial(&copy);
            };
            match raw_mft::scan_raw_ntfs_mft(vol, progress, Some(&raw_cb)) {
                Ok(mut s) => {
                    s.scan_method = ScanMethod::MftTurbo;
                    s.scan_duration_ms = start.elapsed().as_millis() as u64;
                    s.scanned_at_secs = chrono::Utc::now().timestamp();
                    s.ghost.total_volume_bytes = vol.total_bytes;
                    s.ghost.total_used_bytes = vol.used_bytes;
                    return Ok(s);
                }
                Err(ScanError::Cancelled) => return Err(ScanError::Cancelled),
                Err(_) => {
                    // Fall through cleanly to FSCTL_ENUM_USN_DATA MFT scanner.
                }
            }

            // 3. Fallback: FSCTL_ENUM_USN_DATA MFT scan (with live throttled partial snapshots).
            match mft::scan_ntfs_mft(vol, progress, Some(&raw_cb)) {
                Ok(mut s) => {
                    s.scan_method = ScanMethod::MftTurbo;
                    s.scan_duration_ms = start.elapsed().as_millis() as u64;
                    s.scanned_at_secs = chrono::Utc::now().timestamp();
                    s.ghost.total_volume_bytes = vol.total_bytes;
                    s.ghost.total_used_bytes = vol.used_bytes;
                    s.ghost.vss_bytes = ghost::query_vss_used_bytes(&vol.root_path);
                    s.recompute_aggregates();
                    return Ok(s);
                }
                Err(ScanError::Cancelled) => return Err(ScanError::Cancelled),
                Err(_) => {
                    // Fall through cleanly to parallel Win32 scan.
                }
            }
        }

        let method = ScanMethod::ParallelWin32;
        on_method(method);
        let mut s = fallback::scan_parallel_win32(
            &vol.root_path,
            &vol.volume_guid,
            vol.cluster_size,
            progress,
            Some(&|partial: &VolumeSnapshot| {
                let mut copy = partial.clone();
                copy.scan_method = method;
                copy.scan_duration_ms = start.elapsed().as_millis() as u64;
                copy.ghost.total_volume_bytes = vol.total_bytes;
                copy.ghost.total_used_bytes = vol.used_bytes;
                on_partial(&copy);
            }),
        )?;
        s.scan_method = method;
        s.ghost.total_volume_bytes = vol.total_bytes;
        s.ghost.total_used_bytes = vol.used_bytes;
        s.ghost.vss_bytes = ghost::query_vss_used_bytes(&vol.root_path);
        s
    } else {
        let method = ScanMethod::FolderScan;
        on_method(method);
        let fake_guid = format!("folder_{}", root_with_slash.replace(['\\', ':', '/'], "_"));
        let mut s = fallback::scan_parallel_win32(
            &root_with_slash,
            &fake_guid,
            4096,
            progress,
            Some(&|partial: &VolumeSnapshot| {
                let mut copy = partial.clone();
                copy.scan_method = method;
                copy.scan_duration_ms = start.elapsed().as_millis() as u64;
                copy.ghost.total_volume_bytes = copy.nodes[0].allocated_size;
                copy.ghost.total_used_bytes = copy.nodes[0].allocated_size;
                on_partial(&copy);
            }),
        )?;
        s.scan_method = method;
        s
    };

    snap.scan_duration_ms = start.elapsed().as_millis() as u64;
    snap.scanned_at_secs = chrono::Utc::now().timestamp();
    snap.recompute_aggregates();
    if matched_vol.is_none() {
        snap.ghost.total_volume_bytes = snap.nodes[0].allocated_size;
        snap.ghost.total_used_bytes = snap.nodes[0].allocated_size;
    }
    Ok(snap)
}
