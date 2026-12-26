//! Rooms' boundaries for one look at a model: what a plan, a schedule, `inspect` or an IFC export asks of many rooms.
//!
//! A room's boundary is the smallest loop of its level's room-bounding lines around its point, less the islands inside it
//! ([`geom::region_in`]). Finding those lines takes each bounding wall's joins, and arranging them into loops is the costly
//! part; both are the same for every room of a level. [`Rooms`] does them once a level and a measure, keeps the plan with
//! the model's [`crate::derived::Derived`], and finds the walls' joins through a plan index ([`walls::Index`]) rather than
//! among every wall of the project. What it keeps of the model is keyed by the elements' state; a command's copy of the model
//! makes it again rather than bringing it up to date.

use crate::geom;
use crate::geom::P2;
use crate::geom::Region;
use crate::ids::Changed;
use crate::model::Ceiling;
use crate::model::Element;
use crate::model::Finish;
use crate::model::Floor;
use crate::model::Guid;
use crate::model::Id;
use crate::model::Model;
use crate::model::Part;
use crate::model::Room;
use crate::model::RoomArea;
use crate::model::RoomType;
use crate::model::TOL;
use crate::model::Unbound;
use crate::model::WallArea;
use crate::model::region_holds;
use crate::walls::Index;
use std::cell::OnceCell;
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

/// What a level's rooms are found among, at one measure.
pub struct Plan {
    /// The loops its room-bounding lines make.
    faces: geom::Faces,
    /// At the finish faces, its bounding walls' outlines, by id, and their boxes: a point in one is in a wall, not a room.
    walls: Vec<(Id, Vec<P2>, [f64; 4])>,
}

/// A level's rooms, in order of id.
type Placed<'a> = Rc<Vec<(Id, &'a Room)>>;

/// The boundaries of a model's rooms, each level's found once for the model.
pub struct Rooms<'a> {
    m: &'a Model,
    index: OnceCell<Index>,
    /// The plans this look asked for, shared with the model's derived answers.
    plans: RefCell<HashMap<(Guid, RoomArea, WallArea), Arc<Plan>>>,
    /// Each level's rooms, in order of id.
    placed: RefCell<HashMap<Guid, Placed<'a>>>,
    /// Each room's boundary at its walls' centre lines, found once: what [`Rooms::room_at`] asks of many points.
    regions: RefCell<HashMap<Id, Option<Rc<Region>>>>,
    /// The bars of the model by what they are marked among, found once and only when a bar is asked about.
    takeoff: OnceCell<crate::steel::Bars>,
    /// What a member's quantities look at of the others (the columns a beam meets), found once and only when a member is asked about.
    quantities: OnceCell<crate::quantities::Index>,
}

impl<'a> Rooms<'a> {
    pub fn new(m: &'a Model) -> Self {
        Rooms {
            m,
            index: OnceCell::new(),
            plans: RefCell::new(HashMap::new()),
            placed: RefCell::new(HashMap::new()),
            regions: RefCell::new(HashMap::new()),
            takeoff: OnceCell::new(),
            quantities: OnceCell::new(),
        }
    }

    /// The bars of the model by what they are marked among ([`crate::steel::Bars`]): found by one look at every element, the first time.
    pub fn takeoff(&self) -> &crate::steel::Bars {
        self.takeoff.get_or_init(|| crate::steel::Bars::new(self.m))
    }

    /// What a member's quantities look at of the others ([`crate::quantities::Index`]): found by one look at every element, the first time.
    pub fn quantities(&self) -> &crate::quantities::Index {
        self.quantities.get_or_init(|| crate::quantities::Index::new(self.m))
    }

    pub fn plan(&self, level: Guid, at: RoomArea) -> Arc<Plan> {
        let key = (level, at, self.m.room_area_default);
        if let Some(plan) = self.plans.borrow().get(&key) {
            return Arc::clone(plan);
        }
        let made = self.m.derived.room_plan(&self.m.elements, key, || self.find_plan(level, at));
        self.plans.borrow_mut().insert(key, Arc::clone(&made));
        made
    }

    /// The plan itself: the walls' joins and the loops their lines make, found for `level` at `at`.
    fn find_plan(&self, level: Guid, at: RoomArea) -> Plan {
        // The walls' joins through the model's lookup when it is made (its tiles and heights), else an index of every wall.
        let m = self.m;
        let index = match m.derived.made(&m.elements) {
            Some(_) => None,
            None => Some(self.index.get_or_init(|| Index::new(m))),
        };
        // Each room-bounding wall measured at its finish, its outline found on its own, on every core: a point in one is in
        // a wall, not a room, and its faces close the rooms around it.
        let walls: Vec<(Id, Vec<P2>)> = match at {
            RoomArea::Centre => Vec::new(),
            RoomArea::Finish | RoomArea::Wall => m.room_rings_in(level, at, index),
        };
        let lines = match at {
            RoomArea::Finish => {
                let mut lines: Vec<(P2, P2)> = walls.iter().flat_map(|(_, ring)| geom::ring_edges(ring)).collect();
                lines.extend(m.separators(level));
                for o in m.bounding_columns(level) {
                    lines.extend(geom::ring_edges(&o));
                }
                lines
            }
            // A centre line for a wall measured there, a finish face for one measured at its finish; the columns' faces
            // and the separators are among them.
            RoomArea::Centre | RoomArea::Wall => m.room_lines_in(level, at, index),
        };
        let walls = walls.into_iter().map(|(id, ring)| {
            let b = geom::ring_box(&ring, 1.0);
            (id, ring, b)
        });
        Plan { faces: geom::Faces::new(geom::faces(&lines, TOL)), walls: walls.collect() }
    }

    /// Room `r`'s boundary where the project measures rooms; `None` when it isn't enclosed.
    pub fn region(&self, r: &Room) -> Option<Region> {
        self.region_at(r, self.m.room_area)
    }

    /// What room `r` covers in plan ([`Model::room_outline`]), for asking of many rooms.
    pub fn outline(&self, r: &Room) -> (Vec<P2>, bool) {
        match self.region(r) {
            Some(g) => (g.outer, true),
            None => (crate::model::unbounded_square(r.point), false),
        }
    }

    /// Room `r`'s boundary measured at `at`.
    pub fn region_at(&self, r: &Room, at: RoomArea) -> Option<Region> {
        self.bound(r, at).ok()
    }

    /// Room `r`'s boundary measured at `at`, or why it has none ([`Model::room_bound`]): a frozen room's, the one it keeps;
    /// else the loop round its point, unless its point is in a wall or a room placed before it has the space.
    pub fn bound(&self, r: &Room, at: RoomArea) -> Result<Region, Unbound> {
        if let Some(k) = &r.kept {
            return k.at(at).cloned().ok_or(Unbound::NotEnclosed);
        }
        let plan = self.plan(r.level, at);
        if plan.walls.iter().any(|(_, ring, b)| in_box(b, r.point) && geom::contains(ring, r.point)) {
            return Err(Unbound::NotEnclosed);
        }
        let g = plan.faces.region_in(r.point, TOL).ok_or(Unbound::NotEnclosed)?;
        self.before(r, &g).map_or(Ok(g), |id| Err(Unbound::Shared(id)))
    }

    /// The room on `r`'s level placed before it (of a lower id; any, for a room not in the model) whose point lies in `g`
    /// ([`Model::room_before`]).
    pub fn before(&self, r: &Room, g: &Region) -> Option<Id> {
        let rooms = self.placed(r.level);
        let me = rooms.iter().find(|(_, o)| std::ptr::eq(*o, r)).map(|(id, _)| *id);
        let m = self.m;
        // A point out of the region's box isn't in it.
        let b = geom::ring_box(&g.outer, 1.0);
        rooms
            .iter()
            .take_while(|(id, _)| me.is_none_or(|me| *id < me))
            .find(|(_, o)| in_box(&b, o.point) && m.same(o.level, r.level) && region_holds(g, o.point))
            .map(|(id, _)| *id)
    }

    /// The room on `level` whose boundary at its walls' centre lines holds `point`, the first by id; none where no enclosed
    /// room does. Which room a point is in doesn't follow where the project measures rooms' areas, as in Revit: a point inside
    /// a wall is in the room on its side of the wall's centre line, so a device on a wall's face counts in that room.
    pub fn room_at(&self, level: Guid, point: P2) -> Option<Id> {
        let rooms = self.placed(level);
        rooms.iter().find(|(id, r)| self.cached_region(*id, r).is_some_and(|g| region_holds(&g, point))).map(|(id, _)| *id)
    }

    /// The room on `level` whose volume holds `point`, the first by id: its boundary in plan, as [`Rooms::room_at`], and its
    /// height from its bottom up to its top ([`Model::room_span`]), each end included.
    pub fn room_holding(&self, level: Guid, [x, y, z]: [f64; 3]) -> Option<Id> {
        let rooms = self.placed(level);
        let within = |r: &Room| {
            let (bottom, top) = self.m.room_span(r);
            bottom - TOL <= z && z <= top + TOL
        };
        rooms.iter().find(|(id, r)| within(r) && self.cached_region(*id, r).is_some_and(|g| region_holds(&g, P2(x, y)))).map(|(id, _)| *id)
    }

    /// The room component `c` is in: the one on its level whose volume holds its object's room calculation point, placed
    /// where it stands ([`Model::component_room_point`]); its insertion point's where its object has none. A point over a
    /// room's top or under its bottom (a ceiling luminaire hung above it, a component raised to a mezzanine) is not in it.
    pub fn component(&self, c: &crate::model::Component) -> Option<Id> {
        self.room_holding(c.level, self.m.component_room_point(c))
    }

    fn cached_region(&self, id: Id, r: &Room) -> Option<Rc<Region>> {
        if let Some(g) = self.regions.borrow().get(&id) {
            return g.clone();
        }
        let g = self.region_at(r, RoomArea::Centre).map(Rc::new);
        self.regions.borrow_mut().insert(id, g.clone());
        g
    }

    /// The rooms on `level`, in order of id: what points at it, from the lookup when it is made, else among every element.
    pub fn placed(&self, level: Guid) -> Placed<'a> {
        if let Some(rooms) = self.placed.borrow().get(&level) {
            return Rc::clone(rooms);
        }
        let m = self.m;
        let room = |id: Id| match m.elements.get(id) {
            Some(Element::Room(o)) if m.same(o.level, level) => Some((id, o)),
            _ => None,
        };
        let rooms: Vec<(Id, &'a Room)> = match m.derived.made(&m.elements) {
            Some(look) => {
                let ids: std::collections::BTreeSet<Id> = look.referrers(&level).collect();
                ids.into_iter().filter_map(room).collect()
            }
            None => m.elements.keys().filter_map(|id| room(*id)).collect(),
        };
        let rooms = Rc::new(rooms);
        self.placed.borrow_mut().insert(level, Rc::clone(&rooms));
        rooms
    }

    /// The loop of `level`'s room-bounding lines, measured at `at`, around `point`, less its islands, whether or not the point
    /// lies in a wall: what a plan's room label measures.
    pub fn loop_at(&self, level: Guid, at: RoomArea, point: P2) -> Option<Region> {
        self.plan(level, at).faces.region_in(point, TOL)
    }

    /// The room-bounding wall whose body room `r`'s point lies in, measured at `at` (only the finish faces close a wall's
    /// body into a loop of its own, so a wall measured at its centre line has no body to hold the point).
    pub fn holding(&self, r: &Room, at: RoomArea) -> Option<Id> {
        if at == RoomArea::Centre {
            return None;
        }
        self.plan(r.level, at).walls.iter().find(|(_, ring, b)| in_box(b, r.point) && geom::contains(ring, r.point)).map(|(id, _, _)| *id)
    }
}

/// Whether `p` lies in box `b`, `[x0, y0, x1, y1]`, edges included.
fn in_box(b: &[f64; 4], p: P2) -> bool {
    b[0] <= p.0 && p.0 <= b[2] && b[1] <= p.1 && p.1 <= b[3]
}

// ---------- a room's own floor and ceiling ----------
//
// A room whose type names a floor type or a ceiling type has one of its own, which follows the room's boundary at the
// walls' faces, wherever the project measures rooms. The room is the one source: its boundary is found once and written
// to both. They keep that outline as any floor and ceiling do, so plans, sections, the 3D view, schedules and IFC read it
// with no room found; `follow` brings it up to date after each command, on the levels the command changed only.

/// One of the changes `follow` makes, found while the model is borrowed and made after.
pub enum Edit {
    /// The element at this id as it is now.
    Put(Id, Element),
    /// A floor or a ceiling made for this room.
    Make(Id, Part, Element),
    /// This room's link to its floor or its ceiling.
    Link(Id, Part, Finish),
    /// A floor or a ceiling its room's type no longer asks for.
    Remove(Id),
}

pub fn finishes(m: &Model) -> bool {
    m.types.room.values().any(RoomType::finishes)
}

/// The levels whose rooms' boundaries, or whose rooms' floors and ceilings, the change from `before` to `m` may have
/// touched; none, every level.
pub fn dirty_levels(m: &Model, before: &Model) -> Option<BTreeSet<Guid>> {
    // What a boundary at the faces is made of, besides the elements: how thick the walls are and how wide the columns;
    // and what a room's finishes are, its type.
    let (t, u) = (&*m.types, &*before.types);
    if !std::ptr::eq(t, u) && (t.wall != u.wall || t.column != u.column || t.structural_column != u.structural_column || t.room != u.room) {
        return None;
    }
    let Changed::Ids(ids) = m.elements.changed_since(&before.elements) else { return None };
    let levels: Vec<Guid> = m.levels().into_iter().map(|(id, _)| m.guid(id)).collect();
    let mut dirty = BTreeSet::new();
    for id in ids {
        for of in [before, m] {
            let Some(e) = of.elements.get(id) else { continue };
            let plane = |l: &Guid| of.elevation(*l) + of.level(*l).map_or(crate::model::CUT_HEIGHT, |x| x.computation_height);
            match e {
                // A level moved changes which walls bound which rooms.
                Element::Level(_) => return None,
                Element::Wall(w) => dirty.extend(levels.iter().filter(|l| of.bounding(w, **l))),
                Element::Column(c) | Element::StructuralColumn(c) => {
                    let (bottom, top) = of.span(c.level, c.base_offset, c.top_level, c.height);
                    dirty.extend(levels.iter().filter(|l| (bottom..top).contains(&plane(l))));
                }
                Element::RoomSeparator(rs) => {
                    dirty.insert(rs.level);
                }
                Element::Room(r) => {
                    dirty.insert(r.level);
                }
                // A floor or a ceiling: its room's, when it is one's; and a wall attached to a floor or a roof is as tall
                // as that lets it be.
                Element::Floor(_) | Element::Ceiling(_) | Element::Roof(_) => {
                    let Some(g) = of.elements.guid(id) else { continue };
                    for other in of.lookup().referrers(&g) {
                        match of.elements.get(other) {
                            Some(Element::Room(r)) => {
                                dirty.insert(r.level);
                            }
                            Some(Element::Wall(w)) => dirty.extend(levels.iter().filter(|l| of.bounding(w, **l))),
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
    }
    Some(dirty)
}

/// A room's boundary as a floor's or a ceiling's outline and openings: its corners to the micron, each ring from its
/// south-west corner, so that the same boundary is the same points however its lines were arranged; none when a ring
/// isn't a simple outline (walls that meet at a point pinch one), which a floor can't be.
pub fn outline(g: &Region) -> Option<(Vec<P2>, Vec<Vec<P2>>)> {
    let outer = crate::commands::tidy(&g.outer);
    let holes: Vec<Vec<P2>> = g.holes.iter().map(|h| crate::commands::tidy(&h.iter().rev().copied().collect::<Vec<P2>>())).collect();
    let simple = |ring: &Vec<P2>| {
        ring.len() >= 3 && crate::sketch::solve(&crate::sketch::lines_of(ring, &[])).is_ok_and(|profile| profile.area() > 0.0)
    };
    (simple(&outer) && holes.iter().all(simple)).then_some((outer, holes))
}

/// A floor or a ceiling for room `r`, of type `ty`, `offset` from its level, in the room's phases and design option.
pub fn made(r: &Room, part: Part, ty: &str, offset: f64, boundary: Vec<P2>, openings: Vec<Vec<P2>>) -> Element {
    let params = [crate::phasing::CREATED, crate::phasing::DEMOLISHED, crate::phasing::OPTION]
        .into_iter()
        .filter_map(|k| Some((k.to_string(), r.params.get(k)?.clone())))
        .collect();
    match part {
        Part::Floor => Element::Floor(Floor {
            home_plan_only: false,
            imported: None,
            type_name: ty.into(),
            level: r.level,
            boundary,
            openings,
            offset,
            slope: 0.0,
            arrow: None,
            structural: false,
            pattern_origin: P2(0.0, 0.0),
            pattern_angle: 0.0,
            sketch: Vec::new(),
            shape: Default::default(),
            framing: None,
            framing_angle: None,
            contacts: Vec::new(),
            solid_cuts: Vec::new(),
            upward_cuts: Vec::new(),
            params,
        }),
        Part::Ceiling => Element::Ceiling(Ceiling {
            imported: None,
            type_name: ty.into(),
            level: r.level,
            boundary,
            openings,
            offset,
            sketch: Vec::new(),
            params,
        }),
    }
}

impl Model {
    /// The room a floor or a ceiling is the own one of, and which of the two it is: the room it follows.
    pub fn finish_of(&self, k: impl crate::ids::Key) -> Option<(Id, Part)> {
        let g = self.elements.guid(k)?;
        let part = match self.elements.get(g)? {
            Element::Floor(_) => Part::Floor,
            Element::Ceiling(_) => Part::Ceiling,
            _ => return None,
        };
        self.lookup()
            .referrers(&g)
            .find(|id| matches!(self.elements.get(*id), Some(Element::Room(r)) if r.finish(part) == Finish::Connected(g)))
            .map(|id| (id, part))
    }
}
