//! A curtain wall of one upright, straight and rectangular segment, as the
//! native wall whose type holds its grid. The segment stores where every grid
//! line crosses every other. Each frame and panel names the segment and its
//! cell, and takes its size and building material from its library part.
use super::object_definitions::Params;
use super::{Data, Id, Project, Result, construct, identify, json, native_guid, require, round};
use openarchistudio_core::curtain::{MAX_SEGMENTS, MIN_PANEL};
use openarchistudio_core::geom::P2;
use serde_json::Value;

/// Coordinates agree to this, metres.
const CLOSE: f64 = 1e-5;
/// Segments of one size agree to this, mm.
const SAME: f64 = 0.01;

/// Where the face lies, metres: its ends in plan (the exterior on the left of
/// the way from one to the other), its base from its storey and its height.
struct Face {
    ends: [[f64; 2]; 2],
    base: f64,
    height: f64,
    /// Whether it runs from the record's end to its start.
    reversed: bool,
}

/// The lines one way: the name of the cell after each and its two ends, mm,
/// inside the face. The names are not in order.
type Cells = Vec<(usize, [f64; 2])>;

struct Grid {
    face: Face,
    columns: Cells,
    rows: Cells,
}

/// The only offset where `read` finds its structure. What precedes it varies
/// with the segment's own patterns and with the revision.
fn only<T>(v: Data<'_>, what: &str, read: impl Fn(usize) -> Option<T>) -> Result<T> {
    let mut found = (0..v.0.len()).filter_map(read);
    let first = found.next().ok_or_else(|| format!("curtain wall without a readable {what}"))?;
    require(found.next().is_none(), &format!("curtain wall with more than one {what}"))?;
    Ok(first)
}

fn reals<const N: usize>(v: Data<'_>, at: usize) -> Option<[f64; N]> {
    let mut out = [0.; N];
    for (i, x) in out.iter_mut().enumerate() {
        *x = v.number(at + 8 * i).ok()?;
    }
    Some(out)
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < CLOSE
}

/// The ends of the reference line, its length and the height, before the
/// contour of the face along it and up.
fn outline(v: Data<'_>, at: usize) -> Option<([[f64; 3]; 2], f64, f64)> {
    let [length, height] = reals(v, at + 104)?;
    if length <= 0.001 || height <= 0.001 {
        return None;
    }
    let [a, b]: [[f64; 3]; 2] = [reals(v, at)?, reals(v, at + 24)?];
    let run = (b[0] - a[0]).hypot(b[1] - a[1]);
    (close(run, length) && close(a[2], b[2])).then_some(([a, b], length, height))
}

/// A plain face is its rectangle: five points, no arcs, one contour.
fn rectangle(v: Data<'_>, at: usize, length: f64, height: f64) -> Result<()> {
    let plain = [v.int(at + 120)?, v.int(at + 124)?, v.int(at + 128)?] == [5, 0, 1];
    require(plain, "curtain wall with a shaped or curved face")?;
    for (i, [s, z]) in [[0., 0.], [length, 0.], [length, height], [0., height], [0., 0.]].into_iter().enumerate() {
        let p = at + 148 + 16 * i;
        require(close(v.number(p)?, s) && close(v.number(p + 8)?, z), "curtain wall with a shaped face")?;
    }
    Ok(())
}

/// Both lists of lines and where the crossings start: a count, then a name
/// with the way it runs (9 up, 10 across) and its place in the pattern.
fn lines(v: Data<'_>, at: usize) -> Option<(Vec<usize>, Vec<usize>, usize)> {
    let list = |at: usize, way: usize| -> Option<(Vec<usize>, usize)> {
        let n = v.int(at).ok().filter(|n| (2..=1024).contains(n))?;
        let names = (0..n).map(|i| {
            let line = at + 4 + 10 * i;
            (v.short(line + 2) == Ok(way)).then(|| v.short(line).ok())?
        });
        Some((names.collect::<Option<_>>()?, at + 4 + 10 * n))
    };
    let (columns, next) = list(at, 9)?;
    let (rows, nodes) = list(next, 10)?;
    let size = columns.len().checked_mul(rows.len())?.checked_mul(40)?;
    v.bytes(nodes, size).ok()?;
    Some((columns, rows, nodes))
}

/// The parts of the lines' cells inside the face.
fn cells(names: &[usize], places: &[f64], size: f64) -> Result<Cells> {
    require(places.windows(2).all(|p| p[0] < p[1]), "curtain wall grid out of order")?;
    let inside = |x: f64| round(x.clamp(0., size) * 1000.);
    let cells: Cells = names
        .iter()
        .zip(places.windows(2))
        .map(|(&name, p)| (name, [inside(p[0]), inside(p[1])]))
        .filter(|(_, [from, to])| to - from > SAME)
        .collect();
    let whole = cells.first().zip(cells.last()).is_some_and(|(a, b)| a.1[0] == 0. && (b.1[1] - size * 1000.).abs() < SAME);
    require(whole, "curtain wall grid short of its face")?;
    Ok(cells)
}

fn grid(v: Data<'_>) -> Result<Grid> {
    // A grid node can also look like the ends and dimensions of a reference line.
    // Count only candidates followed by the matching face, before testing uniqueness.
    let mut outlines = (0..v.0.len()).filter_map(|at| {
        let (ends, length, height) = outline(v, at)?;
        Some(rectangle(v, at, length, height).map(|()| (ends, length, height)))
    });
    let first = outlines.next().ok_or("curtain wall without a readable reference line")?;
    let mut valid = outlines.flatten();
    let ([a, b], length, height) = first.or_else(|why| valid.next().ok_or(why))?;
    require(valid.next().is_none(), "curtain wall with more than one reference line")?;
    let along = [(b[0] - a[0]) / length, (b[1] - a[1]) / length];
    let (columns, rows, nodes) = only(v, "grid", |at| lines(v, at))?;
    let node = |i: usize, j: usize| reals::<5>(v, nodes + 40 * (i * rows.len() + j)).ok_or("curtain wall grid point");
    let (mut across, mut up) = (Vec::new(), Vec::new());
    for i in 0..columns.len() {
        across.push(node(i, 0)?[0]);
    }
    for j in 0..rows.len() {
        up.push(node(0, j)?[1]);
    }
    for (i, &s) in across.iter().enumerate() {
        for (j, &z) in up.iter().enumerate() {
            let p = node(i, j)?;
            let want = [s, z, a[0] + along[0] * s, a[1] + along[1] * s, a[2] + z];
            require(p.iter().zip(want).all(|(p, q)| close(*p, q)), "curved, slanted or uneven curtain wall")?;
        }
    }
    // The plane of the face: a point of the grid, the way along it and the way out.
    let [.., x, y, z] = node(0, 0)?;
    let out = only(v, "face", |at| {
        let [ox, oy, oz, dx, dy, dz, nx, ny, nz] = reals(v, at)?;
        let here = close(ox, x) && close(oy, y) && close(oz, z) && close(dx, along[0]) && close(dy, along[1]) && close(dz, 0.);
        let square = close(nx * dx + ny * dy, 0.) && close(nz, 0.) && close(nx.hypot(ny), 1.);
        (here && square).then_some([nx, ny])
    })?;
    let reversed = along[0] * out[1] - along[1] * out[0] < 0.;
    let mut ends = [[a[0], a[1]], [b[0], b[1]]];
    if reversed {
        ends.reverse();
    }
    let face = Face { ends, base: a[2], height, reversed };
    Ok(Grid { face, columns: cells(&columns, &across, length)?, rows: cells(&rows, &up, height)? })
}

/// Where a part names its segment: after it, the row and the column.
fn place(v: Data<'_>, segment: Id) -> Option<usize> {
    v.0.windows(16).position(|w| w == segment.to_be_bytes()).map(|at| at + 16)
}

/// How often a list repeats: the shortest run that gives all of it, whose
/// last segment may be cut by the end of the face. `same` compares a cell
/// with its model, and the line at its start with the line there, which for
/// the first of a module is the one that starts the second.
fn period(sizes: &[f64], same: impl Fn(usize, usize, usize) -> bool) -> usize {
    let n = sizes.len();
    let fits = |p: usize| {
        (p..n).all(|i| {
            let (size, model) = (sizes[i], sizes[i % p]);
            same(i, i % p, if i % p == 0 { p } else { i % p }) && ((size - model).abs() < SAME || (i + 1 == n && size < model))
        })
    };
    // A run seen once and a cut piece of it may only look alike.
    (1..=n / 2).find(|&p| fits(p)).unwrap_or(n)
}

type Names = Vec<Vec<Option<String>>>;

impl Project<'_> {
    pub(super) fn curtain_wall(&mut self, id: Id, v: Data<'_>, floor: i32) -> Result<()> {
        let db = self.db;
        let kinds = ["curtain-frame", "curtain-panel"];
        let [frames, panels] = kinds.map(|kind| db.many(v, kind));
        // The default segment of a curtain wall has no parts in it.
        let used = |segment: &Id| frames.iter().chain(&panels).any(|&part| place(db.get(part), *segment).is_some());
        let segments: Vec<Id> = db.many(v, "curtain-segment").into_iter().filter(used).collect();
        let [segment] = segments[..] else {
            return Err(format!("curtain wall of {} segments", segments.len()));
        };
        let grid = grid(db.get(segment))?;
        let (columns, rows) = (grid.columns.len(), grid.rows.len());
        let blank = || -> Names { vec![vec![None; columns]; rows] };
        let (mut cells, mut vertical, mut horizontal) = (blank(), blank(), blank());
        // Left, right, bottom, top: each cell's own.
        let mut borders = [vec![None; rows], vec![None; rows], vec![None; columns], vec![None; columns]];
        let mut base = None;
        let mut unread = 0;
        let cell = |part: Data<'_>, at: usize| -> Option<(usize, usize)> {
            let (row, column) = (part.short(at).ok()?, part.short(at + 2).ok()?);
            let find = |cells: &Cells, name| cells.iter().position(|c| c.0 == name);
            Some((find(&grid.rows, row)?, find(&grid.columns, column)?))
        };
        for part in panels {
            let v = db.get(part);
            let Some(at) = place(v, segment) else { continue };
            let Some((row, column)) = cell(v, at) else {
                unread += 1;
                continue;
            };
            // A deleted panel keeps its cell and has no library part.
            if db.link(v, "object").is_ok() {
                match self.curtain_panel(v) {
                    Ok(name) => cells[row][column] = Some(name),
                    Err(why) => self.report.partial(part, &why),
                }
            }
        }
        for part in frames {
            let v = db.get(part);
            let Some(at) = place(v, segment) else { continue };
            let name = match self.curtain_frame(part, v) {
                Ok(name) => name,
                Err(why) => {
                    self.report.partial(part, &why);
                    continue;
                }
            };
            let (Some((row, column)), Ok(side)) = (cell(v, at), v.short(at + 8)) else {
                unread += 1;
                continue;
            };
            match side {
                0 if column > 0 => vertical[row][column] = Some(name),
                3 if row > 0 => horizontal[row][column] = Some(name),
                3 => borders[2][column] = Some(name),
                6 if row + 1 == rows => borders[3][column] = Some(name),
                // Both ends have one code. The box of the frame says which.
                0x4fff if column == 0 || column + 1 == columns => {
                    let box_of = reals::<4>(v, at + 84);
                    let from = |p: [f64; 2], b: [f64; 4]| ((b[0] + b[2]) / 2. - p[0]).hypot((b[1] + b[3]) / 2. - p[1]);
                    let [start, end] = if grid.face.reversed { [1, 0] } else { [0, 1] };
                    let ends = grid.face.ends;
                    match box_of {
                        Some(b) if columns == 1 && from(ends[end], b) < from(ends[start], b) => borders[1][row] = Some(name),
                        _ if column == 0 => borders[0][row] = Some(name),
                        _ => borders[1][row] = Some(name),
                    }
                }
                _ => {
                    unread += 1;
                    continue;
                }
            }
            // The box stands in the project, the grid on its storey.
            if matches!(side, 0 | 0x4fff) && base.is_none() {
                base = reals::<1>(v, at + 116).map(|[z]| round(z * 1000. - grid.rows[row].1[0]));
            }
        }
        if unread > 0 {
            self.report.partial(id, "curtain wall frames or panels outside its grid");
        }
        if cells.iter().flatten().any(Option::is_none) {
            self.report.partial(id, "curtain wall with empty cells or panels over several");
        }
        // A pattern has one mullion for each of the wall's edges.
        let mut edge = borders.map(|list| {
            let first = list.iter().flatten().next().cloned();
            if list.iter().any(|name| *name != first) {
                self.report.partial(id, "curtain wall border with different frames");
            }
            first
        });

        let size = |cells: &Cells| cells.iter().map(|(_, [from, to])| ((to - from) * 1000.).round() / 1000.).collect::<Vec<_>>();
        let (mut widths, mut heights) = (size(&grid.columns), size(&grid.rows));
        if grid.face.reversed {
            widths.reverse();
            edge.swap(0, 1);
            for list in cells.iter_mut().chain(&mut horizontal) {
                list.reverse();
            }
            // Each line moves from the start of one cell to that of the next.
            for list in &mut vertical {
                list[1..].reverse();
            }
        }
        // A grid that repeats stays one the type can repeat.
        let wide = period(&widths, |i, j, line| {
            cells.iter().chain(&horizontal).all(|list| list[i] == list[j]) && vertical.iter().all(|list| list[i] == list[line])
        });
        let high = period(&heights, |i, j, line| cells[i] == cells[j] && vertical[i] == vertical[j] && horizontal[i] == horizontal[line]);
        // The first line of a module is the wall's edge the first time only.
        let next = if wide < columns { wide } else { usize::from(columns > 1) };
        vertical.iter_mut().for_each(|list| list[0] = list[next].clone());
        let next = if high < rows { high } else { usize::from(rows > 1) };
        horizontal[0] = horizontal[next].clone();
        require(wide <= MAX_SEGMENTS && high <= MAX_SEGMENTS, "curtain wall pattern too long")?;
        widths.truncate(wide);
        heights.truncate(high);
        for list in [&mut cells, &mut vertical, &mut horizontal] {
            list.truncate(high);
            list.iter_mut().for_each(|row| row.truncate(wide));
        }
        let pick = |name: &Option<String>| name.as_ref().map(|name| json!({"type":name}));
        let picks = |list: &Names| json!(list.iter().map(|row| row.iter().map(pick).collect::<Vec<_>>()).collect::<Vec<_>>());
        let [left, right, bottom, top] = edge.each_ref().map(pick);
        let pattern = json!({
            "columns":{"segments":widths},"rows":{"segments":heights},
            "panels":cells,"vertical":picks(&vertical),"horizontal":picks(&horizontal),
            "borders":{"left":left,"right":right,"bottom":bottom,"top":top},
            "min_panel":MIN_PANEL,"corner":null,"panel":null,"mullion":null,
        });
        let what = format!("curtain wall {pattern}");
        let mark = super::marks::element_id(v, 106).unwrap_or_default();
        let name = self.type_name("wall", &what, format!("Curtain Wall {mark}").trim());
        if !self.types.contains_key(&what) {
            construct(&mut self.session, "type", &json!({"category":"wall","name":name,"curtain":pattern}))?;
            self.types.insert(what, name.clone());
        }
        let level = &self.levels[&floor];
        let m = &self.session.model;
        // The record draws the grid's plane, a native curtain wall its exterior face.
        let front = m.types.wall.get(&name).and_then(|t| t.curtain.as_ref());
        let front = front.and_then(|l| openarchistudio_core::curtain::envelope(m, l)).map_or(0., |(front, _)| front);
        let base = base.map_or_else(|| round(grid.face.base * 1000.), |base| round(base - level.elevation));
        let [a, b] = grid.face.ends.map(|[x, y]| P2(x * 1000., y * 1000.));
        let shift = (b - a).unit().perp() * front;
        let points = [a + shift, b + shift].map(|p| [round(p.0), round(p.1)]);
        let wall = json!({
            "level":native_guid(level.source),"type":name,
            "points":points,
            "height":round(grid.face.height * 1000.),"base_offset":base,
            "location":"exterior-finish",
        });
        let reply = construct(&mut self.session, "wall", &wall)?;
        identify(&mut self.session, &reply, id)?;
        self.report.partial(id, "curtain wall with rectangular frames and plain panels");
        Ok(())
    }

    fn curtain_params(&self, v: Data<'_>) -> Result<Params> {
        Params::load(self.db, self.db.link(self.db.one(v, "object")?, "part")?, "curtain")
    }

    /// The building material, or the surface that overrides it.
    fn curtain_material(&self, p: &Params, building: &str, flag: &str, surface: &str) -> Result<String> {
        if p.get(flag) == 1.
            && let Some(name) = self.surfaces.get(&(p.get(surface) as usize))
        {
            return Ok(name.clone());
        }
        require(p.has(building), "curtain wall part without a building material")?;
        let index = p.get(building) as usize;
        match self.building_names.get(&index) {
            Some(name) => Ok(name.clone()),
            None => self.finish(*self.materials.get(&index).ok_or("unknown building material")?).map(str::to_owned),
        }
    }

    fn curtain_type(&mut self, category: &str, title: &str, mut ty: Value) -> Result<String> {
        let what = format!("{category} {ty}");
        let name = self.type_name(category, &what, title);
        if !self.types.contains_key(&what) {
            ty["category"] = json!(category);
            ty["name"] = json!(name);
            construct(&mut self.session, "type", &ty)?;
            self.types.insert(what, name.clone());
        }
        Ok(name)
    }

    fn curtain_panel(&mut self, v: Data<'_>) -> Result<String> {
        let p = self.curtain_params(v)?;
        let thickness = p.get("ac_thickness");
        require(thickness > 0., "curtain wall panel without a thickness")?;
        let material = self.curtain_material(&p, "panelbmat", "boverrideoutsurf", "outsidesurface")?;
        let ty = json!({"thickness":thickness,"material":material,"offset":0});
        self.curtain_type("curtainpanel", &format!("{material} {thickness}"), ty)
    }

    fn curtain_frame(&mut self, id: Id, v: Data<'_>) -> Result<String> {
        let p = self.curtain_params(v)?;
        let [width, depth, back] = ["ac_framewidth", "ac_framedepth", "ac_framebackdepth"].map(|key| p.get(key));
        require(width > 0. && depth > 0. && p.has("ac_framebackdepth"), "curtain wall frame without a section")?;
        if p.has("ac_frameoffsetside") && (p.get("ac_frameoffsetside") - width / 2.).abs() > SAME {
            self.report.partial(id, "curtain wall frame beside its grid line");
        }
        let material = self.curtain_material(&p, "ac_cwframebuildmat", "boverridesurface", "matframe")?;
        // The depth behind the grid's plane. The rest of it stands outside.
        let ty = json!({"width":width,"depth":depth,"offset_x":0,"offset_y":round(depth / 2. - back),"material":material});
        self.curtain_type("mullion", &format!("{material} {width} x {depth}"), ty)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rof::Records;
    use openarchistudio_core::curtain::{self, Address};
    use openarchistudio_core::model::Model;
    use openarchistudio_core::progress::Progress;

    const UP: [f64; 3] = [0., 0.9, 2.4];

    fn key(n: u8) -> Id {
        Id::from_be_bytes([n; 16])
    }

    fn real(b: &mut Vec<u8>, values: &[f64]) {
        b.extend(values.iter().flat_map(|x| x.to_le_bytes()));
    }

    fn word(b: &mut Vec<u8>, values: &[u32]) {
        b.extend(values.iter().flat_map(|x| x.to_le_bytes()));
    }

    fn text(at: usize, value: &str) -> Vec<u8> {
        let mut b = vec![0; at];
        word(&mut b, &[value.encode_utf16().count() as u32]);
        b.extend(value.encode_utf16().flat_map(u16::to_le_bytes));
        b
    }

    /// A face running north from (2, 1), its lines at `across` and [`UP`].
    fn segment(length: f64, across: &[f64], out: f64) -> Vec<u8> {
        segment_with_rows(length, across, out, &UP)
    }

    fn segment_with_rows(length: f64, across: &[f64], out: f64, rows: &[f64]) -> Vec<u8> {
        let height = UP[2];
        let mut b = vec![0; 61];
        real(&mut b, &[2., 1., 0.3, 2., 1. + length, 0.3]);
        b.extend([0; 56]);
        real(&mut b, &[length, height]);
        word(&mut b, &[5, 0, 1]);
        b.extend([0; 16]);
        real(&mut b, &[0., 0., length, 0., length, height, 0., height, 0., 0.]);
        b.extend([0; 7]);
        real(&mut b, &[2., 1. + across[0], 0.3, 0., 1., 0., out, 0., 0.]);
        word(&mut b, &[1, 1]);
        for (first, way, n) in [(21, 9_u16, across.len()), (0, 10, rows.len())] {
            word(&mut b, &[n as u32]);
            for i in 0..n {
                b.extend((first + i as u16).to_le_bytes());
                b.extend(way.to_le_bytes());
                b.extend([0; 6]);
            }
        }
        for s in across {
            for &z in rows {
                real(&mut b, &[*s, z, 2., 1. + s, 0.3 + z]);
            }
        }
        b.extend([0; 9]);
        b
    }

    fn params(list: &[(&str, u16, f64)]) -> Vec<u8> {
        let mut b = vec![0; 73 + 72 * list.len()];
        b[57] = list.len() as u8;
        for (i, (name, code, value)) in list.iter().enumerate() {
            let at = 73 + 72 * i;
            b[at..at + 2].copy_from_slice(&code.to_le_bytes());
            let bytes = if *code == 2 { value.to_le_bytes() } else { (*value as u64).to_le_bytes() };
            b[at + 16..at + 24].copy_from_slice(&bytes);
            b[at + 24..at + 24 + name.len()].copy_from_slice(name.as_bytes());
        }
        b
    }

    fn frame(width: f64, depth: f64, back: f64) -> Vec<u8> {
        params(&[
            ("ac_frameWidth", 2, width),
            ("ac_frameDepth", 2, depth),
            ("ac_frameBackDepth", 2, back),
            ("ac_frameOffsetSide", 2, width / 2.),
            ("ac_CWFrameBuildMat", 16, 31.),
        ])
    }

    /// The storey at 0.5 m; library parts for a border, an upright, a rail
    /// and a panel (10 to 13); the segments 2 and 3, the second with no parts.
    fn source(length: f64, across: &[f64], out: f64) -> Records {
        let mut db = Records::default();
        let linked = |mut b: Vec<u8>, ids: &[u8]| {
            b.extend(ids.iter().flat_map(|&n| key(n).to_be_bytes()));
            b
        };
        let storey = db.ground();
        let panel = params(&[("ac_thickness", 2, 0.03), ("panelBMat", 16, 32.), ("bOverrideOutSurf", 13, 0.), ("outsideSurface", 9, 7.)]);
        for (n, table) in [(10, frame(0.1, 0.2, 0.15)), (11, frame(0.06, 0.16, 0.12)), (12, frame(0.05, 0.1, 0.11)), (13, panel)] {
            db.add(key(n), "object", linked(Vec::new(), &[n + 10]));
            db.add(key(n + 10), "part", linked(Vec::new(), &[n + 20]));
            db.add(key(n + 20), "params", table);
        }
        db.add(key(2), "curtain-segment", segment(length, across, out));
        db.add(key(3), "curtain-segment", vec![0; 300]);
        let mut next = 100;
        let mut wall = text(106, "F-1");
        wall.extend(storey.to_be_bytes());
        wall.extend([2, 3].iter().flat_map(|&n| key(n).to_be_bytes()));
        let mut part = |db: &mut Records, kind, library: u8, row: usize, column: usize, side: u16, box_of: [f64; 6]| {
            let mut b = key(2).to_be_bytes().to_vec();
            b.extend([row as u8, 0, 21 + column as u8, 0, 0, 0, 0, 0]);
            b.extend(side.to_le_bytes());
            b.resize(16 + 84, 0);
            real(&mut b, &box_of);
            db.add(key(next), kind, linked(b, &[library]));
            wall.extend(key(next).to_be_bytes());
            next += 1;
        };
        let inside = |x: f64| 1. + x.clamp(0., length);
        for row in 0..UP.len() - 1 {
            let z = [0.8 + UP[row], 0.8 + UP[row + 1]];
            for column in 0..across.len() - 1 {
                let [from, to] = [inside(across[column]), inside(across[column + 1])];
                part(&mut db, "curtain-panel", 13, row, column, 0, [0.; 6]);
                let rail = if row == 0 { 10 } else { 12 };
                part(&mut db, "curtain-frame", rail, row, column, 3, [2., from, 2., to, z[0], z[0]]);
                if row + 2 == UP.len() {
                    part(&mut db, "curtain-frame", 10, row, column, 6, [2., from, 2., to, z[1], z[1]]);
                }
                if column > 0 {
                    part(&mut db, "curtain-frame", 11, row, column, 0, [2., from, 2., from, z[0], z[1]]);
                }
            }
            for (column, y) in [(0, 1.), (across.len() - 2, 1. + length)] {
                part(&mut db, "curtain-frame", 10, row, column, 0x4fff, [2., y, 2., y, z[0], z[1]]);
            }
        }
        db.add(key(1), "curtain-wall", wall);
        db
    }

    fn read(db: &Records, check: impl FnOnce(&Project<'_>, Result<()>)) {
        let progress = Progress::new();
        let mut project = Project::new(db, &progress).unwrap();
        for (i, name) in [(31, "Anodised"), (32, "Pane")] {
            project.plain_material(i, i, name);
            project.materials.insert(i, i);
        }
        if let Some(level) = project.levels.get_mut(&0) {
            level.elevation = 500.;
        }
        let done = project.element("curtain-wall", key(1), db.get(key(1)), 0);
        check(&project, done);
    }

    #[test]
    fn curtain_wall_keeps_its_cut_cells_frames_and_panels_on_the_drawn_line() {
        // The pattern starts before the face and goes on past it.
        let across = [-0.4, 0.8, 2., 3.2];
        for (out, start) in [(-1., 1000.), (1., 3700.)] {
            read(&source(2.7, &across, out), |project, done| {
                done.unwrap();
                let m = &project.session.model;
                let wall = m.wall(native_guid(key(1))).unwrap();
                // The frames stand 50 mm out of the drawn line, which keeps the grid.
                assert_eq!((wall.start.0, wall.start.1, wall.height, wall.base_offset), (2000. + 50. * out, start, 2400., 300.));
                assert!((curtain::grid_plane(m, wall) + 50.).abs() < 1e-6);
                let pattern = m.types.wall[&wall.type_name].curtain.as_ref().unwrap();
                let expected = if out < 0. { [800., 1200., 700.] } else { [700., 1200., 800.] };
                assert_eq!(pattern.columns.segments, expected);
                assert_eq!(pattern.rows.segments, [900., 1500.]);
                let laid = curtain::layout(m, wall);
                let count = |f: fn(&Address) -> bool| laid.parts.iter().filter(|p| f(&p.address)).count();
                assert_eq!(count(|a| matches!(a, Address::Cell { .. })), 6);
                // Two lines in two rows and both ends, one line in three cells and both edges.
                assert_eq!(count(|a| matches!(a, Address::Vertical { .. })), 8);
                assert_eq!(count(|a| matches!(a, Address::Horizontal { .. })), 9);
                let border = &m.types.mullion[&pattern.borders.left.as_ref().unwrap().type_name];
                assert_eq!((border.width(), border.depth(), border.offset_y), (100., 200., -50.));
                let rail = &m.types.mullion[&pattern.horizontal[1][0].as_ref().unwrap().type_name];
                assert_eq!((rail.width(), rail.depth(), rail.offset_y), (50., 100., -60.));
                assert!(rail.material.starts_with("Anodised"));
                let panel = &m.types.curtain_panel[pattern.panels[0][0].as_ref().unwrap()];
                assert_eq!(panel.thickness, 30.);
                assert!(panel.material.starts_with("Pane"));
                let mut whole = Model::clone(m);
                whole.resolve();
                crate::sync_attributes(&mut whole);
                whole.check().unwrap();
            });
        }
    }

    #[test]
    fn a_grid_that_repeats_stays_a_short_pattern() {
        read(&source(4.2, &[0., 1.2, 2.4, 3.6, 4.8], -1.), |project, done| {
            done.unwrap();
            let m = &project.session.model;
            let wall = m.wall(native_guid(key(1))).unwrap();
            let pattern = m.types.wall[&wall.type_name].curtain.as_ref().unwrap();
            assert_eq!(pattern.columns.segments, [1200.]);
            let columns = curtain::layout(m, wall).columns;
            assert_eq!(columns.len(), 4);
            assert!(pattern.vertical.iter().all(|row| row[0].is_some()));
        });
    }

    #[test]
    fn a_single_panel_grid_does_not_add_a_second_reference_line() {
        let face = segment_with_rows(2.4, &[0., 2.4], -1., &[0., 2.4]);
        let grid = grid(Data(&face)).unwrap();
        assert_eq!((grid.columns.len(), grid.rows.len()), (1, 1));
    }

    #[test]
    fn curtain_walls_of_another_shape_are_reported_and_damaged_ones_refused() {
        let across = [0., 1.2, 2.4];
        let refused = |bytes: Vec<u8>, why: &str| {
            let mut db = source(2.4, &across, -1.);
            db.replace(key(2), bytes);
            read(&db, |project, done| {
                let error = done.unwrap_err();
                assert!(error.contains(why), "{error}");
                assert!(project.session.model.wall(native_guid(key(1))).is_none());
            });
        };
        let good = segment(2.4, &across, -1.);
        // A corner of the face lowered, as under a sloping roof.
        let mut shaped = good.clone();
        shaped[61 + 148 + 40..61 + 148 + 48].copy_from_slice(&1.9_f64.to_le_bytes());
        refused(shaped, "shaped");
        // The last point of the grid off the plane of the rest.
        let mut slanted = good.clone();
        let at = good.len() - 9 - 24;
        slanted[at..at + 8].copy_from_slice(&2.2_f64.to_le_bytes());
        refused(slanted, "slanted");
        // Every shorter record, without a panic.
        for end in (0..good.len() - 9).step_by(7) {
            assert!(super::grid(Data(&good[..end])).is_err(), "{end}");
        }
    }
}
