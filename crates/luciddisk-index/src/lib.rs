//! Persistent binary snapshot index (`LDK1`) compressed with pure-Rust LZ4
//! and verified with a trailing BLAKE3 checksum.

use std::fs;
use std::path::{Path, PathBuf};

use luciddisk_core::VolumeSnapshot;

const MAGIC: &[u8; 4] = b"LDK1";
const VERSION: u32 = 1;

#[derive(Debug, thiserror::Error)]
pub enum IndexError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid index magic or version")]
    InvalidFormat,
    #[error("index checksum mismatch (corrupted cache)")]
    ChecksumMismatch,
    #[error("decompression error: {0}")]
    Decompress(String),
    #[error("serialization error: {0}")]
    Serde(#[from] serde_json::Error),
}

pub fn index_file_path(cache_dir: &Path, volume_guid: &str) -> PathBuf {
    let safe: String = volume_guid
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' })
        .collect();
    cache_dir.join(format!("{safe}.ldk"))
}

pub fn save_snapshot(cache_dir: &Path, snap: &VolumeSnapshot) -> Result<PathBuf, IndexError> {
    fs::create_dir_all(cache_dir)?;
    let target = index_file_path(cache_dir, &snap.volume_guid);
    let tmp = target.with_extension("ldk.tmp");

    let json = serde_json::to_vec(snap)?;
    let compressed = lz4_flex::compress_prepend_size(&json);

    let mut buf = Vec::with_capacity(8 + compressed.len() + 32);
    buf.extend_from_slice(MAGIC);
    buf.extend_from_slice(&VERSION.to_le_bytes());
    buf.extend_from_slice(&compressed);
    let hash = blake3::hash(&buf);
    buf.extend_from_slice(hash.as_bytes());

    fs::write(&tmp, &buf)?;
    fs::rename(&tmp, &target)?;
    Ok(target)
}

pub fn load_snapshot(cache_dir: &Path, volume_guid: &str) -> Result<Option<VolumeSnapshot>, IndexError> {
    let target = index_file_path(cache_dir, volume_guid);
    if !target.exists() {
        return Ok(None);
    }
    let bytes = fs::read(&target)?;
    if bytes.len() < 8 + 32 {
        return Err(IndexError::InvalidFormat);
    }
    if &bytes[0..4] != MAGIC {
        return Err(IndexError::InvalidFormat);
    }
    let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    if version != VERSION {
        return Err(IndexError::InvalidFormat);
    }

    let split = bytes.len() - 32;
    let payload = &bytes[..split];
    let stored_hash = &bytes[split..];
    let actual_hash = blake3::hash(payload);
    if actual_hash.as_bytes() != stored_hash {
        return Err(IndexError::ChecksumMismatch);
    }

    let raw = lz4_flex::decompress_size_prepended(&payload[8..])
        .map_err(|e| IndexError::Decompress(e.to_string()))?;
    let mut snap: VolumeSnapshot = serde_json::from_slice(&raw)?;
    snap.rebuild_caches();
    Ok(Some(snap))
}

#[cfg(test)]
mod tests {
    use super::*;
    use luciddisk_core::NodeFlags;

    #[test]
    fn round_trip_and_corruption_detection() {
        let dir = std::env::temp_dir().join("luciddisk_index_test");
        let _ = fs::remove_dir_all(&dir);

        let mut snap = VolumeSnapshot::new("C:\\".into(), "vol-1234".into(), 4096);
        let d = snap.add_node(0, "TestDir", NodeFlags::DIR, 0, 0, 10);
        snap.add_node(d, "hello.rs", 0, 128, 4096, 20);
        snap.recompute_aggregates();

        let path = save_snapshot(&dir, &snap).expect("save");
        let loaded = load_snapshot(&dir, "vol-1234").expect("load").expect("some");
        assert_eq!(loaded.nodes.len(), 3);
        assert_eq!(loaded.nodes[0].logical_size, 128);

        // Flip one byte to verify BLAKE3 integrity guard.
        let mut raw = fs::read(&path).unwrap();
        raw[10] ^= 0xFF;
        fs::write(&path, &raw).unwrap();
        assert!(matches!(
            load_snapshot(&dir, "vol-1234"),
            Err(IndexError::ChecksumMismatch)
        ));

        let _ = fs::remove_dir_all(&dir);
    }
}
