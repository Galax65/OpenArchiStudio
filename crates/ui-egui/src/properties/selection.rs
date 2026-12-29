//! Selection-dependent values and input rules belong to one immutable model
//! snapshot. Formatting, focus, group edits and command validation stay live.
use super::{Arc, BTreeMap, BTreeSet, BimApp, Id, Model, Scope, Value};
use openarchistudio_core::object::{InputRows, ObjectDefinition};
use std::sync::Weak;

type Groups = BTreeMap<String, Vec<(String, Value)>>;

#[derive(Default)]
pub(crate) struct Selected {
    model: Weak<Model>,
    ids: Vec<Id>,
    inputs: Option<Arc<Inputs>>,
    project: Option<Arc<Groups>>,
}

impl Selected {
    /// An edit can replace the active model while its old frame is finishing.
    /// That older snapshot must neither read nor fill the new snapshot's cache.
    fn current(&mut self, current: &Arc<Model>, shown: &Model, ids: &[Id]) -> bool {
        if !std::ptr::eq(Arc::as_ptr(current), shown) {
            return false;
        }
        let model = Arc::downgrade(current);
        if !self.model.ptr_eq(&model) || self.ids != ids {
            *self = Self { model, ids: ids.to_vec(), ..Default::default() };
        }
        true
    }
}

pub(super) struct Inputs {
    pub(super) access: InputRows,
    pub(super) listed: BTreeSet<String>,
    pub(super) overridden: BTreeSet<String>,
    pub(super) replaces: BTreeSet<&'static str>,
    pub(super) aliases: BTreeMap<String, &'static str>,
    pub(super) shared: BTreeMap<String, Value>,
}

impl BimApp {
    /// The Info Box should never offer an edit that the object's own controls
    /// hide or lock. Reuse the palette's rules for this selection snapshot.
    pub(crate) fn editable_dimension(&mut self, model: &Model, id: Id, object: &ObjectDefinition, name: &str) -> bool {
        let Some(p) = crate::objects::dimension_parameter(object, model, name) else { return false };
        if !crate::objects::editable_input(p) {
            return false;
        }
        if !p.input.as_ref().is_some_and(|i| i.locked.is_some() || i.hidden.is_some() || !i.controls.is_empty()) {
            return true;
        }
        let inputs = self.common_inputs(model, &[id], object);
        !inputs.access.hidden.contains(&p.name) && !inputs.access.locked.contains(&p.name)
    }

    pub(super) fn common_inputs(&mut self, model: &Model, ids: &[Id], object: &ObjectDefinition) -> Arc<Inputs> {
        let keep = self.palette_fields.current(&self.session.model, model, ids);
        if keep && let Some(data) = &self.palette_fields.inputs {
            return Arc::clone(data);
        }
        let access = model.input_rows(ids);
        let all = self.elements_json(model, ids);
        let mut shared = BTreeMap::new();
        let mut listed = BTreeSet::new();
        let mut overridden = BTreeSet::new();
        let placements: Vec<_> = ids.iter().filter_map(|&id| model.elements.get(id)).collect();
        // Doors and windows already have measured dimensions in their element
        // rows. Furniture needs these here, even when the size is calculated.
        let calculated: BTreeSet<_> = ["Width", "Depth", "Height"]
            .into_iter()
            .filter(|_| !object.category.hosted())
            .filter_map(|field| crate::objects::nominal_dimension(object, model, field))
            .filter(|p| {
                let source = openarchistudio_core::object::grips::dimension_source(object, p);
                !crate::objects::editable_input(p) && (p.name == source.name || access.hidden.contains(&source.name))
            })
            .map(|p| p.name.as_str())
            .collect();
        let overrides = object.allows_overrides();
        for p in object
            .parameters
            .iter()
            .filter(|p| p.instance || calculated.contains(p.name.as_str()) || (overrides && crate::objects::editable_input(p)))
        {
            let name = p.name.as_str();
            if access.hidden.contains(name)
                || placements.iter().any(|e| openarchistudio_core::object::title_block::read_from(model, e, name).is_some())
            {
                continue;
            }
            listed.insert(p.name.clone());
            let first = all.first().map_or(&Value::Null, |v| &v["values"][name]);
            if !first.is_null() && all.iter().skip(1).all(|v| &v["values"][name] == first) {
                shared.insert(p.name.clone(), first.clone());
            }
            if crate::objects::editable_input(p) && placements.iter().any(|e| e.params().is_some_and(|v| v.contains_key(name))) {
                overridden.insert(p.name.clone());
            }
        }
        // Keep the measured opening visible when there is no corresponding
        // input, e.g. a system type or a hidden/formula-driven dimension.
        let mut replaces = BTreeSet::new();
        if object.category.hosted() {
            for (key, field) in [("width", "Width"), ("height", "Height")] {
                if crate::objects::dimension_parameter(object, model, field).is_some_and(|p| listed.contains(&p.name)) {
                    replaces.insert(key);
                }
            }
        }
        if listed.contains(openarchistudio_core::object::OPENING_AREA) {
            replaces.insert("values.Opening Area");
        }
        let aliases = crate::objects::dimension_aliases(object, model);
        let data = Arc::new(Inputs { access, listed, overridden, replaces, aliases, shared });
        if keep {
            self.palette_fields.inputs = Some(Arc::clone(&data));
        }
        data
    }

    pub(super) fn common_parameters(&mut self, model: &Model, ids: &[Id]) -> Arc<Groups> {
        let keep = self.palette_fields.current(&self.session.model, model, ids);
        if keep && let Some(groups) = &self.palette_fields.project {
            return Arc::clone(groups);
        }
        let groups = Arc::new(project_fields(model, ids));
        if keep {
            self.palette_fields.project = Some(Arc::clone(&groups));
        }
        groups
    }
}

fn project_fields(model: &Model, ids: &[Id]) -> Groups {
    let mut groups = Groups::new();
    let elements: Vec<_> = ids.iter().filter_map(|&id| model.elements.get(id)).collect();
    let Some(first) = elements.first() else { return groups };
    let category = model.parameter_category(first);
    if model.parameters.is_empty() || elements.iter().any(|e| model.parameter_category(e) != category) {
        return groups;
    }
    // A project field bound to any selected object's parameter is already on
    // the object page. Visit each definition once even for many placements.
    let objects: BTreeSet<_> = elements.iter().filter_map(|e| e.object_ref().map(|(name, _)| name)).collect();
    let bound: BTreeSet<_> =
        objects.into_iter().filter_map(|name| model.objects.get(name)).flat_map(|f| f.parameters.iter().map(|p| p.name.as_str())).collect();
    for (name, p) in &model.parameters {
        if p.scope != Scope::Instance
            || !p.categories.iter().any(|c| c == category)
            || bound.contains(name.as_str())
            || (!p.available_for.is_empty() && (elements.len() != ids.len() || !elements.iter().all(|e| p.applies_to(model, e))))
        {
            continue;
        }
        let value = |id: &Id| {
            model.elements.get(*id).and_then(|e| openarchistudio_core::parameters::value_of(model, e, name, p)).unwrap_or(&Value::Null)
        };
        let first = value(&ids[0]);
        let common = if ids.iter().skip(1).all(|i| value(i) == first) { first.clone() } else { Value::Null };
        let group = p.group.as_ref().map_or("Project Parameters", |g| g.label());
        groups.entry(group.to_owned()).or_default().push((name.clone(), common));
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;
    use openarchistudio_core::engine::Session;
    use serde_json::json;

    fn blocks() -> (BimApp, Vec<Id>) {
        let mut s = Session::new();
        s.script(r#"object {"name":"Fixture","category":"generic","parameters":[{"name":"Height","value":750,"instance":true,"input":{"id":"height","locked":"Fixed"}},{"name":"Fixed","kind":"yesno","value":false,"instance":true}],"types":{"A":{}},"forms":[{"profile":[[0,0],[100,0],[100,200],[0,200]],"to":"Height"}]}
component {"object":"Fixture","at":[0,0]}
component {"object":"Fixture","at":[2000,0],"values":{"Fixed":true}}
parameter {"name":"Supplier","categories":["component"]}"#).unwrap();
        let ids = s.model.elements.iter().filter_map(|(id, e)| matches!(e, crate::Element::Component(_)).then_some(*id)).collect();
        (BimApp::new(s), ids)
    }

    #[test]
    fn palette_and_settings_edit_one_placement_and_follow_only_direct_length_aliases() {
        let mut s = Session::new();
        s.script(r#"object {"name":"Console","library_id":"local.console","category":"generic","types":{"Base":{}},"parameters":[{"name":"Width","formula":"ClearSpan"},{"name":"ClearSpan","value":900,"group":"Frame"},{"name":"Height","formula":"Rise + 40"},{"name":"Rise","value":540,"instance":true},{"name":"Depth","value":380,"instance":true}],"forms":[{"profile":[[0,0],["Width",0],["Width","Depth"],[0,"Depth"]],"to":"Height"}]}
object_place {"object":"local.console","at":[0,0]}
object_place {"object":"local.console","at":[3000,0]}"#).unwrap();
        let ids: Vec<_> = s.model.elements.iter().filter_map(|(id, e)| matches!(e, crate::Element::Component(_)).then_some(*id)).collect();
        let mut app = BimApp::new(s);
        let id = ids[0];
        app.selection = vec![id];
        let original = Arc::clone(&app.session.model);
        let (f, inputs) = app.one_object(&original, &[id]).unwrap();
        assert!(inputs.listed.contains("ClearSpan") && inputs.listed.contains("Depth"));
        assert_eq!(inputs.aliases.get("ClearSpan"), Some(&"Width"));
        assert!(!inputs.listed.contains("Width") && inputs.listed.contains("Height"));
        assert_eq!(inputs.shared["Height"].as_f64(), Some(580.));
        assert!(app.editable_dimension(&original, id, f, "Width"));
        assert!(!app.editable_dimension(&original, id, f, "Height"));
        app.apply_component_change(&[id], Some(("Depth".to_string(), Ok(json!(420)))));
        app.resize_in_box("Width", 1200., 0.);
        let m = Arc::clone(&app.session.model);
        let (_, one) = app.one_object(&m, &[id]).unwrap();
        assert!(one.overridden.contains("Depth") && one.overridden.contains("ClearSpan"));
        assert_eq!(one.shared["ClearSpan"].as_f64(), Some(1200.));
        assert_eq!(one.shared["Depth"].as_f64(), Some(420.));
        assert_eq!(m.elements.get(ids[1]).unwrap().params(), original.elements.get(ids[1]).unwrap().params());
        let (_, both) = app.one_object(&m, &ids).unwrap();
        assert!(!both.shared.contains_key("ClearSpan") && !both.shared.contains_key("Depth"));
        app.apply_component_change(&[id], Some(("ClearSpan".to_string(), Ok(serde_json::Value::Null))));
        let params = app.session.model.elements.get(id).unwrap().params().unwrap();
        assert!(!params.contains_key("ClearSpan") && params.contains_key("Depth"));
        app.session.execute("undo", &json!({})).unwrap();
        assert_eq!(app.session.model.elements.get(id).unwrap().params(), m.elements.get(id).unwrap().params());
    }

    #[test]
    fn selected_fields_keep_input_rules_for_the_exact_placements() {
        let (mut app, ids) = blocks();
        let model = Arc::clone(&app.session.model);
        let all = app.one_object(&model, &ids).unwrap().1;
        assert!(all.access.locked.contains("Height"));
        assert!(!all.shared.contains_key("Fixed"));
        assert!(Arc::ptr_eq(&all, &app.one_object(&model, &ids).unwrap().1));
        let one = app.one_object(&model, &ids[..1]).unwrap().1;
        assert!(!one.access.locked.contains("Height"));
        assert!(!Arc::ptr_eq(&all, &one));
        let reordered = app.one_object(&model, &[ids[1], ids[0]]).unwrap().1;
        assert!(reordered.access.locked.contains("Height"));
    }

    #[test]
    fn selected_fields_refresh_on_edit_old_frame_and_undo() {
        let (mut app, ids) = blocks();
        let old = Arc::clone(&app.session.model);
        let inputs = app.one_object(&old, &ids).unwrap().1;
        let groups = app.common_parameters(&old, &ids);
        assert!(Arc::ptr_eq(&groups, &app.common_parameters(&old, &ids)));
        let m = app.session.model_mut();
        for &id in &ids {
            let values = m.elements.get_mut(id).unwrap().params_mut().unwrap();
            values.insert("Supplier".into(), json!("Workshop"));
            values.insert("Fixed".into(), json!(false));
        }
        let current = Arc::clone(&app.session.model);
        let fresh = app.one_object(&current, &ids).unwrap().1;
        assert!(!fresh.access.locked.contains("Height"));
        assert!(!Arc::ptr_eq(&inputs, &fresh));
        let now = app.common_parameters(&current, &ids);
        assert!(now.values().flatten().any(|(k, v)| k == "Supplier" && v == "Workshop"));
        assert_eq!(groups, app.common_parameters(&old, &ids));
        assert!(Arc::ptr_eq(&now, &app.common_parameters(&current, &ids)));
        app.session.model = Arc::clone(&old);
        assert!(app.one_object(&old, &ids).unwrap().1.access.locked.contains("Height"));
        assert_eq!(groups, app.common_parameters(&old, &ids));
    }
}
