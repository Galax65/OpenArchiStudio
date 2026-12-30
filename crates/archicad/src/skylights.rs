//! Skylights cut the plane they stand on. A and B run along the eave and
//! up the slope. The insertion point is the lower edge's centre.
use super::*;
use openarchistudio_core::model::{Element, FaceRole};
use openarchistudio_core::project_layers::{PlanSymbol, Representation};

struct Window {
    at: [f64; 2],
    angle: f64,
    width: f64,
    length: f64,
    thickness: f64,
    slope: f64,
}

impl Window {
    fn read(v: Data<'_>) -> Result<Self> {
        require(v.short(53)? == 130 && v.id(59)? == v.id(0)?, "skylight layout")?;
        let n = v.int(203)?;
        require(n <= 65536, "skylight id length")?;
        let pos = 226 + 2 * n;
        let [width, length] = v.point(119)?;
        let at = v.point(pos + 16)?;
        let angle = v.number(pos + 56)?;
        let slope = v.number(pos + 64)?;
        let thickness = v.mm(pos + 72)?;
        require(width > 0. && length > 0. && thickness > 0. && (0.0..std::f64::consts::FRAC_PI_2).contains(&slope), "skylight dimensions")?;
        Ok(Self { at, angle, width, length, thickness, slope })
    }

    fn placement(&self, m: &Model, roof: Id, level: Id) -> Result<Value> {
        let element = native_guid(roof);
        require(matches!(m.elements.get(element), Some(Element::Roof(_))), "skylight roof")?;
        let top = m.face_at(element, FaceRole::Top, self.at).ok_or("missing roof plane")?;
        let bottom = m.face_at(element, FaceRole::Bottom, self.at).ok_or("missing roof underside")?;
        let (sin, cos) = self.slope.sin_cos();
        let normal = [self.angle.sin() * sin, -self.angle.cos() * sin, cos];
        require(top.on && top.normal.into_iter().zip(normal).all(|(a, b)| (a - b).abs() < 1e-5), "skylight alignment")?;
        require(((top.point[2] - bottom.point[2]) * cos - self.thickness).abs() < 0.1, "skylight roof thickness")?;
        Ok(json!({"level":native_guid(level),"host":{"face":{"element":element,"face":"top"}},
            "at":self.at,"angle":round(self.angle.to_degrees())}))
    }

    /// Slope of each jamb in a section through the skylight's local YZ plane.
    /// The add-on codes are vertical, square to the roof, horizontal and custom.
    fn edge(&self, p: &Params, key: &str) -> Result<f64> {
        require(p.has(key), "missing skylight edge")?;
        match p.get(key) {
            0. => Ok(self.slope.tan()),
            1. => Ok(0.),
            2. if self.slope > 1e-6 => Ok(-1. / self.slope.tan()),
            _ => Err("PLN: unsupported skylight edge angle".into()),
        }
    }

    fn host(&self, def: &mut Value, values: &mut BTreeMap<String, Value>, p: &Params) -> Result<()> {
        require(p.get("ac_custom_3d_hole") == 0., "custom skylight cut")?;
        let low = self.edge(p, "ac_edge_lower_type")?;
        let high = self.edge(p, "ac_edge_upper_type")?;
        let gap = |z: f64| self.length + z * (high - low);
        require(gap(1.) > 0. && gap(-self.thickness - 1.) > 0., "crossing skylight edges")?;
        let params = def["parameters"].as_array_mut().ok_or("skylight parameters")?;
        for (name, kind, value) in [("ShaftDepth", "length", self.thickness), ("ShaftLower", "number", low), ("ShaftUpper", "number", high)]
        {
            require(!params.iter().any(|q| q["name"] == name), "duplicate skylight input")?;
            params.push(json!({"name":name,"kind":kind,"value":value}));
            values.insert(name.into(), json!(value));
        }
        def["options"]["work_plane_based"] = json!(true);
        def["options"]["always_vertical"] = json!(false);
        def["ifc"] = json!({"class":"IFCWINDOW","predefined":"SKYLIGHT"});
        // Continue both edges 1 mm beyond the roof. Only the host is cut,
        // never the lining or the sash, even when they precede this void.
        def["forms"].as_array_mut().ok_or("skylight forms")?.push(json!({
            "plane":"yz","void":true,"cuts":"host","from":"-Width / 2","to":"Width / 2",
            "profile":[["ShaftLower",1],["Depth + ShaftUpper",1],
                ["Depth - (ShaftDepth + 1) * ShaftUpper","-ShaftDepth - 1"],
                ["-(ShaftDepth + 1) * ShaftLower","-ShaftDepth - 1"]]
        }));
        Ok(())
    }

    // When the scripts cannot be translated, keep only the lining dimensions
    // recorded by the part. Glass without a declared thickness is a surface.
    fn lining(&self, p: &Params, surfaces: &HashMap<usize, String>) -> Result<(Value, BTreeMap<String, Value>)> {
        let depth = p.get("ifc_liningdepth");
        let frame = p.get("ifc_liningthickness");
        require(depth > 0. && frame > 0. && 2. * frame < self.width.min(self.length), "skylight lining")?;
        let material = |key| surfaces.get(&(p.get(key) as usize)).cloned().unwrap_or_default();
        let mut shape = object_definitions::Shape::default();
        let left = "-Width / 2";
        let right = "Width / 2";
        let x0 = "-Width / 2 + FrameWidth";
        let x1 = "Width / 2 - FrameWidth";
        let y1 = "Depth - FrameWidth";
        for (x, y) in
            [([left, x0], ["0", "Depth"]), ([x1, right], ["0", "Depth"]), ([x0, x1], ["0", "FrameWidth"]), ([x0, x1], [y1, "Depth"])]
        {
            shape.block(x, ["0", "FrameDepth"], y, "FrameFinish");
        }
        if p.get("gs_glass_mat") > 0. {
            shape.forms.push(json!({"profile":[[x0,"FrameWidth"],[x1,"FrameWidth"],[x1,y1],[x0,y1]],
                "from":"FrameDepth / 2","to":"FrameDepth / 2","allow_surface":true,"material":"Glazing"}));
        }
        let mut values = BTreeMap::new();
        let params = [
            ("Width", "length", json!(self.width)),
            ("Depth", "length", json!(self.length)),
            ("FrameWidth", "length", json!(frame)),
            ("FrameDepth", "length", json!(depth)),
            ("FrameFinish", "material", json!(material("gs_frame_mat"))),
            ("Glazing", "material", json!(material("gs_glass_mat"))),
        ]
        .map(|(name, kind, value)| {
            values.insert(name.into(), value.clone());
            json!({"name":name,"kind":kind,"value":value})
        });
        Ok((json!({"name":"Мансардное окно","category":"generic","parameters":params,"forms":shape.forms}), values))
    }
}

impl Project<'_> {
    pub(super) fn skylight(&mut self, id: Id, v: Data<'_>) -> Result<()> {
        let db = self.db;
        let floor = self.databases.get(&db.link(v, "database")?).ok_or("unknown skylight storey")?;
        let roof = db.link(v, "roof")?;
        require(db.many(db.get(roof), "skylight").contains(&id), "skylight roof link")?;
        let part = db.link(v, "part")?;
        let p = Params::load(db, part, "object")?;
        let window = Window::read(v)?;
        let item = window.placement(&self.session.model, roof, self.levels[floor].source)?;
        let source = library::main_guid(db.get(part));
        let attributes = library_objects::Attributes { surfaces: &self.surfaces, lines: &self.line_types, fills: &self.fill_names };
        let stand = library_objects::Stand {
            at: window.at,
            angle: window.angle.to_degrees(),
            mirrored: false,
            size: [window.width, window.length, p.get("zzyzx")],
            bounds: None,
        };
        let taken = self.library.take(id, &stand, None, &attributes).map(|p| (self.library.definition(p.definition), p));
        let (key, mut def, mut values, detail) = if let Some((template, taken)) = taken
            && template["category"] == "generic"
            && template["forms"].as_array().is_some_and(|forms| forms.iter().any(|f| f["void"] != true))
        {
            (format!("skylight translation {}", taken.definition), template.clone(), taken.values, "translated roof window with a host cut")
        } else {
            let (def, values) = window.lining(&p, &self.surfaces)?;
            let key = format!("skylight lining {:?} {}", library::revision(db, v, db.get(part)), p.get("gs_glass_mat") > 0.);
            (key, def, values, "skylight reconstructed from lining dimensions and roof edge cuts")
        };
        window.host(&mut def, &mut values, &p)?;
        let display = if def["symbols"].as_array().is_some_and(|s| !s.is_empty()) {
            Representation::Symbolic
        } else {
            Representation::ProjectedOverhead
        };
        self.session
            .model_mut()
            .project_layers
            .symbols
            .insert(native_guid(id), PlanSymbol { display, skylight: true, ..Default::default() });
        self.objects.place_named(source, key, &def, values, ("component", id, item));
        self.report.partial(id, detail);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openarchistudio_core::ifc;

    #[test]
    fn skylight_uses_the_lower_edge_of_the_roof_and_cuts_both_faces() {
        let mut session = Session::new();
        let reply = construct(
            &mut session,
            "roof",
            &json!({
                "boundary":[[0,0],[6000,0],[6000,4500],[0,4500]],"slope":30,"gables":[1,2,3],"overhang":0
            }),
        )
        .unwrap();
        let roof = 0x12597a3ec28148b584cb1d32ae0fde56;
        identify(&mut session, &reply, roof).unwrap();
        session.model_mut().resolve();
        let m = &session.model;
        let Some(Element::Roof(r)) = m.elements.get(native_guid(roof)) else { panic!("missing roof") };
        let level = native_guid(r.level.as_u128()).as_u128();
        let thickness = m.types.roof[&r.type_name].thickness;
        let mut records = ObjectDefinitions::default();
        let p = Params::from_numbers([
            ("ac_edge_lower_type", 0.),
            ("ac_edge_upper_type", 2.),
            ("gs_glass_mat", 3.),
            ("ifc_liningthickness", 65.),
            ("ifc_liningdepth", 120.),
        ]);
        let slope = 30f64.to_radians();
        let [first, second] = [1, 2].map(|n| openarchistudio_core::ids::Guid::seeded(11, n).as_u128());
        for (id, x, w, count) in [(first, 1500., 900., 0usize), (second, 3900., 1100., 8)] {
            let at = 226 + 2 * count;
            let mut raw = vec![0; at + 80];
            raw[53..55].copy_from_slice(&130u16.to_le_bytes());
            raw[203..207].copy_from_slice(&(count as u32).to_le_bytes());
            for (i, n) in
                [(119, w / 1000.), (127, 1.4), (at + 16, x / 1000.), (at + 24, 0.8), (at + 64, slope), (at + 72, thickness / 1000.)]
            {
                raw[i..i + 8].copy_from_slice(&n.to_le_bytes());
            }
            assert!(Window::read(Data(&raw[..raw.len() - 1])).is_err());
            let window = Window::read(Data(&raw)).unwrap();
            let item = window.placement(m, roof, level).unwrap();
            let (mut def, mut values) = window.lining(&p, &HashMap::new()).unwrap();
            window.host(&mut def, &mut values, &p).unwrap();
            records.place_named(None, "test lining".into(), &def, values, ("component", id, item));
        }
        let mut report = Compatibility::default();
        records.install(&mut session, &Progress::new(), &mut report).unwrap();
        assert!(report.skipped.is_empty(), "{:?}", report.skipped);
        session.model_mut().resolve();
        sync_attributes(session.model_mut());
        let m = &session.model;
        m.check().unwrap();
        let mut same: Option<&String> = None;
        for (id, x, w) in [(first, 1500., 900.), (second, 3900., 1100.)] {
            let Some(Element::Component(c)) = m.elements.get(native_guid(id)) else { panic!("missing roof window") };
            if let Some(previous) = same {
                assert_eq!(&c.object, previous);
            }
            same = Some(&c.object);
            let host = m.face_at(native_guid(roof), FaceRole::Top, [x, 800.]).unwrap();
            let placed = m.component_placement(c);
            assert!(placed.insertion.into_iter().zip(host.point).all(|(a, b)| (a - b).abs() < 0.001));
            assert!((placed.axes[1][2] - slope.sin()).abs() < 1e-6);
            let cuts = m.face_voids(c);
            assert_eq!(cuts.len(), 1);
            let vertices = cuts[0].iter().flatten();
            // The low cut stays vertical and the high one horizontal.
            let z = host.point[2] + 1400. * slope.sin();
            for point in vertices {
                assert!(((point[0] - x).abs() - w / 2.).abs() < 0.001);
                assert!((point[1] - 800.).abs() < 0.001 || (point[2] - z).abs() < 0.001);
            }
        }
        let text = ifc::export(m);
        assert_eq!(text.matches("IFCWINDOW(").count(), 2);
        assert_eq!(text.matches("IFCRELFILLSELEMENT(").count(), 2);
        assert_eq!(text.matches("IFCRELVOIDSELEMENT(").count(), 2);
        assert!(text.contains(",1400.,900.,.SKYLIGHT."));
        assert!(text.contains(",1400.,1100.,.SKYLIGHT."));
    }
}
