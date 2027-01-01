export type ScanMethod = "mft_turbo" | "usn_delta" | "parallel_win32" | "folder_scan";
export type SortField = "allocated" | "logical" | "name" | "files" | "modified";
export type SortOrder = "asc" | "desc";
export type CleanActionMode = "recycle_bin" | "permanent";
export type AppTab = "explorer" | "duplicates" | "caches" | "ghost" | "history" | "settings";

export interface VolumeInfo {
  id: string;
  root_path: string;
  label: string;
  fs_type: string;
  total_bytes: number;
  free_bytes: number;
  used_bytes: number;
  cluster_size: number;
  supports_mft: boolean;
  volume_guid: string;
}

export interface GhostBreakdown {
  total_volume_bytes: number;
  total_used_bytes: number;
  scanned_logical_bytes: number;
  scanned_allocated_bytes: number;
  vss_bytes: number;
  compressed_saved_bytes: number;
  sparse_saved_bytes: number;
  hardlink_saved_bytes: number;
  system_unattributed_bytes: number;
  locked_entries: number;
}

export interface ScanSummary {
  root_path: string;
  volume_guid: string;
  scan_method: ScanMethod;
  scan_duration_ms: number;
  total_nodes: number;
  total_files: number;
  total_logical_bytes: number;
  total_allocated_bytes: number;
  ghost: GhostBreakdown;
}

export interface ScanProgressPayload {
  files_seen: number;
  bytes_seen: number;
  locked_seen: number;
  method: ScanMethod;
  active: boolean;
}

export interface ExtStat {
  ext_id: number;
  extension: string;
  logical_size: number;
  allocated_size: number;
  file_count: number;
  color: number;
}

export interface EntryDto {
  id: number;
  parent: number;
  name: string;
  extension: string;
  is_dir: boolean;
  flags: number;
  logical_size: number;
  allocated_size: number;
  file_count: number;
  mtime_secs: number;
  percent_of_parent: number;
  color: number;
}

export interface ChildrenPage {
  parent_id: number;
  total: number;
  offset: number;
  entries: EntryDto[];
}

export interface BreadcrumbItem {
  id: number;
  name: string;
}

export interface DuplicateGroup {
  hash_hex: string;
  size_bytes: number;
  reclaimable_bytes: number;
  paths: string[];
  node_ids: number[];
}

export interface DuplicateReport {
  groups: DuplicateGroup[];
  total_reclaimable_bytes: number;
  total_duplicate_files: number;
  candidates_checked: number;
  duration_ms: number;
}

export type CacheCategory =
  | "node_modules"
  | "rust_target"
  | "python_venv"
  | "python_cache"
  | "gradle_cache"
  | "next_build"
  | "browser_cache"
  | "package_cache"
  | "stale_folder";

export type CacheSafety = "safe" | "rebuildable" | "review";

export interface DevCacheItem {
  node_id: number;
  path: string;
  name: string;
  category: CacheCategory;
  safety: CacheSafety;
  allocated_bytes: number;
  file_count: number;
  mtime_secs: number;
  age_days: number;
}

export interface CleanPlanItem {
  path: string;
  size_bytes: number;
  blocked: boolean;
  reason?: string | null;
}

export interface CleanPlan {
  items: CleanPlanItem[];
  total_reclaimable_bytes: number;
  blocked_count: number;
  allowed_count: number;
}

export interface CleanResult {
  id: string;
  mode: CleanActionMode;
  deleted_count: number;
  failed_count: number;
  freed_bytes: number;
  errors: string[];
}

export interface CleanHistoryItem {
  id: string;
  timestamp_secs: number;
  mode: CleanActionMode;
  paths: string[];
  freed_bytes: number;
  deleted_count: number;
  failed_count: number;
}
