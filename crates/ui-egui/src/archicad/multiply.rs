//! Ctrl+U. The dialog owns no live handles to elements. Until the last point,
//! the tool uses the copy tool's snap, tracker and work plane, without copying.
use super::*;

mod dialog;

type Point = [f64; 3];
const LIMIT: usize = 1000;
const EPS: f64 = 1e-6;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Drag,
    Rotate,
    Elevate,
    Matrix,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Input {
    Both,
    Increment,
    Spread,
    Distribute,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Turn {
    None,
    Along,
    Random,
}

#[derive(Clone, Copy)]
pub(crate) struct Options {
    mode: Mode,
    input: Input,
    counts: [usize; 2],
    spacing: [f64; 2],
    angle: f64,
    omit_end: bool,
    z_step: f64,
    z_extent: f64,
    vertical: f64,
    pick_height: bool,
    auto_level: bool,
    turn: Turn,
    long_arc: bool,
    vector: Point,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            mode: Mode::Drag,
            input: Input::Both,
            counts: [1, 1],
            spacing: [1000.; 2],
            angle: 30.,
            omit_end: false,
            z_step: 1000.,
            z_extent: 3000.,
            vertical: 0.,
            pick_height: false,
            auto_level: false,
            turn: Turn::None,
            long_arc: false,
            vector: [0.; 3],
        }
    }
}

#[derive(Clone)]
pub(crate) struct Settings {
    model: Weak<Model>,
    sheet: Sheet,
    ids: Vec<Id>,
    options: Options,
    seed: u64,
    base_z: Option<f64>,
}

// A single change_level can take a set of copies only when all their bases
// have the same height. A host's children follow it; never rehome them alone.
fn common_base(m: &Model, ids: &[Id]) -> Option<f64> {
    if !openarchistudio_core::relevel::can_change_level(m, ids) {
        return None;
    }
    let base = |id| {
        Some(match m.elements.get(id)? {
            Element::Wall(w) => m.own_base(w),
            Element::Column(c) | Element::StructuralColumn(c) | Element::Footing(c) => m.column_own_base(c),
            Element::Component(c) => m.elevation(c.level) + c.offset,
            Element::Floor(f) => m.elevation(f.level) + f.offset,
            Element::Ceiling(f) => m.elevation(f.level) + f.offset,
            Element::Roof(r) => m.elevation(r.level) + r.offset,
            Element::Stair(s) => m.elevation(s.level) - s.base_offset,
            Element::Railing(r) => m.elevation(r.level) + r.base_offset,
            _ => return None,
        })
    };
    let z = base(*ids.first()?)?;
    ids.iter().all(|id| base(*id) == Some(z)).then_some(z)
}

impl Settings {
    pub(super) fn new(app: &BimApp) -> Self {
        let model = &app.session.model;
        let ids = app.selection.clone();
        let base_z = common_base(model, &ids);
        let mut options = app.ac.multiply_options;
        if base_z.is_none() {
            options.auto_level = false;
        }
        Self { model: Arc::downgrade(model), sheet: app.sheet, ids, options, seed: model.next_id, base_z }
    }

    fn current(&self, app: &BimApp) -> bool {
        self.sheet == app.sheet && self.ids == app.selection && self.model.ptr_eq(&Arc::downgrade(&app.session.model))
    }

    fn vertical_pick(&self) -> bool {
        self.sheet == Sheet::View3D && self.options.pick_height
    }
}

#[derive(Clone, Copy)]
pub(crate) struct CopyAt {
    pub(crate) anchor: P2,
    delta: Point,
    pub(crate) angle: f64,
}

impl CopyAt {
    pub(crate) fn target(&self) -> P2 {
        self.anchor + xy(self.delta)
    }

    pub(crate) fn transform(&self, q: Point) -> Point {
        let p = self.target() + turn(xy(q) - self.anchor, self.angle);
        [p.0, p.1, q[2] + self.delta[2]]
    }
}

fn xy(q: Point) -> P2 {
    P2(q[0], q[1])
}

fn turn(p: P2, angle: f64) -> P2 {
    let (s, c) = angle.to_radians().sin_cos();
    P2(p.0 * c - p.1 * s, p.0 * s + p.1 * c)
}

fn sweep(u: P2, v: P2, long: bool) -> f64 {
    let a = (u.0 * v.1 - u.1 * v.0).atan2(u.dot(v)).to_degrees();
    if long { a - a.signum() * 360. } else { a }
}

fn nonzero(n: f64) -> Result<f64, &'static str> {
    if n.is_finite() && n.abs() > EPS { Ok(n) } else { Err(msg!("Choose a nonzero increment.")) }
}

fn check_count(n: usize) -> Result<(), &'static str> {
    if n == 0 {
        Err(msg!("The interval does not fit. Extend the range."))
    } else if n > LIMIT {
        Err(msg!("At most 1000 copies are allowed."))
    } else {
        Ok(())
    }
}

impl Options {
    // Measured in mm for a line or an axis, in degrees for an arc.
    // The direction of a spread is determined by the cursor, not the sign of a field.
    fn axis(&self, axis: usize, extent: f64, step: Option<f64>) -> Result<(usize, f64), &'static str> {
        let length = nonzero(extent)?;
        let n = self.counts[axis];
        check_count(n)?;
        let (count, pitch) = match self.input {
            Input::Increment => (n, length),
            Input::Distribute => (n - usize::from(self.omit_end), length / n as f64),
            Input::Both | Input::Spread => {
                let spacing = if self.mode == Mode::Rotate { self.angle } else { self.spacing[axis] };
                let pitch = nonzero(step.unwrap_or(spacing).abs())?.copysign(length);
                (((length / pitch + 1e-9).floor()) as usize, pitch)
            }
        };
        check_count(count)?;
        Ok((count, pitch))
    }

    fn manual_z(&self) -> Result<Vec<CopyAt>, &'static str> {
        let extent = if self.input == Input::Increment { self.z_step } else { self.z_extent };
        let (count, step) = self.axis(0, extent, Some(self.z_step))?;
        Ok(repeat(count, [0., 0., step]))
    }
}

fn repeat(count: usize, step: Point) -> Vec<CopyAt> {
    (1..=count).map(|i| CopyAt { anchor: P2(0., 0.), delta: step.map(|v| v * i as f64), angle: 0. }).collect()
}

pub(crate) struct Placement {
    settings: Box<Settings>,
    start: Option<Point>,
    radius: Option<P2>,
    sample: Option<Point>,
    // The last pick can be an independent vertical increment in the 3D window.
    height_from: Option<Point>,
}

impl Placement {
    fn new(settings: Box<Settings>) -> Self {
        Self { settings, start: None, radius: None, sample: None, height_from: None }
    }

    pub(crate) fn radius(&self) -> Option<P2> {
        self.radius
    }

    pub(crate) fn vertical_axis(&self) -> Option<Point> {
        self.height_from.or_else(|| if self.settings.options.mode == Mode::Elevate { self.start } else { None })
    }

    pub(crate) fn prompt(&self) -> &'static str {
        let o = &self.settings.options;
        if self.height_from.is_some() {
            return msg!("Set the vertical offset between copies.");
        }
        if self.start.is_none() {
            return if o.mode == Mode::Rotate {
                msg!("Click the centre of rotation.")
            } else {
                msg!("Click a base point to measure from.")
            };
        }
        if o.mode == Mode::Rotate && self.radius.is_none() {
            return msg!("Pick the starting point of the arc.");
        }
        let increment = matches!(o.input, Input::Both | Input::Increment) && self.sample.is_none();
        match (o.mode, increment) {
            (Mode::Rotate, true) => msg!("Set the angular increment."),
            (Mode::Rotate, false) => msg!("Pick the end of the arc."),
            (Mode::Matrix, true) => msg!("Set the diagonal of one grid cell."),
            (Mode::Matrix, false) => msg!("Pick the opposite corner of the matrix."),
            (Mode::Elevate, true) => msg!("Set the vertical increment."),
            (Mode::Elevate, false) => msg!("Set the total height."),
            (_, true) => msg!("Set the distance between copies."),
            (_, false) => msg!("Click the end of the range."),
        }
    }

    // Same sequence for preview and commit. Random orientations are stable
    // for the lifetime of a gesture, even if the pointer moves back and forth.
    fn copies(&self, cursor: Point) -> Result<Vec<CopyAt>, &'static str> {
        let o = self.settings.options;
        let Some(start) = self.start else { return Ok(Vec::new()) };
        let end = self.height_from.unwrap_or(cursor);
        let dz = match self.height_from {
            Some(p) => cursor[2] - p[2],
            None if self.settings.vertical_pick() => 0.,
            None => o.vertical,
        };
        let v = xy(end) - xy(start);
        let sample = self.sample.map(|p| xy(p) - xy(start));
        let axis = |k, length, step| {
            if o.input == Input::Both && self.sample.is_none() { Ok((1, nonzero(length)?)) } else { o.axis(k, length, step) }
        };
        let mut state = self.settings.seed;
        let mut make = |i: usize, anchor: P2, by: P2, angle: f64| {
            let angle = match o.turn {
                Turn::None => 0.,
                Turn::Along => angle,
                Turn::Random => {
                    state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
                    (state >> 32) as f64 * (360. / 4294967296.)
                }
            };
            CopyAt { anchor, delta: [by.0, by.1, dz * i as f64], angle }
        };
        Ok(match o.mode {
            Mode::Drag => {
                let dir = sample.unwrap_or(v);
                let length = nonzero(dir.length())?;
                let u = dir * (1. / length);
                let (n, d) = axis(0, v.dot(u), sample.map(|_| length))?;
                (1..=n).map(|i| make(i, xy(start), u * (d * i as f64), 0.)).collect()
            }
            Mode::Rotate => {
                let Some(anchor) = self.radius else {
                    nonzero(v.length())?;
                    return Ok(Vec::new());
                };
                nonzero(v.length())?;
                let u = anchor - xy(start);
                let mut angle = sweep(u, v, o.long_arc);
                let pitch = sample.map(|s| sweep(u, s, o.long_arc));
                if let Some(step) = pitch {
                    angle = (angle * step.signum()).rem_euclid(360.) * step.signum();
                    if angle.abs() <= EPS {
                        angle = step.signum() * 360.;
                    }
                }
                let (n, d) = axis(0, angle, pitch)?;
                (1..=n)
                    .map(|i| {
                        let a = i as f64 * d;
                        make(i, anchor, turn(u, a) - u, a)
                    })
                    .collect()
            }
            Mode::Elevate => {
                let (n, step) = axis(0, end[2] - start[2], self.sample.map(|p| p[2] - start[2]))?;
                repeat(n, [0., 0., step])
            }
            Mode::Matrix => {
                let (nx, dx) = axis(0, v.0, sample.map(|p| p.0))?;
                let (ny, dy) = axis(1, v.1, sample.map(|p| p.1))?;
                let count = (nx + 1) * (ny + 1) - 1;
                check_count(count)?;
                let mut copies = Vec::with_capacity(count);
                for y in 0..=ny {
                    for x in 0..=nx {
                        if x != 0 || y != 0 {
                            copies.push(CopyAt { anchor: xy(start), delta: [dx * x as f64, dy * y as f64, 0.], angle: 0. });
                        }
                    }
                }
                copies
            }
        })
    }

    pub(crate) fn preview(&self, q: Point) -> Vec<CopyAt> {
        self.copies(q).unwrap_or_default()
    }

    fn pick(&mut self, q: Point) -> Result<Option<Vec<CopyAt>>, &'static str> {
        let o = self.settings.options;
        let copies = self.copies(q)?;
        if self.start.is_none() {
            self.start = Some(q);
        } else if o.mode == Mode::Rotate && self.radius.is_none() {
            self.radius = Some(xy(q));
        } else if o.input == Input::Both && self.sample.is_none() {
            self.sample = Some(q);
        } else if matches!(o.mode, Mode::Drag | Mode::Rotate) && self.settings.vertical_pick() && self.height_from.is_none() {
            self.height_from = Some(q);
        } else {
            return Ok(Some(copies));
        }
        Ok(None)
    }
}

impl BimApp {
    pub(super) fn check_multiply(&mut self) {
        if let Some(placing) = &self.ac.multiply {
            if !matches!(self.tool, Tool::Copy(_)) {
                self.ac.multiply = None;
            } else if !placing.settings.current(self) {
                self.set_tool(Tool::Modify);
                self.status = Status { text: t(msg!("The view, selection or project changed. Start Multiply again.")).into(), error: true };
            }
        }
    }

    pub(crate) fn multiply_point(&mut self, q: Point) -> bool {
        if self.ac.multiply.is_none() || !matches!(self.tool, Tool::Copy(_)) {
            return false;
        }
        self.check_multiply();
        let Some(mut placing) = self.ac.multiply.take() else { return true };
        self.clear_typed();
        self.status = Status::default();
        match placing.pick(q) {
            Ok(Some(copies)) => {
                let o = placing.settings.options;
                let centre = placing.start.filter(|_| o.mode == Mode::Rotate && o.turn == Turn::Along).map(xy);
                if self.multiply_commit(&placing.settings, &copies, centre) {
                    self.set_tool(Tool::Modify);
                    return true;
                }
            }
            Ok(None) => {
                self.tool = Tool::Copy(placing.height_from.or(placing.start).map(xy));
            }
            Err(message) => self.status = Status { text: t(message).into(), error: true },
        }
        self.ac.multiply = Some(placing);
        true
    }

    // One undo record in a single-user or shared session. A rotated copy with
    // lift, or a home story change, needs the exact ids returned by its copy.
    // These are numeric JSON arguments, never user-authored script input.
    fn multiply_commit(&mut self, s: &Settings, copies: &[CopyAt], centre: Option<P2>) -> bool {
        if !s.current(self) {
            self.status = Status { text: t(msg!("The view, selection or project changed. Start Multiply again.")).into(), error: true };
            return false;
        }
        let base = s.base_z.filter(|_| s.options.auto_level && copies.iter().any(|c| c.delta[2] != 0.));
        let result = if let Some(p) = centre.filter(|_| copies.iter().all(|c| c.delta[2] == 0.)) {
            let commands: Vec<_> =
                copies.iter().map(|c| ("rotate", json!({"ids":s.ids,"copy":true,"angle":c.angle,"about":[p.0,p.1]}))).collect();
            self.exec_batch(msg!("Multiply selection"), &commands)
        } else if base.is_none() && copies.iter().all(|c| c.angle == 0.) {
            let commands: Vec<_> = copies.iter().map(|c| ("copy", json!({"ids":s.ids,"by":c.delta}))).collect();
            self.exec_batch(msg!("Multiply selection"), &commands)
        } else {
            let mut batch = Vec::new();
            for c in copies {
                let mut ids = "$last.ids";
                if let Some(p) = centre {
                    batch.push(format!("copy {}", json!({"ids":s.ids,"by":[0.,0.,c.delta[2]]})));
                    batch.push(format!("rotate {}", json!({"ids":ids,"angle":c.angle,"about":[p.0,p.1]})));
                    ids = "$-2.ids";
                } else {
                    batch.push(format!("copy {}", json!({"ids":s.ids,"by":c.delta})));
                }
                if centre.is_none() && c.angle != 0. {
                    let p = c.target();
                    batch.push(format!("rotate {}", json!({"ids":ids,"about":[p.0,p.1],"angle":c.angle})));
                    ids = "$-2.ids";
                }
                if let Some(level) = base.and_then(|z| self.session.model.camera_level(z + c.delta[2])) {
                    batch.push(format!("change_level {}", json!({"ids":ids,"level":level})));
                }
            }
            self.exec_script(&batch.join("\n"))
        };
        match result {
            Ok(_) => {
                self.status = Status::default();
                true
            }
            Err(text) => {
                self.status = Status { text, error: true };
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ac_multiply_angular_spread_distribution_and_bounds() {
        let o = Options { mode: Mode::Rotate, input: Input::Spread, angle: 30., ..Default::default() };
        assert_eq!(o.axis(0, -95., None), Ok((3, -30.)));
        assert!(o.axis(0, 29., None).is_err());
        let o = Options { input: Input::Distribute, counts: [4, 1], omit_end: true, ..o };
        assert_eq!(o.axis(0, 360., None), Ok((3, 90.)));
        assert_eq!(o.axis(0, -90., None), Ok((3, -22.5)));
        let o = Options { mode: Mode::Drag, input: Input::Spread, spacing: [1., 1.], ..o };
        assert!(o.axis(0, 1001., None).is_err());
        assert_eq!(o.axis(0, 1000., None), Ok((1000, 1.)));
    }

    #[test]
    fn ac_multiply_angular_increment_lift_and_home_story_use_the_copy_ids() {
        let mut session = Session::new();
        session.script("wall {\"points\":[[1000,0],[3000,0]]}\nlevel {\"name\":\"Above\",\"elevation\":3500}").unwrap();
        let mut app = BimApp::new(session);
        let id = app.session.model.elements.iter().find(|(_, e)| matches!(e, Element::Wall(_))).map(|(id, _)| *id).unwrap();
        app.selection = vec![id];
        app.ac.multiply_options = Options {
            mode: Mode::Rotate,
            input: Input::Increment,
            turn: Turn::Along,
            vertical: 3500.,
            auto_level: true,
            ..Default::default()
        };
        app.set_tool(Tool::Copy(None));
        app.ac.multiply = Some(Placement::new(Box::new(Settings::new(&app))));
        for p in [[0., 0., 0.], [1000., 0., 0.], [0., 1000., 0.]] {
            assert!(app.multiply_point(p));
        }
        assert!(!app.status.error, "{}", app.status.text);
        let m = &app.session.model;
        let copy = m
            .elements
            .iter()
            .find_map(|(k, e)| match e {
                Element::Wall(w) if *k != id => Some(w),
                _ => None,
            })
            .unwrap();
        assert_eq!((copy.start, copy.end), (P2(0., 1000.), P2(0., 3000.)));
        assert_eq!(m.base_z(copy), 3500.);
        let original = m.wall(id).unwrap();
        assert_eq!(m.top_z(copy) - m.base_z(copy), m.top_z(original) - m.base_z(original));
        assert_eq!(copy.top_level, original.top_level);
        assert_eq!(m.elevation(copy.level), 3500.);
        app.run("undo", json!({})).unwrap();
        assert_eq!(app.session.model.elements.values().filter(|e| matches!(e, Element::Wall(_))).count(), 1);
    }

    #[test]
    fn ac_multiply_3d_vertical_preview_matches_the_numeric_elevation() {
        let mut app = BimApp::new(Session::new());
        app.sheet = Sheet::View3D;
        let o = Options {
            mode: Mode::Elevate,
            input: Input::Distribute,
            counts: [3, 1],
            pick_height: true,
            z_extent: -9000.,
            ..Default::default()
        };
        app.ac.multiply_options = o;
        let mut placing = Placement::new(Box::new(Settings::new(&app)));
        placing.pick([200., 300., 3500.]).unwrap();
        let at = [200., 300., -5500.];
        assert_eq!(placing.vertical_axis(), Some([200., 300., 3500.]));
        let heights = |copies: Vec<CopyAt>| copies.iter().map(|copy| copy.transform([0., 0., 3500.])[2]).collect::<Vec<_>>();
        let want = [500., -2500., -5500.];
        assert_eq!(heights(placing.preview(at)), want);
        assert_eq!(heights(placing.pick(at).unwrap().unwrap()), want);
        assert_eq!(heights(o.manual_z().unwrap()), want);
    }
}
