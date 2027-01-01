//! Smart detector for rebuildable dev caches and stale heavy folders.
//! Never deletes anything automatically — only reports structured candidates.

use luciddisk_core::{VolumeSnapshot, INVALID_NODE};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CacheCategory {
    NodeModules,
    RustTarget,
    PythonVenv,
    PythonCache,
    GradleCache,
    NextBuild,
    BrowserCache,
    PackageCache,
    StaleFolder,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CacheSafety {
    Safe,
    Rebuildable,
    Review,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DevCacheItem {
    pub node_id: u32,
    pub path: String,
    pub name: String,
    pub category: CacheCategory,
    pub safety: CacheSafety,
    pub allocated_bytes: u64,
    pub file_count: u32,
    pub mtime_secs: i64,
    pub age_days: i64,
}

fn dir_has_child_named(snap: &VolumeSnapshot, dir_id: u32, target: &str) -> bool {
    let mut c = snap.nodes[dir_id as usize].first_child;
    while c != INVALID_NODE {
        if snap.node_name(c).eq_ignore_ascii_case(target) {
            return true;
        }
        c = snap.nodes[c as usize].next_sibling;
    }
    false
}

pub fn detect_dev_caches(
    snap: &VolumeSnapshot,
    min_bytes: u64,
    stale_days: i64,
) -> Vec<DevCacheItem> {
    let now = chrono::Utc::now().timestamp();
    let mut items = Vec::new();
    let mut skip_subtrees: Vec<u32> = Vec::new();

    // Iterative DFS so we don't report nested `node_modules` inside `node_modules`.
    let mut stack: Vec<u32> = vec![0];
    while let Some(id) = stack.pop() {
        let node = snap.nodes[id as usize];
        if !node.is_dir() || skip_subtrees.contains(&id) {
            continue;
        }

        if id != 0 && node.allocated_size >= min_bytes {
            let name = snap.node_name(id);
            let lower = name.to_ascii_lowercase();
            let path = snap.full_path(id);
            let path_lower = path.to_ascii_lowercase();

            let matched = match lower.as_str() {
                "node_modules" => Some((CacheCategory::NodeModules, CacheSafety::Rebuildable)),
                "target" if node.parent != INVALID_NODE && dir_has_child_named(snap, node.parent, "Cargo.toml") => {
                    Some((CacheCategory::RustTarget, CacheSafety::Rebuildable))
                }
                ".venv" | "venv" => Some((CacheCategory::PythonVenv, CacheSafety::Rebuildable)),
                "__pycache__" => Some((CacheCategory::PythonCache, CacheSafety::Safe)),
                ".gradle" => Some((CacheCategory::GradleCache, CacheSafety::Rebuildable)),
                ".next" => Some((CacheCategory::NextBuild, CacheSafety::Rebuildable)),
                "cache" | "code cache" | "gpucache"
                    if path_lower.contains("\\chrome\\")
                        || path_lower.contains("\\edge\\")
                        || path_lower.contains("\\firefox\\")
                        || path_lower.contains("\\brave\\") =>
                {
                    Some((CacheCategory::BrowserCache, CacheSafety::Safe))
                }
                "npm-cache" | "pnpm" | ".cargo"
                    if path_lower.contains("\\appdata\\") || path_lower.contains("\\users\\") =>
                {
                    Some((CacheCategory::PackageCache, CacheSafety::Rebuildable))
                }
                _ => {
                    let age_days = if node.mtime_secs > 0 {
                        (now - node.mtime_secs) / 86_400
                    } else {
                        0
                    };
                    if stale_days > 0
                        && age_days >= stale_days
                        && path_lower.contains("\\downloads\\")
                    {
                        Some((CacheCategory::StaleFolder, CacheSafety::Review))
                    } else {
                        None
                    }
                }
            };

            if let Some((category, safety)) = matched {
                let age_days = if node.mtime_secs > 0 {
                    ((now - node.mtime_secs) / 86_400).max(0)
                } else {
                    0
                };
                items.push(DevCacheItem {
                    node_id: id,
                    path,
                    name: name.to_string(),
                    category,
                    safety,
                    allocated_bytes: node.allocated_size,
                    file_count: node.file_count,
                    mtime_secs: node.mtime_secs,
                    age_days,
                });
                skip_subtrees.push(id);
                continue;
            }
        }

        let mut child = node.first_child;
        while child != INVALID_NODE {
            if snap.nodes[child as usize].is_dir() {
                stack.push(child);
            }
            child = snap.nodes[child as usize].next_sibling;
        }
    }

    items.sort_unstable_by(|a, b| b.allocated_bytes.cmp(&a.allocated_bytes));
    items
}
