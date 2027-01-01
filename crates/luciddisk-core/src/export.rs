use std::fmt::Write as _;
use crate::arena::VolumeSnapshot;
use crate::treemap::TreemapRect;
use crate::CoreError;

/// Exports top entries (or all entries up to `max_rows`) as RFC-4180 CSV.
pub fn export_snapshot_csv(snap: &VolumeSnapshot, max_rows: usize) -> String {
    let mut out = String::with_capacity(64 * 1024);
    out.push_str("path,name,extension,is_dir,allocated_bytes,logical_bytes,file_count,mtime_secs\n");
    let count = snap.nodes.len().min(max_rows);
    for id in 0..count {
        let n = snap.nodes[id];
        let path = snap.full_path(id as u32);
        let name = snap.strings.get(n.name_sym);
        let ext = snap.node_ext(id as u32);
        let _ = writeln!(
            out,
            "{},{},{},{},{},{},{},{}",
            csv_escape(&path),
            csv_escape(name),
            csv_escape(ext),
            n.is_dir(),
            n.allocated_size,
            n.logical_size,
            n.file_count,
            n.mtime_secs
        );
    }
    out
}

fn csv_escape(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// Exports summary metadata, ghost space breakdown, and extension stats as pretty JSON.
pub fn export_snapshot_json(snap: &VolumeSnapshot, top_n: usize) -> Result<String, CoreError> {
    #[derive(serde::Serialize)]
    struct Report<'a> {
        root_path: &'a str,
        volume_guid: &'a str,
        scan_method: &'a crate::arena::ScanMethod,
        scan_duration_ms: u64,
        total_nodes: usize,
        ghost: &'a crate::arena::GhostBreakdown,
        extensions: &'a [crate::arena::ExtStat],
        top_entries: Vec<crate::arena::EntryDto>,
    }

    let root_alloc = snap
        .nodes
        .first()
        .map(|n| n.allocated_size.max(1))
        .unwrap_or(1) as f64;
    let mut ids: Vec<u32> = (1..snap.nodes.len() as u32).collect();
    ids.sort_unstable_by(|&a, &b| {
        snap.nodes[b as usize]
            .allocated_size
            .cmp(&snap.nodes[a as usize].allocated_size)
    });
    let top_entries = ids
        .into_iter()
        .take(top_n)
        .map(|id| {
            let mut dto = snap.to_dto(id, root_alloc);
            dto.name = snap.full_path(id);
            dto
        })
        .collect();

    let report = Report {
        root_path: &snap.root_path,
        volume_guid: &snap.volume_guid,
        scan_method: &snap.scan_method,
        scan_duration_ms: snap.scan_duration_ms,
        total_nodes: snap.nodes.len(),
        ghost: &snap.ghost,
        extensions: &snap.ext_stats,
        top_entries,
    };

    Ok(serde_json::to_string_pretty(&report)?)
}

/// Exports the current treemap rectangles as a crisp standalone SVG document.
pub fn export_treemap_svg(
    snap: &VolumeSnapshot,
    rects: &[TreemapRect],
    width: f32,
    height: f32,
) -> String {
    let mut out = String::with_capacity(rects.len() * 96 + 256);
    let _ = writeln!(
        out,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {width} {height}\" width=\"{width}\" height=\"{height}\" style=\"background:#0f0f12;font-family:Inter,Segoe UI,sans-serif\">"
    );
    for r in rects {
        let hex = format!("#{:06x}", r.color & 0x00ff_ffff);
        let name = snap.node_name(r.node_id);
        let _ = writeln!(
            out,
            "<g><title>{}</title><rect x=\"{:.2}\" y=\"{:.2}\" width=\"{:.2}\" height=\"{:.2}\" rx=\"2\" fill=\"{hex}\" fill-opacity=\"0.88\" stroke=\"#0f0f12\" stroke-width=\"1\"/></g>",
            xml_escape(name),
            r.x,
            r.y,
            r.w,
            r.h
        );
    }
    out.push_str("</svg>\n");
    out
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
