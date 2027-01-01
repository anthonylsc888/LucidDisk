#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
mod shell_icons;

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use luciddisk_cleaner::{
    build_dry_run, detect_dev_caches, execute_clean, find_duplicates, load_history,
    CleanActionMode, CleanHistoryItem, CleanPlan, CleanResult, DevCacheItem, DuplicateReport,
};
use luciddisk_core::{
    compute_treemap, export_snapshot_csv, export_snapshot_json, export_treemap_svg,
    pack_treemap_binary, ChildrenPage, EntryDto, ExtStat, GhostBreakdown, ScanMethod, SortField,
    SortOrder, VolumeInfo, VolumeSnapshot,
};
use luciddisk_index::save_snapshot;
use luciddisk_scanner_win::{list_volumes, scan_path, ScanProgress};
use serde::Serialize;
use tauri::ipc::Response;
use tauri::{Emitter, State};

struct AppState {
    data_dir: PathBuf,
    snapshot: Arc<Mutex<Option<Arc<VolumeSnapshot>>>>,
    scan_progress: Mutex<ScanProgress>,
    dup_cancelled: Arc<AtomicBool>,
    is_scanning: Arc<AtomicBool>,
}

fn resolve_data_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            if parent.join("portable.ini").exists() {
                let d = parent.join("data");
                let _ = fs::create_dir_all(&d);
                return d;
            }
        }
    }
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let d = base.join("LucidDisk");
    let _ = fs::create_dir_all(&d);
    d
}

fn install_crash_hook(data_dir: PathBuf) {
    std::panic::set_hook(Box::new(move |info| {
        let log_path = data_dir.join("crash.log");
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(log_path) {
            let _ = writeln!(f, "[{}] {info}", chrono::Utc::now().to_rfc3339());
        }
    }));
}

#[derive(Debug, Clone, Serialize)]
struct ScanSummary {
    root_path: String,
    volume_guid: String,
    scan_method: ScanMethod,
    scan_duration_ms: u64,
    total_nodes: usize,
    total_files: u32,
    total_logical_bytes: u64,
    total_allocated_bytes: u64,
    ghost: GhostBreakdown,
}

impl From<&VolumeSnapshot> for ScanSummary {
    fn from(s: &VolumeSnapshot) -> Self {
        let root = s.nodes.first();
        Self {
            root_path: s.root_path.clone(),
            volume_guid: s.volume_guid.clone(),
            scan_method: s.scan_method,
            scan_duration_ms: s.scan_duration_ms,
            total_nodes: s.nodes.len(),
            total_files: root.map(|r| r.file_count).unwrap_or(0),
            total_logical_bytes: root.map(|r| r.logical_size).unwrap_or(0),
            total_allocated_bytes: root.map(|r| r.allocated_size).unwrap_or(0),
            ghost: s.ghost.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
struct ScanProgressPayload {
    files_seen: u64,
    bytes_seen: u64,
    locked_seen: u64,
    method: ScanMethod,
    active: bool,
}

#[derive(Debug, Clone, Serialize)]
struct BreadcrumbItem {
    id: u32,
    name: String,
}

#[tauri::command]
fn get_volumes() -> Vec<VolumeInfo> {
    list_volumes()
}

#[tauri::command]
fn get_current_summary(state: State<'_, AppState>) -> Option<ScanSummary> {
    state
        .snapshot
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|s| ScanSummary::from(s.as_ref())))
}

#[tauri::command]
async fn start_scan(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    path: String,
    force_full: Option<bool>,
) -> Result<ScanSummary, String> {
    if state.is_scanning.swap(true, Ordering::SeqCst) {
        return Err("A scan is already running".into());
    }

    let progress = ScanProgress::default();
    if let Ok(mut pg) = state.scan_progress.lock() {
        *pg = progress.clone();
    }

    let cache_dir = state.data_dir.join("index");
    let use_cache = !force_full.unwrap_or(false);
    let current_snap = state.snapshot.lock().ok().and_then(|g| g.clone());

    let vols = list_volumes();
    let norm = path.trim().trim_end_matches(['\\', '/']);
    let vol_guid = vols
        .iter()
        .find(|v| v.root_path.trim_end_matches('\\').eq_ignore_ascii_case(norm))
        .map(|v| v.volume_guid.clone());

    // Skip slow JSON disk cache load when starting a fresh scan:
    // raw `$MFT` reads 420k+ files in ~1.5s (faster than deserializing a 50MB JSON file!).
    // Only reuse the in-memory `Arc<VolumeSnapshot>` for instant USN Delta checks.
    let previous = if use_cache {
        current_snap.as_ref().and_then(|cur| {
            if vol_guid.as_deref() == Some(cur.volume_guid.as_str()) {
                Some((**cur).clone())
            } else {
                None
            }
        })
    } else {
        None
    };

    let current_method = Arc::new(Mutex::new(ScanMethod::MftTurbo));
    let method_for_ticker = current_method.clone();
    let ticker_progress = progress.clone();
    let ticker_active = Arc::new(AtomicBool::new(true));
    let ticker_flag = ticker_active.clone();
    let ticker_app = app.clone();

    // Stream live progress to UI at ~10 Hz (throttled, zero IPC spam).
    let ticker = tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_millis(100));
        while ticker_flag.load(Ordering::Relaxed) {
            interval.tick().await;
            let m = *method_for_ticker.lock().unwrap();
            let _ = ticker_app.emit(
                "scan-progress",
                ScanProgressPayload {
                    files_seen: ticker_progress.files_seen.load(Ordering::Relaxed),
                    bytes_seen: ticker_progress.bytes_seen.load(Ordering::Relaxed),
                    locked_seen: ticker_progress.locked_seen.load(Ordering::Relaxed),
                    method: m,
                    active: true,
                },
            );
        }
    });

    let scan_path_owned = path.clone();
    let live_snap_slot = state.snapshot.clone();
    let live_app = app.clone();
    let scan_res = tokio::task::spawn_blocking(move || {
        scan_path(
            &scan_path_owned,
            previous,
            &progress,
            |m| {
                if let Ok(mut mg) = current_method.lock() {
                    *mg = m;
                }
            },
            |partial| {
                let summary = ScanSummary::from(partial);
                if let Ok(mut guard) = live_snap_slot.lock() {
                    *guard = Some(Arc::new(partial.clone()));
                }
                let _ = live_app.emit("scan-snapshot-tick", summary);
            },
        )
    })
    .await
    .map_err(|e| e.to_string());

    ticker_active.store(false, Ordering::Relaxed);
    let _ = ticker.await;
    state.is_scanning.store(false, Ordering::SeqCst);

    let snap = scan_res?.map_err(|e| e.to_string())?;
    let summary = ScanSummary::from(&snap);

    // Persist LDK1 snapshot in background only for drive roots (enables instant USN delta next run).
    if vol_guid.is_some() {
        let cache_dir_bg = cache_dir.clone();
        let snap_bg = snap.clone();
        std::thread::spawn(move || {
            let _ = save_snapshot(&cache_dir_bg, &snap_bg);
        });
    }

    if let Ok(mut guard) = state.snapshot.lock() {
        *guard = Some(Arc::new(snap));
    }

    let _ = app.emit(
        "scan-progress",
        ScanProgressPayload {
            files_seen: summary.total_files as u64,
            bytes_seen: summary.total_allocated_bytes,
            locked_seen: summary.ghost.locked_entries,
            method: summary.scan_method,
            active: false,
        },
    );

    Ok(summary)
}

#[tauri::command]
fn cancel_scan(state: State<'_, AppState>) {
    if let Ok(pg) = state.scan_progress.lock() {
        pg.cancelled.store(true, Ordering::Relaxed);
    }
}

#[tauri::command]
fn get_children_page(
    state: State<'_, AppState>,
    parent_id: u32,
    offset: usize,
    limit: usize,
    sort_by: SortField,
    sort_order: SortOrder,
    ext_filter: Option<String>,
) -> Result<ChildrenPage, String> {
    let guard = state.snapshot.lock().map_err(|e| e.to_string())?;
    let snap = guard.as_ref().ok_or("No scan loaded")?;
    Ok(snap.children_page(
        parent_id,
        offset,
        limit.clamp(1, 5000),
        sort_by,
        sort_order,
        ext_filter.as_deref(),
    ))
}

#[tauri::command]
fn get_extensions(state: State<'_, AppState>, limit: Option<usize>) -> Result<Vec<ExtStat>, String> {
    let guard = state.snapshot.lock().map_err(|e| e.to_string())?;
    let snap = guard.as_ref().ok_or("No scan loaded")?;
    let lim = limit.unwrap_or(200).clamp(1, 1000);
    Ok(snap.ext_stats.iter().take(lim).cloned().collect())
}

#[tauri::command]
fn get_breadcrumbs(state: State<'_, AppState>, node_id: u32) -> Result<Vec<BreadcrumbItem>, String> {
    let guard = state.snapshot.lock().map_err(|e| e.to_string())?;
    let snap = guard.as_ref().ok_or("No scan loaded")?;
    Ok(snap
        .breadcrumbs(node_id)
        .into_iter()
        .map(|(id, name)| BreadcrumbItem { id, name })
        .collect())
}

#[tauri::command]
fn get_node_path(state: State<'_, AppState>, node_id: u32) -> Result<String, String> {
    let guard = state.snapshot.lock().map_err(|e| e.to_string())?;
    let snap = guard.as_ref().ok_or("No scan loaded")?;
    Ok(snap.full_path(node_id))
}

#[tauri::command]
fn get_node_info(state: State<'_, AppState>, node_id: u32) -> Result<EntryDto, String> {
    let guard = state.snapshot.lock().map_err(|e| e.to_string())?;
    let snap = guard.as_ref().ok_or("No scan loaded")?;
    let n = snap.nodes.get(node_id as usize).ok_or("Invalid node id")?;
    let parent_alloc = if n.parent != u32::MAX {
        snap.nodes
            .get(n.parent as usize)
            .map(|p| p.allocated_size.max(1) as f64)
            .unwrap_or(1.0)
    } else {
        n.allocated_size.max(1) as f64
    };
    let mut dto = snap.to_dto(node_id, parent_alloc);
    dto.name = snap.full_path(node_id);
    Ok(dto)
}

#[tauri::command]
fn search_entries(
    state: State<'_, AppState>,
    query: String,
    limit: Option<usize>,
    ext_filter: Option<String>,
    min_bytes: Option<u64>,
    older_than_secs: Option<i64>,
    empty_dirs_only: Option<bool>,
) -> Result<Vec<EntryDto>, String> {
    let guard = state.snapshot.lock().map_err(|e| e.to_string())?;
    let snap = guard.as_ref().ok_or("No scan loaded")?;
    Ok(snap.search_filtered(
        &query,
        limit.unwrap_or(200).clamp(1, 2000),
        ext_filter.as_deref(),
        min_bytes.unwrap_or(0),
        older_than_secs.unwrap_or(0),
        empty_dirs_only.unwrap_or(false),
    ))
}

#[tauri::command]
fn get_top_files(state: State<'_, AppState>, limit: Option<usize>) -> Result<Vec<EntryDto>, String> {
    let guard = state.snapshot.lock().map_err(|e| e.to_string())?;
    let snap = guard.as_ref().ok_or("No scan loaded")?;
    Ok(snap.top_files(limit.unwrap_or(100).clamp(1, 500)))
}

#[tauri::command]
fn get_startup_path() -> Option<String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    for (i, arg) in args.iter().enumerate() {
        if arg == "--path" {
            return args.get(i + 1).cloned();
        }
        if !arg.starts_with('-') && std::path::Path::new(arg).exists() {
            return Some(arg.clone());
        }
    }
    None
}

#[tauri::command]
fn register_explorer_context_menu(enable: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe_str = exe.to_string_lossy().to_string();
    let keys = [
        "HKCU\\Software\\Classes\\Directory\\shell\\LucidDisk",
        "HKCU\\Software\\Classes\\Drive\\shell\\LucidDisk",
    ];
    for key in keys {
        if enable {
            let _ = Command::new("reg")
                .args(["add", key, "/ve", "/d", "Analyze with LucidDisk", "/f"])
                .status();
            let _ = Command::new("reg")
                .args(["add", key, "/v", "Icon", "/d", &exe_str, "/f"])
                .status();
            let cmd_key = format!("{key}\\command");
            let cmd_val = format!("\"{exe_str}\" --path \"%1\"");
            let _ = Command::new("reg")
                .args(["add", &cmd_key, "/ve", "/d", &cmd_val, "/f"])
                .status();
        } else {
            let _ = Command::new("reg").args(["delete", key, "/f"]).status();
        }
    }
    Ok(())
}

/// Zero-JSON binary IPC command feeding the WebGL2 Treemap canvas directly.
#[tauri::command]
fn get_treemap_binary(
    state: State<'_, AppState>,
    root_id: u32,
    width: f32,
    height: f32,
    max_depth: Option<u32>,
    ext_filter: Option<String>,
) -> Result<Response, String> {
    let guard = state.snapshot.lock().map_err(|e| e.to_string())?;
    let snap = guard.as_ref().ok_or("No scan loaded")?;
    let rects = compute_treemap(
        snap,
        root_id,
        width.max(10.0),
        height.max(10.0),
        max_depth.unwrap_or(5).clamp(1, 10),
        ext_filter.as_deref(),
        12_000,
    );
    Ok(Response::new(pack_treemap_binary(&rects, width, height)))
}

#[tauri::command]
fn get_ghost_space(state: State<'_, AppState>) -> Result<GhostBreakdown, String> {
    let guard = state.snapshot.lock().map_err(|e| e.to_string())?;
    let snap = guard.as_ref().ok_or("No scan loaded")?;
    Ok(snap.ghost.clone())
}

#[tauri::command]
async fn scan_duplicates(
    state: State<'_, AppState>,
    min_size_bytes: Option<u64>,
) -> Result<DuplicateReport, String> {
    let snap = state
        .snapshot
        .lock()
        .map_err(|e| e.to_string())?
        .clone()
        .ok_or("No scan loaded")?;
    state.dup_cancelled.store(false, Ordering::Relaxed);
    let cancel = state.dup_cancelled.clone();
    let min_sz = min_size_bytes.unwrap_or(1024 * 1024);
    tokio::task::spawn_blocking(move || find_duplicates(&snap, min_sz, 500, &cancel))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn cancel_duplicates(state: State<'_, AppState>) {
    state.dup_cancelled.store(true, Ordering::Relaxed);
}

#[tauri::command]
fn scan_dev_caches(
    state: State<'_, AppState>,
    min_bytes: Option<u64>,
    stale_days: Option<i64>,
) -> Result<Vec<DevCacheItem>, String> {
    let guard = state.snapshot.lock().map_err(|e| e.to_string())?;
    let snap = guard.as_ref().ok_or("No scan loaded")?;
    Ok(detect_dev_caches(
        snap,
        min_bytes.unwrap_or(10 * 1024 * 1024),
        stale_days.unwrap_or(90),
    ))
}

#[tauri::command]
fn clean_dry_run(paths: Vec<String>) -> CleanPlan {
    build_dry_run(&paths)
}

#[tauri::command]
fn clean_execute(
    state: State<'_, AppState>,
    paths: Vec<String>,
    mode: CleanActionMode,
) -> CleanResult {
    execute_clean(&state.data_dir, &paths, mode)
}

#[tauri::command]
fn get_clean_history(state: State<'_, AppState>) -> Vec<CleanHistoryItem> {
    load_history(&state.data_dir, 200)
}

#[tauri::command]
fn open_in_explorer(path: String) -> Result<(), String> {
    let p = PathBuf::from(&path);
    if p.is_file() {
        Command::new("explorer.exe")
            .arg(format!("/select,{}", path))
            .spawn()
            .map_err(|e| e.to_string())?;
    } else {
        Command::new("explorer.exe")
            .arg(&path)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
fn open_in_terminal(path: String) -> Result<(), String> {
    let p = PathBuf::from(&path);
    let dir = if p.is_file() {
        p.parent().map(|d| d.to_path_buf()).unwrap_or(p)
    } else {
        p
    };
    Command::new("cmd.exe")
        .args(["/C", "start", "powershell.exe", "-NoExit", "-Command", &format!("Set-Location -LiteralPath '{}'", dir.to_string_lossy().replace('\'', "''"))])
        .spawn()
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
fn export_csv(state: State<'_, AppState>, target_path: String) -> Result<usize, String> {
    let guard = state.snapshot.lock().map_err(|e| e.to_string())?;
    let snap = guard.as_ref().ok_or("No scan loaded")?;
    let csv = export_snapshot_csv(snap, 200_000);
    let len = csv.len();
    fs::write(&target_path, csv).map_err(|e| e.to_string())?;
    Ok(len)
}

#[tauri::command]
fn export_json(state: State<'_, AppState>, target_path: String) -> Result<usize, String> {
    let guard = state.snapshot.lock().map_err(|e| e.to_string())?;
    let snap = guard.as_ref().ok_or("No scan loaded")?;
    let json = export_snapshot_json(snap, 500).map_err(|e| e.to_string())?;
    let len = json.len();
    fs::write(&target_path, json).map_err(|e| e.to_string())?;
    Ok(len)
}

#[tauri::command]
fn export_treemap_svg_file(
    state: State<'_, AppState>,
    root_id: u32,
    width: f32,
    height: f32,
    target_path: String,
) -> Result<usize, String> {
    let guard = state.snapshot.lock().map_err(|e| e.to_string())?;
    let snap = guard.as_ref().ok_or("No scan loaded")?;
    let rects = compute_treemap(snap, root_id, width, height, 5, None, 10_000);
    let svg = export_treemap_svg(snap, &rects, width, height);
    let len = svg.len();
    fs::write(&target_path, svg).map_err(|e| e.to_string())?;
    Ok(len)
}

#[tauri::command]
fn get_shell_icons(keys: Vec<String>) -> std::collections::HashMap<String, String> {
    #[cfg(windows)]
    {
        shell_icons::get_shell_icons_map(keys)
    }
    #[cfg(not(windows))]
    {
        let _ = keys;
        std::collections::HashMap::new()
    }
}

#[derive(Debug, Clone, Serialize)]
struct UpdateCheckResult {
    current_version: String,
    latest_version: Option<String>,
    update_available: bool,
    release_url: Option<String>,
    asset_url: Option<String>,
    asset_name: Option<String>,
    sha256_url: Option<String>,
    notes: Option<String>,
}

const ALLOWED_UPDATE_PREFIX: &str =
    "https://github.com/anthonylsc888/LucidDisk/releases/download/";

fn parse_semver(v: &str) -> (u64, u64, u64) {
    let clean = v.trim().trim_start_matches(['v', 'V']);
    let mut parts = clean.split(['.', '-']);
    let a = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let b = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let c = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    (a, b, c)
}

#[tauri::command]
async fn check_for_updates() -> UpdateCheckResult {
    let current = env!("CARGO_PKG_VERSION").to_string();
    let res = tokio::task::spawn_blocking(move || -> Option<UpdateCheckResult> {
        let mut cmd = Command::new("curl.exe");
        cmd.args([
            "-sL",
            "--max-time",
            "8",
            "-H",
            "User-Agent: LucidDisk-Updater",
            "https://api.github.com/repos/anthonylsc888/LucidDisk/releases/latest",
        ]);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let out = cmd.output().ok()?;
        let val: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
        let tag = val.get("tag_name")?.as_str()?;
        let latest = tag.trim_start_matches(['v', 'V']).to_string();
        let update_available = parse_semver(&latest) > parse_semver(&current);
        let release_url = val.get("html_url").and_then(|v| v.as_str()).map(String::from);
        let notes = val.get("body").and_then(|v| v.as_str()).map(String::from);
        let mut asset_url = None;
        let mut asset_name = None;
        let mut sha256_url = None;
        if let Some(assets) = val.get("assets").and_then(|v| v.as_array()) {
            for a in assets {
                let name = a.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let url = a.get("browser_download_url").and_then(|v| v.as_str()).unwrap_or("");
                if name.eq_ignore_ascii_case("LucidDisk-Setup.exe") {
                    asset_name = Some(name.to_string());
                    asset_url = Some(url.to_string());
                } else if name.eq_ignore_ascii_case("LucidDisk-Setup.exe.sha256") {
                    sha256_url = Some(url.to_string());
                }
            }
        }
        Some(UpdateCheckResult {
            current_version: current,
            latest_version: Some(latest),
            update_available,
            release_url,
            asset_url,
            asset_name,
            sha256_url,
            notes,
        })
    })
    .await
    .ok()
    .flatten();

    res.unwrap_or(UpdateCheckResult {
        current_version: env!("CARGO_PKG_VERSION").to_string(),
        latest_version: None,
        update_available: false,
        release_url: None,
        asset_url: None,
        asset_name: None,
        sha256_url: None,
        notes: None,
    })
}

#[tauri::command]
async fn download_and_install_update(
    url: String,
    file_name: String,
    sha256_url: Option<String>,
) -> Result<(), String> {
    if !url.starts_with(ALLOWED_UPDATE_PREFIX) {
        return Err("Refusing update download from untrusted URL".into());
    }
    let sha_url = sha256_url.ok_or("Missing SHA-256 checksum URL for update verification")?;
    if !sha_url.starts_with(ALLOWED_UPDATE_PREFIX) {
        return Err("Refusing checksum download from untrusted URL".into());
    }

    let safe_name = std::path::Path::new(&file_name)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("LucidDisk-Setup.exe")
        .to_string();
    let dest = std::env::temp_dir().join(&safe_name);
    let dest_clone = dest.clone();

    tokio::task::spawn_blocking(move || -> Result<(), String> {
        let mut dl = Command::new("curl.exe");
        dl.args(["-fSL", "--max-time", "120", "-o", &dest_clone.to_string_lossy(), &url]);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            dl.creation_flags(0x0800_0000);
        }
        if !dl.status().map_err(|e| e.to_string())?.success() {
            return Err("Failed to download update installer".into());
        }

        let mut sha_cmd = Command::new("curl.exe");
        sha_cmd.args(["-fSL", "--max-time", "15", &sha_url]);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            sha_cmd.creation_flags(0x0800_0000);
        }
        let sha_out = sha_cmd.output().map_err(|e| e.to_string())?;
        let expected = String::from_utf8_lossy(&sha_out.stdout)
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        if expected.len() != 64 {
            let _ = fs::remove_file(&dest_clone);
            return Err("Invalid SHA-256 checksum format".into());
        }

        let ps_hash = format!(
            "(Get-FileHash -LiteralPath '{}' -Algorithm SHA256).Hash.ToLower()",
            dest_clone.to_string_lossy().replace('\'', "''")
        );
        let mut h_cmd = Command::new("powershell.exe");
        h_cmd.args(["-NoProfile", "-Command", &ps_hash]);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            h_cmd.creation_flags(0x0800_0000);
        }
        let h_out = h_cmd.output().map_err(|e| e.to_string())?;
        let actual = String::from_utf8_lossy(&h_out.stdout).trim().to_ascii_lowercase();
        if actual != expected {
            let _ = fs::remove_file(&dest_clone);
            return Err("Update SHA-256 checksum mismatch — download aborted".into());
        }

        Command::new(&dest_clone)
            .arg("--update")
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())??;

    Ok(())
}

#[tauri::command]
fn open_external_url(url: String) -> Result<(), String> {
    if !url.starts_with("https://") {
        return Err("Only HTTPS URLs are allowed".into());
    }
    Command::new("cmd.exe")
        .args(["/C", "start", "", &url])
        .spawn()
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
fn is_elevated() -> bool {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
        use windows_sys::Win32::Security::{
            GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
        };
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
        let mut token: HANDLE = std::ptr::null_mut();
        let ok = unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) };
        if ok == 0 {
            return false;
        }
        let mut elev = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut ret_len = 0u32;
        let ok_info = unsafe {
            GetTokenInformation(
                token,
                TokenElevation,
                (&mut elev as *mut TOKEN_ELEVATION).cast(),
                std::mem::size_of::<TOKEN_ELEVATION>() as u32,
                &mut ret_len,
            )
        };
        unsafe { CloseHandle(token) };
        ok_info != 0 && elev.TokenIsElevated != 0
    }
    #[cfg(not(windows))]
    {
        false
    }
}

fn main() {
    let data_dir = resolve_data_dir();
    install_crash_hook(data_dir.clone());

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState {
            data_dir,
            snapshot: Arc::new(Mutex::new(None)),
            scan_progress: Mutex::new(ScanProgress::default()),
            dup_cancelled: Arc::new(AtomicBool::new(false)),
            is_scanning: Arc::new(AtomicBool::new(false)),
        })
        .invoke_handler(tauri::generate_handler![
            get_volumes,
            get_current_summary,
            start_scan,
            cancel_scan,
            get_children_page,
            get_extensions,
            get_breadcrumbs,
            get_node_path,
            get_node_info,
            search_entries,
            get_top_files,
            get_startup_path,
            register_explorer_context_menu,
            get_treemap_binary,
            get_ghost_space,
            scan_duplicates,
            cancel_duplicates,
            scan_dev_caches,
            clean_dry_run,
            clean_execute,
            get_clean_history,
            open_in_explorer,
            open_in_terminal,
            export_csv,
            export_json,
            export_treemap_svg_file,
            get_shell_icons,
            check_for_updates,
            download_and_install_update,
            open_external_url,
            is_elevated,
        ])
        .run(tauri::generate_context!())
        .expect("error while running LucidDisk");
}
