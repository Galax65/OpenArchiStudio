//! Cut bodies kept by what they were cut from, not by the state of the project: an edit elsewhere leaves a cut as it was, and the
//! few hundred cut railings and trays of an imported project took a plan twenty seconds to cut again after every one.

use crate::component_geometry::Key;
use crate::model::Material;
use crate::model::Model;
use crate::model::Types;
use crate::object::ObjectDefinition;
use crate::object::Piece;
use crate::shared::Identity;
use crate::view3d::P3;
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::hash::DefaultHasher;
use std::hash::Hash;
use std::hash::Hasher;
use std::sync::Arc;
use std::sync::Mutex;

/// What a cut is made of: the body before it, by its key, and a print of where it stands and of the solids taken from it.
type Of = (Key, Print);

/// Two hashes of the same values, each begun otherwise: no two cuts of a project share both.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct Print(u64, u64);

/// A [`Print`] being made.
pub(crate) struct Printer(DefaultHasher, DefaultHasher);

impl Printer {
    pub(crate) fn new() -> Printer {
        let (a, mut b) = (DefaultHasher::new(), DefaultHasher::new());
        b.write_u64(0x9e37_79b9_7f4a_7c15);
        Printer(a, b)
    }

    pub(crate) fn add(&mut self, value: &impl Hash) {
        value.hash(&mut self.0);
        value.hash(&mut self.1);
    }

    /// The points' coordinates, to the last bit.
    pub(crate) fn points<'a>(&mut self, points: impl Iterator<Item = &'a P3>) {
        for v in points.flatten() {
            self.0.write_u64(v.to_bits());
            self.1.write_u64(v.to_bits());
        }
    }

    pub(crate) fn print(&self) -> Print {
        Print(self.0.finish(), self.1.finish())
    }
}

/// The most bytes of cut bodies kept; past that the half asked for the longest ago is let go.
const BYTES: usize = 256 << 20;

/// The library the bodies were made with: their keys name objects, types and materials, which say what those are.
struct Library {
    materials: Identity<BTreeMap<String, Material>>,
    types: Identity<Types>,
    objects: Identity<BTreeMap<String, ObjectDefinition>>,
}

impl Library {
    fn of(m: &Model) -> Library {
        Library { materials: m.materials.identity(), types: m.types.identity(), objects: m.objects.identity() }
    }

    fn is_of(&self, m: &Model) -> bool {
        self.materials.is_of(&m.materials) && self.types.is_of(&m.types) && self.objects.is_of(&m.objects)
    }
}

/// A body kept, with its bytes and when it was last asked for.
struct Kept {
    body: Arc<Vec<Piece>>,
    bytes: usize,
    asked: u64,
}

#[derive(Default)]
struct Bodies {
    library: Option<Library>,
    kept: HashMap<Of, Kept>,
    bytes: usize,
    clock: u64,
}

/// The cut bodies of a model and its copies.
#[derive(Clone, Default)]
pub(crate) struct CutBodies(Arc<Mutex<Bodies>>);

/// What `body` takes, about.
pub(crate) fn bytes(body: &[Piece]) -> usize {
    body.iter().map(|p| 72 * p.tris.len() + 16 * (p.outline.len() + p.holes.iter().map(Vec::len).sum::<usize>()) + 160).sum()
}

impl CutBodies {
    /// The body cut of `of`, if it is kept.
    pub(crate) fn get(&self, m: &Model, of: &Of) -> Option<Arc<Vec<Piece>>> {
        let mut bodies = self.0.lock().ok()?;
        if !bodies.library.as_ref().is_some_and(|l| l.is_of(m)) {
            return None;
        }
        bodies.clock += 1;
        let now = bodies.clock;
        let kept = bodies.kept.get_mut(of)?;
        kept.asked = now;
        Some(Arc::clone(&kept.body))
    }

    pub(crate) fn keep(&self, m: &Model, of: Of, body: &Arc<Vec<Piece>>) {
        let Ok(mut bodies) = self.0.lock() else { return };
        if !bodies.library.as_ref().is_some_and(|l| l.is_of(m)) {
            *bodies = Bodies { library: Some(Library::of(m)), ..Bodies::default() };
        }
        let bytes = bytes(body);
        if bytes > BYTES {
            return;
        }
        if bodies.bytes + bytes > BYTES {
            bodies.let_go();
        }
        bodies.clock += 1;
        let asked = bodies.clock;
        bodies.bytes += bytes;
        if let Some(was) = bodies.kept.insert(of, Kept { body: Arc::clone(body), bytes, asked }) {
            bodies.bytes -= was.bytes;
        }
    }
}

impl Bodies {
    /// The half asked for the longest ago let go.
    fn let_go(&mut self) {
        let mut asked: Vec<u64> = self.kept.values().map(|k| k.asked).collect();
        let middle = asked.len() / 2;
        if middle < asked.len() {
            let (_, &mut from, _) = asked.select_nth_unstable(middle);
            self.kept.retain(|_, k| k.asked > from);
        }
        self.bytes = self.kept.values().map(|k| k.bytes).sum();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_print_tells_values_and_points_apart() {
        let of = |n: u64, p: P3| {
            let mut print = Printer::new();
            print.add(&n);
            print.points([p].iter());
            print.print()
        };
        assert_eq!(of(1, [1., 2., 3.]), of(1, [1., 2., 3.]));
        assert_ne!(of(1, [1., 2., 3.]), of(2, [1., 2., 3.]));
        assert_ne!(of(1, [1., 2., 3.]), of(1, [1., 2., 3. + 1e-15 * 4.]));
        let p = of(1, [1., 2., 3.]);
        assert_ne!(p.0, p.1, "two hashes, not one twice");
    }

    #[test]
    fn the_bodies_kept_the_longest_ago_go_first_and_a_changed_library_lets_all_go() {
        let mut m = Model::new("Cuts");
        let of = |n: u64| {
            let mut print = Printer::new();
            print.add(&n);
            (("Object".to_string(), "Type".to_string(), false, String::new()), print.print())
        };
        let kept = CutBodies::default();
        let body = Arc::new(Vec::new());
        for n in 0..10 {
            kept.keep(&m, of(n), &body);
        }
        assert!(kept.get(&m, &of(0)).is_some());
        if let Ok(mut bodies) = kept.0.lock() {
            bodies.let_go();
        }
        assert!(kept.get(&m, &of(0)).is_some(), "asked for last");
        assert!(kept.get(&m, &of(1)).is_none());
        assert!(kept.get(&m, &of(9)).is_some());
        m.materials.insert("Another".into(), Default::default());
        assert!(kept.get(&m, &of(9)).is_none(), "the materials changed");
    }
}
