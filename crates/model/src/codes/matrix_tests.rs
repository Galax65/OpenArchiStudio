use super::*;

/// A utility's entrance or building method with a number below zero (a breaker, a factor) is refused, whether given in an
/// edit or found in a file; every one of OpenArchiStudio's own has none.
mod not_negative {
    use super::*;
    use serde_json::Value;

    const D: Discipline = Discipline::Electrical;

    #[test]
    fn every_library_entrance_and_building_method_has_no_negative_number() {
        for c in of(D) {
            for key in ["entrance", "building_demand"] {
                let Some(v) = c.section(key) else { continue };
                let def = section_def(D, key).unwrap();
                assert!(def.check(&Value::Object(v.clone())).is_ok(), "{} {key}", c.code);
            }
        }
    }
}
