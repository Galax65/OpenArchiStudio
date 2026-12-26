//! What `object::annotation` has beside its part in `openarchistudio-parametric`.

use super::ObjectDefinition;
pub use openarchistudio_parametric::object::annotation::*;

impl crate::model::Model {
    /// The text type `name` the lettering of `object` is in: its own of that name, else the project's (an object made before
    /// objects had text types names the project's); none, where neither has it.
    pub fn text_type_in<'a>(&'a self, object: &'a ObjectDefinition, name: &str) -> Option<&'a crate::text::TextType> {
        object.text_types.get(name).or_else(|| self.text_types.get(name))
    }
}
