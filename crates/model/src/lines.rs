//! What `lines` has beside its part in `openarchistudio-parametric`.

use crate::curves::Curve;
use crate::ids::Guid;
pub use openarchistudio_parametric::lines::*;
use serde::Deserialize;
use serde::Serialize;

pub mod make;

/// A detail line: a line drawn in one view (a level's plan, a section, an elevation or a sheet), in the view's own terms
/// (plan mm, along and up, or paper mm), in line style `style`. It is any [`Curve`]: a line, an arc, a polyline through
/// points (round to the first again where closed), a circle, an ellipse or a spline. In a file it's one flat object: its
/// view, its style and its curve's fields.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "RawDetailLine", into = "RawDetailLine")]
pub struct DetailLine {
    pub view: Guid,
    /// In its plan's reflected ceiling plan rather than its floor plan.
    pub ceiling: bool,
    pub curve: Curve,
    pub style: String,
    pub start_marker: Option<Marker>,
    pub end_marker: Option<Marker>,
    /// Revit's Insulation: drawn as batt insulation this wide (mm in the view's terms) along its curve, instead of a line.
    pub insulation: Option<f64>,
    /// Revit's Center Mark Visible: a small cross drawn at the centre of each of its arcs, its circle or its ellipse.
    pub centre_mark: bool,
    /// Revit's Revision Cloud: drawn as scallops this long (mm in the view's terms) along its curve, outward round a loop.
    pub cloud: Option<f64>,
    /// A revision cloud's revision, as it's issued: "Rev 2", "B".
    pub revision: Option<String>,
}

crate::curve_struct! {
    /// A detail line as a file holds it.
    RawDetailLine {
        view: Guid,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        ceiling: bool,
        style: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start_marker: Option<Marker>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        end_marker: Option<Marker>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        insulation: Option<f64>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        centre_mark: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cloud: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        revision: Option<String>,
    }
}

impl TryFrom<RawDetailLine> for DetailLine {
    type Error = String;
    fn try_from(r: RawDetailLine) -> Result<DetailLine, String> {
        Ok(DetailLine {
            curve: r.fields().curve()?,
            view: r.view,
            ceiling: r.ceiling,
            style: r.style,
            start_marker: r.start_marker,
            end_marker: r.end_marker,
            insulation: r.insulation,
            centre_mark: r.centre_mark,
            cloud: r.cloud,
            revision: r.revision,
        })
    }
}

impl From<DetailLine> for RawDetailLine {
    fn from(l: DetailLine) -> RawDetailLine {
        let mut r = RawDetailLine {
            view: l.view,
            ceiling: l.ceiling,
            style: l.style,
            start_marker: l.start_marker,
            end_marker: l.end_marker,
            insulation: l.insulation,
            centre_mark: l.centre_mark,
            cloud: l.cloud,
            revision: l.revision,
            ..RawDetailLine::default()
        };
        r.set(&l.curve);
        r
    }
}

impl DetailLine {
    /// An error saying what to fix, unless its curve is one (see [`Curve::check`]) and its insulation, if any, a width.
    pub fn check(&self, who: &str) -> Result<(), String> {
        self.check_in(who, false)
    }

    pub(crate) fn check_in(&self, who: &str, paper: bool) -> Result<(), String> {
        for marker in [self.start_marker, self.end_marker].into_iter().flatten() {
            marker.check().map_err(|why| format!("{who}: {why}"))?;
        }
        // Model-space tolerance would reject ordinary marks shorter than
        // one millimetre on paper. Keep geometric and finite-value checks.
        if paper {
            self.curve.sound_with_radius(who, 0.01)?;
            if self.curve.length() <= 0.01 {
                return Err(format!("{who}: a paper line must be longer than 0.01 mm"));
            }
        } else {
            self.curve.check(who)?;
        }
        match self.insulation {
            Some(w) if !(w.is_finite() && w > crate::model::TOL && w <= MAX_INSULATION) => {
                Err(format!("{who}: its insulation is {w} mm wide; it's more than 1 mm and at most {MAX_INSULATION}"))
            }
            _ => Ok(()),
        }?;
        match self.cloud {
            Some(a) if !(a.is_finite() && a > crate::model::TOL && a <= MAX_INSULATION) => {
                Err(format!("{who}: its cloud's arcs are {a} mm long; they're more than 1 mm and at most {MAX_INSULATION}"))
            }
            // Two ways to draw one line: the insulation would win and the cloud go unseen.
            Some(_) if self.insulation.is_some() => Err(format!("{who}: it is insulation or a revision cloud, not both")),
            _ => Ok(()),
        }?;
        match &self.revision {
            Some(r) if r.chars().count() > crate::model::MAX_TEXT => {
                Err(format!("{who}: its revision is longer than {} letters", crate::model::MAX_TEXT))
            }
            _ => Ok(()),
        }
    }

    /// The points it's drawn through: its curve's, batt insulation's loops along it, `width` across, or a revision
    /// cloud's scallops.
    pub fn drawn(&self) -> Vec<crate::geom::P2> {
        match (self.insulation, self.cloud) {
            (Some(w), _) => batt(&self.curve, w),
            (None, Some(a)) => cloud(&self.curve, a),
            (None, None) => self.curve.points(),
        }
    }
}

/// A revision cloud along `c`: arcs about `arc` long end to end, each bulging out (round a loop, away from inside it; along
/// an open line, to its left), as Revit draws one.
pub fn cloud(c: &Curve, arc: f64) -> Vec<crate::geom::P2> {
    let Some(walk) = Walk::of(c) else { return c.points() };
    if arc.is_nan() || arc <= 0.0 {
        return walk.pts;
    }
    let closed = c.is_closed();
    // Round a loop drawn counter-clockwise, outside is to the right: an arc turning left from one point to the next bulges
    // that way.
    let sweep = match closed {
        true if crate::geom::area(&walk.pts) < 0.0 => -SCALLOP,
        true => SCALLOP,
        false => -SCALLOP,
    };
    // Where its way turns sharply (a rectangle's corners) a scallop ends, so none cuts across a corner; a curve with more
    // corners than the cap below allows is scalloped evenly instead.
    let (min, most) = (if closed { 3 } else { 1 }, crate::curves::MAX_DRAWN / SCALLOP_POINTS);
    let mut stops = vec![0.0];
    for (i, w) in walk.pts.windows(3).enumerate() {
        if (w[1] - w[0]).unit().dot((w[2] - w[1]).unit()) < 0.9 {
            stops.push(walk.along[i + 1]);
        }
    }
    stops.push(walk.total);
    let mut cuts = Vec::new();
    for span in stops.windows(2).filter(|s| s[1] - s[0] > 1e-9) {
        let n = scallops(span[1] - span[0], arc, most);
        cuts.extend((0..n).map(|k| span[0] + (span[1] - span[0]) * k as f64 / n as f64));
        // Past the most there is no use listing more: the even scalloping below takes over.
        if cuts.len() > most {
            break;
        }
    }
    cuts.push(walk.total);
    if cuts.len() - 1 < min || cuts.len() - 1 > most {
        let n = ((walk.total / arc).round() as usize).clamp(min, most);
        cuts = (0..=n).map(|k| walk.total * k as f64 / n as f64).collect();
    }
    // Each scallop draws within its share of the points a curve may draw.
    let share = (crate::curves::MAX_DRAWN / (cuts.len() - 1)).max(2);
    let mut out = Vec::new();
    for (k, w) in cuts.windows(2).enumerate() {
        let (a, b) = (walk.at(w[0]).0, walk.at(w[1]).0);
        let mut pts = Curve::arc(a, b, sweep).points();
        if pts.len() > share {
            let last = pts.len() - 1;
            pts = (0..share).map(|i| pts[i * last / (share - 1)]).collect();
        }
        out.extend(pts.into_iter().skip(usize::from(k > 0)));
    }
    out
}

#[cfg(test)]
mod tests {

    use crate::model::Model;

    #[test]
    fn a_models_own_serialization_holds_its_line_and_fill_styles_even_when_they_are_the_starting_ones() {
        // A file is written by `Model::to_json`, which has named them by GUID by then, so they were never equal to the starting
        // ones there and a rule skipping them when they are was dead; none is left.
        let v = serde_json::to_value(Model::new("x")).unwrap();
        for key in ["line_patterns", "line_styles", "fill_patterns", "region_types"] {
            assert!(v.get(key).is_some_and(|k| k.as_object().is_some_and(|o| !o.is_empty())), "{key}");
        }
        let file: serde_json::Value = serde_json::from_str(&Model::new("x").to_json().unwrap()).unwrap();
        for key in ["line_patterns", "line_styles", "fill_patterns", "region_types"] {
            assert!(file.get(key).is_some(), "{key}");
        }
    }
}
