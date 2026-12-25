//! Curves of the plan through points, each with the way it goes there. They are drawn as chords.
use super::*;
use reckon::{P2, Reckon, known};

/// How many chords make up one piece.
const CHORDS: usize = 8;

/// The points of a curve through nodes of a place and an angle, and with `lengths` of how far it keeps to that angle on either
/// side.
pub(super) fn line(b: &mut Builder, frame: &Frame, args: &[String], lengths: bool) -> Result<Vec<P2>> {
    let [count, status, rows @ ..] = args else { return Err("invalid spline".into()) };
    let count = b.fixed::<usize>(count, "dynamic vertex count")?;
    let status = b.fixed::<i32>(status, "dynamic spline")?;
    let stride = if lengths { 5 } else { 3 };
    if !(2..=512).contains(&count) || rows.len() != count * stride {
        return Err("invalid spline".into());
    }
    b.steps += count * CHORDS;
    b.step()?;
    let r = Reckon(&b.shared);
    let nodes: Vec<Vec<String>> = rows
        .chunks_exact(stride)
        .map(|row| row.iter().enumerate().map(|(k, x)| if k == 2 { known(b, x) } else { mm(&known(b, x)) }).collect())
        .collect();
    let (closed, smooth) = (status & 1 != 0, status & 2 != 0);
    let at = |k: usize| [&nodes[k % count][0], &nodes[k % count][1]];
    // How far a node pulls the curve towards the one before it, or the one after it.
    let pull = |k: usize, other: usize, sign: f64| -> Result<P2> {
        let [x, y] = at(k);
        let inner = closed || k > 0 && k + 1 < count;
        let far = if smooth && inner {
            let (before, after) = (at(k + count - 1), at(k + 1));
            [0, 1].map(|i| r.times(&r.less(after[i], before[i])?, &(sign / 6.).to_string()))
        } else if smooth {
            [0, 1].map(|i| r.times(&r.less(at(other)[i], at(k)[i])?, "0.3333333333333333"))
        } else {
            let reach = if lengths {
                nodes[k][if sign < 0. { 3 } else { 4 }].clone()
            } else {
                let [dx, dy] = [0, 1].map(|i| r.less(at(other)[i], at(k)[i]));
                let (dx, dy) = (dx?, dy?);
                let square = r.sum(&r.times(&dx, &dx)?, &r.times(&dy, &dy)?)?;
                number(&square).map_or_else(|_| r.name(format!("sqrt({square})/3")), |x| Ok((x.sqrt() / 3.).to_string()))?
            };
            let [s, c] = r.turn(&nodes[k][2])?;
            let reach = frame::scale(&reach, sign);
            [r.times(&reach, &c), r.times(&reach, &s)]
        };
        let [dx, dy] = far;
        Ok([r.name(r.sum(x, &dx?)?)?, r.name(r.sum(y, &dy?)?)?])
    };
    let mut line = vec![frame.profile(at(0)[0], at(0)[1])?];
    for k in 0..count - usize::from(!closed) {
        let next = (k + 1) % count;
        let hull = [at(k).map(Clone::clone), pull(k, next, 1.)?, pull(next, k, -1.)?, at(next).map(Clone::clone)];
        for step in 1..=CHORDS {
            let t = step as f64 / CHORDS as f64;
            let u = 1. - t;
            let share = [u * u * u, 3. * u * u * t, 3. * u * t * t, t * t * t];
            let place =
                |i: usize| hull.iter().zip(share).try_fold("0".to_owned(), |sum, (p, by)| r.sum(&sum, &r.times(&p[i], &by.to_string())?));
            line.push(frame.profile(&place(0)?, &place(1)?)?);
        }
    }
    Ok(line)
}
