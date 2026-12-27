//! Project parameter tables and reuse of native objects and variants.
use super::*;

pub(super) use openarchistudio_core::object::lattice::MAX_BARS;

#[derive(Default)]
pub(super) struct Params {
    fields: HashMap<String, f64>,
    pub panels: Vec<[f64; 4]>,
}

impl Params {
    pub fn get(&self, key: &str) -> f64 {
        self.fields.get(key).copied().unwrap_or_default()
    }
    pub fn has(&self, key: &str) -> bool {
        self.fields.contains_key(key)
    }
    pub fn first(&self, keys: &[&str], default: f64) -> f64 {
        keys.iter().map(|k| self.get(k)).find(|x| *x > 0.).unwrap_or(default)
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
        Self::record(db, part)?.0.get(57..)
    }
    pub fn load(db: &Records, part: Id, kind: &str) -> Result<Self> {
        let mut p = Self::default();
        let Some(v) = Self::record(db, part) else { return Ok(p) };
        let count = v.int(57)?;
        require(count <= 8192 && 73 + 72 * count <= v.0.len(), "parameter table")?;
        let end = 73 + 72 * count;
        for i in 0..count {
            let at = 97 + i * 72;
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
                let start = 57 + v.int(at + 32)?;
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
                // Plain openings store explicit empty text attributes, unlike
                // a missing frame attribute or a non-empty frame name.
                15 if matches!(key.as_str(), "gs_window_frame" | "gs_window_sash" | "gs_door_frame" | "gs_door_panel") => {
                    let start = 57 + v.int(at + 32)?;
                    let size = v.int(at + 36)?;
                    if start < end || size < 2 || start + size > v.0.len() {
                        continue;
                    }
                    f64::from(u8::from(v.short(start)? != 0))
                }
                2..=4 => {
                    let x = v.real(at - 8)?;
                    if !(0.0..1e5).contains(&x) {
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
    pub instances: Vec<(&'static str, Id, Value)>,
    pub proxies: usize,
    pub pens: HashMap<Id, usize>,
}

#[derive(Default)]
pub(super) struct Shape {
    pub source: Option<String>,
    pub dims: Value,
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
        let Shape { source, dims, formulas, forms, symbols, .. } = shape;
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
                    _ => None,
                };
                if let Some((id, label, min, max)) = count {
                    parameters.push(json!({"name":key,"kind":"integer","value":value,
                        "input":{"id":id,"min":min,"max":max,"labels":{"ru":label}}}));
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
            let mut def = json!({"name":name,"category":category,"parameters":parameters,"types":{},"forms":forms,"symbols":symbols});
            if on_face {
                def["options"] = json!({"work_plane_based":true,"always_vertical":true});
            }
            if let Some(guid) = source {
                // Keep the reconstructed object separate from an editable source.
                // Two unrelated parts with the same shape must never be merged.
                def["library_id"] = json!(format!("pln.{guid}.{}", openarchistudio_oas::revision(&structure)));
            }
            self.definitions.push(def);
            self.definitions.len() - 1
        });
        let cmd = match category {
            "window" => "window",
            "door" => "door",
            _ => "component",
        };
        let size = ["Width", "Depth", "Height"]
            .into_iter()
            .filter(|&k| k != "Depth" || cmd == "component")
            .map(|k| dims[k].as_f64().unwrap_or_default().to_string())
            .collect::<Vec<_>>()
            .join(" x ");
        let size =
            if let (Some(d), Some(l)) = (dims["Diameter"].as_f64(), dims["Length"].as_f64()) { format!("Ø{d} x {l}") } else { size };
        self.stand(index, &size, dims, instance.map(|(id, item)| (cmd, id, item)));
    }

    /// Give definition `index` a variant of `values` named for its `size`, and place it.
    fn stand(&mut self, index: usize, size: &str, values: Value, instance: Option<(&'static str, Id, Value)>) {
        let def = &mut self.definitions[index];
        let mut name = size.to_owned();
        let mut n = 1;
        while !def["types"][&name].is_null() && def["types"][&name] != values {
            n += 1;
            name = format!("{size} ({n})");
        }
        def["types"][&name] = values;
        if let Some((cmd, id, mut item)) = instance {
            item["object"] = def["name"].clone();
            item["variant"] = json!(name);
            self.instances.push((cmd, id, item));
        }
    }

    /// Place a part as its library's own `definition` with `values`, under the name it has there.
    pub fn place(
        &mut self,
        part: Option<String>,
        (translation, definition): (usize, &Value),
        values: BTreeMap<String, Value>,
        size: &[f64],
        instance: (&'static str, Id, Value),
    ) {
        let label = definition["name"].as_str().unwrap_or("Object");
        let key = format!("translation {translation}");
        let values = json!(values);
        let full = |def: &Value| {
            let types = def["types"].as_object();
            types.is_some_and(|types| types.len() >= openarchistudio_core::object::MAX_TYPES && !types.values().any(|own| *own == values))
        };
        let known = self.shapes.get(&key).copied().filter(|&index| !full(&self.definitions[index]));
        let index = known.unwrap_or_else(|| {
            let mut name = label.to_owned();
            let mut n = 1;
            while !self.names.insert(name.clone()) {
                n += 1;
                name = format!("{label} · {n}");
            }
            let mut def = definition.clone();
            def["name"] = json!(name);
            // The values the scripts read without offering them are this project's, so the library's own object is another.
            let part = part.as_deref().unwrap_or("part");
            def["library_id"] = json!(format!("pln.{part}.{}", openarchistudio_oas::revision(&json!([definition, n]))));
            self.definitions.push(def);
            self.shapes.insert(key, self.definitions.len() - 1);
            self.definitions.len() - 1
        });
        let size = size.iter().map(f64::to_string).collect::<Vec<_>>().join(" x ");
        self.stand(index, &size, values, Some(instance));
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
            49,
            62,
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
        for (cmd, id, item) in self.instances.drain(..) {
            progress.check()?;
            let inserted = construct(session, cmd, &item).and_then(|reply| {
                identify_checked(session, &reply, id, |m, key| {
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
