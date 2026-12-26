//! What `object::bounds` has beside its part in `openarchistudio-parametric`.

#[cfg(test)]
mod tests {
    use crate::object::*;
    use std::collections::BTreeMap;

    fn encloses(f: &ObjectDefinition, values: &BTreeMap<String, Val>) {
        let [lo, hi] = f.conservative_bounds(values).unwrap();
        let pieces = f.pieces(values).unwrap();
        assert!(!pieces.is_empty());
        for p in pieces.iter().flat_map(|p| p.tris.iter().flatten()) {
            assert!((0..3).all(|i| lo[i] <= p[i] && p[i] <= hi[i]), "{p:?} outside {lo:?}..{hi:?}");
        }
    }

    #[test]
    fn default_object_envelopes_cover_their_supported_types() {
        let mut supported = 0;
        for object in library(crate::language::Language::English).values() {
            for name in object.types.keys() {
                let values = object.values(name, &BTreeMap::new()).unwrap();
                if object.conservative_bounds(&values).is_some() {
                    encloses(object, &values);
                    supported += 1;
                }
            }
        }
        assert!(supported >= 20, "the library must exercise supported geometry, not only unknown bounds");
    }
}
