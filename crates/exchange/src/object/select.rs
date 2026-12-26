//! What `object::select` has beside its part in `openarchistudio-parametric`.

pub use openarchistudio_drawing::object::select::*;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::Guid;
    use crate::object::ObjectDefinition;
    use serde_json::json;

    const EDGE: &str = "fe200000-0000-4000-8000-000000000001";

    const LINE: &str = "fe200000-0000-4000-8000-000000000002";

    const DIM: &str = "fe200000-0000-4000-8000-000000000003";

    const SOLID: &str = "fe200000-0000-4000-8000-000000000004";

    fn g(s: &str) -> Guid {
        Guid::parse(s).unwrap()
    }

    /// Two extrusions (the first with an id and a GUID, as a project gives them), a void extrusion and a revolve; a plane of
    /// its own, a reference line, a dimension, two symbols and a connector; a small box nested, placed three times, one of
    /// another type and one switched off.
    fn object() -> ObjectDefinition {
        let square = |x: f64| json!([[x, 0], [x + 100.0, 0], [x + 100.0, 100], [x, 100]]);
        let small = json!({"category": "generic", "parameters": [{"name": "W", "value": 100}], "types": {"S": {}, "L": {"W": 300}},
            "forms": [{"profile": [[0, 0], ["W", 0], ["W", 100], [0, 100]], "to": 100}]});
        serde_json::from_value(json!({
            "category": "generic",
            "parameters": [{"name": "Shown", "kind": "yesno", "value": false}],
            "types": {"T": {}},
            "forms": [
                {"id": 123456, "guid": SOLID, "profile": square(0.0), "to": 100},
                {"profile": square(200.0), "to": 100},
                {"profile": square(400.0), "to": 100, "void": true},
                {"profile": square(600.0), "axis": [[590, 0], [590, 100]], "from": 0, "to": 180},
            ],
            "planes": [{"guid": EDGE, "id": 123457, "name": "Edge", "start": [-400, -1000, 0], "end": [-400, 1000, 0], "up": [0, 0, 1]}],
            "lines": [{"guid": LINE, "start": [-200, 900, 0], "end": [200, 900, 0]}],
            "dimensions": [{"guid": DIM, "refs": [{"plane": EDGE}, {"plane": "9e3c0a10-1f0b-4d8c-8a5e-0000000000a3"}], "view": "plan", "at": [-200, -1200, 0]}],
            "symbols": [{"line": [[-100, -700], [100, -700]]}, {"dot": {"centre": [0, -800], "radius": 20}}],
            "connectors": [{"kind": "power"}],
            "nested": [{"name": "Small", "object": small}],
            "nested_instances": [
                {"object": "Small", "variant": "S", "at": [1000, 0]},
                {"object": "Small", "variant": "L", "at": [1000, 500]},
                {"object": "Small", "variant": "S", "at": [1000, 1000]},
                {"object": "Small", "variant": "S", "at": [1000, 1500], "visible": "Shown"},
            ],
        }))
        .unwrap()
    }

    #[test]
    fn a_part_is_found_by_its_id_or_its_guid_however_written_and_what_names_none_is_said() {
        let f = object();
        let ifc = crate::ifc::compress(g(LINE).as_u128());
        let text = format!("123456, {EDGE};{}\n{{{DIM}}} {ifc} nowhere 100099 123456 0", SOLID.replace('-', "").to_uppercase());
        assert_eq!(
            find(&f, &text),
            Found {
                picked: vec![Picked::Form(0), Picked::Plane(g(EDGE)), Picked::Dimension(g(DIM)), Picked::Line(g(LINE))],
                missing: vec!["nowhere".into(), "100099".into(), "0".into()],
            },
            "each once, in the order named; an id of none (0) names nothing"
        );
        assert_eq!(find(&f, "123457").picked, [Picked::Plane(g(EDGE))], "a plane by its id");
        assert_eq!(find(&f, " \n,, ;"), Found::default());
        // What has neither an id nor a GUID yet is found by nothing: the nil GUID names none of them.
        assert_eq!(find(&f, "00000000-0000-0000-0000-000000000000").picked, []);
        // A hostile list is cut short, never a hang or a panic.
        let many = (0..2 * crate::inquiry::MAX_NAMES).map(|i| i.to_string()).collect::<Vec<_>>().join(" ");
        assert_eq!(find(&f, &many).missing.len(), crate::inquiry::MAX_NAMES);
        assert!(find(&f, &"é".repeat(crate::inquiry::MAX_LIST)).picked.is_empty());
    }
}
