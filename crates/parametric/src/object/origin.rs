//! What `object::origin` has for the crates below `openarchistudio-model`, which holds the rest of it.

use super::*;

/// The origin, in an object's own axes, that the instances placed of it were placed against: what [`Model::settle_origins`]
/// compares with the object's origin. Bookkeeping, not part of what the object is: two objects that differ only by it are
/// the same object, so it never makes a reload of the same definition a change.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PlacedOrigin(pub P3);

impl PartialEq for PlacedOrigin {
    fn eq(&self, _: &PlacedOrigin) -> bool {
        true
    }
}

impl PlacedOrigin {
    /// Whether it is the datums' crossing, as a file leaves it out.
    pub fn datums(&self) -> bool {
        self.0 == [0.0; 3]
    }

    /// The point, or the datums' crossing where a file gave one out of range.
    pub fn point(&self) -> P3 {
        if self.0.iter().all(|v| v.is_finite() && v.abs() <= MAX_COORD) { self.0 } else { [0.0; 3] }
    }
}

impl ObjectDefinition {
    /// Its insertion point in its own axes: where the planes that define the origin cross, one square to each of x, y and z,
    /// a datum's where no plane of its own takes the origin over in that direction (Ref. Level, Center (Front/Back), Center
    /// (Left/Right)). Those planes stay as a type flexes, so this is the same for every type. An adaptive object has none, its
    /// points placing it: the datums' crossing.
    pub fn origin(&self) -> P3 {
        let mut o = [0.0; 3];
        if self.adaptive.is_some() {
            return o;
        }
        for p in self.planes.iter().filter(|p| p.defines_origin && !p.datum()) {
            let frame = p.frame();
            if let Some(k) = (0..3).find(|&k| frame.z[k].abs() > 1.0 - 1e-9)
                && frame.origin[k].is_finite()
                && frame.origin[k].abs() <= MAX_COORD
            {
                o[k] = frame.origin[k] + 0.0;
            }
        }
        o
    }

    /// Whether an object it nests, at any depth, has an origin other than the one its instances were placed against.
    pub fn nested_origins_unsettled(&self, depth: usize) -> bool {
        depth <= nested::MAX_NESTING
            && self
                .nested
                .iter()
                .any(|n| n.object.placed_origin.point() != n.object.origin() || n.object.nested_origins_unsettled(depth + 1))
    }

    /// Each object it nests, at any depth, whose origin moved from the one its instances were placed against: its instances
    /// moved by as much where they stand in this object ([`PartPlacement::origin_moved`]), and the record made its origin.
    pub fn settle_nested_origins(&mut self, depth: usize) {
        if depth > nested::MAX_NESTING {
            return;
        }
        let ObjectDefinition { nested, nested_instances, .. } = self;
        for n in nested.iter_mut() {
            n.object.settle_nested_origins(depth + 1);
            let (was, now) = (n.object.placed_origin.point(), n.object.origin());
            if was == now {
                continue;
            }
            let by: P3 = std::array::from_fn(|k| now[k] - was[k]);
            for inst in nested_instances.iter_mut().filter(|i| i.object == n.name) {
                inst.origin_moved(by);
            }
            n.object.placed_origin = PlacedOrigin(now);
        }
    }
}

impl PartPlacement {
    /// Moved so it stays where it stands after its object's origin moved `by` (in the object's axes): its point on its host
    /// plane by `by`'s x and y turned with it, its offset by `by`'s z. A place or a turn given by a formula stays one.
    fn origin_moved(&mut self, by: P3) {
        let (u, v) = match &self.angle {
            Expr::Number(a) => {
                let (s, c) = a.to_radians().sin_cos();
                (Expr::Number(by[0] * c - by[1] * s), Expr::Number(by[0] * s + by[1] * c))
            }
            Expr::Formula(a) => (
                Expr::Formula(format!("({}) * cos(({a})) - ({}) * sin(({a}))", by[0], by[1])),
                Expr::Formula(format!("({}) * sin(({a})) + ({}) * cos(({a}))", by[0], by[1])),
            ),
        };
        self.at[0] = plus(&self.at[0], &u);
        self.at[1] = plus(&self.at[1], &v);
        self.offset = plus(&self.offset, &Expr::Number(by[2]));
    }
}

/// `a + b`: a number where both are, else a formula.
fn plus(a: &Expr, b: &Expr) -> Expr {
    let text = |e: &Expr| match e {
        Expr::Number(x) => format!("({x})"),
        Expr::Formula(f) => format!("({f})"),
    };
    match (a, b) {
        (_, Expr::Number(y)) if *y == 0.0 => a.clone(),
        (Expr::Number(x), Expr::Number(y)) => Expr::Number(x + y),
        _ => Expr::Formula(format!("{} + {}", text(a), text(b))),
    }
}
