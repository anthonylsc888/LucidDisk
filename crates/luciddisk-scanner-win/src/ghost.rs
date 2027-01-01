//! Ghost space analysis: queries Windows VSS shadow storage safely.

use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

/// Returns approximate used VSS shadow copy bytes for the given volume root (e.g. `C:\`).
/// Returns 0 cleanly if VSS is disabled or inaccessible.
pub fn query_vss_used_bytes(root_path: &str) -> u64 {
    let drive = root_path.trim().trim_end_matches(['\\', '/']);
    let mut cmd = Command::new("vssadmin");
    cmd.args(["list", "shadowstorage", &format!("/for={drive}")]);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let Ok(output) = cmd.output() else {
        return 0;
    };
    let text = String::from_utf8_lossy(&output.stdout);
    // Match lines like "Used Shadow Copy Storage space: 12.34 GB" (EN/FR tolerant).
    for line in text.lines() {
        let lower = line.to_ascii_lowercase();
        if lower.contains("used shadow copy storage")
            || lower.contains("utilis")
        {
            if let Some(val) = parse_size_after_colon(line) {
                return val;
            }
        }
    }
    0
}

fn parse_size_after_colon(line: &str) -> Option<u64> {
    let (_, rhs) = line.split_once(':')?;
    let tokens: Vec<&str> = rhs.split_whitespace().collect();
    if tokens.len() < 2 {
        return None;
    }
    let num_str = tokens[0].replace(',', ".").replace('\u{a0}', "");
    let value: f64 = num_str.parse().ok()?;
    let unit = tokens[1].to_ascii_lowercase();
    let mult = if unit.starts_with('t') {
        1024f64.powi(4)
    } else if unit.starts_with('g') {
        1024f64.powi(3)
    } else if unit.starts_with('m') {
        1024f64.powi(2)
    } else if unit.starts_with('k') {
        1024f64
    } else {
        1.0
    };
    Some((value * mult) as u64)
}
