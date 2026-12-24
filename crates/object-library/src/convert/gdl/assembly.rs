//! Detailed 3D assemblies from numeric project inputs. Reuse the bounded
//! expression and flow parser. Keep outer dimension changes as native
//! transforms, and reject the entire assembly on any unsupported primitive.
use super::*;
use geometry::{Mesh, P, Plane, cross, dot, shift, unit};
pub(super) mod geometry;

#[derive(Clone)]
struct Placement {
    basis: Frame,
    origin: P,
    scale: [String; 3],
    offset: [String; 3],
}

impl Default for Placement {
    fn default() -> Self {
        Self {
            basis: Frame::default(),
            origin: [0.; 3],
            scale: std::array::from_fn(|_| "1".into()),
            offset: std::array::from_fn(|_| "0".into()),
        }
    }
}

impl Placement {
    fn change(&mut self, op: &str, args: &[String]) -> Result<()> {
        let mut move_on = |i: usize, d: &str| -> Result<()> {
            if let Ok(n) = number(d) {
                self.origin = shift(self.origin, n * 1000., self.basis.axes[i]);
            } else {
                for (j, &k) in self.basis.axes[i].iter().enumerate() {
                    if k != 0. {
                        self.offset[j] = limited(add(&self.offset[j], &format!("({})*({d})*({})", self.scale[j], 1000. * k)))?;
                    }
                }
            }
            Ok(())
        };
        match (op, args) {
            ("add", [x, y, z]) => {
                move_on(0, x)?;
                move_on(1, y)?;
                move_on(2, z)?;
            }
            ("addx" | "addy" | "addz", [d]) => move_on((op.as_bytes()[3] - b'x') as usize, d)?,
            ("mul" | "mulx" | "muly" | "mulz", _) if args.iter().any(|a| number(a).is_err()) => {
                let mut scale = |i: usize, s: &str| -> Result<()> {
                    if self.basis.axes != Frame::default().axes || self.origin[i] != 0. {
                        return Err("non-axial variable scale".into());
                    }
                    self.scale[i] = limited(format!("({})*({s})", self.scale[i]))?;
                    Ok(())
                };
                match (op, args) {
                    ("mul", [x, y, z]) => {
                        scale(0, x)?;
                        scale(1, y)?;
                        scale(2, z)?;
                    }
                    ("mulx" | "muly" | "mulz", [d]) => scale((op.as_bytes()[3] - b'x') as usize, d)?,
                    _ => return Err("scale dimensions".into()),
                }
            }
            _ => self.basis.transform(op, args)?,
        }
        Ok(())
    }

    fn point(&self, p: P) -> P {
        let [x, y, z] = self.basis.axes;
        shift(shift(shift(self.origin, p[0], x), p[1], y), p[2], z)
    }
    fn orient(&self, mesh: &mut Mesh) -> Result<()> {
        let [x, y, z] = self.basis.axes;
        let mirrored = dot(cross(x, y), z) < 0.;
        for face in mesh {
            for p in &mut *face {
                *p = self.point(*p);
                if p.iter().any(|v| !v.is_finite() || v.abs() > 1e9) {
                    return Err("assembly coordinates".into());
                }
            }
            if mirrored {
                face.swap(1, 2)
            }
        }
        Ok(())
    }
}

struct Limit {
    placement: Placement,
    normal: P,
}

impl Limit {
    fn new(placement: Placement, angle: f64) -> Result<Self> {
        let [x, y, z] = placement.basis.axes;
        let (s, c) = angle.to_radians().sin_cos();
        // Transform the normal by the inverse transpose, including mirrors.
        let mut normal = unit(cross(x, shift(y.map(|q| q * c), s, z)))?;
        if dot(cross(x, y), z) < 0. {
            normal = normal.map(|v| -v)
        }
        Ok(Self { placement, normal })
    }

    fn local(&self, frame: &Placement, reference: &Builder) -> Result<(Plane, Option<String>)> {
        if self.placement.scale != frame.scale {
            return Err("different outer scales at cut".into());
        }
        let mut d = dot(shift(self.placement.origin, -1., frame.origin), self.normal);
        let mut lift = None;
        for i in 0..3 {
            let value = &self.placement.offset[i];
            if value != &frame.offset[i] {
                if i != 2 || frame.offset[i] != "0" || frame.basis.axes != Frame::default().axes {
                    return Err("unsupported dynamic cut".into());
                }
                let delta = format!("({value})/({})", frame.scale[i]);
                let base = number(&expr::expr(reference, &delta)?)?;
                d += base * self.normal[i];
                lift = Some(format!("({delta})-({base})"));
            }
        }
        Ok((Plane(frame.basis.axes.map(|axis| dot(axis, self.normal)), d), lift))
    }
}

fn material_name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 96 && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

/// Complementary open tube ends may describe a single continuous member.
/// Only weld coaxial rims with matching vertices and no gap.
struct OpenTube {
    frame: Placement,
    material: String,
    open: Vec<P>,
    mesh: Mesh,
}

impl OpenTube {
    fn join(mut self, frame: &Placement, material: &str, open: &[P], mut other: Mesh) -> Result<Mesh> {
        let fail = "unmatched open tube ends";
        if self.frame.scale != frame.scale
            || self.frame.offset != frame.offset
            || self.material != material
            || self.open.len() != open.len()
        {
            return Err(fail.into());
        }
        let same = |p: P, q: P| p.into_iter().zip(q).all(|(a, b)| (a - b).abs() < 1e-6);
        let start = self.open.iter().position(|&p| same(p, open[0])).ok_or(fail)?;
        let n = open.len();
        let direction = if same(self.open[(start + 1) % n], open[1]) { 1 } else { n - 1 };
        let at = |i: usize| self.open[(start + i * direction) % n];
        if open.iter().enumerate().any(|(i, &p)| !same(p, at(i))) {
            return Err(fail.into());
        }
        let mut map = BTreeMap::new();
        for (i, p) in open.iter().enumerate() {
            map.insert(p.map(f64::to_bits), at(i));
        }
        for v in other.iter_mut().flatten() {
            if let Some(&p) = map.get(&v.map(f64::to_bits)) {
                *v = p;
            }
        }
        self.mesh.extend(other);
        Ok(self.mesh)
    }
}

pub(super) struct Assembly {
    stack: Vec<Placement>,
    reference: Builder,
    resolution: usize,
    limit: Option<Limit>,
    /// Random rotations have no stored seed. Use a repeatable preview.
    turn: u32,
    bent: bool,
    pending: Option<OpenTube>,
}

impl Assembly {
    pub(super) fn statement(&mut self, b: &mut Builder, scope: &mut flow::Scope<'_>, code: &str) -> Result<()> {
        let code = code.trim().to_ascii_lowercase();
        let (op, rest) = code.split_once(char::is_whitespace).unwrap_or((&code, ""));
        let rest = rest.trim();
        if b.guard.is_some() || !b.vars.branches.is_empty() {
            return Err("unresolved assembly branch".into());
        }
        match op {
            "pen" | "hotspot" | "shadow" => return Ok(()),
            "call" if rest.starts_with("\"detlevelfunctionmacro\"") => return Ok(()),
            "returned_parameters" if rest == "_idetlevel3d" => return Ok(()),
            "put" => {
                let args = operands(b, rest, &mut scope.buffer)?;
                if scope.buffer.len() + args.len() > 4096 {
                    return Err("parameter buffer limit".into());
                }
                scope.buffer.extend(args);
                return Ok(());
            }
            "material" => {
                if !material_name(rest) {
                    return Err("unknown assembly material".into());
                }
                b.surface = rest.into();
                return Ok(());
            }
            "cutend" => {
                self.limit.take().ok_or("unmatched CUTEND")?;
                return Ok(());
            }
            _ => (),
        }
        if let Some((key, value)) = code.split_once('=') {
            let name = expr::key(b, key)?;
            let value = expr::expr(b, value)?;
            if b.vars.len() >= 4096 {
                return Err("assembly variable limit".into());
            }
            b.vars.insert(name, value);
            return Ok(());
        }
        let mut frame = self.stack.last().cloned().ok_or("assembly transform stack")?;
        let args = if op == "bprism_" {
            // The three surface references are attributes, never lengths.
            let mut fields = rest.splitn(4, ',').map(str::trim);
            let name = fields.next().ok_or("missing prism material")?;
            if !material_name(name) || fields.next() != Some(name) || fields.next() != Some(name) {
                return Err("unsupported prism materials".into());
            }
            operands(b, fields.next().ok_or("missing prism arguments")?, &mut scope.buffer)?
        } else if op == "rotz" && rest.starts_with("rnd(") && rest.ends_with(')') {
            let extent = number(&expr::expr(b, &rest[4..rest.len() - 1])?)?;
            self.turn = self.turn.wrapping_add(0x9e37_79b9);
            vec![(extent * f64::from(self.turn) / 4294967296.).to_string()]
        } else {
            operands(b, rest, &mut scope.buffer)?
        };
        match (op, args.as_slice()) {
            ("del", [n]) => {
                let count = n.parse::<usize>().map_err(|_| "transform count")?;
                if count >= self.stack.len() {
                    return Err("transform underflow".into());
                }
                self.stack.truncate(self.stack.len() - count);
                return Ok(());
            }
            ("resol", [s]) => {
                let n = number(s)?;
                if !(3.0..=512.0).contains(&n) {
                    return Err("facet count".into());
                }
                self.resolution = n.floor() as usize;
                return Ok(());
            }
            ("cutplane", [a]) if self.limit.is_none() => {
                self.limit = Some(Limit::new(frame, number(a)?)?);
                return Ok(());
            }
            ("rotx" | "roty" | "rotz" | "add" | "addx" | "addy" | "addz" | "mul" | "mulx" | "muly" | "mulz", _) => {
                if self.stack.len() >= 64 {
                    return Err("transform depth".into());
                }
                frame.change(op, &args)?;
                self.stack.push(frame);
                return Ok(());
            }
            _ => (),
        }
        if b.data["forms"].as_array().is_none_or(|a| a.len() >= 128) {
            return Err("assembly form limit".into());
        }
        let (limit, lift) = if let Some(cut) = &self.limit {
            let (plane, delta) = cut.local(&frame, &self.reference)?;
            (Some(plane), delta)
        } else {
            (None, None)
        };
        let mut material = b.surface.clone();
        let mut stretch = None;
        let mut open = Vec::new();
        let numeric = || args.iter().map(|x| number(x)).collect::<Result<Vec<_>>>();
        let mut mesh = match (op, args.as_slice()) {
            ("bprism_", _) if lift.is_none() => {
                let first = rest.split(',').next().unwrap_or("").trim();

                material = first.into();
                self.bent = true;
                geometry::bent(self.resolution, &numeric()?, limit)?
            }
            ("cylind", [h, r]) => {
                let height = number(&expr::expr(&self.reference, h)?)? * 1000.;
                let mesh = geometry::cylinder(self.resolution, number(r)? * 1000., height, limit)?;
                if let Some(delta) = lift {
                    stretch = Some([frame.origin[2].to_string(), delta]);
                } else if number(h).is_err() {
                    return Err("unbounded dynamic cylinder".into());
                }
                mesh
            }
            ("tube", _) if lift.is_none() => {
                let (m, rim) = geometry::tube(self.resolution, &numeric()?, limit)?;
                open = rim;
                m
            }
            ("ruled", _) if limit.is_none() => geometry::ruled(&numeric()?)?,
            _ => return Err(format!("unsupported assembly {}", short(op))),
        };
        frame.orient(&mut mesh)?;
        if !open.is_empty() {
            for p in &mut open {
                *p = frame.point(*p)
            }
            if let Some(tube) = self.pending.take() {
                mesh = tube.join(&frame, &material, &open, mesh)?;
            } else {
                self.pending = Some(OpenTube { frame, material, open, mesh });
                return Ok(());
            }
        }
        if mesh.is_empty() {
            return Err("empty assembly member".into());
        }
        if op != "ruled" && !geometry::closed(&mesh) {
            return Err(format!("unclosed {op} assembly member"));
        }
        let mut form = json!({"mesh":mesh,"material":material,"mesh_transform":[frame.scale,frame.offset]});
        if let Some(stretch) = stretch {
            form["mesh_lift"] = json!(stretch);
        }
        if op == "ruled" {
            form["allow_surface"] = json!(true);
        }
        b.push("forms", form)
    }
}

pub(crate) fn from_inputs(
    script: &str,
    inputs: &std::collections::HashMap<String, f64>,
    seat: &str,
    budget: &mut Budget,
) -> Result<Vec<Value>> {
    if inputs.get("idetlevel3d") != Some(&1.) {
        return Err("not a detailed bent assembly".into());
    }
    budget.take(script.len())?;
    let mut b = Builder::new();
    let mut reference = Builder::new();
    for (name, &value) in inputs {
        if !value.is_finite() || name.len() > 96 || !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') {
            continue;
        }
        b.vars.insert(name.clone(), value.to_string());
    }
    for (source, name) in [("a", "Width"), ("b", "Depth"), ("zzyzx", "Height"), ("gs_seat_height", seat)] {
        if let Some(&v) = inputs.get(source) {
            b.vars.insert(source.into(), format!("({name} / 1000)"));
            reference.vars.insert(name.to_ascii_lowercase(), (v * 1000.).to_string());
        }
    }
    for (name, value) in [
        ("detlevel_3d_detailed", "1"),
        ("detlevel_3d_simple", "2"),
        ("detlevel_3d_draft", "3"),
        ("detlevel_3d_off", "4"),
        ("glob_context", "3"),
    ] {
        b.vars.insert(name.into(), value.into());
    }
    let catalog = Catalog::default();
    let entry = Entry::default();
    let mut issues = Vec::new();
    let loaded = flow::Loaded::default();
    let mut ctx = Context::new(&catalog, &loaded, &mut issues);
    ctx.assembly =
        Some(Assembly { stack: vec![Placement::default()], reference, resolution: 36, limit: None, turn: 0, bent: false, pending: None });
    let mut scope = flow::Scope::new(&entry, "3DSC", Frame::default());
    ctx.program(&mut b, &mut scope, "3DSC", &flow::Program::read(script)?)?;
    let Some(assembly) = ctx.assembly else { return Err("no assembly".into()) };
    if assembly.pending.is_some() || !assembly.bent || assembly.limit.is_some() || !scope.buffer.is_empty() || !issues.is_empty() {
        return Err("incomplete assembly".into());
    }
    budget.take(b.size)?;
    Ok(std::mem::take(b.data["forms"].as_array_mut().ok_or("missing bodies")?))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn build(script: &str) -> Result<Vec<Value>> {
        let inputs = std::collections::HashMap::from([
            ("idetlevel3d".to_owned(), 1.),
            ("surface".into(), 2.),
            ("a".into(), 0.6),
            ("gs_seat_height".into(), 0.35),
        ]);
        let mut budget = Budget { bytes: MAX_INPUT, refs: 0, items: 0, exhausted: false };
        from_inputs(script, &inputs, "SeatHeight", &mut budget)
    }
    const PANEL: &str =
        "resol 16\nput 0,0,15, 0.4,0,15, 0.4,0.3,15, 0,0.3,15, 0,0,-1\nbprism_ surface,surface,surface,nsp/3,0.02,0.5,get(nsp)";
    #[test]
    fn parametric_bent_panel_and_capped_tube() {
        let script = format!(
            "mulx a/0.6\naddz gs_seat_height\nfor j=1 to 2\nmulx 3-2*j\n{PANEL}\ndel 1\nnext j\nmaterial surface\ntube 2,4,51,0,0,901,0.01,360,4001,0,0,-1,0,0,0,0,0,0,0,0.3,0,0,0,1,0"
        );
        let bodies = build(&script).unwrap();
        assert_eq!(bodies.len(), 3);
        for body in bodies {
            assert!(body["mesh_transform"][0][0].as_str().unwrap().contains("Width"));
            assert!(body["mesh_transform"][1][2].as_str().unwrap().contains("SeatHeight"));
            let faces: Mesh = serde_json::from_value(body["mesh"].clone()).unwrap();
            let volume = faces.iter().map(|[a, b, c]| dot(*a, cross(*b, *c)) / 6.).sum::<f64>();
            assert!(volume > 0.);
        }
    }
    #[test]
    fn cut_cylinder_follows_the_moving_limit_and_unknown_statements_refuse_the_whole_object() {
        let script = format!("addz gs_seat_height\ncutplane 10\ndel 1\nmaterial surface\ncylind gs_seat_height+0.1,0.05\ncutend\n{PANEL}");
        let forms = build(&script).unwrap();
        assert!(forms[0]["mesh_lift"][1].as_str().unwrap().contains("SeatHeight"));
        assert!(build(&format!("{PANEL}\ncall \"absent\"")).is_err());
        assert!(build(&PANEL.replace("0.02,0.5", "0.02,0")).is_err());
    }

    #[test]
    fn only_coincident_tube_ends_form_a_single_member() {
        let join = |z| {
            format!(
                "{PANEL}\nmaterial surface\ntube 2,4,19,0,0,901,0.01,360,4001,0,0,-1,0,0,0,0,0,0,0,0.3,0,0,0,1,0\naddz {z}\ntube 2,4,35,0,0,901,0.01,360,4001,0,0,-1,0,0,0,0,0,0,0,0.4,0,0,0,1,0"
            )
        };
        assert_eq!(build(&join(0.3)).unwrap().len(), 2);
        assert!(build(&join(0.4)).is_err());
    }
}
