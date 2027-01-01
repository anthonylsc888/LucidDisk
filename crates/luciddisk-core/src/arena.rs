use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};

pub const INVALID_NODE: u32 = u32::MAX;
pub const NO_EXT: u16 = 0;

/// Bitflags packed into a `u16` per node.
#[allow(non_snake_case)]
pub mod NodeFlags {
    pub const DIR: u16 = 1 << 0;
    pub const HIDDEN: u16 = 1 << 1;
    pub const SYSTEM: u16 = 1 << 2;
    pub const SPARSE: u16 = 1 << 3;
    pub const COMPRESSED: u16 = 1 << 4;
    pub const REPARSE: u16 = 1 << 5;
    pub const HARDLINK_DUP: u16 = 1 << 6;
    pub const LOCKED: u16 = 1 << 7;
}

/// Compact 40-byte node stored in a flat contiguous arena `Vec<FileNode>`.
/// Using `u32` indices avoids 8-byte pointers and keeps cache locality high.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct FileNode {
    pub parent: u32,
    pub first_child: u32,
    pub next_sibling: u32,
    pub name_sym: u32,
    pub ext_id: u16,
    pub flags: u16,
    pub logical_size: u64,
    pub allocated_size: u64,
    /// Recursive file count for directories (1 for regular files).
    pub file_count: u32,
    /// Unix timestamp in seconds (last modified).
    pub mtime_secs: i64,
}

impl FileNode {
    #[inline]
    pub fn is_dir(&self) -> bool {
        (self.flags & NodeFlags::DIR) != 0
    }

    #[inline]
    pub fn is_sparse(&self) -> bool {
        (self.flags & NodeFlags::SPARSE) != 0
    }

    #[inline]
    pub fn is_compressed(&self) -> bool {
        (self.flags & NodeFlags::COMPRESSED) != 0
    }

    #[inline]
    pub fn is_hardlink_dup(&self) -> bool {
        (self.flags & NodeFlags::HARDLINK_DUP) != 0
    }

    #[inline]
    pub fn is_locked(&self) -> bool {
        (self.flags & NodeFlags::LOCKED) != 0
    }
}

/// Contiguous UTF-8 string arena with FxHashMap deduplication.
/// Index 0 is always the empty string `""`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StringInterner {
    buf: String,
    /// `(offset, len)` pairs into `buf`.
    spans: Vec<(u32, u16)>,
    #[serde(skip)]
    lookup: FxHashMap<String, u32>,
}

impl Default for StringInterner {
    fn default() -> Self {
        Self::new()
    }
}

impl StringInterner {
    pub fn new() -> Self {
        let mut s = Self {
            buf: String::with_capacity(64 * 1024),
            spans: Vec::with_capacity(4096),
            lookup: FxHashMap::default(),
        };
        s.spans.push((0, 0));
        s.lookup.insert(String::new(), 0);
        s
    }

    pub fn intern(&mut self, value: &str) -> u32 {
        if let Some(&id) = self.lookup.get(value) {
            return id;
        }
        let max_len = u16::MAX as usize;
        let slice = if value.len() > max_len {
            let mut end = max_len;
            while !value.is_char_boundary(end) {
                end -= 1;
            }
            &value[..end]
        } else {
            value
        };
        let offset = self.buf.len() as u32;
        let len = slice.len() as u16;
        self.buf.push_str(slice);
        let id = self.spans.len() as u32;
        self.spans.push((offset, len));
        self.lookup.insert(slice.to_string(), id);
        id
    }

    #[inline]
    pub fn get(&self, sym: u32) -> &str {
        if let Some(&(offset, len)) = self.spans.get(sym as usize) {
            let start = offset as usize;
            let end = start + len as usize;
            &self.buf[start..end]
        } else {
            ""
        }
    }

    pub fn len(&self) -> usize {
        self.spans.len()
    }

    pub fn is_empty(&self) -> bool {
        self.spans.is_empty()
    }

    pub fn bytes_used(&self) -> usize {
        self.buf.len() + self.spans.len() * std::mem::size_of::<(u32, u16)>()
    }

    pub fn rebuild_lookup(&mut self) {
        self.lookup.clear();
        self.lookup.reserve(self.spans.len());
        for (idx, &(offset, len)) in self.spans.iter().enumerate() {
            let start = offset as usize;
            let end = start + len as usize;
            self.lookup.insert(self.buf[start..end].to_string(), idx as u32);
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtStat {
    pub ext_id: u16,
    pub extension: String,
    pub logical_size: u64,
    pub allocated_size: u64,
    pub file_count: u64,
    /// Packed `0xRRGGBB` harmonious color matching the WebGL2 treemap.
    pub color: u32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ScanMethod {
    MftTurbo,
    UsnDelta,
    ParallelWin32,
    FolderScan,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GhostBreakdown {
    pub total_volume_bytes: u64,
    pub total_used_bytes: u64,
    pub scanned_logical_bytes: u64,
    pub scanned_allocated_bytes: u64,
    pub vss_bytes: u64,
    pub compressed_saved_bytes: u64,
    pub sparse_saved_bytes: u64,
    pub hardlink_saved_bytes: u64,
    pub system_unattributed_bytes: u64,
    pub locked_entries: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VolumeInfo {
    pub id: String,
    pub root_path: String,
    pub label: String,
    pub fs_type: String,
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub used_bytes: u64,
    pub cluster_size: u32,
    pub supports_mft: bool,
    pub volume_guid: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SortField {
    Allocated,
    Logical,
    Name,
    Files,
    Modified,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SortOrder {
    Asc,
    Desc,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EntryDto {
    pub id: u32,
    pub parent: u32,
    pub name: String,
    pub extension: String,
    pub is_dir: bool,
    pub flags: u16,
    pub logical_size: u64,
    pub allocated_size: u64,
    pub file_count: u32,
    pub mtime_secs: i64,
    pub percent_of_parent: f32,
    pub color: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChildrenPage {
    pub parent_id: u32,
    pub total: usize,
    pub offset: usize,
    pub entries: Vec<EntryDto>,
}

/// Curated harmonious palette for dark/glass UIs (never garish neon).
pub fn ext_color(ext: &str) -> u32 {
    match ext {
        "" => 0x52525b,
        // Video
        "mp4" | "mkv" | "avi" | "mov" | "webm" | "wmv" | "flv" => 0x7c6cf0,
        // Audio
        "mp3" | "wav" | "flac" | "ogg" | "aac" | "m4a" | "opus" => 0x4ea8de,
        // Images
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" | "bmp" | "ico" | "raw" | "psd" => 0x38bdf8,
        // Archives & disk images
        "zip" | "7z" | "rar" | "tar" | "gz" | "zst" | "xz" | "iso" | "img" | "vhdx" | "vhd" => {
            0xf59e0b
        }
        // Binaries / executables
        "exe" | "dll" | "sys" | "msi" | "lib" | "pdb" | "so" | "dylib" => 0xf43f5e,
        // Documents
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "md" => 0x10b981,
        // Code & config
        "rs" | "ts" | "tsx" | "js" | "jsx" | "py" | "c" | "cpp" | "h" | "cs" | "go" | "java"
        | "json" | "toml" | "yaml" | "yml" | "xml" | "html" | "css" | "sql" => 0x14b8a6,
        // Databases & game packs
        "db" | "sqlite" | "sqlite3" | "pak" | "bin" | "dat" | "cache" => 0x8b5cf6,
        // Logs & temp
        "log" | "tmp" | "bak" | "old" | "dmp" => 0x94a3b8,
        // Deterministic pleasant HSL-ish hash for unknown extensions
        other => {
            let mut h: u32 = 2166136261;
            for b in other.bytes() {
                h ^= b as u32;
                h = h.wrapping_mul(16777619);
            }
            let r = 85 + ((h & 0x7f) % 120);
            let g = 90 + (((h >> 8) & 0x7f) % 120);
            let b = 110 + (((h >> 16) & 0x7f) % 125);
            (r << 16) | (g << 8) | b
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VolumeSnapshot {
    pub root_path: String,
    pub volume_guid: String,
    pub scan_method: ScanMethod,
    pub scan_duration_ms: u64,
    pub scanned_at_secs: i64,
    pub usn_journal_id: u64,
    pub last_usn: i64,
    pub cluster_size: u32,
    pub nodes: Vec<FileNode>,
    pub strings: StringInterner,
    pub ext_names: Vec<String>,
    #[serde(skip)]
    pub ext_lookup: FxHashMap<String, u16>,
    pub ext_stats: Vec<ExtStat>,
    pub ghost: GhostBreakdown,
}

impl VolumeSnapshot {
    pub fn new(root_path: String, volume_guid: String, cluster_size: u32) -> Self {
        let mut strings = StringInterner::new();
        let root_sym = strings.intern(&root_path);
        let mut ext_lookup = FxHashMap::default();
        ext_lookup.insert(String::new(), NO_EXT);

        let root_node = FileNode {
            parent: INVALID_NODE,
            first_child: INVALID_NODE,
            next_sibling: INVALID_NODE,
            name_sym: root_sym,
            ext_id: NO_EXT,
            flags: NodeFlags::DIR,
            logical_size: 0,
            allocated_size: 0,
            file_count: 0,
            mtime_secs: 0,
        };

        Self {
            root_path,
            volume_guid,
            scan_method: ScanMethod::ParallelWin32,
            scan_duration_ms: 0,
            scanned_at_secs: 0,
            usn_journal_id: 0,
            last_usn: 0,
            cluster_size: cluster_size.max(512),
            nodes: vec![root_node],
            strings,
            ext_names: vec![String::new()],
            ext_lookup,
            ext_stats: Vec::new(),
            ghost: GhostBreakdown::default(),
        }
    }

    pub fn intern_ext(&mut self, file_name: &str) -> u16 {
        let ext = match file_name.rsplit_once('.') {
            Some((prefix, ext)) if !prefix.is_empty() && !ext.is_empty() && ext.len() <= 16 => {
                ext.to_ascii_lowercase()
            }
            _ => return NO_EXT,
        };
        if let Some(&id) = self.ext_lookup.get(&ext) {
            return id;
        }
        if self.ext_names.len() >= u16::MAX as usize {
            return NO_EXT;
        }
        let id = self.ext_names.len() as u16;
        self.ext_names.push(ext.clone());
        self.ext_lookup.insert(ext, id);
        id
    }

    pub fn add_node(
        &mut self,
        parent: u32,
        name: &str,
        flags: u16,
        logical_size: u64,
        allocated_size: u64,
        mtime_secs: i64,
    ) -> u32 {
        let name_sym = self.strings.intern(name);
        let ext_id = if (flags & NodeFlags::DIR) != 0 {
            NO_EXT
        } else {
            self.intern_ext(name)
        };
        let file_count = if (flags & NodeFlags::DIR) != 0 { 0 } else { 1 };
        let id = self.nodes.len() as u32;
        let sibling = self
            .nodes
            .get(parent as usize)
            .map(|p| p.first_child)
            .unwrap_or(INVALID_NODE);

        self.nodes.push(FileNode {
            parent,
            first_child: INVALID_NODE,
            next_sibling: sibling,
            name_sym,
            ext_id,
            flags,
            logical_size,
            allocated_size,
            file_count,
            mtime_secs,
        });

        if let Some(p) = self.nodes.get_mut(parent as usize) {
            p.first_child = id;
        }
        id
    }

    pub fn rebuild_caches(&mut self) {
        self.strings.rebuild_lookup();
        self.ext_lookup.clear();
        for (i, ext) in self.ext_names.iter().enumerate() {
            self.ext_lookup.insert(ext.clone(), i as u16);
        }
    }

    /// Recomputes directory totals and extension statistics in bottom-up iterative order
    /// (zero recursion to avoid stack overflows on deep trees).
    pub fn recompute_aggregates(&mut self) {
        let n = self.nodes.len();
        if n == 0 {
            return;
        }

        // Reset directory aggregates.
        for node in &mut self.nodes {
            if node.is_dir() {
                node.logical_size = 0;
                node.allocated_size = 0;
                node.file_count = 0;
            }
        }

        // Compute iterative post-order traversal starting from root (0).
        let mut order = Vec::with_capacity(n);
        let mut stack = Vec::with_capacity(256);
        stack.push(0u32);
        while let Some(id) = stack.pop() {
            order.push(id);
            let mut child = self.nodes[id as usize].first_child;
            while child != INVALID_NODE {
                let c_node = self.nodes[child as usize];
                if c_node.is_dir() {
                    stack.push(child);
                }
                child = c_node.next_sibling;
            }
        }

        // Accumulate extension stats while iterating files.
        let mut ext_logical = vec![0u64; self.ext_names.len()];
        let mut ext_allocated = vec![0u64; self.ext_names.len()];
        let mut ext_count = vec![0u64; self.ext_names.len()];

        // Process directories bottom-up.
        for &dir_id in order.iter().rev() {
            let mut sum_log = 0u64;
            let mut sum_alloc = 0u64;
            let mut sum_files = 0u32;
            let mut latest_mtime = self.nodes[dir_id as usize].mtime_secs;

            let mut child = self.nodes[dir_id as usize].first_child;
            while child != INVALID_NODE {
                let c = self.nodes[child as usize];
                sum_log = sum_log.saturating_add(c.logical_size);
                sum_alloc = sum_alloc.saturating_add(c.allocated_size);
                sum_files = sum_files.saturating_add(c.file_count);
                if c.mtime_secs > latest_mtime {
                    latest_mtime = c.mtime_secs;
                }
                if !c.is_dir() {
                    let eid = c.ext_id as usize;
                    if eid < ext_logical.len() {
                        ext_logical[eid] = ext_logical[eid].saturating_add(c.logical_size);
                        ext_allocated[eid] = ext_allocated[eid].saturating_add(c.allocated_size);
                        ext_count[eid] = ext_count[eid].saturating_add(1);
                    }
                }
                child = c.next_sibling;
            }

            let d = &mut self.nodes[dir_id as usize];
            d.logical_size = sum_log;
            d.allocated_size = sum_alloc;
            d.file_count = sum_files;
            d.mtime_secs = latest_mtime;
        }

        let mut stats = Vec::with_capacity(self.ext_names.len());
        for (i, ext) in self.ext_names.iter().enumerate() {
            if ext_count[i] == 0 {
                continue;
            }
            stats.push(ExtStat {
                ext_id: i as u16,
                extension: if ext.is_empty() {
                    "(no ext)".to_string()
                } else {
                    format!(".{ext}")
                },
                logical_size: ext_logical[i],
                allocated_size: ext_allocated[i],
                file_count: ext_count[i],
                color: ext_color(ext),
            });
        }
        stats.sort_unstable_by(|a, b| b.allocated_size.cmp(&a.allocated_size));
        self.ext_stats = stats;

        // Update scanned totals inside ghost breakdown.
        let root = self.nodes[0];
        self.ghost.scanned_logical_bytes = root.logical_size;
        self.ghost.scanned_allocated_bytes = root.allocated_size;
        let known_used = root
            .allocated_size
            .saturating_add(self.ghost.vss_bytes);
        self.ghost.system_unattributed_bytes = self
            .ghost
            .total_used_bytes
            .saturating_sub(known_used);
    }

    pub fn node_name(&self, id: u32) -> &str {
        self.nodes
            .get(id as usize)
            .map(|n| self.strings.get(n.name_sym))
            .unwrap_or("")
    }

    pub fn node_ext(&self, id: u32) -> &str {
        self.nodes
            .get(id as usize)
            .and_then(|n| self.ext_names.get(n.ext_id as usize))
            .map(|s| s.as_str())
            .unwrap_or("")
    }

    pub fn full_path(&self, id: u32) -> String {
        if id == 0 || id as usize >= self.nodes.len() {
            return self.root_path.clone();
        }
        let mut parts = Vec::new();
        let mut cur = id;
        while cur != INVALID_NODE && cur != 0 {
            let n = self.nodes[cur as usize];
            parts.push(self.strings.get(n.name_sym));
            cur = n.parent;
        }
        parts.reverse();
        let mut out = self.root_path.trim_end_matches(['\\', '/']).to_string();
        for part in parts {
            out.push('\\');
            out.push_str(part);
        }
        out
    }

    pub fn breadcrumbs(&self, id: u32) -> Vec<(u32, String)> {
        let mut chain = Vec::new();
        let mut cur = if (id as usize) < self.nodes.len() {
            id
        } else {
            0
        };
        while cur != INVALID_NODE {
            let name = self.node_name(cur).to_string();
            chain.push((cur, name));
            cur = self.nodes[cur as usize].parent;
        }
        chain.reverse();
        chain
    }

    pub fn children_page(
        &self,
        parent_id: u32,
        offset: usize,
        limit: usize,
        sort_by: SortField,
        sort_order: SortOrder,
        ext_filter: Option<&str>,
    ) -> ChildrenPage {
        let Some(parent) = self.nodes.get(parent_id as usize) else {
            return ChildrenPage {
                parent_id,
                total: 0,
                offset,
                entries: Vec::new(),
            };
        };

        let ext_filter_id = ext_filter.and_then(|raw| {
            let cleaned = raw.trim().trim_start_matches('.').to_ascii_lowercase();
            if cleaned == "(no ext)" || cleaned.is_empty() {
                Some(NO_EXT)
            } else {
                self.ext_lookup.get(&cleaned).copied()
            }
        });

        let mut ids = Vec::new();
        let mut child = parent.first_child;
        while child != INVALID_NODE {
            let c = self.nodes[child as usize];
            if let Some(target_ext) = ext_filter_id {
                if !c.is_dir() && c.ext_id != target_ext {
                    child = c.next_sibling;
                    continue;
                }
            }
            ids.push(child);
            child = c.next_sibling;
        }

        ids.sort_unstable_by(|&a, &b| {
            let na = &self.nodes[a as usize];
            let nb = &self.nodes[b as usize];
            let ord = match sort_by {
                SortField::Allocated => na.allocated_size.cmp(&nb.allocated_size),
                SortField::Logical => na.logical_size.cmp(&nb.logical_size),
                SortField::Files => na.file_count.cmp(&nb.file_count),
                SortField::Modified => na.mtime_secs.cmp(&nb.mtime_secs),
                SortField::Name => self
                    .strings
                    .get(na.name_sym)
                    .to_ascii_lowercase()
                    .cmp(&self.strings.get(nb.name_sym).to_ascii_lowercase()),
            };
            let ordered = match sort_order {
                SortOrder::Asc => ord,
                SortOrder::Desc => ord.reverse(),
            };
            ordered.then_with(|| nb.is_dir().cmp(&na.is_dir()))
        });

        let total = ids.len();
        let parent_alloc = parent.allocated_size.max(1) as f64;
        let entries = ids
            .into_iter()
            .skip(offset)
            .take(limit)
            .map(|id| self.to_dto(id, parent_alloc))
            .collect();

        ChildrenPage {
            parent_id,
            total,
            offset,
            entries,
        }
    }

    pub fn search(
        &self,
        query: &str,
        limit: usize,
        ext_filter: Option<&str>,
        min_bytes: u64,
    ) -> Vec<EntryDto> {
        self.search_filtered(query, limit, ext_filter, min_bytes, 0, false)
    }

    pub fn search_filtered(
        &self,
        query: &str,
        limit: usize,
        ext_filter: Option<&str>,
        min_bytes: u64,
        older_than_secs: i64,
        empty_dirs_only: bool,
    ) -> Vec<EntryDto> {
        let q = query.trim().to_ascii_lowercase();
        let ext_filter_id = ext_filter.and_then(|raw| {
            let cleaned = raw.trim().trim_start_matches('.').to_ascii_lowercase();
            if cleaned.is_empty() {
                None
            } else if cleaned == "(no ext)" {
                Some(NO_EXT)
            } else {
                self.ext_lookup.get(&cleaned).copied()
            }
        });

        let mut matches = Vec::new();
        let root_alloc = self.nodes.first().map(|n| n.allocated_size.max(1)).unwrap_or(1) as f64;
        for (idx, node) in self.nodes.iter().enumerate().skip(1) {
            if empty_dirs_only {
                if !node.is_dir() || node.file_count != 0 || node.first_child != INVALID_NODE {
                    continue;
                }
            } else if node.allocated_size < min_bytes {
                continue;
            }
            if older_than_secs > 0 && (node.mtime_secs <= 0 || node.mtime_secs > older_than_secs) {
                continue;
            }
            if let Some(target_ext) = ext_filter_id {
                if node.is_dir() || node.ext_id != target_ext {
                    continue;
                }
            }
            if !q.is_empty() {
                let name = self.strings.get(node.name_sym);
                if !name.to_ascii_lowercase().contains(&q) {
                    continue;
                }
            }
            matches.push(idx as u32);
        }

        matches.sort_unstable_by(|&a, &b| {
            self.nodes[b as usize]
                .allocated_size
                .cmp(&self.nodes[a as usize].allocated_size)
        });

        matches
            .into_iter()
            .take(limit)
            .map(|id| {
                let mut dto = self.to_dto(id, root_alloc);
                dto.name = self.full_path(id);
                dto
            })
            .collect()
    }

    pub fn top_files(&self, limit: usize) -> Vec<EntryDto> {
        let root_alloc = self.nodes.first().map(|n| n.allocated_size.max(1)).unwrap_or(1) as f64;
        let mut files: Vec<u32> = self
            .nodes
            .iter()
            .enumerate()
            .skip(1)
            .filter_map(|(i, n)| if n.is_dir() { None } else { Some(i as u32) })
            .collect();
        files.sort_unstable_by(|&a, &b| {
            self.nodes[b as usize]
                .allocated_size
                .cmp(&self.nodes[a as usize].allocated_size)
        });
        files
            .into_iter()
            .take(limit)
            .map(|id| {
                let mut dto = self.to_dto(id, root_alloc);
                dto.name = self.full_path(id);
                dto
            })
            .collect()
    }

    pub fn to_dto(&self, id: u32, parent_alloc: f64) -> EntryDto {
        let n = self.nodes[id as usize];
        let ext = self.node_ext(id);
        let pct = if parent_alloc > 0.0 {
            ((n.allocated_size as f64 / parent_alloc) * 100.0).clamp(0.0, 100.0) as f32
        } else {
            0.0
        };
        EntryDto {
            id,
            parent: n.parent,
            name: self.strings.get(n.name_sym).to_string(),
            extension: ext.to_string(),
            is_dir: n.is_dir(),
            flags: n.flags,
            logical_size: n.logical_size,
            allocated_size: n.allocated_size,
            file_count: n.file_count,
            mtime_secs: n.mtime_secs,
            percent_of_parent: pct,
            color: if n.is_dir() { 0x3b82f6 } else { ext_color(ext) },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arena_aggregates_and_pagination() {
        let mut snap = VolumeSnapshot::new("C:\\".into(), "test-guid".into(), 4096);
        let docs = snap.add_node(0, "Documents", NodeFlags::DIR, 0, 0, 100);
        snap.add_node(docs, "video.mp4", 0, 1000, 4096, 200);
        snap.add_node(docs, "notes.txt", 0, 500, 4096, 300);
        snap.add_node(0, "archive.zip", 0, 8000, 8192, 150);

        snap.recompute_aggregates();

        assert_eq!(snap.nodes[0].logical_size, 9500);
        assert_eq!(snap.nodes[0].allocated_size, 16384);
        assert_eq!(snap.nodes[0].file_count, 3);
        assert_eq!(snap.nodes[docs as usize].file_count, 2);
        assert_eq!(snap.ext_stats.len(), 3);

        let page = snap.children_page(0, 0, 10, SortField::Allocated, SortOrder::Desc, None);
        assert_eq!(page.total, 2);
        assert_eq!(page.entries[0].name, "Documents");
        assert_eq!(page.entries[1].name, "archive.zip");
    }
}
