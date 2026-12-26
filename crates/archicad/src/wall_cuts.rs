//! Independent wall openings use an insertion frame, a direction for
//! the width and a separate depth axis. A polygonal wall's first vertex
//! and its insertion frame can be metres apart.
use super::{Data, Id, Project, Result, native_guid, object_definitions::Shape, require, round, wall_start};
use openarchistudio_core::{geom::P2, walls};
use serde_json::json;

impl Project<'_> {
    pub(super) fn wall_cut(&mut self, id: Id, v: Data<'_>) -> Result<()> {
        let wall_id = self.db.link(v, "wall")?;
        let source = self.db.get(wall_id);
        let host = self.walls.get(&wall_id).ok_or("missing cut host")?;
        let model = &self.session.model;
        let w = model.wall(native_guid(wall_id)).ok_or("missing wall")?;
        let axis = (w.end - w.start).unit();
        let (outer, inner) = walls::faces(model, w);
        let at = wall_start(source)?;
        let frame = self.db.one(source, "wall-frame")?;
        let (origin, dir, mirror) = if source.byte(at + 209)? == 1 {
            let [x, y] = frame.point(75)?;
            let angle = frame.number(91)?;
            let flip = match frame.byte(99)? {
                0 => 1.,
                1 => -1.,
                _ => return Err("wall opening mirror".into()),
            };
            (P2(x, y), P2(angle.cos(), angle.sin()), flip)
        } else {
            let [x, y, a, b] = source.point(at)?;
            (P2(x, y), (P2(a, b) - P2(x, y)).unit(), 1.)
        };
        let local = |x: f64, y: f64| dir * x + dir.perp() * (mirror * y);
        let [x, y, z] = v.point(258)?;
        let along = local(v.number(282)?, v.number(290)?);
        let normal = local(v.number(330)?, v.number(338)?);
        require(
            (along.length() - 1.).abs() < 1e-6
                && (normal.length() - 1.).abs() < 1e-6
                && along.dot(normal).abs() < 1e-6
                && (v.number(322)? - 1.).abs() < 1e-6,
            "oblique wall opening",
        )?;
        let [width, height] = v.point(364)?;
        let anchor = match v.int(386)? {
            0 => 0.5,
            1 => 0.,
            2 => -0.5,
            _ => return Err("opening anchor".into()),
        };
        let mut centre = origin + local(x, y) + along * (width * anchor);
        let depth = match v.int(402)? {
            0 => {
                // Both limits are the host faces. A small overshoot avoids
                // coplanar caps in the Boolean difference.
                require(axis.dot(normal).abs() < 1e-6 && w.plan_profile.is_empty(), "through cut on irregular wall")?;
                centre = centre + axis.perp() * ((outer + inner) * 0.5 - axis.cross(centre - w.start));
                outer - inner + 2.
            }
            1 => {
                let depth = v.mm(414)?;
                centre = centre + normal * (v.mm(406)? + depth * 0.5);
                depth
            }
            _ => return Err("unsupported wall cut extent".into()),
        };
        require(width > 0. && height > 0. && depth > 0., "wall cut size")?;
        let level = &self.levels[&host.level];
        let bottom = level.elevation + host.base_offset + z;
        // A plumb object on the interior face has local X along the wall,
        // local Y to its left. Preserve the signed distance from the face.
        let offset = inner - axis.cross(centre - w.start);
        let angle = axis.cross(along).atan2(axis.dot(along)).to_degrees();
        let shape = Shape {
            dims: json!({"Width":width,"Height":height,"Depth":round(depth)}),
            forms: vec![
                json!({"void":true,"profile":[["-Width / 2","-Depth / 2"],["Width / 2","-Depth / 2"],["Width / 2","Depth / 2"],["-Width / 2","Depth / 2"]],"from":0,"to":"Height"}),
            ],
            ..Default::default()
        };
        let item = json!({"at":[centre.0,centre.1,round(bottom)],"angle":angle,"offset":round(offset),"level":native_guid(level.source),
            "host":{"face":{"element":host.id,"face":"interior"}}});
        self.objects.register("generic", "Отверстие в стене", shape, Some((id, item)));
        self.report.partial(id, "wall opening with rectangular profile and editable cut depth");
        Ok(())
    }
}
