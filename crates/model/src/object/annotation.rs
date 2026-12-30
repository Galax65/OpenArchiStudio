//! What `object::annotation` has beside its part in `openarchistudio-parametric`.

use super::ObjectDefinition;
pub use openarchistudio_parametric::object::annotation::*;

impl crate::model::Model {
    /// Mark construction, picking and extents share the same view-bound values.
    pub fn annotation_values(
        &self,
        annotation: &crate::model::Annotation,
        object: &ObjectDefinition,
    ) -> Result<std::collections::BTreeMap<String, super::Val>, String> {
        if object.is_title_block() {
            super::title_block::values_on(self, annotation, object)
        } else {
            self.paper_values(object, &annotation.type_name, &annotation.params)
        }
    }

    pub(crate) fn paper_values(
        &self,
        object: &ObjectDefinition,
        variant: &str,
        instance: &std::collections::BTreeMap<String, serde_json::Value>,
    ) -> Result<std::collections::BTreeMap<String, super::Val>, String> {
        object.values_seeded(variant, instance, super::DEFAULT_WALL, &self.model_options.view_seeds(object))
    }

    /// The text type `name` the lettering of `object` is in: its own of that name, else the project's (an object made before
    /// objects had text types names the project's); none, where neither has it.
    pub fn text_type_in<'a>(&'a self, object: &'a ObjectDefinition, name: &str) -> Option<&'a crate::text::TextType> {
        object.text_types.get(name).or_else(|| self.text_types.get(name))
    }
}

#[test]
fn library_globals_control_the_same_annotation_for_drawing_and_extents() {
    use crate::ids::Guid;
    use crate::model_options::{Combination, Field, Library};
    use serde_json::json;
    let mut m = crate::model::Model::new("Paper");
    let symbol: ObjectDefinition = serde_json::from_value(json!({
        "category":"annotation","types":{"Base":{}},
        "parameters":[{"name":"Show","kind":"number","formula":"1"}],
        "view_bindings":{"Show":{"library":"legend","field":"long","plan":true,"kind":"yesno"}},
        "symbols":[{"line":[[0,0],[4,2]]},{"line":[[4,2],[9,2]],"visible":"Show"}]
    }))
    .unwrap();
    let annotation: crate::model::Annotation = serde_json::from_value(json!({
        "view":m.guid(100000),"object":"Legend","variant":"Base","at":[0,0]
    }))
    .unwrap();
    let id = Guid::from_u128(41);
    let setting = Field {
        name: "Long".into(),
        kind: "yesno".into(),
        hidden: false,
        rows: 0,
        columns: 0,
        values: vec![json!(false)],
        ..Field::default()
    };
    let library = Library { name: "Legend".into(), guid: "legend".into(), fields: vec![setting], ..Default::default() };
    m.model_options.sets.insert(id, Combination { name: "Small".into(), libraries: vec![library], ..Default::default() });
    let display = |m: &crate::model::Model| {
        let v = m.annotation_values(&annotation, &symbol).unwrap();
        (marks(&symbol, &v).unwrap().len(), bounds(&symbol, &v).unwrap().unwrap()[1].0)
    };
    assert_eq!(display(&m), (2, 9.));
    assert_eq!(display(&m.with_model_options(Some(id))), (1, 4.));
    assert_eq!(display(&m), (2, 9.));
}
