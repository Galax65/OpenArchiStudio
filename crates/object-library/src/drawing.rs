//! The plan drawing a GSM part stores ready made, in its little-endian 2DDR section: lines, arcs and points in up to 16
//! fragments, in metres. The header counts the records of each kind. The outlines of filled areas follow the records.
use super::{Result, array};
use std::collections::BTreeMap;

/// Where the header counts the records of kind 0, the first record and what ends the section.
const COUNTS: usize = 0x43;
const FIRST: usize = 0x93;
const KINDS: usize = 12;

pub(super) enum Shape {
    Line([[f64; 2]; 2]),
    /// A part of an ellipse whose first axis stands at `axis`, or of a circle. The angles are in degrees.
    Arc {
        centre: [f64; 2],
        radii: [f64; 2],
        axis: f64,
        turn: [f64; 2],
    },
}

#[derive(Default)]
pub(super) struct Drawing {
    pub(super) fragments: BTreeMap<u16, Vec<Shape>>,
    /// It holds fills, texts or curves as well, which are left out.
    pub(super) partial: bool,
}

fn word(data: &[u8], at: usize) -> Result<usize> {
    Ok(u32::from_le_bytes(array(data, at)?) as usize)
}

fn numbers<const N: usize>(data: &[u8], at: usize) -> Result<[f64; N]> {
    let mut row = [0.; N];
    for (i, x) in row.iter_mut().enumerate() {
        *x = f64::from_le_bytes(array(data, at + i * 8)?);
        if !x.is_finite() || x.abs() > 1e6 {
            return Err("invalid number in a stored drawing".into());
        }
    }
    Ok(row)
}

pub(super) fn read(data: &[u8]) -> Result<Drawing> {
    if data.get(..8) != Some(b"RDD2WW$\0") || word(data, 8)? != data.len() {
        return Err("stored drawing of an older version not translated".into());
    }
    // Newer parts write two more bytes into a line and an arc. The counts of
    // the header tell which of them this is.
    records(data, 2).or_else(|_| records(data, 0))
}

fn records(data: &[u8], wide: usize) -> Result<Drawing> {
    let mut counts = [0; KINDS];
    for (kind, count) in counts.iter_mut().enumerate().skip(2) {
        *count = word(data, COUNTS + kind * 4)?;
    }
    let mut drawing = Drawing::default();
    let mut at = FIRST;
    // No record is shorter than 25 bytes.
    let total = counts.iter().sum::<usize>();
    if total > data.len() / 25 {
        return Err("invalid stored drawing size".into());
    }
    for _ in 0..total {
        let [kind, _, _, _, _, again] = array(data, at)?;
        let left =
            counts.get_mut(usize::from(kind)).filter(|left| **left > 0 && kind == again).ok_or("unsupported stored drawing record")?;
        *left -= 1;
        let fragment = u16::from_le_bytes(array(data, at + 11)?);
        let shape = match kind {
            // A point to snap to.
            2 => None,
            3 => {
                let [a, b, c, d] = numbers(data, at + 19 + wide)?;
                Some(Shape::Line([[a, b], [c, d]]))
            }
            4 => {
                let [x, y, radius, axis, ratio, from, to] = numbers(data, at + 18 + wide)?;
                if radius <= 0. || ratio.abs() < 1e-6 {
                    return Err("invalid arc in a stored drawing".into());
                }
                let round = (ratio - 1.).abs() < 1e-9;
                let axis = if round { 0. } else { axis.to_degrees() };
                let (from, mut to) = (from.to_degrees() - axis, to.to_degrees() - axis);
                // A whole turn ends where it starts.
                if to <= from {
                    to += 360. * ((from - to) / 360.).floor() + 360.;
                }
                Some(Shape::Arc { centre: [x, y], radii: [radius, radius / ratio.abs()], axis, turn: [from, to] })
            }
            _ => {
                drawing.partial = true;
                None
            }
        };
        if let Some(shape) = shape {
            if !(1..=16).contains(&fragment) {
                return Err("invalid fragment of a stored drawing".into());
            }
            drawing.fragments.entry(fragment).or_default().push(shape);
        }
        at += match kind {
            2 => 74,
            3 => 57 + wide,
            4 => 110 + wide,
            6 => 25,
            // A curve says how many bytes it takes in memory, 12 more than here.
            7 => word(data, at + 1)?.checked_sub(12 - wide).ok_or("invalid stored curve")?,
            _ => return Err("unsupported stored drawing record".into()),
        };
    }
    if data.get(at..at + 4) == Some(&[0, 8, 0, 0]) { Ok(drawing) } else { Err("unsupported stored drawing records".into()) }
}

/// The lines among `shapes` joined end to end up to the native path limit.
pub(super) fn runs(shapes: &[Shape]) -> Vec<Vec<[f64; 2]>> {
    let lines: Vec<_> = shapes.iter().filter_map(|s| if let Shape::Line(line) = s { Some(line) } else { None }).collect();
    let key = |p: [f64; 2]| p.map(|x| (x * 1e6).round() as i64);
    let mut ends: BTreeMap<[i64; 2], Vec<usize>> = BTreeMap::new();
    for (i, line) in lines.iter().enumerate() {
        for end in **line {
            ends.entry(key(end)).or_default().push(i);
        }
    }
    let mut used = vec![false; lines.len()];
    let mut runs = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if std::mem::replace(&mut used[i], true) || key(line[0]) == key(line[1]) {
            continue;
        }
        let mut run = line.to_vec();
        // Go on from its end, then turn it round and go on from its start.
        for _ in 0..2 {
            while let Some(&end) = run.last().filter(|_| run.len() < openarchistudio_oas::MAX_LINE_POINTS) {
                let next =
                    ends.get(&key(end)).and_then(|all| all.iter().copied().find(|&n| !used[n] && key(lines[n][0]) != key(lines[n][1])));
                let Some(next) = next else { break };
                used[next] = true;
                let [from, to] = *lines[next];
                run.push(if key(from) == key(end) { to } else { from });
            }
            run.reverse();
        }
        runs.push(run);
    }
    runs
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A section with the given records, as an old or a new part writes them.
    pub(in super::super) fn section(wide: usize, records: &[(u8, u16, &[f64])]) -> Vec<u8> {
        let mut data = vec![0; FIRST];
        data[..8].copy_from_slice(b"RDD2WW$\0");
        for &(kind, fragment, values) in records {
            data[COUNTS + usize::from(kind) * 4] += 1;
            let (length, at) = match kind {
                2 => (74, 18),
                3 => (57 + wide, 19 + wide),
                4 => (110 + wide, 18 + wide),
                7 => (160 + wide, 20),
                _ => (25, 9),
            };
            let mut record = vec![0; length];
            record[0] = kind;
            record[1..5].copy_from_slice(&if kind == 7 { 172_u32 } else { 64 }.to_le_bytes());
            record[5] = kind;
            record[11..13].copy_from_slice(&fragment.to_le_bytes());
            for (i, x) in values.iter().enumerate() {
                record[at + i * 8..at + i * 8 + 8].copy_from_slice(&x.to_le_bytes());
            }
            data.extend(record);
        }
        data.extend([0, 8]);
        data.extend([0; 18]);
        let length = data.len() as u32;
        data[8..12].copy_from_slice(&length.to_le_bytes());
        data
    }

    #[test]
    fn a_stored_drawing_gives_the_lines_and_arcs_of_each_fragment() {
        let half = std::f64::consts::PI;
        for wide in [0, 2] {
            let data = section(
                wide,
                &[
                    (2, 0, &[5., 5.]),
                    (3, 1, &[0., 0., 1., 0.]),
                    (3, 1, &[1., 1., 1., 0.]),
                    (3, 2, &[7., 7., 8., 8.]),
                    (4, 2, &[1., 2., 3., half / 2., 1.5, half, half * 2.]),
                    (4, 2, &[1., 2., 3., 0., 1., 0., 0.]),
                    (4, 1, &[1., 2., 3., 0., 1., half * 1.5, half / 2.]),
                ],
            );
            let drawing = read(&data).unwrap();
            assert!(!drawing.partial);
            assert_eq!(drawing.fragments.keys().copied().collect::<Vec<_>>(), [1, 2]);
            assert_eq!(runs(&drawing.fragments[&1]), [vec![[0., 0.], [1., 0.], [1., 1.]]]);
            let arcs = |fragment| -> Vec<_> {
                let arc = |s: &Shape| match *s {
                    Shape::Arc { radii, axis, turn, .. } => Some((radii, axis.round(), turn.map(f64::round))),
                    Shape::Line(_) => None,
                };
                drawing.fragments[&fragment].iter().filter_map(arc).collect()
            };
            assert_eq!(arcs(1), [([3., 3.], 0., [270., 450.])]);
            assert_eq!(arcs(2), [([3., 2.], 90., [90., 270.]), ([3., 3.], 0., [0., 360.])]);
        }
    }

    #[test]
    fn a_damaged_stored_drawing_is_refused() {
        let data = section(2, &[(3, 1, &[0., 0., 1., 0.]), (6, 0, &[]), (7, 1, &[])]);
        assert!(read(&data).unwrap().partial);
        for end in 0..data.len() {
            assert!(read(&data[..end]).is_err());
        }
        // A wrong count, a fragment there is none of, and a number that is none.
        for (at, value) in [(COUNTS + 12, 2), (COUNTS + 15, 255), (FIRST + 11, 17), (FIRST + 21 + 6, 0xf0)] {
            let mut bad = data.clone();
            bad[at] = value;
            bad[at + 1] = if at == FIRST + 27 { 0x7f } else { bad[at + 1] };
            assert!(read(&bad).is_err(), "{at}");
        }
    }
}
