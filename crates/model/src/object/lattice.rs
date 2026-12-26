//! What `object::lattice` has beside its part in `openarchistudio-parametric`.

use super::Expr;
pub use openarchistudio_parametric::object::lattice::*;

/// A welded plate only has an external skin. On an assembly of individual
/// bars the two meeting ends are also part of the takeoff. Use the same
/// grid as the extrusion, so changing a count moves the joints as well.
pub(crate) fn meeting_area(m: &crate::model::Model, c: &crate::model::Component) -> Option<f64> {
    use super::{Val, worth};
    let obj = m.objects.get(&c.object)?;
    if !matches!(obj.forms.as_slice(), [f] if f.lattice.is_some()) {
        return None;
    }
    let values = obj.values(&c.type_name, &c.params).ok()?;
    if !matches!(values.get("Measure Bar Ends"), Some(Val::Number(n)) if *n != 0.) {
        return None;
    }
    let flexed = obj.flexed(&values).ok()?;
    let form = flexed.forms.first()?;
    let pattern = form.lattice.as_ref()?;
    let mut num = |e: &Expr| worth(e, &values);
    let (_, cap) = form.profile_with_cap(&mut num).ok()?;
    let (points, _) = cap?;
    let nx = 2 * num(&pattern[0]).ok()? as usize;
    let ny = 2 * num(&pattern[1]).ok()? as usize;
    let (from, to) = (num(&form.from).ok()?, num(&form.to).ok()?);
    let frame = flexed.frame(&form.host).ok()?;
    let point = |x: usize, y: usize, z: f64| {
        let [a, b, d] = frame.point(points[y * nx + x], z);
        [a, if c.mirrored { -b } else { b }, d]
    };
    let mut faces = Vec::new();
    let mut joint = |x, y, u, v| {
        let (a, b) = (point(x, y, from), point(u, v, from));
        let (c, d) = (point(u, v, to), point(x, y, to));
        faces.extend([[a, b, c], [c, d, a]]);
    };
    // Mitred corners, vertical through bars, then crossbars between them.
    for (x, u) in [(0, 1), (nx - 1, nx - 2)] {
        for (y, v) in [(0, 1), (ny - 1, ny - 2)] {
            joint(x, y, u, v);
        }
    }
    for x in (2..nx - 2).step_by(2) {
        for y in [1, ny - 2] {
            joint(x, y, x + 1, y);
        }
    }
    for y in (2..ny - 2).step_by(2) {
        for x in 1..nx - 1 {
            joint(x, y, x, y + 1);
        }
    }
    let corners = |z| [point(0, 0, z), point(nx - 1, 0, z), point(0, ny - 1, z), point(nx - 1, ny - 1, z)];
    let clipped = crate::solid_cuts::contact(m, c, faces, [corners(from), corners(to)]).ok()?;
    Some(2. * crate::view3d::shell_measures(&clipped, None).0)
}
