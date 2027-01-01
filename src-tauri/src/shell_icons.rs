

use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::sync::{Mutex, OnceLock};

use windows_sys::Win32::Graphics::Gdi::{
    DeleteObject, GetDC, GetDIBits, ReleaseDC, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
};
use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};
use windows_sys::Win32::UI::Shell::{
    SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_SMALLICON, SHGFI_USEFILEATTRIBUTES,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, ICONINFO};

static ICON_CACHE: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();

fn cache() -> &'static Mutex<HashMap<String, String>> {
    ICON_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((input.len() + 2) / 3 * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn extract_icon_data_url(key: &str) -> Option<String> {
    let (sample_name, attrs) = if key == "__dir__" {
        ("folder".to_string(), FILE_ATTRIBUTE_DIRECTORY)
    } else if key == "__file__" {
        ("file".to_string(), FILE_ATTRIBUTE_NORMAL)
    } else {
        (format!("file.{key}"), FILE_ATTRIBUTE_NORMAL)
    };

    let w_name = to_wide_null(&sample_name);
    let mut shfi: SHFILEINFOW = unsafe { std::mem::zeroed() };
    let res = unsafe {
        SHGetFileInfoW(
            w_name.as_ptr(),
            attrs,
            &mut shfi,
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_SMALLICON | SHGFI_USEFILEATTRIBUTES,
        )
    };
    if res == 0 || shfi.hIcon.is_null() {
        return None;
    }

    let hicon = shfi.hIcon;
    let mut info: ICONINFO = unsafe { std::mem::zeroed() };
    let ok_info = unsafe { GetIconInfo(hicon, &mut info) };
    if ok_info == 0 {
        unsafe { DestroyIcon(hicon) };
        return None;
    }

    const W: i32 = 16;
    const H: i32 = 16;
    let mut bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: W,
            biHeight: H,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            biSizeImage: (W * H * 4) as u32,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        },
        bmiColors: [unsafe { std::mem::zeroed() }],
    };

    let mut pixels = vec![0u8; (W * H * 4) as usize];
    let hdc = unsafe { GetDC(std::ptr::null_mut()) };
    let lines = unsafe {
        GetDIBits(
            hdc,
            info.hbmColor,
            0,
            H as u32,
            pixels.as_mut_ptr().cast(),
            &mut bmi,
            DIB_RGB_COLORS,
        )
    };

    let has_alpha = pixels.chunks_exact(4).any(|px| px[3] != 0);
    if !has_alpha && !info.hbmMask.is_null() {
        let mut mask_pixels = vec![0u8; (W * H * 4) as usize];
        let mask_lines = unsafe {
            GetDIBits(
                hdc,
                info.hbmMask,
                0,
                H as u32,
                mask_pixels.as_mut_ptr().cast(),
                &mut bmi,
                DIB_RGB_COLORS,
            )
        };
        if mask_lines > 0 {
            for (px, mpx) in pixels.chunks_exact_mut(4).zip(mask_pixels.chunks_exact(4)) {

                px[3] = if mpx[0] > 127 { 0 } else { 255 };
            }
        }
    }

    unsafe {
        ReleaseDC(std::ptr::null_mut(), hdc);
        if !info.hbmColor.is_null() {
            DeleteObject(info.hbmColor);
        }
        if !info.hbmMask.is_null() {
            DeleteObject(info.hbmMask);
        }
        DestroyIcon(hicon);
    }

    if lines == 0 {
        return None;
    }

    const FILE_HEADER_LEN: u32 = 14;
    const V4_HEADER_LEN: u32 = 108;
    const DATA_OFFSET: u32 = FILE_HEADER_LEN + V4_HEADER_LEN;
    let file_size = DATA_OFFSET + pixels.len() as u32;

    let mut bmp = Vec::with_capacity(file_size as usize);

    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&file_size.to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes());
    bmp.extend_from_slice(&DATA_OFFSET.to_le_bytes());

    bmp.extend_from_slice(&V4_HEADER_LEN.to_le_bytes());
    bmp.extend_from_slice(&W.to_le_bytes());
    bmp.extend_from_slice(&H.to_le_bytes());
    bmp.extend_from_slice(&1u16.to_le_bytes());
    bmp.extend_from_slice(&32u16.to_le_bytes());
    bmp.extend_from_slice(&3u32.to_le_bytes());
    bmp.extend_from_slice(&(pixels.len() as u32).to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes());
    bmp.extend_from_slice(&0x00FF_0000u32.to_le_bytes());
    bmp.extend_from_slice(&0x0000_FF00u32.to_le_bytes());
    bmp.extend_from_slice(&0x0000_00FFu32.to_le_bytes());
    bmp.extend_from_slice(&0xFF00_0000u32.to_le_bytes());
    bmp.extend_from_slice(&0x7352_4742u32.to_le_bytes());
    bmp.extend_from_slice(&[0u8; 48]);

    bmp.extend_from_slice(&pixels);
    Some(format!("data:image/bmp;base64,{}", base64_encode(&bmp)))
}

pub fn get_shell_icons_map(keys: Vec<String>) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let mut missing = Vec::new();
    {
        let c = cache().lock().unwrap();
        for k in keys {
            let norm = k.to_ascii_lowercase();
            if let Some(url) = c.get(&norm) {
                out.insert(norm, url.clone());
            } else {
                missing.push(norm);
            }
        }
    }

    if !missing.is_empty() {
        let mut extracted = Vec::new();
        for k in missing {
            if let Some(url) = extract_icon_data_url(&k) {
                extracted.push((k, url));
            }
        }
        let mut c = cache().lock().unwrap();
        for (k, url) in extracted {
            c.insert(k.clone(), url.clone());
            out.insert(k, url);
        }
    }

    out
}
