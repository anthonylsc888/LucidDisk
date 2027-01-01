pub mod dev_caches;
pub mod duplicates;
pub mod safety;

pub use dev_caches::{detect_dev_caches, CacheCategory, CacheSafety, DevCacheItem};
pub use duplicates::{find_duplicates, DuplicateGroup, DuplicateReport};
pub use safety::{
    build_dry_run, execute_clean, is_protected_path, load_history, CleanActionMode, CleanHistoryItem,
    CleanPlan, CleanPlanItem, CleanResult,
};
