//! What `object::passed` has beside its part in `openarchistudio-parametric`.

pub use openarchistudio_parametric::object::passed::*;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Model;

    fn built(m: &Model, before: Option<&Model>) -> (usize, Result<(), String>) {
        BUILT.with(|n| n.set(0));
        let said = check(&m.objects, before.map(|b| &b.objects), &|k| m.materials.contains_key(k));
        (BUILT.with(std::cell::Cell::get), said)
    }

    /// A project of its own allocation, which no other test has checked.
    fn project() -> Model {
        let mut m = Model::new("t");
        let own: Objects = m.objects.iter().map(|(n, d)| (n.clone(), d.clone())).collect();
        m.objects = own.into();
        m
    }

    #[test]
    fn definitions_are_built_once_and_then_only_the_one_that_changed() {
        let first = project();
        let all = first.objects.len();
        assert!(all > 1);
        assert_eq!(built(&first, None), (all, Ok(())));
        assert_eq!(built(&first, None), (0, Ok(())));
        assert_eq!(built(&first.clone(), None), (0, Ok(())), "a copy holds the same definitions");
        let mut edited = first.clone();
        let name = edited.objects.keys().next().unwrap().clone();
        edited.objects.get_mut(&name).unwrap().localized_names.insert("en".into(), "Edited".into());
        assert_eq!(built(&edited, Some(&first)), (1, Ok(())));
        assert_eq!(built(&edited, None), (0, Ok(())));
        assert_eq!(built(&first, Some(&edited)), (0, Ok(())), "undo goes back to what passed");
    }

    #[test]
    fn a_definition_made_wrong_is_refused_after_the_project_passed() {
        let first = project();
        assert_eq!(built(&first, None).1, Ok(()));
        let mut wrong = first.clone();
        let (name, definition) = wrong.objects.iter_mut().next().unwrap();
        let name = name.clone();
        let twice = definition.parameters.first().cloned();
        definition.parameters.extend(twice);
        for before in [None, Some(&first)] {
            let error = built(&wrong, before).1.unwrap_err();
            assert!(error.starts_with(&format!("object `{name}`: ")), "{error}");
            assert_eq!(wrong.check().unwrap_err(), error, "it is never remembered as passed");
        }
    }

    #[test]
    fn a_material_taken_away_is_noticed_where_a_definition_names_it() {
        let mut m = project();
        assert_eq!(built(&m, None).1, Ok(()));
        let asked = passed(&m.objects, &|k| m.materials.contains_key(k)).unwrap();
        let used = asked.iter().find(|(_, had)| **had).map(|(k, _)| k.clone()).expect("a starter object names a material");
        m.materials.remove(&used);
        let (n, said) = built(&m, None);
        assert!(n > 0 && said.unwrap_err().contains(&used));
    }
}
