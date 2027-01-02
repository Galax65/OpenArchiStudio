//! Placed library parts as native objects: what the library reader translated each part into, with the values of every placement.
//! A placement takes the translation only when it covers the ground the project remembers for it.
use super::*;
use openarchistudio_core::geom::P2;
use openarchistudio_core::model_options::Book;
use openarchistudio_core::object::{DEFAULT_WALL, Kind, Mark, ObjectDefinition, Val};

/// How far an edge of a translation may stand from the project's, in millimetres.
const SLACK: f64 = 2.;

/// One translation of a part.
struct Part {
    definition: Value,
    object: ObjectDefinition,
    /// Working views are fixed during import. The project keeps the live
    /// bindings, never these resolved values in the variant or placement.
    seeds: BTreeMap<String, Val>,
    /// Its inputs that name an attribute of the project: a surface, a line type or a fill.
    named: Vec<(String, Kind)>,
    /// What its plan and its body cover in their own axes, by the values they are worked out from.
    covers: HashMap<String, Result<[Option<[f64; 4]>; 2]>>,
}

/// A placement of one: its definition, its values and the part's own size.
pub(super) struct Placement {
    pub definition: usize,
    pub values: BTreeMap<String, Value>,
}

/// Where a placement stands, in millimetres and degrees.
pub(super) struct Stand {
    pub at: [f64; 2],
    pub angle: f64,
    pub mirrored: bool,
    /// Its own width, depth and height.
    pub size: [f64; 3],
    /// The project's own left, right, bottom and top of it.
    pub bounds: Option<[f64; 4]>,
}

/// What the attributes of the project are called here, by their numbers.
pub(super) struct Attributes<'a> {
    pub surfaces: &'a HashMap<usize, String>,
    pub lines: &'a HashMap<usize, String>,
    pub fills: &'a HashMap<usize, String>,
}

impl Attributes<'_> {
    fn name(&self, kind: Kind, index: usize) -> Option<&str> {
        let names = match kind {
            Kind::Material => self.surfaces,
            Kind::LineStyle => self.lines,
            Kind::FillPattern => self.fills,
            _ => return None,
        };
        names.get(&index).map(String::as_str)
    }
}

#[derive(Default)]
pub(super) struct LibraryObjects {
    parts: Vec<Part>,
    placed: HashMap<Id, (usize, BTreeMap<String, Value>)>,
}

/// The finish of the bodies the scripts give none.
const FINISH: &str = "Finish";
/// The sizes each part has, read by its scripts or not: schedules list them.
const SIZES: [&str; 3] = ["Width", "Depth", "Height"];
/// Those of a door or a window.
const HOLE: [&str; 3] = [openarchistudio_core::object::WIDTH, openarchistudio_core::object::HEIGHT, openarchistudio_core::object::SILL];
/// Whether a hole with nothing in it is scheduled by the faces it leaves in its wall.
const MEASURED: &str = "Measure Reveals";

impl Part {
    /// Whether it only cuts its wall.
    fn hollow(&self) -> bool {
        self.object.forms.iter().all(|form| form.void)
    }

    fn new(mut definition: Value, coated: bool) -> Result<Self> {
        if let Some(fields) = definition.as_object_mut() {
            fields.insert("types".into(), json!({}));
            // Each placement says which of the project's own it has.
            fields.remove("fill_patterns");
        }
        for input in definition["parameters"].as_array_mut().into_iter().flatten() {
            if input["kind"] == "fillpattern" || input["kind"] == "linestyle" {
                input["value"] = json!("");
            }
        }
        let bare = |form: &Value| form["material"].as_str().is_none_or(str::is_empty);
        // One surface for the whole object covers what the scripts leave without any.
        if coated && definition["forms"].as_array().is_some_and(|forms| forms.iter().any(bare)) {
            for form in definition["forms"].as_array_mut().into_iter().flatten().filter(|form| bare(form)) {
                form["material"] = json!(FINISH);
            }
            if let Some(inputs) = definition["parameters"].as_array_mut() {
                inputs.push(json!({"name":FINISH,"kind":"material","value":""}));
            }
        }
        let hosted = matches!(definition["category"].as_str(), Some("door" | "window"));
        let sizes = match definition["category"].as_str() {
            Some("door") => &HOLE[..2],
            Some("window") => &HOLE,
            _ => &SIZES,
        };
        if let Some(inputs) = definition["parameters"].as_array_mut() {
            for &name in sizes {
                if inputs.len() < openarchistudio_core::object::MAX_PARAMETERS && !inputs.iter().any(|input| input["name"] == name) {
                    // A nominal length absent from the component script is
                    // useful in a schedule, but editing it cannot move a face.
                    // A hosted opening still uses these sizes to cut its wall.
                    let mut field = json!({"name":name,"kind":"length","value":0});
                    if !hosted {
                        field["input"] = json!({"id":name,"locked":1});
                    }
                    inputs.push(field);
                }
            }
        }
        let mut fields = definition.clone();
        if let Some(fields) = fields.as_object_mut() {
            fields.remove("name");
            fields.insert("types".into(), json!({ "Standard": {} }));
        }
        let object: ObjectDefinition = serde_json::from_value(fields).map_err(|e| e.to_string())?;
        object.check(&|_| true)?;
        let named = object.parameters.iter().filter(|p| p.kind.entry().is_some()).map(|p| (p.name.clone(), p.kind)).collect();
        Ok(Self { definition, object, seeds: BTreeMap::new(), named, covers: HashMap::new() })
    }

    /// What its plan and its body cover with `values`.
    fn cover(&mut self, values: &BTreeMap<String, Value>) -> Result<[Option<[f64; 4]>; 2]> {
        let key = json!(values).to_string();
        if let Some(known) = self.covers.get(&key) {
            return known.clone();
        }
        let object = &self.object;
        let found = object.values_seeded("Standard", values, DEFAULT_WALL, &self.seeds).and_then(|values| {
            let marks = object.marks(&values)?;
            let body = object.pieces(&values)?;
            let drawn = marks.iter().flat_map(|mark| match mark {
                Mark::Dot { centre, radius } => openarchistudio_core::object::disc(*centre, *radius),
                other => other.points(),
            });
            let built = body.iter().flat_map(|piece| piece.tris.iter().flatten()).map(|p| P2(p[0], p[1]));
            Ok([around(drawn), around(built)])
        });
        self.covers.insert(key, found.clone());
        found
    }
}

/// The rectangle round `points`.
fn around(points: impl Iterator<Item = P2>) -> Option<[f64; 4]> {
    points.fold(None, |found: Option<[f64; 4]>, P2(x, y)| {
        let [l, r, b, t] = found.unwrap_or([x, x, y, y]);
        Some([l.min(x), r.max(x), b.min(y), t.max(y)])
    })
}

impl Stand {
    /// Whether what covers `own` in the object's axes covers here what the project says.
    fn fits(&self, [l, r, b, t]: [f64; 4]) -> bool {
        let Some(bounds) = self.bounds else { return true };
        let (sin, cos) = self.angle.to_radians().sin_cos();
        let place = |P2(x, y): P2| {
            let y = if self.mirrored { -y } else { y };
            P2(self.at[0] + x * cos - y * sin, self.at[1] + x * sin + y * cos)
        };
        around([P2(l, b), P2(r, b), P2(r, t), P2(l, t)].into_iter().map(place))
            .is_some_and(|here| here.iter().zip(bounds).all(|(a, b)| (a - b).abs() < SLACK))
    }
}

/// Reserve the same extra attributes and dimensions as a normal placement.
/// Optional textures and shared programs must still make a valid object.
pub(super) fn accepts_definition(definition: &Value, coated: bool) -> bool {
    let spare = SIZES.len() + usize::from(coated);
    definition["parameters"].as_array().is_some_and(|p| p.len() + spare <= openarchistudio_core::object::MAX_PARAMETERS)
        && Part::new(definition.clone(), coated).is_ok()
}

impl LibraryObjects {
    /// The whole translations. `coat` says which surface a placement has all over, if any.
    pub fn add(&mut self, (mut row, placed): openarchistudio_core::engine::PlacedPart, coat: impl Fn(Id) -> Option<usize>, options: &Book) {
        if row["whole"] != true || row["definition"].is_null() {
            return;
        }
        let coated = placed.keys().any(|&id| coat(id).is_some());
        if let Ok(mut part) = Part::new(row["definition"].take(), coated) {
            part.seeds = options.view_seeds(&part.object);
            let index = self.parts.len();
            self.parts.push(part);
            self.placed.extend(placed.into_iter().map(|(id, values)| (id, (index, values))));
        }
    }

    #[cfg(test)]
    pub fn new(found: openarchistudio_core::engine::PlacedParts, coat: impl Fn(Id) -> Option<usize>, options: &Book) -> Self {
        let mut all = Self::default();
        for row in found.into_values().flatten() {
            all.add(row, &coat, options);
        }
        all
    }

    /// Placement `id` of a part, whose attributes are numbers of the project's, where it is what the project has there.
    pub fn take(&mut self, id: Id, stand: &Stand, coat: Option<usize>, attributes: &Attributes) -> Option<Placement> {
        let (part, taken) = self.values(id, SIZES.into_iter().zip(stand.size), coat, attributes)?;
        let covers = part.cover(&taken.values).ok()?;
        covers.into_iter().flatten().any(|own| stand.fits(own)).then_some(taken)
    }

    /// The part of door or window `id`, `size` being its width, height and sill, in a wall `thickness` thick. A hole with nothing
    /// in it is scheduled by its reveals when `measured`.
    pub fn take_opening(&mut self, id: Id, size: [f64; 3], thickness: f64, measured: bool, attributes: &Attributes) -> Option<Placement> {
        let (part, mut taken) = self.values(id, HOLE.into_iter().zip(size), None, attributes)?;
        if part.hollow() {
            if !part.object.parameters.iter().any(|p| p.name == MEASURED) {
                let input = json!({"name":MEASURED,"kind":"yesno","value":false});
                part.object.parameters.push(serde_json::from_value(input.clone()).ok()?);
                part.definition["parameters"].as_array_mut()?.push(input);
            }
            taken.values.insert(MEASURED.into(), json!(measured));
        }
        let values = part.object.values_seeded("Standard", &taken.values, thickness, &part.seeds).ok()?;
        (part.object.pieces(&values).is_ok() && part.object.marks(&values).is_ok()).then_some(taken)
    }

    /// Placement `id`'s own values, its part's `sizes` among them.
    fn values(
        &mut self,
        id: Id,
        sizes: impl Iterator<Item = (&'static str, f64)>,
        coat: Option<usize>,
        attributes: &Attributes,
    ) -> Option<(&mut Part, Placement)> {
        let (definition, mut values) = self.placed.remove(&id)?;
        let part = self.parts.get_mut(definition)?;
        for (name, kind) in &part.named {
            let own = values.get(name).and_then(Value::as_u64).and_then(|index| usize::try_from(index).ok());
            let index = coat.filter(|_| *kind == Kind::Material).or(own);
            if index.is_none() && *kind == Kind::Material && name.starts_with("Tile_") && !values.contains_key(name) {
                // A local surface already has a native material as its default.
                continue;
            }
            values.insert(name.clone(), json!(index.and_then(|index| attributes.name(*kind, index)).unwrap_or_default()));
        }
        // Independently rounding a dimension and an input at its exact
        // limit can put a valid placement outside the translated range.
        let linked = part.object.parameters.iter().any(|p| p.input.as_ref().is_some_and(|input| input.dynamic_range()));
        let precision = |x| if linked { x } else { round(x) };
        for value in values.values_mut() {
            if let Some(x) = value.as_f64().filter(|_| value.is_f64()) {
                *value = json!(precision(x));
            }
        }
        for (name, own) in sizes {
            // One the part works out of itself is that already.
            if part.object.parameters.iter().any(|p| p.name == name && p.formula.is_none()) {
                values.entry(name.to_owned()).or_insert(json!(precision(own)));
            }
        }
        Some((part, Placement { definition, values }))
    }

    pub fn definition(&self, index: usize) -> &Value {
        self.parts.get(index).map_or(&Value::Null, |part| &part.definition)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A table the reader made: its plan an outline, its body a slab, their size and finish inputs.
    fn table(whole: bool) -> Value {
        let ring = json!([[0, 0], ["Width", 0], ["Width", "Depth"], [0, "Depth"]]);
        json!({"whole":whole,"definition":{"name":"Table","library_id":"gsm.table","category":"generic","types":{"Standard":{}},
            "parameters":[{"name":"Width","value":1000},{"name":"Depth","value":500},{"name":"Input_top","kind":"material","value":""}],
            "forms":[{"profile":ring,"from":700,"to":740,"material":"Input_top"},{"profile":ring,"from":0,"to":10}],
            "symbols":[{"fill":{"rings":[ring]},"mask":true}]}})
    }

    /// The project's surfaces alone.
    fn finishes(surfaces: &HashMap<usize, String>) -> Attributes<'_> {
        static NONE: std::sync::LazyLock<HashMap<usize, String>> = std::sync::LazyLock::new(HashMap::new);
        Attributes { surfaces, lines: &NONE, fills: &NONE }
    }

    #[test]
    fn a_placement_has_the_line_types_and_the_fills_of_the_project() {
        let ring = json!([[0, 0], [100, 0], [100, 100], [0, 100]]);
        let row = json!({"whole":true,"definition":{"name":"Hatched","library_id":"gsm.hatched","category":"generic","types":{"Standard":{}},
            "parameters":[{"name":"Input_edge","kind":"linestyle","value":""},{"name":"Input_hatch","kind":"fillpattern","value":"Solid fill"}],
            "fill_patterns":{"Solid fill":{"target":"drafting"}},
            "symbols":[{"line":[[0,0],[100,0]],"style":"Input_edge"},{"fill":{"rings":[ring],"pattern":"Input_hatch","ground":0}}]}});
        let placed = BTreeMap::from([(1, BTreeMap::from([("Input_edge".to_owned(), json!(3)), ("Input_hatch".to_owned(), json!(5))]))]);
        let mut objects =
            LibraryObjects::new(BTreeMap::from([(("guid".into(), "revision".into()), vec![(row, placed)])]), |_| Some(5), &Book::default());
        let [surfaces, lines, fills] =
            [(5, "Oak"), (3, "Dashed"), (5, "Brick")].map(|(index, name)| HashMap::from([(index, name.to_owned())]));
        let attributes = Attributes { surfaces: &surfaces, lines: &lines, fills: &fills };
        let free = Stand { at: [0.; 2], angle: 0., mirrored: false, size: [100., 100., 0.], bounds: None };
        // One surface for the whole object is no fill for it.
        let taken = objects.take(1, &free, Some(5), &attributes).unwrap();
        assert_eq!([&taken.values["Input_edge"], &taken.values["Input_hatch"]], ["Dashed", "Brick"]);
        let definition = objects.definition(taken.definition);
        assert_eq!((&definition["fill_patterns"], &definition["parameters"][1]["value"]), (&json!(null), &json!("")));
    }

    fn found(whole: bool) -> openarchistudio_core::engine::PlacedParts {
        let values = |width: f64| {
            BTreeMap::from([("Width".to_owned(), json!(width + 4e-10)), ("Depth".into(), json!(500.)), ("Input_top".into(), json!(7))])
        };
        BTreeMap::from([(
            ("guid".into(), "revision".into()),
            vec![(table(whole), BTreeMap::from([(1, values(1200.)), (2, values(800.))]))],
        )])
    }

    #[test]
    fn part_picture_defaults_survive_placement_and_the_whole_object_surface_still_wins() {
        let mut rows = found(true);
        let (row, placed) = &mut rows.values_mut().next().unwrap()[0];
        row["definition"]["parameters"][2]["value"] = json!("Foreign surface");
        row["definition"]["parameters"].as_array_mut().unwrap().push(json!({"name":"Tile_1_1","kind":"material","value":"Weave"}));
        row["definition"]["forms"][1]["material"] = json!("Tile_1_1");
        for values in placed.values_mut() {
            values.remove("Input_top");
        }
        let mut objects = LibraryObjects::new(rows, |id| (id == 2).then_some(9), &Book::default());
        let surfaces = HashMap::from([(9, "Steel".to_string())]);
        let stand = Stand { at: [0.; 2], angle: 0., mirrored: false, size: [1200., 500., 740.], bounds: None };
        let first = objects.take(1, &stand, None, &finishes(&surfaces)).unwrap();
        assert_eq!(first.values["Input_top"], "");
        assert!(!first.values.contains_key("Tile_1_1"));
        let second = objects.take(2, &stand, Some(9), &finishes(&surfaces)).unwrap();
        assert_eq!(second.values["Input_top"], "Steel");
        assert_eq!(second.values["Tile_1_1"], "Steel");
    }

    #[test]
    fn a_placement_takes_the_translation_that_covers_its_own_ground() {
        let surfaces = HashMap::from([(7, "Oak".to_owned()), (9, "Steel".to_owned())]);
        let size = [1200.0000000004, 500., 740.];
        let stand = |bounds| Stand { at: [100., 200.], angle: 180., mirrored: true, size, bounds: Some(bounds) };
        // Reflected about its own x axis and turned half round, it runs back from its origin.
        let mut objects = LibraryObjects::new(found(true), |_| None, &Book::default());
        let taken = objects.take(1, &stand([-1100., 100., 200., 700.]), None, &finishes(&surfaces)).unwrap();
        assert_eq!(taken.values["Input_top"], "Oak");
        // Its scripts never ask how high it is, and a schedule does.
        assert_eq!(SIZES.map(|name| taken.values[name].as_f64()), [Some(1200.), Some(500.), Some(740.)]);
        let definition = objects.definition(taken.definition);
        assert_eq!(definition["name"], "Table");
        assert_eq!(definition["parameters"].as_array().unwrap().iter().filter(|input| input["name"] == "Height").count(), 1);
        let object = &objects.parts[taken.definition].object;
        let states = object.input_states("Standard", &taken.values);
        assert!(states["Height"].locked);
        let change = |name: &str| object.check_input_edits("Standard", &taken.values, [(&name.to_owned(), &json!(850.))]);
        assert!(change("Height").is_err());
        assert!(change("Width").is_ok());
        // A translation whose actual footprint disagrees cannot stand here.
        assert!(objects.take(2, &stand([-1100., 100., 200., 700.]), None, &finishes(&surfaces)).is_none());
        // What the project says nothing of is taken as it is.
        let mut objects = LibraryObjects::new(found(true), |_| None, &Book::default());
        assert!(objects.take(2, &Stand { bounds: None, ..stand([0.; 4]) }, None, &finishes(&surfaces)).is_some());
        // Half a script is no translation.
        assert!(
            LibraryObjects::new(found(false), |_| None, &Book::default())
                .take(1, &stand([-1100., 100., 200., 700.]), None, &finishes(&surfaces))
                .is_none()
        );
    }

    #[test]
    fn an_opening_takes_the_translation_that_can_be_built_in_its_wall() {
        let part = |category: &str, forms: Value| {
            json!({"whole":true,"definition":{"name":"Hatch","library_id":"gsm.hatch","category":category,"types":{"Standard":{}},
                "parameters":[{"name":"Width","value":900}],"locals":[{"name":"Face","formula":"Wall Thickness / 2 - 20"}],"forms":forms}})
        };
        let take = |row: Value, measured: bool| {
            let placed = BTreeMap::from([(1, BTreeMap::from([("Width".to_owned(), json!(1200.0000001))]))]);
            let found = BTreeMap::from([(("guid".into(), "revision".into()), vec![(row, placed)])]);
            let mut objects = LibraryObjects::new(found, |_| None, &Book::default());
            let taken = objects.take_opening(1, [1200., 2100., 850.], 300., measured, &finishes(&HashMap::new()));
            taken.map(|taken| (taken.values, objects.parts[0].definition["parameters"].as_array().unwrap().len()))
        };
        let ring = json!([["-Width / 2", 0], ["Width / 2", 0], ["Width / 2", 2100], ["-Width / 2", 2100]]);
        let leaf = json!([{"plane":"xz","profile":ring,"from":"Face - 40","to":"Face"}]);
        // A window tells how high it stands too.
        let (window, inputs) = take(part("window", leaf.clone()), false).unwrap();
        assert_eq!(json!(window), json!({"Width":1200.,"Height":2100.,"Sill Height":850.}));
        assert_eq!(inputs, 3);
        assert_eq!(json!(take(part("door", leaf), true).unwrap().0), json!({"Width":1200.,"Height":2100.}));
        // Only a hole: whether its reveals are scheduled goes with it.
        let hole = json!([{"plane":"xz","profile":ring,"from":"-Wall Thickness / 2 - 1","to":"Wall Thickness / 2 + 1","void":true}]);
        let (door, inputs) = take(part("door", hole), true).unwrap();
        assert_eq!((&door["Measure Reveals"], inputs), (&json!(true), 3));
        // What can't be built in this wall is no translation.
        let thin = json!([{"plane":"xz","profile":ring,"from":"Face","to":"130"}]);
        assert!(take(part("door", thin), false).is_none());
    }

    #[test]
    #[cfg(feature = "archicad")]
    fn opposite_reveals_share_a_diameter_without_crossing_surfaces_or_plans() {
        use openarchistudio_objects::join_reveals;
        let row = |id: u128, width: f64, paint: &str, finish: usize, face: &str| {
            let ring = json!([["-Width / 2", 0], ["Width / 2", 0], ["Width / 2", "Height"], ["-Width / 2", "Height"]]);
            let row = json!({"whole":true,"definition":{"name":"Round sash","category":"window","library_id":"gsm.sash",
                "library_source":{"name":"Sash.gsm","guid":"sash","revision":"current","status":"converted"},
                "types":{"Standard":{}},"parameters":[{"name":"Width","kind":"length","value":width},
                    {"name":"Height","kind":"length","formula":"Width"},
                    {"name":paint,"kind":"material","value":"","input":{"id":paint,"hidden":"1"}}],
                "locals":[{"name":"Face","formula":face},{"name":"Value_1","formula":"Face - 25"}],
                "forms":[{"plane":"xz","profile":ring,"from":"-Wall Thickness / 2 - 1","to":"Wall Thickness / 2 + 1","void":true,"cuts":"host"},
                    {"plane":"xz","profile":ring,"from":"Value_1","to":"Face","material":paint}],
                "plan_forms":0,"symbols":[{"line":[[0,"Value_1"],["Width","Value_1"]]}]}});
            let values = BTreeMap::from([("Width".to_owned(), json!(width)), (paint.to_owned(), json!(finish))]);
            (row, BTreeMap::from([(id, values)]))
        };
        let mut pair = [row(1, 800., "Inner", 4, "50 - Wall Thickness / 2"), row(2, 650., "Outer", 6, "Wall Thickness / 2 - 25")];
        let side = |id| Some(id == 1);
        assert!(join_reveals(&pair, |_| None).is_none());
        assert!(join_reveals(&pair, |_| Some(true)).is_none());
        let joined = join_reveals(&pair, side).unwrap();
        let def = &joined.0["definition"];
        assert!(accepts_definition(def, false));
        let found = BTreeMap::from([(("sash".into(), "current".into()), vec![joined])]);
        let mut objects = LibraryObjects::new(found, |_| None, &Book::default());
        let surfaces = HashMap::from([(4, "Oak".into()), (6, "Steel".into())]);
        for (id, width, finish, y) in [(1, 800., "Oak", -75.), (2, 650., "Steel", 50.)] {
            let taken = objects.take_opening(id, [width, width, 700.], 200., false, &finishes(&surfaces)).unwrap();
            assert_eq!(taken.definition, 0);
            let object = &objects.parts[0].object;
            let mut fields = taken.values;
            for diameter in [width, width + 60.] {
                fields.insert("Width".into(), json!(diameter));
                let values = object.values_seeded("Standard", &fields, 200., &BTreeMap::new()).unwrap();
                let pieces = object.pieces(&values).unwrap();
                assert_eq!(pieces.len(), 1);
                assert_eq!(pieces[0].material, finish);
                let marks = object.marks(&values).unwrap();
                assert_eq!(marks.len(), 1);
                assert_eq!(marks[0].points(), [P2(0., y), P2(diameter, y)]);
            }
        }
        pair[0].0["definition"]["parameters"][2]["input"]["hidden"] = json!("0");
        assert!(join_reveals(&pair, side).is_none());
        pair[0].0["definition"]["parameters"][2]["input"]["hidden"] = json!("1");
        pair[0].0["definition"]["library_source"]["revision"] = json!("other");
        assert!(join_reveals(&pair, side).is_none());
    }

    #[test]
    fn library_globals_control_placement_acceptance_and_survive_project_and_object_roundtrips() {
        use openarchistudio_core::ids::Guid;
        use openarchistudio_core::model::Element;
        use openarchistudio_core::model_options::{Combination, Field, Library};

        let mut session = Session::new();
        let [on, off] = [41, 42].map(|n| Guid::seeded(10, n));
        for (key, active) in [(on, true), (off, false)] {
            let switch = Field { name: "Display".into(), kind: "yesno".into(), values: vec![json!(active)], ..Default::default() };
            let library = Library { name: "Furniture".into(), guid: "furniture".into(), fields: vec![switch], ..Default::default() };
            session
                .model_mut()
                .model_options
                .sets
                .insert(key, Combination { name: active.to_string(), libraries: vec![library], ..Default::default() });
        }
        session.model_mut().model_options.model = Some(on);
        session.model_mut().model_options.plan = Some(off);
        let id = Guid::seeded(10, 43).as_u128();
        let source = Guid::seeded(10, 44).to_string();
        let row = json!({"whole":true,"definition":{"name":"Screen","category":"generic",
            "parameters":[{"name":"ShowPanel","kind":"number","formula":"0"},{"name":"HasPanel","kind":"number","formula":"0"}],
            "view_bindings":{
                "ShowPanel":{"library":"furniture","revision":"r1","field":"display","kind":"yesno","plan":false},
                "HasPanel":{"library":"furniture","revision":"r1","field":"display","kind":"yesno","plan":false,"availability":true}
            },
            "forms":[{"profile":[[0,0],[420,0],[420,40],[0,40]],"from":0,"to":860,"visible":"if(HasPanel,ShowPanel,1)"}]}});
        let found = BTreeMap::from([((source.clone(), "revision".into()), vec![(row, BTreeMap::from([(id, BTreeMap::new())]))])]);
        let mut library = LibraryObjects::new(found, |_| None, &session.model.model_options);
        let stand = Stand { at: [100., 200.], angle: 0., mirrored: false, size: [420., 40., 860.], bounds: Some([100., 520., 200., 240.]) };
        let placed = library.take(id, &stand, None, &finishes(&HashMap::new())).unwrap();
        assert!(!placed.values.contains_key("ShowPanel"));
        let mut definitions = ObjectDefinitions::default();
        let item = json!({"at":stand.at, "level":session.model.guid(100000)});
        definitions.place(Some(source), (placed.definition, library.definition(placed.definition)), placed.values, ("component", id, item));
        let mut report = Compatibility::default();
        definitions.install(&mut session, &Progress::new(), &mut report).unwrap();
        assert!(report.skipped.is_empty(), "{:?}", report.skipped);
        session.model_mut().resolve();
        sync_attributes(session.model_mut());
        let (reopened, _) = Model::read(&session.model.to_json().unwrap()).unwrap();
        assert_eq!(reopened.model_options, session.model.model_options);
        let count = |model: &Model| {
            let Some(Element::Component(c)) = model.elements.get(native_guid(id)) else { panic!("missing screen") };
            assert!(!c.params.contains_key("ShowPanel"));
            model.component_local_pieces(c).len()
        };
        assert_eq!(count(&reopened), 1);
        assert_eq!(count(&reopened.with_model_options(Some(off))), 0);
        assert_eq!(count(&reopened.with_model_options(Some(on))), 1);
        let mut book = reopened.model_options.clone();
        book.model = Some(off);
        session.execute("model_options", &json!({"catalogue":book})).unwrap();
        assert_eq!(count(&session.model), 0);
        session.execute("undo", &json!({})).unwrap();
        assert_eq!(count(&session.model), 1);
        session.execute("redo", &json!({})).unwrap();
        assert_eq!(count(&session.model), 0);
        let (again, _) = Model::read(&session.model.to_json().unwrap()).unwrap();
        assert_eq!(count(&again), 0);
        book.sets.get_mut(&off).unwrap().libraries[0].revision = "r2".into();
        session.execute("model_options", &json!({"catalogue":book})).unwrap();
        assert_eq!(count(&session.model), 1);
        book.sets.get_mut(&off).unwrap().libraries.clear();
        session.execute("model_options", &json!({"catalogue":book})).unwrap();
        assert_eq!(count(&session.model), 1);
        let definition = &reopened.objects["Screen"];
        let mut data = serde_json::to_value(definition).unwrap();
        data["name"] = json!("Screen");
        let oas = openarchistudio_oas::encode(data).unwrap();
        let mut other = Session::new();
        other.execute("object", &json!({"definition":oas})).unwrap();
        assert_eq!(other.model.objects["Screen"].view_bindings, definition.view_bindings);
        let mut bulk = Session::new();
        bulk.execute("object_load", &json!({"objects":[oas]})).unwrap();
        assert_eq!(bulk.model.objects["Screen"].view_bindings, definition.view_bindings);
        bulk.execute("undo", &json!({})).unwrap();
        assert!(!bulk.model.objects.contains_key("Screen"));
        bulk.execute("redo", &json!({})).unwrap();
        assert_eq!(bulk.model.objects["Screen"].view_bindings, definition.view_bindings);
    }

    #[test]
    fn translated_windows_share_one_variant_and_edit_their_own_size_and_divisions() {
        use openarchistudio_core::ids::Guid;

        let row = json!({"whole":true,"definition":{"name":"Rail window","category":"window","library_id":"gsm.rail",
            "parameters":[{"name":"Width","value":900},{"name":"Height","value":1200},
                {"name":"Divisions","kind":"integer","value":2,"input":{"id":"division_count","min":2,"max":6}},
                {"name":"Rail","value":20,"input":{"id":"rail","locked":1}}],
            "forms":[{"profile":[["-Width / 2",-10],["Width / 2",-10],["Width / 2",10],["-Width / 2",10]],
                "from":"Height / Divisions","to":"Height / Divisions + Rail"}]}});
        let source = Guid::new().to_string();
        let [first, second] = [11, 12].map(|n| Guid::seeded(1, n).as_u128());
        let placed = BTreeMap::from([
            (first, BTreeMap::from([("Divisions".to_owned(), json!(2)), ("Rail".to_owned(), json!(40))])),
            (second, BTreeMap::from([("Divisions".to_owned(), json!(3))])),
        ]);
        let found = BTreeMap::from([((source.clone(), "revision".into()), vec![(row, placed)])]);
        let mut library = LibraryObjects::new(found, |_| None, &Book::default());
        let mut objects = ObjectDefinitions::default();
        let mut session = Session::new();
        let wall = session.execute("wall", &json!({"points":[[0,0],[6000,0]],"height":3000})).unwrap()["ids"][0].clone();
        for (id, offset, width) in [(first, 1500, 900.), (second, 4500, 1200.)] {
            let taken = library.take_opening(id, [width, 1200., 800.], 200., false, &finishes(&HashMap::new())).unwrap();
            let part = (taken.definition, library.definition(taken.definition));
            let item = json!({"wall":wall,"offset":offset,"sill":800});
            objects.place(Some(source.clone()), part, taken.values, ("window", id, item));
        }
        let mut report = Compatibility::default();
        objects.install(&mut session, &Progress::new(), &mut report).unwrap();
        assert!(report.skipped.is_empty(), "{:?}", report.skipped);
        session.model_mut().resolve();
        sync_attributes(session.model_mut());
        let [a, b] = [first, second].map(|id| session.model.elements.id(native_guid(id)).unwrap());
        let info = session.execute("object_info", &json!({"id":b})).unwrap();
        assert_eq!(info["variants"], json!(["Standard"]));
        assert_eq!(info["linked"], 2);
        assert!(info["library_id"].as_str().unwrap().starts_with(&format!("pln.{source}.")));
        assert_eq!(info["local"], json!({"Width":1200.,"Divisions":3,"Rail":20}));
        let measure = |m: &Model, id| {
            let element = m.elements.get(id).unwrap();
            let width = m.opening_dims(element).unwrap().width;
            let rail = m.opening_local(element).unwrap().0.remove(0);
            (width, rail.bottom, rail.top)
        };
        assert_eq!(measure(&session.model, a), (900., 600., 640.));
        assert_eq!(measure(&session.model, b), (1200., 400., 420.));
        assert!(session.execute("object_edit", &json!({"id":b,"values":{"Rail":25}})).is_err());
        session.execute("object_edit", &json!({"id":b,"values":{"Width":1500,"division_count":4}})).unwrap();
        assert_eq!(measure(&session.model, b), (1500., 300., 320.));
        assert_eq!(measure(&session.model, a), (900., 600., 640.));
        session.model.check().unwrap();
    }

    #[test]
    fn one_surface_all_over_covers_the_bodies_without_any() {
        let surfaces = HashMap::from([(7, "Oak".to_owned()), (9, "Steel".to_owned())]);
        let mut objects = LibraryObjects::new(found(true), |id| (id == 1).then_some(9), &Book::default());
        let free = Stand { at: [0.; 2], angle: 0., mirrored: false, size: [0.; 3], bounds: None };
        let coated = objects.take(1, &free, Some(9), &finishes(&surfaces)).unwrap();
        let own = objects.take(2, &free, None, &finishes(&surfaces)).unwrap();
        assert_eq!([&coated.values["Input_top"], &coated.values[FINISH]], ["Steel", "Steel"]);
        assert_eq!([&own.values["Input_top"], &own.values[FINISH]], ["Oak", ""]);
        assert_eq!(objects.definition(0)["forms"][1]["material"], FINISH);
    }
}
