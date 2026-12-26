//! What `import` has beside its part in `openarchistudio-exchange`.

pub use openarchistudio_exchange::import::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bodies_read_ahead_on_every_core_make_the_model_reading_them_one_by_one_makes() {
        // Twenty storeys, several batches of walls and of rooms; and three, less than a batch of anything.
        for m in [crate::sample::highrise(20).unwrap(), crate::sample::highrise(3).unwrap()] {
            let text = crate::ifc::export(&m);
            let ahead = ifc(text.as_bytes(), "t").unwrap();
            ONE_BY_ONE.with(|c| c.set(true));
            let mut one = ifc(text.as_bytes(), "t").unwrap();
            ONE_BY_ONE.with(|c| c.set(false));
            // A project's own number is drawn at random as it is made.
            one.model.uid = ahead.model.uid;
            assert!(ahead.model.elements.len() > AHEAD || m.elements.len() < AHEAD, "{}", ahead.model.elements.len());
            assert_eq!(ahead.skipped, one.skipped);
            assert!(ahead.model == one.model, "the same model either way");
        }
    }
}
