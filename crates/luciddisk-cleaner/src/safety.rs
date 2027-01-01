//! Safety guards, dry-run planning, Windows Recycle Bin deletion (`SHFileOperationW`),
//! and persistent JSONL audit/undo history.

use std::ffi::OsStr;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use serde::{Deserialize, Serialize};
use uuid::Uuid;
use windows_sys::Win32::UI::Shell::{
    SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FO_DELETE,
    SHFILEOPSTRUCTW,
};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CleanActionMode {
    RecycleBin,
    Permanent,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanPlanItem {
    pub path: String,
    pub size_bytes: u64,
    pub blocked: bool,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanPlan {
    pub items: Vec<CleanPlanItem>,
    pub total_reclaimable_bytes: u64,
    pub blocked_count: usize,
    pub allowed_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanResult {
    pub id: String,
    pub mode: CleanActionMode,
    pub deleted_count: usize,
    pub failed_count: usize,
    pub freed_bytes: u64,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanHistoryItem {
    pub id: String,
    pub timestamp_secs: i64,
    pub mode: CleanActionMode,
    pub paths: Vec<String>,
    pub freed_bytes: u64,
    pub deleted_count: usize,
    pub failed_count: usize,
}

const PROTECTED_EXACT: &[&str] = &[
    "c:\\",
    "c:\\windows",
    "c:\\program files",
    "c:\\program files (x86)",
    "c:\\programdata",
    "c:\\users",
    "c:\\system volume information",
    "c:\\$recycle.bin",
];

const PROTECTED_PREFIXES: &[&str] = &[
    "c:\\windows\\",
    "c:\\system volume information\\",
    "c:\\$mft",
    "c:\\$extend",
    "c:\\boot\\",
    "c:\\efi\\",
    "c:\\recovery\\",
];

/// Checks whether `path` is a critical Windows system location that LucidDisk refuses to delete.
pub fn is_protected_path(path: &str) -> Option<&'static str> {
    let norm = path.trim().replace('/', "\\").to_ascii_lowercase();
    let trimmed = norm.trim_end_matches('\\');
    // Reject bare drive roots like `D:\`.
    if trimmed.len() == 2 && trimmed.ends_with(':') {
        return Some("Drive root cannot be deleted");
    }
    if PROTECTED_EXACT.iter().any(|&p| p == trimmed) {
        return Some("Protected Windows system directory");
    }
    if PROTECTED_PREFIXES.iter().any(|&p| norm.starts_with(p)) {
        return Some("Protected Windows system path");
    }
    None
}

pub fn build_dry_run(paths: &[String]) -> CleanPlan {
    let mut items = Vec::with_capacity(paths.len());
    let mut total = 0u64;
    let mut blocked_count = 0usize;
    let mut allowed_count = 0usize;

    for raw in paths {
        let size = dir_or_file_size(Path::new(raw));
        if let Some(reason) = is_protected_path(raw) {
            blocked_count += 1;
            items.push(CleanPlanItem {
                path: raw.clone(),
                size_bytes: size,
                blocked: true,
                reason: Some(reason.to_string()),
            });
        } else {
            allowed_count += 1;
            total = total.saturating_add(size);
            items.push(CleanPlanItem {
                path: raw.clone(),
                size_bytes: size,
                blocked: false,
                reason: None,
            });
        }
    }

    CleanPlan {
        items,
        total_reclaimable_bytes: total,
        blocked_count,
        allowed_count,
    }
}

fn dir_or_file_size(path: &Path) -> u64 {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.is_file() {
        return meta.len();
    }
    if !meta.is_dir() {
        return 0;
    }
    let mut total = 0u64;
    let mut stack = vec![path.to_path_buf()];
    let mut seen = 0usize;
    while let Some(cur) = stack.pop() {
        let Ok(rd) = fs::read_dir(&cur) else {
            continue;
        };
        for ent in rd.flatten() {
            seen += 1;
            if seen > 250_000 {
                return total;
            }
            let Ok(m) = ent.metadata() else {
                continue;
            };
            if m.is_dir() {
                stack.push(ent.path());
            } else {
                total = total.saturating_add(m.len());
            }
        }
    }
    total
}

fn move_to_recycle_bin(path: &str) -> Result<(), String> {
    // SHFileOperationW expects a double-null-terminated UTF-16 string.
    let mut wide: Vec<u16> = OsStr::new(path).encode_wide().collect();
    wide.push(0);
    wide.push(0);

    let mut op = SHFILEOPSTRUCTW {
        hwnd: std::ptr::null_mut(),
        wFunc: FO_DELETE,
        pFrom: wide.as_ptr(),
        pTo: std::ptr::null(),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT) as u16,
        fAnyOperationsAborted: 0,
        hNameMappings: std::ptr::null_mut(),
        lpszProgressTitle: std::ptr::null(),
    };

    let rc = unsafe { SHFileOperationW(&mut op) };
    if rc == 0 && op.fAnyOperationsAborted == 0 {
        Ok(())
    } else {
        Err(format!("SHFileOperationW failed with code {rc}"))
    }
}

pub fn execute_clean(
    data_dir: &Path,
    paths: &[String],
    mode: CleanActionMode,
) -> CleanResult {
    let mut deleted_count = 0usize;
    let mut failed_count = 0usize;
    let mut freed_bytes = 0u64;
    let mut errors = Vec::new();
    let mut succeeded_paths = Vec::new();

    for raw in paths {
        if let Some(reason) = is_protected_path(raw) {
            failed_count += 1;
            errors.push(format!("{raw}: {reason}"));
            continue;
        }
        let sz = dir_or_file_size(Path::new(raw));
        let res = match mode {
            CleanActionMode::RecycleBin => move_to_recycle_bin(raw),
            CleanActionMode::Permanent => {
                let p = Path::new(raw);
                if p.is_dir() {
                    fs::remove_dir_all(p).map_err(|e| e.to_string())
                } else {
                    fs::remove_file(p).map_err(|e| e.to_string())
                }
            }
        };

        match res {
            Ok(()) => {
                deleted_count += 1;
                freed_bytes = freed_bytes.saturating_add(sz);
                succeeded_paths.push(raw.clone());
            }
            Err(e) => {
                failed_count += 1;
                errors.push(format!("{raw}: {e}"));
            }
        }
    }

    let id = Uuid::new_v4().to_string();
    let entry = CleanHistoryItem {
        id: id.clone(),
        timestamp_secs: chrono::Utc::now().timestamp(),
        mode,
        paths: succeeded_paths,
        freed_bytes,
        deleted_count,
        failed_count,
    };
    let _ = append_history(data_dir, &entry);

    CleanResult {
        id,
        mode,
        deleted_count,
        failed_count,
        freed_bytes,
        errors,
    }
}

fn history_path(data_dir: &Path) -> std::path::PathBuf {
    data_dir.join("history.jsonl")
}

fn append_history(data_dir: &Path, item: &CleanHistoryItem) -> std::io::Result<()> {
    fs::create_dir_all(data_dir)?;
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(history_path(data_dir))?;
    let line = serde_json::to_string(item)?;
    writeln!(file, "{line}")?;
    Ok(())
}

pub fn load_history(data_dir: &Path, limit: usize) -> Vec<CleanHistoryItem> {
    let Ok(text) = fs::read_to_string(history_path(data_dir)) else {
        return Vec::new();
    };
    let mut items: Vec<CleanHistoryItem> = text
        .lines()
        .filter_map(|l| serde_json::from_str::<CleanHistoryItem>(l).ok())
        .collect();
    items.reverse();
    items.truncate(limit);
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protects_critical_windows_paths() {
        assert!(is_protected_path("C:\\").is_some());
        assert!(is_protected_path("C:\\Windows").is_some());
        assert!(is_protected_path("C:\\Windows\\System32\\kernel32.dll").is_some());
        assert!(is_protected_path("C:\\Program Files").is_some());
        assert!(is_protected_path("D:\\").is_some());
        assert!(is_protected_path("C:\\Users\\demo\\Downloads\\temp.iso").is_none());
    }
}
