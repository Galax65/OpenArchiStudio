//! Candidate contacts after moving or creating a column. This index uses
//! only unconstrained bodies. Asking for an evaluated solid here would
//! follow the column back through the very same wall or slab.

use super::cutter;
use super::joins_automatically;
use super::plan_box;
use crate::geom;
use crate::geom::P2;
use crate::ids::Guid;
use crate::ids::Id;
use crate::model::Element;
use crate::model::Model;
use std::collections::BTreeMap;

#[derive(Default)]
pub struct ColumnContacts {
    by_host: BTreeMap<Id, Vec<Guid>>,
    by_column: BTreeMap<Id, Vec<Id>>,
}

impl ColumnContacts {
    pub(crate) fn for_model(m: &Model) -> Self {
        let mut pairs = Self::default();
        let db = m.lookup();
        let reach = m.types.wall.values().map(|t| t.thickness).fold(0., f64::max);
        for id in db.rare("column").chain(db.rare("structuralcolumn")) {
            let g = m.guid(id);
            let Some((ring, lo, hi)) = cutter(m, g) else { continue };
            let Some(b) = plan_box(ring.iter().copied()) else { continue };
            let walls = db.walls_near_at(&[(b, lo, hi)], reach);
            for host in walls.into_iter().chain(db.floors_overlapping(b)) {
                let Some(e) = m.elements.get(host).filter(|e| joins_automatically(e)) else { continue };
                let (saved, explicit) = match e {
                    Element::Wall(w) => (&w.contacts, &w.solid_cuts),
                    Element::Floor(f) if f.shape.is_empty() && f.upward_cuts.is_empty() => (&f.contacts, &f.solid_cuts),
                    _ => continue,
                };
                if saved.contains(&g) || explicit.contains(&g) {
                    continue;
                }
                let intersects = |outline: &[P2]| {
                    let Some([l, bottom, r, top]) = plan_box(outline.iter().copied()) else { return false };
                    b[0] < r
                        && b[1] < top
                        && b[2] > l
                        && b[3] > bottom
                        && geom::partition_convex(outline, &ring).1.is_some_and(|p| geom::area(&p).abs() > 1e-6)
                };
                match e {
                    Element::Wall(_) => {
                        let Some((outline, base, top)) = cutter(m, m.guid(host)) else { continue };
                        if hi <= base + 1e-5 || lo >= top - 1e-5 || !intersects(&outline) {
                            continue;
                        }
                    }
                    Element::Floor(f) => {
                        let top = m.floor_top(f);
                        let depth = m.floor_depth(f);
                        if ring.iter().all(|&p| hi <= top.at(p) - depth + 1e-5)
                            || ring.iter().all(|&p| lo >= top.at(p) - 1e-5)
                            || !intersects(&f.boundary)
                        {
                            continue;
                        }
                    }
                    _ => continue,
                }
                pairs.by_host.entry(host).or_default().push(g);
                pairs.by_column.entry(id).or_default().push(host);
            }
        }
        // Traversal order must survive a change of numeric ids.
        for cols in pairs.by_host.values_mut() {
            cols.sort_unstable();
        }
        for hosts in pairs.by_column.values_mut() {
            hosts.sort_by_key(|&host| m.guid(host));
        }
        pairs
    }

    pub(crate) fn columns(&self, host: Id) -> &[Guid] {
        self.by_host.get(&host).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn hosts(&self, column: Id) -> &[Id] {
        self.by_column.get(&column).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn floor_id(&self, m: &Model, f: &crate::model::Floor) -> Option<Id> {
        self.by_host.keys().copied().find(|&id| matches!(m.elements.get(id), Some(Element::Floor(x)) if std::ptr::eq(x, f)))
    }
}
