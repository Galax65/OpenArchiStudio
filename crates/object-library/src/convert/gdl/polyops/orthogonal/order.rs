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
        if levels.is_empty()
            || levels.len() > 7
            || half_span(b, radius).is_none() && cases::interval_order(&b.shared, radius, "0") != Some(Ordering::Greater)
        {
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

/// A hosted opening has positive nominal sizes. The settings pass can
/// clamp a dimension to the same allowance several times. Refer to that
/// minimum once in the input condition, independently of drawing locals.
fn half_span(b: &Builder, radius: &str) -> Option<(&'static str, String)> {
    if !b.opening || !b.size_trial || b.shared.structural {
        return None;
    }
    let (own, "/", "2") = algebra::sides(radius)? else { return None };
    for (i, name) in ["Width", "Height"].into_iter().enumerate() {
        if b.size_sources[i].is_some()
            || !b.data["parameters"].as_array()?.iter().any(|f| {
                f["name"] == name && f["kind"] == "length" && f["formula"].is_null() && f["value"].as_f64().is_some_and(|v| v > 0.)
            })
        {
            continue;
        }
        let size = format!("({name} / 1000)");
        if let Some(min) = settings::minimum(b, own, &size) {
            let span = if min.is_empty() { size } else { format!("max({size},{min})") };
            return Some((name, format!("({span})/(2)")));
        }
    }
    None
}

pub(super) fn opposite(b: &Builder, a: &str, c: &str) -> Option<Ordering> {
    let before = |x: &str, y: &str| {
        if let Some(("0", "-", inner)) = algebra::sides(x) {
            (inner == y || y == "0") && half_span(b, inner).is_some()
        } else {
            x == "0" && half_span(b, y).is_some()
        }
    };
    if before(a, c) { Some(Ordering::Less) } else { before(c, a).then_some(Ordering::Greater) }
}

/// Only a direct size can carry this condition. Reject both the trial
/// and its restriction if the placed size is itself ambiguous.
fn apart(b: &Builder, radius: &str, level: f64) -> Option<(String, String)> {
    use openarchistudio_oas::formula::{eval, names};
    if let Some((name, span)) = half_span(b, radius) {
        let test = limited(format!("abs(({span})-({level}))>(0)")).ok()?;
        let inputs = b.data["parameters"].as_array()?;
        let read = |key: &str| inputs.iter().find(|f| f["name"] == key && f["formula"].is_null())?["value"].as_f64();
        for key in names(&test).ok()? {
            read(&key)?;
        }
        let valid = eval(&test, &mut |k| read(k).ok_or_else(String::new)).ok()?;
        return (valid == 1.).then(|| (name.to_owned(), test));
    }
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

#[test]
fn polygon_scope_opening_keeps_the_order_of_opposite_sides_above_a_frame_minimum() {
    use openarchistudio_oas::formula::eval;
    let mut b = Builder::new();
    b.opening = true;
    b.size_trial = true;
    b.shared.on = true;
    b.input("Width", "length", json!(850)).unwrap();
    b.input("Frame", "number", json!(0.3)).unwrap();
    let first = b.shared.named("if(((Width / 1000))<(Frame),Frame,(Width / 1000))".into(), 0).unwrap();
    let full = b.shared.named(format!("if(({first})<(Frame),Frame,{first})"), 0).unwrap();
    let radius = format!("({full})/(2)");
    let left = format!("(0)-({radius})");
    assert_eq!(super::compare(&b, &left, &radius), Ok(Ordering::Less));
    assert_eq!(super::compare(&b, &radius, &left), Ok(Ordering::Greater));
    assert!(super::compare(&b, &radius, "0.5").is_err());
    let (name, test) = apart(&b, &radius, 0.5).unwrap();
    assert_eq!(name, "Width");
    for (width, frame, ok) in [(850., 0.3, 1.), (1000., 0.3, 0.), (850., 1., 0.), (1000., 1.1, 1.), (1000.00001, 0.3, 1.)] {
        assert_eq!(
            eval(&test, &mut |k| match k {
                "Width" => Ok(width),
                "Frame" => Ok(frame),
                _ => Err(k.to_owned()),
            })
            .unwrap(),
            ok
        );
    }
    assert!(apart(&b, &radius, 0.425).is_none());
    for x in ["if(((Width / 1000))<(Frame),(Width / 1000),Frame)", "if((Width)<(Frame),Other,Width)", "Frame"] {
        assert!(half_span(&b, &format!("({x})/(2)")).is_none());
    }
    b.size_sources[0] = Some("Linked".into());
    assert!(half_span(&b, &radius).is_none());
    b.size_sources[0] = None;
    b.opening = false;
    assert!(half_span(&b, &radius).is_none());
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
