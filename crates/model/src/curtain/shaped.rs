//! What `curtain::shaped` has beside its part in `openarchistudio-parametric`.

use super::Address;
use super::CurtainLayout;
use super::Direction;
use super::MullionPick;
use super::Span;
use super::divide;
use crate::geom;
use crate::geom::P2;
pub use openarchistudio_parametric::curtain::shaped::*;
use std::collections::HashMap;

/// What the lines `segs` part the plane into, those pieces that `keep` keeps by a point inside each.
pub fn parted(segs: &[(P2, P2)], min_area: f64, keep: impl Fn(P2) -> bool) -> Vec<Region> {
    pieces(&geom::faces(segs, NEAR), min_area, keep)
}

/// Which of a pattern's borders an edge from `a` to `b` of a region (its inside on the left) takes: the one it faces.
pub(crate) fn border_of(l: &CurtainLayout, a: P2, b: P2) -> Option<&MullionPick> {
    let out = (b - a).unit().perp() * -1.0;
    let borders = &l.borders;
    let pick = if out.0.abs() > out.1.abs() {
        if out.0 < 0.0 { &borders.left } else { &borders.right }
    } else if out.1 < 0.0 {
        &borders.bottom
    } else {
        &borders.top
    };
    pick.as_ref()
}

/// A rectangle's corners turned `angle` radians about the face's origin: `[u0, u1, v0, v1]` in the pattern's frame, on the face.
pub(crate) fn turned(rect: [f64; 4], angle: f64) -> Vec<P2> {
    let (s, c) = angle.sin_cos();
    let [u0, u1, v0, v1] = rect;
    [P2(u0, v0), P2(u1, v0), P2(u1, v1), P2(u0, v1)].into_iter().map(|p| P2(p.0 * c - p.1 * s, p.0 * s + p.1 * c)).collect()
}

/// A part of a turned or staggered pattern before it's cut to the region: where it is, in the pattern's frame
/// (`[u0, u1, v0, v1]`), and what.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Raw {
    pub address: Address,
    pub mullion: bool,
    pub type_name: String,
    pub rect: [f64; 4],
}

/// The spans a direction lays over `from..to` of the pattern's frame, shifted `shift` mm on, cut where they'd pass either
/// end. The spans keep their names, so a part keeps its place whatever the shift.
pub(crate) fn shifted(d: &Direction, from: f64, to: f64, shift: f64) -> Vec<Span> {
    let module: f64 = d.segments.iter().sum();
    let length = to - from;
    if !(module > 0.0 && length > 0.0) {
        return Vec::new();
    }
    let s = shift.rem_euclid(module);
    let moved = |spans: Vec<Span>, by: f64| -> Vec<Span> {
        spans
            .into_iter()
            .filter_map(|mut x| {
                let (a, b) = (x.from + by, x.to + by);
                if b <= from + super::SAME || a >= to - super::SAME {
                    return None;
                }
                x.whole &= a >= from - super::SAME && b <= to + super::SAME;
                (x.from, x.to) = (a.max(from), b.min(to));
                Some(x)
            })
            .collect()
    };
    if s < super::SAME || module - s < super::SAME {
        return moved(divide(d, length), from);
    }
    // Laid over a module more, from a module before, and moved on by the shift.
    moved(divide(d, length + module), from + s - module)
}

/// How a turned or staggered pattern divides a region whose box, in the pattern's own frame, is `lo` to `hi`: the rows, and each
/// row's columns.
pub(crate) fn rows_and_columns(l: &CurtainLayout, lo: P2, hi: P2) -> (Vec<Span>, Vec<Vec<Span>>) {
    let rows = divide(&l.rows, hi.1 - lo.1).into_iter().map(|r| Span { from: r.from + lo.1, to: r.to + lo.1, ..r }).collect::<Vec<_>>();
    let columns = rows.iter().map(|r| shifted(&l.columns, lo.0, hi.0, l.rows.offset(r.seg))).collect();
    (rows, columns)
}

/// What a turned or staggered pattern lays over a region whose box in its own frame is `lo` to `hi`, before it's cut to it: each
/// mullion inside (none on the box's edges, where the region's borders stand) and each panel, cut back to the mullions round it.
/// `edits`: the types a wall's parts take apart from the pattern's. With every place it lays, a part there or none.
pub(crate) fn free(
    l: &CurtainLayout,
    lo: P2,
    hi: P2,
    width_of: &dyn Fn(&str) -> f64,
    edits: &HashMap<Address, Option<&str>>,
) -> (Vec<Span>, Vec<Vec<Span>>, Vec<Raw>, Vec<Address>) {
    if l.columns.staggered() && !l.rows.staggered() {
        // Its columns staggered: its rows' way laid as columns, and turned back.
        let t = transposed(l);
        let theirs: HashMap<Address, Option<&str>> = edits.iter().map(|(a, v)| (swapped(*a), *v)).collect();
        let (rows, columns, laid, places) = free(&t, P2(lo.1, lo.0), P2(hi.1, hi.0), width_of, &theirs);
        let laid = laid.into_iter().map(|x| Raw { address: swapped(x.address), rect: [x.rect[2], x.rect[3], x.rect[0], x.rect[1]], ..x });
        let places = places.into_iter().map(swapped).collect();
        return (columns.into_iter().next().unwrap_or_default(), vec![rows], laid.collect(), places);
    }
    let (rows, columns) = rows_and_columns(l, lo, hi);
    let mut out = Vec::new();
    let mut places = Vec::new();
    let pick = |at: Address, p: Option<&MullionPick>| -> Option<String> {
        edits.get(&at).copied().unwrap_or(p.map(|x| x.type_name.as_str())).map(String::from)
    };
    // Which way runs through where they cross: the rows' when the columns are staggered, the columns' when the rows are.
    let rows_win = !l.columns.staggered() && (l.rows.staggered() || l.continuous != super::Continuous::Vertical);
    // The horizontal mullions: along the line at each row's bottom but the first, in that row's columns.
    let mut along_rows: Vec<Vec<(f64, f64, f64)>> = vec![Vec::new(); rows.len()];
    for (j, r) in rows.iter().enumerate().skip(1) {
        for c in columns.get(j).into_iter().flatten() {
            let at = Address::Horizontal { column: c.index, row: r.index };
            places.push(at);
            let p = l.horizontal.get(r.seg).and_then(|x| x.get(c.seg)).and_then(Option::as_ref);
            let Some(name) = pick(at, p) else { continue };
            let w = width_of(&name);
            if w <= 0.0 {
                continue;
            }
            along_rows[j].push((c.from, c.to, w));
            out.push(Raw { address: at, mullion: true, type_name: name, rect: [c.from, c.to, r.from - w / 2.0, r.from + w / 2.0] });
        }
    }
    // The vertical mullions: along the line at each column's start but the first, in its row.
    let mut along_columns: Vec<Vec<(f64, f64)>> = vec![Vec::new(); rows.len()];
    for (j, r) in rows.iter().enumerate() {
        let cols = columns.get(j).map_or(&[][..], Vec::as_slice);
        for c in cols.iter().skip(1) {
            let at = Address::Vertical { column: c.index, row: r.index };
            places.push(at);
            let p = l.vertical.get(r.seg).and_then(|x| x.get(c.seg)).and_then(Option::as_ref);
            let Some(name) = pick(at, p) else { continue };
            let w = width_of(&name);
            if w <= 0.0 {
                continue;
            }
            along_columns[j].push((c.from, w));
            let (mut v0, mut v1) = (r.from, r.to);
            if rows_win {
                let half =
                    |k: usize| along_rows.get(k).and_then(|x| x.iter().find(|h| h.0 <= c.from && c.from <= h.1)).map_or(0.0, |h| h.2 / 2.0);
                v0 += half(j);
                v1 -= half(j + 1);
            }
            out.push(Raw { address: at, mullion: true, type_name: name, rect: [c.from - w / 2.0, c.from + w / 2.0, v0, v1] });
        }
    }
    if !rows_win {
        // The columns' run through: each horizontal stops at the verticals' faces either side.
        for m in out.iter_mut().filter(|x| matches!(x.address, Address::Horizontal { .. })) {
            let Address::Horizontal { row, .. } = m.address else { continue };
            let Some(j) = rows.iter().position(|r| r.index == row) else { continue };
            for k in [j.saturating_sub(1), j] {
                for &(x, w) in along_columns.get(k).into_iter().flatten() {
                    if (x - m.rect[0]).abs() < super::SAME {
                        m.rect[0] = m.rect[0].max(x + w / 2.0);
                    }
                    if (x - m.rect[1]).abs() < super::SAME {
                        m.rect[1] = m.rect[1].min(x - w / 2.0);
                    }
                }
            }
        }
    }
    // The panels, each cut back to the mullions round it.
    for (j, r) in rows.iter().enumerate() {
        for c in columns.get(j).into_iter().flatten() {
            let at = Address::Cell { column: c.index, row: r.index };
            places.push(at);
            let given = l.panels.get(r.seg).and_then(|x| x.get(c.seg)).and_then(|n| n.as_deref());
            let Some(name) = edits.get(&at).copied().unwrap_or(given) else { continue };
            let side = |x: f64| along_columns[j].iter().find(|v| (v.0 - x).abs() < super::SAME).map_or(0.0, |v| v.1 / 2.0);
            let line = |k: usize, u: f64| {
                along_rows.get(k).and_then(|x| x.iter().filter(|h| h.0 < c.to && c.from < h.1).map(|h| h.2).reduce(f64::max)).map_or(
                    0.0,
                    |w| {
                        let _ = u;
                        w / 2.0
                    },
                )
            };
            let rect = [c.from + side(c.from), c.to - side(c.to), r.from + line(j, c.from), r.to - line(j + 1, c.from)];
            if rect[1] > rect[0] && rect[3] > rect[2] {
                out.push(Raw { address: at, mullion: false, type_name: name.to_string(), rect });
            }
        }
    }
    (rows, columns, out, places)
}

/// A pattern with its columns and rows changing places.
fn transposed(l: &CurtainLayout) -> CurtainLayout {
    fn flip<T: Clone>(grid: &[Vec<T>]) -> Vec<Vec<T>> {
        let n = grid.first().map_or(0, Vec::len);
        (0..n).map(|c| grid.iter().filter_map(|row| row.get(c).cloned()).collect()).collect()
    }
    let b = &l.borders;
    CurtainLayout {
        columns: l.rows.clone(),
        rows: l.columns.clone(),
        panels: flip(&l.panels),
        vertical: flip(&l.horizontal),
        horizontal: flip(&l.vertical),
        borders: super::Borders { left: b.bottom.clone(), right: b.top.clone(), bottom: b.left.clone(), top: b.right.clone() },
        continuous: match l.continuous {
            super::Continuous::Vertical => super::Continuous::Horizontal,
            super::Continuous::Horizontal => super::Continuous::Vertical,
        },
        ..l.clone()
    }
}

/// A place with its column and row changing places, as [`transposed`] lays it.
fn swapped(a: Address) -> Address {
    match a {
        Address::Cell { column, row } => Address::Cell { column: row, row: column },
        Address::Vertical { column, row } => Address::Horizontal { column: row, row: column },
        Address::Horizontal { column, row } => Address::Vertical { column: row, row: column },
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shift_moves_the_lines_and_keeps_their_names() {
        let d = Direction { segments: vec![1000.0], ..Default::default() };
        let plain = shifted(&d, 0.0, 3000.0, 0.0);
        assert_eq!(plain.iter().map(|s| s.from).collect::<Vec<_>>(), vec![0.0, 1000.0, 2000.0]);
        let half = shifted(&d, 0.0, 3000.0, 500.0);
        assert_eq!(
            half.iter().map(|s| (s.from, s.to)).collect::<Vec<_>>(),
            vec![(0.0, 500.0), (500.0, 1500.0), (1500.0, 2500.0), (2500.0, 3000.0)]
        );
        assert!(!half[0].whole && half[1].whole && !half[3].whole);
        let names: std::collections::HashSet<i64> = half.iter().map(|s| s.index).collect();
        assert_eq!(names.len(), 4, "each its own name");
    }
}
