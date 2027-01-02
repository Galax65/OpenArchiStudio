//! A row can repeat a run of vertices inside one contour or turn a whole
//! solid with its projection. Counts include the seed and are read on edit.
use super::*;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Radial {
    pub count: Expr,
    pub step: Transform,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileRow {
    /// Index of the first vertex and number of vertices in the seed.
    pub first: usize,
    pub points: usize,
    pub count: Expr,
    pub step: ProfileStep,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ProfileStep {
    Shift([Expr; 2]),
    Turn { centre: [Expr; 2], degrees: Expr },
}

impl ProfileRow {
    pub(in crate::object) fn exprs(&self) -> impl Iterator<Item = &Expr> {
        let (p, angle) = match &self.step {
            ProfileStep::Shift(by) => (by, None),
            ProfileStep::Turn { centre, degrees } => (centre, Some(degrees)),
        };
        std::iter::once(&self.count).chain(p).chain(angle)
    }

    pub(in crate::object) fn exprs_mut(&mut self) -> impl Iterator<Item = &mut Expr> {
        let (p, angle) = match &mut self.step {
            ProfileStep::Shift(by) => (by, None),
            ProfileStep::Turn { centre, degrees } => (centre, Some(degrees)),
        };
        std::iter::once(&mut self.count).chain(p).chain(angle)
    }
}

impl Form {
    pub(in crate::object) fn check_rows(&self) -> Result<(), String> {
        if let Some(radial) = &self.radial
            && (self.void || !self.repeat.is_empty() || !matches!(&radial.step, Transform::Turn { .. }))
        {
            return Err("a radial array needs a solid, a turn and no linear array".into());
        }
        if self.profile_rows.is_empty() {
            return Ok(());
        }
        if self.kind() != forms::FormKind::Extrusion || self.profile_bounds.is_some() || self.lattice.is_some() || self.tangent_arcs {
            return Err("a profile row needs a single, unclipped extrusion".into());
        }
        let count = self.corner_refs().ok_or("a profile row needs a closed outline of straight lines")?.len();
        let mut end = 0;
        for row in &self.profile_rows {
            if row.first < end || row.points == 0 || row.first >= count || row.points > count - row.first {
                return Err("invalid or overlapping runs of profile corners".into());
            }
            end = row.first + row.points;
        }
        Ok(())
    }

    pub(in crate::object) fn turns<'a>(&'a self, mut num: impl FnMut(&'a Expr) -> Result<f64, String>) -> Result<Vec<Frame>, String> {
        let Some(radial) = &self.radial else { return Ok(Vec::new()) };
        self.check_rows()?;
        let n = num(&radial.count)?;
        if n.fract() != 0. || !(1. ..=256.).contains(&n) {
            return Err("invalid radial array count".into());
        }
        if n == 1. {
            return Ok(Vec::new());
        }
        let Transform::Turn { degrees, .. } = &radial.step else { return Err("expected radial turn".into()) };
        let angle = num(degrees)?.rem_euclid(360.);
        if !angle.is_finite()
            || (1..n as usize).any(|i| {
                let turns = angle * i as f64 / 360.;
                (turns - turns.round()).abs() < 1e-12
            })
        {
            return Err("overlapping radial array members".into());
        }
        let mut frame = Frame::LEVEL;
        let mut members = Vec::with_capacity(n as usize - 1);
        for _ in 1..n as usize {
            frame = radial.step.after(frame, &mut num)?;
            members.push(frame);
        }
        Ok(members)
    }

    pub(in crate::object) fn expand_rows<'a>(
        &'a self,
        seed: Vec<P2>,
        num: &mut dyn FnMut(&'a Expr) -> Result<f64, String>,
    ) -> Result<Vec<P2>, String> {
        if self.profile_rows.is_empty() {
            return Ok(seed);
        }
        let mut result = Vec::with_capacity(seed.len());
        let mut start = 0;
        let mut size = seed.len();
        for row in &self.profile_rows {
            let n = num(&row.count)?;
            if n.fract() != 0. || !(0. ..=256.).contains(&n) {
                return Err("invalid count in repeated profile".into());
            }
            result.extend_from_slice(&seed[start..row.first]);
            start = row.first + row.points;
            size = size - row.points + n as usize * row.points;
            if size > sketch::MAX_SKETCH {
                return Err("too many points in repeated profile".into());
            }
            let run = &seed[row.first..start];
            if n < 1. {
                continue;
            }
            result.extend_from_slice(run);
            if n == 1. {
                continue;
            }
            match &row.step {
                ProfileStep::Shift([x, y]) => {
                    let step = P2(num(x)?, num(y)?);
                    if step.0.abs() < 1e-8 && step.1.abs() < 1e-8 {
                        return Err("zero profile spacing".into());
                    }
                    for i in 1..n as usize {
                        result.extend(run.iter().map(|&p| p + step * i as f64));
                    }
                }
                ProfileStep::Turn { centre: [x, y], degrees } => {
                    let at = P2(num(x)?, num(y)?);
                    let angle = num(degrees)?.rem_euclid(360.).to_radians();
                    for i in 1..n as usize {
                        let (s, c) = (angle * i as f64).sin_cos();
                        result.extend(run.iter().map(|&p| {
                            let q = p - at;
                            at + P2(c * q.0 - s * q.1, s * q.0 + c * q.1)
                        }));
                    }
                }
            }
        }
        result.extend_from_slice(&seed[start..]);
        if result.len() < 3 || result.iter().any(|p| [p.0, p.1].iter().any(|v| !v.is_finite() || v.abs() > MAX_COORD)) {
            return Err("invalid repeated profile vertices".into());
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn recipe(form: serde_json::Value) -> ObjectDefinition {
        let object: ObjectDefinition = serde_json::from_value(json!({
            "parameters":[{"name":"Count","kind":"integer","instance":true,"value":2}],
            "types":{"Base":{}}, "forms":[form]
        }))
        .unwrap();
        serde_json::from_slice(&serde_json::to_vec(&object).unwrap()).unwrap()
    }

    fn at(object: &ObjectDefinition, count: i64) -> Result<Vec<Piece>, String> {
        let edits = serde_json::from_value(json!({"Count": count})).unwrap();
        object.pieces(&object.values("Base", &edits)?)
    }

    #[test]
    fn profile_rows_change_the_number_of_teeth_and_the_outline_after_reload() {
        let shape = recipe(json!({"profile":[[0,0],[100,0],[100,120],[80,120],[70,90],[60,120],[0,120]], "from":0,"to":10,
            "profile_rows":[{"first":3,"points":3,"count":"Count","step":{"shift":[-25,0]}}]}));
        for n in 0..=3 {
            let item = at(&shape, n).unwrap().remove(0);
            let teeth = item.outline.iter().filter(|p| (p.1 - 90.).abs() < 1e-6).count();
            assert_eq!(teeth, n as usize);
            assert!((crate::geom::area(&item.outline).abs() - (12000. - 300. * n as f64)).abs() < 1e-6);
        }
        assert!(at(&shape, 257).is_err());
        let fan = recipe(json!({"profile":[[0,0],[120,0],[0,120]],"to":10,
            "profile_rows":[{"first":1,"points":1,"count":"Count","step":{"turn":{"centre":[0,0],"degrees":30}}}]}));
        let item = at(&fan, 3).unwrap().remove(0);
        assert!(item.outline.iter().any(|p| p.dist(P2(60., 60. * 3f64.sqrt())) < 1e-6));
        let invalid = recipe(json!({"profile":[[0,0],[120,0],[0,120]],"to":10,
            "profile_rows":[{"first":2,"points":2,"count":"Count","step":{"shift":[20,0]}}]}));
        assert!(at(&invalid, 2).is_err());
    }

    #[test]
    fn profile_rows_radial_arrays_turn_the_material_the_selection_and_the_solid() {
        let shape = recipe(json!({"profile":[[10,0],[20,0],[20,3],[10,3]],"from":0,"to":4,
            "radial":{"count":"Count","step":{"turn":{"axis":[0,0,1],"origin":[0,0,0],"degrees":90}}},
            "texture_map":{"projection":"box","points":[[10,0,0],[11,0,0],[10,1,0],[10,0,1]]}}));
        let items = at(&shape, 3).unwrap();
        assert_eq!(items.len(), 3);
        assert!(at(&shape, 5).is_err());
        assert!(at(&shape, 4).is_ok());
        assert!(items[2].outline.iter().any(|p| p.dist(P2(-20., 0.)) < 1e-6));
        let Some(texture::Mapping::Axes { axes, .. }) = items[1].texture_map.as_deref() else { panic!("no texture axes") };
        assert!(axes[0][0].abs() < 1e-6 && (axes[0][1] - 10.).abs() < 1e-6);
        let edits = serde_json::from_value(json!({"Count":3})).unwrap();
        let selection = shape.solid(0, &shape.values("Base", &edits).unwrap(), &mut HashMap::new()).unwrap().unwrap();
        assert_eq!(selection.tris.len(), items.iter().map(|p| p.tris.len()).sum::<usize>());
        assert!(at(&shape, 0).is_err());
        assert!(at(&shape, 257).is_err());
    }
}
