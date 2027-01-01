use luciddisk_core::VolumeInfo;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows_sys::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDiskFreeSpaceW, GetLogicalDrives, GetVolumeInformationW,
    GetVolumeNameForVolumeMountPointW,
};

fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

fn from_wide_null(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

pub fn list_volumes() -> Vec<VolumeInfo> {
    let mask = unsafe { GetLogicalDrives() };
    let mut out = Vec::new();

    for i in 0..26u8 {
        if (mask & (1 << i)) == 0 {
            continue;
        }
        let letter = (b'A' + i) as char;
        let root = format!("{letter}:\\");
        let w_root = to_wide_null(&root);

        let mut free_avail: u64 = 0;
        let mut total_bytes: u64 = 0;
        let mut total_free: u64 = 0;
        let ok_space = unsafe {
            GetDiskFreeSpaceExW(
                w_root.as_ptr(),
                &mut free_avail,
                &mut total_bytes,
                &mut total_free,
            )
        };
        if ok_space == 0 || total_bytes == 0 {
            continue;
        }

        let mut label_buf = [0u16; 260];
        let mut fs_buf = [0u16; 64];
        let mut serial: u32 = 0;
        let mut max_comp: u32 = 0;
        let mut flags: u32 = 0;
        let _ = unsafe {
            GetVolumeInformationW(
                w_root.as_ptr(),
                label_buf.as_mut_ptr(),
                label_buf.len() as u32,
                &mut serial,
                &mut max_comp,
                &mut flags,
                fs_buf.as_mut_ptr(),
                fs_buf.len() as u32,
            )
        };

        let mut sectors_per_cluster: u32 = 8;
        let mut bytes_per_sector: u32 = 512;
        let mut free_clusters: u32 = 0;
        let mut total_clusters: u32 = 0;
        let _ = unsafe {
            GetDiskFreeSpaceW(
                w_root.as_ptr(),
                &mut sectors_per_cluster,
                &mut bytes_per_sector,
                &mut free_clusters,
                &mut total_clusters,
            )
        };
        let cluster_size = (sectors_per_cluster * bytes_per_sector).max(512);

        let mut guid_buf = [0u16; 128];
        let ok_guid = unsafe {
            GetVolumeNameForVolumeMountPointW(
                w_root.as_ptr(),
                guid_buf.as_mut_ptr(),
                guid_buf.len() as u32,
            )
        };
        let volume_guid = if ok_guid != 0 {
            from_wide_null(&guid_buf)
        } else {
            format!("vol_{letter}_{serial:08X}")
        };

        let label = from_wide_null(&label_buf);
        let fs_type = from_wide_null(&fs_buf);
        let supports_mft = fs_type.eq_ignore_ascii_case("NTFS");
        let used_bytes = total_bytes.saturating_sub(total_free);

        out.push(VolumeInfo {
            id: letter.to_string(),
            root_path: root,
            label: if label.is_empty() {
                format!("Local Disk ({letter}:)")
            } else {
                label
            },
            fs_type: if fs_type.is_empty() {
                "Unknown".into()
            } else {
                fs_type
            },
            total_bytes,
            free_bytes: total_free,
            used_bytes,
            cluster_size,
            supports_mft,
            volume_guid,
        });
    }

    out
}
