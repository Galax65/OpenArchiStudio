//! AC27 project layers, layer combinations and the view-specific visibility they drive.
use super::*;
use crate::project_layers::{Combination, Layer};

fn attribute(v: Data<'_>, at: usize) -> Result<(String, u32, usize)> {
    let name = v.text(at)?;
    let index = at + 6 + 2 * v.int(at)?;
    let key = u32::try_from(v.int(index)?).map_err(|_| "layer index")?;
    require(key > 0, "invalid attribute index")?;
    Ok((name, key, index))
}

fn unique(mut name: String, used: &mut HashSet<String>) -> String {
    let original = name.clone();
    let mut i = 1;
    while !used.insert(name.trim().to_lowercase()) {
        i += 1;
        name = format!("{original} ({i})");
    }
    name
}

impl Project<'_> {
    pub(super) fn project_layers(&mut self) -> Result<HashMap<Id, u32>> {
        let db = self.db;
        let m = self.session.model_mut();
        let c = &mut m.project_layers.catalogue;
        let mut keys = HashMap::new();
        let mut used: HashSet<_> = c.layers.values().map(|l| l.name.trim().to_lowercase()).collect();
        for &id in db.ids("layer") {
            self.progress.check()?;
            let Ok((name, key, index)) = attribute(db.get(id), 55) else {
                self.report.skip("layer", id, "attribute");
                continue;
            };
            let Some(target) = key.checked_add(12) else {
                self.report.skip("layer", id, "index overflow");
                continue;
            };
            if keys.insert(key, target).is_some() {
                self.report.skip("layer", id, "duplicate index");
                continue;
            }
            // The product's always available layer has a control character as its stored name.
            let name = if name.trim().is_empty() || name.chars().any(char::is_control) { format!("Layer {key}") } else { name };
            if let Ok(group) = db.get(id).int(index + 33)
                && let Some(base) = c.combinations.get_mut(&0)
            {
                base.set_intersection_group(target, group as u32);
            }
            c.layers.insert(target, Layer { name: unique(name, &mut used), folder: "PLN".into() });
        }
        let mut used: HashSet<_> = c.combinations.values().map(|l| l.name.trim().to_lowercase()).collect();
        let mut names = HashMap::new();
        let mut custom = HashMap::new();
        let mut tables = HashMap::new();
        let mut combinations = db.ids("layer-combination").to_vec();
        // Resolve named attributes first. Local snapshots have neither a
        // public name nor an attribute index and refer to a single view.
        combinations.sort_unstable_by_key(|&id| (db.get(id).int(59) == Ok(0), id));
        for id in combinations {
            self.progress.check()?;
            let v = db.get(id);
            let parse = || -> Result<_> {
                let local = v.int(59)? == 0 && v.int(65)? == 0;
                let mut table = None;
                let (name, key, index, owner) = if local {
                    let settings = db.one(v, "view-layers")?;
                    let options = db.one(settings, "view-options")?;
                    let view = db.one(options, "view-source")?;
                    let owner = db.link(view, "saved-view").ok().map(native_guid);
                    if owner.is_none() {
                        // A report window points to a scheme through its database.
                        // Match the scheme's internal ID, independent of title or row order.
                        table = db
                            .one(view, "window-state")
                            .ok()
                            .and_then(|state| db.one(state, "schedule-db").ok())
                            .and_then(|table| {
                                ["schedule-scheme", "component-scheme", "surface-scheme"]
                                    .into_iter()
                                    .find_map(|role| db.one(table, role).ok())
                            })
                            .and_then(|scheme| Some((scheme.id(49).ok()?, scheme.text(81).ok()?)));
                    }
                    let label = m
                        .browser
                        .sources
                        .iter()
                        .find(|s| Some(s.id) == owner)
                        .map(|s| s.name.clone())
                        .or_else(|| table.as_ref().map(|(_, label)| label.clone()))
                        .unwrap_or_else(|| format!("{:08x}", id >> 96));
                    let next =
                        c.combinations.keys().next_back().copied().unwrap_or_default().checked_add(1).ok_or("combination overflow")?;
                    (format!("PLN · {label}"), next, 65, owner)
                } else {
                    let (name, key, index) = attribute(v, 59)?;
                    (name, key.checked_add(5).ok_or("combination overflow")?, index, None)
                };
                require(!name.trim().is_empty(), "empty layer combination")?;
                let count = v.int(index + 35)?;
                let start = index + 41;
                v.bytes(start, count.checked_mul(13).ok_or("layer list overflow")?)?;
                let mut combo = Combination::default();
                let mut partial = false;
                for i in 0..count {
                    let p = start + 13 * i;
                    let Some(&k) = keys.get(&(v.int(p)? as u32)) else {
                        partial = true;
                        continue;
                    };
                    if v.byte(p + 4)? == 1 {
                        combo.hidden.insert(k);
                    }
                    if v.byte(p + 5)? == 1 {
                        combo.locked.insert(k);
                    }
                    match v.byte(p + 6)? {
                        1 => {
                            combo.wireframe.insert(k);
                        }
                        0 => {}
                        _ => partial = true,
                    }
                    combo.set_intersection_group(k, v.int(p + 7)? as u32);
                }
                Ok((name, key, combo, partial, local, owner, table))
            };
            match parse() {
                Ok((name, key, mut combo, partial, local, owner, table)) if !c.combinations.contains_key(&key) => {
                    if let Some(view) = owner {
                        custom.insert(view, key);
                    } else if let Some((scheme, _)) = table {
                        tables.insert(scheme, key);
                    } else if local {
                        self.report.partial(id, "layer snapshot without a public view");
                    } else {
                        names.insert(name.clone(), key);
                    }
                    combo.name = unique(name, &mut used);
                    c.combinations.insert(key, combo);
                    if partial {
                        self.report.partial(id, "invalid layer display mode or missing layer");
                    }
                }
                Ok(_) => self.report.skip("layer combination", id, "duplicate index"),
                Err(e) => self.report.skip("layer combination", id, &e),
            }
        }
        for source in &mut m.browser.sources {
            if let Some(&key) = custom.get(&source.id).or_else(|| names.get(&source.layers)) {
                if source.layers.is_empty() {
                    source.layers = c.combinations[&key].name.clone();
                }
                match m.elements.get_mut(source.id) {
                    Some(crate::model::Element::PlanView(p)) => p.graphics.layer_combination = key,
                    Some(crate::model::Element::View3D(v)) => v.graphics.layer_combination = key,
                    _ => {}
                }
            }
        }
        // A chain is one source record but every native segment is
        // independently visible, pickable and editable in a plan.
        for (id, element) in m.elements.iter() {
            if let crate::model::Element::Dimension3D(d) = element
                && let Some(chain) = &d.chain
            {
                let source = native_guid(chain.source.as_u128()).as_u128();
                if db.is(source, "dimension") {
                    let record = db.get(source);
                    let guid = m.guid(id);
                    if let Ok(layer) = record.int(98)
                        && let Some(&key) = keys.get(&(layer as u32))
                    {
                        m.project_layers.members.insert(guid, key);
                    }
                    if let Ok(rank @ 1..=14) = record.byte(95) {
                        m.project_layers.display_order.insert(guid, rank as u8);
                    }
                }
            }
        }
        // Door and window visibility follows the host's layer, but their
        // symbols have their own stacking order. The priority byte precedes
        // the layer attribute by three bytes in each typed element header.
        for role in ["door", "window"] {
            for &id in db.ids(role) {
                let guid = native_guid(id);
                if let Ok(rank @ 1..=14) = db.get(id).byte(95)
                    && m.elements.get(guid).is_some()
                {
                    m.project_layers.display_order.insert(guid, rank as u8);
                }
            }
        }
        for (role, at) in [
            ("wall", 90),
            ("shell", 98),
            ("stair", 90),
            ("roof", 102),
            ("multi-roof", 102),
            ("railing", 86),
            ("opening", 90),
            ("label", 86),
            ("floor", 90),
            ("beam", 630),
            ("morph", 86),
            ("column", 626),
            ("object", 94),
            ("line", 94),
            ("arc", 90),
            ("note", 86),
            ("picture", 86),
            ("drawing", 86),
            ("hatch", 86),
        ] {
            for &id in db.ids(role) {
                let guid = native_guid(id);
                if m.elements.get(guid).is_none() {
                    continue;
                }
                if let Ok(rank @ 1..=14) = db.get(id).byte(at - 3) {
                    m.project_layers.display_order.insert(guid, rank as u8);
                }
                // The linked visibility block is shared across structural classes.
                // Automatically computed spans also carry neighbouring counts.
                // Only interpret them as a manual range with the home flag set.
                if matches!(role, "wall" | "column" | "beam" | "roof" | "multi-roof" | "morph" | "floor" | "shell" | "stair" | "railing")
                    && let Ok(v) = db.one(db.get(id), "story-visibility")
                    && v.byte(47) == Ok(1)
                {
                    use crate::project_layers::Stories;
                    let stories = match (v.byte(48), v.byte(49), v.short(50), v.short(52)) {
                        (Ok(0), Ok(0), Ok(0), Ok(0)) => Some(Stories::Home),
                        (Ok(0), Ok(0), Ok(0), Ok(1)) => Some(Stories::HomeAbove),
                        (Ok(0), Ok(0), Ok(1), Ok(0)) => Some(Stories::HomeBelow),
                        (Ok(0), Ok(0), Ok(1), Ok(1)) => Some(Stories::HomeAdjacent),
                        (Ok(1), Ok(1), _, _) => Some(Stories::All),
                        _ => None,
                    };
                    if let Some(stories) = stories {
                        m.project_layers.symbols.entry(guid).or_default().stories = stories;
                    }
                }
                if role == "opening" {
                    // A standalone wall cut inherits the host layer, even
                    // though its own element header contains layer 1.
                    continue;
                }
                if let Some(&key) = db.get(id).int(at).ok().and_then(|k| keys.get(&(k as u32))) {
                    m.project_layers.members.insert(guid, key);
                    if role == "object" {
                        let record = db.get(id);
                        let instance = || record.int(212).and_then(|len| record.short(223 + len * 2)).ok();
                        if let Some(n) = self.objects.pens.get(&id).copied().or_else(instance)
                            && (1..=255).contains(&n)
                        {
                            m.pen_sets.numbers.insert(guid, n as u8);
                        }
                    }
                } else if !keys.is_empty() {
                    self.report.partial(id, "unresolved layer");
                }
            }
        }
        Ok(tables)
    }
}
