//! A pair of opposite moving edges can cross a finite set of fixed edges.
//! Split the plan at those coordinates. An ordinal is only used to order
//! the grid: no representative dimensions enter the resulting formulas.
use super::*;

pub(super) struct Order {
    axis: usize,
    ranks: BTreeMap<String, i16>,
    pub(super) exact: bool,
    pub(super) valid_if: Option<(String, String)>,
}

impl Order {
    pub(super) fn compare(&self, axis: usize, a: &str, c: &str) -> Option<Ordering> {
        (axis == self.axis).then_some(())?;
        Some(self.ranks.get(a)?.cmp(self.ranks.get(c)?))
    }

    pub(super) fn new(b: &Builder, p: &Polygon, q: &Polygon) -> Result<Self> {
        let why = "dynamic polygon vertex order";
        let points = || p.points.iter().chain(&q.points);
        let axis = (0..2).find(|&k| points().any(|pt| number(&pt[k]).is_err())).ok_or(why)?;
        if points().any(|pt| number(&pt[1 - axis]).is_err()) {
            return Err(why.into());
        }
        let mut radius = None;
        let mut moving = BTreeMap::new();
        let mut levels = Vec::new();
        let mut ranks = BTreeMap::new();
        for key in points().map(|pt| &pt[axis]) {
            if let Ok(value) = number(key) {
                if !value.is_finite() {
                    return Err(why.into());
                }
                if value != 0. {
                    levels.push(value.abs());
                }
                continue;
            }
            // Only literal opposites of the same expression. Never infer
            // this relation from their values in the source placement.
            let (sign, expr) = match algebra::sides(key) {
                Some(("0", "-", expr)) => (-1_i16, expr),
                _ => (1, key.as_str()),
            };
            if radius.replace(expr).is_some_and(|other| other != expr) {
                return Err(why.into());
            }
            moving.insert(key, sign);
        }
        let radius = radius.ok_or(why)?;
        levels.sort_by(f64::total_cmp);
        levels.dedup();
        // One open interval on each side, plus every exact threshold.
        // Four levels of view replay admit at most sixteen leaves.
        if levels.is_empty() || levels.len() > 7 || cases::interval_order(&b.shared, radius, "0") != Some(Ordering::Greater) {
            return Err(why.into());
        }
        let (state, depth) = partition(b, radius, &levels)?;
        for key in points().map(|pt| &pt[axis]) {
            let rank = if let Some(sign) = moving.get(key) {
                sign * (state as i16 + 1)
            } else {
                let x = number(key)?;
                if x == 0. {
                    0
                } else {
                    let i = levels.iter().position(|v| *v == x.abs()).ok_or(why)?;
                    x.signum() as i16 * (2 * i as i16 + 2)
                }
            };
            ranks.insert(key.clone(), rank);
        }
        let exact = state % 2 == 1;
        let valid_if =
            if exact && depth == b.shared.answers.len() && b.guard.is_none() { apart(b, radius, levels[state / 2]) } else { None };
        Ok(Self { axis, ranks, exact, valid_if })
    }
}

/// Strict and inclusive comparisons avoid the relative tolerance of the
/// numeric equality operator. The same test reaches both the replay and
/// the visibility formula evaluated on the edited object.
fn partition(b: &Builder, radius: &str, levels: &[f64]) -> Result<(usize, usize)> {
    let (mut lo, mut hi) = (0, 2 * levels.len());
    let mut depth = 0;
    while lo < hi {
        depth += 1;
        let mid = (lo + hi) / 2;
        let op = if mid % 2 == 0 { "<" } else { "<=" };
        let test = b.shared.keep(format!("({radius}){op}({})", levels[mid / 2]))?;
        match b.shared.answered(test.clone()).as_str() {
            "1" => hi = mid,
            "0" => lo = mid + 1,
            _ => {
                if b.shared.on && b.shared.choice.borrow().is_none() {
                    b.shared.choice.replace(Some(Replay { test, cut: false }));
                }
                return Err("dynamic polygon vertex order".into());
            }
        }
    }
    Ok((lo, depth))
}

/// Only a direct size can carry this condition. Reject both the trial
/// and its restriction if the placed size is itself ambiguous.
fn apart(b: &Builder, radius: &str, level: f64) -> Option<(String, String)> {
    use openarchistudio_oas::formula::{eval, names};
    let fields = names(radius).ok()?;
    let [name] = fields.as_slice() else { return None };
    let index = match name.as_str() {
        "Width" => 0,
        "Height" => 1,
        _ => return None,
    };
    if b.size_sources[index].is_some() {
        return None;
    }
    let input =
        b.data["parameters"].as_array()?.iter().find(|p| p["name"] == name.as_str() && p["kind"] == "length" && p["formula"].is_null())?;
    let now = input["value"].as_f64()?;
    // A strict, positive distance excludes equality alone. The comparison
    // operator for numeric equality has a relative tolerance.
    let test = limited(format!("abs(({radius})-({level}))>(0)")).ok()?;
    let valid = eval(&test, &mut |k| (k == name).then_some(now).ok_or_else(String::new)).ok()?;
    (valid == 1.).then(|| (name.clone(), test))
}

/// The clipper also removes grid subdivisions when it writes a result.
/// Discard only fixed subdivisions here, before counting the thresholds.
pub(super) fn corners(p: &Polygon) -> Polygon {
    let n = p.points.len();
    let mut q = p.clone();
    q.points.clear();
    q.marks.clear();
    for i in 0..n {
        let prev = (i + n - 1) % n;
        let next = (i + 1) % n;
        if p.marks[prev] == p.marks[i]
            && (0..2).any(|axis| {
                let [Ok(a), Ok(x), Ok(b)] = [prev, i, next].map(|idx| number(&p.points[idx][axis])) else { return false };
                a.min(b) < x
                    && x < a.max(b)
                    && p.points[prev][1 - axis] == p.points[i][1 - axis]
                    && p.points[i][1 - axis] == p.points[next][1 - axis]
            })
        {
            continue;
        }
        q.points.push(p.points[i].clone());
        q.marks.push(p.marks[i].clone());
    }
    q
}
