//! Affine placement in the imported object's local millimetres. Axes are
//! columns. A translation can depend on inputs even when the basis is fixed.
use super::*;

#[derive(Clone)]
pub(super) struct Frame {
    pub(super) at: [String; 3],
    pub(super) axes: [[f64; 3]; 3],
    pub(super) rotations: Vec<Value>,
}

impl Default for Frame {
    fn default() -> Self {
        Self { rotations: Vec::new(), at: ["0".into(), "0".into(), "0".into()], axes: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]] }
    }
}

fn scale(a: &str, x: f64) -> String {
    if x == 0. || a == "0" {
        return "0".into();
    }
    if x == 1. {
        return a.into();
    }
    if let Ok(n) = number(a) {
        return (n * x).to_string();
    }
    format!("({a})*({x})")
}

impl Frame {
    // Defer a turn about the current local axes. The static basis still
    // maps all subsequent translations. The object evaluates the turns
    // from innermost to outermost, including their translated pivots.
    pub(super) fn model_transform(&mut self, op: &str, values: &[String]) -> Result<()> {
        let [angle] = values else { return self.transform(op, values) };
        let [i, j, k] = match op {
            "rotx" => [1, 2, 0],
            "roty" => [2, 0, 1],
            "rotz" => [0, 1, 2],
            _ => return self.transform(op, values),
        };
        // Preserve the existing direct profile for fixed plan rotations
        // and right-angle sections. They need no extra work at runtime.
        if number(angle).is_ok_and(|a| k == 2 || a.rem_euclid(90.) == 0.) {
            return self.transform(op, values);
        }
        let (u, v, w) = (self.axes[i], self.axes[j], self.axes[k]);
        let length = norm(u);
        let perpendicular = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f64>().abs() <= 1e-10 * norm(a) * norm(b);
        if (norm(v) - length).abs() > 1e-10 * length || !perpendicular(u, v) || !perpendicular(u, w) || !perpendicular(v, w) {
            return Err("rotation in a sheared or unevenly scaled frame".into());
        }
        if self.rotations.len() >= 16 {
            return Err("rotation limit".into());
        }
        // The cross product also supplies the sign in a reflected basis.
        let axis = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]].map(|x| x / (length * length));
        self.rotations.push(json!({"origin": self.at, "axis":axis, "degrees":angle}));
        Ok(())
    }

    pub(super) fn orient(&self, form: &mut Value) {
        if !self.rotations.is_empty() {
            form["rotations"] = json!(self.rotations);
        }
    }

    pub(super) fn transform(&mut self, op: &str, args: &[String]) -> Result<()> {
        let [a, b, c] = &self.axes;
        let scalar = |v: &String| number(v).map_err(|_| format!("dynamic {op}"));
        let factors = match (op, args) {
            ("xform", [_, _, _, tx, _, _, _, ty, _, _, _, tz]) => {
                // Rows in the source describe a new local basis and origin
                // relative to the current frame. Only translations are lengths.
                let mut axes = [[0.; 3]; 3];
                for (col, axis) in axes.iter_mut().enumerate() {
                    for (row, old) in self.axes.iter().enumerate() {
                        let factor = scalar(&args[row * 4 + col])?;
                        for (v, base) in axis.iter_mut().zip(old) {
                            *v += factor * base;
                        }
                    }
                    if !(1e-6..=1e6).contains(&norm(*axis)) {
                        return Err("scaling limit".into());
                    }
                }
                let [x, y, z] = axes;
                let determinant =
                    x[0] * (y[1] * z[2] - y[2] * z[1]) - x[1] * (y[0] * z[2] - y[2] * z[0]) + x[2] * (y[0] * z[1] - y[1] * z[0]);
                if determinant.abs() <= 1e-12 * norm(x) * norm(y) * norm(z) {
                    return Err("singular xform".into());
                }
                self.at = self.point(&mm(tx), &mm(ty), &mm(tz));
                self.axes = axes;
                return Ok(());
            }
            ("rot2" | "rotx" | "roty" | "rotz", [angle]) => {
                let t = scalar(angle)?.rem_euclid(360.).to_radians();
                let (s, c) = t.sin_cos();
                let (u, v) = match op {
                    "rotx" => (1, 2),
                    "roty" => (2, 0),
                    _ => (0, 1),
                };
                let (x, y) = (self.axes[u], self.axes[v]);
                for i in 0..3 {
                    self.axes[u][i] = x[i] * c + y[i] * s;
                    self.axes[v][i] = y[i] * c - x[i] * s;
                }
                return Ok(());
            }
            ("mul", [x, y, z]) => [scalar(x)?, scalar(y)?, scalar(z)?],
            ("mul2", [x, y]) => [scalar(x)?, scalar(y)?, 1.],
            ("mulx", [x]) => [scalar(x)?, 1., 1.],
            ("muly", [y]) => [1., scalar(y)?, 1.],
            ("mulz", [z]) => [1., 1., scalar(z)?],
            _ => return Err(format!("invalid arguments for {op}")),
        };
        let axes = [*a, *b, *c];
        for (i, k) in factors.into_iter().enumerate() {
            self.axes[i] = axes[i].map(|v| v * k);
            if !(1e-6..=1e6).contains(&norm(self.axes[i])) {
                return Err("scaling limit".into());
            }
        }
        Ok(())
    }

    pub(super) fn point(&self, x: &str, y: &str, z: &str) -> [String; 3] {
        let mut p = self.at.clone();
        for (axis, d) in self.axes.iter().zip([x, y, z]) {
            for (i, k) in axis.iter().enumerate() {
                if k.abs() > 1e-12 {
                    p[i] = add(&p[i], &scale(d, *k))
                }
            }
        }
        p
    }

    /// Convert a sweep normal to an OAS reference plane. Reject an inclined
    /// profile instead of projecting its geometry onto the ground.
    fn plane(&self) -> Result<(usize, [usize; 2], &'static str)> {
        let [a, b, c] = &self.axes;
        for (normal, uv, plane) in [(2, [0, 1], "xy"), (1, [0, 2], "xz"), (0, [1, 2], "yz")] {
            if a[normal].abs() <= norm(*a) * 1e-12
                && b[normal].abs() <= norm(*b) * 1e-12
                && c[uv[0]].abs() <= norm(*c) * 1e-12
                && c[uv[1]].abs() <= norm(*c) * 1e-12
            {
                return Ok((normal, uv, plane));
            }
        }
        Err("oblique extrusion requires a work plane".into())
    }

    /// Rebase an already evaluated group extrusion when PLACEGROUP is reached.
    /// Its own UV axes and signed sweep need not match the placement axes.
    pub(super) fn place(&self, source: &Value) -> Result<Value> {
        if source.get("rotations").is_some() || source.get("axis").is_some() || source.get("void").is_some() {
            return Err("unsupported grouped revolution or nested void".into());
        }
        let [u, v, w] = match source["plane"].as_str() {
            Some("xy") => [0, 1, 2],
            Some("xz") => [0, 2, 1],
            Some("yz") => [1, 2, 0],
            _ => return Err("unknown group plane".into()),
        };
        let local = Self { rotations: self.rotations.clone(), at: self.at.clone(), axes: [self.axes[u], self.axes[v], self.axes[w]] };
        let (normal, _, plane) = local.plane()?;
        let mut out = source.clone();
        let k = local.axes[2][normal];
        let bound =
            |key: &str| -> Result<String> { Ok(add(&self.at[normal], &scale(source[key].as_str().ok_or("missing group limit")?, k))) };
        let [lo, hi] = if k < 0. { ["to", "from"] } else { ["from", "to"] };
        out["from"] = json!(bound(lo)?);
        out["to"] = json!(bound(hi)?);
        out["plane"] = json!(plane);
        let point = |p: &mut Value| -> Result<()> {
            let x = p[0].as_str().ok_or("missing group point")?;
            let y = p[1].as_str().ok_or("missing group point")?;
            *p = json!(local.profile(x, y)?);
            Ok(())
        };
        let circle = |c: &mut Value| -> Result<()> {
            point(&mut c["centre"])?;
            c["radius"] = json!(local.radius(c["radius"].as_str().ok_or("missing group radius")?, false)?);
            Ok(())
        };
        if let Some(profile) = out.get_mut("profile").and_then(Value::as_array_mut) {
            for p in profile {
                point(p)?;
            }
        } else if let Some(sketch) = out.get_mut("sketch").and_then(Value::as_array_mut) {
            for edge in sketch {
                if edge.get("radius").is_some() {
                    circle(edge)?;
                } else {
                    point(&mut edge["start"])?;
                    point(&mut edge["end"])?;
                    if let Some(turn) = edge.get_mut("turn") {
                        *turn = json!(turn.as_f64().ok_or("invalid group arc")? * local.arc_direction()?);
                    }
                }
            }
        } else if let Some(c) = out.get_mut("circle") {
            circle(c)?;
        } else {
            return Err("unsupported grouped profile".into());
        }
        self.orient(&mut out);
        Ok(out)
    }

    pub(super) fn profile(&self, x: &str, y: &str) -> Result<[String; 2]> {
        let (_, uv, _) = self.plane()?;
        let p = self.point(x, y, "0");
        Ok(uv.map(|i| p[i].clone()))
    }

    /// Circular sketch arcs survive similarities, with the opposite turn
    /// on a mirrored UV plane. A nonuniform scale would give an ellipse.
    pub(super) fn arc_direction(&self) -> Result<f64> {
        self.radius("1", false)?;
        let (_, [u, v], _) = self.plane()?;
        let [x, y, _] = self.axes;
        Ok((x[u] * y[v] - x[v] * y[u]).signum())
    }

    pub(super) fn extrude(&self, b: &mut Builder, mut form: Value, height: &str) -> Result<()> {
        let (normal, _, plane) = self.plane()?;
        let origin = &self.at[normal];
        let k = self.axes[2][normal];
        let delta = scale(height, k);
        // The extrusion may point backwards even in a right-handed frame.
        // Keep both bounds ordered when a dimension changes sign later.
        let (from, to) = match number(&delta) {
            Ok(d) if d < 0. => (add(origin, &delta), origin.clone()),
            Ok(_) => (origin.clone(), add(origin, &delta)),
            Err(_) => (add(origin, &format!("min(0,{delta})")), add(origin, &format!("max(0,{delta})"))),
        };
        form["plane"] = json!(plane);
        form["from"] = json!(from);
        form["to"] = json!(to);
        form["material"] = json!(b.surface);
        self.orient(&mut form);
        b.push("forms", form)
    }

    pub(super) fn radius(&self, radius: &str, sphere: bool) -> Result<String> {
        let [x, y, z] = self.axes;
        let k = norm(x);
        let orthogonal = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f64>().abs() < 1e-10 * k * k;
        if (norm(y) - k).abs() > 1e-10 * k
            || !orthogonal(x, y)
            || sphere && ((norm(z) - k).abs() > 1e-10 * k || !orthogonal(x, z) || !orthogonal(y, z))
        {
            return Err("elliptic scaling".into());
        }
        Ok(scale(radius, k))
    }

    pub(super) fn angles(&self, start: &str, end: &str) -> [String; 2] {
        let [x, y, _] = self.axes;
        let offset = x[1].atan2(x[0]).to_degrees().to_string();
        if x[0] * y[1] < x[1] * y[0] {
            [add(&offset, &scale(end, -1.)), add(&offset, &scale(start, -1.))]
        } else {
            [add(&offset, start), add(&offset, end)]
        }
    }
}

fn norm(v: [f64; 3]) -> f64 {
    v[0].hypot(v[1]).hypot(v[2])
}
