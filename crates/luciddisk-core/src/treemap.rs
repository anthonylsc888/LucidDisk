use crate::arena::{ext_color, VolumeSnapshot, INVALID_NODE, NO_EXT};

/// Single rectangle emitted for the WebGL2 Treemap.
/// Packed tightly into 28 bytes (7 x 32-bit values) for zero-JSON binary IPC.
#[derive(Debug, Clone, Copy)]
pub struct TreemapRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub color: u32,
    pub node_id: u32,
    pub depth: u32,
}

#[derive(Debug, Clone, Copy)]
struct ChildWeight {
    id: u32,
    value: f64,
}

/// Computes an iterative Squarified Treemap layout starting at `root_id`.
/// Only rectangles with area >= `min_px * min_px` and dimensions >= `min_px` are emitted,
/// keeping rendering locked at 60–120 FPS even on multi-million file volumes.
pub fn compute_treemap(
    snap: &VolumeSnapshot,
    root_id: u32,
    width: f32,
    height: f32,
    max_depth: u32,
    ext_filter: Option<&str>,
    max_rects: usize,
) -> Vec<TreemapRect> {
    if snap.nodes.is_empty() || root_id as usize >= snap.nodes.len() || width <= 2.0 || height <= 2.0 {
        return Vec::new();
    }

    let ext_filter_id = ext_filter.and_then(|raw| {
        let cleaned = raw.trim().trim_start_matches('.').to_ascii_lowercase();
        if cleaned.is_empty() {
            None
        } else if cleaned == "(no ext)" {
            Some(NO_EXT)
        } else {
            snap.ext_lookup.get(&cleaned).copied()
        }
    });

    let mut out = Vec::with_capacity(max_rects.min(8192));
    // Stack of (node_id, x, y, w, h, depth)
    let mut stack: Vec<(u32, f32, f32, f32, f32, u32)> = vec![(root_id, 0.0, 0.0, width, height, 0)];
    let min_dim = 2.0f32;

    while let Some((dir_id, x, y, w, h, depth)) = stack.pop() {
        if out.len() >= max_rects {
            break;
        }
        let dir_node = snap.nodes[dir_id as usize];
        if !dir_node.is_dir() {
            let ext = snap.node_ext(dir_id);
            out.push(TreemapRect {
                x,
                y,
                w,
                h,
                color: ext_color(ext),
                node_id: dir_id,
                depth,
            });
            continue;
        }

        let mut items = Vec::new();
        let mut child = dir_node.first_child;
        let mut total = 0.0f64;
        while child != INVALID_NODE {
            let c = snap.nodes[child as usize];
            if c.allocated_size > 0 {
                if let Some(target_ext) = ext_filter_id {
                    if !c.is_dir() && c.ext_id != target_ext {
                        child = c.next_sibling;
                        continue;
                    }
                }
                let val = c.allocated_size as f64;
                items.push(ChildWeight { id: child, value: val });
                total += val;
            }
            child = c.next_sibling;
        }

        if items.is_empty() || total <= 0.0 {
            continue;
        }

        items.sort_unstable_by(|a, b| b.value.partial_cmp(&a.value).unwrap_or(std::cmp::Ordering::Equal));

        // Slight inner margin for visual hierarchy on parent folders.
        let pad = if depth > 0 && w > 12.0 && h > 12.0 { 1.0 } else { 0.0 };
        let ix = x + pad;
        let iy = y + pad;
        let iw = (w - pad * 2.0).max(0.0);
        let ih = (h - pad * 2.0).max(0.0);

        let placed = squarify(&items, total, ix, iy, iw, ih);
        for (id, rx, ry, rw, rh) in placed {
            if out.len() >= max_rects {
                break;
            }
            if rw < min_dim || rh < min_dim {
                continue;
            }
            let node = snap.nodes[id as usize];
            if node.is_dir() && depth + 1 < max_depth && rw > 18.0 && rh > 18.0 {
                stack.push((id, rx, ry, rw, rh, depth + 1));
            } else {
                let color = if node.is_dir() {
                    0x2e4c78
                } else {
                    ext_color(snap.node_ext(id))
                };
                out.push(TreemapRect {
                    x: rx,
                    y: ry,
                    w: rw,
                    h: rh,
                    color,
                    node_id: id,
                    depth: depth + 1,
                });
            }
        }
    }

    out
}

fn squarify(
    items: &[ChildWeight],
    total: f64,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
) -> Vec<(u32, f32, f32, f32, f32)> {
    let mut results = Vec::with_capacity(items.len());
    let mut rx = x as f64;
    let mut ry = y as f64;
    let mut rw = w as f64;
    let mut rh = h as f64;
    let mut remaining = total;
    let mut i = 0;

    while i < items.len() && rw > 0.5 && rh > 0.5 && remaining > 0.0 {
        let short_side = rw.min(rh);
        let scale = (rw * rh) / remaining;
        let mut row_sum = 0.0f64;
        let mut best_worst = f64::INFINITY;
        let mut row_end = i;

        for (j, item) in items.iter().enumerate().skip(i) {
            let new_sum = row_sum + item.value;
            let s2 = short_side * short_side;
            let area_sum = new_sum * scale;
            let first_area = items[i].value * scale;
            let last_area = item.value * scale;
            let worst = worst_ratio(first_area, last_area, area_sum, s2);
            if j > i && worst > best_worst {
                break;
            }
            best_worst = worst;
            row_sum = new_sum;
            row_end = j + 1;
        }

        let row_area = row_sum * scale;
        if rw >= rh {
            // Layout vertically in a column of width `col_w`.
            let col_w = (row_area / rh).clamp(0.0, rw);
            let mut cy = ry;
            for item in &items[i..row_end] {
                let frac = if row_sum > 0.0 { item.value / row_sum } else { 0.0 };
                let ch = (rh * frac).max(0.0);
                results.push((item.id, rx as f32, cy as f32, col_w as f32, ch as f32));
                cy += ch;
            }
            rx += col_w;
            rw -= col_w;
        } else {
            // Layout horizontally in a row of height `row_h`.
            let row_h = (row_area / rw).clamp(0.0, rh);
            let mut cx = rx;
            for item in &items[i..row_end] {
                let frac = if row_sum > 0.0 { item.value / row_sum } else { 0.0 };
                let cw = (rw * frac).max(0.0);
                results.push((item.id, cx as f32, ry as f32, cw as f32, row_h as f32));
                cx += cw;
            }
            ry += row_h;
            rh -= row_h;
        }

        remaining -= row_sum;
        i = row_end;
    }

    results
}

#[inline]
fn worst_ratio(max_area: f64, min_area: f64, sum_area: f64, side_sq: f64) -> f64 {
    if min_area <= 0.0 || sum_area <= 0.0 || side_sq <= 0.0 {
        return f64::INFINITY;
    }
    let s_sum = sum_area * sum_area;
    let r1 = (side_sq * max_area) / s_sum;
    let r2 = s_sum / (side_sq * min_area);
    r1.max(r2)
}

/// Packs rectangles into a flat little-endian binary buffer (zero JSON overhead).
/// Header: `[count: u32, width: f32, height: f32, reserved: u32]` (16 bytes)
/// Per rect (28 bytes): `[x: f32, y: f32, w: f32, h: f32, color: u32, node_id: u32, depth: u32]`
pub fn pack_treemap_binary(rects: &[TreemapRect], width: f32, height: f32) -> Vec<u8> {
    let mut buf = Vec::with_capacity(16 + rects.len() * 28);
    buf.extend_from_slice(&(rects.len() as u32).to_le_bytes());
    buf.extend_from_slice(&width.to_le_bytes());
    buf.extend_from_slice(&height.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    for r in rects {
        buf.extend_from_slice(&r.x.to_le_bytes());
        buf.extend_from_slice(&r.y.to_le_bytes());
        buf.extend_from_slice(&r.w.to_le_bytes());
        buf.extend_from_slice(&r.h.to_le_bytes());
        buf.extend_from_slice(&r.color.to_le_bytes());
        buf.extend_from_slice(&r.node_id.to_le_bytes());
        buf.extend_from_slice(&r.depth.to_le_bytes());
    }
    buf
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arena::NodeFlags;

    #[test]
    fn treemap_rects_stay_within_bounds() {
        let mut snap = VolumeSnapshot::new("D:\\".into(), "guid".into(), 4096);
        let a = snap.add_node(0, "Games", NodeFlags::DIR, 0, 0, 0);
        snap.add_node(a, "big.pak", 0, 50_000, 53_248, 0);
        snap.add_node(a, "small.txt", 0, 500, 4_096, 0);
        snap.add_node(0, "movie.mkv", 0, 100_000, 102_400, 0);
        snap.recompute_aggregates();

        let rects = compute_treemap(&snap, 0, 1000.0, 500.0, 4, None, 10_000);
        assert!(!rects.is_empty());
        for r in &rects {
            assert!(r.x >= -0.5 && r.y >= -0.5);
            assert!(r.w > 0.0 && r.h > 0.0);
            assert!(r.x + r.w <= 1000.5 && r.y + r.h <= 500.5);
        }

        let bin = pack_treemap_binary(&rects, 1000.0, 500.0);
        assert_eq!(bin.len(), 16 + rects.len() * 28);
    }
}
