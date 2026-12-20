//! Two rows of casements with a divided fanlight. Keep all dimensions
//! relative to the opening, including the seats on the back of each frame.
//! The cell counts describe the topology of this object definition.
use super::*;

const SEAT: &str = "FrameFace - Depth + RebateDepth";
const SECOND: &str = "FrameFace - SecondDepth";
const SASH: &str = "SashFinish";
const GRILLE: &str = "BarFinish";

#[derive(Clone, Copy)]
struct GridSize {
    columns: usize,
    rows: usize,
}

impl GridSize {
    fn read(p: &Params, code: &str) -> Option<Self> {
        let columns = p.get(&format!("vgn_{code}")) as usize;
        let rows = p.get(&format!("hgn_{code}")) as usize;
        (p.get(&format!("imullionstyle_{code}")) == 2. && (1..=12).contains(&columns) && (1..=12).contains(&rows))
            .then_some(Self { columns, rows })
    }

    fn draw(self, s: &mut Shape, [x, u]: [&str; 2], [z, w]: [&str; 2], seat: &str) {
        let leaf = [format!("{seat} - SashDepth"), seat.to_owned()];
        let depth = [leaf[0].as_str(), leaf[1].as_str()];
        let left = format!("{x} + Sash");
        let right = format!("{u} - Sash");
        let bottom = format!("{z} + Sash");
        let head = format!("{w} - Sash");
        s.block([x, &left], [&bottom, &head], depth, SASH);
        s.block([&right, u], [&bottom, &head], depth, SASH);
        s.block([x, u], [z, &bottom], depth, SASH);
        s.block([x, u], [&head, w], depth, SASH);

        let centre = format!("{seat} - SashDepth / 2");
        let y = [format!("{centre} - BarDepth / 2"), format!("{centre} + BarDepth / 2")];
        let bars = [y[0].as_str(), y[1].as_str()];
        let glass = [format!("{centre} - Glass / 2"), format!("{centre} + Glass / 2")];
        // Divide the clear space equally between panes. Vertical bars
        // run through, horizontal ones stop at them and replace the glass.
        let edge = |lo: &str, hi: &str, i, count| format!("{lo} + (({hi}) - ({lo}) + Bar) * {i} / {count}");
        let mut a = left.clone();
        for col in 1..=self.columns {
            let next = edge(&left, &right, col, self.columns);
            let b = if col == self.columns { right.clone() } else { format!("{next} - Bar") };
            if col < self.columns {
                s.block([&b, &next], [&bottom, &head], bars, GRILLE);
            }
            let mut c = bottom.clone();
            for row in 1..=self.rows {
                let above = edge(&bottom, &head, row, self.rows);
                let d = if row == self.rows { head.clone() } else { format!("{above} - Bar") };
                if row < self.rows {
                    s.block([&a, &b], [&d, &above], bars, GRILLE);
                }
                s.block([&a, &b], [&c, &d], [&glass[0], &glass[1]], PANEL);
                c = above;
            }
            a = next;
        }
    }
}

fn frame(s: &mut Shape, outer: bool) {
    let (edge, back, front) = if outer { ("SecondFrame", SECOND, FACE) } else { ("Frame", BACK, SECOND) };
    let top = format!("Height - {edge}");
    let a = format!("{L} + {edge}");
    let b = format!("{R} - {edge}");
    let depth = [back, front];
    s.block([L, R], ["0", edge], depth, FRAME);
    s.block([L, &a], [edge, &top], depth, FRAME);
    s.block([&b, R], [edge, &top], depth, FRAME);
    s.block([L, R], [&top, "Height"], depth, FRAME);
    let left = format!("{a} - Rebate");
    let right = format!("{b} + Rebate");
    let foot = format!("{edge} - Rebate");
    let head = format!("{top} + Rebate");
    let cut = |s: &mut Shape, z: &str, w: &str| {
        s.forms.push(json!({"plane":"xz","void":true,"cuts":"forms",
            "profile":[[left,z],[right,z],[right,w],[left,w]],
            "from":format!("{back} - 1"),"to":format!("{back} + RebateDepth")}));
    };
    if outer {
        s.block([&a, &b], ["TransomHeight - Transom / 2", "TransomHeight + Transom / 2"], depth, FRAME);
        cut(s, &foot, "TransomHeight - Transom / 2 + Rebate");
        cut(s, "TransomHeight + Transom / 2 - Rebate", &head);
    } else {
        cut(s, &foot, &head);
        s.block(
            [&a, &b],
            ["TransomHeight - Transom / 2 + Rebate", "TransomHeight + Transom / 2 - Rebate"],
            [SEAT, "FrameFace - Depth + SecondDepth"],
            FRAME,
        );
    }
}

/// A stepped rebate, the square frame seat and a splayed opening on
/// the opposite face. Only the jambs and head flare, the sill stays level.
fn reveal(s: &mut Shape, p: &Params) {
    let edge = p.get("gs_reveal_right");
    let angle = p.get("gs_reveal_right_angle");
    if p.get("gs_reveal_type_int") != 7.
        || p.get("gs_reveal_type_bottom_int") != 2.
        || p.get("gs_reveal_uniform") != 1.
        || !s.dims.get("Reveal").is_some_and(|v| v.as_f64().is_some_and(|d| d > 0.))
        || !(angle > 0. && angle < 85. && edge > 0.)
        || edge != p.get("gs_reveal_left") || edge != p.get("gs_reveal_top")
        || edge * 2. >= p.get("a") || edge >= p.get("b")
    {
        return;
    }
    s.dims["RevealStep"] = json!(edge);
    s.dims["RevealAngle"] = json!(angle);
    // Extend the cutter beyond the wall. Include the extension in the
    // run of the splay so its intersection with the finish stays exact.
    // In a thin host the frame can project past the finish. The remaining
    // cutter then lies outside the wall but must still exceed the blend tolerance.
    s.formulas.push(("RevealRun", "length", "max(0, Wall Thickness / 2 + FrameFace - Depth) + 2"));
    s.formulas.push(("RevealFlare", "length", "RevealRun * tan(RevealAngle)"));
    let outline = |left, right, head| {
        let corners = [[left, "0"], [right, "0"], [right, head], [left, head]];
        (0..4).map(|i| json!({"start":corners[i],"end":corners[(i+1)%4]})).collect::<Vec<_>>()
    };
    let frame = outline(L, R, "Height");
    let step = outline("-Width / 2 + RevealStep", "Width / 2 - RevealStep", "Height - RevealStep");
    let mouth = outline("-Width / 2 - RevealFlare", "Width / 2 + RevealFlare", "Height + RevealFlare");
    s.forms.push(json!({"plane":"xz","void":true,"cuts":"host","sketch":step,
        "from":FACE,"to":"Wall Thickness / 2 + 2"}));
    s.forms.push(json!({"plane":"xz","void":true,"cuts":"host","sketch":frame,"from":BACK,"to":FACE}));
    s.forms.push(json!({"plane":"xz","void":true,"cuts":"host","sketch":frame,"top":mouth,
        "from":"FrameFace - Depth - RevealRun","to":BACK}));
}

pub(super) fn build(s: &mut Shape, p: &Params, jamb: f64, depth: f64, sash: &str, grille: &str) -> Option<()> {
    if p.get("gs_utrans") != 1. || p.get("gs_utrans_div") != 1. || p.get("imullionposition") != 3. {
        return None;
    }
    let lower = [GridSize::read(p, "01")?, GridSize::read(p, "05")?];
    let upper = [GridSize::read(p, "02")?, GridSize::read(p, "06")?];
    let (width, height) = (p.get("a"), p.get("b"));
    let (second, step) = (p.get("gs_frame2_width"), p.get("gs_frame2_thk"));
    let (rebate, stop) = (p.get("gs_rebate_width"), p.get("gs_rebate_depth"));
    let (rail, level) = (p.get("gs_utrans_w"), p.get("gs_utrans_h"));
    let (rim, thickness) = (p.get("gs_sash_width"), p.get("gs_sash_thk"));
    let (bar, gauge, glass) = (p.get("gw"), p.get("gth"), p.get("gs_glass_thk"));
    if !(rebate > 0.
        && rebate < jamb.min(second)
        && stop > 0.
        && stop < step
        && step * 2. < depth
        && rail > 2. * rebate
        && bar > 0.
        && gauge > 0.
        && glass > 0.
        && rim >= rebate
        && thickness >= glass.max(gauge).max(stop)
        && thickness <= depth - step
        && p.get("gs_frame_width_lower") == jamb
        && p.get("gs_frame2_width_lower") == second)
    {
        return None;
    }
    let mut forms = 13;
    for (grid, clear) in [(lower, level), (upper, height - level)] {
        for cell in grid {
            forms += 2 * (3 + 2 * cell.rows * cell.columns);
            if width / 2. - jamb.max(second) + rebate - 2. * rim <= bar * (cell.columns - 1) as f64
                || clear - jamb.max(second) + rebate - rail / 2. - 2. * rim <= bar * (cell.rows - 1) as f64
            {
                return None;
            }
        }
    }
    if forms > crate::object::MAX_FORMS {
        return None;
    }
    if forms + 3 <= crate::object::MAX_FORMS {
        reveal(s, p);
    }
    for (key, value) in [
        ("SecondFrame", second),
        ("SecondDepth", step),
        ("Rebate", rebate),
        ("RebateDepth", stop),
        ("Transom", rail),
        ("TransomHeight", level),
        ("Sash", rim),
        ("SashDepth", thickness),
        ("Bar", bar),
        ("BarDepth", gauge),
        ("Glass", glass),
    ] {
        s.dims[key] = json!(value);
    }
    s.dims[SASH] = json!(sash);
    s.dims[GRILLE] = json!(grille);
    s.dims["Measure Glass Volume"] = json!(false);
    // Complete all rebates before inserting the leaves.
    frame(s, true);
    frame(s, false);
    for outer in [true, false] {
        let (edge, seat, half) =
            if outer { ("SecondFrame", "FrameFace - SecondDepth + RebateDepth", "Transom / 2 - Rebate") } else { ("Frame", SEAT, "0") };
        let left = format!("{L} + {edge} - Rebate");
        let right = format!("{R} - {edge} + Rebate");
        let foot = format!("{edge} - Rebate");
        let head = format!("Height - {edge} + Rebate");
        let below = format!("TransomHeight - ({half})");
        let above = format!("TransomHeight + ({half})");
        for (i, span) in [[left.as_str(), "0"], ["0", right.as_str()]].into_iter().enumerate() {
            lower[i].draw(s, span, [&foot, &below], seat);
            upper[i].draw(s, span, [&above, &head], seat);
        }
    }
    Some(())
}
