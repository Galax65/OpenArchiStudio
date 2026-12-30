//! Straight, centred rectangular column segments with relative lengths.
//! A single native column keeps the original connections and element ID.
use super::{Data, Id, Records, Result, require};
use openarchistudio_core::model::{ColumnStep, MAX_COLUMN_STEPS};

pub(super) struct Stack {
    pub top: f64,
    pub angle: f64,
    pub steps: Vec<ColumnStep>,
}

pub(super) fn read(db: &Records, owner: Data<'_>, segments: &[Id]) -> Result<Stack> {
    require((2..=MAX_COLUMN_STEPS + 1).contains(&segments.len()), "number of column segments")?;
    let mut parts = Vec::with_capacity(segments.len());
    for &id in segments {
        let segment = db.get(id);
        require(
            db.many(segment, "circle-profile").is_empty() && db.many(segment, "beam-section").is_empty(),
            "non-rectangular column segment",
        )?;
        parts.push((id, segment, db.one(segment, "profile")?));
    }
    stack(owner, &parts)
}

fn stack(v: Data<'_>, parts: &[(Id, Data<'_>, Data<'_>)]) -> Result<Stack> {
    let n = parts.len();
    require((2..=MAX_COLUMN_STEPS + 1).contains(&n) && v.int(113)? == n, "column segment count")?;
    // The owner supplies a count followed by the ordered links. Association
    // order elsewhere in a document is not a reliable geometric order.
    let mut links = (n as u32).to_le_bytes().to_vec();
    for (id, _, _) in parts {
        links.extend(id.to_be_bytes())
    }
    require(v.0.windows(links.len()).any(|s| s == links), "column segment order")?;
    let nodes = 119 + 114 * n;
    require(v.int(nodes)? == n + 1, "column axis joints")?;
    let axis = nodes + 4 + 58 * (n + 1);
    let [x, y, z, u, w, top] = v.point(axis)?;
    let height = top - z;
    let dx = v.number(axis + 80)?;
    let dy = v.number(axis + 88)?;
    require(x == u && y == w && height > 0. && (dx.abs() - 1.).abs() < 1e-8 && dy.abs() < 1e-8, "tilted or rotated column stack")?;
    let material = parts[0].1.int(119)?;
    let finish = parts[0].1.bytes(137, 20)?;
    let mut steps = Vec::with_capacity(n - 1);
    let mut below = z;
    let mut from = 0.;
    for (i, &(_, segment, profile)) in parts.iter().enumerate() {
        let at = 119 + i * 114;
        let line = v.point::<6>(at)?;
        let hi = line[5];
        require(
            line == [x, y, below, x, y, hi]
                && hi > below
                && line == v.point(at + 48)?
                && v.mm(at + 96)? == 0.
                && (v.mm(at + 104)? - (hi - below)).abs() < 0.001,
            "offset, sloped or discontinuous column segments",
        )?;
        require(segment.int(119)? == material && segment.bytes(137, 20)? == finish, "different column segment materials or finishes")?;
        let fraction = segment.number(101)?;
        require(
            segment.short(89)? == 1 && segment.number(93)? == 0. && fraction > 0. && (fraction * height - (hi - below)).abs() < 0.001,
            "fixed or inconsistent column segment lengths",
        )?;
        let width = profile.mm(79)?;
        let depth = profile.mm(87)?;
        require(width > 0. && depth > 0., "column segment size")?;
        if i > 0 {
            steps.push(ColumnStep { from, width, depth });
        }
        below = hi;
        from += fraction;
    }
    require(below == top && (from - 1.).abs() < 1e-8, "column segment height")?;
    Ok(Stack { top, angle: if dx < 0. { 180. } else { 0. }, steps })
}

#[cfg(test)]
mod tests {
    use super::*;
    use openarchistudio_core::{
        engine::Session,
        geom, ifc,
        model::{Element, Model},
        quantities, steel, walls,
    };
    use serde_json::json;

    fn real(v: &mut [u8], at: usize, n: f64) {
        v[at..at + 8].copy_from_slice(&n.to_le_bytes());
    }

    fn stack_data() -> Stack {
        let ids = [14_u128, 21, 35];
        let axis = 119 + 3 * 114 + 4 + 4 * 58;
        let mut v = vec![0; axis + 96];
        v[113] = 3;
        v[119 + 3 * 114] = 4;
        real(&mut v, axis + 40, 3.);
        real(&mut v, axis + 80, 1.);
        v.extend(3u32.to_le_bytes());
        let mut segments = vec![];
        let mut profiles = vec![];
        let mut z = 0.;
        for (i, (height, width, depth)) in [(1.2, 0.3, 0.24), (1.05, 0.5, 0.4), (0.75, 0.18, 0.125)].into_iter().enumerate() {
            let at = 119 + i * 114;
            v.extend(ids[i].to_be_bytes());
            for offset in [0, 48] {
                real(&mut v, at + offset + 16, z);
                real(&mut v, at + offset + 40, z + height);
            }
            real(&mut v, at + 104, height);
            z += height;
            let mut segment = vec![0; 160];
            segment[89] = 1;
            real(&mut segment, 101, height / 3.);
            let mut profile = vec![0; 96];
            real(&mut profile, 79, width);
            real(&mut profile, 87, depth);
            segments.push(segment);
            profiles.push(profile);
        }
        let parse = |v: &[u8], segments: &[Vec<u8>]| {
            let parts: Vec<_> = (0..3).map(|i| (ids[i], Data(&segments[i]), Data(&profiles[i]))).collect();
            stack(Data(v), &parts)
        };
        let ok = parse(&v, &segments).unwrap();
        let mut bad = v.clone();
        real(&mut bad, 119 + 114 + 16, 1.8);
        assert!(parse(&bad, &segments).is_err());
        let mut bad = segments.clone();
        bad[1][119] = 2;
        assert!(parse(&v, &bad).is_err());
        real(&mut segments[2], 101, 0.5);
        assert!(parse(&v, &segments).is_err());
        ok
    }

    #[test]
    fn stepped_column_keeps_its_identity_at_every_cut_and_on_section_edit() {
        let column = stack_data();
        assert_eq!(column.top, 3000.);
        let mut s = Session::new();
        s.execute("type", &json!({"category":"column","name":"Pier","width":300,"depth":240,"steps":column.steps})).unwrap();
        let id = s.execute("column", &json!({"at":[0,0],"height":column.top,"type":"Pier"})).unwrap()["id"].as_u64().unwrap();
        let guid = s.model.guid(id);
        let e = s.model.elements.get(id).unwrap();
        let volume = 1200. * 300. * 240. + 1050. * 500. * 400. + 750. * 180. * 125.;
        for (z, area) in [(500., 300. * 240.), (1500., 500. * 400.), (2450., 180. * 125.)] {
            assert!((geom::area(&s.model.column_outline_at(e, z)).abs() - area).abs() < 1e-5);
        }
        let take = quantities::take(&s.model, &quantities::Index::new(&s.model), &steel::Bars::new(&s.model), id, e).unwrap();
        assert!((take.volume_m3 * 1e9 - volume).abs() < 1e-4);
        let file = ifc::export(&s.model);
        assert_eq!(file.matches("=IFCCOLUMN(").count(), 1);
        assert_eq!(file.matches("=IFCCOLUMNTYPE(").count(), 1);
        assert_eq!(file.matches("=IFCEXTRUDEDAREASOLID(").count(), 3);
        assert!(file.contains("Qto_ColumnBaseQuantities"));

        let original = s.model.to_json().unwrap();
        let (saved, skipped) = Model::read(&original).unwrap();
        assert!(skipped.is_empty());
        let parts = walls::column_prisms(&saved, saved.elements.get(guid).unwrap());
        assert_eq!(parts.len(), 3);
        assert!((parts.iter().map(walls::prism_volume).sum::<f64>() - volume).abs() < 1e-4);
        s.execute("type", &json!({"category":"column","name":"Pier","steps":[{"from":0.5,"width":200,"depth":220}]})).unwrap();
        assert_eq!(s.model.guid(id), guid);
        assert_eq!(walls::column_prisms(&s.model, s.model.elements.get(guid).unwrap()).len(), 2);
        s.execute("undo", &json!({})).unwrap();
        assert_eq!(s.model.types.column["Pier"].steps, column.steps);
        for steps in [
            json!([{"from":0.25,"width":0,"depth":80}]),
            json!([{"from":1.1,"width":300,"depth":300}]),
            json!([{"from":0.6,"width":200,"depth":200},{"from":0.5,"width":100,"depth":100}]),
        ] {
            assert!(s.execute("type", &json!({"category":"column","name":"Pier","steps":steps})).is_err());
        }
        assert!(s.execute("type", &json!({"category":"column","name":"Pier","round":true})).is_err());
        s.execute("type", &json!({"category":"column","name":"Pier","steps":[]})).unwrap();
        assert!(s.model.types.column["Pier"].steps.is_empty());
    }

    #[test]
    fn stepped_column_cuts_only_the_matching_depth_of_the_slab() {
        let mut s = Session::new();
        s.execute("type", &json!({"category":"column","name":"Pier","width":300,"depth":240,"steps":stack_data().steps})).unwrap();
        let col = s.execute("column", &json!({"at":[0,0],"height":3000,"type":"Pier"})).unwrap()["id"].as_u64().unwrap();
        s.execute("type", &json!({"category":"floor","name":"Slab","thickness":200})).unwrap();
        let id = s
            .execute("floor", &json!({"boundary":[[-1000,-1000],[1000,-1000],[1000,1000],[-1000,1000]],"offset":1300,"type":"Slab"}))
            .unwrap()["id"]
            .as_u64()
            .unwrap();
        let guid = s.model.guid(col);
        let Element::Floor(f) = s.model_mut().elements.get_mut(id).unwrap() else { panic!("expected a floor") };
        f.solid_cuts.push(guid);
        let expected = 2000. * 2000. * 200. - 100. * (300. * 240. + 500. * 400.);
        assert!((s.model.volume(id).unwrap() - expected).abs() < 1e-3);
    }
}
