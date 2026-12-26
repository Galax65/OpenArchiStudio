//! Fixed glazing with an independently sized sill and regularly spaced bars.
use super::*;

pub(super) fn divisions(start: &str, end: &str, bar: &str, count: usize) -> Grid {
    let mut grid = Grid::default();
    let mut left = start.to_owned();
    for i in 1..count {
        let next = format!("{start} + (({end}) - ({start}) + {bar}) * {i} / {count}");
        let edge = format!("{next} - {bar}");
        grid.panes.push([left, edge.clone()]);
        grid.bars.push([edge, next.clone()]);
        left = next;
    }
    grid.panes.push([left, end.to_owned()]);
    grid
}

pub(super) fn build(s: &mut Shape, p: &Params, frame: f64, depth: f64, vertical: &str, horizontal: &str) -> Option<()> {
    if !matches!(p.panels.as_slice(), [[0., 0., _, _]])
        || p.get("idivisionmethod") != 2.
        || p.get("iframestylemullion") != 1.
        || p.get("iframestyleleft") != 1.
        || p.get("iframestyleright") != 1.
        || ["gs_fw_side_left", "gs_fw_side_right", "gs_fw_upper"].iter().any(|key| p.get(key) != frame)
    {
        return None;
    }
    let columns = p.get("nhordivision") as usize;
    let rows = p.get("nvertdivmiddle") as usize;
    let bottom = p.get("gs_fw_lower");
    let (bar, gauge) = (p.get("gs_grid_w"), p.get("gs_grid_thk"));
    let (mullion, thickness) = (p.get("gridwidthvert"), p.get("gridthkvert"));
    let glass = p.get("gs_glass_thk");
    if !(1..=32).contains(&columns)
        || !(1..=32).contains(&rows)
        || columns * (rows * 2 - 1) + columns + 3 > openarchistudio_core::object::MAX_FORMS
        || !(bottom > 0.
            && glass > 0.
            && glass <= bar.min(mullion)
            && bar <= gauge
            && gauge <= depth
            && mullion <= thickness
            && thickness <= depth
            && p.get("a") > 2. * frame + mullion * (columns - 1) as f64
            && p.get("b") > frame + bottom + bar * (rows - 1) as f64)
    {
        return None;
    }
    for (name, value) in
        [("SillRail", bottom), ("Glass", glass), ("Bar", bar), ("BarDepth", gauge), ("Mullion", mullion), ("MullionDepth", thickness)]
    {
        s.dims[name] = json!(value);
    }
    s.dims["MullionFinish"] = json!(vertical);
    s.dims["BarFinish"] = json!(horizontal);
    frame_rails(s, "SillRail");
    let x = divisions(A, B, "Mullion", columns);
    let z = divisions("SillRail", TOP, "Bar", rows);
    for [a, b] in &x.bars {
        s.block([a, b], ["SillRail", TOP], [BACK, "FrameFace - Depth + MullionDepth"], "MullionFinish");
    }
    let pane = ["FrameFace - Depth + (Bar - Glass) / 2", "FrameFace - Depth + (Bar + Glass) / 2"];
    for [a, b] in &x.panes {
        for [c, d] in &z.bars {
            s.block([a, b], [c, d], [BACK, "FrameFace - Depth + BarDepth"], "BarFinish");
        }
        for [c, d] in &z.panes {
            s.block([a, b], [c, d], pane, PANEL);
        }
    }
    Some(())
}
