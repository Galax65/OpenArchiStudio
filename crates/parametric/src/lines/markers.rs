//! Line endings share one geometric definition between the picker, views and vector output.

use crate::render::Prim;
use crate::render::Rgb;
use serde::Deserialize;
use serde::Serialize;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MarkerShape {
    Circle,
    CrossCircle,
    #[default]
    Disc,
    Target,
    Band,
    Slash15,
    Slash30,
    Slash45,
    Slash60,
    Slash75,
    Slash90,
    Open15,
    Open30,
    Open45,
    Open60,
    Closed15,
    Closed30,
    Closed45,
    Closed60,
    Filled15,
    Filled30,
    Filled45,
    Filled60,
    Left15,
    Left30,
    Left45,
    Left60,
    Right15,
    Right30,
    Right45,
    Right60,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Marker {
    pub shape: MarkerShape,
    /// Full span of the head, or diameter of the circle, in paper mm.
    pub size: f64,
    pub pen: u8,
}

impl Default for Marker {
    fn default() -> Self {
        Self { shape: MarkerShape::Disc, size: 1.5, pen: 1 }
    }
}

impl Marker {
    /// Stop the shaft at the rim or base of a closed head. Only the
    /// displayed path is trimmed. The editable curve still ends at its tip.
    pub fn trim(self, points: &mut Vec<(f32, f32)>, scale: f32, start: bool) {
        use MarkerShape::*;
        let half = self.size as f32 * scale * 0.5;
        let mut left = match self.shape {
            Circle | Disc | CrossCircle | Target | Closed45 | Filled45 => half,
            Closed15 | Filled15 => half / 15_f32.to_radians().tan(),
            Closed30 | Filled30 => half / 30_f32.to_radians().tan(),
            Closed60 | Filled60 => half / 60_f32.to_radians().tan(),
            _ => return,
        };
        if start {
            points.reverse();
        }
        while let [.., a, b] = points.as_mut_slice() {
            let (dx, dy) = (a.0 - b.0, a.1 - b.1);
            let len = dx.hypot(dy);
            if len > left {
                b.0 += dx * (left / len);
                b.1 += dy * (left / len);
                break;
            }
            left -= len;
            points.pop();
        }
        if start {
            points.reverse();
        }
    }

    pub fn check(&self) -> Result<(), String> {
        if self.pen == 0 || !(0.01..=1000.).contains(&self.size) {
            return Err("a line marker needs a pen from 1 to 255 and a size from 0.01 to 1000 mm".into());
        }
        Ok(())
    }
}

impl MarkerShape {
    pub fn geometry(self, tip: (f32, f32), inside: (f32, f32), size: f32, width: f32, color: Rgb) -> Vec<Prim> {
        use MarkerShape::*;
        let dx = tip.0 - inside.0;
        let dy = tip.1 - inside.1;
        let length = dx.hypot(dy);
        if length < 1e-6 || !length.is_finite() || !size.is_finite() || size <= 0. {
            return Vec::new();
        }
        let k = size * 0.5 / length;
        let point = |x: f32, y: f32| (tip.0 + (dx * x + dy * y) * k, tip.1 + (dy * x - dx * y) * k);
        let line = |pts, closed| Prim::Line { pts, width, dash: None, color, closed };
        let fill = |ring| Prim::Fill { alpha: 255, rings: vec![ring], color };
        let angle: f32 = match self {
            Disc | Circle | CrossCircle | Target => {
                let arc = |i: usize| {
                    let t = std::f32::consts::TAU * i as f32 / 64.;
                    point(t.cos(), t.sin())
                };
                let ring: Vec<_> = (0..64).map(arc).collect();
                if self == Disc {
                    return vec![fill(ring.clone()), line(ring, true)];
                }
                let mut out = vec![line(ring, true)];
                if self == CrossCircle {
                    out.push(line(vec![point(-1., 0.), point(1., 0.)], false));
                    out.push(line(vec![point(0., -1.), point(0., 1.)], false));
                } else if self == Target {
                    for start in [0, 32] {
                        out.push(fill(std::iter::once(tip).chain((start..=start + 16).map(arc)).collect()));
                    }
                }
                return out;
            }
            Band => return vec![line(vec![point(-3., 1.), point(-1., 1.), tip, point(-1., -1.), point(-3., -1.)], false)],
            Open15 | Closed15 | Filled15 | Left15 | Right15 | Slash15 => 15.,
            Open30 | Closed30 | Filled30 | Left30 | Right30 | Slash30 => 30.,
            Open45 | Closed45 | Filled45 | Left45 | Right45 | Slash45 => 45.,
            Open60 | Closed60 | Filled60 | Left60 | Right60 | Slash60 => 60.,
            Slash75 => 75.,
            Slash90 => 90.,
        };
        let angle = angle.to_radians();
        let x = -1. / angle.tan();
        let a = point(x, 1.);
        let b = point(x, -1.);
        match self {
            Open15 | Open30 | Open45 | Open60 => vec![line(vec![a, tip, b], false)],
            Closed15 | Closed30 | Closed45 | Closed60 => vec![line(vec![a, tip, b], true)],
            Filled15 | Filled30 | Filled45 | Filled60 => vec![fill(vec![a, tip, b]), line(vec![a, tip, b], true)],
            Left15 | Left30 | Left45 | Left60 => vec![line(vec![a, tip], false)],
            Right15 | Right30 | Right45 | Right60 => vec![line(vec![b, tip], false)],
            _ => vec![line(vec![point(-angle.cos(), -angle.sin()), point(angle.cos(), angle.sin())], false)],
        }
    }
}
