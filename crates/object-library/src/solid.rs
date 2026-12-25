//! Closed, indexed bodies in a little-endian GSM 3DBN section.
//! The body directory uses inclusive global ranges starting at one.
//! Polygon runs, edge endpoints and polygon neighbours are local to a body.
use super::{Result, array};
type Point = [f64; 3];

/// One stored body: its triangles, and whether they close it. Leaves and clothes are often sheets.
pub(super) struct Body {
    pub triangles: Vec<[Point; 3]>,
    pub closed: bool,
}

/// How the bodies of one version of the format are laid out: where the directory starts and how long its entries are, where an
/// entry has its ranges, and how long a face and an edge are. Then where a face has its first corner, where an edge has its ends,
/// and whether points have half the precision.
struct Layout {
    directory: [usize; 3],
    rows: [usize; 2],
    corners: usize,
    ends: usize,
    short: bool,
}

const LAYOUTS: [(usize, Layout); 3] = [
    (4020, Layout { directory: [84, 136, 48], rows: [32, 24], corners: 16, ends: 8, short: false }),
    (4017, Layout { directory: [84, 124, 48], rows: [32, 24], corners: 16, ends: 8, short: false }),
    // Known with one body only.
    (4001, Layout { directory: [72, 72, 32], rows: [24, 20], corners: 12, ends: 4, short: true }),
];

fn word(data: &[u8], at: usize) -> Result<usize> {
    Ok(u32::from_le_bytes(array(data, at)?) as usize)
}

fn table<'a>(input: &mut &'a [u8], n: usize, width: usize) -> Result<&'a [u8]> {
    let (slice, rest) = input.split_at_checked(n * width).ok_or("short 3DBN table")?;
    *input = rest;
    Ok(slice)
}

pub(super) fn bodies(section: &[u8]) -> Result<Vec<Body>> {
    if section.get(..8) != Some(b"NBD3WW\x11\0") || word(section, 8)? != section.len() {
        return Err("unsupported 3DBN record".into());
    }
    let version = word(section, 16)?;
    let Layout { directory: [start, entry_size, ranges], rows: [face_size, edge_size], corners, ends, short } =
        &LAYOUTS.iter().find(|(known, _)| *known == version).ok_or("unsupported 3DBN record")?.1;
    let mut tail = &section[16..];
    let header = table(&mut tail, 1, start - 16)?;
    let count = word(header, 8)?;
    if !(1..=if *short { 1 } else { 128 }).contains(&count) {
        return Err("3DBN body count".into());
    }
    let directory = table(&mut tail, count, *entry_size)?;
    let mut total = [0; 5];
    for (i, n) in total.iter_mut().enumerate() {
        *n = word(header, 12 + i * 4)?;
        if *n > 400_000 {
            return Err("3DBN table limit".into());
        }
    }
    let polygons = table(&mut tail, total[0], *face_size)?;
    let references = table(&mut tail, total[1], 4)?;
    let edges = table(&mut tail, total[2], *edge_size)?;
    let point_size = if *short { 12 } else { 24 };
    let points = table(&mut tail, total[3], point_size)?;
    let _normals = table(&mut tail, total[4], point_size)?;
    let mut base = [0; 5];
    let mut result = Vec::new();
    let mut remaining = 100_000usize;
    for entry in directory.chunks_exact(*entry_size) {
        let mut end = [0; 5];
        for i in 0..5 {
            end[i] = word(entry, ranges + 4 + i * 8)?;
            if word(entry, ranges + i * 8)? != base[i] + 1 || end[i] <= base[i] || end[i] > total[i] {
                return Err("invalid 3DBN body ranges".into());
            }
        }
        let mut vertices = Vec::new();
        for row in points[base[3] * point_size..end[3] * point_size].chunks_exact(point_size) {
            let mut point = [0.; 3];
            for (k, x) in point.iter_mut().enumerate() {
                let read = if *short { f32::from_le_bytes(array(row, k * 4)?).into() } else { f64::from_le_bytes(array(row, k * 8)?) };
                *x = read * 1000.;
                if !x.is_finite() || x.abs() > 1e9 {
                    return Err("invalid 3DBN vertex".into());
                }
            }
            vertices.push(point);
        }
        let mut uses = vec![0u8; end[2] - base[2]];
        let mut tris = Vec::new();
        let mut next = 0;
        for face in polygons[base[0] * face_size..end[0] * face_size].chunks_exact(*face_size) {
            let lo = word(face, *corners)?;
            let hi = word(face, corners + 4)?;
            // No holes, dangling edges or arbitrary polygon fans.
            if lo != next || hi >= end[1] - base[1] || !matches!(hi.checked_sub(lo), Some(2 | 3)) {
                return Err("unsupported 3DBN polygon".into());
            }
            next = hi + 1;
            remaining = remaining.checked_sub(hi - lo - 1).ok_or("3DBN triangle limit")?;
            let mut ring = [[0.; 3]; 4];
            let mut first = None;
            let mut prev = None;
            for k in lo..=hi {
                let r = i32::from_le_bytes(array(references, 4 * (base[1] + k))?);
                let idx = (r.unsigned_abs() as usize).checked_sub(1).ok_or("3DBN hole")?;
                let used = uses.get_mut(idx).ok_or("invalid 3DBN edge")?;
                let side = if r > 0 { 1 } else { 2 };
                if *used & side != 0 {
                    return Err("repeated 3DBN half-edge".into());
                }
                *used |= side;
                let at = (base[2] + idx) * edge_size + ends;
                let (mut a, mut b) = (word(edges, at)?, word(edges, at + 4)?);
                if r < 0 {
                    std::mem::swap(&mut a, &mut b);
                }
                if a == b || prev.is_some_and(|last| last != a) {
                    return Err("disconnected 3DBN edges".into());
                }
                first.get_or_insert(a);
                prev = Some(b);
                ring[k - lo] = *vertices.get(a).ok_or("invalid 3DBN vertex index")?;
            }
            if prev != first {
                return Err("open 3DBN polygon".into());
            }
            tris.push([ring[0], ring[1], ring[2]]);
            if hi - lo == 3 {
                tris.push([ring[0], ring[2], ring[3]]);
            }
        }
        if next != end[1] - base[1] || uses.contains(&0) {
            return Err("unused 3DBN edges".into());
        }
        result.push(Body { triangles: tris, closed: uses.iter().all(|&sides| sides == 3) });
        base = end;
    }
    if base != total {
        return Err("incomplete 3DBN directory".into());
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tetrahedron() -> Vec<u8> {
        let start = 16 + 68 + 136;
        let refs = start + 32 * 4;
        let edges = refs + 12 * 4;
        let points = edges + 6 * 24;
        let mut b = vec![0; points + 8 * 24];
        b[..8].copy_from_slice(b"NBD3WW\x11\0");
        let length = b.len();
        let mut write = |i: usize, n: usize| b[i..i + 4].copy_from_slice(&(n as u32).to_le_bytes());
        write(8, length);
        write(16, 4020);
        write(24, 1);
        for (i, n) in [4, 12, 6, 4, 4].into_iter().enumerate() {
            write(28 + 4 * i, n);
            write(132 + 8 * i, 1);
            write(136 + 8 * i, n);
        }
        for i in 0..4 {
            write(start + 32 * i + 16, i * 3);
            write(start + 32 * i + 20, i * 3 + 2);
        }
        for (k, (a, d)) in [(0, 1), (1, 2), (2, 0), (0, 3), (1, 3), (2, 3)].into_iter().enumerate() {
            write(edges + 24 * k + 8, a);
            write(edges + 24 * k + 12, d);
        }
        for (i, e) in [-3i32, -2, -1, 1, 5, -4, 2, 6, -5, 3, 4, -6].into_iter().enumerate() {
            b[refs + i * 4..refs + i * 4 + 4].copy_from_slice(&e.to_le_bytes());
        }
        for i in 0..3 {
            let at = points + (i + 1) * 24 + i * 8;
            b[at..at + 8].copy_from_slice(&0.5f64.to_le_bytes());
        }
        b
    }

    #[test]
    fn closed_binary_bodies_require_connected_opposing_half_edges() {
        let mut b = tetrahedron();
        let mesh = bodies(&b).unwrap().remove(0);
        assert_eq!((mesh.triangles.len(), mesh.closed), (4, true));
        assert_eq!(mesh.triangles[1][2], [0., 0., 500.]);
        assert!(bodies(&b[..b.len() - 1]).is_err());
        let refs = 16 + 68 + 136 + 32 * 4;
        b[refs..refs + 4].copy_from_slice(&3i32.to_le_bytes());
        assert!(bodies(&b).is_err());
        b[refs..refs + 4].copy_from_slice(&i32::MIN.to_le_bytes());
        assert!(bodies(&b).is_err());
    }

    #[test]
    fn an_older_record_may_hold_sheets_of_short_numbers() {
        // One square leaf.
        let mut b = vec![0; 144 + 24 + 4 * 4 + 4 * 20 + 4 * 12 + 12];
        b[..8].copy_from_slice(b"NBD3WW\x11\0");
        let length = b.len();
        let mut write = |i: usize, n: i32| b[i..i + 4].copy_from_slice(&n.to_le_bytes());
        write(8, length as i32);
        write(16, 4001);
        write(24, 1);
        for (i, n) in [1, 4, 4, 4, 1].into_iter().enumerate() {
            write(28 + 4 * i, n);
            write(104 + 8 * i, 1);
            write(108 + 8 * i, n);
        }
        write(144 + 16, 3);
        for i in 0..4 {
            write(168 + 4 * i as usize, i + 1);
            write(184 + 20 * i as usize + 4, i);
            write(184 + 20 * i as usize + 8, (i + 1) % 4);
        }
        for (i, x) in [(3, 1f32), (6, 1.), (7, 1.), (10, 1.)] {
            write(264 + 4 * i, x.to_bits() as i32);
        }
        let leaf = bodies(&b).unwrap().remove(0);
        assert_eq!((leaf.triangles.len(), leaf.closed), (2, false));
        assert_eq!(leaf.triangles[0], [[0.; 3], [1000., 0., 0.], [1000., 1000., 0.]]);
    }
}
