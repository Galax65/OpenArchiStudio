//! What `model` has for the crates below `openarchistudio-model`, which holds the rest of it.

use crate::geom::P2;
pub use openarchistudio_geometry::model::*;

/// Layouts accept the same paper range in millimetres as the print dialog.
pub const MIN_PAPER: f64 = crate::export::page::MIN_PAPER;

pub const MAX_PAPER: f64 = crate::export::page::MAX_PAPER;

/// The ISO aliases also name their bare format in margins and folding marks.
pub fn paper_name(size: &str) -> String {
    let upper = size.trim().to_ascii_uppercase();
    let iso = upper.strip_prefix("ISO").map(str::trim_start).unwrap_or(&upper);
    if matches!(iso, "A0" | "A1" | "A2" | "A3" | "A4" | "B1" | "B2" | "B3" | "B4") { iso.into() } else { upper }
}

/// The named paper sizes, in the order the interface lists them: the ISO A and B series, the US architectural and
/// engineering sizes, and SUPER B.
pub const PAPER_SIZES: &[&str] = &[
    "A0", "A1", "A2", "A3", "A4", "B1", "B2", "B3", "B4", "ANSI A", "ANSI B", "ANSI C", "ANSI D", "ANSI E", "ARCH A", "ARCH B", "ARCH C",
    "ARCH D", "ARCH E", "ARCH E1", "ARCH E2", "ARCH E3", "SUPER B",
];

/// The named paper `size` names, if it names one: `A3` and `ISO a3` do, an alias such as `ARCHE1` or a custom
/// `width x height` does not.
pub fn named_paper(size: &str) -> Option<&'static str> {
    let name = paper_name(size);
    PAPER_SIZES.iter().copied().find(|paper| *paper == name.as_str())
}

/// Paper width and height in mm: named sizes are landscape; custom `widthxheight` keeps its order.
pub fn paper(size: &str) -> Option<P2> {
    match paper_name(size).as_str() {
        "A0" => Some(P2(1189.0, 841.0)),
        "A1" => Some(P2(841.0, 594.0)),
        "A2" => Some(P2(594.0, 420.0)),
        "A3" => Some(P2(420.0, 297.0)),
        "A4" => Some(P2(297.0, 210.0)),
        "B1" => Some(P2(1000.0, 707.0)),
        "B2" => Some(P2(707.0, 500.0)),
        "B3" => Some(P2(500.0, 353.0)),
        "B4" => Some(P2(353.0, 250.0)),
        // US Architectural sizes (landscape, mm)
        "ARCH A" | "ARCHA" => Some(P2(304.8, 228.6)),
        "ARCH B" | "ARCHB" => Some(P2(457.2, 304.8)),
        "ARCH C" | "ARCHC" => Some(P2(609.6, 457.2)),
        "ARCH D" | "ARCHD" => Some(P2(914.4, 609.6)),
        "ARCH E" | "ARCHE" => Some(P2(1219.2, 914.4)),
        "ARCH E1" | "ARCHE1" => Some(P2(1066.8, 762.0)),
        "ARCH E2" | "ARCHE2" => Some(P2(965.2, 660.4)),
        "ARCH E3" | "ARCHE3" => Some(P2(990.6, 685.8)),
        // ANSI Engineering sizes (landscape, mm)
        "ANSI A" | "ANSIA" | "LETTER" => Some(P2(279.4, 215.9)),
        "ANSI B" | "ANSIB" | "TABLOID" | "LEDGER" => Some(P2(431.8, 279.4)),
        "ANSI C" | "ANSIC" => Some(P2(558.8, 431.8)),
        "ANSI D" | "ANSID" => Some(P2(863.6, 558.8)),
        "ANSI E" | "ANSIE" => Some(P2(1117.6, 863.6)),
        "SUPER B" | "SUPERB" | "SUPER-B" => Some(P2(482.6, 330.2)),
        custom => {
            let (width, height) = custom.split_once(['X', '×'])?;
            let width: f64 = width.trim().parse().ok()?;
            let height: f64 = height.trim().parse().ok()?;
            ((MIN_PAPER..=MAX_PAPER).contains(&width) && (MIN_PAPER..=MAX_PAPER).contains(&height)).then_some(P2(width, height))
        }
    }
}
