//! What `object` has beside its part in `openarchistudio-parametric`.

use openarchistudio_i18n::msg;
pub use openarchistudio_parametric::object::*;
use serde_json::Value;
use std::collections::BTreeMap;
pub use validate::check_object_edits;

pub mod annotation;

pub mod bounds;

pub mod catalog;

pub mod grips;

#[cfg(test)]
mod kernel_tests;

pub mod lattice;

pub mod nested;

pub mod origin;

pub mod passed;

pub mod select;

pub mod source;

pub mod styles;

pub mod title_block;

pub mod validate;

pub mod views;

/// Multi-selection edits are safe only for fields editable on every placement.
#[derive(Default)]
pub struct InputRows {
    pub hidden: std::collections::BTreeSet<String>,
    pub locked: std::collections::BTreeSet<String>,
    pub ranges: BTreeMap<String, InputRange>,
    /// Only fields displayed alike on the whole selection share a page and a label.
    pub controls: BTreeMap<String, Control>,
}

impl crate::model::Model {
    pub fn placement_input_states(&self, element: &crate::model::Element) -> Option<BTreeMap<String, InputState>> {
        use crate::model::Element;
        let (name, variant) = element.object_ref()?;
        let def = self.objects.get(name).filter(|def| def.has_input_rules())?;
        let values = match element {
            Element::Component(c) => self.component_values(c).ok()?,
            Element::Door(o) | Element::Window(o) => {
                let wall = self.wall(o.host)?;
                let depth = self.opening_depth_at(wall, o.offset);
                self.derived.opening_values(&self.objects, &self.model_options, o, (depth, None)).ok()?
            }
            _ => return Some(def.input_states(variant, element.params()?)),
        };
        Some(def.input_states_for(&values))
    }

    pub fn input_rows(&self, ids: &[crate::model::Id]) -> InputRows {
        let mut rows = InputRows::default();
        for (index, id) in ids.iter().enumerate() {
            let Some(element) = self.elements.get(*id) else { continue };
            let Some(states) = self.placement_input_states(element) else { continue };
            if index == 0 {
                rows.controls = states.iter().filter_map(|(name, s)| Some((name.clone(), s.control(None)?.clone()))).collect();
            } else {
                rows.controls.retain(|name, c| states.get(name).and_then(|s| s.control(None)) == Some(c));
            }
            for (name, state) in states {
                if !state.listed() {
                    rows.hidden.insert(name.clone());
                }
                if state.range != InputRange::default() {
                    let common = rows.ranges.entry(name.clone()).or_default();
                    *common = common.intersect(state.range);
                    if common.empty() {
                        rows.locked.insert(name.clone());
                    }
                }
                if state.locked {
                    rows.locked.insert(name);
                }
            }
        }
        rows
    }
}

/// The objects a new project starts with, OpenArchiStudio's own: tables, chairs, beds, sofas, desks,
/// wardrobes, base cabinets, WCs, washbasins and bathtubs, named in `language`, their formulas in
/// its words. A table or a chair stands on its centre, its back (a chair's) to its +y; the rest
/// stand with their backs on their x axis, their fronts toward -y, so they go against a wall.
pub fn library(language: crate::language::Language) -> BTreeMap<String, ObjectDefinition> {
    use serde_json::json;
    let w = |s: &str| language.word(s).to_string();
    let (width, depth, height, length) = (w("Width"), w(msg!("Depth")), w("Height"), w(msg!("Length")));
    let (thick, leg, seat, mat) = (w(msg!("Thickness")), w(msg!("Leg Width")), w(msg!("Seat Height")), w("Material"));
    let (timber, fabric, porcelain, concrete) = (w(msg!("Timber")), w(msg!("Fabric")), w(msg!("Porcelain")), w(msg!("Concrete")));
    // A box: x from `x0` to `x1`, y from `y0` to `y1`, up from `z0` to `z1`, of `m`.
    let block = |[x0, y0, x1, y1]: [Value; 4], z0: Value, z1: Value, m: &str| json!({"profile": [[x0, y0], [x1.clone(), y0], [x1, y1.clone()], [x0, y1]], "from": z0, "to": z1, "material": m});
    let f = |e: String| Value::String(e);
    let n = |x: f64| json!(x);
    let size = |name: &str, value: f64| json!({"name": name, "value": value});
    let material = |name: &str, value: &str| json!({"name": name, "kind": "material", "value": value});
    let (half_w, half_l) = (format!("{width} / 2"), format!("{length} / 2"));
    let neg = |e: &str| f(format!("-({e})"));
    let mut objects = Vec::new();
    // Four legs at the corners of a top `w` by `d`, 50 in from its edges, up to `z`.
    let legs = |w: &str, d: &str, z: &str| -> Vec<Value> {
        [(true, true), (true, false), (false, true), (false, false)]
            .into_iter()
            .map(|(east, north)| {
                let x = if east {
                    [f(format!("({w}) / 2 - 50 - {leg}")), f(format!("({w}) / 2 - 50"))]
                } else {
                    [f(format!("-({w}) / 2 + 50")), f(format!("-({w}) / 2 + 50 + {leg}"))]
                };
                let y = if north {
                    [f(format!("({d}) / 2 - 50 - {leg}")), f(format!("({d}) / 2 - 50"))]
                } else {
                    [f(format!("-({d}) / 2 + 50")), f(format!("-({d}) / 2 + 50 + {leg}"))]
                };
                let [x0, x1] = x;
                let [y0, y1] = y;
                block([x0, y0, x1, y1], n(0.0), f(z.to_string()), &mat)
            })
            .collect()
    };
    let top = format!("{height} - {thick}");
    let mut forms = vec![block(
        [neg(&half_w), f(format!("-{depth} / 2")), f(half_w.clone()), f(format!("{depth} / 2"))],
        f(top.clone()),
        f(height.clone()),
        &mat,
    )];
    forms.extend(legs(&width, &depth, &top));
    objects.push((
        w(msg!("Table")),
        json!({
            "parameters": [size(&width, 1600.0), size(&depth, 900.0), size(&height, 750.0), size(&thick, 40.0), size(&leg, 60.0), material(&mat, &timber)],
            "types": {"1600 x 900": {}, "1200 x 800": {&width: 1200, &depth: 800}, "2000 x 1000": {&width: 2000, &depth: 1000}},
            "forms": forms
        }),
    ));
    // A chair: its seat, its back over the seat's rear edge, and its legs.
    // Independent furniture built from the same constrained solids as the rest of the library.
    for (name, sizes) in [
        (w(msg!("Coffee Table")), [(1000, 550, 420), (800, 800, 400)]),
        (w(msg!("Bench")), [(1200, 400, 450), (1800, 450, 450)]),
        (w(msg!("Stool")), [(360, 360, 450), (420, 420, 650)]),
    ] {
        let mut forms = legs(&width, &depth, &top);
        forms.push(block(
            [neg(&half_w), f(format!("-{depth} / 2")), f(half_w.clone()), f(format!("{depth} / 2"))],
            f(top.clone()),
            f(height.clone()),
            &mat,
        ));
        let types: serde_json::Map<String, Value> =
            sizes.into_iter().map(|(x, y, z)| (format!("{x} x {y} x {z}"), json!({&width:x, &depth:y, &height:z}))).collect();
        objects.push((name, json!({
            "parameters": [size(&width, 1000.0),size(&depth, 550.0),size(&height, 420.0),size(&thick, 35.0),size(&leg, 45.0),material(&mat, &timber)],
            "types":types,"forms":forms
        })));
    }
    for (name, shelves, sizes) in
        [(w(msg!("Bookcase")), 5, [(800, 300, 1800), (1000, 350, 2100)]), (w(msg!("Bedside Table")), 2, [(450, 400, 500), (600, 450, 550)])]
    {
        let x = format!("{width} / 2 - {thick}");
        let y = format!("{depth} / 2");
        let mut forms = vec![
            block([neg(&half_w), neg(&y), neg(&x), f(y.clone())], n(0.0), f(height.clone()), &mat),
            block([f(x.clone()), neg(&y), f(half_w.clone()), f(y.clone())], n(0.0), f(height.clone()), &mat),
            block([neg(&x), f(format!("{y} - {thick}")), f(x.clone()), f(y.clone())], n(0.0), f(height.clone()), &mat),
        ];
        for i in 0..=shelves {
            let z = format!("({height} - {thick}) * {i} / {shelves}");
            forms.push(block(
                [neg(&x), neg(&y), f(x.clone()), f(format!("{y} - {thick}"))],
                f(z.clone()),
                f(format!("{z} + {thick}")),
                &mat,
            ));
        }
        let types: serde_json::Map<String, Value> =
            sizes.into_iter().map(|(x, y, z)| (format!("{x} x {y} x {z}"), json!({&width:x,&depth:y,&height:z}))).collect();
        objects.push((
            name,
            json!({
                "parameters":[size(&width,800.0),size(&depth,300.0),size(&height,1800.0),size(&thick,20.0),material(&mat,&timber)],
                "types":types,"forms":forms
            }),
        ));
    }

    let under = format!("{seat} - {thick}");
    let mut forms = vec![
        block(
            [neg(&half_w), f(format!("-{depth} / 2")), f(half_w.clone()), f(format!("{depth} / 2"))],
            f(under.clone()),
            f(seat.clone()),
            &mat,
        ),
        json!({"plane": "xz", "profile": [[neg(&half_w), seat], [half_w, seat], [half_w, height], [neg(&half_w), height]],
               "from": format!("{depth} / 2 - {thick}"), "to": format!("{depth} / 2"), "material": mat}),
    ];
    forms.extend(legs(&format!("{width} + 100"), &format!("{depth} + 100"), &under));
    objects.push((
        w(msg!("Chair")),
        json!({
            "parameters": [size(&width, 450.0), size(&depth, 450.0), size(&seat, 450.0), size(&height, 850.0), size(&thick, 40.0), size(&leg, 40.0), material(&mat, &timber)],
            "types": {"450 x 450": {}},
            "forms": forms
        }),
    ));
    // A bed against a wall: its base, its mattress, its headboard, and a pillow, two on a double.
    let head = w(msg!("Headboard Height"));
    let pillow = |x0: String, x1: String, shown: &str| {
        let mut b = block([f(x0), n(-500.0), f(x1), n(-100.0)], f(height.clone()), f(format!("{height} + 120")), &fabric);
        b["visible"] = json!(shown);
        b
    };
    objects.push((
        w(msg!("Bed")),
        json!({
            "parameters": [size(&width, 1600.0), size(&length, 2000.0), size(&height, 450.0), size(&head, 900.0), material(&mat, &timber)],
            "types": {"1600 x 2000": {}, "900 x 2000": {&width: 900}, "1800 x 2000": {&width: 1800}},
            "forms": [
                block([neg(&half_w), neg(&length), f(half_w.clone()), n(0.0)], n(0.0), n(300.0), &mat),
                block([f(format!("-({width}) / 2 + 20")), f(format!("-({length}) + 20")), f(format!("{width} / 2 - 20")), n(-60.0)], n(300.0), f(height.clone()), &fabric),
                {"plane": "xz", "profile": [[neg(&half_w), 0], [half_w, 0], [half_w, head], [neg(&half_w), head]], "from": -60, "to": 0, "material": mat},
                pillow(format!("-({width}) / 2 + 80"), "-40".into(), &format!("{width} > 1200")),
                pillow("40".into(), format!("{width} / 2 - 80"), &format!("{width} > 1200")),
                pillow(format!("-({width}) / 2 + 80"), format!("{width} / 2 - 80"), &format!("{width} <= 1200"))
            ]
        }),
    ));
    // A sofa: its seat between its arms, its back.
    let arm = w(msg!("Arm Width"));
    objects.push((
        w(msg!("Sofa")),
        json!({
            "parameters": [size(&width, 2000.0), size(&depth, 900.0), size(&seat, 420.0), size(&height, 800.0), size(&arm, 180.0), material(&mat, &fabric)],
            "types": {"2000 x 900": {}, "1600 x 900": {&width: 1600}},
            "forms": [
                block([f(format!("-({width}) / 2 + {arm}")), neg(&depth), f(format!("{width} / 2 - {arm}")), n(-200.0)], n(0.0), f(seat.clone()), &mat),
                block([neg(&half_w), n(-200.0), f(half_w.clone()), n(0.0)], n(0.0), f(height.clone()), &mat),
                block([neg(&half_w), neg(&depth), f(format!("-({width}) / 2 + {arm}")), n(-200.0)], n(0.0), n(600.0), &mat),
                block([f(format!("{width} / 2 - {arm}")), neg(&depth), f(half_w.clone()), n(-200.0)], n(0.0), n(600.0), &mat)
            ]
        }),
    ));
    // A desk: its top on two side panels, a modesty panel between them.
    objects.push((
        w(msg!("Desk")),
        json!({
            "parameters": [size(&width, 1400.0), size(&depth, 700.0), size(&height, 740.0), size(&thick, 30.0), material(&mat, &timber)],
            "types": {"1400 x 700": {}, "1200 x 600": {&width: 1200, &depth: 600}},
            "forms": [
                block([neg(&half_w), neg(&depth), f(half_w.clone()), n(0.0)], f(top.clone()), f(height.clone()), &mat),
                block([neg(&half_w), f(format!("-({depth}) + 20")), f(format!("-({width}) / 2 + 25")), n(-20.0)], n(0.0), f(top.clone()), &mat),
                block([f(format!("{width} / 2 - 25")), f(format!("-({depth}) + 20")), f(half_w.clone()), n(-20.0)], n(0.0), f(top.clone()), &mat),
                block([f(format!("-({width}) / 2 + 25")), n(-60.0), f(format!("{width} / 2 - 25")), n(-40.0)], n(300.0), f(top.clone()), &mat)
            ]
        }),
    ));
    // A wardrobe on its plinth.
    objects.push((
        w(msg!("Wardrobe")),
        json!({
            "category": "casework",
            "parameters": [size(&width, 1200.0), size(&depth, 600.0), size(&height, 2100.0), material(&mat, &timber)],
            "types": {"1200 x 600": {}, "900 x 600": {&width: 900}},
            "forms": [
                block([neg(&half_w), neg(&depth), f(half_w.clone()), n(0.0)], n(80.0), f(height.clone()), &mat),
                block([f(format!("-({width}) / 2 + 50")), f(format!("-({depth}) + 50")), f(format!("{width} / 2 - 50")), n(0.0)], n(0.0), n(80.0), &mat)
            ]
        }),
    ));
    // A base cabinet: its plinth, set back for toes; its carcass; its worktop over the front.
    let worktop = w(msg!("Worktop"));
    objects.push((
        w(msg!("Base Cabinet")),
        json!({
            "category": "casework",
            "parameters": [size(&width, 1800.0), size(&depth, 600.0), size(&height, 900.0), material(&mat, &timber), material(&worktop, &concrete)],
            "types": {"1800 x 600": {}, "1200 x 600": {&width: 1200}, "600 x 600": {&width: 600}},
            "forms": [
                block([neg(&half_w), f(format!("-({depth}) + 60")), f(half_w.clone()), n(0.0)], n(0.0), n(100.0), &mat),
                block([neg(&half_w), f(format!("-({depth}) + 20")), f(half_w.clone()), n(0.0)], n(100.0), f(format!("{height} - 40")), &mat),
                block([neg(&half_w), neg(&depth), f(half_w.clone()), n(0.0)], f(format!("{height} - 40")), f(height.clone()), &worktop)
            ]
        }),
    ));
    // A WC: its cistern against the wall, its bowl.
    objects.push((
        w(msg!("WC")),
        json!({
            "category": "plumbing",
            "kind": "wc",
            "types": {"400 x 650": {}},
            "forms": [
                block([n(-200.0), n(-180.0), n(200.0), n(0.0)], n(380.0), n(800.0), &porcelain),
                block([n(-160.0), n(-380.0), n(160.0), n(-150.0)], n(0.0), n(400.0), &porcelain),
                {"circle": {"centre": [0, -470], "radius": 180}, "from": 0, "to": 400, "material": porcelain}
            ],
            // Its waste through the floor under the bowl, and the cistern's cold water in the wall.
            "connectors": [
                crate::fixtures::pipe("waste", "out", [n(0.0), n(-300.0), n(0.0)], [0.0, 0.0, -1.0], 100.0),
                crate::fixtures::pipe("cold", "in", [n(150.0), n(0.0), n(200.0)], [0.0, 1.0, 0.0], 20.0)
            ]
        }),
    ));
    // A washbasin on its pedestal.
    objects.push((
        w(msg!("Washbasin")),
        json!({
            "category": "plumbing",
            "kind": "lav",
            "parameters": [size(&width, 600.0), size(&depth, 450.0), size(&height, 850.0)],
            "types": {"600 x 450": {}, "500 x 400": {&width: 500, &depth: 400}},
            "forms": [
                block([neg(&half_w), neg(&depth), f(half_w.clone()), n(0.0)], f(format!("{height} - 160")), f(height.clone()), &porcelain),
                {"circle": {"centre": [0, -150], "radius": 90}, "from": 0, "to": format!("{height} - 160"), "material": porcelain}
            ],
            // Its waste and its cold water in the wall behind the pedestal.
            "connectors": [
                crate::fixtures::pipe("waste", "out", [n(0.0), n(0.0), f(format!("{height} - 300"))], [0.0, 1.0, 0.0], 40.0),
                crate::fixtures::pipe("cold", "in", [n(-100.0), n(0.0), f(format!("{height} - 200"))], [0.0, 1.0, 0.0], 20.0)
            ]
        }),
    ));
    // A bathtub along a wall: its bottom, and its four sides round the tub.
    let rim = height.clone();
    let inner = format!("-({width}) + 60");
    objects.push((
        w(msg!("Bathtub")),
        json!({
            "category": "plumbing",
            "kind": "bath",
            "parameters": [size(&length, 1700.0), size(&width, 750.0), size(&height, 560.0)],
            "types": {"1700 x 750": {}, "1500 x 700": {&length: 1500, &width: 700}},
            "forms": [
                block([neg(&half_l), neg(&width), f(half_l.clone()), n(0.0)], n(0.0), n(120.0), &porcelain),
                block([neg(&half_l), n(-60.0), f(half_l.clone()), n(0.0)], n(120.0), f(rim.clone()), &porcelain),
                block([neg(&half_l), neg(&width), f(half_l.clone()), f(inner.clone())], n(120.0), f(rim.clone()), &porcelain),
                block([neg(&half_l), f(inner.clone()), f(format!("-({length}) / 2 + 60")), n(-60.0)], n(120.0), f(rim.clone()), &porcelain),
                block([f(format!("{length} / 2 - 60")), f(inner.clone()), f(half_l), n(-60.0)], n(120.0), f(rim), &porcelain)
            ],
            // Its waste through the floor at one end, and the mixer's cold and hot water in the wall above that end.
            "connectors": [
                crate::fixtures::pipe("waste", "out", [f(format!("-({length}) / 2 + 150")), f(format!("-({width}) / 2")), n(0.0)], [0.0, 0.0, -1.0], 40.0),
                crate::fixtures::pipe("cold", "in", [f(format!("-({length}) / 2 + 100")), n(0.0), f(format!("{height} + 200"))], [0.0, 1.0, 0.0], 20.0),
                crate::fixtures::pipe("hot", "in", [f(format!("-({length}) / 2 + 250")), n(0.0), f(format!("{height} + 200"))], [0.0, 1.0, 0.0], 20.0)
            ]
        }),
    ));
    objects.extend(hosted_library(language));
    objects.extend(crate::fixtures::library(language));
    // The distributed objects have language-independent field keys. Only resource
    // references need translating to the project's material catalogue.
    for source in [
        include_str!("../objects/studio-table.oas"),
        include_str!("../objects/shelf.oas"),
        include_str!("../objects/rebated-door.oas"),
        include_str!("../objects/transom-window.oas"),
    ] {
        let Ok(mut def) = crate::files::bundled_object(source, language) else { continue };
        let Some(Value::String(name)) = def.as_object_mut().and_then(|obj| obj.remove("name")) else { continue };
        objects.push((name, def));
    }
    objects
        .into_iter()
        .filter_map(|(name, v)| {
            let mut f: ObjectDefinition = serde_json::from_value(v).ok()?;
            f.identify(language, &name);
            Some((name, f))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The pieces of an object of `forms`, its one type built.
    fn built(forms: Value) -> Result<Vec<Piece>, String> {
        let f: ObjectDefinition =
            serde_json::from_value(json!({"types": {"A": {}}, "parameters": [{"name": "R", "value": 300}], "forms": forms}))
                .map_err(|e| e.to_string())?;
        f.check(&|_| true)?;
        f.pieces(&f.values("A", &BTreeMap::new())?)
    }

    #[test]
    fn extrusion_can_keep_one_surface_at_zero_depth() {
        let profile = json!([[0, 0], ["R", 0], ["R", 500], [0, 500]]);
        let mut pane = json!({"plane":"xz", "profile":profile, "from":12, "to":12});
        assert!(built(json!([pane])).unwrap_err().contains("nothing"));
        pane["allow_surface"] = json!(true);
        let pieces = built(json!([pane])).unwrap();
        let p = &pieces[0];
        assert!(p.surface);
        assert_eq!((p.caps, p.tris.len()), (2, 2));
        assert!(p.tris.iter().flatten().all(|v| v[1] == 12.));
        let measures = |piece: &Piece| crate::view3d::shell_measures(&piece.tris, None);
        assert_eq!(measures(p), (150000., 0., 0.));
        let cut = json!({"profile":[[100,0],[200,0],[200,100],[100,100]], "from":100, "to":200, "void":true});
        let clipped = built(json!([pane, cut])).unwrap();
        let (area, volume, _) = measures(&clipped[0]);
        assert!((area - 140000.).abs() < 1e-6 && volume < 1e-6);
        pane["to"] = json!(20);
        let thick = built(json!([pane])).unwrap();
        assert!(!thick[0].surface);
        assert!((measures(&thick[0]).1 - 1200000.).abs() < 1e-6);
        pane["to"] = json!(11);
        assert!(built(json!([pane])).unwrap_err().contains("nothing"));
        pane["void"] = json!(true);
        assert!(built(json!([pane])).unwrap_err().contains("allow_surface"));
    }
}
