//! Crossed chair frames. Work in a side elevation before fitting the feet
//! to the overall depth. The rear leg and front stile meet on the pivot.
use super::{Shape, Value, json};
use std::f64::consts::{PI, TAU};

type Point = [String; 2];

struct Leg {
    slope: &'static str,
    cosine: &'static str,
    foot: &'static str,
    top: &'static str,
}

const FRONT: Leg = Leg { slope: "FrontSlope", cosine: "FrontCos", foot: "FrontFoot", top: "Height - RailWidth / 2" };
const REAR: Leg = Leg { slope: "RearSlope", cosine: "RearCos", foot: "RearFoot", top: "PivotHeight" };

fn point(y: &str, z: &str) -> Point {
    [format!("({y}) * DepthScale - Depth / 2"), z.to_string()]
}

impl Leg {
    // At elevation z on the centre line, move by u across the rail and v along it.
    fn local(&self, z: &str, u: &str, v: &str) -> Point {
        let Self { slope, cosine, foot, .. } = self;
        point(
            &format!("{foot} + {slope} * ({z}) + ({u} + {slope} * ({v})) * {cosine}"),
            &format!("{z} + ({v} - {slope} * ({u})) * {cosine}"),
        )
    }

    fn brace(&self, height: &str) -> Vec<Point> {
        [("-", "-"), ("", "-"), ("", ""), ("-", "")]
            .map(|(x, y)| self.local(height, &format!("{x}RailWidth / 8"), &format!("{y}RailWidth / 2")))
            .to_vec()
    }

    fn outline(&self, steps: usize) -> Vec<Point> {
        let mut r = vec![
            point(&format!("{} - RailWidth / (2 * {})", self.foot, self.cosine), "0"),
            point(&format!("{} + RailWidth / (2 * {})", self.foot, self.cosine), "0"),
        ];
        for i in 0..=steps {
            let (s, c) = (PI * i as f64 / steps as f64).sin_cos();
            r.push(self.local(self.top, &format!("RailWidth * {:.12}", c / 2.), &format!("RailWidth * {:.12}", s / 2.)));
        }
        r
    }
}

fn edges(sketch: &mut Vec<Value>, r: &[Point]) {
    for (a, b) in r.iter().zip(r.iter().cycle().skip(1)) {
        sketch.push(json!({"start":a,"end":b}));
    }
}

fn extrude(s: &mut Shape, sketch: &[Value], [a, b]: [&str; 2], finish: &str) {
    let mut form = json!({"plane":"yz","sketch":sketch,"from":a,"to":b});
    if !finish.is_empty() {
        form["material"] = json!(finish);
    }
    s.forms.push(form);
}

pub(super) fn build(s: &mut Shape, segments: usize, frame: &str, seat: &str, back: &str) {
    // Even the pin needs sketch edges longer than 1 mm after depth fitting.
    let segments = segments.clamp(12, 48);
    s.dims["RailWidth"] = json!(45);
    s.dims["FrameThickness"] = json!(21);
    s.dims["SeatThickness"] = json!(24);
    s.derive([
        ("PivotHeight", "length", "SeatHeight + (Height - SeatHeight) / 4"),
        ("FrontSlope", "number", "Depth / Height"),
        ("RearSlope", "number", "FrontSlope - Depth / PivotHeight"),
        ("FrontCos", "number", "1 / sqrt(1 + FrontSlope * FrontSlope)"),
        ("RearCos", "number", "1 / sqrt(1 + RearSlope * RearSlope)"),
        ("FrontFoot", "length", "RailWidth / (2 * FrontCos)"),
        ("RearFoot", "length", "FrontFoot + Depth"),
        ("DepthScale", "number", "Depth / (RearFoot + RailWidth / (2 * RearCos))"),
        ("PinHeight", "length", "SeatHeight - SeatThickness / 2"),
        ("PinCentre", "length", "FrontFoot + FrontSlope * PinHeight"),
        ("BackBase", "length", "(Height + SeatHeight) / 2"),
    ]);
    let outer = ["-Width / 2", "Width / 2"];
    let inner = ["-Width / 2 + FrameThickness", "Width / 2 - FrameThickness"];
    let clear = ["-Width / 2 + FrameThickness * 2", "Width / 2 - FrameThickness * 2"];
    let front = FRONT.brace("SeatHeight / 4");
    let low = REAR.brace("SeatHeight * 0.3");
    let high = REAR.brace("SeatHeight * 0.6");
    let pin: Vec<_> = (0..segments)
        .map(|i| {
            let (sin, cos) = (TAU * i as f64 / segments as f64).sin_cos();
            point(&format!("PinCentre + SeatThickness * {:.12}", cos / 2.), &format!("PinHeight + SeatThickness * {:.12}", sin / 2.))
        })
        .collect();
    let board = [
        FRONT.local("BackBase", "-RailWidth / 8", "0"),
        FRONT.local("BackBase", "RailWidth / 8", "0"),
        FRONT.local("Height", "RailWidth / 8", "0"),
        FRONT.local("Height", "-RailWidth / 8", "0"),
    ];
    // Through mortises are holes in the side sketches. The back board
    // enters from the rounded top, so its slot is open at that end.
    let mut stiles = Vec::new();
    edges(&mut stiles, &FRONT.outline(segments / 2));
    edges(&mut stiles, &front);
    edges(&mut stiles, &pin);
    let mut legs = Vec::new();
    edges(&mut legs, &REAR.outline(segments / 2));
    edges(&mut legs, &low);
    edges(&mut legs, &high);
    for side in 0..2 {
        let span = |a, b| if side == 0 { [a, b] } else { [b, a] };
        extrude(s, &stiles, span(outer[side], inner[side]), frame);
        extrude(s, &legs, span(inner[side], clear[side]), frame);
    }
    s.forms.push(json!({"plane":"yz","profile":board,"from":outer[0],"to":outer[1],"void":true,"cuts":"forms"}));
    for (profile, [a, b], finish) in
        [(&front[..], outer, frame), (&low, inner, frame), (&high, inner, frame), (&board, outer, back), (&pin, outer, frame)]
    {
        let mut sketch = Vec::new();
        edges(&mut sketch, profile);
        extrude(s, &sketch, [a, b], finish);
    }
    s.block(
        clear,
        ["SeatHeight - SeatThickness", "SeatHeight"],
        ["FrontFoot * DepthScale - Depth / 2", "(RearFoot + RearSlope * SeatHeight) * DepthScale - Depth / 2"],
        seat,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Compatibility, ObjectDefinitions, Progress, Session};
    use std::collections::BTreeMap;

    #[test]
    fn folding_chair_keeps_the_pivot_and_seat_live_across_sizes() {
        let mut definitions = ObjectDefinitions::default();
        let source = openarchistudio_core::ids::Guid::new().to_string();
        for width in [460, 510] {
            let mut s = Shape {
                source: Some(source.clone()),
                dims: json!({"Width":width,"Height":860,"Depth":480,"SeatHeight":455}),
                ..Default::default()
            };
            build(&mut s, 24, "", "", "");
            definitions.register("furniture", "Folding chair", s, None);
        }
        let mut session = Session::new();
        definitions.install(&mut session, &Progress::new(), &mut Compatibility::default()).unwrap();
        session.model_mut().resolve();
        crate::sync_attributes(session.model_mut());
        let obj = session.model.objects.get("PLN · Folding chair").unwrap();
        assert!(obj.allows_overrides());
        for (size, width) in [("460 x 480 x 860", 460.), ("510 x 480 x 860", 510.)] {
            for seat in [430., 455., 500.] {
                let values = obj.values(size, &BTreeMap::from([("SeatHeight".into(), json!(seat))])).unwrap();
                let pieces = obj.pieces(&values).unwrap();
                assert_eq!(pieces.len(), 10);
                for piece in &pieces {
                    assert!(openarchistudio_core::view3d::shell_measures(&piece.tris, None).1 > 0.);
                }
                let plank = pieces.last().unwrap();
                assert_eq!((plank.bottom, plank.top), (seat - 24., seat));
                let (_, vol, _) = openarchistudio_core::view3d::shell_measures(&plank.tris, None);
                let pivot = seat + (860. - seat) / 4.;
                let depth = 480. * (1. - seat / pivot + seat / 860.);
                let scale = 480.
                    / (480. + 22.5 * (1. + (480_f64 / 860.).powi(2)).sqrt() + 22.5 * (1. + (480. / 860. - 480. / pivot).powi(2)).sqrt());
                assert!((vol - (width - 84.) * depth * scale * 24.).abs() < 0.01);
            }
        }
        session.model.check().unwrap();
    }
}
