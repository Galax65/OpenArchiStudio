//! Project parameter tables and reuse of native objects and variants.
use super::*;

pub(super) use openarchistudio_core::object::lattice::MAX_BARS;

#[derive(Default)]
pub(super) struct Params {
    fields: HashMap<String, f64>,
    pub panels: Vec<[f64; 4]>,
}

impl Params {
    #[cfg(test)]
    pub fn from_numbers<const N: usize>(values: [(&str, f64); N]) -> Self {
        Self { fields: values.into_iter().map(|(k, v)| (k.into(), v)).collect(), ..Self::default() }
    }

    pub fn get(&self, key: &str) -> f64 {
        self.fields.get(key).copied().unwrap_or_default()
    }
    pub fn has(&self, key: &str) -> bool {
        self.fields.contains_key(key)
    }
    pub fn first(&self, keys: &[&str], default: f64) -> f64 {
        keys.iter().map(|k| self.get(k)).find(|x| *x > 0.).unwrap_or(default)
    }
    // The earlier descriptor and the current inputs are sibling links
    // on the instance. Later descriptors own the input link themselves.
    pub fn placed(db: &Records, instance: Id, part: Id, kind: &str) -> Result<Self> {
        let owner = if db.get(part).id(0) == Ok(rof::EARLIER_PART) { instance } else { part };
        Self::load(db, owner, kind)
    }

    /// The record of a part's parameters, as the placement has them.
    fn record(db: &Records, part: Id) -> Option<Data<'_>> {
        let mut refs = db.many(db.get(part), "current-inputs");
        if refs.is_empty() {
            refs = db.many(db.get(part), "params");
        }
        let [id] = refs.as_slice() else { return None };
        Some(db.get(*id))
    }
    /// The same table as the part's own file has it.
    pub fn table(db: &Records, part: Id) -> Option<&[u8]> {
        let record = Self::record(db, part)?;
        let at = if record.short(43) == Ok(3) && record.short(41) == Ok(2) {
            // Short records have two identical counts preceding the
            // table version. Array offsets are relative to the second.
            if record.int(50).ok()? != record.int(54).ok()? {
                return None;
            }
            54
        } else {
            57
        };
        record.0.get(at..)
    }
    pub fn load(db: &Records, part: Id, kind: &str) -> Result<Self> {
        let mut p = Self::default();
        let Some(table) = Self::table(db, part) else { return Ok(p) };
        let v = Data(table);
        let count = v.int(0)?;
        require(count <= 8192 && 16 + 72 * count <= v.0.len(), "parameter table")?;
        let end = 16 + 72 * count;
        for i in 0..count {
            let at = 40 + i * 72;
            let name = v.bytes(at, 32)?.split(|&b| b == 0).next().unwrap_or_default();
            if !name.is_ascii() {
                continue;
            }
            let mut key = String::from_utf8_lossy(name).to_ascii_lowercase();
            let code = v.short(at - 24)?;
            let array = v.byte(at - 22)?;
            if array != 0 {
                if code != 2 || array != 1 || !matches!((kind, key.as_str()), ("window", "ifc_windowpanel") | ("door", "ifc_doorpanel")) {
                    continue;
                }
                let rows = v.int(at - 20)?;
                let start = v.int(at + 32)?;
                let size = v.int(at + 36)?;
                if !(1..=32).contains(&rows)
                    || v.int(at - 16)? != 4
                    || start < end
                    || size != 32 * rows + v.int(at + 40)?
                    || start + size > v.0.len()
                {
                    continue;
                }
                for j in 0..rows {
                    let mut row = [0.; 4];
                    for (k, y) in row.iter_mut().enumerate() {
                        *y = v.number(start + 32 * j + 8 * k)?;
                    }
                    if kind == "door" {
                        row[0] = round(row[0] * 1000.);
                    }
                    p.panels.push(row);
                }
                continue;
            }
            let value = match code {
                0 | 9 | 10 | 11 | 13 => v.int(at - 8)? as f64,
                16 if kind == "curtain" && matches!(key.as_str(), "panelbmat" | "ac_cwframebuildmat") => v.int(at - 8)? as f64,
                16 if kind == "part" && matches!(key.as_str(), "bmatpanel" | "bmatpost" | "bmatrail") => v.int(at - 8)? as f64,
                // Plain openings store explicit empty text attributes, unlike
                // a missing frame attribute or a non-empty frame name.
                15 if matches!(key.as_str(), "gs_window_frame" | "gs_window_sash" | "gs_door_frame" | "gs_door_panel") => {
                    let start = v.int(at + 32)?;
                    let size = v.int(at + 36)?;
                    if start < end || size < 2 || start + size > v.0.len() {
                        continue;
                    }
                    f64::from(u8::from(v.short(start)? != 0))
                }
                2..=4 => {
                    let x = v.real(at - 8)?;
                    // Connector positions are signed local coordinates. Discarding
                    // either side loses the centre of a wall-mounted appliance.
                    let signed = code == 2 && (key.starts_with("conposx_") || key.starts_with("conposy_"));
                    let range = if signed { -1e5..1e5 } else { 0.0..1e5 };
                    if !range.contains(&x) {
                        continue;
                    }
                    if key == "gs_list_glassarea" {
                        key = "glass_area_mm2".into();
                        x * 1e6
                    } else if code == 2 {
                        round(x * 1000.)
                    } else {
                        x
                    }
                }
                _ => continue,
            };
            p.fields.insert(key, value);
        }
        Ok(p)
    }
}

#[derive(Default)]
pub(super) struct ObjectDefinitions {
    names: HashSet<String>,
    shapes: HashMap<String, usize>,
    definitions: Vec<Value>,
    pub instances: Vec<Instance>,
    pub proxies: usize,
    pub pens: HashMap<Id, usize>,
}

pub(super) struct Instance {
    cmd: &'static str,
    id: Id,
    item: Value,
    local: BTreeMap<String, Value>,
}

#[derive(Default)]
pub(super) struct Shape {
    pub source: Option<String>,
    pub dims: Value,
    /// Bounds for integer counts that depend on the opening's construction.
    pub counts: BTreeMap<&'static str, Value>,
    /// Derived parameters participate in the revision, not the variant values.
    pub formulas: Vec<(String, &'static str, String)>,
    pub forms: Vec<Value>,
    pub symbols: Vec<Value>,
    /// Whether schedules leave the volume of its panes out.
    pub bare_panes: bool,
}

impl Shape {
    /// Mark the panes made of `glass` where their volume isn't scheduled.
    pub fn finish_panes(&mut self, glass: &str) {
        for form in self.forms.iter_mut().filter(|form| self.bare_panes && form["material"] == glass) {
            form["no_volume"] = json!(true);
        }
    }

    pub fn derive<const N: usize>(&mut self, values: [(&str, &'static str, &str); N]) {
        self.formulas.extend(values.into_iter().map(|(name, kind, formula)| (name.to_owned(), kind, formula.to_owned())));
    }

    pub fn block(&mut self, [x, u]: [&str; 2], [z, w]: [&str; 2], [y, v]: [&str; 2], mat: &str) {
        let mut form = json!({"profile":[[x,y],[u,y],[u,v],[x,v]],"from":z,"to":w});
        if !mat.is_empty() {
            form["material"] = json!(mat);
        }
        self.forms.push(form);
    }
}
impl ObjectDefinitions {
    /// None yet, their names to be others than those the project has.
    pub fn beside(objects: &BTreeMap<String, openarchistudio_core::object::ObjectDefinition>) -> Self {
        Self { names: objects.keys().cloned().collect(), ..Self::default() }
    }

    // One formula graph can serve many sizes. Do not mix geometries just
    // because their measured dimensions happen to be equal.
    pub fn register(&mut self, category: &str, label: &str, shape: Shape, instance: Option<(Id, Value)>) {
        let Shape { source, dims, counts, formulas, forms, symbols, .. } = shape;
        let mut parameters = Vec::new();
        let mut schema = Vec::new();
        if let Some(fields) = dims.as_object() {
            for (key, value) in fields {
                let count = match key.as_str() {
                    "BarsAcross" => Some(("bars_across", "Число стержней по ширине", 2, MAX_BARS)),
                    "BarsAlong" => Some(("bars_along", "Число поперечных стержней", 2, MAX_BARS)),
                    "Segments" => {
                        Some(("segments", "Число сегментов окружности", 3, openarchistudio_core::object::sketch::MAX_CIRCLE_SEGMENTS))
                    }
                    "PaneCount" => Some(("pane_count", "Число полей", 2, MAX_BARS)),
                    "GuardBars" => Some(("guard_bars", "Число прутков в секции", 1, super::objects::MAX_GUARD_BARS)),
                    "ChairsAlongWidth" => Some(("chairs_across", "Число стульев вдоль ширины", 1, super::objects::MAX_ROW_CHAIRS)),
                    "ChairsAlongDepth" => Some(("chairs_along", "Число стульев вдоль глубины", 1, super::objects::MAX_ROW_CHAIRS)),
                    _ => None,
                };
                let count = count.map(|(id, label, min, max)| json!({"id":id,"min":min,"max":max,"labels":{"ru":label}}));
                if let Some(input) = count.as_ref().or_else(|| counts.get(key.as_str())) {
                    parameters.push(json!({"name":key,"kind":"integer","value":value,"input":input}));
                    schema.push((key, "integer"));
                    continue;
                }
                let kind = if value.is_string() {
                    "material"
                } else if key == "Reference Edges" {
                    "integer"
                } else if value.is_boolean() {
                    "yesno"
                } else if key == "RevealAngle" {
                    "angle"
                } else if key.starts_with("Ratio") {
                    "number"
                } else {
                    "length"
                };
                parameters.push(json!({"name":key,"kind":kind,"value":value}));
                schema.push((key, kind));
            }
        }
        // Keep the frame's reference face live when editing the wall
        // thickness or its lining. The side is part of the schema.
        if matches!(category, "door" | "window") {
            let face = if dims.get("Reveal").is_some() {
                Some("Wall Thickness / 2 - Reveal")
            } else if dims.get("BackReveal").is_some() {
                Some("BackReveal + Depth - Wall Thickness / 2")
            } else {
                None
            };
            if let Some(expr) = face {
                parameters.push(json!({"name":"FrameFace","kind":"length","formula":expr}));
            }
        }
        let on_face = instance.as_ref().is_some_and(|(_, p)| p["host"]["face"].is_object());
        let mut structure = vec![json!(source), json!(category), json!(label), json!(schema), json!(forms), json!(symbols)];
        if !counts.is_empty() {
            structure.push(json!(counts));
        }
        if !formulas.is_empty() {
            structure.push(json!(formulas));
            for (name, kind, formula) in formulas {
                parameters.push(json!({"name":name,"kind":kind,"formula":formula}));
            }
        }
        if on_face {
            structure.push(json!("face"));
        }
        let structure = Value::Array(structure);
        let key = structure.to_string();
        let index = *self.shapes.entry(key).or_insert_with(|| {
            let mut name = label.to_owned();
            let mut n = 1;
            while !self.names.insert(name.clone()) {
                n += 1;
                name = format!("{label} ({n})");
            }
            let mut def = json!({"name":name,"category":category,"parameters":parameters,
                "types":{"Standard":&dims},"forms":forms,"symbols":symbols});
            if on_face {
                def["options"] = json!({"work_plane_based":true,"always_vertical":true});
            }
            // A standalone cut has no library part GUID. It still needs an
            // object identity for local sizes. The schema includes the source,
            // host kind and geometry, but never the first placement's sizes.
            let origin = source.as_deref().unwrap_or("shape");
            def["library_id"] = json!(format!("pln.{origin}.{}", openarchistudio_oas::revision(&structure)));
            self.definitions.push(def);
            self.definitions.len() - 1
        });
        let cmd = match category {
            "window" => "window",
            "door" => "door",
            _ => "component",
        };
        if let Some((id, item)) = instance {
            let values = dims.as_object().into_iter().flatten().map(|(k, v)| (k.clone(), v.clone())).collect();
            self.stand(index, values, (cmd, id, item));
        }
    }

    /// One object per translation. The first accepted placement gives it usable defaults,
    /// including the sizes a part's scripts may never read. Keep later differences local.
    pub fn place(
        &mut self,
        part: Option<String>,
        (translation, definition): (usize, &Value),
        values: BTreeMap<String, Value>,
        instance: (&'static str, Id, Value),
    ) {
        self.place_named(part, format!("translation {translation}"), definition, values, instance);
    }

    pub fn place_named(
        &mut self,
        part: Option<String>,
        key: String,
        definition: &Value,
        values: BTreeMap<String, Value>,
        instance: (&'static str, Id, Value),
    ) {
        let label = definition["name"].as_str().unwrap_or("Object");
        let index = *self.shapes.entry(key).or_insert_with(|| {
            let mut name = label.to_owned();
            let mut n = 1;
            while !self.names.insert(name.clone()) {
                n += 1;
                name = format!("{label} · {n}");
            }
            let mut def = definition.clone();
            def["name"] = json!(name);
            let base: BTreeMap<_, _> = definition["parameters"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|input| input["instance"] != true)
                .filter_map(|input| values.get_key_value(input["name"].as_str()?))
                .collect();
            def["types"] = json!({"Standard": base});
            // The values the scripts read without offering them are this project's, so the library's own object is another.
            let part = part.as_deref().unwrap_or("part");
            def["library_id"] = json!(format!("pln.{part}.{}", openarchistudio_oas::revision(&json!([definition, n]))));
            self.definitions.push(def);
            self.definitions.len() - 1
        });
        self.stand(index, values, instance);
    }

    fn stand(&mut self, index: usize, mut values: BTreeMap<String, Value>, (cmd, id, mut item): (&'static str, Id, Value)) {
        let def = &self.definitions[index];
        let base = &def["types"]["Standard"];
        for input in def["parameters"].as_array().into_iter().flatten() {
            let Some(name) = input["name"].as_str() else { continue };
            let default = &input["value"];
            let inherited = base.get(name).unwrap_or(default);
            // An omitted input took its original default, even if the first placement set it.
            let own = values.get(name).unwrap_or(default);
            if own == inherited || (own.is_number() && own.as_f64() == inherited.as_f64()) {
                values.remove(name);
            } else if !values.contains_key(name) {
                values.insert(name.to_owned(), default.clone());
            }
        }
        item["object"] = def["name"].clone();
        item["variant"] = json!("Standard");
        self.instances.push(Instance { cmd, id, item, local: values });
    }

    /// Only definitions retained for placement can require local surface pictures.
    pub(super) fn material_defaults(&self) -> impl Iterator<Item = &str> {
        self.definitions
            .iter()
            .flat_map(|def| def["parameters"].as_array().into_iter().flatten())
            .filter(|input| input["kind"] == "material")
            .filter_map(|input| input["value"].as_str())
    }

    pub fn install(&mut self, session: &mut Session, progress: &Progress, report: &mut Compatibility) -> Result<()> {
        progress.phase(
            openarchistudio_i18n::ui_msg!("Placing library objects"),
            (self.definitions.len() + self.instances.len()) as u64,
            83,
            87,
        );
        for object in self.definitions.drain(..) {
            progress.check()?;
            construct(session, "object", &object).map_err(|e| format!("{}: {e}", object["name"]))?;
            progress.step(1);
        }
        use openarchistudio_core::model::Element;
        let mut by_host = HashMap::<_, Vec<u64>>::new();
        for (&key, element) in &session.model.elements {
            if let Element::Door(o) | Element::Window(o) = element {
                by_host.entry(o.host).or_default().push(key);
            }
        }
        for Instance { cmd, id, item, local } in self.instances.drain(..) {
            progress.check()?;
            let inserted = construct(session, cmd, &item).and_then(|reply| {
                identify_checked(session, &reply, id, |m, key| {
                    // Restore the saved state before validating the element. A value may be
                    // locked for edits in the current configuration and still vary by placement.
                    if !local.is_empty() {
                        m.elements.get_mut(key).and_then(Element::params_mut).ok_or("missing object inputs")?.extend(local);
                    }
                    let Some(Element::Door(o) | Element::Window(o)) = m.elements.get(key) else {
                        return m.check_import_element(key);
                    };
                    let siblings = by_host.entry(o.host).or_default();
                    if m.check_import_with_inserts(key, siblings.iter().copied()).is_err() {
                        // Split hosts can have coincident cuts. Keep the station
                        // and recheck all openings together before accepting it.
                        if let Some(Element::Door(o) | Element::Window(o)) = m.elements.get_mut(key) {
                            o.merge_cut = true;
                        }
                        m.check_import_with_inserts(key, siblings.iter().copied())?;
                        report.partial(id, "opening merged with another cut in its host");
                    }
                    siblings.push(key);
                    Ok(())
                })
            });
            if let Err(e) = inserted {
                report.skip(cmd, id, &e);
            }
            progress.step(1);
        }
        Ok(())
    }
}

#[test]
fn reconstructed_components_store_different_settings_on_instances() {
    let mut objects = ObjectDefinitions::default();
    for (id, width, count) in [(1, 600, 2), (2, 900, 3)] {
        let shape =
            Shape { dims: json!({"Width":width,"Height":1000,"PaneCount":count}), source: Some("example".into()), ..Shape::default() };
        objects.register("generic", "Screen", shape, Some((id, json!({}))));
    }
    assert_eq!(objects.definitions.len(), 1);
    assert_eq!(objects.definitions[0]["types"].as_object().unwrap().len(), 1);
    assert_eq!(objects.instances[0].item, objects.instances[1].item);
    assert!(objects.instances[0].local.is_empty());
    assert_eq!(json!(objects.instances[1].local), json!({"Width":900,"PaneCount":3}));
}

#[test]
fn reconstructed_components_without_a_part_keep_their_own_depth() {
    let mut objects = ObjectDefinitions::default();
    for (id, x, depth) in [(0x1e0f6f952e194e9db690000000000101, 0, 100), (0x1e0f6f952e194e9db690000000000102, 2000, 175)] {
        let shape = Shape {
            dims: json!({"Width":600,"Height":800,"Depth":depth}),
            forms: vec![json!({"profile":[[0,0],["Width",0],["Width","Depth"],[0,"Depth"]],"from":0,"to":"Height"})],
            ..Default::default()
        };
        objects.register("generic", "Plinth", shape, Some((id, json!({"at":[x,0]}))));
    }
    assert_eq!(objects.definitions.len(), 1);
    let mut session = Session::new();
    let mut report = Compatibility::default();
    objects.install(&mut session, &Progress::new(), &mut report).unwrap();
    assert!(report.skipped.is_empty(), "{:?}", report.skipped);
    let ids = session.model.rare("component");
    assert_eq!(ids.len(), 2);
    let local = |i| session.model.elements.get(i).unwrap().params().unwrap().get("Depth").and_then(Value::as_f64);
    assert_eq!([local(ids[0]), local(ids[1])], [None, Some(175.)]);
    // As in read(), assign library identities once all objects are installed.
    session.model_mut().resolve();
    super::sync_attributes(session.model_mut());
    session.model.check().unwrap();
}
