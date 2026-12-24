//! Additional polygon commands. Work in the original coordinates so a
//! non-uniform scale or a reflection applies to the complete curve.
use super::frame::scale;
use super::*;

type Point = [f64; 2];

#[derive(Default)]
pub(super) struct Path {
    first: Option<Point>,
    current: Option<Point>,
    tangent: Option<Point>,
    pub(super) centre: Option<Point>,
    /// The centre, and where the last edge ends, as the script wrote them.
    pub(super) pivot: Option<[String; 2]>,
    place: Option<[String; 2]>,
    after_arc: bool,
    followed: bool,
    pub(super) turns: std::collections::BTreeMap<usize, f64>,
}

fn delta(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}

fn known_or_needed(b: &Builder, x: &str) -> Result<()> {
    b.fixed::<f64>(x, "dynamic or missing arc start").map(|_| ())
}

fn length([x, y]: Point) -> f64 {
    x.hypot(y)
}

fn distance_mm([x, y]: Point, frame: &Frame) -> f64 {
    (0..3).map(|i| (1000. * (frame.axes[0][i] * x + frame.axes[1][i] * y)).powi(2)).sum::<f64>().sqrt()
}

fn unit(p: Point) -> Result<Point> {
    let len = length(p);
    if !len.is_finite() || len < 1e-12 {
        return Err("undefined polygon direction".into());
    }
    Ok([p[0] / len, p[1] / len])
}

fn rotate([x, y]: Point, radians: f64) -> Point {
    let (s, c) = radians.sin_cos();
    [x * c - y * s, x * s + y * c]
}

impl Path {
    /// Round-off at a closing arc must not introduce a separate edge.
    pub(super) fn closed(&self, frame: &Frame) -> bool {
        self.after_arc && self.current.zip(self.first).is_some_and(|(a, b)| distance_mm(delta(a, b), frame) <= 1e-6)
    }

    /// A ring whose last edge is an arc ending where only its inputs say: it
    /// may or may not meet the first point.
    pub(super) fn unsettled(&self, b: &Builder) -> bool {
        self.followed && self.place.iter().flatten().any(|x| known_or_needed(b, x).is_err())
    }

    /// Endpoints written to six decimals in metres can differ slightly
    /// from a preceding arc. Snap only at the join and in final units.
    pub(super) fn line(&mut self, p: &[String], frame: &Frame, first: bool) -> bool {
        let next = number(&p[0]).ok().zip(number(&p[1]).ok()).map(|(x, y)| [x, y]);
        let direction = next.zip(self.current).map(|(b, a)| delta(b, a));
        if first {
            self.first = next;
        }
        let join = self.after_arc && direction.is_some_and(|d| distance_mm(d, frame) <= 0.002);
        if !join {
            self.tangent = direction;
        }
        (self.after_arc, self.followed) = (false, false);
        self.current = next;
        self.place = Some([p[0].clone(), p[1].clone()]);
        join
    }

    /// An arc by its centre and a known turn, about places that follow inputs.
    fn follow(
        &mut self,
        degrees: f64,
        b: &mut Builder,
        frame: &Frame,
        profile: &mut Vec<[String; 2]>,
        direction: Option<f64>,
    ) -> Result<()> {
        let centre = self.pivot.as_ref().ok_or("missing polygon centre")?;
        let start = self.place.as_ref().ok_or("missing arc start")?;
        if !(1e-9..=360.).contains(&degrees.abs()) {
            return Err("invalid polygon arc".into());
        }
        let radial: [String; 2] = std::array::from_fn(|i| add(&start[i], &scale(&centre[i], -1.)));
        let steps = (degrees.abs() / if direction.is_some() { 120. } else { 5. }).ceil() as usize;
        if profile.len() + steps > 512 {
            return Err("polygon subdivision limit".into());
        }
        let mut end = start.clone();
        for i in 1..=steps {
            b.step()?;
            let (s, c) = (degrees * i as f64 / steps as f64).to_radians().sin_cos();
            let [s, c] = [s, c].map(|x| if x.abs() < 1e-12 { 0. } else { x });
            end = [
                add(&centre[0], &add(&scale(&radial[0], c), &scale(&radial[1], -s))),
                add(&centre[1], &add(&scale(&radial[0], s), &scale(&radial[1], c))),
            ];
            if let Some(sign) = direction {
                self.turns.insert(profile.len().checked_sub(1).ok_or("missing arc start")?, sign * degrees / steps as f64);
            }
            profile.push(frame.profile(&mm(&end[0]), &mm(&end[1]))?);
        }
        (self.place, self.current, self.tangent, self.after_arc) = (Some(end), None, None, false);
        self.followed = true;
        Ok(())
    }

    pub(super) fn curve(
        &mut self,
        code: i32,
        p: &[String],
        b: &mut Builder,
        frame: &Frame,
        profile: &mut Vec<[String; 2]>,
        direction: Option<f64>,
    ) -> Result<()> {
        let known = |i: usize| b.fixed::<f64>(&p[i], "dynamic polygon arc");
        if code == 4000 && (self.current.is_none() || self.centre.is_none()) {
            let degrees = known(1)?;
            return self.follow(degrees, b, frame, profile, direction);
        }
        if code == 900 && [0, 1].iter().any(|&i| number(&p[i]).is_err()) {
            self.centre = None;
            return Ok(());
        }
        let arg = [known(0)?, known(1)?];
        match code {
            800 => {
                self.tangent = Some(unit(arg)?);
                return Ok(());
            }
            900 => {
                self.centre = Some(arg);
                return Ok(());
            }
            _ => {}
        }
        let Some(start) = self.current else {
            self.place.iter().flatten().try_for_each(|x| known_or_needed(b, x))?;
            return Err("dynamic or missing arc start".into());
        };
        let (origin, angle) = match code {
            1000 | 2000 => {
                let [tx, ty] = unit(self.tangent.ok_or("missing polygon tangent")?)?;
                let signed_radius = if code == 1000 {
                    let [x, y] = delta(arg, start);
                    let projection = tx * y - ty * x;
                    if projection.abs() < 1e-12 {
                        return Err("undefined tangent arc".into());
                    }
                    (x * x + y * y) / (2. * projection)
                } else {
                    if arg[0] <= 0. {
                        return Err("invalid arc radius".into());
                    }
                    arg[0] * arg[1].signum()
                };
                let centre = [start[0] - ty * signed_radius, start[1] + tx * signed_radius];
                let sweep = if code == 1000 {
                    let [x, y] = delta(arg, start);
                    2. * (tx * y - ty * x).atan2(tx * x + ty * y)
                } else {
                    arg[1].to_radians()
                };
                (centre, sweep)
            }
            3000 | 4000 => {
                let centre = self.centre.ok_or("missing polygon centre")?;
                let angle = if code == 3000 {
                    let [ax, ay] = delta(start, centre);
                    let [bx, by] = unit(delta(arg, centre))?;
                    let turn = (ax * by - ay * bx).atan2(ax * bx + ay * by);
                    if (turn.abs() - std::f64::consts::PI).abs() < 1e-12 {
                        return Err("ambiguous semicircle".into());
                    }
                    turn
                } else {
                    arg[1].to_radians()
                };
                (centre, angle)
            }
            _ => return Err(format!("unsupported polygon code {code}")),
        };
        let radial = delta(start, origin);
        if !(1e-10..=1e6).contains(&length(radial)) || !(1e-10..=std::f64::consts::TAU).contains(&angle.abs()) {
            return Err("invalid polygon arc".into());
        }
        // Keep arc endpoints for a native sketch. Split long turns so a
        // nearly complete circle cannot collapse to a zero-length edge.
        let span = if direction.is_some() { 120. } else { 5. };
        let steps = (angle.to_degrees().abs() / span).ceil() as usize;
        if profile.len() + steps > 512 {
            return Err("polygon subdivision limit".into());
        }
        for i in 1..=steps {
            b.step()?;
            let [x, y] = rotate(radial, angle * i as f64 / steps as f64);
            let mut end = [origin[0] + x, origin[1] + y];
            if i == steps {
                // Keep shared vertices bit-identical when the supplied
                // endpoint already lies on the radius.
                if (code == 1000 || code == 3000) && length(delta(end, arg)) < 1e-10 {
                    end = arg;
                }
                self.current = Some(end);
                self.place = Some(end.map(|x| x.to_string()));
                self.after_arc = true;
                self.tangent = Some([-y * angle.signum(), x * angle.signum()]);
            }
            if let Some(sign) = direction {
                self.turns.insert(profile.len().checked_sub(1).ok_or("missing arc start")?, sign * angle.to_degrees() / steps as f64);
            }
            profile.push(frame.profile(&mm(&end[0].to_string()), &mm(&end[1].to_string()))?);
        }
        Ok(())
    }
}
