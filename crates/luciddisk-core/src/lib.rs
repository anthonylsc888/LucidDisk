pub mod arena;
pub mod export;
pub mod treemap;

pub use arena::{
    ChildrenPage, EntryDto, ExtStat, FileNode, GhostBreakdown, NodeFlags, ScanMethod, SortField,
    SortOrder, StringInterner, VolumeInfo, VolumeSnapshot, INVALID_NODE, NO_EXT,
};
pub use export::{export_snapshot_csv, export_snapshot_json, export_treemap_svg};
pub use treemap::{compute_treemap, pack_treemap_binary, TreemapRect};

#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("serialization error: {0}")]
    Serde(#[from] serde_json::Error),
    #[error("invalid node id: {0}")]
    InvalidNode(u32),
}
