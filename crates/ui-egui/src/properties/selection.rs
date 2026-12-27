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
    pub(super) bound: BTreeSet<String>,
    pub(super) shared: BTreeMap<String, Value>,
}

impl BimApp {
    pub(super) fn common_inputs(&mut self, model: &Model, ids: &[Id], object: &ObjectDefinition) -> Arc<Inputs> {
        let keep = self.palette_fields.current(&self.session.model, model, ids);
        if keep && let Some(data) = &self.palette_fields.inputs {
            return Arc::clone(data);
        }
        let access = model.input_rows(ids);
        let all = self.elements_json(model, ids);
        let mut shared = BTreeMap::new();
        let mut bound = BTreeSet::new();
        for p in object.parameters.iter().filter(|p| p.instance) {
            let name = p.name.as_str();
            let first = all.first().map_or(&Value::Null, |v| &v["values"][name]);
            if !first.is_null() && all.iter().skip(1).all(|v| &v["values"][name] == first) {
                shared.insert(p.name.clone(), first.clone());
            }
            if ids.iter().any(|id| {
                model.elements.get(*id).is_some_and(|e| openarchistudio_core::object::title_block::read_from(model, e, name).is_some())
            }) {
                bound.insert(p.name.clone());
            }
        }
        let data = Arc::new(Inputs { access, bound, shared });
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
