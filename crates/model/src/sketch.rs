//! What `sketch` has beside its part in `openarchistudio-parametric`.

use crate::geom::P2;
use crate::ids::Guid;
use crate::ids::Id;
use crate::model::Element;
use crate::model::MAX_COORD;
use crate::model::MAX_POINTS;
use crate::model::Model;
pub use openarchistudio_parametric::sketch::*;

/// The rings an element draws its outline with: a floor's, a ceiling's or a roof's boundary and its openings or courtyards
/// (what to call each kind), a shaft's boundary. Every list of rings an element holds is here: one left out is a list a
/// command can put a bow tie in.
fn rings_of(e: &Element) -> Option<Rings<'_>> {
    let (boundary, holes): (&[P2], Holes) = match e {
        Element::Floor(f) => (&f.boundary, vec![("opening", &f.openings)]),
        Element::Ceiling(c) => (&c.boundary, vec![("opening", &c.openings)]),
        Element::Roof(r) if r.extrusion.is_none() => (&r.boundary, vec![("courtyard", &r.courtyards), ("opening", &r.openings)]),
        Element::Shaft(s) => (&s.boundary, Vec::new()),
        _ => return None,
    };
    Some(Rings { boundary, holes })
}

impl Model {
    /// What a command must leave true of what it made or changed, which [`Model::check`] doesn't ask of the whole project
    /// because a file from before it (or an IFC file with a keyhole slab) may break it and still open: a floor's,
    /// ceiling's or roof's outline and each of its openings or courtyards, and a shaft's outline, that a command made or
    /// changed is simple, as the sketch of its edges solves: no edge across another or along it, none ending part way along
    /// one, no spike or keyhole. `before` is the project the command began with. The engine asks it after every command
    /// that is an undo step, but Insert from File.
    ///
    /// An outline that was as bad before passes: a move, copy, rotation or mirror of a floor a file holds with a bow tie or an
    /// edge half a millimetre long makes it no worse, so it is let by; what changes its shape, or makes a clean one bad, is
    /// refused ([`congruent`]). A copy is a new element, whose outline is judged against those of the elements the command was
    /// given (`ids` or `id` in `params`): a new floor drawn like a bad one the file holds is no copy of it. `command` is the
    /// id of the command that ran, which words what to change.
    pub fn check_edits(&self, before: &Model, command: &str, params: &serde_json::Value) -> Result<(), String> {
        let (mut work, given) = (0, given(before, params));
        // Only what the command changed can differ from what was there.
        let changed: Box<dyn Iterator<Item = (Id, &Element)>> = match self.changed_since(before) {
            crate::model::Changed::Ids(ids) => Box::new(ids.into_iter().filter_map(|id| Some((id, self.elements.get(id)?)))),
            crate::model::Changed::All => Box::new(self.elements.iter().map(|(id, e)| (*id, e))),
        };
        for (id, e) in changed {
            let Some(now) = rings_of(e) else { continue };
            if before.elements.get(id).and_then(rings_of).is_some_and(|was| was == now) {
                continue;
            }
            let Rings { boundary, holes } = now;
            let rings = std::iter::once(("boundary".to_string(), boundary)).chain(
                holes.iter().flat_map(|(what, list)| list.iter().enumerate().map(move |(i, h)| (format!("{what} {i}"), h.as_slice()))),
            );
            for (name, ring) in rings {
                // A ring of fewer than three points, or too many, or one of points that aren't numbers in range, is
                // `Model::check`'s to refuse.
                let numbers = ring.iter().all(|p| p.is_finite() && p.0.abs() <= MAX_COORD && p.1.abs() <= MAX_COORD);
                if !(3..=MAX_POINTS).contains(&ring.len()) || !numbers {
                    continue;
                }
                if let Err(problems) = solve(&lines_of(ring, &[]))
                    && !problems.iter().all(|p| matches!(p, Problem::NoArea { .. }))
                {
                    if was_as_bad(before, &given, id, e, ring, &mut work) {
                        continue;
                    }
                    let said = say(&problems, &|i| format!("edge {i}"));
                    // What to do about it depends on where it came from. One that is there is redrawn with `edit_boundary`, which edits
                    // everything but a roof's openings (a dormer's or given). A command that made it has nothing to redraw (the
                    // engine takes it back): it is told to give a simple one, or the mass it comes from to be redrawn.
                    let category = e.category();
                    return Err(match before.elements.get(id) {
                        Some(_) if matches!(e, Element::Roof(_)) && name.starts_with("opening") => {
                            // A dormer's opening is its width, height and position; `modify` is given the openings.
                            let dormer = if command == "dormer" { ", or change the dormer's width, height or position" } else { "" };
                            format!("{category} {id}: its {name} isn't a simple outline: {said}; give `modify` a simple `openings`{dormer}")
                        }
                        Some(_) => format!("{category} {id}: its {name} isn't a simple outline: {said}; redraw it with `edit_boundary`"),
                        None => format!("{category}: its {name} isn't a simple outline: {said}; {}", instead(self, e, params, &name)),
                    });
                }
            }
        }
        Ok(())
    }
}

/// What to say to whoever made `e`, in `m`, with the ring `name` that is not simple, by where it came from: the mass it was
/// made from, the `openings` or `courtyards` the command was given in `params` when `name` is one of those, the `boundary` or
/// `sketch` it was given, or (if it was given none of the four) the walls it was found in.
fn instead(m: &Model, e: &Element, params: &serde_json::Value, name: &str) -> String {
    let mass = e.params().and_then(|p| crate::massing::refs(p).first().copied()).and_then(|g| m.elements.id(g));
    if let Some(mass) = mass {
        return format!("it is the outline of mass {mass}, whose outline isn't simple: redraw the mass");
    }
    if let Some((_, rings)) = [("opening", "openings"), ("courtyard", "courtyards")].into_iter().find(|(one, _)| name.starts_with(one)) {
        return format!("give simple `{rings}`");
    }
    let given = ["boundary", "sketch", "openings", "courtyards"].iter().any(|k| params.get(k).is_some_and(|v| !v.is_null()));
    let say = "give a simple `boundary` or `sketch`";
    if given {
        say.into()
    } else {
        format!("{say} (walls, or boxes of walls, that touch at a corner enclose no simple outline of their own)")
    }
}

/// The elements of `before` that `params` names in `ids` or `id`, by id or GUID: what a copy is made of.
fn given(before: &Model, params: &serde_json::Value) -> Vec<Id> {
    let ids = params.get("ids").and_then(serde_json::Value::as_array).into_iter().flatten().take(MAX_POINTS);
    ids.chain(params.get("id"))
        .filter_map(|v| serde_json::from_value::<Guid>(v.clone()).ok())
        .filter_map(|g| before.elements.id(g))
        .collect()
}

/// Whether `ring`, of `e` (element `id`), is a ring the project held before the command that is as bad as it is: the same
/// element's, or (a copy is a new element) that of an element of its kind the command was `given`, moved, turned or mirrored.
fn was_as_bad(before: &Model, given: &[Id], id: Id, e: &Element, ring: &[P2], work: &mut usize) -> bool {
    let pool: Vec<&Element> = match before.elements.get(id) {
        Some(was) if was.category() == e.category() => vec![was],
        Some(_) => return false,
        None => given.iter().filter_map(|g| before.elements.get(*g)).filter(|was| was.category() == e.category()).collect(),
    };
    pool.into_iter()
        .filter_map(rings_of)
        .flat_map(|r| std::iter::once(r.boundary).chain(r.holes.into_iter().flat_map(|(_, list)| list.iter().map(Vec::as_slice))))
        .any(|was| congruent(was, ring, work))
}
