//! The ribbon of the modelling view, an adaptive object's {3D} (egui's `draw_panel`, `work_plane_panel`, `form_panel` and
//! `test_placement_panel`): slice 9's tools in Revit's places, keyed as the three rows of buttons they replace were (`object-adaptive-*`).
//! Create has Draw, Work Plane, Form (with lines selected in the modelling view), Adaptive Component (with points selected) and Test
//! Placement; Modify has the tools that take the selection. They replace Create and Modify only while that view is shown
//! (`ObjectDoc::modelling`): the plan and the elevations of an adaptive object have the ordinary tabs, whose tools work there.

use super::{ObjectDoc, Panel, keyed, p, tool};
use crate::object::adaptive::selected;

/// The points and the lines the modelling view has selected.
fn selection(doc: &ObjectDoc) -> (Vec<String>, Vec<String>) {
    doc.adaptive.seen.as_ref().map(|s| selected(&s.eval, &doc.adaptive.modeller.selection)).unwrap_or_default()
}

pub(super) fn create(doc: &ObjectDoc) -> Vec<Panel> {
    let (points, lines) = selection(doc);
    let mut out = vec![
        p("Draw", vec![keyed("object", "adaptive-line", "Line"), keyed("object", "adaptive-point", "Point Element")]),
        p("Work Plane", vec![keyed("object", "adaptive-set", "Set"), keyed("object", "adaptive-show", "Show")]),
    ];
    if !lines.is_empty() {
        out.push(p("Form", vec![keyed("object", "adaptive-solid", "Solid Form"), keyed("object", "adaptive-void", "Void Form")]));
    }
    if !points.is_empty() {
        out.push(p("Adaptive Component", vec![tool("object-adaptive-adaptive", "adaptive-points", "Make Adaptive")]));
    }
    let mut test = Vec::new();
    if doc.adaptive.source.is_some() {
        test.push(keyed("object", "adaptive-replay", "Replay Instance"));
    }
    test.push(keyed("object", "adaptive-capture", "Capture Placement"));
    if doc.adaptive.replay.is_some() {
        test.push(keyed("object", "adaptive-apply", "Apply to Instance"));
    }
    test.push(keyed("object", "adaptive-place", "Place Instance"));
    test.push(keyed("object", "adaptive-reset", "Reset test placement to definition frames"));
    out.push(p("Test Placement", test));
    out
}

pub(super) fn modify() -> Vec<Panel> {
    vec![p(
        "Modify",
        vec![
            keyed("object", "adaptive-move", "Move"),
            keyed("object", "adaptive-copy", "Copy"),
            keyed("object", "adaptive-rotate", "Rotate"),
            keyed("object", "adaptive-delete", "Delete"),
        ],
    )]
}
