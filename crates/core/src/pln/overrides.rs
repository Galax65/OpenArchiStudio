//! AC27 graphic attributes. Follow the combination's ordered assignment
//! records, not the catalogue enumeration order or localized display names.
use super::*;
use crate::graphic_overrides::{Book, Combination, Criterion, Ink, Rule, Scope, Test, ZoneType};

fn zone(v: Data<'_>, id: Id) -> Result<(String, [u8; 3], ZoneType)> {
    let name = v.text(55)?;
    require(!name.trim().is_empty(), "empty zone category")?;
    let p = 59 + 2 * v.int(55)?;
    let code = v.text(p + 37)?;
    let k = p + 41 + 2 * v.int(p + 37)?;
    let file = v.text(k + 2)?;
    let j = k + 6 + 2 * v.int(k + 2)?;
    let stamp = v.text(j + 2)?;
    let i = j + 6 + 2 * v.int(j + 2)?;
    let color = |k| v.short(k).map(|c| ((c + 128) / 257) as u8);
    let rgb = [color(i)?, color(i + 2)?, color(i + 4)?];
    let end = v.0.len();
    require(end >= i + 6 + 105, "truncated zone stamp")?;
    Ok((
        name,
        rgb,
        ZoneType {
            source: native_guid(id),
            index: v.int(p + 2)? as u32,
            code,
            file,
            stamp,
            main: native_guid(v.id(end - 105)?),
            revision: native_guid(v.id(end - 89)?),
        },
    ))
}

fn criteria(b: Data<'_>) -> Result<Vec<Criterion>> {
    require(b.int(103)? == 1 && b.int(77)? == 1, "unsupported graphic criterion group")?;
    let count = b.int(129)?;
    require((1..=64).contains(&count), "graphic criteria count")?;
    let mut out = Vec::new();
    for i in 0..count {
        let start = 133 + 60 * i;
        require(b.bytes(start, 8)? == [88, 106, 53, 93, 23, 185, 30, 160] && b.int(start + 14)? == 42, "unsupported graphic criterion")?;
        let exclude = match b.int(start + 56)? {
            1 => false,
            2 => true,
            _ => return Err("unsupported graphic comparison".into()),
        };
        let name = match b.bytes(start + 20, 4)? {
            [0, 0, 0, 0] if !exclude => continue,
            b"MOOR" => "room",
            b"LBAL" => "tag",
            b"DROW" => "text",
            b"MIDA" | b"MIDL" | b"_MID" | b"MIDR" => "dimension",
            _ => return Err("unsupported graphic element criterion".into()),
        };
        let term = Criterion { test: Test::Category(name.into()), exclude };
        if !out.contains(&term) {
            out.push(term);
        }
    }
    Ok(out)
}

impl Project<'_> {
    fn graphic_rule(&self, id: Id) -> Result<Rule> {
        let v = self.db.get(id);
        let name = v.text(49)?;
        let b = Data(v.0.get(53 + 2 * v.int(49)?..).ok_or("graphic rule header")?);
        require(b.short(0)? == 3 && b.short(2)? == 3, "unsupported graphic rule style")?;
        let scope =
            |i: usize| -> Result<Scope> { Ok(Scope { cut: b.byte(i)? != 0, cover: b.byte(i + 1)? != 0, drafting: b.byte(i + 2)? != 0 }) };
        let surfaces = |i: usize| -> Result<Scope> { Ok(Scope { cut: b.byte(i)? != 0, cover: b.byte(i + 1)? != 0, drafting: false }) };
        let ink = |flag, pos, min| -> Result<Option<Ink>> {
            if b.byte(flag)? == 0 {
                return Ok(None);
            }
            let n = b.short(pos)? as i16;
            if n == 1001 {
                return Ok(Some(Ink::Category));
            }
            require((min..=255).contains(&n), "graphic pen index")?;
            Ok(Some(Ink::Pen(n)))
        };
        let attr = |flag, pos, map: &HashMap<usize, String>| -> Result<Option<String>> {
            if b.byte(flag)? == 0 {
                return Ok(None);
            }
            Ok(Some(map.get(&b.int(pos)?).ok_or("unresolved graphic attribute")?.clone()))
        };
        let tests = criteria(b);
        let renovation =
            b.int(103)? == 2 && b.0.get(235..251) == Some(&[97, 64, 241, 156, 156, 110, 190, 69, 189, 143, 211, 188, 245, 157, 33, 142]);
        // Resolve the project's own enumeration. Do not equate an
        // unassigned source element with an existing native element.
        let mut criteria = tests.clone().unwrap_or_default();
        if renovation {
            use crate::phasing::Status;
            let option = b.id(286)?;
            if self.db.is(option, "status-option")
                && let Ok(owner) = self.db.link(self.db.get(option), "status-enumeration")
            {
                let table = self.db.get(owner);
                if let Some(offset) = table.0.windows(68).position(|w| {
                    w.starts_with(&4u32.to_le_bytes())
                        && (0..4).all(|i| Data(w).id(4 + 16 * i).is_ok_and(|id| self.db.is(id, "status-option")))
                }) {
                    for (i, s) in [Status::Existing, Status::Demolished, Status::New].into_iter().enumerate() {
                        if table.id(offset + 20 + i * 16)? == option {
                            criteria.push(Criterion { test: Test::Status(s), exclude: false });
                        }
                    }
                }
            }
        }
        let pattern_scope = scope(25)?;
        let hide_dividers = b.byte(61)? == 0 && b.byte(18)? != 0 && pattern_scope.cut;
        Ok(Rule {
            name,
            source: Some(native_guid(id)),
            inactive: tests.is_err(),
            renovation,
            criteria,
            any: false,
            properties: None,
            line: attr(4, 7, &self.line_types)?,
            pen: ink(13, 14, 1)?,
            color_only: b.byte(57)? == 0,
            pattern: attr(18, 21, &self.fill_names)?,
            pattern_scope,
            foreground: ink(30, 31, 1)?,
            foreground_scope: scope(33)?,
            background: ink(38, 40, -1)?,
            background_scope: scope(42)?,
            surface: attr(47, 51, &self.surfaces)?,
            surface_scope: surfaces(55)?,
            hide_contours: b.byte(58)? != 0,
            contour_scope: surfaces(59)?,
            hide_dividers,
        })
    }

    pub(super) fn graphic_attributes(&mut self) -> Result<()> {
        let db = self.db;
        let mut book = Book::default();
        for &id in db.ids("zone-category") {
            match zone(db.get(id), id) {
                Ok((name, rgb, def)) => {
                    book.zone_types.insert(name.clone(), def);
                    self.session.model_mut().types.room.entry(name).or_default().colour = Some(rgb);
                }
                Err(reason) => self.report.partial(id, &reason),
            }
        }
        let mut ids = Vec::new();
        for &owner in db.ids("graphic-book") {
            ids.extend(db.many(db.get(owner), "graphic-rule"))
        }
        ids.extend_from_slice(db.ids("graphic-rule"));
        let mut keys = HashMap::new();
        let c = &mut book.catalogue;
        for id in ids {
            if keys.contains_key(&id) {
                continue;
            }
            self.progress.check()?;
            match self.graphic_rule(id) {
                Ok(rule) => {
                    if rule.inactive {
                        self.report.partial(id, "graphic rule disabled pending source criteria");
                    }
                    let key = keys.len() as u32 + 1;
                    keys.insert(id, key);
                    c.rules.insert(key, rule);
                }
                Err(reason) => self.report.partial(id, &reason),
            }
        }
        let mut names = HashMap::new();
        for &id in db.ids("graphic-combination") {
            let v = db.get(id);
            let Ok(name) = v.text(49) else {
                self.report.partial(id, "graphic combination name");
                continue;
            };
            let mut rules = Vec::new();
            for a in db.many(v, "graphic-assignment") {
                if let Ok(rule) = db.link(db.get(a), "graphic-rule")
                    && let Some(&key) = keys.get(&rule)
                    && !rules.contains(&key)
                {
                    rules.push(key)
                } else {
                    self.report.partial(a, "unresolved graphic assignment");
                }
            }
            let key = if rules.is_empty() && v.byte(53 + 2 * v.int(49)?)? == 1 { 0 } else { c.combinations.len() as u32 + 1 };
            names.insert(name.clone(), key);
            c.combinations.insert(key, Combination { name, rules, source: Some(native_guid(id)) });
        }
        for src in &self.session.model.browser.sources {
            if let Some(&key) = names.get(&src.overrides) {
                book.assigned.insert(src.id, key);
            }
        }
        if let Err(why) = book.validate() {
            if let Some(&id) = db.ids("graphic-rule").first().or_else(|| db.ids("graphic-combination").first()) {
                self.report.partial(id, &why);
            }
            book.catalogue = Default::default();
            book.assigned.clear();
        }
        self.session.model_mut().project_layers.overrides = book;
        Ok(())
    }
}
