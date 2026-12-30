//! Text labels. The point before the two polar segments is the leader tip.
//! Attached tips are local to the referenced element, even when the child
//! text still holds the coordinates of an earlier placement.
use super::*;
use openarchistudio_core::view3d::dot;

pub(super) struct Position {
    pub at: P2,
    pub leader: Option<P2>,
    pub associated: bool,
}

fn point(v: Data<'_>, at: usize) -> Result<P2> {
    let [x, y] = v.point(at)?;
    Ok(P2(x, y))
}

fn offset(v: Data<'_>, horizontal: usize) -> Result<P2> {
    let leg = |at| -> Result<P2> {
        let length = v.mm(at)?;
        let (sin, cos) = v.number(at + 8)?.sin_cos();
        require(length >= 0., "label leader length")?;
        Ok(P2(cos, sin) * length)
    };
    let shoulder = leg(399)?;
    require(
        shoulder.1.abs() < 1e-5 && ((horizontal == 0 && shoulder.0 > 0.) || (horizontal == 2 && shoulder.0 < 0.)),
        "label leader direction",
    )?;
    Ok(leg(383)? + shoulder)
}

// The links follow the geometry. Measuring back from the end of a
// four-link label would shift its coordinates by one link (33 bytes).
fn references(v: Data<'_>, id: Id, note: Id, text: Data<'_>, owner: Id) -> Result<Vec<(Id, Id)>> {
    require(
        v.short(49)? == 3
            && v.id(53)? == v.id(0)?
            && v.short(69)? == 6
            && v.int(425)? == v.0.len() - 429
            && v.short(429)? == 1
            && v.byte(431)? == 17
            && v.id(448)? == note
            && v.byte(v.0.len() - 1)? == 0,
        "label link table",
    )?;
    let reverse = text.0.len().checked_sub(34).ok_or("short label text link")?;
    require(text.byte(reverse)? == 18 && text.id(reverse + 1)? == v.id(432)? && text.id(reverse + 17)? == id, "label text backlink")?;
    let mut links = Vec::new();
    for at in (464..v.0.len() - 1).step_by(33) {
        require(v.byte(at)? == 18, "label link")?;
        links.push((v.id(at + 1)?, v.id(at + 17)?));
    }
    require(links.iter().any(|&(_, key)| key == owner), "label source database")?;
    Ok(links)
}

// The projection record holds a 3x4 transform after its counted surface
// block and parent. Match both the source class and the instance before
// mapping the local tip into the document's own horizontal and vertical.
fn projected_tip(v: Data<'_>, class: Id, links: &[(Id, Id)], xyz: [f64; 3], axes: [[f64; 3]; 2]) -> Result<P2> {
    require(
        v.short(47)? == 130 && v.short(49)? == 3 && v.id(53)? == v.id(0)? && v.short(69)? == 6 && v.bytes(104, 4)? == [1, 0, 9, 1],
        "label projection layout",
    )?;
    let base = 112 + v.int(108)?;
    let parent = v.id(base + 16)?;
    require(
        base > 112
            && class != 0
            && v.id(base)? == class
            && parent != 0
            && parent == v.id(base + 32)?
            && links.iter().any(|&(_, key)| key == parent),
        "label projection parent",
    )?;
    let mut rows = [[0.; 3]; 3];
    let mut model = [0.; 3];
    for i in 0..3 {
        let at = base + 85 + 32 * i;
        let row = [v.number(at)?, v.number(at + 8)?, v.number(at + 16)?];
        require((dot(row, row) - 1.).abs() < 1e-7 && rows[..i].iter().all(|&prior| dot(row, prior).abs() < 1e-7), "label projection axes")?;
        rows[i] = row;
        model[i] = dot(row, xyz) + v.mm(at + 24)?;
    }
    Ok(P2(dot(axes[0], model), dot(axes[1], model)))
}

pub(super) fn position(db: &Records, m: &Model, id: Id, note: Id, owner: Id, sheet: Id, text: &TextBox) -> Result<Position> {
    let v = db.get(id);
    let plain = |at| Position { at, leader: None, associated: false };
    if v.short(47)? != 130 || !matches!(v.0.len(), 531 | 564) {
        let tail = if v.short(47)? == 131 { 203 } else { 180 };
        return Ok(plain(point(v, v.0.len().checked_sub(tail).ok_or("label position")?)?));
    }
    let links = match references(v, id, note, db.get(note), owner) {
        Ok(links) => links,
        Err(_) if v.0.len() == 531 => return Ok(plain(point(v, 351)?)),
        Err(e) => return Err(e),
    };
    let associated = links.len() == 3;
    let segment = offset(v, text.horizontal);
    if !associated && (text.vertical != 0 || text.angle != 0. || segment.is_err()) {
        // Preserve the plain note for an unrecognised free label style.
        return Ok(plain(point(v, 351)?));
    }
    require(text.vertical == 0 && text.angle == 0., "label text orientation")?;
    let segment = segment?;
    let local @ [x, y, z] = v.point(351)?;
    let tip = if associated {
        let mut candidates = links.iter().filter(|&&(_, key)| {
            if db.is(owner, "document-db") {
                db.is(key, "document-element")
            } else {
                ["hatch", "window", "door", "object"].iter().any(|kind| db.is(key, kind))
            }
        });
        let &(relation, target) = candidates.next().ok_or("missing label attachment")?;
        require(candidates.next().is_none(), "ambiguous label attachment")?;
        let source = db.get(target);
        // Check a reciprocal link of the same kind at the end of the host.
        let tail = &source.0[source.0.len().saturating_sub(4096)..];
        require(
            tail.windows(33).any(|w| w[0] == 17 && w[1..17] == relation.to_be_bytes() && w[17..] == id.to_be_bytes()),
            "label attachment backlink",
        )?;
        if db.is(target, "document-element") {
            let Some(Element::View3D(view)) = m.elements.get(native_guid(sheet)) else { return Err("missing label document".into()) };
            let axes = view.document.as_ref().and_then(|d| d.axes).ok_or("missing label projection")?;
            require(db.link(source, "document-db")? == owner, "different label document")?;
            projected_tip(source, v.id(317)?, &links, local, axes)?
        } else {
            require(db.is(owner, "database") && v.id(317)? == 0, "label outside plan")?;
            if db.is(target, "hatch") {
                crate::hatch::label_origin(source)? + P2(x, y)
            } else {
                // A part may use a different handedness or insertion point.
                // Accept the axes only if they reproduce its own text anchor.
                let at = match m.elements.get(native_guid(target)) {
                    Some(Element::Component(c)) => {
                        let [a, b, _] = m.component_placement(c).place([x, if c.mirrored { -y } else { y }, z]);
                        P2(a, b)
                    }
                    Some(Element::Door(o) | Element::Window(o)) => {
                        let axis = m.wall(o.host).ok_or("missing label wall")?.axis();
                        axis.at(o.offset, z) + axis.tangent(o.offset) * x
                    }
                    _ => return Err("missing label host".into()),
                };
                require((at + segment).dist(text.at) <= 0.01, "unverified label attachment")?;
                at
            }
        }
    } else {
        P2(x, y)
    };
    Ok(Position { at: tip + segment, leader: Some(tip), associated })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::{FRAC_PI_2, PI};

    fn real(bytes: &mut [u8], at: usize, x: f64) {
        bytes[at..at + 8].copy_from_slice(&x.to_le_bytes());
    }

    fn key(bytes: &mut [u8], at: usize, id: Id) {
        bytes[at..at + 16].copy_from_slice(&id.to_be_bytes());
    }

    #[test]
    fn linked_label_checks_the_child_and_keeps_the_tip_before_variable_links() {
        let mut v = vec![0; 564];
        let mut child = vec![0; 34];
        v[49] = 3;
        v[69] = 6;
        for (i, x) in [(351, -2.), (359, 3.), (383, 1.5), (391, FRAC_PI_2), (399, 0.6), (407, PI)] {
            real(&mut v, i, x);
        }
        v[425] = 135;
        v[429] = 1;
        v[431] = 17;
        key(&mut v, 432, 37);
        key(&mut v, 448, 9);
        for (i, id) in [(464, 3), (497, 6), (530, 2)] {
            v[i] = 18;
            key(&mut v, i + 17, id);
        }
        child[0] = 18;
        key(&mut child, 1, 37);
        key(&mut child, 17, 7);
        let read = |child: &[u8], owner| references(Data(&v), 7, 9, Data(child), owner);
        assert_eq!(read(&child, 2).unwrap().len(), 3);
        assert!(read(&child, 4).is_err());
        let anchor = point(Data(&v), 351).unwrap() + offset(Data(&v), 2).unwrap();
        assert!(anchor.dist(P2(-2600., 4500.)) < 1e-8);
        assert!(offset(Data(&v), 0).is_err());
        key(&mut child, 17, 17);
        assert!(read(&child, 2).is_err());
    }

    #[test]
    fn projected_label_needs_the_same_parent_and_an_orthonormal_transform() {
        let base = 125;
        let mut v = vec![0; base + 181];
        v[47] = 130;
        v[49] = 3;
        v[69] = 6;
        v[104..108].copy_from_slice(&[1, 0, 9, 1]);
        v[108] = 13;
        key(&mut v, base, 1);
        key(&mut v, base + 16, 5);
        key(&mut v, base + 32, 5);
        for (i, x) in [0., -1., 0., 6., 1., 0., 0., -4., 0., 0., 1., 1.].into_iter().enumerate() {
            real(&mut v, base + 85 + 8 * i, x);
        }
        let tip = |bytes: &[u8], id| projected_tip(Data(bytes), 1, &[(2, id)], [300., 200., 100.], [[1., 0., 0.], [0., 0., 1.]]);
        assert_eq!(tip(&v, 5).unwrap(), P2(5800., 1100.));
        assert!(tip(&v, 3).is_err());
        assert!(tip(&v[..v.len() - 1], 5).is_err());
        real(&mut v, base + 85, 1.);
        assert!(tip(&v, 5).is_err());
    }
}
