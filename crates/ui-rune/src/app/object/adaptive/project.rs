//! An adaptive component in a plan, as Revit places one (egui's `adaptive_place.rs`): with Component and an adaptive object in hand, each
//! click is the next adaptive point, on the level, and the last places the instance (`adaptive_place`, its frames the project's). The
//! points clicked so far are the chain `App::picked` already holds, so Escape and Backspace forget and give back as they do for any tool.
//! The object is the one the Type Selector picked, else the first the machine would place (`tooling::object_of`).
//!
//! Not here from egui: a click within 10 px of another adaptive instance's point snapping exactly onto it, and the grips of an adaptive
//! instance selected alone (a drag of one is `adaptive_move`): the project's grips are `grips.rs`, which only knows the ends of a line.

use openarchistudio_core::adaptive::Frame;
use openarchistudio_core::ids::Id;
use openarchistudio_core::model::Model;
use serde_json::{Map, Value, json};

use crate::app::App;
use crate::lang::tf;
use crate::tooling::{self, Kind, Spec};

/// How many adaptive points `object` has: what its instance is clicked with. None for an object that is not adaptive, or has no point.
fn adaptive_count(m: &Model, object: &str) -> Option<usize> {
    let d = m.objects.get(object)?.adaptive.as_ref()?;
    usize::try_from(d.next_number() - 1).ok().filter(|n| *n > 0)
}

impl App {
    /// A click of an object tool has just been picked: when the object it places is adaptive, the click is its next adaptive point. True when
    /// the click was taken so (the tool's machine is then not asked); false for any other tool or object.
    pub(in crate::app) fn adaptive_click(&mut self, spec: &Spec, level: Id) -> bool {
        let Kind::Object { kinds } = spec.kind else { return false };
        let m = &self.session.model;
        let Some((object, type_name)) = tooling::object_of(m, kinds) else { return false };
        // The type the Type Selector picked joins the params, as it does for any object tool.
        let mut named = json!({"object": object, "variant": type_name});
        self.bar.settings.feed_type(spec.id, m, &mut named);
        let (Some(object), Some(type_name)) = (named["object"].as_str(), named["variant"].as_str()) else { return false };
        let Some(n) = adaptive_count(m, object) else { return false };
        let (object, type_name) = (object.to_string(), type_name.to_string());
        let done = self.picked.len();
        if done < n {
            self.message =
                Some(tf("Adaptive point {} placed: click point {} of {}.", &[&done.to_string(), &(done + 1).to_string(), &n.to_string()]));
            self.reland();
            return true;
        }
        let height = self.session.model.elevation(level);
        let frames: Map<String, Value> =
            self.picked.iter().take(n).enumerate().map(|(k, p)| ((k + 1).to_string(), json!(Frame::at([p.0, p.1, height])))).collect();
        self.picked.clear();
        self.run(
            "adaptive_place",
            &json!({"object": object, "variant": type_name, "placements": [{"level": level, "adaptive": {"frames": frames}}]}),
        );
        self.reland();
        true
    }
}
